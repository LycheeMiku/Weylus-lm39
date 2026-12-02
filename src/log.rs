use std::io::Write;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{mpsc, OnceLock};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::reload;
use tracing_subscriber::util::SubscriberInitExt;

use crate::config::LogLevel;

struct GuiTracingWriter {
    gui_sender: mpsc::SyncSender<String>,
}

impl Write for GuiTracingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.gui_sender
            .try_send(String::from_utf8_lossy(buf).trim_start().into())
            .ok();
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct GuiTracingWriterFactory {
    sender: mpsc::SyncSender<String>,
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for GuiTracingWriterFactory {
    type Writer = GuiTracingWriter;
    fn make_writer(&'a self) -> Self::Writer {
        Self::Writer {
            gui_sender: self.sender.clone(),
        }
    }
}

static CURRENT_LOG_LEVEL: AtomicU8 = AtomicU8::new(2); // 0=Error, 1=Warn, 2=Info, 3=Debug, 4=Trace
static RELOAD_HANDLE: OnceLock<Box<dyn Fn(LevelFilter) + Send + Sync>> = OnceLock::new();

fn initial_log_level() -> LogLevel {
    let mut level = LogLevel::default();
    if let Ok(var) = std::env::var("WEYLUS_LOG_LEVEL") {
        if let Ok(parsed) = var.parse::<tracing::Level>() {
            level = LogLevel::from_tracing_level(parsed);
        }
    }
    level
}

pub fn get_log_level() -> tracing::Level {
    let idx = CURRENT_LOG_LEVEL.load(Ordering::Relaxed) as i32;
    LogLevel::from_index(idx).to_tracing_level()
}

pub fn set_log_level(level: LogLevel) {
    CURRENT_LOG_LEVEL.store(level.to_index() as u8, Ordering::Relaxed);
    let filter = LevelFilter::from_level(level.to_tracing_level());
    if let Some(reload_fn) = RELOAD_HANDLE.get() {
        reload_fn(filter);
    }
}

pub fn setup_logging(sender: mpsc::SyncSender<String>) {
    let initial = initial_log_level();
    CURRENT_LOG_LEVEL.store(initial.to_index() as u8, Ordering::Relaxed);
    let initial_filter = LevelFilter::from_level(initial.to_tracing_level());

    let (filter_layer, reload_handle) = reload::Layer::new(initial_filter);
    let _ = RELOAD_HANDLE.set(Box::new(move |new_filter| {
        let _ = reload_handle.reload(new_filter);
    }));

    if std::env::var("WEYLUS_LOG_JSON").is_ok() {
        let console_layer = tracing_subscriber::fmt::Layer::default()
            .json()
            .with_writer(std::io::stdout);
        let gui_layer = tracing_subscriber::fmt::Layer::default()
            .with_ansi(false)
            .without_time()
            .with_target(false)
            .compact()
            .with_writer(GuiTracingWriterFactory { sender });
        tracing_subscriber::registry()
            .with(filter_layer)
            .with(console_layer)
            .with(gui_layer)
            .init();
    } else {
        let console_layer = tracing_subscriber::fmt::Layer::default()
            .with_writer(std::io::stderr);
        let gui_layer = tracing_subscriber::fmt::Layer::default()
            .with_ansi(false)
            .without_time()
            .with_target(false)
            .compact()
            .with_writer(GuiTracingWriterFactory { sender });
        tracing_subscriber::registry()
            .with(filter_layer)
            .with(console_layer)
            .with(gui_layer)
            .init();
    }
}
