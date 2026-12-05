//! Headless regressions for text, raster damage, and window submission.

use solor::layout;
use solor_render_cpu::{damage, glyph_masks, pixels};

mod disclosure;
mod disclosure_layout;
mod font_fixture;
mod frame;
mod frame_tests;
mod input;
mod lifecycle_tests;
mod pixels_tests;
mod tests;
mod window_content;
mod window_renderer;
mod workload;

#[path = "../window/submission.rs"]
mod submission_tests;
