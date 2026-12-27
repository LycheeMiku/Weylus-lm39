use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::warn;
use winapi::shared::minwindef::{DWORD, UINT};
use winapi::shared::windef::{HWND, POINT};
use winapi::um::winuser::*;

use crate::capturable::{Capturable, Geometry};
use crate::input::autopilot_device::AutoPilotDevice;
use crate::input::device::{InputDevice, InputDeviceType};
use crate::protocol::{
    Button, KeyboardEvent, KeyboardEventType, KeyboardLocation, PointerEvent, PointerEventType,
    PointerType, WheelEvent,
};
use crate::websocket::HighResSleeper;

const PEN_FEEDBACK_MODE: u32 = POINTER_FEEDBACK_NONE;
const MIN_TRANSITION_GAP_US: u64 = 1_000;
const MAX_CONSECUTIVE_INJECT_FAILURES: u32 = 5;
const TRACE_MAX_BYTES: u64 = 256 * 1024;
const SYSCALL_HANG_WARN_MS: u64 = 1_500;
const STRAY_ZERO_CONTACT_MIN_EVENTS: u8 = 4;
const STRAY_ZERO_CONTACT_MIN_MS: u64 = 120;

fn freeze_trace_path() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local_app_data).join("Weylus");
        let _ = fs::create_dir_all(&dir);
        dir.join("freeze_trace.log")
    } else {
        std::env::temp_dir().join("weylus_freeze_trace.log")
    }
}

fn append_trace_line(line: &str, truncate_if_large: bool) {
    let path = freeze_trace_path();
    let too_large = truncate_if_large
        && fs::metadata(&path)
            .map(|m| m.len() > TRACE_MAX_BYTES)
            .unwrap_or(false);
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if too_large {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    if let Ok(mut f) = opts.open(&path) {
        let ts_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(f, "[{ts_ms}] {line}");
        let _ = f.flush();
        let _ = f.sync_data();
    }
}

struct SyscallWatchdogState {
    epoch: Instant,
    stop: Mutex<bool>,
    cv: Condvar,
    in_syscall: AtomicBool,
    seq: AtomicU64,
    start_ms: AtomicU64,
    flags: AtomicU32,
    btn_change: AtomicU32,
    pen_flags: AtomicU32,
    x: AtomicI32,
    y: AtomicI32,
}

struct SyscallWatchdog {
    state: Arc<SyscallWatchdogState>,
    handle: Option<JoinHandle<()>>,
}

impl SyscallWatchdog {
    fn new() -> Self {
        let state = Arc::new(SyscallWatchdogState {
            epoch: Instant::now(),
            stop: Mutex::new(false),
            cv: Condvar::new(),
            in_syscall: AtomicBool::new(false),
            seq: AtomicU64::new(0),
            start_ms: AtomicU64::new(0),
            flags: AtomicU32::new(0),
            btn_change: AtomicU32::new(0),
            pen_flags: AtomicU32::new(0),
            x: AtomicI32::new(0),
            y: AtomicI32::new(0),
        });
        append_trace_line(
            "[START] WindowsInput initialized (feedback=POINTER_FEEDBACK_NONE, himetric=0, historyCount=0)",
            true,
        );
        let wstate = state.clone();
        let handle = std::thread::Builder::new()
            .name("weylus-syscall-watchdog".to_string())
            .spawn(move || {
                let mut reported_seq: Option<u64> = None;
                let mut guard = match wstate.stop.lock() {
                    Ok(g) => g,
                    Err(e) => e.into_inner(),
                };
                while !*guard {
                    let (g, _) = match wstate.cv.wait_timeout(guard, Duration::from_millis(500)) {
                        Ok(res) => res,
                        Err(e) => e.into_inner(),
                    };
                    guard = g;
                    if *guard {
                        break;
                    }
                    if wstate.in_syscall.load(Ordering::Acquire) {
                        let seq = wstate.seq.load(Ordering::Acquire);
                        let start_ms = wstate.start_ms.load(Ordering::Relaxed);
                        let flags = wstate.flags.load(Ordering::Relaxed);
                        let btn_change = wstate.btn_change.load(Ordering::Relaxed);
                        let pen_flags = wstate.pen_flags.load(Ordering::Relaxed);
                        let x = wstate.x.load(Ordering::Relaxed);
                        let y = wstate.y.load(Ordering::Relaxed);
                        let now_ms = wstate.epoch.elapsed().as_millis() as u64;
                        let hung_ms = now_ms.saturating_sub(start_ms);
                        if hung_ms >= SYSCALL_HANG_WARN_MS
                            && reported_seq != Some(seq)
                            && wstate.in_syscall.load(Ordering::Acquire)
                            && wstate.seq.load(Ordering::Acquire) == seq
                        {
                            reported_seq = Some(seq);
                            let msg = format!(
                                "[FREEZE] InjectSyntheticPointerInput hung >= {hung_ms}ms! seq={seq} flags={flags:#x} btn={btn_change} pen={pen_flags:#x} pos=({x},{y})"
                            );
                            append_trace_line(&msg, false);
                            warn!("{msg}");
                        }
                    }
                }
            })
            .ok();
        Self { state, handle }
    }

    fn begin(&self, x: i32, y: i32, flags: u32, btn_change: u32, pen_flags: u32) {
        let now_ms = self.state.epoch.elapsed().as_millis() as u64;
        self.state.x.store(x, Ordering::Relaxed);
        self.state.y.store(y, Ordering::Relaxed);
        self.state.flags.store(flags, Ordering::Relaxed);
        self.state.btn_change.store(btn_change, Ordering::Relaxed);
        self.state.pen_flags.store(pen_flags, Ordering::Relaxed);
        self.state.start_ms.store(now_ms, Ordering::Relaxed);
        self.state.seq.fetch_add(1, Ordering::Release);
        self.state.in_syscall.store(true, Ordering::Release);
    }

    fn end(&self) {
        self.state.in_syscall.store(false, Ordering::Release);
    }
}

impl Drop for SyscallWatchdog {
    fn drop(&mut self) {
        if let Ok(mut stop) = self.state.stop.lock() {
            *stop = true;
            self.state.cv.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PenIdleAction {
    None,
    ExitHover,
    CancelContact,
}

fn pen_idle_action(in_range: bool, in_contact: bool, idle_for: Duration) -> PenIdleAction {
    if in_contact && idle_for >= Duration::from_millis(1500) {
        PenIdleAction::CancelContact
    } else if in_range && !in_contact && idle_for >= Duration::from_millis(1200) {
        PenIdleAction::ExitHover
    } else {
        PenIdleAction::None
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PenContactDecision {
    Process { is_contact: bool, is_leave: bool },
    Ignore,
}

#[allow(clippy::too_many_arguments)]
fn evaluate_pen_contact_event(
    in_contact: bool,
    contact_pointer_id: Option<i64>,
    event_type: PointerEventType,
    pointer_id: i64,
    has_primary: bool,
    pressure: f64,
    zero_contact_streak: &mut u8,
    zero_contact_since: &mut Option<Instant>,
    now: Instant,
) -> PenContactDecision {
    if event_type == PointerEventType::DOWN {
        *zero_contact_streak = 0;
        *zero_contact_since = None;
        return PenContactDecision::Process {
            is_contact: true,
            is_leave: false,
        };
    }

    if in_contact {
        if let Some(active_id) = contact_pointer_id {
            if pointer_id != active_id {
                return PenContactDecision::Ignore;
            }
        }

        match event_type {
            PointerEventType::ENTER | PointerEventType::OVER => {
                return PenContactDecision::Ignore;
            }
            PointerEventType::UP => {
                *zero_contact_streak = 0;
                *zero_contact_since = None;
                return PenContactDecision::Process {
                    is_contact: false,
                    is_leave: false,
                };
            }
            PointerEventType::CANCEL | PointerEventType::LEAVE | PointerEventType::OUT => {
                *zero_contact_streak = 0;
                *zero_contact_since = None;
                return PenContactDecision::Process {
                    is_contact: false,
                    is_leave: true,
                };
            }
            PointerEventType::MOVE => {
                if has_primary || pressure > 0.0 {
                    *zero_contact_streak = 0;
                    *zero_contact_since = None;
                    return PenContactDecision::Process {
                        is_contact: true,
                        is_leave: false,
                    };
                }
                *zero_contact_streak = zero_contact_streak.saturating_add(1);
                let since = *zero_contact_since.get_or_insert(now);
                if *zero_contact_streak >= STRAY_ZERO_CONTACT_MIN_EVENTS
                    && now.saturating_duration_since(since)
                        >= Duration::from_millis(STRAY_ZERO_CONTACT_MIN_MS)
                {
                    *zero_contact_streak = 0;
                    *zero_contact_since = None;
                    return PenContactDecision::Process {
                        is_contact: false,
                        is_leave: false,
                    };
                }
                return PenContactDecision::Ignore;
            }
            PointerEventType::DOWN => unreachable!(),
        }
    }

    *zero_contact_streak = 0;
    *zero_contact_since = None;
    let is_leave = matches!(
        event_type,
        PointerEventType::CANCEL | PointerEventType::LEAVE | PointerEventType::OUT
    );
    let is_contact = match event_type {
        PointerEventType::MOVE => has_primary || pressure > 0.0,
        _ => false,
    };
    PenContactDecision::Process {
        is_contact,
        is_leave,
    }
}

fn update_adaptive_backoff(current_backoff_us: u64, call_duration: Duration) -> u64 {
    if call_duration >= Duration::from_millis(40) {
        16_000
    } else if call_duration >= Duration::from_millis(15) {
        current_backoff_us.max(8_000)
    } else if call_duration < Duration::from_millis(5) {
        current_backoff_us.saturating_sub(2_000)
    } else {
        current_backoff_us
    }
}

#[derive(Default, Debug, Clone, Copy)]
struct PenStateTracker {
    in_range: bool,
    in_contact: bool,
    contact_pointer_id: Option<i64>,
    zero_contact_move_streak: u8,
    zero_contact_since: Option<Instant>,
    barrel_down: bool,
    eraser_down: bool,
    has_last: bool,
    last_x: i32,
    last_y: i32,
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
    sleeper: HighResSleeper,
    syscall_watchdog: SyscallWatchdog,
    last_inject_at: Option<Instant>,
    last_pen_activity: Option<Instant>,
    backoff_us: u64,
    consecutive_inject_failures: u32,
    last_inject_warn_at: Option<Instant>,
    pub stylus_only: bool,
    pub orientation: u16,
    pub pressure_sensitivity: f64,
    pub stroke_smoothing: f64,
    pub anti_staircase: bool,
}

impl WindowsInput {
    pub fn new(capturable: Box<dyn Capturable>) -> Self {
        unsafe {
            Self {
                capturable: capturable.clone(),
                autopilot_device: AutoPilotDevice::new(capturable),
                pointer_device_handle: CreateSyntheticPointerDevice(PT_PEN, 1, PEN_FEEDBACK_MODE),
                touch_device_handle: null_mut(),
                multitouch_map: HashMap::new(),
                touch_buf: Vec::with_capacity(5),
                pen_tracker: PenStateTracker::default(),
                pressed_vks: HashSet::new(),
                sleeper: HighResSleeper::new(),
                syscall_watchdog: SyscallWatchdog::new(),
                last_inject_at: None,
                last_pen_activity: None,
                backoff_us: 0,
                consecutive_inject_failures: 0,
                last_inject_warn_at: None,
                stylus_only: false,
                orientation: 0,
                pressure_sensitivity: 1.0,
                stroke_smoothing: 0.45,
                anti_staircase: true,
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

    fn can_log_warn(&mut self) -> bool {
        let now = Instant::now();
        if self
            .last_inject_warn_at
            .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(2))
        {
            self.last_inject_warn_at = Some(now);
            true
        } else {
            false
        }
    }

    fn reset_pen_device(&mut self) {
        warn!("Resetting synthetic pen device to recover win32k pointer state");
        append_trace_line("[RESET] Resetting synthetic pen device", false);
        unsafe {
            if !self.pointer_device_handle.is_null() {
                DestroySyntheticPointerDevice(self.pointer_device_handle);
            }
            self.pointer_device_handle =
                CreateSyntheticPointerDevice(PT_PEN, 1, PEN_FEEDBACK_MODE);
        }
        self.pen_tracker = PenStateTracker::default();
        self.consecutive_inject_failures = 0;
        self.last_pen_activity = None;
    }

    #[allow(clippy::too_many_arguments)]
    fn inject_pen_frame_checked(
        &mut self,
        x: i32,
        y: i32,
        pointer_flags: u32,
        button_change_type: u32,
        pen_flags: u32,
        pen_mask: u32,
        pressure: u32,
        rotation: u32,
        tilt_x: i32,
        tilt_y: i32,
        min_gap_us: u64,
    ) -> bool {
        if self.pointer_device_handle.is_null() {
            self.pointer_device_handle =
                unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, PEN_FEEDBACK_MODE) };
            if self.pointer_device_handle.is_null() {
                if self.can_log_warn() {
                    let err = std::io::Error::last_os_error();
                    let msg = format!(
                        "[ERR] Synthetic pen device handle is null and creation failed: {err}"
                    );
                    append_trace_line(&msg, false);
                    warn!("{msg}");
                }
                return false;
            }
        }

        let required_gap_us = min_gap_us.max(self.backoff_us);
        if required_gap_us > 0 {
            if let Some(prev) = self.last_inject_at {
                let elapsed_us = prev.elapsed().as_micros() as u64;
                if elapsed_us < required_gap_us {
                    self.sleeper.sleep_micros(required_gap_us - elapsed_us);
                }
            }
        }

        let is_transition = (pointer_flags & (POINTER_FLAG_DOWN | POINTER_FLAG_UP)) != 0
            || (pointer_flags & POINTER_FLAG_INRANGE) == 0
            || button_change_type != POINTER_CHANGE_NONE;
        if is_transition && tracing::enabled!(tracing::Level::DEBUG) {
            append_trace_line(
                &format!(
                    "[TX] flags={pointer_flags:#x} btn={button_change_type} pen={pen_flags:#x} mask={pen_mask:#x} p={pressure} pos=({x},{y})"
                ),
                false,
            );
        }

        self.syscall_watchdog
            .begin(x, y, pointer_flags, button_change_type, pen_flags);
        let t0 = Instant::now();
        let ret = unsafe {
            inject_synthetic_pen_frame(
                self.pointer_device_handle,
                x,
                y,
                pointer_flags,
                button_change_type,
                pen_flags,
                pen_mask,
                pressure,
                rotation,
                tilt_x,
                tilt_y,
            )
        };
        let elapsed = t0.elapsed();
        self.syscall_watchdog.end();
        self.last_inject_at = Some(Instant::now());
        self.backoff_us = update_adaptive_backoff(self.backoff_us, elapsed);

        if elapsed >= Duration::from_millis(50) {
            let msg = format!(
                "[SLOW] InjectSyntheticPointerInput stalled for {}ms (flags={pointer_flags:#x} btn={button_change_type} backoff={}us)",
                elapsed.as_millis(),
                self.backoff_us
            );
            append_trace_line(&msg, false);
            if self.can_log_warn() {
                warn!("{msg}");
            }
        }

        if ret != 0 {
            self.consecutive_inject_failures = 0;
            true
        } else {
            self.consecutive_inject_failures = self.consecutive_inject_failures.saturating_add(1);
            let err = std::io::Error::last_os_error();
            let msg = format!(
                "[ERR] InjectSyntheticPointerInput failed (flags={pointer_flags:#x}, change={button_change_type}, err={err}, streak={})",
                self.consecutive_inject_failures
            );
            append_trace_line(&msg, false);
            if self.can_log_warn() {
                warn!("{msg}");
            }
            false
        }
    }

    fn force_pen_leave(&mut self, canceled: bool) {
        if !self.pen_tracker.in_range && !self.pen_tracker.in_contact {
            return;
        }
        let x = self.pen_tracker.last_x;
        let y = self.pen_tracker.last_y;
        let pen_flags =
            compute_pen_flags(self.pen_tracker.barrel_down, self.pen_tracker.eraser_down, false);

        if self.pen_tracker.in_contact {
            let btn_up = if self.pen_tracker.barrel_down {
                POINTER_CHANGE_SECONDBUTTON_UP
            } else {
                POINTER_CHANGE_FIRSTBUTTON_UP
            };
            let mut up_flags = POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP;
            if canceled {
                up_flags |= POINTER_FLAG_CANCELED;
            }
            let ok = self.inject_pen_frame_checked(
                x,
                y,
                up_flags,
                btn_up,
                pen_flags,
                PEN_MASK_NONE,
                0,
                0,
                0,
                0,
                MIN_TRANSITION_GAP_US,
            );
            if !ok {
                self.reset_pen_device();
                return;
            }
        }

        let ok = self.inject_pen_frame_checked(
            x,
            y,
            POINTER_FLAG_UPDATE,
            POINTER_CHANGE_NONE,
            pen_flags,
            PEN_MASK_NONE,
            0,
            0,
            0,
            0,
            MIN_TRANSITION_GAP_US,
        );
        if !ok {
            self.reset_pen_device();
            return;
        }

        self.pen_tracker = PenStateTracker::default();
        self.last_pen_activity = None;
    }

    fn release_all_touches(&mut self) {
        if self.multitouch_map.is_empty() || self.touch_device_handle.is_null() {
            self.multitouch_map.clear();
            return;
        }
        unsafe {
            self.touch_buf.clear();
            for info in self.multitouch_map.values_mut() {
                let ti = info.u.touchInfo_mut();
                ti.pointerInfo.pointerFlags =
                    (ti.pointerInfo.pointerFlags & POINTER_FLAG_PRIMARY)
                        | POINTER_FLAG_UP
                        | POINTER_FLAG_CANCELED;
                ti.pointerInfo.ButtonChangeType = POINTER_CHANGE_FIRSTBUTTON_UP;
                self.touch_buf.push(*info);
            }
            if !self.touch_buf.is_empty() {
                let ok = InjectSyntheticPointerInput(
                    self.touch_device_handle,
                    self.touch_buf.as_ptr(),
                    self.touch_buf.len() as u32,
                );
                if ok == 0 && self.can_log_warn() {
                    let err = std::io::Error::last_os_error();
                    warn!("Failed to release active synthetic touch contacts: {err}");
                }
            }
        }
        self.multitouch_map.clear();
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

fn anti_staircase_min_step_px(anti_staircase: bool, stroke_smoothing: f64) -> f64 {
    if !anti_staircase {
        return 0.0;
    }
    let s = stroke_smoothing.clamp(0.0, 1.0);
    if s <= 0.001 {
        1.15
    } else {
        1.1 + s * 0.9
    }
}

#[allow(clippy::too_many_arguments)]
fn should_skip_contact_update(
    x: i32,
    y: i32,
    pressure: u32,
    last_x: i32,
    last_y: i32,
    last_pressure: u32,
    elapsed_since_last_inject: Option<Duration>,
    min_step_px: f64,
) -> bool {
    let dx = (x - last_x) as f64;
    let dy = (y - last_y) as f64;
    let dist_sq = dx * dx + dy * dy;
    let pressure_delta = pressure.abs_diff(last_pressure);
    let elapsed_ms = elapsed_since_last_inject.map_or(u64::MAX, |d| d.as_millis() as u64);

    if dist_sq == 0.0 {
        pressure_delta < 32 && elapsed_ms < 300
    } else if min_step_px > 0.0 && dist_sq < min_step_px * min_step_px {
        pressure_delta < 48 && elapsed_ms < 25
    } else {
        false
    }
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

#[allow(clippy::too_many_arguments)]
unsafe fn inject_synthetic_pen_frame(
    handle: *mut HSYNTHETICPOINTERDEVICE__,
    x: i32,
    y: i32,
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
            ptHimetricLocation: POINT { x: 0, y: 0 },
            ptPixelLocationRaw: POINT { x: 0, y: 0 },
            ptHimetricLocationRaw: POINT { x: 0, y: 0 },
            dwTime: 0,
            historyCount: 0,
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

fn compute_virtual_pixel(
    offset_x: i32,
    offset_y: i32,
    width: u32,
    height: u32,
    tx: f64,
    ty: f64,
) -> (i32, i32) {
    let max_x = (offset_x + width as i32 - 1).max(offset_x);
    let max_y = (offset_y + height as i32 - 1).max(offset_y);
    let x = ((offset_x as f64 + tx * (width as f64 - 1.0)).round() as i32).clamp(offset_x, max_x);
    let y = ((offset_y as f64 + ty * (height as f64 - 1.0)).round() as i32).clamp(offset_y, max_y);
    (x, y)
}

impl Drop for WindowsInput {
    fn drop(&mut self) {
        if tracing::enabled!(tracing::Level::DEBUG) {
            append_trace_line("[DROP] WindowsInput dropping", false);
        }
        // Release any keys still held down to prevent stuck modifiers on abrupt disconnect
        for &(vk, extended) in self.pressed_vks.iter() {
            send_win32_vk(vk, extended, true);
        }
        self.pressed_vks.clear();

        self.force_pen_leave(true);
        self.release_all_touches();

        unsafe {
            if !self.pointer_device_handle.is_null() {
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
        self.force_pen_leave(false);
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
        stroke_smoothing: f64,
        anti_staircase: bool,
    ) {
        self.stylus_only = stylus_only;
        self.orientation = orientation;
        self.pressure_sensitivity = pressure_sensitivity;
        self.stroke_smoothing = stroke_smoothing.clamp(0.0, 1.0);
        self.anti_staircase = anti_staircase;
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

        // Virtual-screen pixel coordinates for synthetic pointer injection (output-only
        // HIMETRIC / Raw / historyCount fields are left zeroed so win32k fills them natively).
        let (x, y) = compute_virtual_pixel(offset_x, offset_y, width, height, tx, ty);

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
                let now = Instant::now();

                let (is_contact_event, is_leave_event) = match evaluate_pen_contact_event(
                    self.pen_tracker.in_contact,
                    self.pen_tracker.contact_pointer_id,
                    event.event_type,
                    event.pointer_id,
                    has_primary,
                    event.pressure,
                    &mut self.pen_tracker.zero_contact_move_streak,
                    &mut self.pen_tracker.zero_contact_since,
                    now,
                ) {
                    PenContactDecision::Process {
                        is_contact,
                        is_leave,
                    } => (is_contact, is_leave),
                    PenContactDecision::Ignore => return,
                };

                // Refresh watchdog activity after filtering stray hover/mismatched-pointer frames
                // so frontend static-press heartbeats keep long-press Ink-to-Shape alive without
                // letting hover spam suppress the stuck-contact watchdog.
                self.last_pen_activity = Some(now);

                if is_leave_event {
                    if !self.pen_tracker.in_range && !self.pen_tracker.in_contact {
                        return;
                    }
                    self.force_pen_leave(event.event_type == PointerEventType::CANCEL);
                    return;
                }

                let mut pointer_flags: u32 = POINTER_FLAG_PRIMARY;
                let mut button_change_type: u32 = POINTER_CHANGE_NONE;

                let (tilt_x, tilt_y) = self.transform_tilt(event.tilt_x, event.tilt_y);
                let mapped_rotation = map_pen_rotation(event.twist, self.orientation);
                let rotation_val = mapped_rotation.unwrap_or(0);
                let tracked_rotation = mapped_rotation.map(|r| r as i32).unwrap_or(-1);
                let mut hover_pen_mask = PEN_MASK_TILT_X | PEN_MASK_TILT_Y;
                if mapped_rotation.is_some() {
                    hover_pen_mask |= PEN_MASK_ROTATION;
                }
                let contact_pen_mask = PEN_MASK_PRESSURE | hover_pen_mask;

                // Windows Ink requires an out-of-range transition when flipping between pen nib
                // and inverted eraser so apps (e.g. OneNote) immediately switch cursor/tool state.
                if self.pen_tracker.in_range && self.pen_tracker.eraser_down != has_eraser {
                    self.force_pen_leave(false);
                }

                // Always synthesize a single INRANGE hover entry frame when entering directly into
                // contact from out-of-range so win32k / OneNote sees the strict state sequence:
                // INRANGE -> DOWN -> UPDATE -> UP -> OUT_OF_RANGE (also prevents stray 1px eraser dots).
                if !self.pen_tracker.in_range && is_contact_event {
                    let pre_hover_flags = compute_pen_flags(has_secondary, has_eraser, false);
                    let ok = self.inject_pen_frame_checked(
                        x,
                        y,
                        POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                        POINTER_CHANGE_NONE,
                        pre_hover_flags,
                        hover_pen_mask,
                        0,
                        rotation_val,
                        tilt_x,
                        tilt_y,
                        MIN_TRANSITION_GAP_US,
                    );
                    if ok {
                        self.pen_tracker.in_range = true;
                        self.pen_tracker.eraser_down = has_eraser;
                        self.pen_tracker.last_x = x;
                        self.pen_tracker.last_y = y;
                    } else if self.consecutive_inject_failures >= MAX_CONSECUTIVE_INJECT_FAILURES {
                        self.reset_pen_device();
                        return;
                    }
                }

                let pen_flags: u32 = compute_pen_flags(has_secondary, has_eraser, is_contact_event);

                let was_in_contact = self.pen_tracker.in_contact;
                let mut next_in_contact = was_in_contact;
                let next_in_range = true;
                let mut frame_pen_mask = hover_pen_mask;
                let mut frame_rotation = rotation_val;
                let mut frame_tilt_x = tilt_x;
                let mut frame_tilt_y = tilt_y;

                if is_contact_event {
                    // Contact down / drag
                    frame_pen_mask = contact_pen_mask;
                    pointer_flags |= POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
                    pointer_flags |= if has_secondary {
                        POINTER_FLAG_SECONDBUTTON
                    } else {
                        POINTER_FLAG_FIRSTBUTTON
                    };
                    if !was_in_contact {
                        pointer_flags |= POINTER_FLAG_DOWN;
                        button_change_type = if has_secondary {
                            POINTER_CHANGE_SECONDBUTTON_DOWN
                        } else {
                            POINTER_CHANGE_FIRSTBUTTON_DOWN
                        };
                        next_in_contact = true;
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
                } else {
                    // In-Range Hovering (no contact)
                    pointer_flags |= POINTER_FLAG_INRANGE;
                    if was_in_contact {
                        pointer_flags |= POINTER_FLAG_UP;
                        button_change_type = if self.pen_tracker.barrel_down {
                            POINTER_CHANGE_SECONDBUTTON_UP
                        } else {
                            POINTER_CHANGE_FIRSTBUTTON_UP
                        };
                        next_in_contact = false;
                        frame_pen_mask = PEN_MASK_NONE;
                        frame_rotation = 0;
                        frame_tilt_x = 0;
                        frame_tilt_y = 0;
                    } else {
                        pointer_flags |= POINTER_FLAG_UPDATE;
                    }
                }

                // Pressure is already mapped by the frontend curve (gamma + min_pressure);
                // keep linear mapping here to avoid double-gamma distortion.
                let pressure_val = if next_in_contact {
                    let p = event.pressure.clamp(0.0, 1.0);
                    ((p * 1024.0).round() as u32).clamp(1, 1024)
                } else {
                    0
                };

                // Deduplicate stationary UPDATE events with identical state
                let is_pure_update = button_change_type == POINTER_CHANGE_NONE
                    && (pointer_flags & POINTER_FLAG_UPDATE) != 0;
                if is_pure_update
                    && self.pen_tracker.has_last
                    && self.pen_tracker.last_x == x
                    && self.pen_tracker.last_y == y
                    && self.pen_tracker.last_pressure == pressure_val
                    && self.pen_tracker.last_tilt_x == frame_tilt_x
                    && self.pen_tracker.last_tilt_y == frame_tilt_y
                    && self.pen_tracker.last_rotation == tracked_rotation
                    && self.pen_tracker.last_pointer_flags == pointer_flags
                    && self.pen_tracker.last_pen_flags == pen_flags
                {
                    return;
                }

                // Suppress same-pixel pressure ripple and 1px staircase micro-steps during
                // active ink contact. last_pen_activity is already refreshed above so
                // long-press Ink-to-Shape heartbeats and idle watchdog remain intact.
                if is_pure_update
                    && next_in_contact
                    && !has_eraser
                    && self.pen_tracker.has_last
                    && self.pen_tracker.last_pointer_flags == pointer_flags
                    && self.pen_tracker.last_pen_flags == pen_flags
                {
                    let min_step_px =
                        anti_staircase_min_step_px(self.anti_staircase, self.stroke_smoothing);
                    let elapsed = self.last_inject_at.map(|t| t.elapsed());
                    if should_skip_contact_update(
                        x,
                        y,
                        pressure_val,
                        self.pen_tracker.last_x,
                        self.pen_tracker.last_y,
                        self.pen_tracker.last_pressure,
                        elapsed,
                        min_step_px,
                    ) {
                        return;
                    }
                }

                let min_gap_us = if button_change_type != POINTER_CHANGE_NONE {
                    MIN_TRANSITION_GAP_US
                } else {
                    0
                };
                let ok = self.inject_pen_frame_checked(
                    x,
                    y,
                    pointer_flags,
                    button_change_type,
                    pen_flags,
                    frame_pen_mask,
                    pressure_val,
                    frame_rotation,
                    frame_tilt_x,
                    frame_tilt_y,
                    min_gap_us,
                );

                if ok {
                    self.pen_tracker.in_contact = next_in_contact;
                    if next_in_contact {
                        if !was_in_contact || event.event_type == PointerEventType::DOWN {
                            self.pen_tracker.contact_pointer_id = Some(event.pointer_id);
                        }
                    } else {
                        self.pen_tracker.contact_pointer_id = None;
                        self.pen_tracker.zero_contact_move_streak = 0;
                        self.pen_tracker.zero_contact_since = None;
                    }
                    self.pen_tracker.in_range = next_in_range;
                    self.pen_tracker.barrel_down = has_secondary;
                    self.pen_tracker.eraser_down = has_eraser;
                    self.pen_tracker.has_last = true;
                    self.pen_tracker.last_x = x;
                    self.pen_tracker.last_y = y;
                    self.pen_tracker.last_pressure = pressure_val;
                    self.pen_tracker.last_tilt_x = frame_tilt_x;
                    self.pen_tracker.last_tilt_y = frame_tilt_y;
                    self.pen_tracker.last_rotation = tracked_rotation;
                    self.pen_tracker.last_pointer_flags = pointer_flags;
                    self.pen_tracker.last_pen_flags = pen_flags;
                } else if was_in_contact && !is_contact_event {
                    // Lift failed: force reset device handle so win32k never stays stuck INCONTACT
                    self.reset_pen_device();
                } else if self.consecutive_inject_failures >= MAX_CONSECUTIVE_INJECT_FAILURES {
                    self.reset_pen_device();
                }
            }
            PointerType::Touch => {
                if self.touch_device_handle.is_null() {
                    self.touch_device_handle = unsafe {
                        CreateSyntheticPointerDevice(PT_TOUCH, 5, POINTER_FEEDBACK_INDIRECT)
                    };
                    if self.touch_device_handle.is_null() {
                        if self.can_log_warn() {
                            let err = std::io::Error::last_os_error();
                            warn!("Failed to lazily create synthetic touch device: {err}");
                        }
                        return;
                    }
                }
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
                    pointer_touch_info.pointerInfo.ptHimetricLocation = POINT { x: 0, y: 0 };
                    pointer_touch_info.pointerInfo.ptPixelLocationRaw = POINT { x: 0, y: 0 };
                    pointer_touch_info.pointerInfo.ptHimetricLocationRaw = POINT { x: 0, y: 0 };
                    pointer_touch_info.pointerInfo.historyCount = 0;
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
            self.force_pen_leave(false);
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
        self.force_pen_leave(true);
        self.release_all_touches();
        self.capturable = capturable.clone();
        self.autopilot_device.set_capturable(capturable);
        self.pen_tracker = PenStateTracker::default();
        self.multitouch_map.clear();
    }

    fn on_idle_tick(&mut self) {
        let Some(last) = self.last_pen_activity else {
            return;
        };
        let idle_for = last.elapsed();
        match pen_idle_action(self.pen_tracker.in_range, self.pen_tracker.in_contact, idle_for) {
            PenIdleAction::None => {}
            PenIdleAction::ExitHover => {
                self.force_pen_leave(false);
            }
            PenIdleAction::CancelContact => {
                warn!(
                    "Pen contact idle for {}ms with no heartbeat/UP; force-canceling synthetic pen",
                    idle_for.as_millis()
                );
                self.force_pen_leave(true);
            }
        }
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
    fn test_compute_virtual_pixel_clamping() {
        let (x1, y1) = compute_virtual_pixel(100, 50, 1920, 1080, 0.0, 0.0);
        assert_eq!((x1, y1), (100, 50));
        let (x2, y2) = compute_virtual_pixel(100, 50, 1920, 1080, 1.0, 1.0);
        assert_eq!((x2, y2), (2019, 1129));
        let (x3, y3) = compute_virtual_pixel(0, 0, 2560, 1440, 0.5, 0.5);
        assert_eq!((x3, y3), (1280, 720));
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
            let handle = CreateSyntheticPointerDevice(PT_PEN, 1, PEN_FEEDBACK_MODE);
            if handle.is_null() {
                return;
            }
            let mut cur = POINT { x: 100, y: 100 };
            GetCursorPos(&mut cur);
            let vleft = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vtop = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vx = (cur.x - vleft).max(0);
            let vy = (cur.y - vtop).max(0);
            let hover_mask = PEN_MASK_TILT_X | PEN_MASK_TILT_Y;
            let contact_mask = PEN_MASK_PRESSURE | hover_mask;

            // 1. Hover inverted (eraser)
            let ok_hover = inject_synthetic_pen_frame(
                handle,
                vx,
                vy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE,
                compute_pen_flags(false, true, false),
                hover_mask,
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
                POINTER_FLAG_PRIMARY
                    | POINTER_FLAG_INRANGE
                    | POINTER_FLAG_INCONTACT
                    | POINTER_FLAG_FIRSTBUTTON
                    | POINTER_FLAG_DOWN,
                POINTER_CHANGE_FIRSTBUTTON_DOWN,
                compute_pen_flags(false, true, true),
                contact_mask,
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
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
                POINTER_CHANGE_FIRSTBUTTON_UP,
                compute_pen_flags(false, true, false),
                PEN_MASK_NONE,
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
                POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE,
                compute_pen_flags(false, true, false),
                PEN_MASK_NONE,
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
    fn test_pen_idle_action_thresholds() {
        assert_eq!(pen_idle_action(false, false, Duration::from_secs(5)), PenIdleAction::None);
        assert_eq!(pen_idle_action(true, false, Duration::from_millis(1199)), PenIdleAction::None);
        assert_eq!(
            pen_idle_action(true, false, Duration::from_millis(1200)),
            PenIdleAction::ExitHover
        );
        assert_eq!(
            pen_idle_action(true, true, Duration::from_millis(1499)),
            PenIdleAction::None
        );
        assert_eq!(
            pen_idle_action(true, true, Duration::from_millis(1500)),
            PenIdleAction::CancelContact
        );
    }

    #[test]
    fn test_update_adaptive_backoff() {
        assert_eq!(update_adaptive_backoff(0, Duration::from_millis(1)), 0);
        assert_eq!(update_adaptive_backoff(0, Duration::from_millis(15)), 8_000);
        assert_eq!(update_adaptive_backoff(8_000, Duration::from_millis(10)), 8_000);
        assert_eq!(update_adaptive_backoff(8_000, Duration::from_millis(40)), 16_000);
        assert_eq!(update_adaptive_backoff(16_000, Duration::from_millis(1)), 14_000);
        assert_eq!(update_adaptive_backoff(1_000, Duration::from_millis(1)), 0);
    }

    #[test]
    fn test_anti_staircase_min_step_px() {
        assert_eq!(anti_staircase_min_step_px(false, 0.45), 0.0);
        assert!((anti_staircase_min_step_px(true, 0.0) - 1.15).abs() < 1e-6);
        assert!((anti_staircase_min_step_px(true, 0.45) - 1.505).abs() < 1e-6);
        assert!((anti_staircase_min_step_px(true, 1.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn test_should_skip_contact_update() {
        // Same pixel + small pressure jitter -> skip
        assert!(should_skip_contact_update(
            100, 100, 505, 100, 100, 500, Some(Duration::from_millis(10)), 1.5
        ));
        // Same pixel + big pressure change -> emit
        assert!(!should_skip_contact_update(
            100, 100, 540, 100, 100, 500, Some(Duration::from_millis(10)), 1.5
        ));
        // Same pixel + stationary heartbeat -> emit
        assert!(!should_skip_contact_update(
            100, 100, 500, 100, 100, 500, Some(Duration::from_millis(300)), 1.5
        ));
        // 1px orthogonal step with min_step_px = 1.5 and elapsed = 8ms -> skip
        assert!(should_skip_contact_update(
            101, 100, 500, 100, 100, 500, Some(Duration::from_millis(8)), 1.5
        ));
        // 1px orthogonal step with min_step_px = 1.5 and elapsed = 25ms -> emit (timeout flush)
        assert!(!should_skip_contact_update(
            101, 100, 500, 100, 100, 500, Some(Duration::from_millis(25)), 1.5
        ));
        // 2px diagonal step (2, 1) with min_step_px = 1.5 -> emit
        assert!(!should_skip_contact_update(
            102, 101, 500, 100, 100, 500, Some(Duration::from_millis(8)), 1.5
        ));
        // min_step_px = 0.0 (anti-staircase disabled) with 1px step -> emit
        assert!(!should_skip_contact_update(
            101, 100, 500, 100, 100, 500, Some(Duration::from_millis(8)), 0.0
        ));
    }

    #[test]
    fn test_inject_synthetic_pen_full_lifecycle() {
        unsafe {
            let handle = CreateSyntheticPointerDevice(PT_PEN, 1, PEN_FEEDBACK_MODE);
            if handle.is_null() {
                return;
            }
            let mut cur = POINT { x: 100, y: 100 };
            GetCursorPos(&mut cur);
            let vleft = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vtop = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vx = (cur.x - vleft).max(0);
            let vy = (cur.y - vtop).max(0);
            let hover_mask = PEN_MASK_TILT_X | PEN_MASK_TILT_Y;
            let contact_mask = PEN_MASK_PRESSURE | hover_mask;
            let sleeper = HighResSleeper::new();

            // 1. Hover
            let r_hover = inject_synthetic_pen_frame(
                handle, vx, vy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE, PEN_FLAG_NONE, hover_mask, 0, 0, 0, 0,
            );
            let e_hover = if r_hover == 0 { Some(std::io::Error::last_os_error()) } else { None };
            sleeper.sleep_micros(2_000);

            // 2. Down (with FIRSTBUTTON)
            let r_down = inject_synthetic_pen_frame(
                handle, vx, vy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON | POINTER_FLAG_DOWN,
                POINTER_CHANGE_FIRSTBUTTON_DOWN, PEN_FLAG_NONE, contact_mask, 300, 0, 0, 0,
            );
            let e_down = if r_down == 0 { Some(std::io::Error::last_os_error()) } else { None };
            sleeper.sleep_micros(2_000);

            // 3. Move
            let r_move = inject_synthetic_pen_frame(
                handle, vx + 1, vy + 1,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE, PEN_FLAG_NONE, contact_mask, 500, 0, 0, 0,
            );
            let e_move = if r_move == 0 { Some(std::io::Error::last_os_error()) } else { None };
            sleeper.sleep_micros(2_000);

            // 4. Barrel press while in contact
            let r_barrel = inject_synthetic_pen_frame(
                handle, vx + 1, vy + 1,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_SECONDBUTTON | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_SECONDBUTTON_DOWN, PEN_FLAG_BARREL, contact_mask, 500, 0, 0, 0,
            );
            let e_barrel = if r_barrel == 0 { Some(std::io::Error::last_os_error()) } else { None };
            sleeper.sleep_micros(2_000);

            // 5. Up (barrel release, clean PEN_MASK_NONE)
            let r_up = inject_synthetic_pen_frame(
                handle, vx + 1, vy + 1,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
                POINTER_CHANGE_SECONDBUTTON_UP, PEN_FLAG_NONE, PEN_MASK_NONE, 0, 0, 0, 0,
            );
            let e_up = if r_up == 0 { Some(std::io::Error::last_os_error()) } else { None };
            sleeper.sleep_micros(2_000);

            // 6. Down -> Cancel
            let r_down2 = inject_synthetic_pen_frame(
                handle, vx, vy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON | POINTER_FLAG_DOWN,
                POINTER_CHANGE_FIRSTBUTTON_DOWN, PEN_FLAG_NONE, contact_mask, 400, 0, 0, 0,
            );
            let e_down2 = if r_down2 == 0 { Some(std::io::Error::last_os_error()) } else { None };
            sleeper.sleep_micros(2_000);

            let r_cancel = inject_synthetic_pen_frame(
                handle, vx, vy,
                POINTER_FLAG_PRIMARY | POINTER_FLAG_INRANGE | POINTER_FLAG_UP | POINTER_FLAG_CANCELED,
                POINTER_CHANGE_FIRSTBUTTON_UP, PEN_FLAG_NONE, PEN_MASK_NONE, 0, 0, 0, 0,
            );
            let e_cancel = if r_cancel == 0 { Some(std::io::Error::last_os_error()) } else { None };
            sleeper.sleep_micros(2_000);

            // 7. Leave range (without POINTER_FLAG_PRIMARY, clean PEN_MASK_NONE)
            let r_leave = inject_synthetic_pen_frame(
                handle, vx, vy,
                POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE, PEN_FLAG_NONE, PEN_MASK_NONE, 0, 0, 0, 0,
            );
            let e_leave = if r_leave == 0 { Some(std::io::Error::last_os_error()) } else { None };

            DestroySyntheticPointerDevice(handle);
            assert_ne!(r_hover, 0, "hover failed: {e_hover:?}");
            assert_ne!(r_down, 0, "down failed: {e_down:?}");
            assert_ne!(r_move, 0, "move failed: {e_move:?}");
            assert_ne!(r_barrel, 0, "barrel failed: {e_barrel:?}");
            assert_ne!(r_up, 0, "up failed: {e_up:?}");
            assert_ne!(r_down2, 0, "down2 failed: {e_down2:?}");
            assert_ne!(r_cancel, 0, "cancel failed: {e_cancel:?}");
            assert_ne!(r_leave, 0, "leave failed: {e_leave:?}");
        }
    }

    #[test]
    fn test_pen_contact_ignores_stray_hover_move_same_pointer() {
        let t0 = Instant::now();
        let mut streak = 0u8;
        let mut since = None;

        // 1-3 stray zero-button, zero-pressure MOVE events within 46ms must be ignored.
        for ms in [6u64, 18, 46] {
            let d = evaluate_pen_contact_event(
                true,
                Some(7),
                PointerEventType::MOVE,
                7,
                false,
                0.0,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(ms),
            );
            assert_eq!(d, PenContactDecision::Ignore);
        }
        assert_eq!(streak, 3);
        assert!(since.is_some());

        // Subsequent valid contact MOVE resets the stray counter.
        let d_contact = evaluate_pen_contact_event(
            true,
            Some(7),
            PointerEventType::MOVE,
            7,
            true,
            0.12,
            &mut streak,
            &mut since,
            t0 + Duration::from_millis(52),
        );
        assert_eq!(
            d_contact,
            PenContactDecision::Process {
                is_contact: true,
                is_leave: false,
            }
        );
        assert_eq!(streak, 0);
        assert!(since.is_none());

        // Explicit UP immediately lifts contact with 0ms delay.
        let d_up = evaluate_pen_contact_event(
            true,
            Some(7),
            PointerEventType::UP,
            7,
            false,
            0.0,
            &mut streak,
            &mut since,
            t0 + Duration::from_millis(60),
        );
        assert_eq!(
            d_up,
            PenContactDecision::Process {
                is_contact: false,
                is_leave: false,
            }
        );
    }

    #[test]
    fn test_pen_contact_ignores_mismatched_pointer_id() {
        let t0 = Instant::now();
        let mut streak = 0u8;
        let mut since = None;

        for (i, ev_type) in [
            PointerEventType::MOVE,
            PointerEventType::ENTER,
            PointerEventType::OVER,
            PointerEventType::LEAVE,
            PointerEventType::OUT,
            PointerEventType::UP,
            PointerEventType::CANCEL,
        ]
        .iter()
        .enumerate()
        {
            let d = evaluate_pen_contact_event(
                true,
                Some(10),
                *ev_type,
                1,
                false,
                0.0,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(i as u64 * 50),
            );
            assert_eq!(d, PenContactDecision::Ignore, "expected Ignore for {ev_type:?}");
        }
        assert_eq!(streak, 0);
        assert!(since.is_none());
    }

    #[test]
    fn test_pen_contact_ignores_enter_over_while_in_contact() {
        let t0 = Instant::now();
        let mut streak = 0u8;
        let mut since = None;

        for ev_type in [PointerEventType::ENTER, PointerEventType::OVER] {
            let d = evaluate_pen_contact_event(
                true,
                Some(5),
                ev_type,
                5,
                false,
                0.0,
                &mut streak,
                &mut since,
                t0,
            );
            assert_eq!(d, PenContactDecision::Ignore);
        }
        assert_eq!(streak, 0);
        assert!(since.is_none());
    }

    #[test]
    fn test_pen_contact_recovers_after_sustained_zero_contact_moves() {
        let t0 = Instant::now();
        let mut streak = 0u8;
        let mut since = None;

        // Even after >=120ms, fewer than 4 events must still wait.
        for ms in [0u64, 50, 130] {
            assert_eq!(
                evaluate_pen_contact_event(
                    true,
                    Some(3),
                    PointerEventType::MOVE,
                    3,
                    false,
                    0.0,
                    &mut streak,
                    &mut since,
                    t0 + Duration::from_millis(ms),
                ),
                PenContactDecision::Ignore
            );
        }

        // 4th event at >=120ms releases stuck contact.
        assert_eq!(
            evaluate_pen_contact_event(
                true,
                Some(3),
                PointerEventType::MOVE,
                3,
                false,
                0.0,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(140),
            ),
            PenContactDecision::Process {
                is_contact: false,
                is_leave: false,
            }
        );
        assert_eq!(streak, 0);
        assert!(since.is_none());

        // Fast 4 events in <120ms must still be ignored.
        for ms in [200u64, 210, 220, 230, 319] {
            assert_eq!(
                evaluate_pen_contact_event(
                    true,
                    Some(3),
                    PointerEventType::MOVE,
                    3,
                    false,
                    0.0,
                    &mut streak,
                    &mut since,
                    t0 + Duration::from_millis(ms),
                ),
                PenContactDecision::Ignore
            );
        }
        // Reaching >=120ms elapsed releases it.
        assert_eq!(
            evaluate_pen_contact_event(
                true,
                Some(3),
                PointerEventType::MOVE,
                3,
                false,
                0.0,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(320),
            ),
            PenContactDecision::Process {
                is_contact: false,
                is_leave: false,
            }
        );
    }

    #[test]
    fn test_pen_contact_allows_real_double_click_and_rapid_strokes() {
        let t0 = Instant::now();
        let mut streak = 0u8;
        let mut since = None;

        // First tap: DOWN -> UP
        assert_eq!(
            evaluate_pen_contact_event(
                false,
                None,
                PointerEventType::DOWN,
                1,
                true,
                0.15,
                &mut streak,
                &mut since,
                t0,
            ),
            PenContactDecision::Process {
                is_contact: true,
                is_leave: false,
            }
        );
        assert_eq!(
            evaluate_pen_contact_event(
                true,
                Some(1),
                PointerEventType::UP,
                1,
                false,
                0.0,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(35),
            ),
            PenContactDecision::Process {
                is_contact: false,
                is_leave: false,
            }
        );

        // Second tap shortly after (even with a different pointer_id): DOWN -> UP
        assert_eq!(
            evaluate_pen_contact_event(
                false,
                None,
                PointerEventType::DOWN,
                2,
                true,
                0.18,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(75),
            ),
            PenContactDecision::Process {
                is_contact: true,
                is_leave: false,
            }
        );
        assert_eq!(
            evaluate_pen_contact_event(
                true,
                Some(2),
                PointerEventType::UP,
                2,
                false,
                0.0,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(105),
            ),
            PenContactDecision::Process {
                is_contact: false,
                is_leave: false,
            }
        );

        // Contact MOVE while not in contact still initiates a stroke (rapid stroke recovery).
        assert_eq!(
            evaluate_pen_contact_event(
                false,
                None,
                PointerEventType::MOVE,
                2,
                true,
                0.2,
                &mut streak,
                &mut since,
                t0 + Duration::from_millis(130),
            ),
            PenContactDecision::Process {
                is_contact: true,
                is_leave: false,
            }
        );
    }
}
