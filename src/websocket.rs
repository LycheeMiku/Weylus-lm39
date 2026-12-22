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
        }
    }

    pub fn run(mut self)
    where
        R: WeylusReceiver,
        S: WeylusSender + Clone + Send + Sync + 'static,
        FnUInput: Fn(),
    {
        for message in self.receiver.take().unwrap() {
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
                    d.update_tablet_config(config.stylus_only, config.orientation, config.pressure_sensitivity);
                }
            } else if self.input_device.as_ref().map_or(true, |d| {
                d.device_type() != InputDeviceType::AutoPilotDevice
            }) {
                self.input_device = Some(Box::new(
                    crate::input::autopilot_device::AutoPilotDevice::new(capturable.clone()),
                ));
            } else if let Some(d) = self.input_device.as_mut() {
                d.set_capturable(capturable.clone());
                d.update_tablet_config(config.stylus_only, config.orientation, config.pressure_sensitivity);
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
                dev.update_tablet_config(config.stylus_only, config.orientation, config.pressure_sensitivity);
                self.input_device = Some(Box::new(dev));
            } else if let Some(d) = self.input_device.as_mut() {
                d.set_capturable(capturable.clone());
                d.update_tablet_config(config.stylus_only, config.orientation, config.pressure_sensitivity);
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

pub struct WsWeylusReceiver {
    recv: tokio::sync::mpsc::Receiver<MessageInbound>,
    pending: VecDeque<MessageInbound>,
    sleeper: HighResSleeper,
    last_pointer_inject: Option<Instant>,
    last_contact_recv: Option<Instant>,
    last_jitter_log: Option<Instant>,
}

impl WsWeylusReceiver {
    fn new(recv: tokio::sync::mpsc::Receiver<MessageInbound>) -> Self {
        Self {
            recv,
            pending: VecDeque::with_capacity(64),
            sleeper: HighResSleeper::new(),
            last_pointer_inject: None,
            last_contact_recv: None,
            last_jitter_log: None,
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

        // 2. Moderate backlog (>8 events): drop tiny sub-4px intermediate MOVE points.
        while pending.len() > 8 {
            let should_drop_front = match (&pending[0], &pending[1]) {
                (MessageInbound::PointerEvent(a), MessageInbound::PointerEvent(b)) => {
                    a.event_type == PointerEventType::MOVE
                        && b.event_type == PointerEventType::MOVE
                        && a.pointer_type == b.pointer_type
                        && a.buttons == b.buttons
                        && ((a.x - b.x).abs() + (a.y - b.y).abs()) < 0.004
                }
                _ => false,
            };
            if should_drop_front {
                pending.pop_front();
            } else {
                break;
            }
        }

        // 3. Heavy backlog (>20 events): aggressively collapse consecutive same-state MOVE
        //    events at the front until bounded to <= 12 events, without ever dropping
        //    DOWN/UP/CANCEL/LEAVE/ENTER/OVER, button changes, keyboard, wheel, or config.
        if pending.len() > 20 {
            while pending.len() > 12 {
                let should_drop_front = match (&pending[0], &pending[1]) {
                    (MessageInbound::PointerEvent(a), MessageInbound::PointerEvent(b)) => {
                        a.event_type == PointerEventType::MOVE
                            && b.event_type == PointerEventType::MOVE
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
        }
    }
}

impl Iterator for WsWeylusReceiver {
    type Item = Result<MessageInbound, Infallible>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut was_empty = false;
        if self.pending.is_empty() {
            was_empty = true;
            let first = self.recv.blocking_recv()?;
            self.pending.push_back(first);
        }
        while let Ok(msg) = self.recv.try_recv() {
            self.pending.push_back(msg);
        }

        Self::coalesce_pending(&mut self.pending);
        let msg = self.pending.pop_front()?;

        if let MessageInbound::PointerEvent(ref ev) = msg {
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
                // Always-on 6.0ms spacing (~166Hz ceiling, comfortably above 120Hz displays)
                // even during backlogs so we never flood win32k/OneNote at high frequency.
                const MIN_MOVE_INTERVAL_US: u64 = 6_000;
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

        Some(Ok(msg))
    }
}

impl WeylusReceiver for WsWeylusReceiver {
    type Error = Infallible;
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

    // Separate idle-watchdog task (avoids polling FragmentCollectorRead::read_frame inside a
    // timer select! which is not cancellation-safe, and holds only a WeakSender so it never
    // keeps receiver_inbound open after the websocket reader exits).
    let weak_inbound = sender_inbound.downgrade();
    let watchdog_notify = Arc::new(tokio::sync::Notify::new());
    let (rx_closed_tx, mut rx_closed_rx) = tokio::sync::oneshot::channel::<()>();

    {
        let watchdog_notify = watchdog_notify.clone();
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
                            let _ = tx.try_send(MessageInbound::IdleTick);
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
                            } else if is_pointer {
                                watchdog_notify.notify_one();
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
        WsWeylusReceiver::new(receiver_inbound),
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
}
