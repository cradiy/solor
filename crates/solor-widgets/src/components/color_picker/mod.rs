//! Interactive [`ColorPicker`] (2D saturation/value canvas + hue spectrum slider),
//! standalone [`AlphaSlider`], and [`ColorPickerTrigger`] swatch button.
pub mod color;
pub mod state;

use std::{cell::RefCell, rc::Rc};

use crate::{Adjustable, Interactive, Pressable};
use anyhow::Result;
pub use color::{
    Hsva, format_hex_color, format_hsl_color, format_hsv_color, format_rgb_color, parse_hex_color,
};
use solor::{
    AbsoluteLength, AnyElement, Checkerboard, ColorStop, Context, Div, Fill, FocusHandle,
    IntoElement, Length, Orientation, Pixels, ReadContext, Render, Rgba, SharedString, Signal,
    StyleRefinement, Styled, checkerboard, div,
    keyboard::{Key, KeyState, NamedKey},
    layout::{Origin, Size},
    linear_gradient, percent,
    pointer::PointerId,
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Corners, Cursor, Property},
    text,
};

pub use state::{ColorPickerEvent, ColorPickerState};

use crate::{
    appearance::{
        ColorPickerSpec, ColorPickerStyle, ColorPickerTriggerState, ColorPickerTriggerStyle,
        FocusRingStyle, UnstyledTheme, WidgetTheme, WidgetThemeRuntime, resolve_widget_theme,
    },
    style::ControlSize,
};

type RgbaCallback = Rc<dyn Fn(Rgba, &mut Context<'_>) -> Result<()>>;
type EventCallback = Rc<dyn Fn(ColorPickerEvent, &mut Context<'_>) -> Result<()>>;
type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type ColorPickerStyleHook = Rc<dyn Fn(&mut ColorPickerStyle, &ReadContext<'_>) -> Result<()>>;
type ColorPickerTriggerStyleHook = Rc<
    dyn Fn(&mut ColorPickerTriggerStyle, ColorPickerTriggerState, &ReadContext<'_>) -> Result<()>,
>;
type ColorPickerDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

#[derive(Clone, Default)]
struct ColorCallbacks {
    on_preview: Option<RgbaCallback>,
    on_commit: Option<RgbaCallback>,
    on_change: Option<RgbaCallback>,
    on_event: Option<EventCallback>,
}

impl ColorCallbacks {
    fn emit(&self, rgba: Rgba, commit: bool, cx: &mut Context<'_>) -> Result<()> {
        if commit {
            if let Some(cb) = &self.on_commit {
                cb(rgba, cx)?;
            }
            if let Some(cb) = &self.on_event {
                cb(ColorPickerEvent::Commit(rgba), cx)?;
            }
        } else {
            if let Some(cb) = &self.on_preview {
                cb(rgba, cx)?;
            }
            if let Some(cb) = &self.on_event {
                cb(ColorPickerEvent::Preview(rgba), cx)?;
            }
        }
        if let Some(cb) = &self.on_change {
            cb(rgba, cx)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
struct TrackRect {
    origin_x: f32,
    origin_y: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug)]
struct TrackDrag {
    pointer_id: PointerId,
    rect: TrackRect,
}

#[derive(Clone, Copy, Debug)]
enum TrackPadding {
    None,
    VerticalHalfBar(f32),
    HorizontalHalfHeight,
}

impl TrackPadding {
    fn resolve(self, rect: TrackRect) -> (f32, f32) {
        match self {
            Self::None => (0.0, 0.0),
            Self::VerticalHalfBar(half_bar) => (0.0, half_bar.min(rect.height * 0.45)),
            Self::HorizontalHalfHeight => {
                ((rect.height * 0.5).min(rect.width * 0.45).max(0.0), 0.0)
            }
        }
    }
}

fn normalized_point(rect: TrackRect, padding: TrackPadding, pos: Origin) -> (f32, f32) {
    let (ix, iy) = padding.resolve(rect);
    let w = (rect.width - 2.0 * ix).max(1.0);
    let h = (rect.height - 2.0 * iy).max(1.0);
    let nx = ((pos.x.get() - (rect.origin_x + ix)) / w).clamp(0.0, 1.0);
    let ny = ((pos.y.get() - (rect.origin_y + iy)) / h).clamp(0.0, 1.0);
    (nx, ny)
}

fn attach_track_pointer(
    node: solor::Div,
    padding: TrackPadding,
    is_disabled: Signal<bool>,
    on_sample: impl Fn(f32, f32, bool, &mut Context<'_>) -> Result<()> + 'static,
) -> solor::Div {
    let drag_state: Rc<RefCell<Option<TrackDrag>>> = Rc::new(RefCell::new(None));
    let on_sample = Rc::new(on_sample);

    node.on_pointer_down({
        let drag_state = Rc::clone(&drag_state);
        let on_sample = Rc::clone(&on_sample);
        move |event, cx| {
            if !event.is_primary_action() || *cx.read(is_disabled)? {
                return Ok(());
            }
            cx.capture_pointer();
            let bounds = event.bounds();
            let rect = TrackRect {
                origin_x: bounds.origin.x.get(),
                origin_y: bounds.origin.y.get(),
                width: bounds.size.width.get(),
                height: bounds.size.height.get(),
            };
            *drag_state.borrow_mut() = Some(TrackDrag {
                pointer_id: event.pointer_id(),
                rect,
            });
            let (nx, ny) = normalized_point(rect, padding, event.sample.position);
            on_sample(nx, ny, false, cx)
        }
    })
    .on_pointer_move({
        let drag_state = Rc::clone(&drag_state);
        let on_sample = Rc::clone(&on_sample);
        move |event, cx| {
            let Some(drag) = *drag_state.borrow() else {
                return Ok(());
            };
            if drag.pointer_id != event.pointer_id() || *cx.read(is_disabled)? {
                return Ok(());
            }
            let (nx, ny) = normalized_point(drag.rect, padding, event.sample.position);
            on_sample(nx, ny, false, cx)
        }
    })
    .on_pointer_up({
        let drag_state = Rc::clone(&drag_state);
        let on_sample = Rc::clone(&on_sample);
        move |event, cx| {
            if !event.is_primary_action() {
                return Ok(());
            }
            let matched = {
                let mut guard = drag_state.borrow_mut();
                match *guard {
                    Some(drag) if drag.pointer_id == event.pointer_id() => {
                        *guard = None;
                        Some(drag.rect)
                    }
                    _ => None,
                }
            };
            if let Some(rect) = matched {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                let (nx, ny) = normalized_point(rect, padding, event.sample.position);
                on_sample(nx, ny, true, cx)?;
            }
            Ok(())
        }
    })
    .on_pointer_cancel({
        let drag_state = Rc::clone(&drag_state);
        move |pointer_id, _| {
            let mut guard = drag_state.borrow_mut();
            if guard.is_some_and(|drag| drag.pointer_id == pointer_id) {
                *guard = None;
            }
            Ok(())
        }
    })
    .on_blur(move |_| {
        *drag_state.borrow_mut() = None;
        Ok(())
    })
}

#[derive(Clone)]
struct ColorPickerResolver {
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_hook: Option<ColorPickerStyleHook>,
}

impl ColorPickerResolver {
    fn spec(&self) -> ColorPickerSpec<'_> {
        ColorPickerSpec {
            variant: self.variant.as_deref(),
            size: self.size,
        }
    }

    fn resolve(
        &self,
        r: &ReadContext<'_>,
        disabled: bool,
        area_h_override: Option<Pixels>,
        hue_w_override: Option<Pixels>,
        marker_override: Option<Pixels>,
    ) -> Result<ColorPickerStyle> {
        let spec = self.spec();
        let mut style = match self.runtime {
            Some(rt) => r
                .read(rt.state_signal())?
                .theme
                .color_picker_style(spec, disabled),
            None => UnstyledTheme.color_picker_style(spec, disabled),
        };
        if let Some(h) = area_h_override {
            style.area_height = h.max(px(48.0));
        }
        if let Some(w) = hue_w_override {
            style.hue_thickness = w.max(px(12.0));
            style.hue_radius = px(style.hue_thickness.get() * 0.5);
        }
        if let Some(m) = marker_override {
            style.marker_size = m.max(px(8.0));
        }
        if let Some(hook) = &self.style_hook {
            hook(&mut style, r)?;
        }
        style.area_height = style.area_height.max(px(48.0));
        style.hue_thickness = style.hue_thickness.max(px(12.0));
        style.marker_size = style.marker_size.max(px(8.0));
        style.alpha_height = style.alpha_height.max(px(12.0));
        Ok(style)
    }
}

#[derive(Clone)]
struct ColorPickerTriggerResolver {
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_hook: Option<ColorPickerTriggerStyleHook>,
}

impl ColorPickerTriggerResolver {
    fn resolve(
        &self,
        r: &ReadContext<'_>,
        state: ColorPickerTriggerState,
    ) -> Result<ColorPickerTriggerStyle> {
        let spec = ColorPickerSpec {
            variant: self.variant.as_deref(),
            size: self.size,
        };
        let mut style = match self.runtime {
            Some(rt) => r
                .read(rt.state_signal())?
                .theme
                .color_picker_trigger_style(spec, state),
            None => UnstyledTheme.color_picker_trigger_style(spec, state),
        };
        if let Some(hook) = &self.style_hook {
            hook(&mut style, state, r)?;
        }
        Ok(style)
    }
}

fn spectrum_stops() -> [ColorStop; 7] {
    [
        ColorStop::new(0.0, rgb(0xff0000)),
        ColorStop::new(1.0 / 6.0, rgb(0xffff00)),
        ColorStop::new(2.0 / 6.0, rgb(0x00ff00)),
        ColorStop::new(3.0 / 6.0, rgb(0x00ffff)),
        ColorStop::new(4.0 / 6.0, rgb(0x0000ff)),
        ColorStop::new(5.0 / 6.0, rgb(0xff00ff)),
        ColorStop::new(1.0, rgb(0xff0000)),
    ]
}

fn sv_hue_gradient(pure_hue: Rgba) -> Fill {
    linear_gradient(
        90.0,
        [
            ColorStop::new(0.0, rgb(0xffffff)),
            ColorStop::new(1.0, pure_hue),
        ],
    )
    .map(Fill::Gradient)
    .unwrap_or(Fill::Solid(pure_hue))
}

fn sv_black_gradient() -> Fill {
    linear_gradient(
        180.0,
        [
            ColorStop::new(0.0, Rgba::new(0, 0, 0, 0)),
            ColorStop::new(1.0, Rgba::new(0, 0, 0, 255)),
        ],
    )
    .map(Fill::Gradient)
    .unwrap_or_else(|_| Fill::Solid(Rgba::new(0, 0, 0, 0)))
}

fn checkerboard_fill(color: Rgba, cell_px: f32) -> Fill {
    checkerboard(color, px(cell_px))
        .map(Fill::from)
        .unwrap_or_else(|_| Fill::Solid(color))
}

#[derive(Clone)]
struct PickerTrackCtx {
    state: ColorPickerState,
    chrome: Signal<ColorPickerStyle>,
    is_disabled: Signal<bool>,
    callbacks: ColorCallbacks,
}

fn render_sv_area(
    track: PickerTrackCtx,
    horizontal_hue: bool,
    sv_label: Property<SharedString>,
    cx: &mut Context<'_>,
) -> AnyElement {
    let PickerTrackCtx {
        state,
        chrome,
        is_disabled,
        callbacks,
    } = track;
    let focus = FocusHandle::new();
    let hsva_sig = state.hsva_signal();
    let focus_visible = cx.signal(false);
    let ring_vis = cx
        .derived(move |r| {
            let disabled = *r.read(is_disabled)?;
            let fv = *r.read(focus_visible)?;
            if !disabled && fv {
                Ok(r.read(chrome)?.focus_ring)
            } else {
                Ok(FocusRingStyle::NONE)
            }
        })
        .expect("color picker area focus ring");

    let sv_sig = cx
        .derived(move |r| {
            let h = *r.read(hsva_sig)?;
            Ok((h.h, h.s, h.v))
        })
        .expect("color picker sv tuple");
    let sv_pct_sig = cx
        .derived(move |r| {
            let (_, s, v) = *r.read(sv_sig)?;
            Ok(((s * 100.0).round() as u8, (v * 100.0).round() as u8))
        })
        .expect("color picker sv percentages");
    let value_label = cx
        .derived(move |r| {
            let (s, v) = *r.read(sv_pct_sig)?;
            Ok(SharedString::from(format!("{s}%, {v}%")))
        })
        .expect("color picker sv value text");

    let sv_box = if horizontal_hue {
        div().w_full().min_w(px(80.0)).flex_shrink(0.0)
    } else {
        div().flex_1().min_w(px(80.0))
    };

    let sv_canvas = sv_box
        .h(Property::from_signal(chrome, |c| {
            Length::from(c.area_height)
        }))
        .rounded(Property::from_signal(chrome, |c| {
            AbsoluteLength::from(c.area_radius)
        }))
        .outline_style(Property::from_signal(ring_vis, |v| v.style))
        .outline_width(Property::from_signal(ring_vis, |v| {
            AbsoluteLength::from(v.width)
        }))
        .outline_offset(Property::from_signal(ring_vis, |v| {
            AbsoluteLength::from(v.offset)
        }))
        .outline_color(Property::from_signal(ring_vis, |v| v.color))
        .cursor(Property::from_signal(is_disabled, |&d| {
            if d {
                Cursor::NotAllowed
            } else {
                Cursor::Crosshair
            }
        }))
        .role(Role::Slider)
        .label(sv_label)
        .value(Property::from_signal(value_label, Clone::clone))
        .disabled(is_disabled)
        .tab_stop(Property::from_signal(is_disabled, |&d| !d))
        .track_focus(focus)
        .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
        .on_key_down({
            let callbacks = callbacks.clone();
            move |event, cx| {
                if event.state != KeyState::Down || *cx.read(is_disabled)? {
                    return Ok(());
                }
                let step = if event.modifiers.shift { 0.1 } else { 0.01 };
                let delta = if event.key == Key::ArrowLeft
                    || event.key == Key::Named(NamedKey::ArrowLeft)
                {
                    Some((-step, 0.0))
                } else if event.key == Key::ArrowRight
                    || event.key == Key::Named(NamedKey::ArrowRight)
                {
                    Some((step, 0.0))
                } else if event.key == Key::ArrowUp || event.key == Key::Named(NamedKey::ArrowUp) {
                    Some((0.0, step))
                } else if event.key == Key::ArrowDown
                    || event.key == Key::Named(NamedKey::ArrowDown)
                {
                    Some((0.0, -step))
                } else {
                    None
                };
                if let Some((ds, dv)) = delta {
                    let cur = state.hsva(cx)?;
                    if let Some(rgba) = state.update_sv(cur.s + ds, cur.v + dv, true, cx)? {
                        callbacks.emit(rgba, true, cx)?;
                    }
                    cx.prevent_default();
                }
                Ok(())
            }
        })
        .paint(move |paint_cx| {
            let c = paint_cx.read(chrome)?.clone();
            let (hue, sat, val) = *paint_cx.read(sv_sig)?;
            let w = paint_cx.size.width.get();
            let h = paint_cx.size.height.get();
            if w <= 0.0 || h <= 0.0 {
                return Ok(());
            }

            let box_size = Size {
                width: px(w),
                height: px(h),
            };
            let zero = Origin {
                x: px(0.0),
                y: px(0.0),
            };
            let radii = Corners::all(c.area_radius);
            let hsva = Hsva::new(hue, sat, val, 1.0);

            paint_cx.fill_rounded_rect(
                zero,
                box_size,
                radii,
                sv_hue_gradient(hsva.pure_hue_rgba()),
            )?;
            paint_cx.fill_rounded_rect(zero, box_size, radii, sv_black_gradient())?;

            // Marker circle with dark outer contrast ring, white inner ring, and opaque sample center.
            let mx = px((sat.clamp(0.0, 1.0) * w).clamp(0.0, w));
            let my = px(((1.0_f32 - val.clamp(0.0, 1.0)) * h).clamp(0.0, h));
            let center = Origin { x: mx, y: my };
            let r = c.marker_size.get() * 0.5;
            if r > 0.0 {
                paint_cx.fill_circle(center, px(r + 1.0), Fill::Solid(Rgba::new(0, 0, 0, 150)))?;
                paint_cx.fill_circle(center, px(r), Fill::Solid(c.marker_color))?;
                let inner_r = r - 2.2;
                if inner_r > 0.0 {
                    paint_cx.fill_circle(center, px(inner_r), Fill::Solid(hsva.to_rgba()))?;
                }
            }
            Ok(())
        });

    attach_track_pointer(
        sv_canvas,
        TrackPadding::None,
        is_disabled,
        move |nx, ny, commit, cx| {
            if let Some(rgba) = state.update_sv(nx, 1.0 - ny, commit, cx)? {
                callbacks.emit(rgba, commit, cx)?;
            }
            Ok(())
        },
    )
    .into_element()
}

fn render_hue_track(
    track: PickerTrackCtx,
    horizontal: bool,
    hue_label: Property<SharedString>,
    cx: &mut Context<'_>,
) -> AnyElement {
    let PickerTrackCtx {
        state,
        chrome,
        is_disabled,
        callbacks,
    } = track;
    let focus = FocusHandle::new();
    let hsva_sig = state.hsva_signal();
    let hue_sig = cx
        .derived(move |r| Ok(r.read(hsva_sig)?.h))
        .expect("color picker hue");
    let focus_visible = cx.signal(false);
    let ring_vis = cx
        .derived(move |r| {
            let disabled = *r.read(is_disabled)?;
            let fv = *r.read(focus_visible)?;
            if !disabled && fv {
                Ok(r.read(chrome)?.focus_ring)
            } else {
                Ok(FocusRingStyle::NONE)
            }
        })
        .expect("color picker hue focus ring");

    let hue_deg = Property::from_signal(hue_sig, |&h| f64::from((h * 360.0).round()));
    let adjustable = Adjustable::new(hue_deg, {
        let callbacks = callbacks.clone();
        move |next_deg, cx| {
            if *cx.read(is_disabled)? {
                return Ok(());
            }
            let target_h = (next_deg as f32 / 360.0).clamp(0.0, 1.0);
            if let Some(rgba) = state.update_hue(target_h, true, cx)? {
                callbacks.emit(rgba, true, cx)?;
            }
            Ok(())
        }
    })
    .range(0.0, 360.0)
    .step(1.0)
    .large_step(10.0)
    .orientation(if horizontal {
        Orientation::Horizontal
    } else {
        Orientation::Vertical
    });

    let mut hue_el = div()
        .flex_shrink(0.0)
        .rounded(Property::from_signal(chrome, |c| {
            AbsoluteLength::from(c.hue_radius)
        }))
        .outline_style(Property::from_signal(ring_vis, |v| v.style))
        .outline_width(Property::from_signal(ring_vis, |v| {
            AbsoluteLength::from(v.width)
        }))
        .outline_offset(Property::from_signal(ring_vis, |v| {
            AbsoluteLength::from(v.offset)
        }))
        .outline_color(Property::from_signal(ring_vis, |v| v.color))
        .cursor(Property::from_signal(is_disabled, move |&d| {
            if d {
                Cursor::NotAllowed
            } else if horizontal {
                Cursor::EwResize
            } else {
                Cursor::NsResize
            }
        }))
        .role(Role::Slider)
        .label(hue_label)
        .disabled(is_disabled)
        .tab_stop(Property::from_signal(is_disabled, |&d| !d))
        .track_focus(focus)
        .adjustable(adjustable)
        .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
        .on_key_down({
            let callbacks = callbacks.clone();
            move |event, cx| {
                if event.state != KeyState::Down || *cx.read(is_disabled)? {
                    return Ok(());
                }
                let degrees = if event.modifiers.shift { 10.0 } else { 1.0 };
                let delta = if event.key == Key::ArrowLeft
                    || event.key == Key::Named(NamedKey::ArrowLeft)
                    || event.key == Key::ArrowUp
                    || event.key == Key::Named(NamedKey::ArrowUp)
                {
                    Some(-degrees / 360.0)
                } else if event.key == Key::ArrowRight
                    || event.key == Key::Named(NamedKey::ArrowRight)
                    || event.key == Key::ArrowDown
                    || event.key == Key::Named(NamedKey::ArrowDown)
                {
                    Some(degrees / 360.0)
                } else {
                    None
                };
                if let Some(d) = delta {
                    let cur = state.hsva(cx)?.h;
                    if let Some(rgba) = state.update_hue(cur + d, true, cx)? {
                        callbacks.emit(rgba, true, cx)?;
                    }
                    cx.prevent_default();
                }
                Ok(())
            }
        })
        .paint(move |paint_cx| {
            let c = paint_cx.read(chrome)?.clone();
            let hue = paint_cx.read(hue_sig)?.clamp(0.0, 1.0);
            let w = paint_cx.size.width.get();
            let h = paint_cx.size.height.get();
            if w <= 0.0 || h <= 0.0 {
                return Ok(());
            }

            let angle = if horizontal { 90.0 } else { 180.0 };
            let grad = linear_gradient(angle, spectrum_stops())
                .map(Fill::Gradient)
                .unwrap_or_else(|_| Fill::Solid(rgb(0xff0000)));
            let track_size = Size {
                width: px(w),
                height: px(h),
            };
            let zero = Origin {
                x: px(0.0),
                y: px(0.0),
            };
            paint_cx.fill_rounded_rect(zero, track_size, Corners::all(c.hue_radius), grad)?;

            if horizontal {
                let r = (h * 0.5).min(w * 0.45).max(0.0);
                let cx_pt = px((r + hue * (w - 2.0 * r).max(0.0)).clamp(r, w - r));
                let center = Origin {
                    x: cx_pt,
                    y: px(h * 0.5),
                };
                if r > 0.0 {
                    paint_cx.fill_circle(
                        center,
                        px(r + 1.0),
                        Fill::Solid(Rgba::new(0, 0, 0, 140)),
                    )?;
                    paint_cx.fill_circle(center, px(r), Fill::Solid(c.marker_color))?;
                    let inner_r = r - 2.5;
                    if inner_r > 0.0 {
                        paint_cx.fill_circle(
                            center,
                            px(inner_r),
                            Fill::Solid(Hsva::new(hue, 1.0, 1.0, 1.0).to_rgba()),
                        )?;
                    }
                }
            } else {
                let bar_h = 5.0_f32.min(h * 0.9);
                let y = hue * (h - bar_h).max(0.0);
                paint_cx.fill_rounded_rect(
                    Origin {
                        x: px(-1.0),
                        y: px(y - 1.0),
                    },
                    Size {
                        width: px(w + 2.0),
                        height: px(bar_h + 2.0),
                    },
                    Corners::all(px(3.0)),
                    Fill::Solid(Rgba::new(0, 0, 0, 145)),
                )?;
                paint_cx.fill_rounded_rect(
                    Origin {
                        x: px(0.0),
                        y: px(y),
                    },
                    Size {
                        width: px(w),
                        height: px(bar_h),
                    },
                    Corners::all(px(2.5)),
                    Fill::Solid(c.marker_color),
                )?;
            }
            Ok(())
        });

    if horizontal {
        hue_el = hue_el.w_full().h(Property::from_signal(chrome, |c| {
            Length::from(c.hue_thickness)
        }));
    } else {
        hue_el = hue_el
            .w(Property::from_signal(chrome, |c| {
                Length::from(c.hue_thickness)
            }))
            .h(Property::from_signal(chrome, |c| {
                Length::from(c.area_height)
            }));
    }

    let padding = if horizontal {
        TrackPadding::HorizontalHalfHeight
    } else {
        TrackPadding::VerticalHalfBar(2.5)
    };
    attach_track_pointer(hue_el, padding, is_disabled, move |nx, ny, commit, cx| {
        let hue = if horizontal { nx } else { ny };
        if let Some(rgba) = state.update_hue(hue, commit, cx)? {
            callbacks.emit(rgba, commit, cx)?;
        }
        Ok(())
    })
    .into_element()
}

/// Interactive color picker combining a 2D saturation/value canvas with a hue spectrum track
/// and optional inline alpha slider.
pub struct ColorPicker {
    state: ColorPickerState,
    horizontal_hue: bool,
    show_alpha: bool,
    area_height: Option<Pixels>,
    hue_thickness: Option<Pixels>,
    marker_size: Option<Pixels>,
    sv_label: Property<SharedString>,
    hue_label: Property<SharedString>,
    disabled: Property<bool>,
    callbacks: ColorCallbacks,
    size: ControlSize,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ColorPickerStyleHook>,
    decorator: Option<ColorPickerDecorator>,
}

impl ColorPicker {
    /// Creates a [`ColorPicker`] bound to shared [`ColorPickerState`].
    pub fn new(state: ColorPickerState) -> Self {
        Self {
            state,
            horizontal_hue: false,
            show_alpha: false,
            area_height: None,
            hue_thickness: None,
            marker_size: None,
            sv_label: Property::from(SharedString::from("Saturation and brightness")),
            hue_label: Property::from(SharedString::from("Hue")),
            disabled: Property::from(false),
            callbacks: ColorCallbacks::default(),
            size: ControlSize::Md,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Places the hue track horizontally beneath the saturation/value field when `true`.
    pub fn horizontal_hue(mut self, horizontal: bool) -> Self {
        self.horizontal_hue = horizontal;
        self
    }

    /// Shows an integrated [`AlphaSlider`] synced to the same [`ColorPickerState`].
    pub fn show_alpha(mut self, show: bool) -> Self {
        self.show_alpha = show;
        self
    }

    /// Overrides the saturation/value canvas height (defaults to recipe / [`ControlSize`]).
    pub fn area_height(mut self, height: Pixels) -> Self {
        self.area_height = Some(height.max(px(48.0)));
        self
    }

    /// Overrides the hue track thickness (width when vertical, height when horizontal).
    pub fn hue_thickness(mut self, thickness: Pixels) -> Self {
        self.hue_thickness = Some(thickness.max(px(12.0)));
        self
    }

    /// Overrides the saturation/value marker circle diameter.
    pub fn marker_size(mut self, size: Pixels) -> Self {
        self.marker_size = Some(size.max(px(8.0)));
        self
    }

    /// Sets the semantic label on the 2D saturation/value canvas.
    pub fn sv_accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.sv_label = label.into();
        self
    }

    /// Sets the semantic label on the hue slider track.
    pub fn hue_accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.hue_label = label.into();
        self
    }

    /// Controls whether pointer and keyboard adjustments are ignored.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Registers a live preview callback fired during pointer dragging.
    pub fn on_preview(
        mut self,
        handler: impl Fn(Rgba, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_preview = Some(Rc::new(handler));
        self
    }

    /// Registers a commit callback fired on pointer release or keyboard adjustment.
    pub fn on_commit(
        mut self,
        handler: impl Fn(Rgba, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_commit = Some(Rc::new(handler));
        self
    }

    /// Registers a convenience callback fired for both preview and commit color updates.
    pub fn on_change(
        mut self,
        handler: impl Fn(Rgba, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_change = Some(Rc::new(handler));
        self
    }

    /// Registers a unified [`ColorPickerEvent`] callback (`Preview` / `Commit`).
    pub fn on_event(
        mut self,
        handler: impl Fn(ColorPickerEvent, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_event = Some(Rc::new(handler));
        self
    }

    /// Applies a [`ControlSize`] density preset (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"` or `"plain"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ColorPickerStyle`] before rendering.
    pub fn style_with(mut self, f: impl Fn(&mut ColorPickerStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`ColorPickerStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ColorPickerStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for ColorPicker {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for ColorPicker {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);

        let resolver = ColorPickerResolver {
            runtime,
            variant: self.variant.clone(),
            size: self.size,
            style_hook: self.style_hook,
        };

        let disabled_prop = self.disabled.clone();
        let is_disabled = cx
            .derived(move |r| Ok(r.read_prop(&disabled_prop)?))
            .expect("color picker disabled");

        let area_h = self.area_height;
        let hue_w = self.hue_thickness;
        let marker_s = self.marker_size;
        let chrome = cx
            .derived({
                let resolver = resolver.clone();
                move |r| resolver.resolve(r, *r.read(is_disabled)?, area_h, hue_w, marker_s)
            })
            .expect("color picker chrome");

        let track_ctx = PickerTrackCtx {
            state: self.state,
            chrome,
            is_disabled,
            callbacks: self.callbacks.clone(),
        };
        let sv = render_sv_area(track_ctx.clone(), self.horizontal_hue, self.sv_label, cx);
        let hue = render_hue_track(track_ctx, self.horizontal_hue, self.hue_label, cx);

        let sv_and_hue = if self.horizontal_hue {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(Property::from_signal(chrome, |c| {
                    AbsoluteLength::from(c.gap)
                }))
                .child(sv)
                .child(hue)
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_stretch()
                .gap(Property::from_signal(chrome, |c| {
                    AbsoluteLength::from(c.gap)
                }))
                .child(sv)
                .child(hue)
        };

        let inline_alpha = self.show_alpha.then(|| {
            let mut alpha = AlphaSlider::new(self.state)
                .disabled(Property::from_signal(is_disabled, |&d| d))
                .size(self.size);
            if let Some(rt) = explicit_theme {
                alpha = alpha.theme(rt);
            }
            if let Some(variant) = &self.variant {
                alpha = alpha.variant(variant.clone());
            }
            if let Some(cb) = &self.callbacks.on_preview {
                let cb = Rc::clone(cb);
                alpha = alpha.on_preview(move |rgba, cx| cb(rgba, cx));
            }
            if let Some(cb) = &self.callbacks.on_commit {
                let cb = Rc::clone(cb);
                alpha = alpha.on_commit(move |rgba, cx| cb(rgba, cx));
            }
            if let Some(cb) = &self.callbacks.on_change {
                let cb = Rc::clone(cb);
                alpha = alpha.on_change(move |rgba, cx| cb(rgba, cx));
            }
            if let Some(cb) = &self.callbacks.on_event {
                let cb = Rc::clone(cb);
                alpha = alpha.on_event(move |ev, cx| cb(ev, cx));
            }
            alpha
        });

        let mut root = div()
            .flex()
            .flex_col()
            .bind_base_style(chrome, true, |c, s| {
                s.w(c.width)
                    .p(c.padding)
                    .gap(c.gap)
                    .rounded(c.radius)
                    .border(c.border_width)
                    .border_style(if c.border_width.get() > 0.0 {
                        c.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(c.border_color)
                    .bg(Background::Fixed(c.bg.clone()))
                    .opacity(c.opacity)
            })
            .child(sv_and_hue)
            .when_some(inline_alpha, |d, slider| d.child(slider));

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().into_element());
        }
        root.into_element()
    }
}

/// Standalone horizontal opacity slider with checkerboard backdrop bound to [`ColorPickerState`].
pub struct AlphaSlider {
    state: ColorPickerState,
    disabled: Property<bool>,
    accessible_label: Property<SharedString>,
    callbacks: ColorCallbacks,
    size: ControlSize,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ColorPickerStyleHook>,
    decorator: Option<ColorPickerDecorator>,
}

impl AlphaSlider {
    /// Creates an [`AlphaSlider`] synchronized with `state`.
    pub fn new(state: ColorPickerState) -> Self {
        Self {
            state,
            disabled: Property::from(false),
            accessible_label: Property::from(SharedString::from("Alpha")),
            callbacks: ColorCallbacks::default(),
            size: ControlSize::Md,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Disables pointer and keyboard alpha adjustment.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets the semantic slider label (defaults to `"Alpha"`).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Registers a live preview callback fired during pointer dragging.
    pub fn on_preview(
        mut self,
        handler: impl Fn(Rgba, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_preview = Some(Rc::new(handler));
        self
    }

    /// Registers a commit callback fired on pointer release or keyboard adjustment.
    pub fn on_commit(
        mut self,
        handler: impl Fn(Rgba, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_commit = Some(Rc::new(handler));
        self
    }

    /// Registers a convenience callback fired for both preview and commit updates.
    pub fn on_change(
        mut self,
        handler: impl Fn(Rgba, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_change = Some(Rc::new(handler));
        self
    }

    /// Registers a unified [`ColorPickerEvent`] callback (`Preview` / `Commit`).
    pub fn on_event(
        mut self,
        handler: impl Fn(ColorPickerEvent, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.callbacks.on_event = Some(Rc::new(handler));
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ColorPickerStyle`] before rendering.
    pub fn style_with(mut self, f: impl Fn(&mut ColorPickerStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`ColorPickerStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ColorPickerStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built track [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for AlphaSlider {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for AlphaSlider {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);

        let resolver = ColorPickerResolver {
            runtime,
            variant: self.variant,
            size: self.size,
            style_hook: self.style_hook,
        };

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived(move |r| Ok(r.read_prop(&disabled_prop)?))
            .expect("alpha slider disabled");

        let chrome = cx
            .derived({
                let resolver = resolver.clone();
                move |r| resolver.resolve(r, *r.read(is_disabled)?, None, None, None)
            })
            .expect("alpha slider chrome");

        let focus_visible = cx.signal(false);
        let ring_vis = cx
            .derived(move |r| {
                let disabled = *r.read(is_disabled)?;
                let fv = *r.read(focus_visible)?;
                if !disabled && fv {
                    Ok(r.read(chrome)?.focus_ring)
                } else {
                    Ok(FocusRingStyle::NONE)
                }
            })
            .expect("alpha slider focus ring");

        let state = self.state;
        let hsva_sig = state.hsva_signal();
        let alpha_sig = cx
            .derived(move |r| {
                let h = *r.read(hsva_sig)?;
                Ok((Hsva { a: 1.0, ..h }.to_rgba(), h.a))
            })
            .expect("alpha slider color");
        let focus = FocusHandle::new();
        let callbacks = self.callbacks;

        let alpha_pct = Property::from_signal(alpha_sig, |(_, a)| f64::from((*a * 100.0).round()));
        let adjustable = Adjustable::new(alpha_pct, {
            let callbacks = callbacks.clone();
            move |next_pct, cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                let next_a = (next_pct as f32 / 100.0).clamp(0.0, 1.0);
                if let Some(rgba) = state.update_alpha(next_a, true, cx)? {
                    callbacks.emit(rgba, true, cx)?;
                }
                Ok(())
            }
        })
        .range(0.0, 100.0)
        .step(1.0)
        .large_step(10.0)
        .orientation(Orientation::Horizontal);

        let track = div()
            .bind_base_style(chrome, true, |c, s| {
                let w = match c.alpha_width {
                    Length::Auto => percent(100.0),
                    other => other,
                };
                s.w(w)
                    .h(c.alpha_height)
                    .rounded(c.alpha_radius)
                    .opacity(c.opacity)
            })
            .outline_style(Property::from_signal(ring_vis, |v| v.style))
            .outline_width(Property::from_signal(ring_vis, |v| {
                AbsoluteLength::from(v.width)
            }))
            .outline_offset(Property::from_signal(ring_vis, |v| {
                AbsoluteLength::from(v.offset)
            }))
            .outline_color(Property::from_signal(ring_vis, |v| v.color))
            .cursor(Property::from_signal(is_disabled, |&d| {
                if d {
                    Cursor::NotAllowed
                } else {
                    Cursor::EwResize
                }
            }))
            .role(Role::Slider)
            .label(self.accessible_label)
            .disabled(is_disabled)
            .tab_stop(Property::from_signal(is_disabled, |&d| !d))
            .track_focus(focus)
            .adjustable(adjustable)
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_key_down({
                let callbacks = callbacks.clone();
                move |event, cx| {
                    if event.state != KeyState::Down || *cx.read(is_disabled)? {
                        return Ok(());
                    }
                    let step = if event.modifiers.shift { 0.1 } else { 0.01 };
                    let delta = if event.key == Key::ArrowLeft
                        || event.key == Key::Named(NamedKey::ArrowLeft)
                        || event.key == Key::ArrowDown
                        || event.key == Key::Named(NamedKey::ArrowDown)
                    {
                        Some(-step)
                    } else if event.key == Key::ArrowRight
                        || event.key == Key::Named(NamedKey::ArrowRight)
                        || event.key == Key::ArrowUp
                        || event.key == Key::Named(NamedKey::ArrowUp)
                    {
                        Some(step)
                    } else {
                        None
                    };
                    if let Some(d) = delta {
                        let cur = state.hsva(cx)?.a;
                        if let Some(rgba) = state.update_alpha(cur + d, true, cx)? {
                            callbacks.emit(rgba, true, cx)?;
                        }
                        cx.prevent_default();
                    }
                    Ok(())
                }
            })
            .paint(move |paint_cx| {
                let c = paint_cx.read(chrome)?.clone();
                let (opaque, alpha) = *paint_cx.read(alpha_sig)?;
                let alpha = alpha.clamp(0.0, 1.0);
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }

                let track_size = Size {
                    width: px(w),
                    height: px(h),
                };
                let zero = Origin {
                    x: px(0.0),
                    y: px(0.0),
                };
                let radii = Corners::all(c.alpha_radius);
                let transparent = Rgba::new(opaque.red, opaque.green, opaque.blue, 0);

                paint_cx.fill_rounded_rect(
                    zero,
                    track_size,
                    radii,
                    checkerboard_fill(c.checker_color, 6.0),
                )?;

                let alpha_grad = linear_gradient(
                    90.0,
                    [
                        ColorStop::new(0.0, transparent),
                        ColorStop::new(1.0, opaque),
                    ],
                )
                .map(Fill::Gradient)
                .unwrap_or(Fill::Solid(opaque));
                paint_cx.fill_rounded_rect(zero, track_size, radii, alpha_grad)?;

                let thumb_r = (h * 0.5).min(w * 0.45).max(0.0);
                let thumb_x =
                    px((thumb_r + alpha * (w - 2.0 * thumb_r).max(0.0))
                        .clamp(thumb_r, w - thumb_r));
                let center = Origin {
                    x: thumb_x,
                    y: px(h * 0.5),
                };
                if thumb_r > 0.0 {
                    paint_cx.fill_circle(
                        center,
                        px(thumb_r + 1.0),
                        Fill::Solid(Rgba::new(0, 0, 0, 145)),
                    )?;
                    paint_cx.fill_circle(center, px(thumb_r), Fill::Solid(c.marker_color))?;
                    let thumb_color = Rgba::new(
                        opaque.red,
                        opaque.green,
                        opaque.blue,
                        (alpha * 255.0).round() as u8,
                    );
                    let inner_r = thumb_r - 2.5;
                    if inner_r > 0.0 {
                        paint_cx.fill_circle(center, px(inner_r), Fill::Solid(thumb_color))?;
                    }
                }
                Ok(())
            });

        let mut root = attach_track_pointer(
            track,
            TrackPadding::HorizontalHalfHeight,
            is_disabled,
            move |nx, _, commit, cx| {
                if let Some(rgba) = state.update_alpha(nx, commit, cx)? {
                    callbacks.emit(rgba, commit, cx)?;
                }
                Ok(())
            },
        );
        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().into_element());
        }
        root.into_element()
    }
}

/// Color swatch trigger button intended for standalone actions or wrapping inside [`super::Popover`].
pub struct ColorPickerTrigger {
    value: Property<Rgba>,
    show_value: bool,
    label: Option<AnyElement>,
    active: Property<bool>,
    disabled: Property<bool>,
    on_press: Option<VoidCallback>,
    accessible_label: Option<Property<SharedString>>,
    size: ControlSize,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<ColorPickerTriggerStyleHook>,
    decorator: Option<ColorPickerDecorator>,
}

impl ColorPickerTrigger {
    /// Creates a swatch trigger bound to a static or reactive `Rgba` color property.
    pub fn new(value: impl Into<Property<Rgba>>) -> Self {
        Self {
            value: value.into(),
            show_value: false,
            label: None,
            active: Property::from(false),
            disabled: Property::from(false),
            on_press: None,
            accessible_label: None,
            size: ControlSize::Md,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Creates a swatch trigger bound reactively to [`ColorPickerState`].
    pub fn from_state(state: ColorPickerState) -> Self {
        Self::new(Property::from_signal(state.hsva_signal(), |hsva| {
            hsva.to_rgba()
        }))
    }

    /// Shows the formatted `#RRGGBB` / `#RRGGBBAA` hex label beside the swatch when `true`.
    pub fn show_value(mut self, show: bool) -> Self {
        self.show_value = show;
        self
    }

    /// Displays a custom label element beside the color swatch.
    pub fn label(mut self, label: impl IntoElement + 'static) -> Self {
        self.label = Some(label.into_element());
        self
    }

    /// Marks the trigger visually active (for example when a [`super::Popover`] is open).
    pub fn active(mut self, active: impl Into<Property<bool>>) -> Self {
        self.active = active.into();
        self
    }

    /// Disables hover and press interaction.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Registers a press callback (making the trigger act as an interactive `Role::Button`).
    pub fn on_press(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }

    /// Overrides the semantic label exposed for accessibility.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Applies a [`ControlSize`] density preset (`Sm` `28px`, `Md` `36px`, or `Lg` `44px`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ColorPickerTriggerStyle`] before rendering.
    pub fn style_with(
        mut self,
        f: impl Fn(&mut ColorPickerTriggerStyle, ColorPickerTriggerState) + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`ColorPickerTriggerStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(
            &mut ColorPickerTriggerStyle,
            ColorPickerTriggerState,
            &ReadContext<'_>,
        ) -> Result<()>
        + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for ColorPickerTrigger {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for ColorPickerTrigger {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);

        let resolver = ColorPickerTriggerResolver {
            runtime,
            variant: self.variant,
            size: self.size,
            style_hook: self.style_hook,
        };

        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);

        let value_prop = self.value;
        let current_rgba = cx
            .derived(move |r| Ok(r.read_prop(&value_prop)?))
            .expect("color picker trigger rgba");
        let hex_sig = cx
            .derived(move |r| Ok(format_hex_color(*r.read(current_rgba)?)))
            .expect("color picker trigger hex");

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived(move |r| Ok(r.read_prop(&disabled_prop)?))
            .expect("color picker trigger disabled");

        let active_prop = self.active;
        let is_active = cx
            .derived(move |r| Ok(r.read_prop(&active_prop)?))
            .expect("color picker trigger active");

        let visual = cx
            .derived({
                let resolver = resolver.clone();
                move |r| {
                    let disabled = *r.read(is_disabled)?;
                    let state = ColorPickerTriggerState {
                        hovered: !disabled && *r.read(hovered)?,
                        pressed: !disabled && *r.read(pressed)?,
                        focused: !disabled && *r.read(focus_visible)?,
                        active: *r.read(is_active)?,
                        disabled,
                    };
                    resolver.resolve(r, state)
                }
            })
            .expect("color picker trigger visual");

        let label_el: Option<AnyElement> = if let Some(custom) = self.label {
            Some(custom)
        } else if self.show_value {
            Some(
                text(Property::from_signal(hex_sig, Clone::clone))
                    .whitespace_nowrap()
                    .text_color(Property::from_signal(visual, |v| v.fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.font_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.font_weight))
                    .into_element(),
            )
        } else {
            None
        };

        let has_label = label_el.is_some();

        let swatch = div()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| {
                Length::from(v.swatch_size)
            }))
            .h(Property::from_signal(visual, |v| {
                Length::from(v.swatch_size)
            }))
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.swatch_radius)
            }))
            .border(px(1.0))
            .border_style(BorderStyle::Solid)
            .border_color(Property::from_signal(visual, |v| v.swatch_border_color))
            .overflow_hidden()
            .bg(Property::from_signal(visual, |v| {
                let checker: Checkerboard = checkerboard(v.checker_color, px(4.0))
                    .unwrap_or_else(|_| checkerboard(rgb(0x9ca3af), px(4.0)).expect("4px checker"));
                Background::Fixed(Fill::from(checker))
            }))
            .child(
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(current_rgba, |&c| {
                        Background::from(c)
                    })),
            );

        let a11y_label = match self.accessible_label {
            Some(prop) => prop,
            None => Property::from_signal(hex_sig, |hex| {
                SharedString::from(format!("Select color {hex}"))
            }),
        };

        let mut root = div()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_center()
            .bind_base_style(visual, true, move |v, s| {
                let pr = if has_label {
                    v.padding_right
                } else {
                    v.padding_left
                };
                s.h(v.height)
                    .pl(v.padding_left)
                    .pr(pr)
                    .gap(v.gap)
                    .rounded(v.radius)
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        v.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_color(v.border_color)
                    .bg(Background::Fixed(v.bg.clone()))
                    .opacity(v.opacity)
                    .outline_style(v.focus_ring.style)
                    .outline_width(v.focus_ring.width)
                    .outline_offset(v.focus_ring.offset)
                    .outline_color(v.focus_ring.color)
            })
            .label(a11y_label)
            .disabled(is_disabled)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .child(swatch)
            .when_some(label_el, |d, el| d.child(el));

        if let Some(handler) = self.on_press {
            let press = Pressable::new(move |cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                handler(cx)
            })
            .pressed_signal(pressed);

            root = root
                .cursor(Property::from_signal(is_disabled, |&d| {
                    if d {
                        Cursor::NotAllowed
                    } else {
                        Cursor::Pointer
                    }
                }))
                .role(Role::Button)
                .selected(is_active)
                .tab_stop(Property::from_signal(is_disabled, |&d| !d))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .pressable(press);
        }

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().into_element());
        }
        root.into_element()
    }
}
