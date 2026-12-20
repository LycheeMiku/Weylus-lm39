use std::collections::BTreeSet;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose, SanType, PKCS_ECDSA_P256_SHA256,
};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use time::{Duration, OffsetDateTime};
use tokio_rustls::TlsAcceptor;
use tracing::{debug, info, warn};

pub struct TlsMaterial {
    pub acceptor: TlsAcceptor,
    #[cfg_attr(not(test), allow(dead_code))]
    pub ca_cert_pem: String,
    pub ca_cert_der: Vec<u8>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub san_ips: Vec<IpAddr>,
}

fn default_tls_dir() -> PathBuf {
    let mut dir = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    dir.push("weylus");
    dir.push("tls");
    dir
}

fn build_ca_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params
        .distinguished_name
        .push(DnType::CommonName, "Weylus Local CA");
    params
        .distinguished_name
        .push(DnType::OrganizationName, "Weylus");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    let now = OffsetDateTime::now_utc();
    params.not_before = now - Duration::days(1);
    params.not_after = now + Duration::days(3650);
    params.use_authority_key_identifier_extension = true;
    params
}

fn load_or_create_ca(tls_dir: &Path) -> Result<(String, rcgen::Certificate, KeyPair), String> {
    let cert_path = tls_dir.join("weylus-ca.crt");
    let key_path = tls_dir.join("weylus-ca.key");

    if cert_path.exists() && key_path.exists() {
        if let (Ok(cert_pem), Ok(key_pem)) =
            (fs::read_to_string(&cert_path), fs::read_to_string(&key_path))
        {
            match KeyPair::from_pem(&key_pem) {
                Ok(ca_key) => {
                    // Rebuild deterministic CA signing handle (same Subject DN + SKI derived from ca_key)
                    match build_ca_params().self_signed(&ca_key) {
                        Ok(ca_cert) => {
                            debug!("Loaded persisted Weylus Local CA from {}", tls_dir.display());
                            return Ok((cert_pem, ca_cert, ca_key));
                        }
                        Err(err) => warn!("Failed to rebuild CA handle: {err}; regenerating CA."),
                    }
                }
                Err(err) => warn!("Failed to parse saved CA key: {err}; regenerating CA."),
            }
        }
    }

    let ca_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .map_err(|e| format!("Failed to generate CA keypair: {e}"))?;
    let ca_params = build_ca_params();
    let ca_cert = ca_params
        .self_signed(&ca_key)
        .map_err(|e| format!("Failed to self-sign CA cert: {e}"))?;
    let ca_cert_pem = ca_cert.pem();
    let ca_key_pem = ca_key.serialize_pem();

    if let Err(err) = fs::create_dir_all(tls_dir) {
        warn!("Failed to create TLS directory {}: {err}", tls_dir.display());
    } else {
        if let Err(err) = fs::write(&cert_path, &ca_cert_pem) {
            warn!("Failed to save CA cert {}: {err}", cert_path.display());
        }
        if let Err(err) = fs::write(&key_path, &ca_key_pem) {
            warn!("Failed to save CA key {}: {err}", key_path.display());
        } else {
            info!("Generated new Weylus Local CA in {}", tls_dir.display());
        }
    }

    Ok((ca_cert_pem, ca_cert, ca_key))
}

#[cfg(windows)]
fn collect_windows_ipv4_addrs(ips: &mut BTreeSet<IpAddr>) {
    use std::ptr::null_mut;
    use winapi::um::libloaderapi::{FreeLibrary, GetProcAddress, LoadLibraryW};

    #[repr(C)]
    #[allow(non_snake_case)]
    struct MibIpAddrRow {
        dwAddr: u32,
        dwIndex: u32,
        dwMask: u32,
        dwBCastAddr: u32,
        dwReasmSize: u32,
        unused1: u16,
        wType: u16,
    }

    type GetIpAddrTableFn = unsafe extern "system" fn(*mut u8, *mut u32, i32) -> u32;

    unsafe {
        let name: Vec<u16> = "iphlpapi.dll\0".encode_utf16().collect();
        let lib = LoadLibraryW(name.as_ptr());
        if lib.is_null() {
            return;
        }
        let proc = GetProcAddress(lib, b"GetIpAddrTable\0".as_ptr() as *const i8);
        if !proc.is_null() {
            let get_table: GetIpAddrTableFn = std::mem::transmute(proc);
            let mut size: u32 = 0;
            // First call queries required buffer size (returns ERROR_INSUFFICIENT_BUFFER = 122)
            let _ = get_table(null_mut(), &mut size, 0);
            if size >= 4 {
                let mut buf = vec![0u8; size as usize];
                if get_table(buf.as_mut_ptr(), &mut size, 0) == 0 {
                    let count = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
                    let row_size = std::mem::size_of::<MibIpAddrRow>();
                    for i in 0..count {
                        let offset = 4 + i * row_size;
                        if offset + row_size > buf.len() {
                            break;
                        }
                        let row = std::ptr::read_unaligned(
                            buf.as_ptr().add(offset) as *const MibIpAddrRow
                        );
                        let octets = row.dwAddr.to_ne_bytes();
                        let ip = Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]);
                        if !ip.is_unspecified() {
                            ips.insert(IpAddr::V4(ip));
                        }
                    }
                }
            }
        }
        FreeLibrary(lib);
    }
}

pub fn collect_local_ips(bind_addr: IpAddr) -> Vec<IpAddr> {
    let mut ips = BTreeSet::new();
    ips.insert(IpAddr::V4(Ipv4Addr::LOCALHOST));
    ips.insert(IpAddr::V6(Ipv6Addr::LOCALHOST));
    if !bind_addr.is_unspecified() {
        ips.insert(bind_addr);
    }

    // Probe primary & private LAN routes via non-blocking UDP connect
    for target in [
        "8.8.8.8:80",
        "10.255.255.255:1",
        "192.168.0.1:1",
        "172.16.0.1:1",
    ] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(local) = sock.local_addr() {
                    if !local.ip().is_unspecified() {
                        ips.insert(local.ip());
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    collect_windows_ipv4_addrs(&mut ips);

    #[cfg(not(windows))]
    {
        for iface in pnet_datalink::interfaces()
            .iter()
            .filter(|iface| iface.is_up())
        {
            for ipnetw in &iface.ips {
                let ip = ipnetw.ip();
                if !ip.is_unspecified() {
                    ips.insert(ip);
                }
            }
        }
    }

    ips.into_iter().collect()
}

pub fn init_tls(bind_addr: IpAddr) -> Result<TlsMaterial, String> {
    init_tls_in_dir(&default_tls_dir(), bind_addr)
}

pub fn init_tls_in_dir(tls_dir: &Path, bind_addr: IpAddr) -> Result<TlsMaterial, String> {
    let (ca_cert_pem, ca_cert, ca_key) = load_or_create_ca(tls_dir)?;
    let san_ips = collect_local_ips(bind_addr);

    let leaf_key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .map_err(|e| format!("Failed to generate server TLS keypair: {e}"))?;

    let mut leaf_params = CertificateParams::default();
    leaf_params
        .distinguished_name
        .push(DnType::CommonName, "Weylus Tablet Server");
    leaf_params
        .distinguished_name
        .push(DnType::OrganizationName, "Weylus");
    leaf_params.is_ca = IsCa::NoCa;
    // RFC 5480 & Apple iPadOS TLS: ECDSA leaf certs must use DigitalSignature only (no RSA KeyEncipherment)
    leaf_params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    // Include AuthorityKeyIdentifier matching CA's SubjectKeyIdentifier for strict Apple chain validation
    leaf_params.use_authority_key_identifier_extension = true;

    // Strictly <= 398 days for Apple iOS/iPadOS TLS leaf certificate policy
    let now = OffsetDateTime::now_utc();
    leaf_params.not_before = now - Duration::days(1);
    leaf_params.not_after = now + Duration::days(365);

    if let Ok(localhost) = "localhost".try_into() {
        leaf_params.subject_alt_names.push(SanType::DnsName(localhost));
    }
    for &ip in &san_ips {
        leaf_params.subject_alt_names.push(SanType::IpAddress(ip));
    }

    let leaf_cert = leaf_params
        .signed_by(&leaf_key, &ca_cert, &ca_key)
        .map_err(|e| format!("Failed to sign server TLS certificate: {e}"))?;

    let ca_cert_der = CertificateDer::from_pem_slice(ca_cert_pem.as_bytes())
        .map_err(|e| format!("Failed to decode CA cert PEM: {e}"))?;
    let ca_cert_der_bytes = ca_cert_der.as_ref().to_vec();

    let cert_chain = vec![leaf_cert.der().clone(), ca_cert_der];
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));

    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server_config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("Failed to configure TLS protocol versions: {e}"))?
        .with_no_client_auth()
        .with_single_cert(cert_chain, key_der)
        .map_err(|e| format!("Failed to build rustls ServerConfig: {e}"))?;

    debug!("TLS server certificate ready for SAN IPs: {:?}", san_ips);

    Ok(TlsMaterial {
        acceptor: TlsAcceptor::from(Arc::new(server_config)),
        ca_cert_pem,
        ca_cert_der: ca_cert_der_bytes,
        san_ips,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::ServerName;
    use rustls::RootCertStore;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    #[test]
    fn test_ca_persistence_and_tls_handshake_after_reload() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "weylus_tls_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);

        // First init creates and persists Root CA
        let first = init_tls_in_dir(&tmp_dir, IpAddr::V4(Ipv4Addr::UNSPECIFIED))
            .expect("first init_tls_in_dir failed");
        assert!(first.ca_cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(!first.ca_cert_der.is_empty() && first.ca_cert_der[0] == 0x30);
        assert!(first.san_ips.contains(&IpAddr::V4(Ipv4Addr::LOCALHOST)));

        // Second init reloads persisted Root CA (exact same PEM & DER bytes!)
        let second = init_tls_in_dir(&tmp_dir, IpAddr::V4(Ipv4Addr::LOCALHOST))
            .expect("second init_tls_in_dir failed");
        assert_eq!(first.ca_cert_pem, second.ca_cert_pem);
        assert_eq!(first.ca_cert_der, second.ca_cert_der);

        // Verify a real TLS handshake against the reloaded server using ONLY the original CA PEM
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let acceptor = second.acceptor.clone();

            let server = tokio::spawn(async move {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut tls = acceptor.accept(tcp).await.expect("server TLS accept failed");
                let mut buf = [0u8; 4];
                tls.read_exact(&mut buf).await.unwrap();
                assert_eq!(&buf, b"ping");
                tls.write_all(b"pong").await.unwrap();
                tls.shutdown().await.unwrap();
            });

            let mut roots = RootCertStore::empty();
            let ca_der = CertificateDer::from_pem_slice(first.ca_cert_pem.as_bytes()).unwrap();
            roots.add(ca_der).unwrap();
            #[allow(deprecated)]
            let client_provider = Arc::new(rustls::crypto::ring::default_provider());
            let client_cfg = rustls::ClientConfig::builder_with_provider(client_provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
            let connector = tokio_rustls::TlsConnector::from(Arc::new(client_cfg));

            let tcp = TcpStream::connect(addr).await.unwrap();
            let server_name = ServerName::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST).into());
            let mut tls = connector
                .connect(server_name, tcp)
                .await
                .expect("client TLS verify against persisted CA failed");
            tls.write_all(b"ping").await.unwrap();
            let mut resp = [0u8; 4];
            tls.read_exact(&mut resp).await.unwrap();
            assert_eq!(&resp, b"pong");
            server.await.unwrap();
        });

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
