//! Cross-platform types shared by Solor and its lower-level crates.

mod color;
mod geometry;
mod length;
mod pixels;
mod raster;
mod shared_string;

pub use color::{Rgba, rgb, rgba};
pub use geometry::{CornerCurve, Corners, Edges, Origin, Size};
pub use length::{AbsoluteLength, Length, percent, rem};
pub use pixels::{Pixels, px};
pub use raster::{Clip, DeviceSize, RasterScale};
pub use shared_string::SharedString;

/// A monotonic clock reading for native and Web targets. Use [`std::time::Duration`] for intervals.
#[allow(
    clippy::disallowed_types,
    reason = "web-time uses the standard clock on native targets"
)]
pub type Instant = web_time::Instant;
