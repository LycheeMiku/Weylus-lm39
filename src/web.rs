use bytes::Bytes;
use fastwebsockets::upgrade;
use handlebars::Handlebars;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde::Serialize;
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, error, info, warn};

use crate::websocket::{weylus_websocket_channel, WeylusClientConfig, WeylusClientHandler};

#[derive(Debug)]
pub enum WebStartUpMessage {
    Start,
    Error(String),
}

pub enum Web2UiMessage {
    UInputInaccessible,
    ClientConnected(String),
    ClientDisconnected,
}

pub const INDEX_HTML: &str = std::include_str!("../www/templates/index.html");
pub const ACCESS_HTML: &str = std::include_str!("../www/static/access_code.html");
pub const STYLE_CSS: &str = std::include_str!("../www/static/style.css");
pub const LIB_JS: &str = std::include_str!("../www/static/lib.js");

const CERT_SETUP_HTML: &str = r##"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0, viewport-fit=cover">
<title>Weylus HTTPS 证书安装 / CA Setup</title>
<style>
  :root { color-scheme: dark light; }
  body { margin: 0; padding: 24px 18px; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif; background: #111827; color: #f3f4f6; display: flex; justify-content: center; }
  .card { max-width: 440px; width: 100%; background: #1f2937; border: 1px solid #374151; border-radius: 14px; padding: 22px 20px; }
  h1 { margin: 0 0 6px; font-size: 20px; }
  p.sub { margin: 0 0 18px; font-size: 13px; color: #9ca3af; line-height: 1.5; }
  .btn { display: block; text-align: center; text-decoration: none; padding: 12px 16px; border-radius: 10px; font-weight: 600; font-size: 15px; margin: 10px 0; }
  .btn-primary { background: #2563eb; color: #fff; }
  .btn-secondary { background: #16a34a; color: #fff; }
  ol { margin: 16px 0; padding-left: 20px; font-size: 14px; line-height: 1.7; color: #e5e7eb; }
  li { margin-bottom: 8px; }
  b { color: #93c5fd; }
  .note { font-size: 12px; color: #9ca3af; margin-top: 12px; line-height: 1.5; }
  @media (prefers-color-scheme: light) {
    body { background: #f3f4f6; color: #111827; }
    .card { background: #fff; border-color: #e5e7eb; }
    ol { color: #1f2937; }
    b { color: #1d4ed8; }
    p.sub, .note { color: #4b5563; }
  }
</style>
</head>
<body>
<div class="card">
  <h1>Weylus HTTPS 证书安装</h1>
  <p class="sub">仅需在 iPad 信任一次本机证书，之后扫码打开 <b>HTTPS</b> 零安全警告，并自动启用原生屏幕常亮（更换 Wi-Fi/IP 无需重装）。</p>
  <a class="btn btn-primary" href="/ca.crt">1. 下载信任证书 (Weylus Local CA)</a>
  <ol>
    <li>点击上方按钮后，在弹窗中选择 <b>允许</b> 下载描述文件。</li>
    <li>打开 iPad <b>设置 → 通用 → VPN与设备管理</b>，安装 <b>Weylus Local CA</b>。</li>
    <li>打开 <b>设置 → 通用 → 关于本机 → 证书信任设置</b>，开启 <b>Weylus Local CA</b> 的完全信任。</li>
  </ol>
  <a class="btn btn-secondary" id="open_https" href="#">2. 完成信任，打开 Weylus (HTTPS)</a>
  <p class="note">Only required once per iPad. Settings → General → VPN &amp; Device Management → Install Profile → Settings → General → About → Certificate Trust Settings → Enable Weylus Local CA.</p>
</div>
<script>
  document.getElementById("open_https").href = "https://" + location.host + "/" + location.search;
</script>
</body>
</html>"##;

#[derive(Serialize)]
struct IndexTemplateContext {
    log_level: String,
    style_version: String,
    lib_version: String,
}

fn fnv1a_64_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn etag_matches_header(if_none_match: Option<&str>, etag: &str) -> bool {
    let Some(header) = if_none_match else {
        return false;
    };
    for candidate in header.split(',') {
        let token = candidate.trim();
        if token == "*" {
            return true;
        }
        let normalized = token.strip_prefix("W/").unwrap_or(token).trim();
        if normalized == etag {
            return true;
        }
    }
    false
}

fn query_param_matches(query: Option<&str>, key: &str, expected: &str) -> bool {
    let Some(q) = query else {
        return false;
    };
    url::form_urlencoded::parse(q.as_bytes()).any(|(k, v)| k == key && v == expected)
}

fn build_cached_response(
    body: &str,
    content_type: &str,
    hash: &str,
    immutable: bool,
    if_none_match: Option<&str>,
) -> Response<Full<Bytes>> {
    let etag = format!("\"{hash}\"");
    let cache_control = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    if etag_matches_header(if_none_match, &etag) {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(ETAG, etag)
            .header(CACHE_CONTROL, cache_control)
            .body(Full::new(Bytes::new()))
            .unwrap();
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, content_type)
        .header(ETAG, etag)
        .header(CACHE_CONTROL, cache_control)
        .body(body.to_string().into())
        .unwrap()
}

fn response_not_found() -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .body("Not found!".into())
        .unwrap()
}

async fn resolve_asset_version(path: Option<&PathBuf>, default_hash: &str) -> String {
    match path {
        Some(path) => match tokio::fs::read(path).await {
            Ok(bytes) => fnv1a_64_hex(&bytes),
            Err(_) => default_hash.to_string(),
        },
        None => default_hash.to_string(),
    }
}

async fn response_from_path_or_default(
    path: Option<&PathBuf>,
    default: &str,
    default_hash: &str,
    content_type: &str,
    query: Option<&str>,
    if_none_match: Option<&str>,
    allow_immutable: bool,
) -> Response<Full<Bytes>> {
    match path {
        Some(path) => match tokio::fs::read_to_string(path).await {
            Ok(s) => {
                let hash = fnv1a_64_hex(s.as_bytes());
                let immutable = allow_immutable && query_param_matches(query, "v", &hash);
                build_cached_response(&s, content_type, &hash, immutable, if_none_match)
            }
            Err(err) => {
                warn!("Failed to load file: {}", err);
                let immutable = allow_immutable && query_param_matches(query, "v", default_hash);
                build_cached_response(default, content_type, default_hash, immutable, if_none_match)
            }
        },
        None => {
            let immutable = allow_immutable && query_param_matches(query, "v", default_hash);
            build_cached_response(default, content_type, default_hash, immutable, if_none_match)
        }
    }
}

async fn serve(
    addr: SocketAddr,
    mut req: Request<Incoming>,
    context: Arc<Context<'_>>,
    sender_ui: mpsc::Sender<Web2UiMessage>,
    num_clients: Arc<AtomicUsize>,
    semaphore_websocket_shutdown: Arc<tokio::sync::Semaphore>,
    notify_disconnect: Arc<tokio::sync::Notify>,
) -> Result<Response<BoxBody<Bytes, Infallible>>, hyper::Error> {
    debug!("Got request: {:?}", req);
    let mut authed = false;
    if let Some(access_code) = &context.web_config.access_code {
        if req.method() == Method::GET && (req.uri().path() == "/" || req.uri().path() == "/ws") {
            use url::form_urlencoded;
            if let Some(query) = req.uri().query() {
                let params = form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect::<HashMap<String, String>>();
                if let Some(code) = params.get("access_code") {
                    if code == access_code {
                        authed = true;
                        debug!(address = ?addr, "Web-Client authenticated.");
                    }
                }
            }
        }
    } else {
        authed = true;
    }
    if req.method() != Method::GET {
        return Ok(response_not_found().map(|r| r.boxed()));
    }
    let if_none_match = req
        .headers()
        .get(IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let query = req.uri().query().map(str::to_owned);
    match req.uri().path() {
        "/" => {
            if !authed {
                return Ok(response_from_path_or_default(
                    context.web_config.custom_access_html.as_ref(),
                    ACCESS_HTML,
                    &context.access_hash,
                    "text/html; charset=utf-8",
                    query.as_deref(),
                    if_none_match.as_deref(),
                    false,
                )
                .await
                .map(|r| r.boxed()));
            }
            let style_version = resolve_asset_version(
                context.web_config.custom_style_css.as_ref(),
                &context.style_hash,
            )
            .await;
            let lib_version = resolve_asset_version(
                context.web_config.custom_lib_js.as_ref(),
                &context.lib_hash,
            )
            .await;
            let config = IndexTemplateContext {
                log_level: crate::log::get_log_level().to_string(),
                style_version,
                lib_version,
            };

            let html = if let Some(path) = context.web_config.custom_index_html.as_ref() {
                let mut reg = Handlebars::new();
                if let Err(err) = reg.register_template_file("index", path) {
                    warn!("Failed to register template from path: {}", err);
                    context.templates.render("index", &config)
                } else {
                    reg.render("index", &config)
                }
            } else {
                context.templates.render("index", &config)
            };

            match html {
                Ok(html) => {
                    let hash = fnv1a_64_hex(html.as_bytes());
                    Ok(build_cached_response(
                        &html,
                        "text/html; charset=utf-8",
                        &hash,
                        false,
                        if_none_match.as_deref(),
                    )
                    .map(|r| r.boxed()))
                }
                Err(err) => {
                    error!("Failed to render index template: {}", err);
                    Ok(response_not_found().map(|r| r.boxed()))
                }
            }
        }
        "/ws" => {
            if !authed {
                return Ok(Response::builder()
                    .status(StatusCode::UNAUTHORIZED)
                    .body("unauthorized".to_string().boxed())
                    .unwrap());
            }

            let (response, fut) = upgrade::upgrade(&mut req).unwrap();
            num_clients.fetch_add(1, Ordering::Relaxed);

            let config = context.weylus_client_config.clone();
            tokio::spawn(async move {
                match fut.await {
                    Ok(ws) => {
                        let _ = sender_ui.send(Web2UiMessage::ClientConnected(addr.to_string())).await;
                        let (sender, receiver) =
                            weylus_websocket_channel(ws, semaphore_websocket_shutdown);
                        let sender_ui_disconnect = sender_ui.clone();
                        let sender_ui_uinput = sender_ui.clone();
                        std::thread::spawn(move || {
                            #[cfg(windows)]
                            unsafe {
                                const THREAD_PRIORITY_HIGHEST: i32 = 2;
                                winapi::um::processthreadsapi::SetThreadPriority(
                                    winapi::um::processthreadsapi::GetCurrentThread(),
                                    THREAD_PRIORITY_HIGHEST,
                                );
                            }
                            let client = WeylusClientHandler::new(
                                sender,
                                receiver,
                                move || {
                                    if let Err(err) =
                                        sender_ui_uinput.blocking_send(Web2UiMessage::UInputInaccessible)
                                    {
                                        warn!(
                                            "Failed to send message 'UInputInaccessible': {err}."
                                        );
                                    }
                                },
                                config,
                            );
                            client.run();
                            num_clients.fetch_sub(1, Ordering::Relaxed);
                            let _ = sender_ui_disconnect.blocking_send(Web2UiMessage::ClientDisconnected);
                            notify_disconnect.notify_waiters();
                        });
                    }
                    Err(err) => {
                        eprintln!("Error in websocket connection: {}", err);
                        num_clients.fetch_sub(1, Ordering::Relaxed);
                        let _ = sender_ui.send(Web2UiMessage::ClientDisconnected).await;
                        notify_disconnect.notify_waiters();
                    }
                }
            });

            Ok(response.map(|r| r.boxed()))
        }
        "/style.css" => Ok(response_from_path_or_default(
            context.web_config.custom_style_css.as_ref(),
            STYLE_CSS,
            &context.style_hash,
            "text/css; charset=utf-8",
            query.as_deref(),
            if_none_match.as_deref(),
            true,
        )
        .await
        .map(|r| r.boxed())),
        "/lib.js" => Ok(response_from_path_or_default(
            context.web_config.custom_lib_js.as_ref(),
            LIB_JS,
            &context.lib_hash,
            "text/javascript; charset=utf-8",
            query.as_deref(),
            if_none_match.as_deref(),
            true,
        )
        .await
        .map(|r| r.boxed())),
        "/ca.crt" => {
            if let Some(ca_der) = context.ca_cert_der.as_ref() {
                let mut resp = Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, "application/x-x509-ca-cert")
                    .header(
                        CONTENT_DISPOSITION,
                        "attachment; filename=\"Weylus-Local-CA.cer\"",
                    )
                    .header(CACHE_CONTROL, "no-cache");
                if let Some(ca_hash) = context.ca_hash.as_deref() {
                    resp = resp.header(ETAG, format!("\"{ca_hash}\""));
                }
                Ok(resp
                    .body(Full::new(Bytes::from(ca_der.clone())).boxed())
                    .unwrap())
            } else {
                Ok(response_not_found().map(|r| r.boxed()))
            }
        }
        "/cert" => {
            if context.ca_cert_der.is_some() {
                let hash = fnv1a_64_hex(CERT_SETUP_HTML.as_bytes());
                Ok(build_cached_response(
                    CERT_SETUP_HTML,
                    "text/html; charset=utf-8",
                    &hash,
                    false,
                    if_none_match.as_deref(),
                )
                .map(|r| r.boxed()))
            } else {
                Ok(response_not_found().map(|r| r.boxed()))
            }
        }
        _ => Ok(response_not_found().map(|r| r.boxed())),
    }
}

#[derive(Clone)]
pub struct WebServerConfig {
    pub bind_addr: SocketAddr,
    pub enable_https: bool,
    pub access_code: Option<String>,
    pub custom_index_html: Option<PathBuf>,
    pub custom_access_html: Option<PathBuf>,
    pub custom_style_css: Option<PathBuf>,
    pub custom_lib_js: Option<PathBuf>,
}

struct Context<'a> {
    web_config: WebServerConfig,
    weylus_client_config: WeylusClientConfig,
    templates: Handlebars<'a>,
    access_hash: String,
    style_hash: String,
    lib_hash: String,
    ca_cert_der: Option<Vec<u8>>,
    ca_hash: Option<String>,
}

pub fn run(
    mut on_web_message: impl FnMut(Web2UiMessage) + Send + 'static,
    sender_startup: oneshot::Sender<WebStartUpMessage>,
    notify_shutdown: Arc<tokio::sync::Notify>,
    web_server_config: WebServerConfig,
    weylus_client_config: WeylusClientConfig,
) -> std::thread::JoinHandle<()> {
    let mut templates = Handlebars::new();
    templates
        .register_template_string("index", INDEX_HTML)
        .unwrap();

    let context = Context {
        web_config: web_server_config,
        weylus_client_config,
        templates,
        access_hash: fnv1a_64_hex(ACCESS_HTML.as_bytes()),
        style_hash: fnv1a_64_hex(STYLE_CSS.as_bytes()),
        lib_hash: fnv1a_64_hex(LIB_JS.as_bytes()),
        ca_cert_der: None,
        ca_hash: None,
    };
    std::thread::spawn(move || {
        // Single-threaded Tokio event loop: zero worker pool overhead for LAN tablet IO
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .expect("Failed to build single-threaded Tokio runtime");
        rt.block_on(async move {
            let (sender_ui, mut receiver_ui) = mpsc::channel::<Web2UiMessage>(64);
            let ui_task = tokio::spawn(async move {
                while let Some(msg) = receiver_ui.recv().await {
                    on_web_message(msg);
                }
            });
            run_server(context, sender_ui, sender_startup, notify_shutdown).await;
            let _ = ui_task.await;
        });
    })
}

fn format_bind_error(addr: SocketAddr, err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::AddrInUse => format!(
            "Port {} is already in use ({}).\nPlease change the port (e.g. 17010) and try again.",
            addr.port(),
            err
        ),
        std::io::ErrorKind::PermissionDenied => format!(
            "Port {} is reserved or blocked by the system ({}).\nPlease change the port (e.g. 17010) and try again.",
            addr.port(),
            err
        ),
        _ => format!("Failed to bind {}: {}", addr, err),
    }
}

async fn serve_http1<I>(
    io: I,
    remote_address: SocketAddr,
    context: Arc<Context<'static>>,
    sender_ui: mpsc::Sender<Web2UiMessage>,
    num_clients: Arc<AtomicUsize>,
    semaphore_websocket_shutdown: Arc<tokio::sync::Semaphore>,
    notify_disconnect: Arc<tokio::sync::Notify>,
    broadcast_shutdown: Arc<tokio::sync::Notify>,
) where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let conn = http1::Builder::new().serve_connection(
        io,
        service_fn({
            move |req| {
                let context = context.clone();
                let num_clients = num_clients.clone();
                let semaphore_websocket_shutdown = semaphore_websocket_shutdown.clone();
                let notify_disconnect = notify_disconnect.clone();
                serve(
                    remote_address,
                    req,
                    context,
                    sender_ui.clone(),
                    num_clients,
                    semaphore_websocket_shutdown,
                    notify_disconnect,
                )
            }
        }),
    );

    let conn = conn.with_upgrades();

    tokio::select! {
        conn = conn => match conn {
            Ok(_) => (),
            Err(err) => {
                debug!("Connection ended ({remote_address}): {err}.")
            }
        },
        _ = broadcast_shutdown.notified() => {
            info!("Closing connection to: {remote_address}.");
        }
    }
}

async fn run_server(
    mut context: Context<'static>,
    sender_ui: tokio::sync::mpsc::Sender<Web2UiMessage>,
    sender_startup: oneshot::Sender<WebStartUpMessage>,
    notify_shutdown: Arc<tokio::sync::Notify>,
) {
    let addr = context.web_config.bind_addr;

    let tls_acceptor = if context.web_config.enable_https {
        let tls_material = match crate::tls::init_tls(addr.ip()) {
            Ok(mat) => mat,
            Err(err) => {
                error!("Failed to initialize HTTPS TLS: {err}");
                let _ = sender_startup.send(WebStartUpMessage::Error(err));
                return;
            }
        };
        context.ca_hash = Some(fnv1a_64_hex(&tls_material.ca_cert_der));
        context.ca_cert_der = Some(tls_material.ca_cert_der);
        Some(tls_material.acceptor)
    } else {
        None
    };

    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            let msg = format_bind_error(addr, &err);
            error!("{msg}");
            let _ = sender_startup.send(WebStartUpMessage::Error(msg));
            return;
        }
    };

    let _ = sender_startup.send(WebStartUpMessage::Start);

    let context = Arc::new(context);

    let broadcast_shutdown = Arc::new(tokio::sync::Notify::new());

    let num_clients = Arc::new(AtomicUsize::new(0));
    let notify_disconnect = Arc::new(tokio::sync::Notify::new());
    let semaphore_websocket_shutdown = Arc::new(tokio::sync::Semaphore::new(0));

    loop {
        let (tcp, remote_address) = tokio::select! {
            res = listener.accept() => {
                match res {
                    Ok((tcp, addr)) => {
                        if let Err(err) = tcp.set_nodelay(true) {
                            warn!("Failed to set TCP_NODELAY: {err}");
                        }
                        #[cfg(windows)]
                        {
                            use std::os::windows::io::AsRawSocket;
                            const SIO_TCP_SET_ACK_FREQUENCY: u32 = 0x9800_0017;
                            let mut ack_freq: i32 = 1;
                            let mut bytes_returned: u32 = 0;
                            unsafe {
                                winapi::um::winsock2::WSAIoctl(
                                    tcp.as_raw_socket() as winapi::um::winsock2::SOCKET,
                                    SIO_TCP_SET_ACK_FREQUENCY,
                                    &mut ack_freq as *mut i32 as *mut _,
                                    std::mem::size_of::<i32>() as u32,
                                    std::ptr::null_mut(),
                                    0,
                                    &mut bytes_returned,
                                    std::ptr::null_mut(),
                                    None,
                                );
                            }
                        }
                        (tcp, addr)
                    }
                    Err(err) => {
                        warn!("Connection failed: {err}.");
                        continue;
                    }
                }
            },
            _ = notify_shutdown.notified() => {
                info!("Webserver is shutting down.");
                broadcast_shutdown.notify_waiters();
                break;
            }
        };

        debug!(address = ?remote_address, "Client connected.");

        let sender_ui = sender_ui.clone();
        let broadcast_shutdown = broadcast_shutdown.clone();
        let context = context.clone();
        let num_clients = num_clients.clone();
        let semaphore_websocket_shutdown = semaphore_websocket_shutdown.clone();
        let notify_disconnect = notify_disconnect.clone();
        let tls_acceptor = tls_acceptor.clone();

        tokio::task::spawn(async move {
            let Some(tls_acceptor) = tls_acceptor else {
                serve_http1(
                    TokioIo::new(tcp),
                    remote_address,
                    context,
                    sender_ui,
                    num_clients,
                    semaphore_websocket_shutdown,
                    notify_disconnect,
                    broadcast_shutdown,
                )
                .await;
                return;
            };

            // Same-port TLS/HTTP auto-detect: 0x16 is TLS Handshake ClientHello
            let mut first_byte = [0u8; 1];
            let peek_res = tokio::time::timeout(Duration::from_secs(5), tcp.peek(&mut first_byte)).await;
            let is_tls = match peek_res {
                Ok(Ok(1)) => first_byte[0] == 0x16,
                Ok(Ok(_)) => return,
                Ok(Err(err)) => {
                    debug!("Peek failed ({remote_address}): {err}.");
                    return;
                }
                Err(_) => {
                    debug!("Connection peek timed out ({remote_address}).");
                    return;
                }
            };

            if is_tls {
                match tokio::time::timeout(Duration::from_secs(10), tls_acceptor.accept(tcp)).await {
                    Ok(Ok(tls_stream)) => {
                        serve_http1(
                            TokioIo::new(tls_stream),
                            remote_address,
                            context,
                            sender_ui,
                            num_clients,
                            semaphore_websocket_shutdown,
                            notify_disconnect,
                            broadcast_shutdown,
                        )
                        .await;
                    }
                    Ok(Err(err)) => {
                        debug!("TLS handshake failed ({remote_address}): {err}.");
                    }
                    Err(_) => {
                        debug!("TLS handshake timed out ({remote_address}).");
                    }
                }
            } else {
                serve_http1(
                    TokioIo::new(tcp),
                    remote_address,
                    context,
                    sender_ui,
                    num_clients,
                    semaphore_websocket_shutdown,
                    notify_disconnect,
                    broadcast_shutdown,
                )
                .await;
            }
        });
    }

    semaphore_websocket_shutdown.add_permits(num_clients.load(Ordering::Relaxed));

    loop {
        let remaining_clients = num_clients.load(Ordering::Relaxed);
        if remaining_clients == 0 {
            break;
        } else {
            debug!("Waiting for remaining clients ({remaining_clients}) to disconnect.");
        }
        tokio::select! {
            _ = notify_disconnect.notified() => (),
            _ = tokio::time::sleep(Duration::from_secs(1)) => {
                semaphore_websocket_shutdown.add_permits(num_clients.load(Ordering::Relaxed));
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn test_format_bind_error_messages() {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 17010);
        let in_use = std::io::Error::new(std::io::ErrorKind::AddrInUse, "address in use");
        assert!(format_bind_error(addr, &in_use).contains("already in use"));

        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "os error 10013");
        assert!(format_bind_error(addr, &denied).contains("reserved or blocked"));
    }

    #[test]
    fn test_fnv1a_64_hex_and_etag_match() {
        let h1 = fnv1a_64_hex(b"body { color: red; }");
        let h2 = fnv1a_64_hex(b"body { color: blue; }");
        assert_eq!(h1.len(), 16);
        assert_ne!(h1, h2);
        let etag = format!("\"{h1}\"");
        assert!(etag_matches_header(Some(&etag), &etag));
        assert!(etag_matches_header(Some(&format!("W/{etag}")), &etag));
        assert!(etag_matches_header(Some(&format!("\"deadbeef\", {etag}")), &etag));
        assert!(etag_matches_header(Some("*"), &etag));
        assert!(!etag_matches_header(Some("\"other\""), &etag));
        assert!(!etag_matches_header(None, &etag));
    }

    #[test]
    fn test_static_asset_cache_headers_and_304() {
        let hash = fnv1a_64_hex(b"console.log(1);");
        let etag = format!("\"{hash}\"");

        let resp_imm = build_cached_response("console.log(1);", "text/javascript; charset=utf-8", &hash, true, None);
        assert_eq!(resp_imm.status(), StatusCode::OK);
        assert_eq!(resp_imm.headers().get(ETAG).unwrap(), etag.as_str());
        assert_eq!(
            resp_imm.headers().get(CACHE_CONTROL).unwrap(),
            "public, max-age=31536000, immutable"
        );

        let resp_reval = build_cached_response("console.log(1);", "text/javascript; charset=utf-8", &hash, false, None);
        assert_eq!(resp_reval.status(), StatusCode::OK);
        assert_eq!(resp_reval.headers().get(CACHE_CONTROL).unwrap(), "no-cache");

        let resp_304 = build_cached_response("console.log(1);", "text/javascript; charset=utf-8", &hash, true, Some(&etag));
        assert_eq!(resp_304.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(resp_304.headers().get(ETAG).unwrap(), etag.as_str());
    }

    #[test]
    fn test_index_template_renders_asset_versions() {
        let mut templates = Handlebars::new();
        templates.register_template_string("index", INDEX_HTML).unwrap();
        let ctx = IndexTemplateContext {
            log_level: "INFO".to_string(),
            style_version: "1122334455667788".to_string(),
            lib_version: "8877665544332211".to_string(),
        };
        let rendered = templates.render("index", &ctx).unwrap();
        assert!(rendered.contains("style.css?v=1122334455667788"));
        assert!(rendered.contains("lib.js?v=8877665544332211"));
        assert!(rendered.contains("run(\"INFO\")"));
        assert!(!rendered.contains("bg_canvas"));
        assert!(rendered.contains("id=\"active_area\""));
    }
}
