use log::{LevelFilter, SetLoggerError};

/// Installs a logger that writes to desktop stderr, the browser console or Android logcat.
/// Call before starting the UI to select a filter and capture startup records.
/// Returns an error without changing the filter if a logger is already installed.
pub fn init_logging(level: LevelFilter) -> Result<(), SetLoggerError> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        solor_web::init_web_logging(level)
    }
    #[cfg(target_os = "android")]
    {
        solor_android::init_logging(level)
    }
    #[cfg(not(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        log::set_logger(&terminal::Logger)?;
        log::set_max_level(level);
        Ok(())
    }
}

#[cfg(not(any(
    target_os = "android",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
mod terminal {
    use log::{Log, Metadata, Record};
    use std::io::{self, Write};

    pub(super) struct Logger;

    impl Log for Logger {
        fn enabled(&self, metadata: &Metadata<'_>) -> bool {
            metadata.level() <= log::max_level()
        }

        fn log(&self, record: &Record<'_>) {
            if self.enabled(record.metadata()) {
                let _ = writeln!(
                    io::stderr().lock(),
                    "[{}] {}: {}",
                    record.level(),
                    record.target(),
                    record.args()
                );
            }
        }

        fn flush(&self) {
            let _ = io::stderr().flush();
        }
    }
}
