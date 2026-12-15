//! Bounded, thread-safe console log buffer and optional [`log::Log`] adapter for the inspector.
use std::{
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use solor::{Context, SharedString};

/// Default maximum number of log entries retained by an [`InspectorLogBuffer`].
pub const DEFAULT_LOG_CAPACITY: usize = 500;

/// Severity level for entries displayed in the inspector Console panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InspectorLogLevel {
    /// Critical error message.
    Error,
    /// Non-fatal warning message.
    Warn,
    /// Informational diagnostic message.
    Info,
    /// Verbose debug or trace message.
    Debug,
}

impl InspectorLogLevel {
    /// Uppercase badge text for this log level.
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }
}

impl From<log::Level> for InspectorLogLevel {
    fn from(level: log::Level) -> Self {
        match level {
            log::Level::Error => Self::Error,
            log::Level::Warn => Self::Warn,
            log::Level::Info => Self::Info,
            log::Level::Debug | log::Level::Trace => Self::Debug,
        }
    }
}

/// A single console entry stored inside an [`InspectorLogBuffer`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InspectorLogEntry {
    /// Monotonic sequence number assigned on insertion.
    pub seq: u64,
    /// Entry severity level.
    pub level: InspectorLogLevel,
    /// Source target or subsystem tag (for example `"solor::layout"` or `"inspector"`).
    pub target: SharedString,
    /// Human-readable message text.
    pub message: SharedString,
}

struct LogBufferInner {
    capacity: usize,
    next_seq: u64,
    version: u64,
    entries: VecDeque<InspectorLogEntry>,
}

/// Thread-safe, ring-buffered console log store shared between an application and [`crate::InspectorHost`].
#[derive(Clone)]
pub struct InspectorLogBuffer {
    inner: Arc<Mutex<LogBufferInner>>,
}

impl Default for InspectorLogBuffer {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_LOG_CAPACITY)
    }
}

impl InspectorLogBuffer {
    /// Creates an empty log buffer retaining at most `capacity` recent entries (minimum 1).
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(LogBufferInner {
                capacity: cap,
                next_seq: 1,
                version: 0,
                entries: VecDeque::with_capacity(cap.min(64)),
            })),
        }
    }

    /// Appends a log entry, evicting the oldest entry if the buffer is at capacity.
    pub fn push(
        &self,
        level: InspectorLogLevel,
        target: impl Into<SharedString>,
        message: impl Into<SharedString>,
    ) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let seq = guard.next_seq;
        guard.next_seq = guard.next_seq.saturating_add(1);
        guard.version = guard.version.saturating_add(1);
        if guard.entries.len() >= guard.capacity {
            guard.entries.pop_front();
        }
        guard.entries.push_back(InspectorLogEntry {
            seq,
            level,
            target: target.into(),
            message: message.into(),
        });
    }

    /// Removes all buffered entries.
    pub fn clear(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.entries.is_empty() {
            guard.entries.clear();
            guard.version = guard.version.saturating_add(1);
        }
    }

    /// Returns a monotonic revision counter incremented on every push or clear.
    pub fn version(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).version
    }

    /// Returns a cloned snapshot of all buffered entries in chronological order.
    pub fn entries(&self) -> Vec<InspectorLogEntry> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .cloned()
            .collect()
    }

    /// Returns the number of currently buffered entries.
    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Returns `true` when the buffer holds no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// [`log::Log`] adapter that forwards `log` crate records into an [`InspectorLogBuffer`].
pub struct InspectorLogSink {
    buffer: InspectorLogBuffer,
    max_level: log::LevelFilter,
}

impl InspectorLogSink {
    /// Creates a [`log::Log`] sink forwarding records up to `max_level` into `buffer`.
    pub fn new(buffer: InspectorLogBuffer, max_level: log::LevelFilter) -> Self {
        Self { buffer, max_level }
    }

    /// Installs this sink as the global [`log`] logger and sets [`log::set_max_level`].
    pub fn install(self) -> std::result::Result<(), log::SetLoggerError> {
        let level = self.max_level;
        log::set_boxed_logger(Box::new(self))?;
        log::set_max_level(level);
        Ok(())
    }
}

impl log::Log for InspectorLogSink {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= self.max_level
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        self.buffer.push(
            InspectorLogLevel::from(record.level()),
            record.target().to_string(),
            format!("{}", record.args()),
        );
    }

    fn flush(&self) {}
}

pub(crate) type QuickActionFn = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

/// Custom quick-action button registered by an application for the Console toolbar.
#[derive(Clone)]
pub(crate) struct QuickAction {
    pub(crate) label: SharedString,
    pub(crate) callback: QuickActionFn,
}
