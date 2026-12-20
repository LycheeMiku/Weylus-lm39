use std::collections::{HashMap, HashSet};
use std::ptr::null_mut;
use tracing::warn;
use winapi::shared::minwindef::{DWORD, UINT};
use winapi::shared::windef::{HMONITOR, HWND, POINT, RECT};
use winapi::shared::winerror::HRESULT;
use winapi::um::libloaderapi::{FreeLibrary, GetProcAddress, LoadLibraryW};
use winapi::um::wingdi::{GetDeviceCaps, LOGPIXELSX, LOGPIXELSY};
use winapi::um::winuser::*;

use crate::capturable::{Capturable, Geometry};
use crate::input::autopilot_device::AutoPilotDevice;
use crate::input::device::{InputDevice, InputDeviceType};
use crate::protocol::{
    Button, KeyboardEvent, KeyboardEventType, KeyboardLocation, PointerEvent, PointerEventType,
    PointerType, WheelEvent,
};

const HIMETRIC_PER_INCH: f64 = 2540.0;

#[derive(Default, Debug, Clone, Copy)]
struct PenStateTracker {
    in_range: bool,
    in_contact: bool,
    barrel_down: bool,
    eraser_down: bool,
    has_last: bool,
    last_x: i32,
    last_y: i32,
    last_himetric_x: i32,
    last_himetric_y: i32,
    last_pressure: u32,
    last_tilt_x: i32,
    last_tilt_y: i32,
    last_rotation: i32,
    last_pointer_flags: u32,
    last_pen_flags: u32,
}

pub struct WindowsInput {
    capturable: Box<dyn Capturable>,
    autopilot_device: AutoPilotDevice,
    pointer_device_handle: *mut HSYNTHETICPOINTERDEVICE__,
    touch_device_handle: *mut HSYNTHETICPOINTERDEVICE__,
    multitouch_map: HashMap<i64, POINTER_TYPE_INFO>,
    touch_buf: Vec<POINTER_TYPE_INFO>,
    pen_tracker: PenStateTracker,
    pressed_vks: HashSet<(u16, bool)>,
    himetric_per_px_x: f64,
    himetric_per_px_y: f64,
    pub stylus_only: bool,
    pub orientation: u16,
    pub pressure_sensitivity: f64,
}

impl WindowsInput {
    pub fn new(capturable: Box<dyn Capturable>) -> Self {
        let (himetric_per_px_x, himetric_per_px_y) = query_himetric_per_px(capturable.as_ref());
        unsafe {
            InitializeTouchInjection(5, TOUCH_FEEDBACK_INDIRECT);
            Self {
                capturable: capturable.clone(),
                autopilot_device: AutoPilotDevice::new(capturable),
                pointer_device_handle: CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_DEFAULT),
                touch_device_handle: CreateSyntheticPointerDevice(PT_TOUCH, 5, POINTER_FEEDBACK_INDIRECT),
                multitouch_map: HashMap::new(),
                touch_buf: Vec::with_capacity(5),
                pen_tracker: PenStateTracker::default(),
                pressed_vks: HashSet::new(),
                himetric_per_px_x,
                himetric_per_px_y,
                stylus_only: false,
                orientation: 0,
                pressure_sensitivity: 1.0,
            }
        }
    }

    fn transform_coordinates(&self, orig_x: f64, orig_y: f64) -> (f64, f64) {
        match self.orientation {
            90 => (1.0 - orig_y, orig_x),
            180 => (1.0 - orig_x, 1.0 - orig_y),
            270 => (orig_y, 1.0 - orig_x),
            _ => (orig_x, orig_y),
        }
    }

    fn transform_tilt(&self, tilt_x: i32, tilt_y: i32) -> (i32, i32) {
        transform_tilt_for_orientation(tilt_x, tilt_y, self.orientation)
    }

    fn exit_pen_hover_if_needed(&mut self) {
        if !self.pointer_device_handle.is_null()
            && self.pen_tracker.in_range
            && !self.pen_tracker.in_contact
        {
            let x = self.pen_tracker.last_x;
            let y = self.pen_tracker.last_y;
            let hx = self.pen_tracker.last_himetric_x;
            let hy = self.pen_tracker.last_himetric_y;
            let pen_flags =
                compute_pen_flags(self.pen_tracker.barrel_down, self.pen_tracker.eraser_down, false);
            let pen_mask = PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y;
            unsafe {
                inject_synthetic_pen_frame(
                    self.pointer_device_handle,
                    x,
                    y,
                    hx,
                    hy,
                    POINTER_FLAG_PRIMARY | POINTER_FLAG_UPDATE,
                    POINTER_CHANGE_NONE,
                    pen_flags,
                    pen_mask,
                    0,
                    0,
                    0,
                    0,
                );
            }
            self.pen_tracker.in_range = false;
            self.pen_tracker.has_last = false;
        }
    }
}

fn transform_tilt_for_orientation(tilt_x: i32, tilt_y: i32, orientation: u16) -> (i32, i32) {
    let tx = tilt_x.clamp(-90, 90);
    let ty = tilt_y.clamp(-90, 90);
    match orientation {
        90 => (-ty, tx),
        180 => (-tx, -ty),
        270 => (ty, -tx),
        _ => (tx, ty),
    }
}

fn map_pen_rotation(twist: i32, orientation: u16) -> Option<u32> {
    if twist < 0 {
        None
    } else {
        Some(((twist as u32) + (orientation as u32)) % 360)
    }
}

fn compute_pen_flags(has_secondary: bool, has_eraser: bool, in_contact: bool) -> u32 {
    let mut flags: u32 = PEN_FLAG_NONE;
    if has_secondary {
        flags |= PEN_FLAG_BARREL;
    }
    if has_eraser {
        flags |= PEN_FLAG_INVERTED;
        if in_contact {
            flags |= PEN_FLAG_ERASER;
        }
    }
    flags
}

fn map_dom_code_to_vk(code: &str, location: KeyboardLocation) -> Option<(u16, bool)> {
    let vk: i32 = match code {
        "KeyA" => 0x41,
        "KeyB" => 0x42,
        "KeyC" => 0x43,
        "KeyD" => 0x44,
        "KeyE" => 0x45,
        "KeyF" => 0x46,
        "KeyG" => 0x47,
        "KeyH" => 0x48,
        "KeyI" => 0x49,
        "KeyJ" => 0x4A,
        "KeyK" => 0x4B,
        "KeyL" => 0x4C,
        "KeyM" => 0x4D,
        "KeyN" => 0x4E,
        "KeyO" => 0x4F,
        "KeyP" => 0x50,
        "KeyQ" => 0x51,
        "KeyR" => 0x52,
        "KeyS" => 0x53,
        "KeyT" => 0x54,
        "KeyU" => 0x55,
        "KeyV" => 0x56,
        "KeyW" => 0x57,
        "KeyX" => 0x58,
        "KeyY" => 0x59,
        "KeyZ" => 0x5A,
        "Digit0" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD0 } else { 0x30 },
        "Digit1" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD1 } else { 0x31 },
        "Digit2" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD2 } else { 0x32 },
        "Digit3" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD3 } else { 0x33 },
        "Digit4" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD4 } else { 0x34 },
        "Digit5" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD5 } else { 0x35 },
        "Digit6" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD6 } else { 0x36 },
        "Digit7" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD7 } else { 0x37 },
        "Digit8" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD8 } else { 0x38 },
        "Digit9" => if location == KeyboardLocation::NUMPAD { VK_NUMPAD9 } else { 0x39 },
        "Numpad0" => VK_NUMPAD0,
        "Numpad1" => VK_NUMPAD1,
        "Numpad2" => VK_NUMPAD2,
        "Numpad3" => VK_NUMPAD3,
        "Numpad4" => VK_NUMPAD4,
        "Numpad5" => VK_NUMPAD5,
        "Numpad6" => VK_NUMPAD6,
        "Numpad7" => VK_NUMPAD7,
        "Numpad8" => VK_NUMPAD8,
        "Numpad9" => VK_NUMPAD9,
        "NumpadAdd" => VK_ADD,
        "NumpadSubtract" => VK_SUBTRACT,
        "NumpadMultiply" => VK_MULTIPLY,
        "NumpadDivide" => return Some((VK_DIVIDE as u16, true)),
        "NumpadDecimal" => VK_DECIMAL,
        "NumpadEnter" => return Some((VK_RETURN as u16, true)),
        "F1" => VK_F1,
        "F2" => VK_F2,
        "F3" => VK_F3,
        "F4" => VK_F4,
        "F5" => VK_F5,
        "F6" => VK_F6,
        "F7" => VK_F7,
        "F8" => VK_F8,
        "F9" => VK_F9,
        "F10" => VK_F10,
        "F11" => VK_F11,
        "F12" => VK_F12,
        "F13" => VK_F13,
        "F14" => VK_F14,
        "F15" => VK_F15,
        "F16" => VK_F16,
        "F17" => VK_F17,
        "F18" => VK_F18,
        "F19" => VK_F19,
        "F20" => VK_F20,
        "F21" => VK_F21,
        "F22" => VK_F22,
        "F23" => VK_F23,
        "F24" => VK_F24,
        "Escape" => VK_ESCAPE,
        "Enter" => return Some((VK_RETURN as u16, location == KeyboardLocation::NUMPAD)),
        "Backspace" => VK_BACK,
        "Tab" => VK_TAB,
        "Space" => VK_SPACE,
        "CapsLock" => VK_CAPITAL,
        "NumLock" => return Some((VK_NUMLOCK as u16, true)),
        "ScrollLock" => VK_SCROLL,
        "PrintScreen" => return Some((VK_SNAPSHOT as u16, true)),
        "Pause" => VK_PAUSE,
        "ContextMenu" => return Some((VK_APPS as u16, true)),
        "Insert" => return Some((VK_INSERT as u16, true)),
        "Delete" => return Some((VK_DELETE as u16, true)),
        "Home" => return Some((VK_HOME as u16, true)),
        "End" => return Some((VK_END as u16, true)),
        "PageUp" => return Some((VK_PRIOR as u16, true)),
        "PageDown" => return Some((VK_NEXT as u16, true)),
        "ArrowLeft" => return Some((VK_LEFT as u16, true)),
        "ArrowUp" => return Some((VK_UP as u16, true)),
        "ArrowRight" => return Some((VK_RIGHT as u16, true)),
        "ArrowDown" => return Some((VK_DOWN as u16, true)),
        "ControlLeft" => VK_LCONTROL,
        "ControlRight" => return Some((VK_RCONTROL as u16, true)),
        "ShiftLeft" => VK_LSHIFT,
        "ShiftRight" => VK_RSHIFT,
        "AltLeft" => VK_LMENU,
        "AltRight" => return Some((VK_RMENU as u16, true)),
        "MetaLeft" | "OSLeft" => return Some((VK_LWIN as u16, true)),
        "MetaRight" | "OSRight" => return Some((VK_RWIN as u16, true)),
        "Equal" => VK_OEM_PLUS,
        "Minus" => VK_OEM_MINUS,
        "BracketLeft" => VK_OEM_4,
        "BracketRight" => VK_OEM_6,
        "Semicolon" => VK_OEM_1,
        "Quote" => VK_OEM_7,
        "Backquote" => VK_OEM_3,
        "Backslash" => VK_OEM_5,
        "Comma" => VK_OEM_COMMA,
        "Period" => VK_OEM_PERIOD,
        "Slash" => VK_OEM_2,
        "IntlBackslash" => VK_OEM_102,
        _ => return None,
    };
    Some((vk as u16, false))
}

fn build_win32_key_input(vk: u16, extended: bool, key_up: bool) -> INPUT {
    unsafe {
        let mapped_scan = MapVirtualKeyW(vk as UINT, MAPVK_VK_TO_VSC) as u16;
        let mut flags: DWORD = 0;
        let (out_vk, out_scan) = if is_alt_vk(vk) {
            // Use hardware scan code for Alt so Office/OneNote reliably receives
            // WM_SYSKEYDOWN/WM_SYSKEYUP and activates Ribbon KeyTips.
            flags |= KEYEVENTF_SCANCODE;
            (0, if mapped_scan != 0 { mapped_scan } else { 0x38 })
        } else {
            (vk, mapped_scan)
        };
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if key_up {
            flags |= KEYEVENTF_KEYUP;
        }
        let mut input = INPUT {
            type_: INPUT_KEYBOARD,
            u: std::mem::zeroed(),
        };
        *input.u.ki_mut() = KEYBDINPUT {
            wVk: out_vk,
            wScan: out_scan,
            dwFlags: flags,
            time: 0,
            dwExtraInfo: 0,
        };
        input
    }
}

fn send_win32_vk(vk: u16, extended: bool, key_up: bool) {
    unsafe {
        let mut input = build_win32_key_input(vk, extended, key_up);
        SendInput(1, &mut input, std::mem::size_of::<INPUT>() as i32);
    }
}

fn is_ctrl_vk(vk: u16) -> bool {
    vk == VK_LCONTROL as u16 || vk == VK_RCONTROL as u16 || vk == VK_CONTROL as u16
}

fn is_alt_vk(vk: u16) -> bool {
    vk == VK_LMENU as u16 || vk == VK_RMENU as u16 || vk == VK_MENU as u16
}

fn is_shift_vk(vk: u16) -> bool {
    vk == VK_LSHIFT as u16 || vk == VK_RSHIFT as u16 || vk == VK_SHIFT as u16
}

fn is_meta_vk(vk: u16) -> bool {
    vk == VK_LWIN as u16 || vk == VK_RWIN as u16
}

unsafe fn inject_synthetic_pen_frame(
    handle: *mut HSYNTHETICPOINTERDEVICE__,
    x: i32,
    y: i32,
    hx: i32,
    hy: i32,
    pointer_flags: u32,
    button_change_type: u32,
    pen_flags: u32,
    pen_mask: u32,
    pressure: u32,
    rotation: u32,
    tilt_x: i32,
    tilt_y: i32,
) -> i32 {
    let mut pointer_type_info = POINTER_TYPE_INFO {
        type_: PT_PEN,
        u: std::mem::zeroed(),
    };
    *pointer_type_info.u.penInfo_mut() = POINTER_PEN_INFO {
        pointerInfo: POINTER_INFO {
            pointerType: PT_PEN,
            pointerId: 0, // Single synthetic pen device slot
            frameId: 0,
            pointerFlags: pointer_flags,
            sourceDevice: null_mut(),
            hwndTarget: 0 as HWND,
            ptPixelLocation: POINT { x, y },
            ptHimetricLocation: POINT { x: hx, y: hy },
            ptPixelLocationRaw: POINT { x, y },
            ptHimetricLocationRaw: POINT { x: hx, y: hy },
            dwTime: 0,
            historyCount: 1,
            InputData: 0,
            dwKeyStates: 0,
            PerformanceCount: 0,
            ButtonChangeType: button_change_type,
        },
        penFlags: pen_flags,
        penMask: pen_mask,
        pressure,
        rotation,
        tiltX: tilt_x,
        tiltY: tilt_y,
    };
    InjectSyntheticPointerInput(handle, &pointer_type_info, 1)
}

fn query_himetric_per_px(capturable: &dyn Capturable) -> (f64, f64) {
    let mut dpi_x: f64 = 0.0;
    let mut dpi_y: f64 = 0.0;

    if let Ok(Geometry::VirtualScreen(_, _, width, height, left, top)) = capturable.geometry() {
        let rc = RECT {
            left,
            top,
            right: left + width as i32,
            bottom: top + height as i32,
        };
        unsafe {
            let hmon = MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST);
            if !hmon.is_null() {
                let shcore_name: Vec<u16> = "shcore.dll\0".encode_utf16().collect();
                let shcore = LoadLibraryW(shcore_name.as_ptr());
                if !shcore.is_null() {
                    let proc = GetProcAddress(shcore, b"GetDpiForMonitor\0".as_ptr() as *const i8);
                    if !proc.is_null() {
                        const MDT_EFFECTIVE_DPI: u32 = 0;
                        let func: extern "system" fn(HMONITOR, u32, *mut UINT, *mut UINT) -> HRESULT =
                            std::mem::transmute(proc);
                        let mut mx: UINT = 0;
                        let mut my: UINT = 0;
                        if func(hmon, MDT_EFFECTIVE_DPI, &mut mx, &mut my) == 0 && mx > 0 && my > 0 {
                            dpi_x = mx as f64;
                            dpi_y = my as f64;
                        }
                    }
                    FreeLibrary(shcore);
                }
            }
        }
    }

    if dpi_x <= 0.0 || dpi_y <= 0.0 {
        unsafe {
            let hdc = GetDC(null_mut());
            if !hdc.is_null() {
                let gx = GetDeviceCaps(hdc, LOGPIXELSX);
                let gy = GetDeviceCaps(hdc, LOGPIXELSY);
                ReleaseDC(null_mut(), hdc);
                if gx > 0 && gy > 0 {
                    dpi_x = gx as f64;
                    dpi_y = gy as f64;
                }
            }
        }
    }

    if dpi_x <= 0.0 || dpi_y <= 0.0 {
        dpi_x = 96.0;
        dpi_y = 96.0;
    }

    (HIMETRIC_PER_INCH / dpi_x, HIMETRIC_PER_INCH / dpi_y)
}

fn compute_pixel_and_himetric(
    offset_x: i32,
    offset_y: i32,
    width: u32,
    height: u32,
    tx: f64,
    ty: f64,
    himetric_per_px_x: f64,
    himetric_per_px_y: f64,
) -> (i32, i32, i32, i32) {
    let max_x = (offset_x + width as i32 - 1).max(offset_x);
    let max_y = (offset_y + height as i32 - 1).max(offset_y);
    let fx = (offset_x as f64 + tx * (width as f64 - 1.0)).clamp(offset_x as f64, max_x as f64);
    let fy = (offset_y as f64 + ty * (height as f64 - 1.0)).clamp(offset_y as f64, max_y as f64);
    let x = fx.round() as i32;
    let y = fy.round() as i32;
    let hx = (fx * himetric_per_px_x).round() as i32;
    let hy = (fy * himetric_per_px_y).round() as i32;
    (x, y, hx, hy)
}

impl Drop for WindowsInput {
    fn drop(&mut self) {
        // Release any keys still held down to prevent stuck modifiers on abrupt disconnect
        for &(vk, extended) in self.pressed_vks.iter() {
            send_win32_vk(vk, extended, true);
        }
        self.pressed_vks.clear();

        unsafe {
            if !self.pointer_device_handle.is_null() {
                if self.pen_tracker.in_range {
                    let x = self.pen_tracker.last_x;
                    let y = self.pen_tracker.last_y;
                    let hx = self.pen_tracker.last_himetric_x;
                    let hy = self.pen_tracker.last_himetric_y;
                    let pen_flags =
                        compute_pen_flags(self.pen_tracker.barrel_down, self.pen_tracker.eraser_down, false);
                    let pen_mask = PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y;
                    if self.pen_tracker.in_contact {
                        let btn_up = if self.pen_tracker.barrel_down {
                            POINTER_CHANGE_SECONDBUTTON_UP
                        } else {
                            POINTER_CHANGE_FIRSTBUTTON_UP
                        };
                        inject_synthetic_pen_frame(
                            self.pointer_device_handle,
                            x,
                            y,
                            hx,
                            hy,
                            POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
                            btn_up,
                            pen_flags,
                            pen_mask,
                            0,
                            0,
                            0,
                            0,
                        );
                    }
                    inject_synthetic_pen_frame(
                        self.pointer_device_handle,
                        x,
                        y,
                        hx,
                        hy,
                        POINTER_FLAG_PRIMARY | POINTER_FLAG_UPDATE,
                        POINTER_CHANGE_NONE,
                        pen_flags,
                        pen_mask,
                        0,
                        0,
                        0,
                        0,
                    );
                }
                DestroySyntheticPointerDevice(self.pointer_device_handle);
                self.pointer_device_handle = std::ptr::null_mut();
            }
            if !self.touch_device_handle.is_null() {
                DestroySyntheticPointerDevice(self.touch_device_handle);
                self.touch_device_handle = std::ptr::null_mut();
            }
        }
    }
}

impl InputDevice for WindowsInput {
    fn send_wheel_event(&mut self, event: &WheelEvent) {
        unsafe {
            if event.dy != 0 {
                let mut input = INPUT {
                    type_: INPUT_MOUSE,
                    u: std::mem::zeroed(),
                };
                *input.u.mi_mut() = MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: event.dy as DWORD,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                };
                SendInput(1, &mut input, std::mem::size_of::<INPUT>() as i32);
            }
            if event.dx != 0 {
                let mut input = INPUT {
                    type_: INPUT_MOUSE,
                    u: std::mem::zeroed(),
                };
                *input.u.mi_mut() = MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: event.dx as DWORD,
                    dwFlags: MOUSEEVENTF_HWHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                };
                SendInput(1, &mut input, std::mem::size_of::<INPUT>() as i32);
            }
        }
    }

    fn update_tablet_config(
        &mut self,
        stylus_only: bool,
        orientation: u16,
        pressure_sensitivity: f64,
    ) {
        self.stylus_only = stylus_only;
        self.orientation = orientation;
        self.pressure_sensitivity = pressure_sensitivity;
    }

    fn send_pointer_event(&mut self, event: &PointerEvent) {
        // Palm rejection / Stylus only mode filter
        if self.stylus_only && event.pointer_type != PointerType::Pen {
            return;
        }

        if let Err(err) = self.capturable.before_input() {
            warn!("Failed to activate window, sending no input ({})", err);
            return;
        }

        let Geometry::VirtualScreen(offset_x, offset_y, width, height, left, top) =
            self.capturable.geometry().unwrap()
        else {
            unreachable!()
        };

        // Transform orientation
        let (tx, ty) = self.transform_coordinates(event.x, event.y);
        let tx = tx.clamp(0.0, 1.0);
        let ty = ty.clamp(0.0, 1.0);

        // Virtual-screen pixel & sub-pixel HIMETRIC coordinates for synthetic pointer injection
        // In Windows SyntheticPointerDevice, coordinates are relative to the virtual desktop bounding box origin (always >= 0)
        let (x, y, hx, hy) = compute_pixel_and_himetric(
            offset_x,
            offset_y,
            width,
            height,
            tx,
            ty,
            self.himetric_per_px_x,
            self.himetric_per_px_y,
        );

        // Desktop coordinates for SetCursorPos (used when pointer is emulated as Mouse)
        let max_screen_x = (left + width as i32 - 1).max(left);
        let max_screen_y = (top + height as i32 - 1).max(top);
        let screen_x = ((left as f64 + tx * (width as f64 - 1.0)).round() as i32).clamp(left, max_screen_x);
        let screen_y = ((top as f64 + ty * (height as f64 - 1.0)).round() as i32).clamp(top, max_screen_y);

        match event.pointer_type {
            PointerType::Pen => {
                let has_primary = event.buttons.contains(Button::PRIMARY);
                let has_secondary = event.buttons.contains(Button::SECONDARY);
                let has_eraser = event.buttons.contains(Button::ERASER);

                let is_contact_event = match event.event_type {
                    PointerEventType::DOWN => true,
                    PointerEventType::UP => false,
                    PointerEventType::CANCEL
                    | PointerEventType::LEAVE
                    | PointerEventType::OUT => false,
                    PointerEventType::MOVE => has_primary || event.pressure > 0.0,
                    PointerEventType::ENTER | PointerEventType::OVER => false,
                };

                let is_leave_event = matches!(
                    event.event_type,
                    PointerEventType::CANCEL | PointerEventType::LEAVE | PointerEventType::OUT
                );

                let mut pointer_flags: u32 = POINTER_FLAG_PRIMARY;
                let mut button_change_type: u32 = POINTER_CHANGE_NONE;

                let (tilt_x, tilt_y) = self.transform_tilt(event.tilt_x, event.tilt_y);
                let mapped_rotation = map_pen_rotation(event.twist, self.orientation);
                let rotation_val = mapped_rotation.unwrap_or(0);
                let tracked_rotation = mapped_rotation.map(|r| r as i32).unwrap_or(-1);
                let mut pen_mask = PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y;
                if mapped_rotation.is_some() {
                    pen_mask |= PEN_MASK_ROTATION;
                }

                // Windows Ink requires an out-of-range transition when flipping between pen nib
                // and inverted eraser so apps (e.g. OneNote) immediately switch cursor/tool state.
                if self.pen_tracker.in_range
                    && !is_leave_event
                    && self.pen_tracker.eraser_down != has_eraser
                {
                    let prev_x = if self.pen_tracker.has_last { self.pen_tracker.last_x } else { x };
                    let prev_y = if self.pen_tracker.has_last { self.pen_tracker.last_y } else { y };
                    let prev_hx = if self.pen_tracker.has_last { self.pen_tracker.last_himetric_x } else { hx };
                    let prev_hy = if self.pen_tracker.has_last { self.pen_tracker.last_himetric_y } else { hy };
                    let prev_pen_flags = compute_pen_flags(
                        self.pen_tracker.barrel_down,
                        self.pen_tracker.eraser_down,
                        false,
                    );
                    unsafe {
                        if self.pen_tracker.in_contact {
                            let btn_up = if self.pen_tracker.barrel_down {
                                POINTER_CHANGE_SECONDBUTTON_UP
                            } else {
                                POINTER_CHANGE_FIRSTBUTTON_UP
                            };
                            inject_synthetic_pen_frame(
                                self.pointer_device_handle,
                                prev_x,
                                prev_y,
                                prev_hx,
                                prev_hy,
                                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
                                btn_up,
                                prev_pen_flags,
                                pen_mask,
                                0,
                                rotation_val,
                                tilt_x,
                                tilt_y,
                            );
                        }
                        inject_synthetic_pen_frame(
                            self.pointer_device_handle,
                            prev_x,
                            prev_y,
                            prev_hx,
                            prev_hy,
                            POINTER_FLAG_PRIMARY | POINTER_FLAG_UPDATE,
                            POINTER_CHANGE_NONE,
                            prev_pen_flags,
                            pen_mask,
                            0,
                            rotation_val,
                            tilt_x,
                            tilt_y,
                        );
                    }
                    self.pen_tracker.in_range = false;
                    self.pen_tracker.in_contact = false;
                    self.pen_tracker.has_last = false;
                }

                // For non-hover tablets (e.g. iPad without Apple Pencil Hover), synthesize a
                // single INRANGE + PEN_FLAG_INVERTED pre-hover frame before eraser DOWN so
                // OneNote/Office never draws a stray 1px ink dot on the first contact frame.
                if !self.pen_tracker.in_range && is_contact_event && has_eraser && !is_leave_event {
                    let pre_hover_flags = compute_pen_flags(has_secondary, true, false);
                    unsafe {
                        inject_synthetic_pen_frame(
                            self.pointer_device_handle,
                            x,
                            y,
                            hx,
                            hy,
                            POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                            POINTER_CHANGE_NONE,
                            pre_hover_flags,
                            pen_mask,
                            0,
                            rotation_val,
                            tilt_x,
                            tilt_y,
                        );
                    }
                    self.pen_tracker.in_range = true;
                    self.pen_tracker.eraser_down = true;
                }

                let pen_flags: u32 = compute_pen_flags(
                    has_secondary,
                    has_eraser,
                    is_contact_event && !is_leave_event,
                );

                if is_leave_event {
                    // Pen completely leaves the tablet detection area
                    if self.pen_tracker.in_contact {
                        // Lift contact first
                        let lift_flags = compute_pen_flags(
                            self.pen_tracker.barrel_down,
                            self.pen_tracker.eraser_down,
                            false,
                        );
                        unsafe {
                            inject_synthetic_pen_frame(
                                self.pointer_device_handle,
                                x,
                                y,
                                hx,
                                hy,
                                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
                                POINTER_CHANGE_FIRSTBUTTON_UP,
                                lift_flags,
                                pen_mask,
                                0,
                                rotation_val,
                                tilt_x,
                                tilt_y,
                            );
                        }
                    }

                    // Send out of range update
                    pointer_flags |= POINTER_FLAG_UPDATE; // no INRANGE
                    self.pen_tracker.in_range = false;
                    self.pen_tracker.in_contact = false;
                    self.pen_tracker.barrel_down = false;
                    self.pen_tracker.eraser_down = false;
                } else if is_contact_event {
                    // Contact down / drag
                    pointer_flags |= POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
                    if !self.pen_tracker.in_contact {
                        pointer_flags |= POINTER_FLAG_DOWN;
                        button_change_type = if has_secondary {
                            POINTER_CHANGE_SECONDBUTTON_DOWN
                        } else {
                            POINTER_CHANGE_FIRSTBUTTON_DOWN
                        };
                        self.pen_tracker.in_contact = true;
                    } else {
                        pointer_flags |= POINTER_FLAG_UPDATE;
                        if has_secondary != self.pen_tracker.barrel_down {
                            button_change_type = if has_secondary {
                                POINTER_CHANGE_SECONDBUTTON_DOWN
                            } else {
                                POINTER_CHANGE_SECONDBUTTON_UP
                            };
                        }
                    }
                    self.pen_tracker.in_range = true;
                } else {
                    // In-Range Hovering (no contact)
                    pointer_flags |= POINTER_FLAG_INRANGE;
                    if self.pen_tracker.in_contact {
                        pointer_flags |= POINTER_FLAG_UP;
                        button_change_type = if self.pen_tracker.barrel_down {
                            POINTER_CHANGE_SECONDBUTTON_UP
                        } else {
                            POINTER_CHANGE_FIRSTBUTTON_UP
                        };
                        self.pen_tracker.in_contact = false;
                    } else {
                        pointer_flags |= POINTER_FLAG_UPDATE;
                    }
                    self.pen_tracker.in_range = true;
                }

                if !is_leave_event {
                    self.pen_tracker.barrel_down = has_secondary;
                    self.pen_tracker.eraser_down = has_eraser;
                }

                // Pressure is already mapped by the frontend curve (gamma + min_pressure);
                // keep linear mapping here to avoid double-gamma distortion.
                let pressure_val = if self.pen_tracker.in_contact {
                    let p = event.pressure.clamp(0.0, 1.0);
                    ((p * 1024.0).round() as u32).clamp(1, 1024)
                } else {
                    0
                };

                // Deduplicate stationary UPDATE events with identical state (including sub-pixel HIMETRIC)
                let is_pure_update = button_change_type == POINTER_CHANGE_NONE
                    && (pointer_flags & POINTER_FLAG_UPDATE) != 0
                    && !is_leave_event;
                if is_pure_update
                    && self.pen_tracker.has_last
                    && self.pen_tracker.last_x == x
                    && self.pen_tracker.last_y == y
                    && self.pen_tracker.last_himetric_x == hx
                    && self.pen_tracker.last_himetric_y == hy
                    && self.pen_tracker.last_pressure == pressure_val
                    && self.pen_tracker.last_tilt_x == tilt_x
                    && self.pen_tracker.last_tilt_y == tilt_y
                    && self.pen_tracker.last_rotation == tracked_rotation
                    && self.pen_tracker.last_pointer_flags == pointer_flags
                    && self.pen_tracker.last_pen_flags == pen_flags
                {
                    return;
                }

                self.pen_tracker.has_last = !is_leave_event;
                self.pen_tracker.last_x = x;
                self.pen_tracker.last_y = y;
                self.pen_tracker.last_himetric_x = hx;
                self.pen_tracker.last_himetric_y = hy;
                self.pen_tracker.last_pressure = pressure_val;
                self.pen_tracker.last_tilt_x = tilt_x;
                self.pen_tracker.last_tilt_y = tilt_y;
                self.pen_tracker.last_rotation = tracked_rotation;
                self.pen_tracker.last_pointer_flags = pointer_flags;
                self.pen_tracker.last_pen_flags = pen_flags;

                unsafe {
                    inject_synthetic_pen_frame(
                        self.pointer_device_handle,
                        x,
                        y,
                        hx,
                        hy,
                        pointer_flags,
                        button_change_type,
                        pen_flags,
                        pen_mask,
                        pressure_val,
                        rotation_val,
                        tilt_x,
                        tilt_y,
                    );
                }
            }
            PointerType::Touch => {
                let is_active = self.multitouch_map.contains_key(&event.pointer_id);
                let has_contact = event.buttons.contains(Button::PRIMARY) || event.pressure > 0.0;
                let mut should_remove = false;

                let (mut pointer_flags, button_change_type) = match event.event_type {
                    PointerEventType::DOWN => (
                        POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN,
                        POINTER_CHANGE_FIRSTBUTTON_DOWN,
                    ),
                    PointerEventType::MOVE | PointerEventType::OVER | PointerEventType::ENTER => {
                        if has_contact {
                            if is_active {
                                (
                                    POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE,
                                    POINTER_CHANGE_NONE,
                                )
                            } else {
                                (
                                    POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN,
                                    POINTER_CHANGE_FIRSTBUTTON_DOWN,
                                )
                            }
                        } else if is_active {
                            should_remove = true;
                            (POINTER_FLAG_UP, POINTER_CHANGE_FIRSTBUTTON_UP)
                        } else {
                            return;
                        }
                    }
                    PointerEventType::UP => {
                        if !is_active {
                            return;
                        }
                        should_remove = true;
                        (POINTER_FLAG_UP, POINTER_CHANGE_FIRSTBUTTON_UP)
                    }
                    PointerEventType::CANCEL | PointerEventType::LEAVE | PointerEventType::OUT => {
                        if !is_active {
                            return;
                        }
                        should_remove = true;
                        (
                            POINTER_FLAG_UP | POINTER_FLAG_CANCELED,
                            POINTER_CHANGE_FIRSTBUTTON_UP,
                        )
                    }
                };
                if event.is_primary {
                    pointer_flags |= POINTER_FLAG_PRIMARY;
                }

                unsafe {
                    let mut pointer_type_info = POINTER_TYPE_INFO {
                        type_: PT_TOUCH,
                        u: std::mem::zeroed(),
                    };

                    let mut pointer_touch_info: POINTER_TOUCH_INFO = std::mem::zeroed();
                    pointer_touch_info.pointerInfo = std::mem::zeroed();
                    pointer_touch_info.pointerInfo.pointerType = PT_TOUCH;
                    pointer_touch_info.pointerInfo.pointerFlags = pointer_flags;
                    pointer_touch_info.pointerInfo.pointerId = (event.pointer_id.abs() % 5) as u32;
                    pointer_touch_info.pointerInfo.ptPixelLocation = POINT { x, y };
                    pointer_touch_info.pointerInfo.ptHimetricLocation = POINT { x: hx, y: hy };
                    pointer_touch_info.pointerInfo.ptPixelLocationRaw = POINT { x, y };
                    pointer_touch_info.pointerInfo.ptHimetricLocationRaw = POINT { x: hx, y: hy };
                    pointer_touch_info.pointerInfo.historyCount = 1;
                    pointer_touch_info.touchFlags = TOUCH_FLAG_NONE;
                    pointer_touch_info.touchMask = TOUCH_MASK_PRESSURE;
                    pointer_touch_info.pressure = ((event.pressure.clamp(0.0, 1.0)) * 1024f64) as u32;
                    pointer_touch_info.pointerInfo.ButtonChangeType = button_change_type;

                    *pointer_type_info.u.touchInfo_mut() = pointer_touch_info;
                    self.multitouch_map
                        .insert(event.pointer_id, pointer_type_info);

                    self.touch_buf.clear();
                    for (_i, info) in self.multitouch_map.iter() {
                        self.touch_buf.push(*info);
                    }

                    InjectSyntheticPointerInput(
                        self.touch_device_handle,
                        self.touch_buf.as_ptr(),
                        self.touch_buf.len() as u32,
                    );

                    if should_remove {
                        self.multitouch_map.remove(&event.pointer_id);
                    }
                }
            }
            PointerType::Mouse => {
                let mut dw_flags = 0;

                match event.event_type {
                    PointerEventType::DOWN => match event.buttons {
                        Button::PRIMARY => {
                            dw_flags |= MOUSEEVENTF_LEFTDOWN;
                        }
                        Button::SECONDARY => {
                            dw_flags |= MOUSEEVENTF_RIGHTDOWN;
                        }
                        Button::AUXILARY => {
                            dw_flags |= MOUSEEVENTF_MIDDLEDOWN;
                        }
                        _ => {}
                    },
                    PointerEventType::MOVE | PointerEventType::OVER | PointerEventType::ENTER => {
                        unsafe { SetCursorPos(screen_x, screen_y) };
                    }
                    PointerEventType::UP => match event.button {
                        Button::PRIMARY => {
                            dw_flags |= MOUSEEVENTF_LEFTUP;
                        }
                        Button::SECONDARY => {
                            dw_flags |= MOUSEEVENTF_RIGHTUP;
                        }
                        Button::AUXILARY => {
                            dw_flags |= MOUSEEVENTF_MIDDLEUP;
                        }
                        _ => {}
                    },
                    PointerEventType::CANCEL | PointerEventType::LEAVE | PointerEventType::OUT => {
                        dw_flags |= MOUSEEVENTF_LEFTUP;
                    }
                }
                unsafe { mouse_event(dw_flags, 0, 0, 0, 0) };
            }
            PointerType::Unknown => {}
        }
    }

    fn send_keyboard_event(&mut self, event: &KeyboardEvent) {
        if matches!(event.event_type, KeyboardEventType::DOWN) {
            self.exit_pen_hover_if_needed();
        }
        if let Some((vk, extended)) = map_dom_code_to_vk(&event.code, event.location) {
            match event.event_type {
                KeyboardEventType::DOWN => {
                    if event.ctrl && !is_ctrl_vk(vk) {
                        let m = (VK_LCONTROL as u16, false);
                        send_win32_vk(m.0, m.1, false);
                        self.pressed_vks.insert(m);
                    }
                    if event.alt && !is_alt_vk(vk) {
                        let m = (VK_LMENU as u16, false);
                        send_win32_vk(m.0, m.1, false);
                        self.pressed_vks.insert(m);
                    }
                    if event.meta && !is_meta_vk(vk) {
                        let m = (VK_LWIN as u16, true);
                        send_win32_vk(m.0, m.1, false);
                        self.pressed_vks.insert(m);
                    }
                    if event.shift && !is_shift_vk(vk) {
                        let m = (VK_LSHIFT as u16, false);
                        send_win32_vk(m.0, m.1, false);
                        self.pressed_vks.insert(m);
                    }
                    send_win32_vk(vk, extended, false);
                    self.pressed_vks.insert((vk, extended));
                }
                KeyboardEventType::REPEAT => {
                    send_win32_vk(vk, extended, false);
                }
                KeyboardEventType::UP => {
                    send_win32_vk(vk, extended, true);
                    self.pressed_vks.remove(&(vk, extended));
                    if event.shift && !is_shift_vk(vk) {
                        let m = (VK_LSHIFT as u16, false);
                        send_win32_vk(m.0, m.1, true);
                        self.pressed_vks.remove(&m);
                    }
                    if event.meta && !is_meta_vk(vk) {
                        let m = (VK_LWIN as u16, true);
                        send_win32_vk(m.0, m.1, true);
                        self.pressed_vks.remove(&m);
                    }
                    if event.alt && !is_alt_vk(vk) {
                        let m = (VK_LMENU as u16, false);
                        send_win32_vk(m.0, m.1, true);
                        self.pressed_vks.remove(&m);
                    }
                    if event.ctrl && !is_ctrl_vk(vk) {
                        let m = (VK_LCONTROL as u16, false);
                        send_win32_vk(m.0, m.1, true);
                        self.pressed_vks.remove(&m);
                    }
                }
            }
        } else {
            self.autopilot_device.send_keyboard_event(event);
        }
    }

    fn set_capturable(&mut self, capturable: Box<dyn Capturable>) {
        let (hx_scale, hy_scale) = query_himetric_per_px(capturable.as_ref());
        self.himetric_per_px_x = hx_scale;
        self.himetric_per_px_y = hy_scale;
        self.capturable = capturable.clone();
        self.autopilot_device.set_capturable(capturable);
        self.pen_tracker = PenStateTracker::default();
        self.multitouch_map.clear();
    }

    fn device_type(&self) -> InputDeviceType {
        InputDeviceType::WindowsInput
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_transform_tilt_for_orientation() {
        assert_eq!(transform_tilt_for_orientation(20, -10, 0), (20, -10));
        assert_eq!(transform_tilt_for_orientation(20, -10, 90), (10, 20));
        assert_eq!(transform_tilt_for_orientation(20, -10, 180), (-20, 10));
        assert_eq!(transform_tilt_for_orientation(20, -10, 270), (-10, -20));
        assert_eq!(transform_tilt_for_orientation(120, -120, 0), (90, -90));
    }

    #[test]
    fn test_map_pen_rotation() {
        assert_eq!(map_pen_rotation(-1, 0), None);
        assert_eq!(map_pen_rotation(-1, 90), None);
        assert_eq!(map_pen_rotation(45, 0), Some(45));
        assert_eq!(map_pen_rotation(350, 90), Some(80));
        assert_eq!(map_pen_rotation(0, 270), Some(270));
    }

    #[test]
    fn test_compute_pixel_and_himetric_subpixel() {
        let scale = HIMETRIC_PER_INCH / 96.0;
        // Two normalized X values that round to the exact same integer pixel (500)
        let (x1, _y1, hx1, _hy1) =
            compute_pixel_and_himetric(0, 0, 1920, 1080, 500.1 / 1919.0, 0.5, scale, scale);
        let (x2, _y2, hx2, _hy2) =
            compute_pixel_and_himetric(0, 0, 1920, 1080, 500.4 / 1919.0, 0.5, scale, scale);
        assert_eq!(x1, 500);
        assert_eq!(x2, 500);
        assert!(hx2 > hx1, "expected distinct sub-pixel HIMETRIC coords: {hx1} vs {hx2}");
    }

    #[test]
    fn test_map_dom_code_to_vk() {
        assert_eq!(map_dom_code_to_vk("KeyZ", KeyboardLocation::STANDARD), Some((0x5A, false)));
        assert_eq!(map_dom_code_to_vk("KeyY", KeyboardLocation::STANDARD), Some((0x59, false)));
        assert_eq!(map_dom_code_to_vk("Digit1", KeyboardLocation::STANDARD), Some((0x31, false)));
        assert_eq!(map_dom_code_to_vk("Digit1", KeyboardLocation::NUMPAD), Some((VK_NUMPAD1 as u16, false)));
        assert_eq!(map_dom_code_to_vk("ControlLeft", KeyboardLocation::LEFT), Some((VK_LCONTROL as u16, false)));
        assert_eq!(map_dom_code_to_vk("ControlRight", KeyboardLocation::RIGHT), Some((VK_RCONTROL as u16, true)));
        assert_eq!(map_dom_code_to_vk("AltLeft", KeyboardLocation::LEFT), Some((VK_LMENU as u16, false)));
        assert_eq!(map_dom_code_to_vk("MetaLeft", KeyboardLocation::LEFT), Some((VK_LWIN as u16, true)));
        assert_eq!(map_dom_code_to_vk("Delete", KeyboardLocation::STANDARD), Some((VK_DELETE as u16, true)));
        assert_eq!(map_dom_code_to_vk("PageUp", KeyboardLocation::STANDARD), Some((VK_PRIOR as u16, true)));
        assert_eq!(map_dom_code_to_vk("PageDown", KeyboardLocation::STANDARD), Some((VK_NEXT as u16, true)));
        assert_eq!(map_dom_code_to_vk("Equal", KeyboardLocation::STANDARD), Some((VK_OEM_PLUS as u16, false)));
        assert_eq!(map_dom_code_to_vk("F5", KeyboardLocation::STANDARD), Some((VK_F5 as u16, false)));
        assert_eq!(map_dom_code_to_vk("UnknownKey", KeyboardLocation::STANDARD), None);
    }

    #[test]
    fn test_compute_pen_flags_eraser_states() {
        assert_eq!(compute_pen_flags(false, false, false), PEN_FLAG_NONE);
        assert_eq!(compute_pen_flags(false, false, true), PEN_FLAG_NONE);
        assert_eq!(compute_pen_flags(false, true, false), PEN_FLAG_INVERTED);
        assert_eq!(compute_pen_flags(false, true, true), PEN_FLAG_INVERTED | PEN_FLAG_ERASER);
        assert_eq!(compute_pen_flags(true, false, true), PEN_FLAG_BARREL);
        assert_eq!(
            compute_pen_flags(true, true, true),
            PEN_FLAG_BARREL | PEN_FLAG_INVERTED | PEN_FLAG_ERASER
        );
    }

    #[test]
    fn test_inject_synthetic_pen_eraser_lifecycle() {
        unsafe {
            let handle = CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_DEFAULT);
            if handle.is_null() {
                return;
            }
            let mut cur = POINT { x: 100, y: 100 };
            GetCursorPos(&mut cur);
            let vleft = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vtop = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vx = (cur.x - vleft).max(0);
            let vy = (cur.y - vtop).max(0);
            let scale = HIMETRIC_PER_INCH / 96.0;
            let hx = ((vx as f64) * scale).round() as i32;
            let hy = ((vy as f64) * scale).round() as i32;
            let mask = PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y;

            // 1. Hover inverted (eraser)
            let ok_hover = inject_synthetic_pen_frame(
                handle,
                vx,
                vy,
                hx,
                hy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE,
                compute_pen_flags(false, true, false),
                mask,
                0,
                0,
                0,
                0,
            );
            // 2. Contact down with inverted + eraser
            let ok_down = inject_synthetic_pen_frame(
                handle,
                vx,
                vy,
                hx,
                hy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN,
                POINTER_CHANGE_FIRSTBUTTON_DOWN,
                compute_pen_flags(false, true, true),
                mask,
                512,
                0,
                0,
                0,
            );
            // 3. Lift up
            let ok_up = inject_synthetic_pen_frame(
                handle,
                vx,
                vy,
                hx,
                hy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
                POINTER_CHANGE_FIRSTBUTTON_UP,
                compute_pen_flags(false, true, false),
                mask,
                0,
                0,
                0,
                0,
            );
            // 4. Leave range
            let ok_leave = inject_synthetic_pen_frame(
                handle,
                vx,
                vy,
                hx,
                hy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE,
                compute_pen_flags(false, true, false),
                mask,
                0,
                0,
                0,
                0,
            );
            DestroySyntheticPointerDevice(handle);
            assert_ne!(ok_hover, 0, "Synthetic eraser hover frame failed");
            assert_ne!(ok_down, 0, "Synthetic eraser contact down frame failed");
            assert_ne!(ok_up, 0, "Synthetic eraser lift up frame failed");
            assert_ne!(ok_leave, 0, "Synthetic eraser out-of-range frame failed");
        }
    }

    #[test]
    fn test_build_win32_key_input_alt_uses_scancode() {
        unsafe {
            let alt_down = build_win32_key_input(VK_LMENU as u16, false, false);
            let ki_alt = alt_down.u.ki();
            assert_eq!(ki_alt.wVk, 0);
            assert_eq!(ki_alt.wScan, 0x38);
            assert_ne!(ki_alt.dwFlags & KEYEVENTF_SCANCODE, 0);
            assert_eq!(ki_alt.dwFlags & KEYEVENTF_KEYUP, 0);

            let ralt_up = build_win32_key_input(VK_RMENU as u16, true, true);
            let ki_ralt = ralt_up.u.ki();
            assert_eq!(ki_ralt.wVk, 0);
            assert_ne!(ki_ralt.dwFlags & KEYEVENTF_SCANCODE, 0);
            assert_ne!(ki_ralt.dwFlags & KEYEVENTF_EXTENDEDKEY, 0);
            assert_ne!(ki_ralt.dwFlags & KEYEVENTF_KEYUP, 0);

            let z_down = build_win32_key_input(0x5A, false, false);
            let ki_z = z_down.u.ki();
            assert_eq!(ki_z.wVk, 0x5A);
            assert_ne!(ki_z.wScan, 0);
            assert_eq!(ki_z.dwFlags & KEYEVENTF_SCANCODE, 0);
        }
    }

    #[test]
    fn test_inject_synthetic_pen_with_himetric() {
        unsafe {
            let handle = CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_DEFAULT);
            if handle.is_null() {
                return;
            }
            let mut cur = POINT { x: 100, y: 100 };
            GetCursorPos(&mut cur);
            let vleft = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vtop = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vx = (cur.x - vleft).max(0);
            let vy = (cur.y - vtop).max(0);
            let scale = HIMETRIC_PER_INCH / 96.0;
            let hx = ((vx as f64 + 0.25) * scale).round() as i32;
            let hy = ((vy as f64 + 0.25) * scale).round() as i32;

            let mut info = POINTER_TYPE_INFO {
                type_: PT_PEN,
                u: std::mem::zeroed(),
            };
            *info.u.penInfo_mut() = POINTER_PEN_INFO {
                pointerInfo: POINTER_INFO {
                    pointerType: PT_PEN,
                    pointerId: 0,
                    frameId: 0,
                    pointerFlags: POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                    sourceDevice: null_mut(),
                    hwndTarget: null_mut(),
                    ptPixelLocation: POINT { x: vx, y: vy },
                    ptHimetricLocation: POINT { x: hx, y: hy },
                    ptPixelLocationRaw: POINT { x: vx, y: vy },
                    ptHimetricLocationRaw: POINT { x: hx, y: hy },
                    dwTime: 0,
                    historyCount: 1,
                    InputData: 0,
                    dwKeyStates: 0,
                    PerformanceCount: 0,
                    ButtonChangeType: POINTER_CHANGE_NONE,
                },
                penFlags: PEN_FLAG_NONE,
                penMask: PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y,
                pressure: 0,
                rotation: 0,
                tiltX: 0,
                tiltY: 0,
            };
            let ok = InjectSyntheticPointerInput(handle, &info, 1);
            // Leave range cleanly
            info.u.penInfo_mut().pointerInfo.pointerFlags = POINTER_FLAG_PRIMARY | POINTER_FLAG_UPDATE;
            InjectSyntheticPointerInput(handle, &info, 1);
            DestroySyntheticPointerDevice(handle);
            assert_ne!(ok, 0, "InjectSyntheticPointerInput failed with non-zero ptHimetricLocation");
        }
    }
}
