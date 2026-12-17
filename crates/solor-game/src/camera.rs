use anyhow::Result;
use solor::{
    Fill, ImageFill, PaintContext, Pixels,
    layout::{Origin, Size},
    px,
    style::ObjectFit,
};

use std::borrow::Cow;

use crate::DrawContext;

/// An axis-aligned world camera. By default one world pixel equals one content pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2D {
    design: Option<Size>,
    center: Option<Origin>,
    zoom: f32,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            design: None,
            center: None,
            zoom: 1.,
        }
    }
}

impl Camera2D {
    /// Fits a fixed world rectangle into the game content, centering any extra space.
    pub const fn fit(width: Pixels, height: Pixels) -> Self {
        Self {
            design: Some(Size { width, height }),
            center: None,
            zoom: 1.,
        }
    }

    /// Places this world point at the center of the viewport.
    pub const fn centered_at(mut self, center: Origin) -> Self {
        self.center = Some(center);
        self
    }

    /// Sets the magnification around the center, keeping the viewport edges fixed.
    pub const fn zoom(mut self, factor: f32) -> Self {
        self.zoom = factor;
        self
    }

    /// Resolves this camera for a game content size. Empty or invalid views have no projection.
    pub fn view(self, content: Size) -> Option<CameraView> {
        let design = self.design.unwrap_or(content);
        let positive = |value: Pixels| value.is_extent() && value > px(0.);
        if ![content.width, content.height, design.width, design.height]
            .into_iter()
            .all(positive)
        {
            return None;
        }
        let fit = (content.width.get() / design.width.get())
            .min(content.height.get() / design.height.get());
        let scale = fit * self.zoom;
        let center = self.center.unwrap_or(Origin {
            x: design.width * 0.5,
            y: design.height * 0.5,
        });
        if !scale.is_finite()
            || scale <= 0.
            || !center.x.get().is_finite()
            || !center.y.get().is_finite()
        {
            return None;
        }
        let size = Size {
            width: (design.width * fit).min(content.width),
            height: (design.height * fit).min(content.height),
        };
        Some(CameraView {
            offset: Origin {
                x: (content.width - size.width) * 0.5,
                y: (content.height - size.height) * 0.5,
            },
            size,
            center,
            scale,
        })
    }
}

/// A camera resolved in content-local logical pixels for a single viewport size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub(crate) offset: Origin,
    pub(crate) size: Size,
    pub(crate) center: Origin,
    pub(crate) scale: f32,
}

/// A world point pinned to a content-local position across camera changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraAnchor {
    world: [f64; 2],
    screen: Origin,
}

impl CameraAnchor {
    /// Moves the pin to the new drag position or pinch midpoint.
    pub const fn moved_to(mut self, screen: Origin) -> Self {
        self.screen = screen;
        self
    }
}

impl CameraView {
    /// Projects a world point, including points outside the visible rectangle.
    pub fn world_to_screen(self, point: Origin) -> Origin {
        Origin {
            x: self.offset.x + self.size.width * 0.5 + (point.x - self.center.x) * self.scale,
            y: self.offset.y + self.size.height * 0.5 + (point.y - self.center.y) * self.scale,
        }
    }

    /// Maps a content-local point into the world. Letterbox bars and the right and
    /// bottom edges lie outside the viewport.
    pub fn screen_to_world(self, point: Origin) -> Option<Origin> {
        let x = point.x - self.offset.x;
        let y = point.y - self.offset.y;
        (x.is_extent() && y.is_extent() && x < self.size.width && y < self.size.height)
            .then(|| self.screen_to_world_unclipped(point))
    }

    /// Extends the inverse projection through letterbox bars and beyond the viewport.
    pub fn screen_to_world_unclipped(self, point: Origin) -> Origin {
        let [x, y] = self.anchor_at(point).world;
        Origin {
            x: px(x as f32),
            y: px(y as f32),
        }
    }

    /// Pins the world point under a cursor or gesture. Captured drags can
    /// continue beyond the viewport, so this also projects outside its edges.
    pub fn anchor_at(self, screen: Origin) -> CameraAnchor {
        let [dx, dy] = self.world_offset(screen);
        CameraAnchor {
            world: [f64::from(self.center.x) + dx, f64::from(self.center.y) + dy],
            screen,
        }
    }

    /// Computes the center that keeps an anchor in place at this view's scale
    /// and size. Reuse the same anchor throughout an animated zoom.
    pub fn center_for(self, anchor: CameraAnchor) -> Origin {
        let [dx, dy] = self.world_offset(anchor.screen);
        Origin {
            x: px((anchor.world[0] - dx) as f32),
            y: px((anchor.world[1] - dy) as f32),
        }
    }

    fn world_offset(self, screen: Origin) -> [f64; 2] {
        let axis = |p: Pixels, start: Pixels, extent: Pixels| {
            (f64::from(p) - f64::from(start) - f64::from(extent) * 0.5) / f64::from(self.scale)
        };
        [
            axis(screen.x, self.offset.x, self.size.width),
            axis(screen.y, self.offset.y, self.size.height),
        ]
    }

    fn project_size(self, size: Size) -> Size {
        Size {
            width: size.width * self.scale,
            height: size.height * self.scale,
        }
    }
}

impl DrawContext<'_, '_> {
    /// Draws in world coordinates inside this camera's viewport. Skips empty views.
    pub fn with_camera(
        &mut self,
        camera: Camera2D,
        draw: impl FnOnce(&mut WorldDrawContext<'_, '_>) -> Result<()>,
    ) -> Result<()> {
        let Some(view) = camera.view(self.size) else {
            return Ok(());
        };
        self.paint.with_clip(view.offset, view.size, |paint| {
            draw(&mut WorldDrawContext { paint, view })
        })
    }
}

/// Drawing scoped to one camera, with world-space positions and extents.
pub struct WorldDrawContext<'a, 'paint> {
    pub(crate) paint: &'a mut PaintContext<'paint>,
    pub(crate) view: CameraView,
}

impl WorldDrawContext<'_, '_> {
    /// Draws a sprite stretched to a world rectangle.
    pub fn sprite<'a>(
        &mut self,
        origin: Origin,
        size: Size,
        frame: impl Into<Cow<'a, ImageFill>>,
    ) -> Result<()> {
        self.paint.paint_image(
            self.view.world_to_screen(origin),
            self.view.project_size(size),
            frame,
            ObjectFit::Fill,
        )
    }

    /// Fills a world rectangle.
    pub fn fill_rect(&mut self, origin: Origin, size: Size, fill: impl Into<Fill>) -> Result<()> {
        self.paint.fill_rect(
            self.view.world_to_screen(origin),
            self.view.project_size(size),
            fill,
        )
    }

    /// Fills a world circle with a radius that follows camera zoom.
    pub fn fill_circle(
        &mut self,
        center: Origin,
        radius: Pixels,
        fill: impl Into<Fill>,
    ) -> Result<()> {
        self.paint.fill_circle(
            self.view.world_to_screen(center),
            radius * self.view.scale,
            fill,
        )
    }
}
