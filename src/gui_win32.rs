use std::collections::VecDeque;
use std::ffi::OsStr;
use std::net::{IpAddr, Ipv4Addr};
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use tracing::{error, info};

use winapi::shared::minwindef::{BOOL, DWORD, HINSTANCE, LPARAM, LRESULT, UINT, WPARAM};
use winapi::shared::windef::{COLORREF, HBRUSH, HFONT, HICON, HWND, RECT};
use winapi::um::commctrl::{
    InitCommonControlsEx, ICC_LINK_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, NMLINK,
    NM_CLICK, NM_RETURN,
};
use winapi::um::libloaderapi::{
    FreeLibrary, GetModuleHandleW, GetProcAddress, LoadLibraryExW, LoadLibraryW,
};
use winapi::um::shellapi::ShellExecuteW;
use winapi::um::winbase::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use winapi::um::wingdi::{
    CreateFontIndirectW, CreateFontW, CreateSolidBrush, DeleteObject, GetDeviceCaps,
    SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, FF_MODERN, FW_NORMAL, LOGFONTW, LOGPIXELSX, OUT_DEFAULT_PRECIS,
    RGB, TRANSPARENT,
};
use winapi::um::winuser::*;

use crate::config::{write_config, Config, LogLevel};
use crate::web::Web2UiMessage;
use crate::weylus::Weylus;

// Control IDs
const ID_EDIT_ACCESS_CODE: i32 = 1001;
const ID_EDIT_BIND_ADDR: i32 = 1002;
const ID_EDIT_PORT: i32 = 1003;
const ID_COMBO_LOG_LEVEL: i32 = 1004;
const ID_CHECK_AUTO_START: i32 = 1005;
const ID_CHECK_ENABLE_LOG: i32 = 1006;
const ID_BTN_TOGGLE: i32 = 1007;
const ID_LINK_UPSTREAM: i32 = 1008;
const ID_LINK_FORK: i32 = 1009;
const ID_QR_CANVAS: i32 = 1010;
const ID_EDIT_URL: i32 = 1011;
const ID_BTN_COPY: i32 = 1012;
const ID_STATIC_STATUS: i32 = 1013;
const ID_RICHEDIT_LOG: i32 = 1014;
const ID_COMBO_PROTOCOL: i32 = 1015;
const ID_BTN_CA_QR: i32 = 1016;

// Custom window messages & timers
const WM_APP_LOG_LINE: UINT = WM_APP + 1;
const WM_APP_STATUS: UINT = WM_APP + 2;
const TIMER_COPY_RESET: usize = 1;

// RichEdit / Edit messages & constants not exposed in winapi 0.3.9
const EM_SETCUEBANNER: UINT = 0x1501;
const EM_SETBKGNDCOLOR: UINT = WM_USER + 67;
const EM_SETCHARFORMAT: UINT = WM_USER + 68;
const EM_EXSETSEL: UINT = WM_USER + 55;
const EM_SCROLLCARET_MSG: UINT = 0x00B7;
const SCF_SELECTION: WPARAM = 0x0001;
const CFM_BOLD: DWORD = 0x0000_0001;
const CFM_COLOR: DWORD = 0x4000_0000;
const CFE_BOLD: DWORD = 0x0000_0001;
const CF_UNICODETEXT_FMT: UINT = 13;

// Logical client dimensions (at 96 DPI)
const CLIENT_W: i32 = 560;
const CLIENT_H_COMPACT: i32 = 308;
const CLIENT_H_EXPANDED: i32 = 540;
const CLIENT_H_MIN_EXPANDED: i32 = 434;

#[repr(C)]
struct CharRange {
    cp_min: i32,
    cp_max: i32,
}

#[repr(C)]
struct CharFormat2W {
    cb_size: UINT,
    dw_mask: DWORD,
    dw_effects: DWORD,
    y_height: i32,
    y_offset: i32,
    cr_text_color: COLORREF,
    b_char_set: u8,
    b_pitch_and_family: u8,
    sz_face_name: [u16; 32],
    w_weight: u16,
    s_spacing: i16,
    cr_back_color: COLORREF,
    lcid: u32,
    dw_cookie: DWORD,
    s_style: i16,
    w_kerning: u16,
    b_underline_type: u8,
    b_animation: u8,
    b_rev_author: u8,
    b_underline_color: u8,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn scale(px: i32, dpi: u32) -> i32 {
    (px * dpi as i32 + 48) / 96
}

fn get_window_dpi(hwnd: HWND) -> u32 {
    unsafe {
        let user32 = GetModuleHandleW(to_wide("user32.dll").as_ptr());
        if !user32.is_null() {
            let proc = GetProcAddress(user32, b"GetDpiForWindow\0".as_ptr() as *const i8);
            if !proc.is_null() {
                let func: extern "system" fn(HWND) -> UINT = std::mem::transmute(proc);
                let dpi = func(hwnd);
                if dpi > 0 {
                    return dpi;
                }
            }
        }
        let hdc = GetDC(hwnd);
        let dpi = if !hdc.is_null() {
            let d = GetDeviceCaps(hdc, LOGPIXELSX) as u32;
            ReleaseDC(hwnd, hdc);
            d
        } else {
            96
        };
        if dpi > 0 { dpi } else { 96 }
    }
}

fn create_ui_font(dpi: u32) -> HFONT {
    unsafe {
        let mut ncm: NONCLIENTMETRICSW = std::mem::zeroed();
        ncm.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as UINT;
        if SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            ncm.cbSize,
            &mut ncm as *mut _ as *mut _,
            0,
        ) != 0
        {
            let mut lf: LOGFONTW = ncm.lfMessageFont;
            // lfMessageFont is usually at system DPI; normalize explicitly to target window DPI (9pt)
            lf.lfHeight = -((9 * dpi as i32 + 36) / 72);
            lf.lfQuality = CLEARTYPE_QUALITY as u8;
            let f = CreateFontIndirectW(&lf);
            if !f.is_null() {
                return f;
            }
        }
        let face = to_wide("Segoe UI");
        CreateFontW(
            -((9 * dpi as i32 + 36) / 72),
            0,
            0,
            0,
            FW_NORMAL,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH,
            face.as_ptr(),
        )
    }
}

// Windows native graphics tablet / pen icon resources (in priority order)
const SYSTEM_TABLET_ICONS: &[(&str, u16)] = &[
    ("ddores.dll", 2202),    // Windows 10/11 modern graphics tablet + pen
    ("TabletPC.cpl", 10200), // Classic Tablet PC display + pen fallback
    ("TabletPC.cpl", 10201), // Classic stylus pen fallback
];

fn load_system_tablet_icon(size: i32) -> Option<HICON> {
    const LOAD_LIBRARY_AS_DATAFILE: DWORD = 0x0000_0002;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: DWORD = 0x0000_0800;
    let sz = size.max(16);
    unsafe {
        for &(dll, res_id) in SYSTEM_TABLET_ICONS {
            let wide_dll = to_wide(dll);
            let hmod = LoadLibraryExW(
                wide_dll.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if hmod.is_null() {
                continue;
            }
            let hicon = LoadImageW(
                hmod,
                MAKEINTRESOURCEW(res_id),
                IMAGE_ICON,
                sz,
                sz,
                0,
            ) as HICON;
            FreeLibrary(hmod);
            if !hicon.is_null() {
                return Some(hicon);
            }
        }
    }
    None
}

fn create_mono_font(dpi: u32) -> HFONT {
    unsafe {
        let face = to_wide("Consolas");
        CreateFontW(
            -((9 * dpi as i32 + 36) / 72),
            0,
            0,
            0,
            FW_NORMAL,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH | FF_MODERN) as DWORD,
            face.as_ptr(),
        )
    }
}

fn get_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn set_window_text(hwnd: HWND, text: &str) {
    unsafe {
        let w = to_wide(text);
        SetWindowTextW(hwnd, w.as_ptr());
    }
}

fn open_url(url: &str) {
    let op = to_wide("open");
    let u = to_wide(url);
    unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            u.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

fn copy_to_clipboard(hwnd: HWND, text: &str) -> bool {
    let wide = to_wide(text);
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT_FMT, hmem);
        }
        CloseClipboard();
        true
    }
}

fn confirm_dialog(hwnd: HWND, title: &str, message: &str) -> bool {
    let t = to_wide(title);
    let m = to_wide(message);
    unsafe {
        MessageBoxW(
            hwnd,
            m.as_ptr(),
            t.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

fn show_error_dialog(hwnd: HWND, title: &str, message: &str) {
    let t = to_wide(title);
    let m = to_wide(message);
    unsafe {
        MessageBoxW(hwnd, m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

fn get_lan_ip(bind_addr: IpAddr) -> IpAddr {
    if !bind_addr.is_unspecified() {
        return bind_addr;
    }
    if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = socket.local_addr() {
                let ip = addr.ip();
                if !ip.is_loopback() && !ip.is_unspecified() {
                    return ip;
                }
            }
        }
    }
    IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))
}

#[derive(Clone)]
struct QrMatrix {
    width: usize,
    modules: Vec<bool>, // true = dark
}

impl QrMatrix {
    fn from_url(url: &str) -> Option<Self> {
        let code = qrcode::QrCode::new(url).ok()?;
        let width = code.width();
        let colors = code.to_colors();
        let modules = colors
            .into_iter()
            .map(|c| c == qrcode::Color::Dark)
            .collect();
        Some(Self { width, modules })
    }
}

enum StatusKind {
    Stopped,
    Running,
    Connected(String),
    Error(String),
}

struct AppState {
    hwnd: HWND,
    dpi: u32,
    ui_font: HFONT,
    mono_font: HFONT,
    bg_brush: HBRUSH,
    icon_big: HICON,
    icon_small: HICON,

    // Controls
    lbl_access_code: HWND,
    edit_access_code: HWND,
    lbl_bind_addr: HWND,
    edit_bind_addr: HWND,
    lbl_port: HWND,
    edit_port: HWND,
    lbl_protocol: HWND,
    combo_protocol: HWND,
    btn_ca_qr: HWND,
    lbl_log_level: HWND,
    combo_log_level: HWND,
    check_auto_start: HWND,
    check_enable_log: HWND,
    btn_toggle: HWND,
    sep_line: HWND,
    link_upstream: HWND,
    link_fork: HWND,

    qr_canvas: HWND,
    edit_url: HWND,
    btn_copy: HWND,
    static_status: HWND,
    richedit_log: HWND,
    is_richedit: bool,

    // Logic state
    config: Config,
    weylus: Weylus,
    is_running: bool,
    status_color: COLORREF,
    current_url: String,
    ca_cert_url: String,
    showing_ca_qr: bool,
    qr_data: Option<QrMatrix>,

    // Shared queues for cross-thread PostMessageW
    log_enabled: Arc<AtomicBool>,
    log_queue: Arc<Mutex<VecDeque<String>>>,
    log_post_pending: Arc<AtomicBool>,
    status_queue: Arc<Mutex<VecDeque<StatusKind>>>,
}

impl AppState {
    fn outer_size_for_client(&self, client_w: i32, client_h: i32) -> (i32, i32) {
        let style = unsafe { GetWindowLongW(self.hwnd, GWL_STYLE) as DWORD };
        let ex_style = unsafe { GetWindowLongW(self.hwnd, GWL_EXSTYLE) as DWORD };
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: scale(client_w, self.dpi),
            bottom: scale(client_h, self.dpi),
        };
        unsafe {
            let user32 = GetModuleHandleW(to_wide("user32.dll").as_ptr());
            let mut adjusted = false;
            if !user32.is_null() {
                let proc =
                    GetProcAddress(user32, b"AdjustWindowRectExForDpi\0".as_ptr() as *const i8);
                if !proc.is_null() {
                    let func: extern "system" fn(*mut RECT, DWORD, BOOL, DWORD, UINT) -> BOOL =
                        std::mem::transmute(proc);
                    if func(&mut rc, style, 0, ex_style, self.dpi) != 0 {
                        adjusted = true;
                    }
                }
            }
            if !adjusted {
                AdjustWindowRectEx(&mut rc, style, 0, ex_style);
            }
        }
        (rc.right - rc.left, rc.bottom - rc.top)
    }

    fn apply_window_icons(&mut self) {
        let big_size = scale(32, self.dpi);
        let small_size = scale(16, self.dpi);
        if let Some(new_big) = load_system_tablet_icon(big_size) {
            let old_big = self.icon_big;
            self.icon_big = new_big;
            unsafe {
                SendMessageW(self.hwnd, WM_SETICON, ICON_BIG as WPARAM, new_big as LPARAM);
                if !old_big.is_null() {
                    DestroyIcon(old_big);
                }
            }
        }
        if let Some(new_small) = load_system_tablet_icon(small_size) {
            let old_small = self.icon_small;
            self.icon_small = new_small;
            unsafe {
                SendMessageW(
                    self.hwnd,
                    WM_SETICON,
                    ICON_SMALL as WPARAM,
                    new_small as LPARAM,
                );
                if !old_small.is_null() {
                    DestroyIcon(old_small);
                }
            }
        }
    }

    fn apply_fonts(&self) {
        let ui_controls = [
            self.lbl_access_code,
            self.edit_access_code,
            self.lbl_bind_addr,
            self.edit_bind_addr,
            self.lbl_port,
            self.edit_port,
            self.lbl_protocol,
            self.combo_protocol,
            self.btn_ca_qr,
            self.lbl_log_level,
            self.combo_log_level,
            self.check_auto_start,
            self.check_enable_log,
            self.btn_toggle,
            self.link_upstream,
            self.link_fork,
            self.edit_url,
            self.btn_copy,
            self.static_status,
        ];
        unsafe {
            for h in ui_controls {
                if !h.is_null() {
                    SendMessageW(h, WM_SETFONT, self.ui_font as WPARAM, 1);
                }
            }
            if !self.richedit_log.is_null() {
                SendMessageW(self.richedit_log, WM_SETFONT, self.mono_font as WPARAM, 1);
            }
        }
    }

    fn layout_controls(&self) {
        let d = self.dpi;
        let mv = |h: HWND, x: i32, y: i32, w: i32, hh: i32| unsafe {
            if !h.is_null() {
                MoveWindow(h, scale(x, d), scale(y, d), scale(w, d), scale(hh, d), 1);
            }
        };

        // Left column: pinned exact coordinates (fits cleanly inside 560x308 compact frame)
        mv(self.lbl_access_code, 16, 18, 86, 24);
        mv(self.edit_access_code, 108, 18, 182, 24);

        mv(self.lbl_bind_addr, 16, 48, 86, 24);
        mv(self.edit_bind_addr, 108, 48, 182, 24);

        mv(self.lbl_port, 16, 78, 86, 24);
        mv(self.edit_port, 108, 78, 182, 24);

        mv(self.lbl_protocol, 16, 108, 86, 24);
        mv(self.combo_protocol, 108, 108, 114, 120);
        mv(self.btn_ca_qr, 228, 108, 62, 24);

        mv(self.lbl_log_level, 16, 138, 86, 24);
        mv(self.combo_log_level, 108, 138, 182, 160);

        mv(self.check_auto_start, 108, 170, 92, 22);
        mv(self.check_enable_log, 206, 170, 90, 22);

        mv(self.btn_toggle, 108, 198, 182, 30);

        mv(self.sep_line, 16, 238, 274, 2);
        mv(self.link_upstream, 16, 248, 286, 20);
        mv(self.link_fork, 16, 270, 286, 20);

        // Right column: QR box flush with URL/Copy/Status right edge (x = 324..544, 16px right margin)
        mv(self.qr_canvas, 324, 18, 220, 220);
        mv(self.edit_url, 324, 246, 156, 24);
        mv(self.btn_copy, 486, 246, 58, 24);
        mv(self.static_status, 324, 276, 220, 20);

        self.layout_log_only();
    }

    fn layout_log_only(&self) {
        if self.richedit_log.is_null() {
            return;
        }
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(self.hwnd, &mut rc) };
        let cw = rc.right - rc.left;
        let ch = rc.bottom - rc.top;
        let x = scale(16, self.dpi);
        let y = scale(308, self.dpi);
        let w = (cw - scale(32, self.dpi)).max(scale(100, self.dpi));
        let h = (ch - scale(324, self.dpi)).max(scale(60, self.dpi));
        unsafe {
            MoveWindow(self.richedit_log, x, y, w, h, 1);
        }
    }

    fn set_status(&mut self, kind: StatusKind) {
        let (text, color) = match kind {
            StatusKind::Stopped => ("● Server Stopped".to_string(), RGB(115, 115, 125)),
            StatusKind::Running => ("● Running: Ready for Tablet".to_string(), RGB(37, 99, 235)),
            StatusKind::Connected(addr) => {
                (format!("● Connected: {}", addr), RGB(22, 163, 74))
            }
            StatusKind::Error(msg) => (format!("● Error: {}", msg), RGB(220, 38, 38)),
        };
        self.status_color = color;
        set_window_text(self.static_status, &text);
        unsafe {
            InvalidateRect(self.static_status, null(), 1);
        }
    }

    fn append_log_line(&self, line: &str) {
        if self.richedit_log.is_null() || !self.config.enable_log {
            return;
        }
        // Normalize LF to CRLF for Win32 edit controls
        let normalized = if line.contains('\n') && !line.contains("\r\n") {
            line.replace('\n', "\r\n")
        } else {
            line.to_string()
        };
        let wide = to_wide(&normalized);

        unsafe {
            // Trim buffer if it grows very large (> 120,000 chars)
            let total_len = GetWindowTextLengthW(self.richedit_log);
            if total_len > 120_000 {
                if self.is_richedit {
                    let mut trim_range = CharRange {
                        cp_min: 0,
                        cp_max: 40_000,
                    };
                    SendMessageW(
                        self.richedit_log,
                        EM_EXSETSEL,
                        0,
                        &mut trim_range as *mut _ as LPARAM,
                    );
                    let empty = [0u16];
                    SendMessageW(
                        self.richedit_log,
                        EM_REPLACESEL as UINT,
                        0,
                        empty.as_ptr() as LPARAM,
                    );
                } else {
                    SendMessageW(self.richedit_log, EM_SETSEL as UINT, 0, 40_000);
                    let empty = [0u16];
                    SendMessageW(
                        self.richedit_log,
                        EM_REPLACESEL as UINT,
                        0,
                        empty.as_ptr() as LPARAM,
                    );
                }
            }

            if self.is_richedit {
                let mut end_range = CharRange {
                    cp_min: -1,
                    cp_max: -1,
                };
                SendMessageW(
                    self.richedit_log,
                    EM_EXSETSEL,
                    0,
                    &mut end_range as *mut _ as LPARAM,
                );

                let (color, bold) = if line.contains("ERROR") || line.contains("error") {
                    (RGB(248, 113, 113), true)
                } else if line.contains("WARN") || line.contains("warn") {
                    (RGB(251, 191, 36), true)
                } else if line.contains("DEBUG") || line.contains("debug") {
                    (RGB(96, 165, 250), true)
                } else if line.contains("TRACE") || line.contains("trace") {
                    (RGB(167, 139, 250), false)
                } else if line.contains("INFO") || line.contains("info") {
                    (RGB(74, 222, 128), false)
                } else {
                    (RGB(228, 228, 231), false)
                };

                let mut cf: CharFormat2W = std::mem::zeroed();
                cf.cb_size = std::mem::size_of::<CharFormat2W>() as UINT;
                cf.dw_mask = CFM_COLOR | CFM_BOLD;
                cf.dw_effects = if bold { CFE_BOLD } else { 0 };
                cf.cr_text_color = color;
                SendMessageW(
                    self.richedit_log,
                    EM_SETCHARFORMAT,
                    SCF_SELECTION,
                    &mut cf as *mut _ as LPARAM,
                );
                SendMessageW(
                    self.richedit_log,
                    EM_REPLACESEL as UINT,
                    0,
                    wide.as_ptr() as LPARAM,
                );
                SendMessageW(self.richedit_log, EM_SCROLLCARET_MSG, 0, 0);
            } else {
                let len = GetWindowTextLengthW(self.richedit_log);
                SendMessageW(
                    self.richedit_log,
                    EM_SETSEL as UINT,
                    len as WPARAM,
                    len as LPARAM,
                );
                SendMessageW(
                    self.richedit_log,
                    EM_REPLACESEL as UINT,
                    0,
                    wide.as_ptr() as LPARAM,
                );
            }
        }
    }

    fn flush_logs(&self) {
        self.log_post_pending.store(false, Ordering::SeqCst);
        let mut drained = Vec::new();
        if let Ok(mut q) = self.log_queue.lock() {
            while let Some(line) = q.pop_front() {
                drained.push(line);
            }
        }
        for line in drained {
            self.append_log_line(&line);
        }
    }

    fn toggle_log_panel(&mut self, enabled: bool) {
        self.config.enable_log = enabled;
        self.log_enabled.store(enabled, Ordering::Relaxed);
        write_config(&self.config);

        unsafe {
            if enabled {
                let (ow, oh) = self.outer_size_for_client(CLIENT_W, CLIENT_H_EXPANDED);
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    ow,
                    oh,
                    SWP_NOMOVE | SWP_NOZORDER,
                );
                ShowWindow(self.richedit_log, SW_SHOW);
                self.layout_controls();
            } else {
                set_window_text(self.richedit_log, "");
                if let Ok(mut q) = self.log_queue.lock() {
                    q.clear();
                }
                ShowWindow(self.richedit_log, SW_HIDE);
                let (ow, oh) = self.outer_size_for_client(CLIENT_W, CLIENT_H_COMPACT);
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    ow,
                    oh,
                    SWP_NOMOVE | SWP_NOZORDER,
                );
                self.layout_controls();
            }
        }
    }

    fn on_log_level_changed(&mut self) {
        let idx = unsafe { SendMessageW(self.combo_log_level, CB_GETCURSEL, 0, 0) as i32 };
        if idx >= 0 {
            let level = LogLevel::from_index(idx);
            self.config.log_level = level;
            crate::log::set_log_level(level);
            write_config(&self.config);
            info!("Log level changed to {}", level.name());
        }
    }

    fn on_protocol_changed(&mut self) {
        let idx = unsafe { SendMessageW(self.combo_protocol, CB_GETCURSEL, 0, 0) as i32 };
        if idx >= 0 {
            self.config.enable_https = idx == 0;
            write_config(&self.config);
            info!(
                "Protocol changed to {}",
                if self.config.enable_https { "HTTPS" } else { "HTTP" }
            );
        }
    }

    fn toggle_ca_qr(&mut self) {
        if !self.is_running || !self.config.enable_https || self.ca_cert_url.is_empty() {
            return;
        }
        self.showing_ca_qr = !self.showing_ca_qr;
        let display_url = if self.showing_ca_qr {
            set_window_text(self.btn_ca_qr, "Back QR");
            &self.ca_cert_url
        } else {
            set_window_text(self.btn_ca_qr, "CA Cert");
            &self.current_url
        };
        self.qr_data = QrMatrix::from_url(display_url);
        set_window_text(self.edit_url, display_url);
        unsafe {
            InvalidateRect(self.qr_canvas, null(), 1);
        }
    }

    fn active_display_url(&self) -> &str {
        if self.showing_ca_qr && !self.ca_cert_url.is_empty() {
            &self.ca_cert_url
        } else {
            &self.current_url
        }
    }

    fn on_auto_start_changed(&mut self) {
        let checked = unsafe { SendMessageW(self.check_auto_start, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
        self.config.auto_start = checked;
        write_config(&self.config);
    }

    fn start_or_stop(&mut self, ask_confirm: bool) {
        if !self.is_running {
            let access_str = get_window_text(self.edit_access_code);
            let bind_str = get_window_text(self.edit_bind_addr);
            let port_str = get_window_text(self.edit_port);

            let bind_addr: IpAddr = match bind_str.trim().parse() {
                Ok(ip) => ip,
                Err(err) => {
                    let msg = format!("Invalid bind address '{}': {}", bind_str, err);
                    error!("{}", msg);
                    self.set_status(StatusKind::Error("Invalid bind address".to_string()));
                    show_error_dialog(self.hwnd, "Cannot Start Server", &msg);
                    return;
                }
            };
            let web_port: u16 = match port_str.trim().parse() {
                Ok(p) => p,
                Err(err) => {
                    let msg = format!("Invalid port '{}': {}", port_str, err);
                    error!("{}", msg);
                    self.set_status(StatusKind::Error("Invalid port".to_string()));
                    show_error_dialog(self.hwnd, "Cannot Start Server", &msg);
                    return;
                }
            };

            self.config.access_code = if access_str.is_empty() {
                None
            } else {
                Some(access_str)
            };
            self.config.bind_address = bind_addr;
            self.config.web_port = web_port;
            let proto_idx = unsafe { SendMessageW(self.combo_protocol, CB_GETCURSEL, 0, 0) as i32 };
            if proto_idx >= 0 {
                self.config.enable_https = proto_idx == 0;
            }
            self.config.auto_start =
                unsafe { SendMessageW(self.check_auto_start, BM_GETCHECK, 0, 0) }
                    == BST_CHECKED as isize;
            self.config.enable_log =
                unsafe { SendMessageW(self.check_enable_log, BM_GETCHECK, 0, 0) }
                    == BST_CHECKED as isize;
            let lvl_idx = unsafe { SendMessageW(self.combo_log_level, CB_GETCURSEL, 0, 0) as i32 };
            if lvl_idx >= 0 {
                self.config.log_level = LogLevel::from_index(lvl_idx);
            }

            let hwnd_val = self.hwnd as usize;
            let status_queue = self.status_queue.clone();

            if let Err(err_msg) = self.weylus.start(&self.config, move |msg| match msg {
                Web2UiMessage::ClientConnected(client_info) => {
                    if let Ok(mut q) = status_queue.lock() {
                        q.push_back(StatusKind::Connected(client_info));
                    }
                    unsafe { PostMessageW(hwnd_val as HWND, WM_APP_STATUS, 0, 0) };
                }
                Web2UiMessage::ClientDisconnected => {
                    if let Ok(mut q) = status_queue.lock() {
                        q.push_back(StatusKind::Running);
                    }
                    unsafe { PostMessageW(hwnd_val as HWND, WM_APP_STATUS, 0, 0) };
                }
                Web2UiMessage::UInputInaccessible => {}
            }) {
                self.set_status(StatusKind::Error(format!(
                    "Port {} unavailable",
                    self.config.web_port
                )));
                show_error_dialog(
                    self.hwnd,
                    "Cannot Start Server",
                    &format!("Failed to start Weylus server:\n\n{}", err_msg),
                );
                return;
            }

            self.is_running = true;
            write_config(&self.config);

            let lan_ip = get_lan_ip(self.config.bind_address);
            let scheme = if self.config.enable_https { "https" } else { "http" };
            let mut query_suffix = String::new();
            if let Some(code) = &self.config.access_code {
                query_suffix.push_str("?access_code=");
                query_suffix.push_str(
                    &percent_encoding::utf8_percent_encode(
                        code,
                        percent_encoding::NON_ALPHANUMERIC,
                    )
                    .to_string(),
                );
            }
            let url_string = format!("{}://{}:{}{}", scheme, lan_ip, self.config.web_port, query_suffix);
            let ca_setup_url = if self.config.enable_https {
                format!("http://{}:{}/cert{}", lan_ip, self.config.web_port, query_suffix)
            } else {
                String::new()
            };

            self.current_url = url_string.clone();
            self.ca_cert_url = ca_setup_url.clone();
            self.showing_ca_qr = false;
            self.qr_data = QrMatrix::from_url(&url_string);
            set_window_text(self.edit_url, &url_string);
            set_window_text(self.btn_toggle, "Stop");
            set_window_text(self.btn_ca_qr, "CA Cert");
            self.set_status(StatusKind::Running);
            unsafe {
                EnableWindow(self.edit_access_code, 0);
                EnableWindow(self.edit_bind_addr, 0);
                EnableWindow(self.edit_port, 0);
                EnableWindow(self.combo_protocol, 0);
                EnableWindow(self.btn_ca_qr, if self.config.enable_https { 1 } else { 0 });
                InvalidateRect(self.qr_canvas, null(), 1);
            }
            info!("Weylus Graphics Tablet server started on {}", url_string);
            if self.config.enable_https {
                info!(
                    "iPad HTTPS CA setup (install once, or click 'CA Cert'): {}",
                    ca_setup_url
                );
            }
        } else {
            if ask_confirm
                && !confirm_dialog(
                    self.hwnd,
                    "Stop Server Confirmation",
                    "Server is currently running. Are you sure you want to stop it?",
                )
            {
                return;
            }
            self.weylus.stop();
            self.is_running = false;
            self.current_url.clear();
            self.ca_cert_url.clear();
            self.showing_ca_qr = false;
            self.qr_data = None;
            set_window_text(self.edit_url, "");
            set_window_text(self.btn_toggle, "Start");
            set_window_text(self.btn_ca_qr, "CA Cert");
            self.set_status(StatusKind::Stopped);
            unsafe {
                EnableWindow(self.edit_access_code, 1);
                EnableWindow(self.edit_bind_addr, 1);
                EnableWindow(self.edit_port, 1);
                EnableWindow(self.combo_protocol, 1);
                EnableWindow(self.btn_ca_qr, 0);
                InvalidateRect(self.qr_canvas, null(), 1);
            }
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        if self.is_running {
            self.weylus.stop();
            self.is_running = false;
        }
        unsafe {
            if !self.ui_font.is_null() {
                DeleteObject(self.ui_font as *mut _);
            }
            if !self.mono_font.is_null() {
                DeleteObject(self.mono_font as *mut _);
            }
            if !self.bg_brush.is_null() {
                DeleteObject(self.bg_brush as *mut _);
            }
            if !self.icon_big.is_null() {
                DestroyIcon(self.icon_big);
            }
            if !self.icon_small.is_null() {
                DestroyIcon(self.icon_small);
            }
        }
    }
}

unsafe extern "system" fn qr_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);

            let white_brush = CreateSolidBrush(RGB(255, 255, 255));
            let border_brush = CreateSolidBrush(RGB(205, 205, 212));
            FillRect(hdc, &rc, white_brush);
            FrameRect(hdc, &rc, border_brush);

            let parent = GetParent(hwnd);
            let state_ptr = GetWindowLongPtrW(parent, GWLP_USERDATA) as *const AppState;
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                if let Some(qr) = &state.qr_data {
                    let quiet = 2usize;
                    let total_mods = qr.width + quiet * 2;
                    let avail_w = (rc.right - rc.left - 8).max(1) as usize;
                    let avail_h = (rc.bottom - rc.top - 8).max(1) as usize;
                    let cell = (avail_w.min(avail_h) / total_mods).max(1);
                    let qr_px = cell * total_mods;
                    let origin_x = rc.left + ((rc.right - rc.left) - qr_px as i32) / 2;
                    let origin_y = rc.top + ((rc.bottom - rc.top) - qr_px as i32) / 2;

                    let black_brush = CreateSolidBrush(RGB(18, 18, 22));
                    for y in 0..qr.width {
                        for x in 0..qr.width {
                            if qr.modules[y * qr.width + x] {
                                let left = origin_x + ((x + quiet) * cell) as i32;
                                let top = origin_y + ((y + quiet) * cell) as i32;
                                let mod_rc = RECT {
                                    left,
                                    top,
                                    right: left + cell as i32,
                                    bottom: top + cell as i32,
                                };
                                FillRect(hdc, &mod_rc, black_brush);
                            }
                        }
                    }
                    DeleteObject(black_brush as *mut _);
                } else {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    SetTextColor(hdc, RGB(140, 140, 150));
                    let old_font = SelectObject(hdc, state.ui_font as *mut _);
                    let hint = to_wide("Start server to show QR");
                    let mut text_rc = rc;
                    DrawTextW(
                        hdc,
                        hint.as_ptr(),
                        -1,
                        &mut text_rc,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    SelectObject(hdc, old_font);
                }
            }

            DeleteObject(white_brush as *mut _);
            DeleteObject(border_brush as *mut _);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;

    match msg {
        WM_GETMINMAXINFO => {
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                let mmi = &mut *(lparam as *mut MINMAXINFO);
                let (ow, compact_h) = state.outer_size_for_client(CLIENT_W, CLIENT_H_COMPACT);
                mmi.ptMinTrackSize.x = ow;
                mmi.ptMaxTrackSize.x = ow;
                if state.config.enable_log {
                    let (_, min_exp_h) =
                        state.outer_size_for_client(CLIENT_W, CLIENT_H_MIN_EXPANDED);
                    mmi.ptMinTrackSize.y = min_exp_h;
                    mmi.ptMaxTrackSize.y = 4096;
                } else {
                    mmi.ptMinTrackSize.y = compact_h;
                    mmi.ptMaxTrackSize.y = compact_h;
                }
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SIZE => {
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                state.layout_log_only();
            }
            0
        }
        WM_DPICHANGED => {
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                let new_dpi = (wparam & 0xFFFF) as u32;
                if new_dpi > 0 {
                    state.dpi = new_dpi;
                    let old_ui = state.ui_font;
                    let old_mono = state.mono_font;
                    state.ui_font = create_ui_font(new_dpi);
                    state.mono_font = create_mono_font(new_dpi);
                    state.apply_fonts();
                    state.apply_window_icons();
                    if !old_ui.is_null() {
                        DeleteObject(old_ui as *mut _);
                    }
                    if !old_mono.is_null() {
                        DeleteObject(old_mono as *mut _);
                    }
                    let suggested = &*(lparam as *const RECT);
                    let target_h = if state.config.enable_log {
                        CLIENT_H_EXPANDED
                    } else {
                        CLIENT_H_COMPACT
                    };
                    let (ow, oh) = state.outer_size_for_client(CLIENT_W, target_h);
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        suggested.left,
                        suggested.top,
                        ow,
                        oh,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    state.layout_controls();
                    InvalidateRect(state.qr_canvas, null(), 1);
                }
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                let ctrl = lparam as HWND;
                let hdc = wparam as winapi::shared::windef::HDC;
                if ctrl == state.static_status {
                    SetTextColor(hdc, state.status_color);
                    SetBkMode(hdc, TRANSPARENT as i32);
                    return state.bg_brush as LRESULT;
                }
                if ctrl == state.lbl_access_code
                    || ctrl == state.lbl_bind_addr
                    || ctrl == state.lbl_port
                    || ctrl == state.lbl_protocol
                    || ctrl == state.lbl_log_level
                {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    return state.bg_brush as LRESULT;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                let ctrl_id = (wparam & 0xFFFF) as i32;
                let notify_code = ((wparam >> 16) & 0xFFFF) as WORD;

                match ctrl_id {
                    ID_BTN_TOGGLE if notify_code == BN_CLICKED => {
                        state.start_or_stop(true);
                        return 0;
                    }
                    ID_CHECK_ENABLE_LOG if notify_code == BN_CLICKED => {
                        let checked =
                            SendMessageW(state.check_enable_log, BM_GETCHECK, 0, 0)
                                == BST_CHECKED as isize;
                        state.toggle_log_panel(checked);
                        return 0;
                    }
                    ID_CHECK_AUTO_START if notify_code == BN_CLICKED => {
                        state.on_auto_start_changed();
                        return 0;
                    }
                    ID_COMBO_LOG_LEVEL if notify_code == CBN_SELCHANGE => {
                        state.on_log_level_changed();
                        return 0;
                    }
                    ID_COMBO_PROTOCOL if notify_code == CBN_SELCHANGE => {
                        state.on_protocol_changed();
                        return 0;
                    }
                    ID_BTN_CA_QR if notify_code == BN_CLICKED => {
                        state.toggle_ca_qr();
                        return 0;
                    }
                    ID_BTN_COPY if notify_code == BN_CLICKED => {
                        let url = state.active_display_url().to_string();
                        if !url.is_empty() && copy_to_clipboard(hwnd, &url) {
                            set_window_text(state.btn_copy, "Copied!");
                            SetTimer(hwnd, TIMER_COPY_RESET, 1500, None);
                        }
                        return 0;
                    }
                    _ => {}
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NOTIFY => {
            if !state_ptr.is_null() {
                let nmhdr = &*(lparam as *const NMHDR);
                if (nmhdr.idFrom as i32 == ID_LINK_UPSTREAM || nmhdr.idFrom as i32 == ID_LINK_FORK)
                    && (nmhdr.code == NM_CLICK || nmhdr.code == NM_RETURN)
                {
                    let nmlink = &*(lparam as *const NMLINK);
                    let url_slice = &nmlink.item.szUrl;
                    let end = url_slice
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(url_slice.len());
                    let url = String::from_utf16_lossy(&url_slice[..end]);
                    if !url.is_empty() {
                        open_url(&url);
                    }
                    return 0;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_TIMER => {
            if !state_ptr.is_null() && wparam == TIMER_COPY_RESET {
                let state = &*state_ptr;
                set_window_text(state.btn_copy, "Copy");
                KillTimer(hwnd, TIMER_COPY_RESET);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_APP_LOG_LINE => {
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                state.flush_logs();
            }
            0
        }
        WM_APP_STATUS => {
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                let updates: Vec<StatusKind> = if let Ok(mut q) = state.status_queue.lock() {
                    q.drain(..).collect()
                } else {
                    Vec::new()
                };
                for u in updates {
                    if state.is_running {
                        state.set_status(u);
                    }
                }
            }
            0
        }
        WM_CLOSE => {
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                if state.is_running {
                    if !confirm_dialog(
                        hwnd,
                        "Exit Confirmation",
                        "Server is currently running. Are you sure you want to exit?",
                    ) {
                        return 0;
                    }
                    state.weylus.stop();
                    state.is_running = false;
                }
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            if !state_ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(state_ptr));
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

type WORD = u16;

pub fn run(config: &Config, log_receiver: mpsc::Receiver<String>) {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as DWORD,
            dwICC: ICC_STANDARD_CLASSES | ICC_LINK_CLASS,
        };
        InitCommonControlsEx(&icc);

        let richedit_lib = LoadLibraryW(to_wide("Msftedit.dll").as_ptr());
        let is_richedit = !richedit_lib.is_null();

        let hinstance: HINSTANCE = GetModuleHandleW(null());

        // Register QR Canvas class
        let qr_class_name = to_wide("WeylusQrCanvas");
        let qr_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(qr_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: qr_class_name.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&qr_wc);

        // Register Main Window class
        let main_class_name = to_wide("WeylusMainWindow");
        let bg_brush = CreateSolidBrush(GetSysColor(COLOR_BTNFACE));
        let main_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(main_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: bg_brush,
            lpszMenuName: null(),
            lpszClassName: main_class_name.as_ptr(),
            hIconSm: LoadIconW(null_mut(), IDI_APPLICATION),
        };
        RegisterClassExW(&main_wc);

        let title = to_wide(&format!(
            "Weylus - Graphics Tablet v{}",
            env!("CARGO_PKG_VERSION")
        ));
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN;

        let hwnd = CreateWindowExW(
            0,
            main_class_name.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            580,
            560,
            null_mut(),
            null_mut(),
            hinstance,
            null_mut(),
        );
        if hwnd.is_null() {
            error!("Failed to create Win32 main window!");
            return;
        }

        let dpi = get_window_dpi(hwnd);
        let ui_font = create_ui_font(dpi);
        let mono_font = create_mono_font(dpi);

        let create_ctrl = |ex_style: DWORD,
                           class: &str,
                           text: &str,
                           ctrl_style: DWORD,
                           id: i32|
         -> HWND {
            let cls = to_wide(class);
            let txt = to_wide(text);
            CreateWindowExW(
                ex_style,
                cls.as_ptr(),
                txt.as_ptr(),
                WS_CHILD | WS_VISIBLE | ctrl_style,
                0,
                0,
                10,
                10,
                hwnd,
                id as usize as _,
                hinstance,
                null_mut(),
            )
        };

        // Left column controls
        let lbl_access_code = create_ctrl(0, "STATIC", "Access Code:", SS_RIGHT | SS_CENTERIMAGE, 0);
        let edit_access_code = create_ctrl(
            WS_EX_CLIENTEDGE,
            "EDIT",
            config.access_code.as_deref().unwrap_or(""),
            WS_TABSTOP | ES_AUTOHSCROLL,
            ID_EDIT_ACCESS_CODE,
        );
        let cue = to_wide("Optional");
        SendMessageW(edit_access_code, EM_SETCUEBANNER, 1, cue.as_ptr() as LPARAM);

        let lbl_bind_addr = create_ctrl(0, "STATIC", "Bind Addr:", SS_RIGHT | SS_CENTERIMAGE, 0);
        let edit_bind_addr = create_ctrl(
            WS_EX_CLIENTEDGE,
            "EDIT",
            &config.bind_address.to_string(),
            WS_TABSTOP | ES_AUTOHSCROLL,
            ID_EDIT_BIND_ADDR,
        );

        let lbl_port = create_ctrl(0, "STATIC", "Port:", SS_RIGHT | SS_CENTERIMAGE, 0);
        let edit_port = create_ctrl(
            WS_EX_CLIENTEDGE,
            "EDIT",
            &config.web_port.to_string(),
            WS_TABSTOP | ES_NUMBER | ES_AUTOHSCROLL,
            ID_EDIT_PORT,
        );

        let lbl_protocol = create_ctrl(0, "STATIC", "Protocol:", SS_RIGHT | SS_CENTERIMAGE, 0);
        let combo_protocol = create_ctrl(
            0,
            "COMBOBOX",
            "",
            WS_TABSTOP | CBS_DROPDOWNLIST | WS_VSCROLL,
            ID_COMBO_PROTOCOL,
        );
        for item_text in ["HTTPS", "HTTP"] {
            let item = to_wide(item_text);
            SendMessageW(combo_protocol, CB_ADDSTRING, 0, item.as_ptr() as LPARAM);
        }
        SendMessageW(
            combo_protocol,
            CB_SETCURSEL,
            if config.enable_https { 0 } else { 1 } as WPARAM,
            0,
        );
        let btn_ca_qr = create_ctrl(
            0,
            "BUTTON",
            "CA Cert",
            WS_TABSTOP | BS_PUSHBUTTON,
            ID_BTN_CA_QR,
        );
        EnableWindow(btn_ca_qr, 0);

        let lbl_log_level = create_ctrl(0, "STATIC", "Log Level:", SS_RIGHT | SS_CENTERIMAGE, 0);
        let combo_log_level = create_ctrl(
            0,
            "COMBOBOX",
            "",
            WS_TABSTOP | CBS_DROPDOWNLIST | WS_VSCROLL,
            ID_COMBO_LOG_LEVEL,
        );
        for level in LogLevel::levels() {
            let item = to_wide(level.name());
            SendMessageW(combo_log_level, CB_ADDSTRING, 0, item.as_ptr() as LPARAM);
        }
        let active_level = LogLevel::from_tracing_level(crate::log::get_log_level());
        SendMessageW(
            combo_log_level,
            CB_SETCURSEL,
            active_level.to_index() as WPARAM,
            0,
        );

        let check_auto_start = create_ctrl(
            0,
            "BUTTON",
            "Auto Start",
            WS_TABSTOP | BS_AUTOCHECKBOX,
            ID_CHECK_AUTO_START,
        );
        SendMessageW(
            check_auto_start,
            BM_SETCHECK,
            if config.auto_start { BST_CHECKED } else { BST_UNCHECKED } as WPARAM,
            0,
        );

        let check_enable_log = create_ctrl(
            0,
            "BUTTON",
            "Show Log",
            WS_TABSTOP | BS_AUTOCHECKBOX,
            ID_CHECK_ENABLE_LOG,
        );
        SendMessageW(
            check_enable_log,
            BM_SETCHECK,
            if config.enable_log { BST_CHECKED } else { BST_UNCHECKED } as WPARAM,
            0,
        );

        let btn_toggle = create_ctrl(
            0,
            "BUTTON",
            "Start",
            WS_TABSTOP | BS_DEFPUSHBUTTON,
            ID_BTN_TOGGLE,
        );

        let sep_line = create_ctrl(0, "STATIC", "", SS_ETCHEDHORZ, 0);

        let link_upstream = create_ctrl(
            0,
            "SysLink",
            "Upstream: <a href=\"https://github.com/H-M-H/Weylus\">github.com/H-M-H/Weylus</a>",
            WS_TABSTOP,
            ID_LINK_UPSTREAM,
        );
        let link_fork = create_ctrl(
            0,
            "SysLink",
            "Fork: <a href=\"https://github.com/LycheeMiku/Weylus-lm39\">github.com/LycheeMiku/Weylus-lm39</a>",
            WS_TABSTOP,
            ID_LINK_FORK,
        );

        // Right column controls
        let qr_canvas = create_ctrl(0, "WeylusQrCanvas", "", 0, ID_QR_CANVAS);
        let edit_url = create_ctrl(
            WS_EX_CLIENTEDGE,
            "EDIT",
            "",
            WS_TABSTOP | ES_READONLY | ES_AUTOHSCROLL,
            ID_EDIT_URL,
        );
        let btn_copy = create_ctrl(
            0,
            "BUTTON",
            "Copy",
            WS_TABSTOP | BS_PUSHBUTTON,
            ID_BTN_COPY,
        );
        let static_status = create_ctrl(
            0,
            "STATIC",
            "● Server Stopped",
            SS_LEFT | SS_CENTERIMAGE,
            ID_STATIC_STATUS,
        );

        // Bottom log control (RichEdit 4.1)
        let log_class = if is_richedit { "RICHEDIT50W" } else { "EDIT" };
        let richedit_log = create_ctrl(
            WS_EX_CLIENTEDGE,
            log_class,
            "",
            WS_VSCROLL | ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL,
            ID_RICHEDIT_LOG,
        );
        if is_richedit {
            SendMessageW(richedit_log, EM_SETBKGNDCOLOR, 0, RGB(24, 24, 27) as LPARAM);
        }
        if !config.enable_log {
            ShowWindow(richedit_log, SW_HIDE);
        }

        let log_enabled = Arc::new(AtomicBool::new(config.enable_log));
        let log_queue = Arc::new(Mutex::new(VecDeque::new()));
        let log_post_pending = Arc::new(AtomicBool::new(false));
        let status_queue = Arc::new(Mutex::new(VecDeque::new()));

        let mut cfg_copy = config.clone();
        cfg_copy.log_level = active_level;

        let mut state = Box::new(AppState {
            hwnd,
            dpi,
            ui_font,
            mono_font,
            bg_brush,
            icon_big: null_mut(),
            icon_small: null_mut(),
            lbl_access_code,
            edit_access_code,
            lbl_bind_addr,
            edit_bind_addr,
            lbl_port,
            edit_port,
            lbl_protocol,
            combo_protocol,
            btn_ca_qr,
            lbl_log_level,
            combo_log_level,
            check_auto_start,
            check_enable_log,
            btn_toggle,
            sep_line,
            link_upstream,
            link_fork,
            qr_canvas,
            edit_url,
            btn_copy,
            static_status,
            richedit_log,
            is_richedit,
            config: cfg_copy,
            weylus: Weylus::new(),
            is_running: false,
            status_color: RGB(115, 115, 125),
            current_url: String::new(),
            ca_cert_url: String::new(),
            showing_ca_qr: false,
            qr_data: None,
            log_enabled: log_enabled.clone(),
            log_queue: log_queue.clone(),
            log_post_pending: log_post_pending.clone(),
            status_queue,
        });

        state.apply_fonts();
        state.apply_window_icons();

        // Size & center window on primary monitor
        let init_client_h = if config.enable_log {
            CLIENT_H_EXPANDED
        } else {
            CLIENT_H_COMPACT
        };
        let (ow, oh) = state.outer_size_for_client(CLIENT_W, init_client_h);
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let pos_x = ((screen_w - ow) / 2).max(0);
        let pos_y = ((screen_h - oh) / 2).max(0);

        let state_raw = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_raw as isize);

        SetWindowPos(hwnd, null_mut(), pos_x, pos_y, ow, oh, SWP_NOZORDER);
        (*state_raw).layout_controls();

        // Spawn log receiver forwarder thread
        {
            let hwnd_val = hwnd as usize;
            std::thread::spawn(move || {
                while let Ok(msg) = log_receiver.recv() {
                    if log_enabled.load(Ordering::Relaxed) {
                        if let Ok(mut q) = log_queue.lock() {
                            if q.len() > 2000 {
                                q.pop_front();
                            }
                            q.push_back(msg);
                        }
                        if !log_post_pending.swap(true, Ordering::SeqCst) {
                            PostMessageW(hwnd_val as HWND, WM_APP_LOG_LINE, 0, 0);
                        }
                    }
                }
            });
        }

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        if config.auto_start {
            (*state_raw).start_or_stop(false);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &mut msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

pub fn get_input_area(
    _no_gui: bool,
    _output_sender: std::sync::mpsc::Sender<crate::protocol::CustomInputAreas>,
) {
    // Custom input area overlay is only used on Linux Wayland.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_system_tablet_icon() {
        for &size in &[16, 32, 48] {
            let icon = load_system_tablet_icon(size)
                .expect("expected Windows system tablet icon (ddores.dll #2202 or TabletPC.cpl)");
            assert!(!icon.is_null());
            unsafe {
                assert_ne!(DestroyIcon(icon), 0);
            }
        }
    }
}
