use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();

    println!("cargo:rerun-if-changed=ts/lib.ts");

    #[cfg(not(target_os = "windows"))]
    let mut tsc_command = Command::new("tsc");

    #[cfg(target_os = "windows")]
    let mut tsc_command = Command::new("cmd");
    #[cfg(target_os = "windows")]
    tsc_command.args(&["/c", "tsc"]);

    let js_needs_update = || -> Result<bool, Box<dyn std::error::Error>> {
        Ok(Path::new("ts/lib.ts").metadata()?.modified()?
            > Path::new("www/static/lib.js").metadata()?.modified()?)
    }()
    .unwrap_or(true);

    if js_needs_update {
        match tsc_command.status() {
            Err(err) => {
                println!("cargo:warning=Failed to call tsc: {}", err);
                std::process::exit(1);
            }
            Ok(status) => {
                if !status.success() {
                    match status.code() {
                        Some(code) => println!("cargo:warning=tsc failed with exitcode: {}", code),
                        None => println!("cargo:warning=tsc terminated by signal."),
                    };
                    std::process::exit(2);
                }
            }
        }
    }

    println!("cargo:rerun-if-changed=lib/error.h");
    println!("cargo:rerun-if-changed=lib/error.c");
    println!("cargo:rerun-if-changed=lib/log.h");
    println!("cargo:rerun-if-changed=lib/log.c");
    cc::Build::new().file("lib/error.c").compile("error");
    cc::Build::new().file("lib/log.c").compile("log");

    if target_os == "linux" {
        linux();
    }

    if target_os == "windows" {
        println!("cargo:rerun-if-changed=weylus.exe.manifest");
        println!("cargo:rustc-link-lib=dylib=ole32");
        println!("cargo:rustc-link-lib=dylib=shlwapi");
        println!("cargo:rustc-link-lib=dylib=comctl32");
        if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") {
            let manifest_path = Path::new(&manifest_dir).join("weylus.exe.manifest");
            if manifest_path.exists() {
                println!("cargo:rustc-link-arg-bin=weylus=/MANIFEST:EMBED");
                println!(
                    "cargo:rustc-link-arg-bin=weylus=/MANIFESTINPUT:{}",
                    manifest_path.display()
                );
            }
        }
        #[cfg(windows)]
        embed_windows_system_tablet_icon();
    }
}

#[cfg(windows)]
fn embed_windows_system_tablet_icon() {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;

    type HMODULE = *mut std::ffi::c_void;
    type HRSRC = *mut std::ffi::c_void;
    type HGLOBAL = *mut std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(lp_file_name: *const u16, h_file: HMODULE, dw_flags: u32) -> HMODULE;
        fn FreeLibrary(h_module: HMODULE) -> i32;
        fn FindResourceW(h_module: HMODULE, lp_name: *const u16, lp_type: *const u16) -> HRSRC;
        fn LoadResource(h_module: HMODULE, h_res_info: HRSRC) -> HGLOBAL;
        fn LockResource(h_res_data: HGLOBAL) -> *const u8;
        fn SizeofResource(h_module: HMODULE, h_res_info: HRSRC) -> u32;
    }

    const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x0000_0002;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const CANDIDATES: &[(&str, u16)] = &[
        ("ddores.dll", 2202),
        ("TabletPC.cpl", 10200),
        ("TabletPC.cpl", 10201),
    ];

    fn make_int_resource(id: u16) -> *const u16 {
        id as usize as *const u16
    }

    fn append_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]) {
        let data_size = data.len() as u32;
        let header_size: u32 = 32;
        out.extend_from_slice(&data_size.to_le_bytes());
        out.extend_from_slice(&header_size.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        out.extend_from_slice(&res_type.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        out.extend_from_slice(&res_id.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
        out.extend_from_slice(&0x1030u16.to_le_bytes()); // MemoryFlags: MOVEABLE|PURE|DISCARDABLE
        out.extend_from_slice(&0x0409u16.to_le_bytes()); // LanguageId: en-US
        out.extend_from_slice(&0u32.to_le_bytes()); // Version
        out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }

    let out_dir = match env::var("OUT_DIR") {
        Ok(d) => d,
        Err(_) => return,
    };

    for &(dll, group_id) in CANDIDATES {
        let wide: Vec<u16> = OsStr::new(dll)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let hmod = LoadLibraryExW(
                wide.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if hmod.is_null() {
                continue;
            }
            let grp_res = FindResourceW(hmod, make_int_resource(group_id), make_int_resource(RT_GROUP_ICON));
            if grp_res.is_null() {
                FreeLibrary(hmod);
                continue;
            }
            let grp_size = SizeofResource(hmod, grp_res) as usize;
            let grp_mem = LoadResource(hmod, grp_res);
            let grp_ptr = LockResource(grp_mem);
            if grp_ptr.is_null() || grp_size < 6 {
                FreeLibrary(hmod);
                continue;
            }

            let grp_bytes = std::slice::from_raw_parts(grp_ptr, grp_size);
            let count = u16::from_le_bytes([grp_bytes[4], grp_bytes[5]]) as usize;
            if count == 0 || grp_size < 6 + count * 14 {
                FreeLibrary(hmod);
                continue;
            }

            let mut res_buf: Vec<u8> = Vec::with_capacity(64 * 1024);
            // 32-byte Win32 RES header (null entry marking 32-bit format)
            res_buf.extend_from_slice(&[
                0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00,
                0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            ]);

            let mut new_group = Vec::with_capacity(6 + count * 14);
            new_group.extend_from_slice(&grp_bytes[0..6]);
            let mut valid_count: u16 = 0;

            for i in 0..count {
                let off = 6 + i * 14;
                let entry = &grp_bytes[off..off + 14];
                let orig_icon_id = u16::from_le_bytes([entry[12], entry[13]]);
                let icon_res = FindResourceW(hmod, make_int_resource(orig_icon_id), make_int_resource(RT_ICON));
                if icon_res.is_null() {
                    continue;
                }
                let icon_size = SizeofResource(hmod, icon_res) as usize;
                let icon_mem = LoadResource(hmod, icon_res);
                let icon_ptr = LockResource(icon_mem);
                if icon_ptr.is_null() || icon_size == 0 {
                    continue;
                }
                valid_count += 1;
                let icon_bytes = std::slice::from_raw_parts(icon_ptr, icon_size);
                append_res_entry(&mut res_buf, RT_ICON, valid_count, icon_bytes);

                new_group.extend_from_slice(&entry[0..12]);
                new_group.extend_from_slice(&valid_count.to_le_bytes());
            }

            FreeLibrary(hmod);

            if valid_count == 0 {
                continue;
            }
            new_group[4..6].copy_from_slice(&valid_count.to_le_bytes());
            append_res_entry(&mut res_buf, RT_GROUP_ICON, 1, &new_group);

            let res_path = Path::new(&out_dir).join("weylus_icon.res");
            if fs::write(&res_path, &res_buf).is_ok() {
                println!("cargo:rustc-link-arg-bin=weylus={}", res_path.display());
            }
            return;
        }
    }
    println!("cargo:warning=Could not extract Windows system tablet icon for executable resource");
}

fn linux() {
    println!("cargo:rerun-if-changed=lib/linux/uinput.c");
    println!("cargo:rerun-if-changed=lib/linux/xcapture.c");
    println!("cargo:rerun-if-changed=lib/linux/xhelper.c");
    println!("cargo:rerun-if-changed=lib/linux/xhelper.h");

    cc::Build::new()
        .file("lib/linux/uinput.c")
        .file("lib/linux/xcapture.c")
        .file("lib/linux/xhelper.c")
        .compile("linux");

    println!("cargo:rustc-link-lib=X11");
    println!("cargo:rustc-link-lib=Xext");
    println!("cargo:rustc-link-lib=Xrandr");
    println!("cargo:rustc-link-lib=Xfixes");
    println!("cargo:rustc-link-lib=Xcomposite");
    println!("cargo:rustc-link-lib=Xi");
}
