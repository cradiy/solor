//! Cross-platform types shared by Solor and its lower-level crates.

/// A monotonic clock reading for native and Web targets. Use [`std::time::Duration`] for intervals.
#[allow(
    clippy::disallowed_types,
    reason = "web-time uses the standard clock on native targets"
)]
pub type Instant = web_time::Instant;
