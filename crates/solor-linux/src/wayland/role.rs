use anyhow::{Context, Result, ensure};
use solor::{
    Pixels,
    layout::Size,
    platform::{FramePacing, PendingContentSize, PlatformWindow, WindowContentSize, WindowOptions},
    px,
    raster::{DeviceSize, RasterScale},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, globals::GlobalList,
    protocol::wl_surface::WlSurface,
};
use wayland_protocols::xdg::dialog::v1::client::{
    xdg_dialog_v1::XdgDialogV1, xdg_wm_dialog_v1::XdgWmDialogV1,
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel, xdg_wm_base::XdgWmBase,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{Event, ZwlrLayerSurfaceV1},
};

use super::{Desktop, decorations::Decorations};
use crate::layer_shell::{
    Anchor, KeyboardInteractivity, Layer, LayerChanges, LayerRules, LayerShellOptions, extent,
    units,
};

use wayland_client::protocol::wl_output::WlOutput;
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_surface_v1::ExtSessionLockSurfaceV1, ext_session_lock_v1::ExtSessionLockV1,
};

type AssignPopup<'a> = Box<dyn FnOnce(&WlSurface) -> Result<Box<dyn std::any::Any>> + 'a>;

pub(super) enum Request<'a> {
    Lock(&'a ExtSessionLockV1, &'a WlOutput),
    Menu(solor::platform::PopupOptions),
    Popup(AssignPopup<'a>),
    Toplevel(WindowOptions<'a>),
    Layer(LayerShellOptions<'a>),
}

pub(super) enum Role {
    Lock {
        surface: ExtSessionLockSurfaceV1,
        raster_scale: u32,
    },
    Menu(std::rc::Rc<super::menu::Menu>),
    Popup {
        _owner: Box<dyn std::any::Any>,
    },
    Toplevel {
        resizable: bool,
        app_id: Option<String>,
        min_size: Option<(i32, i32)>,
        max_size: Option<(i32, i32)>,
        needs_reapply: bool,
        pre_fullscreen_size: Option<Size>,
        fit: Option<Box<ContentFit>>,
        shell: XdgWmBase,
        surface: XdgSurface,
        top: XdgToplevel,
        decorations: Option<Box<Decorations>>,
        dialog: Option<Box<XdgDialogV1>>,
    },
    Layer(ZwlrLayerSurfaceV1, LayerPlacement),
}

pub(super) struct LayerPlacement {
    pub(super) movable: bool,
    layer: Layer,
    pub(super) anchor: Anchor,
    size: (u32, u32),
    pub(super) margin: [i32; 4],
    zone: i32,
    keyboard: KeyboardInteractivity,
}

impl LayerPlacement {
    pub(super) fn update(
        &mut self,
        changes: LayerChanges,
        surface: Option<&ZwlrLayerSurfaceV1>,
    ) -> bool {
        let mut changed = false;
        if let Some(size) = changes.size
            && self.size != size
        {
            self.size = size;
            if let Some(surface) = surface
                && !self.movable
            {
                surface.set_size(size.0, size.1);
            }
            changed = true;
        }
        if let Some(zone) = changes.zone
            && self.zone != zone
        {
            self.zone = zone;
            if let Some(surface) = surface {
                surface.set_exclusive_zone(zone);
            }
            changed = true;
        }
        if let Some(keyboard) = changes.keyboard
            && self.keyboard != keyboard
        {
            self.keyboard = keyboard;
            if let Some(surface) = surface {
                surface.set_keyboard_interactivity(keyboard);
            }
            changed = true;
        }
        changed
    }

    pub(super) fn apply(&self, surface: &ZwlrLayerSurfaceV1, remapping: bool) {
        if remapping && surface.version() >= 2 {
            surface.set_layer(self.layer);
        }
        if self.movable {
            surface.set_anchor(Anchor::all());
            surface.set_size(0, 0);
        } else {
            surface.set_anchor(self.anchor);
            surface.set_size(self.size.0, self.size.1);
            let [top, right, bottom, left] = self.margin;
            surface.set_margin(top, right, bottom, left);
        }
        surface.set_exclusive_zone(self.zone);
        surface.set_keyboard_interactivity(self.keyboard);
    }
}

impl Request<'_> {
    pub(super) fn frame_pacing(&self) -> FramePacing {
        match self {
            Self::Toplevel(options) => options.frame_pacing,
            _ => FramePacing::Vsync,
        }
    }

    pub(super) fn create(
        self,
        globals: &GlobalList,
        qh: &QueueHandle<Desktop>,
        surface: &WlSurface,
        menus: &super::menu::Menus,
        handle: solor::platform::WindowHandle,
    ) -> Result<(Role, Size)> {
        match self {
            Self::Lock(lock, output) => Ok((
                Role::Lock {
                    surface: lock.get_lock_surface(surface, output, qh, surface.id()),
                    raster_scale: 120,
                },
                Size {
                    width: px(1.),
                    height: px(1.),
                },
            )),
            Self::Menu(options) => menus.create(options, globals, qh, surface, handle),
            Self::Popup(assign) => Ok((
                Role::Popup {
                    _owner: assign(surface)?,
                },
                Size {
                    width: px(1.),
                    height: px(1.),
                },
            )),
            Self::Toplevel(options) => {
                ensure!(
                    !options.title.contains('\0'),
                    "window title contains a null byte"
                );
                ensure!(
                    options.app_id.is_none_or(|id| !id.contains('\0')),
                    "application identifier contains a null byte"
                );
                let sizing = ToplevelSizing::new(&options)?;
                let shell: XdgWmBase = globals.bind(qh, 1..=4, ())?;
                let xdg_surface = shell.get_xdg_surface(surface, qh, surface.id());
                let top = xdg_surface.get_toplevel(qh, surface.id());
                sizing.apply(&top);
                let decorations =
                    Decorations::bind(globals, qh, &top, surface.id(), options.native_decorations)?;
                let dialog = if options.modal {
                    globals
                        .bind::<XdgWmDialogV1, _, _>(qh, 1..=1, ())
                        .ok()
                        .map(|manager| {
                            let dialog = manager.get_xdg_dialog(&top, qh, ());
                            manager.destroy();
                            dialog.set_modal();
                            Box::new(dialog)
                        })
                } else {
                    None
                };
                let app_id = options.app_id.map(str::to_owned);
                top.set_title(options.title.into());
                if let Some(app_id) = &app_id {
                    top.set_app_id(app_id.clone());
                }
                Ok((
                    Role::Toplevel {
                        resizable: sizing.resizable,
                        app_id,
                        min_size: sizing.min,
                        max_size: sizing.max,
                        needs_reapply: false,
                        pre_fullscreen_size: None,
                        fit: sizing.fit,
                        shell,
                        surface: xdg_surface,
                        top,
                        decorations: decorations.map(Box::new),
                        dialog,
                    },
                    sizing.initial,
                ))
            }
            Self::Layer(options) => {
                let (width, height) = requested_size(&options)?;
                let margin = options.margin;
                let (top, right, bottom, left) = (
                    units(margin.top)?,
                    units(margin.right)?,
                    units(margin.bottom)?,
                    units(margin.left)?,
                );
                let zone = options.exclusive_zone.units()?;
                ensure!(
                    !options.namespace.contains('\0'),
                    "layer namespace contains a null byte"
                );
                let minimum = if options.keyboard_interactivity == KeyboardInteractivity::OnDemand {
                    4
                } else {
                    1
                };
                let output = options
                    .output
                    .map(|name| super::output::NamedOutput::find(globals, name))
                    .transpose()?;
                let shell: ZwlrLayerShellV1 =
                    globals.bind(qh, minimum..=4, ()).with_context(|| {
                        format!(
                            "layer surface requires zwlr_layer_shell_v1 version {minimum} or later"
                        )
                    })?;
                let layer = shell.get_layer_surface(
                    surface,
                    output.as_ref().map(|output| &output.0),
                    options.layer,
                    options.namespace.into(),
                    qh,
                    surface.id(),
                );
                if shell.version() >= zwlr_layer_shell_v1::REQ_DESTROY_SINCE {
                    shell.destroy();
                }
                let placement = LayerPlacement {
                    movable: options.movable,
                    layer: options.layer,
                    anchor: options.anchor,
                    size: (width, height),
                    margin: [top, right, bottom, left],
                    zone,
                    keyboard: options.keyboard_interactivity,
                };
                // A zero configure dimension lets the client choose its size for that axis.
                let size = Size {
                    width: px(width.max(1) as f32),
                    height: px(height.max(1) as f32),
                };
                Ok((Role::Layer(layer, placement), size))
            }
        }
    }
}

struct ToplevelSizing {
    fit: Option<Box<ContentFit>>,
    resizable: bool,
    initial: Size,
    min: Option<(i32, i32)>,
    max: Option<(i32, i32)>,
}

pub(super) enum ContentPixels {
    Ready(DeviceSize),
    Pending(PendingContentSize),
}

pub(super) struct ContentFit {
    pub(super) content: ContentPixels,
    fallback: Size,
    bounds_fraction: f32,
    min: (i32, i32),
    max: (i32, i32),
    requested: Size,
    bounds: Option<Size>,
    pub(super) pending_bounds: Option<Size>,
    pub(super) managed: bool,
    pub(super) pending_managed: bool,
}

impl ContentFit {
    pub(super) fn configure(&mut self) {
        self.bounds = self.pending_bounds;
        self.managed = self.pending_managed;
    }

    fn fitted(&self, scale: RasterScale) -> Size {
        let ContentPixels::Ready(content) = self.content else {
            return Size {
                width: px(1.),
                height: px(1.),
            };
        };
        let mut bounds = self.bounds.unwrap_or(self.fallback);
        bounds.width = (bounds.width * self.bounds_fraction).min(px(self.max.0 as f32));
        bounds.height = (bounds.height * self.bounds_fraction).min(px(self.max.1 as f32));
        let size = content.fit_within(bounds, scale);
        Size {
            width: px(size.width.get().round().max(self.min.0 as f32)),
            height: px(size.height.get().round().max(self.min.1 as f32)),
        }
    }

    fn renderable_size(&self, scale: RasterScale, fits: impl Fn(Size) -> bool) -> Size {
        let natural = self.fitted(scale);
        if fits(natural) {
            return natural;
        }
        // Search whole logical pixels only when the natural fit exceeds the renderer limit.
        let extent = natural.width.get().max(natural.height.get()) as u32;
        let (mut lo, mut hi) = (0, extent);
        let at = |n| {
            let fraction = n as f32 / extent as f32;
            Size {
                width: px((natural.width.get() * fraction)
                    .round()
                    .max(self.min.0 as f32)),
                height: px((natural.height.get() * fraction)
                    .round()
                    .max(self.min.1 as f32)),
            }
        };
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if fits(at(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        at(lo)
    }
}

impl Role {
    pub(super) fn display_size(
        &mut self,
        allocation: Size,
        scale_120: u32,
        view: &super::WindowView,
    ) -> (Size, bool) {
        let Self::Toplevel {
            top,
            fit: Some(fit),
            ..
        } = self
        else {
            return (allocation, false);
        };
        if matches!(fit.content, ContentPixels::Pending(_)) {
            return (allocation, false);
        }
        let scale = RasterScale(f64::from(scale_120) / 120.);
        let preferred = fit.renderable_size(scale, |size| {
            view.buffer_size(scale_120, size)
                .is_ok_and(|size| size.is_some())
        });
        let changed = fit.requested != preferred;
        if changed {
            let (w, h) = (preferred.width.get() as i32, preferred.height.get() as i32);
            top.set_min_size(w, h);
            top.set_max_size(w, h);
            fit.requested = preferred;
        }
        (if fit.managed { allocation } else { preferred }, changed)
    }

    pub(super) fn mark_unmapped(&mut self) {
        if let Self::Toplevel { needs_reapply, .. } = self {
            *needs_reapply = true;
        }
    }

    /// Re-sends `xdg_toplevel` state cleared by the compositor when unmapping via a null buffer.
    pub(super) fn reapply_toplevel(&mut self, title: &str) {
        let Self::Toplevel {
            app_id,
            min_size,
            max_size,
            needs_reapply,
            fit,
            top,
            decorations,
            dialog,
            ..
        } = self
        else {
            return;
        };
        if !std::mem::take(needs_reapply) {
            return;
        }
        if let Some(fit) = fit
            && fit.requested.width > px(0.)
            && fit.requested.height > px(0.)
        {
            let (w, h) = (
                fit.requested.width.get() as i32,
                fit.requested.height.get() as i32,
            );
            top.set_min_size(w, h);
            top.set_max_size(w, h);
        } else {
            if let Some((width, height)) = *min_size {
                top.set_min_size(width, height);
            }
            if let Some((width, height)) = *max_size {
                top.set_max_size(width, height);
            }
        }
        if let Some(decorations) = decorations {
            decorations.request_mode();
        }
        if let Some(dialog) = dialog {
            dialog.set_modal();
        }
        top.set_title(title.to_owned());
        if let Some(app_id) = app_id {
            top.set_app_id(app_id.clone());
        }
    }
}

impl ToplevelSizing {
    fn new(options: &WindowOptions<'_>) -> Result<Self> {
        let convert = |size: Size, round: fn(f64) -> f64| -> Result<(i32, i32)> {
            let axis = |p: Pixels| {
                let value = round(f64::from(p));
                ensure!(
                    p.is_extent() && value <= f64::from(i32::MAX),
                    "window size outside the Wayland coordinate range"
                );
                Ok(value as i32)
            };
            Ok((axis(size.width)?, axis(size.height)?))
        };
        ensure!(
            options.size.width.get() >= 1.0 && options.size.height.get() >= 1.0,
            "invalid initial window size"
        );
        let (width, height) = convert(options.size, f64::round)?;
        let min = options
            .min_size
            .map(|s| convert(s, f64::ceil))
            .transpose()?;
        let max = options
            .max_size
            .map(|s| convert(s, f64::floor))
            .transpose()?;
        let (min_w, min_h) = min.unwrap_or((1, 1));
        let (max_w, max_h) = max.unwrap_or((i32::MAX, i32::MAX));
        let (min_w, min_h) = (min_w.max(1), min_h.max(1));
        ensure!(
            min_w <= max_w && min_h <= max_h,
            "no whole logical window size fits the requested bounds"
        );
        let mut fit = options.content_pixels.map(|source| {
            Box::new(ContentFit {
                content: match source {
                    WindowContentSize::Known(pixels) => ContentPixels::Ready(pixels),
                    WindowContentSize::Pending(size) => ContentPixels::Pending(size.clone()),
                },
                fallback: options.size,
                bounds_fraction: options.content_bounds_fraction,
                min: (min_w, min_h),
                max: (max_w, max_h),
                requested: Size::default(),
                bounds: None,
                pending_bounds: None,
                managed: false,
                pending_managed: false,
            })
        });
        let (width, height) = if let Some(fit) = &mut fit {
            let initial = fit.fitted(RasterScale::ONE);
            if let ContentPixels::Ready(pixels) = fit.content {
                ensure!(
                    pixels.width > 0 && pixels.height > 0,
                    "empty window content size"
                );
                fit.requested = initial;
            }
            (initial.width.get() as i32, initial.height.get() as i32)
        } else {
            (width.clamp(min_w, max_w), height.clamp(min_h, max_h))
        };
        let fixed = (!matches!(options.content_pixels, Some(WindowContentSize::Pending(_))))
            .then_some((width, height));
        let resizable = options.resizable && fit.is_none();
        Ok(Self {
            fit,
            resizable: resizable && (min_w, min_h) != (max_w, max_h),
            initial: Size {
                width: px(width as f32),
                height: px(height as f32),
            },
            min: if resizable { min } else { fixed },
            max: if resizable { max } else { fixed },
        })
    }

    fn apply(&self, top: &XdgToplevel) {
        if let Some((width, height)) = self.min {
            top.set_min_size(width, height);
        }
        if let Some((width, height)) = self.max {
            top.set_max_size(width, height);
        }
    }
}

fn requested_size(options: &LayerShellOptions<'_>) -> Result<(u32, u32)> {
    ensure!(
        Anchor::all().contains(options.anchor),
        "unknown layer surface anchor"
    );
    let size = (extent(options.width)?, extent(options.height)?);
    LayerRules {
        anchor: options.anchor,
        movable: options.movable,
        version: 4,
    }
    .validate(LayerChanges {
        size: Some(size),
        zone: Some(options.exclusive_zone.units()?),
        keyboard: None,
    })?;
    Ok(size)
}

impl Drop for Role {
    fn drop(&mut self) {
        match self {
            Self::Toplevel {
                decorations,
                dialog,
                top,
                surface,
                shell,
                ..
            } => {
                if let Some(dialog) = dialog.take() {
                    dialog.destroy();
                }
                drop(decorations.take());
                top.destroy();
                surface.destroy();
                shell.destroy();
            }
            Self::Layer(surface, _) => surface.destroy(),
            Self::Lock { surface, .. } => surface.destroy(),
            Self::Menu(_) | Self::Popup { .. } => {}
        }
    }
}

delegate_noop!(Desktop: ignore XdgDialogV1);
delegate_noop!(Desktop: ignore XdgWmDialogV1);
delegate_noop!(Desktop: ignore ZwlrLayerShellV1);

impl Dispatch<ZwlrLayerSurfaceV1, wayland_client::backend::ObjectId> for Desktop {
    fn event(
        desktop: &mut Self,
        surface: &ZwlrLayerSurfaceV1,
        event: Event,
        id: &wayland_client::backend::ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(state) = desktop.windows.get_mut(id) else {
            return;
        };
        match event {
            Event::Configure {
                serial,
                width,
                height,
            } => {
                if !state.mapping.configure() {
                    return;
                }
                surface.ack_configure(serial);
                if let Some(panel) = &mut state.floating {
                    let size = panel.configure(width, height);
                    state.resize(size);
                    return;
                }
                let Role::Layer(_, placement) = &state.role else {
                    return;
                };
                let axis = |configured, requested, current| match (configured, requested) {
                    (0, 0) => current,
                    (0, requested) => px(requested as f32),
                    (configured, _) => px(configured as f32),
                };
                let size = Size {
                    width: axis(width, placement.size.0, state.size.width),
                    height: axis(height, placement.size.1, state.size.height),
                };
                state.resize(size);
            }
            Event::Closed => state.life.close(),
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/layer_shell.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/unit/toplevel.rs"]
mod toplevel_tests;
