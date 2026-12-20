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
    DEFAULT_CHARSET, DEFAULT_PITCH, FF_MODERN, FW_NORMAL, FW_SEMIBOLD, LOGFONTW, LOGPIXELSX,
    OUT_DEFAULT_PRECIS, RGB, TRANSPARENT,
};
use winapi::um::winuser::*;

use crate::config::{write_config, Config, LogLevel};
use crate::web::Web2UiMessage;
use crate::weylus::Weylus;

// Main window menu IDs
const IDM_SETTINGS: i32 = 2001;
const IDM_ABOUT: i32 = 2002;

// Main window control IDs
const ID_EDIT_PORT: i32 = 1001;
const ID_EDIT_ACCESS_CODE: i32 = 1002;
const ID_BTN_TOGGLE: i32 = 1003;
const ID_QR_CANVAS: i32 = 1004;
const ID_EDIT_URL: i32 = 1005;
const ID_BTN_COPY: i32 = 1006;
const ID_STATIC_STATUS: i32 = 1007;
const ID_RICHEDIT_LOG: i32 = 1008;

// Settings window control IDs
const ID_EDIT_BIND_ADDR: i32 = 1101;
const ID_COMBO_PROTOCOL: i32 = 1102;
const ID_BTN_CA_QR: i32 = 1103;
const ID_COMBO_LOG_LEVEL: i32 = 1104;
const ID_CHECK_AUTO_START: i32 = 1105;
const ID_CHECK_ENABLE_LOG: i32 = 1106;
const ID_BTN_SETTINGS_SAVE: i32 = 1; // IDOK
const ID_BTN_SETTINGS_CLOSE: i32 = 2; // IDCANCEL

// About window control IDs
const ID_LINK_UPSTREAM: i32 = 1201;
const ID_LINK_FORK: i32 = 1202;
const ID_BTN_ABOUT_OK: i32 = 1; // IDOK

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
const CLIENT_W: i32 = 520;
const CLIENT_H_COMPACT: i32 = 274;
const CLIENT_H_EXPANDED: i32 = 500;
const CLIENT_H_MIN_EXPANDED: i32 = 396;

const SETTINGS_CLIENT_W: i32 = 372;
const SETTINGS_CLIENT_H: i32 = 224;

const ABOUT_CLIENT_W: i32 = 410;
const ABOUT_CLIENT_H: i32 = 208;

const SETTINGS_CLASS_NAME: &str = "WeylusSettingsWindow";
const ABOUT_CLASS_NAME: &str = "WeylusAboutWindow";

type WORD = u16;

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

fn adjust_rect_for_dpi(
    client_w: i32,
    client_h: i32,
    style: DWORD,
    ex_style: DWORD,
    has_menu: bool,
    dpi: u32,
) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: scale(client_w, dpi),
        bottom: scale(client_h, dpi),
    };
    let b_menu: BOOL = if has_menu { 1 } else { 0 };
    unsafe {
        let user32 = GetModuleHandleW(to_wide("user32.dll").as_ptr());
        let mut adjusted = false;
        if !user32.is_null() {
            let proc = GetProcAddress(user32, b"AdjustWindowRectExForDpi\0".as_ptr() as *const i8);
            if !proc.is_null() {
                let func: extern "system" fn(*mut RECT, DWORD, BOOL, DWORD, UINT) -> BOOL =
                    std::mem::transmute(proc);
                if func(&mut rc, style, b_menu, ex_style, dpi) != 0 {
                    adjusted = true;
                }
            }
        }
        if !adjusted {
            AdjustWindowRectEx(&mut rc, style, b_menu, ex_style);
        }
    }
    (rc.right - rc.left, rc.bottom - rc.top)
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

fn create_title_font(dpi: u32) -> HFONT {
    unsafe {
        let face = to_wide("Segoe UI");
        CreateFontW(
            -((12 * dpi as i32 + 36) / 72),
            0,
            0,
            0,
            FW_SEMIBOLD,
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

fn center_over_parent(parent: HWND, win_w: i32, win_h: i32) -> (i32, i32) {
    let mut prc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(parent, &mut prc) };
    let px = prc.left + ((prc.right - prc.left) - win_w) / 2;
    let py = prc.top + ((prc.bottom - prc.top) - win_h) / 2;
    let max_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN) } - win_w;
    let max_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) + GetSystemMetrics(SM_CYVIRTUALSCREEN) } - win_h;
    let min_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let min_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    (px.clamp(min_x, max_x.max(min_x)), py.clamp(min_y, max_y.max(min_y)))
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

struct SettingsControls {
    edit_bind_addr: HWND,
    combo_protocol: HWND,
    btn_ca_qr: HWND,
    combo_log_level: HWND,
    check_auto_start: HWND,
    check_enable_log: HWND,
}

impl Default for SettingsControls {
    fn default() -> Self {
        Self {
            edit_bind_addr: null_mut(),
            combo_protocol: null_mut(),
            btn_ca_qr: null_mut(),
            combo_log_level: null_mut(),
            check_auto_start: null_mut(),
            check_enable_log: null_mut(),
        }
    }
}

struct AppState {
    hinstance: HINSTANCE,
    hwnd: HWND,
    dpi: u32,
    ui_font: HFONT,
    title_font: HFONT,
    mono_font: HFONT,
    bg_brush: HBRUSH,
    icon_big: HICON,
    icon_small: HICON,

    // Main window controls (Port, Access Code, Start/Stop, Status, QR/URL/Copy, optional Log)
    lbl_port: HWND,
    edit_port: HWND,
    lbl_access_code: HWND,
    edit_access_code: HWND,
    btn_toggle: HWND,
    static_status: HWND,
    qr_canvas: HWND,
    edit_url: HWND,
    btn_copy: HWND,
    richedit_log: HWND,
    is_richedit: bool,

    // Secondary owned windows
    settings_hwnd: HWND,
    settings_ctrls: SettingsControls,
    about_hwnd: HWND,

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
        adjust_rect_for_dpi(client_w, client_h, style, ex_style, true, self.dpi)
    }

    fn apply_window_icons(&mut self) {
        let big_size = scale(32, self.dpi);
        let small_size = scale(16, self.dpi);
        if let Some(new_big) = load_system_tablet_icon(big_size) {
            let old_big = self.icon_big;
            self.icon_big = new_big;
            unsafe {
                SendMessageW(self.hwnd, WM_SETICON, ICON_BIG as WPARAM, new_big as LPARAM);
                if !self.settings_hwnd.is_null() {
                    SendMessageW(self.settings_hwnd, WM_SETICON, ICON_BIG as WPARAM, new_big as LPARAM);
                }
                if !self.about_hwnd.is_null() {
                    SendMessageW(self.about_hwnd, WM_SETICON, ICON_BIG as WPARAM, new_big as LPARAM);
                }
                if !old_big.is_null() {
                    DestroyIcon(old_big);
                }
            }
        }
        if let Some(new_small) = load_system_tablet_icon(small_size) {
            let old_small = self.icon_small;
            self.icon_small = new_small;
            unsafe {
                SendMessageW(self.hwnd, WM_SETICON, ICON_SMALL as WPARAM, new_small as LPARAM);
                if !self.settings_hwnd.is_null() {
                    SendMessageW(self.settings_hwnd, WM_SETICON, ICON_SMALL as WPARAM, new_small as LPARAM);
                }
                if !self.about_hwnd.is_null() {
                    SendMessageW(self.about_hwnd, WM_SETICON, ICON_SMALL as WPARAM, new_small as LPARAM);
                }
                if !old_small.is_null() {
                    DestroyIcon(old_small);
                }
            }
        }
    }

    fn apply_fonts(&self) {
        let ui_controls = [
            self.lbl_port,
            self.edit_port,
            self.lbl_access_code,
            self.edit_access_code,
            self.btn_toggle,
            self.static_status,
            self.edit_url,
            self.btn_copy,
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

        // Left column: strictly Port, Access Code, Start/Stop, Status
        mv(self.lbl_port, 16, 46, 86, 24);
        mv(self.edit_port, 108, 46, 162, 24);

        mv(self.lbl_access_code, 16, 84, 86, 24);
        mv(self.edit_access_code, 108, 84, 162, 24);

        mv(self.btn_toggle, 108, 128, 162, 34);
        mv(self.static_status, 16, 182, 254, 24);

        // Right column: QR canvas flush with URL/Copy row
        mv(self.qr_canvas, 292, 16, 212, 212);
        mv(self.edit_url, 292, 236, 148, 24);
        mv(self.btn_copy, 446, 236, 58, 24);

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
        let y = scale(CLIENT_H_COMPACT, self.dpi);
        let w = (cw - scale(32, self.dpi)).max(scale(100, self.dpi));
        let h = (ch - scale(CLIENT_H_COMPACT + 16, self.dpi)).max(scale(60, self.dpi));
        unsafe {
            MoveWindow(self.richedit_log, x, y, w, h, 1);
        }
    }

    fn set_status(&mut self, kind: StatusKind) {
        let (text, color) = match kind {
            StatusKind::Stopped => ("● Server Stopped".to_string(), RGB(115, 115, 125)),
            StatusKind::Running => ("● Running: Ready for Tablet".to_string(), RGB(37, 99, 235)),
            StatusKind::Connected(addr) => (format!("● Connected: {}", addr), RGB(22, 163, 74)),
            StatusKind::Error(msg) => (format!("● Error: {}", msg), RGB(220, 38, 38)),
        };
        self.status_color = color;
        set_window_text(self.static_status, &text);
        unsafe {
            InvalidateRect(self.static_status, null(), 1);
        }
    }

    fn sync_settings_window_enabled(&self) {
        if self.settings_hwnd.is_null() {
            return;
        }
        let c = &self.settings_ctrls;
        unsafe {
            if !c.edit_bind_addr.is_null() {
                EnableWindow(c.edit_bind_addr, if self.is_running { 0 } else { 1 });
            }
            if !c.combo_protocol.is_null() {
                EnableWindow(c.combo_protocol, if self.is_running { 0 } else { 1 });
            }
            if !c.btn_ca_qr.is_null() {
                let can_ca = self.config.enable_https;
                EnableWindow(c.btn_ca_qr, if can_ca { 1 } else { 0 });
                set_window_text(
                    c.btn_ca_qr,
                    if self.showing_ca_qr { "Tablet QR" } else { "CA Cert QR" },
                );
            }
        }
    }

    fn append_log_line(&self, line: &str) {
        if self.richedit_log.is_null() || !self.config.enable_log {
            return;
        }
        let normalized = if line.contains('\n') && !line.contains("\r\n") {
            line.replace('\n', "\r\n")
        } else {
            line.to_string()
        };
        let wide = to_wide(&normalized);

        unsafe {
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

    fn build_ca_cert_url(&self) -> String {
        let bind_addr = if !self.is_running && !self.settings_ctrls.edit_bind_addr.is_null() {
            get_window_text(self.settings_ctrls.edit_bind_addr)
                .trim()
                .parse::<IpAddr>()
                .unwrap_or(self.config.bind_address)
        } else {
            self.config.bind_address
        };
        let web_port = if !self.is_running && !self.edit_port.is_null() {
            get_window_text(self.edit_port)
                .trim()
                .parse::<u16>()
                .unwrap_or(self.config.web_port)
        } else {
            self.config.web_port
        };
        let access_code = if !self.is_running && !self.edit_access_code.is_null() {
            let s = get_window_text(self.edit_access_code);
            if s.is_empty() { None } else { Some(s) }
        } else {
            self.config.access_code.clone()
        };

        let lan_ip = get_lan_ip(bind_addr);
        let mut query_suffix = String::new();
        if let Some(code) = &access_code {
            query_suffix.push_str("?access_code=");
            query_suffix.push_str(
                &percent_encoding::utf8_percent_encode(code, percent_encoding::NON_ALPHANUMERIC)
                    .to_string(),
            );
        }
        format!("http://{}:{}/cert{}", lan_ip, web_port, query_suffix)
    }

    fn toggle_ca_qr(&mut self) {
        if !self.config.enable_https {
            return;
        }
        if self.ca_cert_url.is_empty() || !self.is_running {
            self.ca_cert_url = self.build_ca_cert_url();
        }
        self.showing_ca_qr = !self.showing_ca_qr;
        if self.showing_ca_qr {
            let display_url = self.ca_cert_url.clone();
            self.qr_data = QrMatrix::from_url(&display_url);
            set_window_text(self.edit_url, &display_url);
            if !self.is_running {
                self.status_color = RGB(37, 99, 235);
                set_window_text(self.static_status, "● CA Cert QR (Start server to scan)");
                unsafe {
                    InvalidateRect(self.static_status, null(), 1);
                }
            }
        } else if self.is_running {
            let display_url = self.current_url.clone();
            self.qr_data = QrMatrix::from_url(&display_url);
            set_window_text(self.edit_url, &display_url);
        } else {
            self.qr_data = None;
            set_window_text(self.edit_url, "");
            self.set_status(StatusKind::Stopped);
        }
        self.sync_settings_window_enabled();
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

    fn save_settings_from_dialog(&mut self) -> bool {
        if self.settings_hwnd.is_null() {
            return false;
        }
        let c = &self.settings_ctrls;
        if !self.is_running && !c.edit_bind_addr.is_null() {
            let bind_str = get_window_text(c.edit_bind_addr);
            match bind_str.trim().parse::<IpAddr>() {
                Ok(ip) => self.config.bind_address = ip,
                Err(err) => {
                    show_error_dialog(
                        self.settings_hwnd,
                        "Invalid Bind Address",
                        &format!("Invalid bind address '{}': {}", bind_str, err),
                    );
                    return false;
                }
            }
            if !c.combo_protocol.is_null() {
                let proto_idx = unsafe { SendMessageW(c.combo_protocol, CB_GETCURSEL, 0, 0) as i32 };
                if proto_idx >= 0 {
                    self.config.enable_https = proto_idx == 0;
                }
            }
        }
        if !c.combo_log_level.is_null() {
            let lvl_idx = unsafe { SendMessageW(c.combo_log_level, CB_GETCURSEL, 0, 0) as i32 };
            if lvl_idx >= 0 {
                let lvl = LogLevel::from_index(lvl_idx);
                self.config.log_level = lvl;
                crate::log::set_log_level(lvl);
            }
        }
        if !c.check_auto_start.is_null() {
            self.config.auto_start =
                unsafe { SendMessageW(c.check_auto_start, BM_GETCHECK, 0, 0) }
                    == BST_CHECKED as isize;
        }
        write_config(&self.config);
        true
    }

    fn open_settings_window(&mut self, state_ptr: *mut AppState) {
        unsafe {
            if !self.settings_hwnd.is_null() && IsWindow(self.settings_hwnd) != 0 {
                ShowWindow(self.settings_hwnd, SW_RESTORE);
                SetForegroundWindow(self.settings_hwnd);
                return;
            }

            let cls = to_wide(SETTINGS_CLASS_NAME);
            let title = to_wide("Settings");
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
            let (ow, oh) = adjust_rect_for_dpi(
                SETTINGS_CLIENT_W,
                SETTINGS_CLIENT_H,
                style,
                0,
                false,
                self.dpi,
            );
            let (px, py) = center_over_parent(self.hwnd, ow, oh);

            let dlg = CreateWindowExW(
                0,
                cls.as_ptr(),
                title.as_ptr(),
                style,
                px,
                py,
                ow,
                oh,
                self.hwnd,
                null_mut(),
                self.hinstance,
                null_mut(),
            );
            if dlg.is_null() {
                return;
            }
            SetWindowLongPtrW(dlg, GWLP_USERDATA, state_ptr as isize);
            if !self.icon_big.is_null() {
                SendMessageW(dlg, WM_SETICON, ICON_BIG as WPARAM, self.icon_big as LPARAM);
            }
            if !self.icon_small.is_null() {
                SendMessageW(dlg, WM_SETICON, ICON_SMALL as WPARAM, self.icon_small as LPARAM);
            }

            let d = self.dpi;
            let mk = |ex_style: DWORD,
                      class: &str,
                      text: &str,
                      ctrl_style: DWORD,
                      id: i32,
                      x: i32,
                      y: i32,
                      w: i32,
                      h: i32|
             -> HWND {
                let c = to_wide(class);
                let t = to_wide(text);
                let child = CreateWindowExW(
                    ex_style,
                    c.as_ptr(),
                    t.as_ptr(),
                    WS_CHILD | WS_VISIBLE | ctrl_style,
                    scale(x, d),
                    scale(y, d),
                    scale(w, d),
                    scale(h, d),
                    dlg,
                    id as usize as _,
                    self.hinstance,
                    null_mut(),
                );
                SendMessageW(child, WM_SETFONT, self.ui_font as WPARAM, 1);
                child
            };

            mk(0, "STATIC", "Bind Addr:", SS_RIGHT | SS_CENTERIMAGE, 0, 16, 20, 82, 24);
            let edit_bind_addr = mk(
                WS_EX_CLIENTEDGE,
                "EDIT",
                &self.config.bind_address.to_string(),
                WS_TABSTOP | ES_AUTOHSCROLL,
                ID_EDIT_BIND_ADDR,
                106,
                20,
                248,
                24,
            );

            mk(0, "STATIC", "Protocol:", SS_RIGHT | SS_CENTERIMAGE, 0, 16, 56, 82, 24);
            let combo_protocol = mk(
                0,
                "COMBOBOX",
                "",
                WS_TABSTOP | CBS_DROPDOWNLIST | WS_VSCROLL,
                ID_COMBO_PROTOCOL,
                106,
                56,
                156,
                120,
            );
            for item_text in ["HTTPS", "HTTP"] {
                let item = to_wide(item_text);
                SendMessageW(combo_protocol, CB_ADDSTRING, 0, item.as_ptr() as LPARAM);
            }
            SendMessageW(
                combo_protocol,
                CB_SETCURSEL,
                if self.config.enable_https { 0 } else { 1 } as WPARAM,
                0,
            );
            let btn_ca_qr = mk(
                0,
                "BUTTON",
                if self.showing_ca_qr { "Tablet QR" } else { "CA Cert QR" },
                WS_TABSTOP | BS_PUSHBUTTON,
                ID_BTN_CA_QR,
                268,
                56,
                86,
                24,
            );

            mk(0, "STATIC", "Log Level:", SS_RIGHT | SS_CENTERIMAGE, 0, 16, 92, 82, 24);
            let combo_log_level = mk(
                0,
                "COMBOBOX",
                "",
                WS_TABSTOP | CBS_DROPDOWNLIST | WS_VSCROLL,
                ID_COMBO_LOG_LEVEL,
                106,
                92,
                248,
                160,
            );
            for level in LogLevel::levels() {
                let item = to_wide(level.name());
                SendMessageW(combo_log_level, CB_ADDSTRING, 0, item.as_ptr() as LPARAM);
            }
            SendMessageW(
                combo_log_level,
                CB_SETCURSEL,
                self.config.log_level.to_index() as WPARAM,
                0,
            );

            let check_auto_start = mk(
                0,
                "BUTTON",
                "Auto Start server on launch",
                WS_TABSTOP | BS_AUTOCHECKBOX,
                ID_CHECK_AUTO_START,
                106,
                128,
                248,
                22,
            );
            SendMessageW(
                check_auto_start,
                BM_SETCHECK,
                if self.config.auto_start { BST_CHECKED } else { BST_UNCHECKED } as WPARAM,
                0,
            );

            let check_enable_log = mk(
                0,
                "BUTTON",
                "Show Log panel in main window",
                WS_TABSTOP | BS_AUTOCHECKBOX,
                ID_CHECK_ENABLE_LOG,
                106,
                154,
                248,
                22,
            );
            SendMessageW(
                check_enable_log,
                BM_SETCHECK,
                if self.config.enable_log { BST_CHECKED } else { BST_UNCHECKED } as WPARAM,
                0,
            );

            mk(0, "STATIC", "", SS_ETCHEDHORZ, 0, 16, 182, 338, 2);
            mk(
                0,
                "BUTTON",
                "Save",
                WS_TABSTOP | BS_DEFPUSHBUTTON,
                ID_BTN_SETTINGS_SAVE,
                186,
                190,
                80,
                26,
            );
            mk(
                0,
                "BUTTON",
                "Close",
                WS_TABSTOP | BS_PUSHBUTTON,
                ID_BTN_SETTINGS_CLOSE,
                274,
                190,
                80,
                26,
            );

            self.settings_hwnd = dlg;
            self.settings_ctrls = SettingsControls {
                edit_bind_addr,
                combo_protocol,
                btn_ca_qr,
                combo_log_level,
                check_auto_start,
                check_enable_log,
            };
            self.sync_settings_window_enabled();
            ShowWindow(dlg, SW_SHOW);
            UpdateWindow(dlg);
        }
    }

    fn open_about_window(&mut self, state_ptr: *mut AppState) {
        unsafe {
            if !self.about_hwnd.is_null() && IsWindow(self.about_hwnd) != 0 {
                ShowWindow(self.about_hwnd, SW_RESTORE);
                SetForegroundWindow(self.about_hwnd);
                return;
            }

            let cls = to_wide(ABOUT_CLASS_NAME);
            let title = to_wide("About Weylus");
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
            let (ow, oh) =
                adjust_rect_for_dpi(ABOUT_CLIENT_W, ABOUT_CLIENT_H, style, 0, false, self.dpi);
            let (px, py) = center_over_parent(self.hwnd, ow, oh);

            let dlg = CreateWindowExW(
                0,
                cls.as_ptr(),
                title.as_ptr(),
                style,
                px,
                py,
                ow,
                oh,
                self.hwnd,
                null_mut(),
                self.hinstance,
                null_mut(),
            );
            if dlg.is_null() {
                return;
            }
            SetWindowLongPtrW(dlg, GWLP_USERDATA, state_ptr as isize);
            if !self.icon_big.is_null() {
                SendMessageW(dlg, WM_SETICON, ICON_BIG as WPARAM, self.icon_big as LPARAM);
            }
            if !self.icon_small.is_null() {
                SendMessageW(dlg, WM_SETICON, ICON_SMALL as WPARAM, self.icon_small as LPARAM);
            }

            let d = self.dpi;
            let mk = |class: &str,
                      text: &str,
                      ctrl_style: DWORD,
                      id: i32,
                      x: i32,
                      y: i32,
                      w: i32,
                      h: i32,
                      font: HFONT|
             -> HWND {
                let c = to_wide(class);
                let t = to_wide(text);
                let child = CreateWindowExW(
                    0,
                    c.as_ptr(),
                    t.as_ptr(),
                    WS_CHILD | WS_VISIBLE | ctrl_style,
                    scale(x, d),
                    scale(y, d),
                    scale(w, d),
                    scale(h, d),
                    dlg,
                    id as usize as _,
                    self.hinstance,
                    null_mut(),
                );
                if !font.is_null() {
                    SendMessageW(child, WM_SETFONT, font as WPARAM, 1);
                }
                child
            };

            let icon_ctrl = mk("STATIC", "", SS_ICON | SS_CENTERIMAGE, 0, 20, 20, 40, 40, null_mut());
            if !self.icon_big.is_null() {
                SendMessageW(icon_ctrl, STM_SETICON, self.icon_big as WPARAM, 0);
            }

            mk("STATIC", "Weylus - Graphics Tablet", SS_LEFT, 0, 72, 18, 318, 24, self.title_font);
            mk(
                "STATIC",
                &format!("Version v{}", env!("CARGO_PKG_VERSION")),
                SS_LEFT,
                0,
                72,
                42,
                318,
                20,
                self.ui_font,
            );
            mk(
                "STATIC",
                "Use your iPad or Android tablet as a graphics tablet.",
                SS_LEFT,
                0,
                20,
                72,
                370,
                20,
                self.ui_font,
            );
            mk("STATIC", "", SS_ETCHEDHORZ, 0, 20, 100, 370, 2, null_mut());
            mk(
                "SysLink",
                "Upstream: <a href=\"https://github.com/H-M-H/Weylus\">github.com/H-M-H/Weylus</a>",
                WS_TABSTOP,
                ID_LINK_UPSTREAM,
                20,
                112,
                370,
                22,
                self.ui_font,
            );
            mk(
                "SysLink",
                "Fork: <a href=\"https://github.com/LycheeMiku/Weylus-lm39\">github.com/LycheeMiku/Weylus-lm39</a>",
                WS_TABSTOP,
                ID_LINK_FORK,
                20,
                136,
                370,
                22,
                self.ui_font,
            );
            mk(
                "BUTTON",
                "OK",
                WS_TABSTOP | BS_DEFPUSHBUTTON,
                ID_BTN_ABOUT_OK,
                310,
                168,
                80,
                26,
                self.ui_font,
            );

            self.about_hwnd = dlg;
            ShowWindow(dlg, SW_SHOW);
            UpdateWindow(dlg);
        }
    }

    fn start_or_stop(&mut self, ask_confirm: bool) {
        if !self.is_running {
            let port_str = get_window_text(self.edit_port);
            let access_str = get_window_text(self.edit_access_code);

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

            self.config.web_port = web_port;
            self.config.access_code = if access_str.is_empty() {
                None
            } else {
                Some(access_str)
            };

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
            self.set_status(StatusKind::Running);
            unsafe {
                EnableWindow(self.edit_port, 0);
                EnableWindow(self.edit_access_code, 0);
                InvalidateRect(self.qr_canvas, null(), 1);
            }
            self.sync_settings_window_enabled();
            info!("Weylus Graphics Tablet server started on {}", url_string);
            if self.config.enable_https {
                info!(
                    "iPad HTTPS CA setup (install once, or toggle 'CA Cert QR' in Settings): {}",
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
            self.set_status(StatusKind::Stopped);
            unsafe {
                EnableWindow(self.edit_port, 1);
                EnableWindow(self.edit_access_code, 1);
                InvalidateRect(self.qr_canvas, null(), 1);
            }
            self.sync_settings_window_enabled();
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
            if !self.title_font.is_null() {
                DeleteObject(self.title_font as *mut _);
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

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;

    match msg {
        WM_CTLCOLORSTATIC => {
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                let hdc = wparam as winapi::shared::windef::HDC;
                SetBkMode(hdc, TRANSPARENT as i32);
                return state.bg_brush as LRESULT;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                let ctrl_id = (wparam & 0xFFFF) as i32;
                let notify_code = ((wparam >> 16) & 0xFFFF) as WORD;

                match ctrl_id {
                    ID_COMBO_LOG_LEVEL if notify_code == CBN_SELCHANGE => {
                        let idx = SendMessageW(state.settings_ctrls.combo_log_level, CB_GETCURSEL, 0, 0) as i32;
                        if idx >= 0 {
                            let level = LogLevel::from_index(idx);
                            state.config.log_level = level;
                            crate::log::set_log_level(level);
                            write_config(&state.config);
                            info!("Log level changed to {}", level.name());
                        }
                        return 0;
                    }
                    ID_COMBO_PROTOCOL if notify_code == CBN_SELCHANGE => {
                        let idx = SendMessageW(state.settings_ctrls.combo_protocol, CB_GETCURSEL, 0, 0) as i32;
                        if idx >= 0 {
                            state.config.enable_https = idx == 0;
                            if !state.config.enable_https && state.showing_ca_qr {
                                state.showing_ca_qr = false;
                                if state.is_running {
                                    let url = state.current_url.clone();
                                    state.qr_data = QrMatrix::from_url(&url);
                                    set_window_text(state.edit_url, &url);
                                } else {
                                    state.qr_data = None;
                                    set_window_text(state.edit_url, "");
                                    state.set_status(StatusKind::Stopped);
                                }
                                InvalidateRect(state.qr_canvas, null(), 1);
                            }
                            state.sync_settings_window_enabled();
                            write_config(&state.config);
                            info!(
                                "Protocol changed to {}",
                                if state.config.enable_https { "HTTPS" } else { "HTTP" }
                            );
                        }
                        return 0;
                    }
                    ID_BTN_CA_QR if notify_code == BN_CLICKED => {
                        state.toggle_ca_qr();
                        return 0;
                    }
                    ID_CHECK_AUTO_START if notify_code == BN_CLICKED => {
                        let checked = SendMessageW(state.settings_ctrls.check_auto_start, BM_GETCHECK, 0, 0)
                            == BST_CHECKED as isize;
                        state.config.auto_start = checked;
                        write_config(&state.config);
                        return 0;
                    }
                    ID_CHECK_ENABLE_LOG if notify_code == BN_CLICKED => {
                        let checked = SendMessageW(state.settings_ctrls.check_enable_log, BM_GETCHECK, 0, 0)
                            == BST_CHECKED as isize;
                        state.toggle_log_panel(checked);
                        return 0;
                    }
                    ID_BTN_SETTINGS_SAVE if notify_code == BN_CLICKED => {
                        if state.save_settings_from_dialog() {
                            DestroyWindow(hwnd);
                        }
                        return 0;
                    }
                    ID_BTN_SETTINGS_CLOSE if notify_code == BN_CLICKED => {
                        DestroyWindow(hwnd);
                        return 0;
                    }
                    _ => {}
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                state.settings_hwnd = null_mut();
                state.settings_ctrls = SettingsControls::default();
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn about_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;

    match msg {
        WM_CTLCOLORSTATIC => {
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                let hdc = wparam as winapi::shared::windef::HDC;
                SetBkMode(hdc, TRANSPARENT as i32);
                return state.bg_brush as LRESULT;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            let ctrl_id = (wparam & 0xFFFF) as i32;
            let notify_code = ((wparam >> 16) & 0xFFFF) as WORD;
            if notify_code == BN_CLICKED && (ctrl_id == ID_BTN_ABOUT_OK || ctrl_id == IDCANCEL) {
                DestroyWindow(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NOTIFY => {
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
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                state.about_hwnd = null_mut();
            }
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
                    let old_title = state.title_font;
                    let old_mono = state.mono_font;
                    state.ui_font = create_ui_font(new_dpi);
                    state.title_font = create_title_font(new_dpi);
                    state.mono_font = create_mono_font(new_dpi);
                    state.apply_fonts();
                    state.apply_window_icons();
                    if !old_ui.is_null() {
                        DeleteObject(old_ui as *mut _);
                    }
                    if !old_title.is_null() {
                        DeleteObject(old_title as *mut _);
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
                if ctrl == state.lbl_port || ctrl == state.lbl_access_code {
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
                    IDM_SETTINGS => {
                        state.open_settings_window(state_ptr);
                        return 0;
                    }
                    IDM_ABOUT => {
                        state.open_about_window(state_ptr);
                        return 0;
                    }
                    ID_BTN_TOGGLE if notify_code == BN_CLICKED => {
                        state.start_or_stop(true);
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
                if !state.settings_hwnd.is_null() && IsWindow(state.settings_hwnd) != 0 {
                    DestroyWindow(state.settings_hwnd);
                    state.settings_hwnd = null_mut();
                }
                if !state.about_hwnd.is_null() && IsWindow(state.about_hwnd) != 0 {
                    DestroyWindow(state.about_hwnd);
                    state.about_hwnd = null_mut();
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
        let bg_brush = CreateSolidBrush(GetSysColor(COLOR_BTNFACE));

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

        // Register Settings Window class
        let settings_class_name = to_wide(SETTINGS_CLASS_NAME);
        let settings_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: bg_brush,
            lpszMenuName: null(),
            lpszClassName: settings_class_name.as_ptr(),
            hIconSm: LoadIconW(null_mut(), IDI_APPLICATION),
        };
        RegisterClassExW(&settings_wc);

        // Register About Window class
        let about_class_name = to_wide(ABOUT_CLASS_NAME);
        let about_wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(about_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: bg_brush,
            lpszMenuName: null(),
            lpszClassName: about_class_name.as_ptr(),
            hIconSm: LoadIconW(null_mut(), IDI_APPLICATION),
        };
        RegisterClassExW(&about_wc);

        // Register Main Window class
        let main_class_name = to_wide("WeylusMainWindow");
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

        // Top menu bar: Settings | About
        let hmenu = CreateMenu();
        AppendMenuW(hmenu, MF_STRING, IDM_SETTINGS as usize, to_wide("&Settings").as_ptr());
        AppendMenuW(hmenu, MF_STRING, IDM_ABOUT as usize, to_wide("&About").as_ptr());

        let title = to_wide("Weylus - Graphics Tablet");
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN;

        let hwnd = CreateWindowExW(
            0,
            main_class_name.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            540,
            340,
            null_mut(),
            hmenu,
            hinstance,
            null_mut(),
        );
        if hwnd.is_null() {
            error!("Failed to create Win32 main window!");
            return;
        }

        let dpi = get_window_dpi(hwnd);
        let ui_font = create_ui_font(dpi);
        let title_font = create_title_font(dpi);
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

        // Left column: Port, Access Code, Start/Stop, Status
        let lbl_port = create_ctrl(0, "STATIC", "Port:", SS_RIGHT | SS_CENTERIMAGE, 0);
        let edit_port = create_ctrl(
            WS_EX_CLIENTEDGE,
            "EDIT",
            &config.web_port.to_string(),
            WS_TABSTOP | ES_NUMBER | ES_AUTOHSCROLL,
            ID_EDIT_PORT,
        );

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

        let btn_toggle = create_ctrl(
            0,
            "BUTTON",
            "Start",
            WS_TABSTOP | BS_DEFPUSHBUTTON,
            ID_BTN_TOGGLE,
        );

        let static_status = create_ctrl(
            0,
            "STATIC",
            "● Server Stopped",
            SS_CENTER | SS_CENTERIMAGE,
            ID_STATIC_STATUS,
        );

        // Right column: QR Code & URL/Copy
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

        // Bottom log control (shown only when enabled in Settings)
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

        let active_level = LogLevel::from_tracing_level(crate::log::get_log_level());
        let mut cfg_copy = config.clone();
        cfg_copy.log_level = active_level;

        let mut state = Box::new(AppState {
            hinstance,
            hwnd,
            dpi,
            ui_font,
            title_font,
            mono_font,
            bg_brush,
            icon_big: null_mut(),
            icon_small: null_mut(),
            lbl_port,
            edit_port,
            lbl_access_code,
            edit_access_code,
            btn_toggle,
            static_status,
            qr_canvas,
            edit_url,
            btn_copy,
            richedit_log,
            is_richedit,
            settings_hwnd: null_mut(),
            settings_ctrls: SettingsControls::default(),
            about_hwnd: null_mut(),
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
            let active = GetActiveWindow();
            let dlg = if !active.is_null() { active } else { hwnd };
            if IsDialogMessageW(dlg, &mut msg) == 0 {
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

    #[test]
    fn test_adjust_rect_for_dpi_with_menu() {
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME;
        let (_w_no_menu, h_no_menu) = adjust_rect_for_dpi(CLIENT_W, CLIENT_H_COMPACT, style, 0, false, 96);
        let (_w_menu, h_menu) = adjust_rect_for_dpi(CLIENT_W, CLIENT_H_COMPACT, style, 0, true, 96);
        assert!(h_menu > h_no_menu, "Expected menu bar to increase outer height: {h_menu} vs {h_no_menu}");
    }
}
