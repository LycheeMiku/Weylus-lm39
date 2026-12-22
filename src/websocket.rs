use fastwebsockets::{FragmentCollectorRead, Frame, OpCode, WebSocket, WebSocketError};
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::Arc;
use std::thread::spawn;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::channel;
use tracing::{debug, error, trace, warn};

use crate::capturable::{get_capturables, Capturable};
use crate::input::device::InputDevice;
use crate::protocol::{
    Button, ClientConfiguration, KeyboardEvent, MessageInbound, MessageOutbound, PointerEvent,
    PointerEventType, PointerType, WeylusReceiver, WeylusSender, WheelEvent,
};

fn send_message<S>(sender: &mut S, message: MessageOutbound)
where
    S: WeylusSender,
{
    if let Err(err) = sender.send_message(message) {
        warn!("Failed to send message to client: {err}");
    }
}

pub struct WeylusClientHandler<S, R, FnUInput> {
    sender: S,
    receiver: Option<R>,
    input_device: Option<Box<dyn InputDevice>>,
    capturables: Vec<Box<dyn Capturable>>,
    #[allow(dead_code)]
    on_uinput_inaccessible: FnUInput,
    config: WeylusClientConfig,
    #[cfg(target_os = "linux")]
    capture_cursor: bool,
    client_name: Option<String>,
    active_refresh_hz: u32,
}

#[derive(Clone, Copy)]
pub struct WeylusClientConfig {
    #[allow(dead_code)]
    pub encoder_options: crate::video::EncoderOptions,
    #[cfg(target_os = "linux")]
    pub wayland_support: bool,
    pub no_gui: bool,
}

impl<S, R, FnUInput> WeylusClientHandler<S, R, FnUInput> {
    pub fn new(
        sender: S,
        receiver: R,
        on_uinput_inaccessible: FnUInput,
        config: WeylusClientConfig,
    ) -> Self
    where
        R: WeylusReceiver,
        S: WeylusSender + Clone + Send + Sync + 'static,
    {
        Self {
            sender,
            receiver: Some(receiver),
            input_device: None,
            capturables: vec![],
            on_uinput_inaccessible,
            config,
            #[cfg(target_os = "linux")]
            capture_cursor: false,
            client_name: None,
            active_refresh_hz: DEFAULT_HOVER_TARGET_HZ,
        }
    }

    pub fn run(mut self)
    where
        R: WeylusReceiver,
        S: WeylusSender + Clone + Send + Sync + 'static,
        FnUInput: Fn(),
    {
        let mut receiver = self.receiver.take().unwrap();
        let mut synced_hz = 0u32;
        while let Some(message) = receiver.next() {
            match message {
                Ok(message) => {
                    trace!("Received message: {message:?}");
                    match message {
                        MessageInbound::PointerEvent(event) => self.process_pointer_event(&event),
                        MessageInbound::WheelEvent(event) => self.process_wheel_event(&event),
                        MessageInbound::KeyboardEvent(event) => self.process_keyboard_event(&event),
                        MessageInbound::GetCapturableList => self.send_capturable_list(),
                        MessageInbound::Config(config) => self.update_config(config),
                        MessageInbound::PauseVideo
                        | MessageInbound::ResumeVideo
                        | MessageInbound::RestartVideo => {}
                        MessageInbound::IdleTick => {
                            if let Some(i) = self.input_device.as_mut() {
                                i.on_idle_tick();
                            }
                        }
                        MessageInbound::ChooseCustomInputAreas => {
                            let (sender, receiver) = std::sync::mpsc::channel();
                            crate::gui::get_input_area(self.config.no_gui, sender);
                            let mut sender = self.sender.clone();
                            spawn(move || {
                                while let Ok(areas) = receiver.recv() {
                                    send_message(
                                        &mut sender,
                                        MessageOutbound::CustomInputAreas(areas),
                                    );
                                }
                            });
                        }
                    }
                    if self.active_refresh_hz != synced_hz {
                        synced_hz = self.active_refresh_hz;
                        receiver.set_target_hover_hz(synced_hz);
                    }
                }
                Err(err) => {
                    warn!("Failed to read message {err}!");
                    self.send_message(MessageOutbound::Error(
                        "Failed to read message!".to_string(),
                    ));
                }
            }
        }
    }

    fn send_message(&mut self, message: MessageOutbound)
    where
        S: WeylusSender,
    {
        send_message(&mut self.sender, message)
    }

    fn ensure_input_device(&mut self) -> Option<&mut Box<dyn InputDevice>> {
        if self.input_device.is_none() {
            if self.capturables.is_empty() {
                self.capturables = get_capturables(
                    #[cfg(target_os = "linux")]
                    self.config.wayland_support,
                    #[cfg(target_os = "linux")]
                    self.capture_cursor,
                );
            }
            if !self.capturables.is_empty() {
                let capturable = self.capturables[0].clone();
                self.active_refresh_hz = capturable.refresh_rate_hz().unwrap_or(DEFAULT_HOVER_TARGET_HZ);
                #[cfg(target_os = "windows")]
                {
                    let dev = crate::input::autopilot_device_win::WindowsInput::new(capturable);
                    self.input_device = Some(Box::new(dev));
                }
                #[cfg(not(target_os = "windows"))]
                {
                    let dev = crate::input::autopilot_device::AutoPilotDevice::new(capturable);
                    self.input_device = Some(Box::new(dev));
                }
            }
        }
        self.input_device.as_mut()
    }

    fn process_wheel_event(&mut self, event: &WheelEvent) {
        if let Some(i) = self.ensure_input_device() {
            i.send_wheel_event(event);
        } else {
            warn!("No display capturable found, cannot process WheelEvent!");
        }
    }

    fn process_pointer_event(&mut self, event: &PointerEvent) {
        if let Some(i) = self.ensure_input_device() {
            i.send_pointer_event(event);
        } else {
            warn!("No display capturable found, cannot process PointerEvent!");
        }
    }

    fn process_keyboard_event(&mut self, event: &KeyboardEvent) {
        if let Some(i) = self.ensure_input_device() {
            i.send_keyboard_event(event);
        } else {
            warn!("No display capturable found, cannot process KeyboardEvent!");
        }
    }

    fn send_capturable_list(&mut self)
    where
        S: WeylusSender,
    {
        let mut windows = Vec::<String>::new();
        self.capturables = get_capturables(
            #[cfg(target_os = "linux")]
            self.config.wayland_support,
            #[cfg(target_os = "linux")]
            self.capture_cursor,
        );
        self.capturables.iter().for_each(|c| {
            windows.push(c.name());
        });
        self.send_message(MessageOutbound::CapturableList(windows));
    }

    fn update_config(&mut self, config: ClientConfiguration)
    where
        S: WeylusSender,
        FnUInput: Fn(),
    {
        let _client_name_changed = if self.client_name != config.client_name {
            self.client_name = config.client_name.clone();
            true
        } else {
            false
        };

        if self.capturables.is_empty() {
            self.capturables = get_capturables(
                #[cfg(target_os = "linux")]
                self.config.wayland_support,
                #[cfg(target_os = "linux")]
                self.capture_cursor,
            );
        }

        let capturable_id = if config.capturable_id < self.capturables.len() {
            config.capturable_id
        } else {
            0
        };

        if capturable_id < self.capturables.len() {
            let capturable = self.capturables[capturable_id].clone();
            self.active_refresh_hz = capturable.refresh_rate_hz().unwrap_or(DEFAULT_HOVER_TARGET_HZ);

            #[cfg(target_os = "linux")]
            {
                self.capture_cursor = config.capture_cursor;
            }

            #[cfg(target_os = "linux")]
            if config.uinput_support {
                if self.input_device.as_ref().map_or(true, |d| {
                    client_name_changed || d.device_type() != InputDeviceType::UInputDevice
                }) {
                    let device = crate::input::uinput_device::UInputDevice::new(
                        capturable.clone(),
                        &self.client_name,
                    );
                    match device {
                        Ok(d) => self.input_device = Some(Box::new(d)),
                        Err(e) => {
                            error!("Failed to create uinput device: {}", e);
                            if let crate::cerror::CErrorCode::UInputNotAccessible = e.to_enum() {
                                (self.on_uinput_inaccessible)();
                            }
                            self.send_message(MessageOutbound::ConfigError(
                                "Failed to create uinput device!".to_string(),
                            ));
                            return;
                        }
                    }
                } else if let Some(d) = self.input_device.as_mut() {
                    d.set_capturable(capturable.clone());
                    d.update_tablet_config(
                        config.stylus_only,
                        config.orientation,
                        config.pressure_sensitivity,
                        config.stroke_smoothing,
                        config.anti_staircase,
                    );
                }
            } else if self.input_device.as_ref().map_or(true, |d| {
                d.device_type() != InputDeviceType::AutoPilotDevice
            }) {
                self.input_device = Some(Box::new(
                    crate::input::autopilot_device::AutoPilotDevice::new(capturable.clone()),
                ));
            } else if let Some(d) = self.input_device.as_mut() {
                d.set_capturable(capturable.clone());
                d.update_tablet_config(
                    config.stylus_only,
                    config.orientation,
                    config.pressure_sensitivity,
                    config.stroke_smoothing,
                    config.anti_staircase,
                );
            }

            #[cfg(target_os = "macos")]
            if self.input_device.is_none() {
                self.input_device = Some(Box::new(
                    crate::input::autopilot_device::AutoPilotDevice::new(capturable.clone()),
                ));
            } else {
                self.input_device
                    .as_mut()
                    .map(|d| d.set_capturable(capturable.clone()));
            }

            #[cfg(target_os = "windows")]
            if self.input_device.is_none() {
                let mut dev = crate::input::autopilot_device_win::WindowsInput::new(capturable.clone());
                dev.update_tablet_config(
                    config.stylus_only,
                    config.orientation,
                    config.pressure_sensitivity,
                    config.stroke_smoothing,
                    config.anti_staircase,
                );
                self.input_device = Some(Box::new(dev));
            } else if let Some(d) = self.input_device.as_mut() {
                d.set_capturable(capturable.clone());
                d.update_tablet_config(
                    config.stylus_only,
                    config.orientation,
                    config.pressure_sensitivity,
                    config.stroke_smoothing,
                    config.anti_staircase,
                );
            }

            // Pure graphics tablet mode: confirm config immediately without spawning any video thread
            self.send_message(MessageOutbound::ConfigOk);
        } else {
            error!("Got invalid id for capturable: {}", config.capturable_id);
            self.send_message(MessageOutbound::ConfigError(
                "Invalid id for capturable!".to_string(),
            ));
        }
    }
}

// Always-on 6.0ms spacing (~166Hz ceiling, comfortably above 120Hz displays)
// even during backlogs so we never flood win32k/OneNote at high frequency.
const MIN_MOVE_INTERVAL_US: u64 = 6_000;
const DEFAULT_HOVER_TARGET_HZ: u32 = 60;
const MAX_HOVER_TARGET_HZ: u32 = 166;
const INTERP_MIN_SOURCE_INTERVAL_US: u64 = 11_500;
const INTERP_MAX_DURATION_US: u64 = 45_000;
const INTERP_PAUSE_RESET_US: u64 = 250_000;
const INTERP_INTERVAL_SAMPLE_MIN_US: u64 = 3_000;
const INTERP_INTERVAL_SAMPLE_MAX_US: u64 = 80_000;
const INTERP_MIN_DIST_NORM: f64 = 0.0008;
const MAX_HOVER_WAYPOINTS: usize = 8;

#[cfg(windows)]
struct WakeEventInner {
    handle: winapi::um::winnt::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for WakeEventInner {}
#[cfg(windows)]
unsafe impl Sync for WakeEventInner {}

#[cfg(windows)]
impl Drop for WakeEventInner {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                winapi::um::handleapi::CloseHandle(self.handle);
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct WakeSignal {
    #[cfg(windows)]
    inner: Arc<WakeEventInner>,
    #[cfg(not(windows))]
    inner: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl WakeSignal {
    pub(crate) fn new() -> Self {
        #[cfg(windows)]
        {
            let handle = unsafe {
                winapi::um::synchapi::CreateEventW(
                    std::ptr::null_mut(),
                    0,
                    0,
                    std::ptr::null(),
                )
            };
            Self {
                inner: Arc::new(WakeEventInner { handle }),
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                inner: Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new())),
            }
        }
    }

    pub(crate) fn signal(&self) {
        #[cfg(windows)]
        unsafe {
            if !self.inner.handle.is_null() {
                winapi::um::synchapi::SetEvent(self.inner.handle);
            }
        }
        #[cfg(not(windows))]
        {
            let (lock, cv) = &*self.inner;
            if let Ok(mut flag) = lock.lock() {
                *flag = true;
                cv.notify_one();
            }
        }
    }
}

pub(crate) struct HighResSleeper {
    #[cfg(windows)]
    handle: winapi::um::winnt::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for HighResSleeper {}

impl HighResSleeper {
    pub(crate) fn new() -> Self {
        #[cfg(windows)]
        {
            const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: winapi::shared::minwindef::DWORD = 0x0000_0002;
            unsafe {
                let handle = winapi::um::synchapi::CreateWaitableTimerExW(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    winapi::um::winnt::TIMER_ALL_ACCESS,
                );
                Self { handle }
            }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    pub(crate) fn sleep_micros(&self, micros: u64) {
        if micros < 300 {
            return;
        }
        #[cfg(windows)]
        {
            if !self.handle.is_null() {
                unsafe {
                    let mut due_time: winapi::um::winnt::LARGE_INTEGER = std::mem::zeroed();
                    *due_time.QuadPart_mut() = -((micros.min(20_000) as i64) * 10);
                    if winapi::um::synchapi::SetWaitableTimer(
                        self.handle,
                        &due_time,
                        0,
                        None,
                        std::ptr::null_mut(),
                        0,
                    ) != 0
                    {
                        winapi::um::synchapi::WaitForSingleObject(self.handle, 25);
                        return;
                    }
                }
            }
            // Do not fallback to std::thread::sleep (15.6ms granularity on Windows)
            std::thread::yield_now();
            return;
        }
        #[cfg(not(windows))]
        std::thread::sleep(Duration::from_micros(micros.min(20_000)));
    }

    /// Waits up to `micros` microseconds or until `wake.signal()` is called.
    /// Returns `true` if woken early by `wake`, `false` if the timer elapsed (or was skipped).
    pub(crate) fn wait_micros_or_wake(&self, micros: u64, wake: &WakeSignal) -> bool {
        if micros < 300 {
            return false;
        }
        #[cfg(windows)]
        {
            if !self.handle.is_null() && !wake.inner.handle.is_null() {
                unsafe {
                    let mut due_time: winapi::um::winnt::LARGE_INTEGER = std::mem::zeroed();
                    *due_time.QuadPart_mut() = -((micros.min(25_000) as i64) * 10);
                    if winapi::um::synchapi::SetWaitableTimer(
                        self.handle,
                        &due_time,
                        0,
                        None,
                        std::ptr::null_mut(),
                        0,
                    ) != 0
                    {
                        let handles = [wake.inner.handle, self.handle];
                        let res = winapi::um::synchapi::WaitForMultipleObjects(
                            2,
                            handles.as_ptr(),
                            0,
                            30,
                        );
                        return res == winapi::um::winbase::WAIT_OBJECT_0;
                    }
                }
            }
            self.sleep_micros(micros);
            false
        }
        #[cfg(not(windows))]
        {
            let (lock, cv) = &*wake.inner;
            let mut flag = match lock.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            if *flag {
                *flag = false;
                return true;
            }
            let (mut flag, _) = match cv.wait_timeout(flag, Duration::from_micros(micros.min(25_000))) {
                Ok(res) => res,
                Err(e) => e.into_inner(),
            };
            if *flag {
                *flag = false;
                true
            } else {
                false
            }
        }
    }
}

impl Drop for HighResSleeper {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if !self.handle.is_null() {
                winapi::um::handleapi::CloseHandle(self.handle);
                self.handle = std::ptr::null_mut();
            }
        }
    }
}

fn is_hover_move(ev: &PointerEvent) -> bool {
    ev.event_type == PointerEventType::MOVE
        && !ev.buttons.intersects(Button::PRIMARY | Button::SECONDARY | Button::AUXILARY)
        && ev.pressure == 0.0
}

fn is_pure_hover_entry(ev: &PointerEvent) -> bool {
    ev.event_type == PointerEventType::ENTER
        && matches!(ev.pointer_type, PointerType::Pen | PointerType::Mouse)
        && !ev.buttons.intersects(Button::PRIMARY | Button::SECONDARY | Button::AUXILARY)
        && ev.pressure == 0.0
}

#[derive(Clone, Copy, Debug)]
struct HoverSample {
    x: f64,
    y: f64,
    tilt_x: i32,
    tilt_y: i32,
    twist: i32,
}

impl HoverSample {
    fn from_event(ev: &PointerEvent) -> Self {
        Self {
            x: ev.x,
            y: ev.y,
            tilt_x: ev.tilt_x,
            tilt_y: ev.tilt_y,
            twist: ev.twist,
        }
    }
}

fn lerp_twist(a: i32, b: i32, t: f64) -> i32 {
    if b < 0 {
        return -1;
    }
    if a < 0 {
        return b;
    }
    let delta = ((b - a + 540).rem_euclid(360)) - 180;
    let v = (a as f64 + (delta as f64) * t).round() as i32;
    v.rem_euclid(360)
}

fn lerp_sample(a: HoverSample, b: HoverSample, t: f64) -> HoverSample {
    HoverSample {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        tilt_x: (a.tilt_x as f64 + ((b.tilt_x - a.tilt_x) as f64) * t).round() as i32,
        tilt_y: (a.tilt_y as f64 + ((b.tilt_y - a.tilt_y) as f64) * t).round() as i32,
        twist: lerp_twist(a.twist, b.twist, t),
    }
}

struct ActiveHoverSegment {
    template: PointerEvent,
    start: HoverSample,
    waypoints: Vec<(f64, HoverSample)>,
    start_time: Instant,
    duration_us: u64,
    next_emit_at: Instant,
}

impl ActiveHoverSegment {
    fn sample_at_u(&self, u: f64) -> HoverSample {
        if u <= 0.0 {
            return self.start;
        }
        if u >= 1.0 {
            return self.waypoints.last().map(|(_, s)| *s).unwrap_or(self.start);
        }
        let mut prev_t = 0.0;
        let mut prev_s = self.start;
        for &(t_i, s_i) in &self.waypoints {
            if u <= t_i {
                let local_t = if t_i > prev_t {
                    ((u - prev_t) / (t_i - prev_t)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                return lerp_sample(prev_s, s_i, local_t);
            }
            prev_t = t_i;
            prev_s = s_i;
        }
        prev_s
    }

    fn sample_at(&self, now: Instant) -> HoverSample {
        let elapsed_us = now.saturating_duration_since(self.start_time).as_micros() as u64;
        let u = if self.duration_us == 0 {
            1.0
        } else {
            (elapsed_us as f64 / self.duration_us as f64).clamp(0.0, 1.0)
        };
        self.sample_at_u(u)
    }
}

struct HoverInterpolator {
    target_step_us: u64,
    has_active_pos: bool,
    last_pointer_type: PointerType,
    last_buttons: Button,
    last_emitted_pos: HoverSample,
    last_emitted_at: Option<Instant>,
    last_arrival_at: Option<Instant>,
    last_client_ts_us: Option<u64>,
    est_interval_us: Option<u64>,
    fast_streak: u8,
    segment: Option<ActiveHoverSegment>,
}

impl HoverInterpolator {
    fn new(target_hz: u32) -> Self {
        let mut s = Self {
            target_step_us: 16_666,
            has_active_pos: false,
            last_pointer_type: PointerType::Unknown,
            last_buttons: Button::NONE,
            last_emitted_pos: HoverSample {
                x: 0.0,
                y: 0.0,
                tilt_x: 0,
                tilt_y: 0,
                twist: -1,
            },
            last_emitted_at: None,
            last_arrival_at: None,
            last_client_ts_us: None,
            est_interval_us: None,
            fast_streak: 0,
            segment: None,
        };
        s.set_target_hz(target_hz);
        s
    }

    fn set_target_hz(&mut self, hz: u32) {
        let clamped = hz.clamp(DEFAULT_HOVER_TARGET_HZ, MAX_HOVER_TARGET_HZ) as u64;
        self.target_step_us = (1_000_000 / clamped).max(MIN_MOVE_INTERVAL_US);
    }

    fn reset_keep_cadence(&mut self) {
        self.has_active_pos = false;
        self.segment = None;
        self.last_emitted_at = None;
        self.last_arrival_at = None;
        self.last_client_ts_us = None;
    }

    fn seed_hover_entry(&mut self, ev: &PointerEvent, now: Instant) {
        self.has_active_pos = true;
        self.last_pointer_type = ev.pointer_type;
        self.last_buttons = ev.buttons;
        self.last_emitted_pos = HoverSample::from_event(ev);
        self.last_emitted_at = Some(now);
        self.last_arrival_at = Some(now);
        self.last_client_ts_us = Some(ev.timestamp);
        self.segment = None;
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.segment.as_ref().map(|s| s.next_emit_at)
    }

    fn push_hover_burst(&mut self, burst: &[PointerEvent], now: Instant) -> Option<PointerEvent> {
        if burst.is_empty() {
            return None;
        }
        let start_idx = burst.len().saturating_sub(MAX_HOVER_WAYPOINTS);
        let slice = &burst[start_idx..];
        let last = &slice[slice.len() - 1];

        let state_changed = self.has_active_pos
            && (self.last_pointer_type != last.pointer_type || self.last_buttons != last.buttons);
        let idle_paused = self.last_arrival_at.map_or(false, |prev| {
            now.saturating_duration_since(prev).as_micros() as u64 > INTERP_PAUSE_RESET_US
        });
        if state_changed || idle_paused {
            self.reset_keep_cadence();
        }

        // Update arrival interval estimate (EMA + fast disengage when returning to 120Hz)
        let prev_client_ts = self.last_client_ts_us;
        if let Some(prev_arrival) = self.last_arrival_at {
            let raw_dt_us = now.saturating_duration_since(prev_arrival).as_micros() as u64;
            if (INTERP_INTERVAL_SAMPLE_MIN_US..=INTERP_INTERVAL_SAMPLE_MAX_US).contains(&raw_dt_us)
            {
                if raw_dt_us < INTERP_MIN_SOURCE_INTERVAL_US {
                    self.fast_streak = self.fast_streak.saturating_add(1);
                    if self.fast_streak >= 2 {
                        self.est_interval_us = Some(raw_dt_us);
                    } else {
                        self.est_interval_us = Some(match self.est_interval_us {
                            Some(prev) => (prev * 7 + raw_dt_us * 3) / 10,
                            None => raw_dt_us,
                        });
                    }
                } else {
                    self.fast_streak = 0;
                    self.est_interval_us = Some(match self.est_interval_us {
                        Some(prev) => (prev * 7 + raw_dt_us * 3) / 10,
                        None => raw_dt_us,
                    });
                }
            }
        }
        self.last_arrival_at = Some(now);
        self.last_client_ts_us = Some(last.timestamp);

        if !self.has_active_pos {
            self.has_active_pos = true;
            self.last_pointer_type = last.pointer_type;
            self.last_buttons = last.buttons;
            self.last_emitted_pos = HoverSample::from_event(last);
            self.last_emitted_at = Some(now);
            self.segment = None;
            return Some(last.clone());
        }

        let was_active = self.segment.is_some();
        let start_sample = self
            .segment
            .as_ref()
            .map(|s| s.sample_at(now))
            .unwrap_or(self.last_emitted_pos);

        let est_us = self.est_interval_us.unwrap_or(self.target_step_us);
        let low_rate_source = est_us >= INTERP_MIN_SOURCE_INTERVAL_US
            && est_us * 10 >= self.target_step_us * 14;
        let has_coalesced_burst =
            slice.len() >= 2 && est_us * 10 >= self.target_step_us * 14;

        let dist = ((last.x - start_sample.x).powi(2) + (last.y - start_sample.y).powi(2)).sqrt();
        if !(low_rate_source || has_coalesced_burst)
            || (slice.len() == 1 && dist < INTERP_MIN_DIST_NORM)
        {
            self.last_pointer_type = last.pointer_type;
            self.last_buttons = last.buttons;
            self.last_emitted_pos = HoverSample::from_event(last);
            self.last_emitted_at = Some(now);
            self.segment = None;
            return Some(last.clone());
        }

        // Build polyline waypoints with client timestamp normalization when monotonic & bounded
        let k = slice.len();
        let mut waypoints = Vec::with_capacity(k);
        if k == 1 {
            waypoints.push((1.0, HoverSample::from_event(last)));
        } else {
            let use_client_ts = prev_client_ts.map_or(false, |prev_ts| {
                let total = last.timestamp.saturating_sub(prev_ts);
                if total == 0 || total > 100_000 {
                    return false;
                }
                let mut cur = prev_ts;
                for ev in slice {
                    if ev.timestamp < cur {
                        return false;
                    }
                    cur = ev.timestamp;
                }
                true
            });
            if use_client_ts {
                let prev_ts = prev_client_ts.unwrap();
                let total = (last.timestamp - prev_ts) as f64;
                for (i, ev) in slice.iter().enumerate() {
                    let t_norm = if i + 1 == k {
                        1.0
                    } else {
                        ((ev.timestamp - prev_ts) as f64 / total).clamp(0.0, 1.0)
                    };
                    waypoints.push((t_norm, HoverSample::from_event(ev)));
                }
            } else {
                for (i, ev) in slice.iter().enumerate() {
                    let t_norm = if i + 1 == k {
                        1.0
                    } else {
                        ((i + 1) as f64) / (k as f64)
                    };
                    waypoints.push((t_norm, HoverSample::from_event(ev)));
                }
            }
        }

        let duration_us = est_us.clamp(self.target_step_us, INTERP_MAX_DURATION_US);
        let step = Duration::from_micros(self.target_step_us);
        let next_emit_at = match self.last_emitted_at {
            Some(prev) => {
                let phase_next = prev + step;
                if phase_next > now {
                    phase_next
                } else if was_active {
                    now
                } else {
                    now + step
                }
            }
            None => now + step,
        };

        self.last_pointer_type = last.pointer_type;
        self.last_buttons = last.buttons;
        self.segment = Some(ActiveHoverSegment {
            template: last.clone(),
            start: start_sample,
            waypoints,
            start_time: now,
            duration_us,
            next_emit_at,
        });
        None
    }

    fn poll(&mut self, now: Instant) -> Option<PointerEvent> {
        let seg = self.segment.as_mut()?;
        if now < seg.next_emit_at {
            return None;
        }
        let elapsed_us = now.saturating_duration_since(seg.start_time).as_micros() as u64;
        let finished = elapsed_us >= seg.duration_us;
        let u = if finished || seg.duration_us == 0 {
            1.0
        } else {
            (elapsed_us as f64 / seg.duration_us as f64).clamp(0.0, 1.0)
        };
        let sample = seg.sample_at_u(u);
        let mut ev = seg.template.clone();
        ev.x = sample.x;
        ev.y = sample.y;
        ev.tilt_x = sample.tilt_x;
        ev.tilt_y = sample.tilt_y;
        ev.twist = sample.twist;

        self.last_emitted_pos = sample;
        self.last_emitted_at = Some(now);

        if finished {
            self.segment = None;
        } else {
            let step = Duration::from_micros(self.target_step_us);
            let mut next = seg.next_emit_at + step;
            if next <= now {
                next = now + step;
            }
            seg.next_emit_at = next;
        }
        Some(ev)
    }
}

pub struct WsWeylusReceiver {
    recv: tokio::sync::mpsc::Receiver<MessageInbound>,
    wake_signal: WakeSignal,
    pending: VecDeque<MessageInbound>,
    hover_burst_buf: Vec<PointerEvent>,
    hover_interp: HoverInterpolator,
    sleeper: HighResSleeper,
    last_pointer_inject: Option<Instant>,
    last_contact_recv: Option<Instant>,
    last_jitter_log: Option<Instant>,
}

impl WsWeylusReceiver {
    fn new(recv: tokio::sync::mpsc::Receiver<MessageInbound>, wake_signal: WakeSignal) -> Self {
        Self {
            recv,
            wake_signal,
            pending: VecDeque::with_capacity(64),
            hover_burst_buf: Vec::with_capacity(MAX_HOVER_WAYPOINTS),
            hover_interp: HoverInterpolator::new(DEFAULT_HOVER_TARGET_HZ),
            sleeper: HighResSleeper::new(),
            last_pointer_inject: None,
            last_contact_recv: None,
            last_jitter_log: None,
        }
    }

    fn all_same_hover_moves(pending: &VecDeque<MessageInbound>) -> bool {
        if pending.is_empty() {
            return false;
        }
        let mut ref_type = None;
        let mut ref_buttons = None;
        for msg in pending {
            match msg {
                MessageInbound::PointerEvent(ev)
                    if is_hover_move(ev)
                        && matches!(ev.pointer_type, PointerType::Pen | PointerType::Mouse) =>
                {
                    if let Some(t) = ref_type {
                        if t != ev.pointer_type || ref_buttons != Some(ev.buttons) {
                            return false;
                        }
                    } else {
                        ref_type = Some(ev.pointer_type);
                        ref_buttons = Some(ev.buttons);
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn pace_and_track_pointer(&mut self, ev: &PointerEvent, was_empty: bool) {
        let now = Instant::now();
        if ev.event_type == PointerEventType::MOVE && !is_hover_move(ev) {
            if was_empty {
                if let Some(prev) = self.last_contact_recv {
                    let gap_ms = now.duration_since(prev).as_millis();
                    if gap_ms >= 50 {
                        let can_log = self
                            .last_jitter_log
                            .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(3));
                        if can_log {
                            debug!(
                                "Network arrival gap during stroke: {}ms (burst {} events)",
                                gap_ms,
                                self.pending.len() + 1
                            );
                            self.last_jitter_log = Some(now);
                        }
                    }
                }
            }
            self.last_contact_recv = Some(now);
        } else if ev.event_type == PointerEventType::DOWN {
            self.last_contact_recv = Some(now);
        } else if matches!(
            ev.event_type,
            PointerEventType::UP
                | PointerEventType::CANCEL
                | PointerEventType::LEAVE
                | PointerEventType::OUT
        ) {
            self.last_contact_recv = None;
        }

        if ev.event_type == PointerEventType::MOVE {
            if let Some(prev) = self.last_pointer_inject {
                let elapsed_us = now.duration_since(prev).as_micros() as u64;
                if elapsed_us < MIN_MOVE_INTERVAL_US {
                    self.sleeper.sleep_micros(MIN_MOVE_INTERVAL_US - elapsed_us);
                }
            }
            self.last_pointer_inject = Some(Instant::now());
        } else if matches!(
            ev.event_type,
            PointerEventType::DOWN
                | PointerEventType::UP
                | PointerEventType::ENTER
                | PointerEventType::OVER
        ) {
            self.last_pointer_inject = Some(now);
        } else if matches!(
            ev.event_type,
            PointerEventType::CANCEL | PointerEventType::LEAVE | PointerEventType::OUT
        ) {
            self.last_pointer_inject = None;
        }
    }

    fn coalesce_pending(pending: &mut VecDeque<MessageInbound>) {
        // 0. Drop stale leading IdleTick whenever a newer event or tick is already queued.
        while pending.len() >= 2 && matches!(pending.front(), Some(MessageInbound::IdleTick)) {
            pending.pop_front();
        }

        // 1. Always jump to the latest hover position when multiple hover moves are queued.
        while pending.len() >= 2 {
            let should_drop_front = match (&pending[0], &pending[1]) {
                (MessageInbound::PointerEvent(a), MessageInbound::PointerEvent(b)) => {
                    is_hover_move(a)
                        && is_hover_move(b)
                        && a.pointer_type == b.pointer_type
                        && a.buttons == b.buttons
                }
                _ => false,
            };
            if should_drop_front {
                pending.pop_front();
            } else {
                break;
            }
        }

        // 2. Curve-preserving compression on the leading contiguous run of same-state
        //    non-hover contact MOVE events. Never drops DOWN/UP/CANCEL/LEAVE/ENTER/OVER,
        //    hover moves, button/pointer-type changes, keyboard, wheel, config, or IdleTick.
        let run_len = match pending.front() {
            Some(MessageInbound::PointerEvent(first))
                if first.event_type == PointerEventType::MOVE && !is_hover_move(first) =>
            {
                let p_type = first.pointer_type;
                let buttons = first.buttons;
                let mut len = 1;
                while len < pending.len() {
                    match &pending[len] {
                        MessageInbound::PointerEvent(ev)
                            if ev.event_type == PointerEventType::MOVE
                                && !is_hover_move(ev)
                                && ev.pointer_type == p_type
                                && ev.buttons == buttons =>
                        {
                            len += 1;
                        }
                        _ => break,
                    }
                }
                len
            }
            _ => 0,
        };

        if run_len > 6 {
            let mut kept_indices: Vec<usize> = Vec::with_capacity(run_len);
            let mut last_x = 0.0;
            let mut last_y = 0.0;
            for i in 0..run_len {
                if let MessageInbound::PointerEvent(ev) = &pending[i] {
                    let is_endpoint = i == 0 || i + 1 == run_len;
                    if is_endpoint
                        || (ev.x - last_x).abs() + (ev.y - last_y).abs() >= 0.0012
                    {
                        kept_indices.push(i);
                        last_x = ev.x;
                        last_y = ev.y;
                    }
                }
            }

            // Heavy backlog: bucketed max perpendicular deviation decimation down to 10 points
            if kept_indices.len() > 12 {
                const TARGET_LEN: usize = 10;
                const BUCKETS: usize = TARGET_LEN - 2;
                let n = kept_indices.len();
                let interior_len = n - 2;
                let mut decimated: Vec<usize> = Vec::with_capacity(TARGET_LEN);
                decimated.push(kept_indices[0]);

                let get_xy = |q_idx: usize| -> (f64, f64) {
                    if let MessageInbound::PointerEvent(ev) = &pending[q_idx] {
                        (ev.x, ev.y)
                    } else {
                        (0.0, 0.0)
                    }
                };

                for b in 0..BUCKETS {
                    let b_start = 1 + (b * interior_len) / BUCKETS;
                    let b_end = 1 + ((b + 1) * interior_len) / BUCKETS;
                    if b_start >= b_end {
                        continue;
                    }
                    let (ax, ay) = get_xy(*decimated.last().unwrap());
                    let (bx, by) = get_xy(kept_indices[b_end]);
                    let abx = bx - ax;
                    let aby = by - ay;
                    let ab_len_sq = abx * abx + aby * aby;

                    let mut best_pos = (b_start + b_end) / 2;
                    let mut best_dist_sq = -1.0f64;
                    if ab_len_sq > 1e-12 {
                        for pos in b_start..b_end {
                            let (px, py) = get_xy(kept_indices[pos]);
                            let cross = (px - ax) * aby - (py - ay) * abx;
                            let dist_sq = (cross * cross) / ab_len_sq;
                            if dist_sq > best_dist_sq {
                                best_dist_sq = dist_sq;
                                best_pos = pos;
                            }
                        }
                        if best_dist_sq <= 1e-12 {
                            best_pos = (b_start + b_end) / 2;
                        }
                    }
                    decimated.push(kept_indices[best_pos]);
                }
                decimated.push(kept_indices[n - 1]);
                kept_indices = decimated;
            }

            if kept_indices.len() < run_len {
                let tail: Vec<MessageInbound> = pending.drain(run_len..).collect();
                let mut run_msgs: Vec<Option<MessageInbound>> =
                    pending.drain(..).map(Some).collect();
                for idx in kept_indices {
                    if let Some(msg) = run_msgs[idx].take() {
                        pending.push_back(msg);
                    }
                }
                pending.extend(tail);
            }
        }
    }
}

impl Iterator for WsWeylusReceiver {
    type Item = Result<MessageInbound, Infallible>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut was_empty = false;
        loop {
            while let Ok(msg) = self.recv.try_recv() {
                self.pending.push_back(msg);
            }

            // Drop any IdleTick when real events (or newer ticks) are also queued.
            if self.pending.len() >= 2
                && self
                    .pending
                    .iter()
                    .any(|m| !matches!(m, MessageInbound::IdleTick))
            {
                self.pending
                    .retain(|m| !matches!(m, MessageInbound::IdleTick));
            }

            if !self.pending.is_empty() {
                if Self::all_same_hover_moves(&self.pending) {
                    self.hover_burst_buf.clear();
                    while let Some(MessageInbound::PointerEvent(ev)) = self.pending.pop_front() {
                        self.hover_burst_buf.push(ev);
                    }
                    let now = Instant::now();
                    if let Some(ev) = self
                        .hover_interp
                        .push_hover_burst(&self.hover_burst_buf, now)
                    {
                        self.pace_and_track_pointer(&ev, was_empty);
                        return Some(Ok(MessageInbound::PointerEvent(ev)));
                    }
                    if let Some(ev) = self.hover_interp.poll(Instant::now()) {
                        self.pace_and_track_pointer(&ev, was_empty);
                        return Some(Ok(MessageInbound::PointerEvent(ev)));
                    }
                    continue;
                }

                Self::coalesce_pending(&mut self.pending);
                let msg = self.pending.pop_front()?;

                if matches!(msg, MessageInbound::IdleTick) {
                    return Some(Ok(msg));
                }

                if let MessageInbound::PointerEvent(ref ev) = msg {
                    if is_pure_hover_entry(ev) {
                        self.hover_interp.seed_hover_entry(ev, Instant::now());
                    } else {
                        self.hover_interp.reset_keep_cadence();
                    }
                    self.pace_and_track_pointer(ev, was_empty);
                } else {
                    self.hover_interp.reset_keep_cadence();
                }

                return Some(Ok(msg));
            }

            // No queued inbound messages: check if an interpolated hover step is due.
            let now = Instant::now();
            if let Some(ev) = self.hover_interp.poll(now) {
                self.pace_and_track_pointer(&ev, false);
                return Some(Ok(MessageInbound::PointerEvent(ev)));
            }

            if let Some(deadline) = self.hover_interp.next_deadline() {
                if deadline > now {
                    let wait_us = deadline.duration_since(now).as_micros() as u64;
                    let _ = self.sleeper.wait_micros_or_wake(wait_us, &self.wake_signal);
                }
                match self.recv.try_recv() {
                    Ok(msg) => {
                        self.pending.push_back(msg);
                    }
                    Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                        self.hover_interp.reset_keep_cadence();
                        return None;
                    }
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {}
                }
                continue;
            }

            was_empty = true;
            let first = self.recv.blocking_recv()?;
            self.pending.push_back(first);
        }
    }
}

impl WeylusReceiver for WsWeylusReceiver {
    type Error = Infallible;

    fn set_target_hover_hz(&mut self, hz: u32) {
        self.hover_interp.set_target_hz(hz);
    }
}

pub enum WsMessage {
    Frame(Frame<'static>),
    MessageOutbound(MessageOutbound),
}

unsafe impl Send for WsMessage {}

#[derive(Clone)]
pub struct WsWeylusSender {
    sender: tokio::sync::mpsc::Sender<WsMessage>,
}

impl WeylusSender for WsWeylusSender {
    type Error = tokio::sync::mpsc::error::SendError<WsMessage>;

    fn send_message(&mut self, message: MessageOutbound) -> Result<(), Self::Error> {
        self.sender
            .blocking_send(WsMessage::MessageOutbound(message))
    }

    fn send_video(&mut self, _bytes: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }
}

const BINARY_POINTER_EVENT_SIZE: usize = 20;

fn decode_binary_pointer_event(chunk: &[u8]) -> PointerEvent {
    let event_type = match chunk[0] {
        1 => PointerEventType::DOWN,
        2 => PointerEventType::UP,
        3 => PointerEventType::MOVE,
        4 => PointerEventType::CANCEL,
        5 => PointerEventType::ENTER,
        6 => PointerEventType::LEAVE,
        7 => PointerEventType::OVER,
        8 => PointerEventType::OUT,
        _ => PointerEventType::MOVE,
    };
    let pointer_type = match chunk[1] {
        1 => PointerType::Pen,
        2 => PointerType::Touch,
        3 => PointerType::Mouse,
        _ => PointerType::Unknown,
    };
    let pointer_id = u16::from_le_bytes([chunk[2], chunk[3]]) as i64;
    let buttons = Button::from_bits_truncate(chunk[4]);
    let button = Button::from_bits_truncate(chunk[5]);
    let x = (u16::from_le_bytes([chunk[6], chunk[7]]) as f64) / 65535.0;
    let y = (u16::from_le_bytes([chunk[8], chunk[9]]) as f64) / 65535.0;
    let pressure = (u16::from_le_bytes([chunk[10], chunk[11]]) as f64) / 65535.0;
    let tilt_x = (chunk[12] as i8) as i32;
    let tilt_y = (chunk[13] as i8) as i32;
    let twist_raw = u16::from_le_bytes([chunk[14], chunk[15]]);
    let twist = if twist_raw <= 359 {
        twist_raw as i32
    } else {
        -1
    };
    let timestamp_ms = u32::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19]]) as u64;

    PointerEvent {
        event_type,
        pointer_id,
        timestamp: timestamp_ms * 1000,
        is_primary: true,
        pointer_type,
        button,
        buttons,
        x,
        y,
        pressure,
        tilt_x,
        tilt_y,
        twist,
        width: 0.0,
        height: 0.0,
    }
}

pub fn weylus_websocket_channel(
    websocket: WebSocket<TokioIo<Upgraded>>,
    semaphore_shutdown: Arc<tokio::sync::Semaphore>,
) -> (WsWeylusSender, WsWeylusReceiver) {
    let (rx, mut tx) = websocket.split(|ws| tokio::io::split(ws));

    let mut rx = FragmentCollectorRead::new(rx);

    let (sender_inbound, receiver_inbound) = channel::<MessageInbound>(512);
    let (sender_outbound, mut receiver_outbound) = channel::<WsMessage>(512);
    let wake_signal = WakeSignal::new();

    // Separate idle-watchdog task (avoids polling FragmentCollectorRead::read_frame inside a
    // timer select! which is not cancellation-safe, and holds only a WeakSender so it never
    // keeps receiver_inbound open after the websocket reader exits).
    let weak_inbound = sender_inbound.downgrade();
    let watchdog_notify = Arc::new(tokio::sync::Notify::new());
    let (rx_closed_tx, mut rx_closed_rx) = tokio::sync::oneshot::channel::<()>();

    {
        let watchdog_notify = watchdog_notify.clone();
        let wake_signal = wake_signal.clone();
        tokio::spawn(async move {
            let mut ticks_left: u8 = 0;
            loop {
                if ticks_left == 0 {
                    tokio::select! {
                        _ = watchdog_notify.notified() => {
                            ticks_left = 8;
                        }
                        _ = &mut rx_closed_rx => break,
                    }
                } else {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(250)) => {
                            let Some(tx) = weak_inbound.upgrade() else {
                                break;
                            };
                            if tx.try_send(MessageInbound::IdleTick).is_ok() {
                                wake_signal.signal();
                            }
                            ticks_left -= 1;
                        }
                        _ = watchdog_notify.notified() => {
                            ticks_left = 8;
                        }
                        _ = &mut rx_closed_rx => break,
                    }
                }
            }
        });
    }

    {
        let sender_outbound = sender_outbound.clone();
        let watchdog_notify = watchdog_notify.clone();
        let wake_signal = wake_signal.clone();
        tokio::spawn(async move {
            let mut send_fn = |frame| async {
                if let Err(err) = sender_outbound.send(WsMessage::Frame(frame)).await {
                    warn!("Failed to send websocket frame while receiving fragmented frame: {err}.")
                };
                Ok(())
            };

            loop {
                let fut = rx.read_frame::<_, WebSocketError>(&mut send_fn);

                let frame = tokio::select! {
                    _ = semaphore_shutdown.acquire() => break,
                    frame = fut => match frame {
                        Ok(frame) => frame,
                        Err(err) => {
                            warn!("Invalid websocket frame: {err}.");
                            break;
                        },
                    },
                };
                match frame.opcode {
                    OpCode::Close => break,
                    OpCode::Text => match serde_json::from_slice(&frame.payload) {
                        Ok(msg) => {
                            let is_pointer = matches!(msg, MessageInbound::PointerEvent(_));
                            if let Err(err) = sender_inbound.send(msg).await {
                                warn!("Failed to forward inbound message to WeylusClientHandler: {err}.");
                            } else {
                                wake_signal.signal();
                                if is_pointer {
                                    watchdog_notify.notify_one();
                                }
                            }
                        }
                        Err(err) => warn!("Failed to parse message: {err}"),
                    },
                    OpCode::Binary => {
                        let payload = &frame.payload;
                        if payload.len() % BINARY_POINTER_EVENT_SIZE == 0 && !payload.is_empty() {
                            let mut sent_any = false;
                            for chunk in payload.chunks_exact(BINARY_POINTER_EVENT_SIZE) {
                                let event = decode_binary_pointer_event(chunk);
                                if let Err(err) = sender_inbound.send(MessageInbound::PointerEvent(event)).await {
                                    warn!("Failed to forward binary pointer event to WeylusClientHandler: {err}.");
                                    break;
                                }
                                sent_any = true;
                            }
                            if sent_any {
                                wake_signal.signal();
                                watchdog_notify.notify_one();
                            }
                        } else {
                            warn!("Received binary frame with unexpected length: {}", payload.len());
                        }
                    }
                    _ => {}
                }
            }
            drop(sender_inbound);
            wake_signal.signal();
            let _ = rx_closed_tx.send(());
        });
    }

    tokio::spawn(async move {
        loop {
            let msg = if let Some(msg) = receiver_outbound.recv().await {
                msg
            } else {
                break;
            };

            match msg {
                WsMessage::Frame(frame) => {
                    if let Err(err) = tx.write_frame(frame).await {
                        if let WebSocketError::ConnectionClosed = err {
                            break;
                        }
                        warn!("Failed to send frame: {err}");
                    }
                }
                WsMessage::MessageOutbound(msg) => {
                    let json_string = serde_json::to_string(&msg).unwrap();
                    let data = json_string.as_bytes();
                    if let Err(err) = tx.write_frame(Frame::text(data.into())).await {
                        if let WebSocketError::ConnectionClosed = err {
                            break;
                        }
                        warn!("Failed to send outbound message: {err}");
                    }
                }
            }
        }
    });

    (
        WsWeylusSender {
            sender: sender_outbound,
        },
        WsWeylusReceiver::new(receiver_inbound, wake_signal),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_binary_pointer_event() {
        let mut chunk = [0u8; BINARY_POINTER_EVENT_SIZE];
        chunk[0] = 3; // MOVE
        chunk[1] = 1; // Pen
        chunk[2] = 42; // pointer_id = 42
        chunk[3] = 0;
        chunk[4] = 1; // buttons = PRIMARY
        chunk[5] = 1; // button = PRIMARY
        let x_u16 = 32768u16;
        chunk[6..8].copy_from_slice(&x_u16.to_le_bytes());
        let y_u16 = 16384u16;
        chunk[8..10].copy_from_slice(&y_u16.to_le_bytes());
        let p_u16 = 49151u16;
        chunk[10..12].copy_from_slice(&p_u16.to_le_bytes());
        chunk[12] = 15; // tilt_x = 15
        chunk[13] = (-20i8) as u8; // tilt_y = -20
        let twist_u16 = 275u16;
        chunk[14..16].copy_from_slice(&twist_u16.to_le_bytes());
        let ts_u32 = 123456u32;
        chunk[16..20].copy_from_slice(&ts_u32.to_le_bytes());

        let ev = decode_binary_pointer_event(&chunk);
        assert_eq!(ev.event_type, PointerEventType::MOVE);
        assert_eq!(ev.pointer_type, PointerType::Pen);
        assert_eq!(ev.pointer_id, 42);
        assert_eq!(ev.buttons, Button::PRIMARY);
        assert_eq!(ev.button, Button::PRIMARY);
        assert!((ev.x - 0.5).abs() < 0.001);
        assert!((ev.y - 0.25).abs() < 0.001);
        assert!((ev.pressure - 0.75).abs() < 0.001);
        assert_eq!(ev.tilt_x, 15);
        assert_eq!(ev.tilt_y, -20);
        assert_eq!(ev.twist, 275);
        assert_eq!(ev.timestamp, 123456000);

        // Disabled / unsupported twist sentinel (0xFFFF) decodes to -1
        chunk[14..16].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let ev_disabled = decode_binary_pointer_event(&chunk);
        assert_eq!(ev_disabled.twist, -1);
    }

    fn make_pen_event(
        event_type: PointerEventType,
        buttons: Button,
        pressure: f64,
        x: f64,
        ts_ms: u64,
    ) -> PointerEvent {
        PointerEvent {
            event_type,
            pointer_id: 1,
            timestamp: ts_ms * 1000,
            is_primary: true,
            pointer_type: PointerType::Pen,
            button: if buttons.contains(Button::PRIMARY) {
                Button::PRIMARY
            } else {
                Button::NONE
            },
            buttons,
            x,
            y: 0.5,
            pressure,
            tilt_x: 0,
            tilt_y: 0,
            twist: 0,
            width: 0.0,
            height: 0.0,
        }
    }

    #[test]
    fn test_coalesce_pending_hover_and_backlog() {
        let mut q = VecDeque::new();
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::MOVE,
            Button::NONE,
            0.0,
            0.1,
            1000,
        )));
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::MOVE,
            Button::NONE,
            0.0,
            0.2,
            1004,
        )));
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::MOVE,
            Button::NONE,
            0.0,
            0.3,
            1008,
        )));
        // Contact event stops hover coalescing
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::DOWN,
            Button::PRIMARY,
            0.4,
            0.3,
            1012,
        )));

        WsWeylusReceiver::coalesce_pending(&mut q);
        assert_eq!(q.len(), 2);
        match &q[0] {
            MessageInbound::PointerEvent(ev) => assert!((ev.x - 0.3).abs() < 1e-6),
            _ => panic!("expected pointer event"),
        }
        match &q[1] {
            MessageInbound::PointerEvent(ev) => assert_eq!(ev.event_type, PointerEventType::DOWN),
            _ => panic!("expected down event"),
        }
    }

    #[test]
    fn test_coalesce_pending_eraser_hover_preserves_mode_switch() {
        let mut q = VecDeque::new();
        // Normal hover
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::MOVE,
            Button::NONE,
            0.0,
            0.1,
            1000,
        )));
        // Switch to soft eraser hover: must NOT coalesce across button change
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::MOVE,
            Button::ERASER,
            0.0,
            0.2,
            1004,
        )));
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::MOVE,
            Button::ERASER,
            0.0,
            0.3,
            1008,
        )));

        WsWeylusReceiver::coalesce_pending(&mut q);
        // First normal hover stays because buttons differ from second;
        // after popping it, the two eraser hovers coalesce into one.
        assert_eq!(q.len(), 3);
        q.pop_front();
        WsWeylusReceiver::coalesce_pending(&mut q);
        assert_eq!(q.len(), 1);
        match &q[0] {
            MessageInbound::PointerEvent(ev) => {
                assert_eq!(ev.buttons, Button::ERASER);
                assert!((ev.x - 0.3).abs() < 1e-6);
            }
            _ => panic!("expected eraser hover pointer event"),
        }
    }

    #[test]
    fn test_coalesce_pending_heavy_contact_burst_preserves_up() {
        let mut q = VecDeque::new();
        for i in 0..30 {
            q.push_back(MessageInbound::PointerEvent(make_pen_event(
                PointerEventType::MOVE,
                Button::PRIMARY,
                0.5,
                (i as f64) * 0.02,
                1000 + (i as u64) * 4,
            )));
        }
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::UP,
            Button::NONE,
            0.0,
            0.6,
            1200,
        )));

        WsWeylusReceiver::coalesce_pending(&mut q);
        assert!(q.len() <= 12, "expected heavy burst bounded to <= 12, got {}", q.len());
        match q.back() {
            Some(MessageInbound::PointerEvent(ev)) => assert_eq!(ev.event_type, PointerEventType::UP),
            _ => panic!("expected UP event preserved at back"),
        }
        match q.front() {
            Some(MessageInbound::PointerEvent(ev)) => {
                assert_eq!(ev.event_type, PointerEventType::MOVE);
                assert_eq!(ev.buttons, Button::PRIMARY);
            }
            _ => panic!("expected contact MOVE at front"),
        }
    }

    #[test]
    fn test_coalesce_pending_heavy_curve_preserves_arc_peak() {
        let mut q = VecDeque::new();
        for i in 0..30 {
            let t = (i as f64) / 29.0;
            let mut ev = make_pen_event(
                PointerEventType::MOVE,
                Button::PRIMARY,
                0.5,
                0.1 + 0.6 * t,
                1000 + (i as u64) * 4,
            );
            ev.y = 0.5 - 0.25 * (std::f64::consts::PI * t).sin();
            q.push_back(MessageInbound::PointerEvent(ev));
        }
        let mut up = make_pen_event(PointerEventType::UP, Button::NONE, 0.0, 0.7, 1200);
        up.y = 0.5;
        q.push_back(MessageInbound::PointerEvent(up));

        WsWeylusReceiver::coalesce_pending(&mut q);
        assert!(q.len() <= 12, "expected heavy curve bounded to <= 12, got {}", q.len());
        match q.front() {
            Some(MessageInbound::PointerEvent(ev)) => {
                assert_eq!(ev.event_type, PointerEventType::MOVE);
                assert!((ev.x - 0.1).abs() < 1e-6, "expected first curve point preserved, got x={}", ev.x);
            }
            _ => panic!("expected first curve MOVE preserved at front"),
        }
        match q.back() {
            Some(MessageInbound::PointerEvent(ev)) => assert_eq!(ev.event_type, PointerEventType::UP),
            _ => panic!("expected UP event preserved at back"),
        }
        let has_arc_peak = q.iter().any(|m| match m {
            MessageInbound::PointerEvent(ev) => {
                ev.event_type == PointerEventType::MOVE && ev.y <= 0.28
            }
            _ => false,
        });
        assert!(has_arc_peak, "expected curve peak (y <= 0.28) to be preserved after decimation");
    }

    #[test]
    fn test_coalesce_pending_drops_stale_leading_idle_tick() {
        let mut q = VecDeque::new();
        q.push_back(MessageInbound::IdleTick);
        q.push_back(MessageInbound::IdleTick);
        q.push_back(MessageInbound::PointerEvent(make_pen_event(
            PointerEventType::DOWN,
            Button::PRIMARY,
            0.3,
            0.2,
            1000,
        )));

        WsWeylusReceiver::coalesce_pending(&mut q);
        assert_eq!(q.len(), 1);
        match &q[0] {
            MessageInbound::PointerEvent(ev) => assert_eq!(ev.event_type, PointerEventType::DOWN),
            _ => panic!("expected DOWN event after dropping stale ticks"),
        }
    }

    fn make_hover_ev(x: f64, y: f64, tilt_x: i32, tilt_y: i32, twist: i32, ts_ms: u64) -> PointerEvent {
        PointerEvent {
            event_type: PointerEventType::MOVE,
            pointer_id: 1,
            timestamp: ts_ms * 1000,
            is_primary: true,
            pointer_type: PointerType::Pen,
            button: Button::NONE,
            buttons: Button::NONE,
            x,
            y,
            pressure: 0.0,
            tilt_x,
            tilt_y,
            twist,
            width: 0.0,
            height: 0.0,
        }
    }

    #[test]
    fn test_hover_interpolator_30hz_to_144hz_phase_continuity() {
        let mut interp = HoverInterpolator::new(144);
        let t0 = Instant::now();

        // First packet always jumps immediately to establish position.
        let p0 = interp.push_hover_burst(&[make_hover_ev(0.10, 0.20, 0, 0, -1, 0)], t0);
        assert!(p0.is_some());
        assert!((p0.unwrap().x - 0.10).abs() < 1e-6);

        // Second packet 33.333ms later (30Hz LPM): interpolation activates, no immediate jump.
        let t1 = t0 + Duration::from_micros(33_333);
        let p1 = interp.push_hover_burst(&[make_hover_ev(0.40, 0.20, 0, 0, -1, 33)], t1);
        assert!(p1.is_none());

        let mut emitted = Vec::new();
        let t2 = t1 + Duration::from_micros(33_333);
        while let Some(d) = interp.next_deadline() {
            if d > t2 {
                break;
            }
            if let Some(ev) = interp.poll(d) {
                emitted.push((d.duration_since(t1).as_micros() as u64, ev.x));
            }
        }
        // Expect ~4 steps across 33.3ms at 144Hz (6944us spacing) with monotonic motion.
        assert!(emitted.len() >= 4, "expected >=4 steps, got {}", emitted.len());
        for w in emitted.windows(2) {
            let dt = w[1].0 - w[0].0;
            assert!((6_900..=7_000).contains(&dt), "unexpected step spacing: {dt}us");
            assert!(w[1].1 > w[0].1, "expected monotonic x progress");
        }
        let prev_emit_time = t1 + Duration::from_micros(emitted.last().unwrap().0);
        let prev_x = emitted.last().unwrap().1;

        // Third packet arrives mid-cycle: phase lock continues cleanly from previous deadline.
        let p2 = interp.push_hover_burst(&[make_hover_ev(0.70, 0.20, 0, 0, -1, 67)], t2);
        assert!(p2.is_none());
        let first_next_deadline = interp.next_deadline().unwrap();
        let boundary_dt = first_next_deadline.duration_since(prev_emit_time).as_micros() as u64;
        assert!(
            (6_900..=7_000).contains(&boundary_dt),
            "expected phase-locked boundary dt ~6944us, got {boundary_dt}us"
        );

        // Drain to completion (user stops moving): must land exactly on (0.70, 0.20) with no overshoot.
        let mut last_ev = None;
        while let Some(d) = interp.next_deadline() {
            if let Some(ev) = interp.poll(d) {
                assert!(ev.x >= prev_x - 1e-6 && ev.x <= 0.70 + 1e-6, "overshoot/rollback: {}", ev.x);
                last_ev = Some(ev);
            }
        }
        let final_ev = last_ev.expect("expected final settled hover event");
        assert!((final_ev.x - 0.70).abs() < 1e-6);
        assert!((final_ev.y - 0.20).abs() < 1e-6);
        assert!(interp.next_deadline().is_none());
    }

    #[test]
    fn test_hover_interpolator_30hz_to_60hz_and_60hz_passthrough() {
        // 30Hz -> 60Hz interpolates.
        let mut interp60 = HoverInterpolator::new(60);
        let t0 = Instant::now();
        assert!(interp60.push_hover_burst(&[make_hover_ev(0.0, 0.0, 0, 0, -1, 0)], t0).is_some());
        let t1 = t0 + Duration::from_micros(33_333);
        assert!(interp60.push_hover_burst(&[make_hover_ev(0.2, 0.0, 0, 0, -1, 33)], t1).is_none());
        let first_step = interp60.poll(interp60.next_deadline().unwrap()).unwrap();
        assert!(first_step.x > 0.05 && first_step.x < 0.15, "expected midpoint step, got {}", first_step.x);

        // 60Hz -> 60Hz passes through immediately with zero latency.
        let mut passthrough = HoverInterpolator::new(60);
        assert!(passthrough.push_hover_burst(&[make_hover_ev(0.0, 0.0, 0, 0, -1, 0)], t0).is_some());
        let t60 = t0 + Duration::from_micros(16_666);
        let direct = passthrough.push_hover_burst(&[make_hover_ev(0.2, 0.0, 0, 0, -1, 17)], t60);
        assert!(direct.is_some());
        assert!((direct.unwrap().x - 0.2).abs() < 1e-6);
        assert!(passthrough.next_deadline().is_none());

        // 60Hz -> 144Hz interpolates.
        let mut interp144 = HoverInterpolator::new(144);
        assert!(interp144.push_hover_burst(&[make_hover_ev(0.0, 0.0, 0, 0, -1, 0)], t0).is_some());
        assert!(interp144.push_hover_burst(&[make_hover_ev(0.2, 0.0, 0, 0, -1, 17)], t60).is_none());
        assert!(interp144.next_deadline().is_some());
    }

    #[test]
    fn test_hover_interpolator_120hz_bypass_and_fast_disengage() {
        let mut interp = HoverInterpolator::new(165);
        let t0 = Instant::now();

        // Native 120Hz passes straight through immediately.
        assert!(interp.push_hover_burst(&[make_hover_ev(0.1, 0.1, 0, 0, -1, 0)], t0).is_some());
        let t1 = t0 + Duration::from_micros(8_333);
        assert!(interp.push_hover_burst(&[make_hover_ev(0.2, 0.1, 0, 0, -1, 8)], t1).is_some());
        assert!(interp.next_deadline().is_none());

        // Drop to 30Hz LPM: activates interpolation.
        let t2 = t1 + Duration::from_micros(33_333);
        assert!(interp.push_hover_burst(&[make_hover_ev(0.3, 0.1, 0, 0, -1, 42)], t2).is_none());
        let t3 = t2 + Duration::from_micros(33_333);
        assert!(interp.push_hover_burst(&[make_hover_ev(0.4, 0.1, 0, 0, -1, 75)], t3).is_none());

        // Recover to 120Hz: first fast frame is smoothed (resists single jitter spike),
        // second fast frame immediately disengages back to 0ms passthrough.
        let t4 = t3 + Duration::from_micros(8_333);
        assert!(interp.push_hover_burst(&[make_hover_ev(0.5, 0.1, 0, 0, -1, 83)], t4).is_none());
        let t5 = t4 + Duration::from_micros(8_333);
        let recovered = interp.push_hover_burst(&[make_hover_ev(0.6, 0.1, 0, 0, -1, 92)], t5);
        assert!(recovered.is_some());
        assert!((recovered.unwrap().x - 0.6).abs() < 1e-6);
        assert!(interp.next_deadline().is_none());
    }

    #[test]
    fn test_hover_interpolator_coalesced_burst_polyline() {
        let mut interp = HoverInterpolator::new(144);
        let t0 = Instant::now();
        assert!(interp.push_hover_burst(&[make_hover_ev(0.0, 0.0, 0, 0, -1, 0)], t0).is_some());

        // 30Hz burst containing an L-shaped corner at midpoint (0.4, 0.0) -> (0.4, 0.4).
        let t1 = t0 + Duration::from_micros(32_000);
        let burst = [
            make_hover_ev(0.4, 0.0, 0, 0, -1, 16),
            make_hover_ev(0.4, 0.4, 0, 0, -1, 32),
        ];
        assert!(interp.push_hover_burst(&burst, t1).is_none());

        let seg = interp.segment.as_ref().unwrap();
        let mid = seg.sample_at_u(0.5);
        assert!((mid.x - 0.4).abs() < 1e-6 && mid.y.abs() < 1e-6, "expected corner at u=0.5, got {mid:?}");
        let quarter = seg.sample_at_u(0.25);
        assert!((quarter.x - 0.2).abs() < 1e-6 && quarter.y.abs() < 1e-6);
        let three_q = seg.sample_at_u(0.75);
        assert!((three_q.x - 0.4).abs() < 1e-6 && (three_q.y - 0.2).abs() < 1e-6);
    }

    #[test]
    fn test_hover_interpolator_cancel_on_contact_and_idle_pause() {
        let mut interp = HoverInterpolator::new(144);
        let t0 = Instant::now();
        assert!(interp.push_hover_burst(&[make_hover_ev(0.1, 0.1, 0, 0, -1, 0)], t0).is_some());
        let t1 = t0 + Duration::from_micros(33_333);
        assert!(interp.push_hover_burst(&[make_hover_ev(0.5, 0.5, 0, 0, -1, 33)], t1).is_none());
        assert!(interp.next_deadline().is_some());

        // Cancel on DOWN / LEAVE / button change clears segment immediately.
        interp.reset_keep_cadence();
        assert!(interp.next_deadline().is_none());
        assert!(interp.poll(t1 + Duration::from_millis(20)).is_none());

        // After reset, next hover jumps immediately instead of sliding from (0.5, 0.5).
        let t2 = t1 + Duration::from_millis(40);
        let jumped = interp.push_hover_burst(&[make_hover_ev(0.9, 0.9, 0, 0, -1, 73)], t2);
        assert!(jumped.is_some());
        assert!((jumped.unwrap().x - 0.9).abs() < 1e-6);

        // Idle pause (>250ms) also resets so next hover jumps immediately.
        let t3 = t2 + Duration::from_millis(300);
        let after_pause = interp.push_hover_burst(&[make_hover_ev(0.2, 0.2, 0, 0, -1, 373)], t3);
        assert!(after_pause.is_some());
        assert!((after_pause.unwrap().x - 0.2).abs() < 1e-6);
        assert!(interp.next_deadline().is_none());
    }

    #[test]
    fn test_hover_interpolator_twist_wrap_and_disabled() {
        assert_eq!(lerp_twist(350, 10, 0.5), 0);
        assert_eq!(lerp_twist(10, 350, 0.5), 0);
        assert_eq!(lerp_twist(350, 10, 0.25), 355);
        assert_eq!(lerp_twist(-1, -1, 0.5), -1);
        assert_eq!(lerp_twist(45, -1, 0.5), -1);
        assert_eq!(lerp_twist(-1, 45, 0.5), 45);
    }

    #[test]
    fn test_high_res_sleeper_wake_signal_interrupts_wait() {
        let sleeper = HighResSleeper::new();
        let wake = WakeSignal::new();
        let wake_bg = wake.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(3));
            wake_bg.signal();
        });
        let start = Instant::now();
        let woken = sleeper.wait_micros_or_wake(20_000, &wake);
        let elapsed = start.elapsed();
        handle.join().unwrap();
        assert!(woken, "expected wait_micros_or_wake to return true when signaled");
        assert!(
            elapsed < Duration::from_millis(18),
            "expected early wake (<18ms), got {elapsed:?}"
        );
    }
}
