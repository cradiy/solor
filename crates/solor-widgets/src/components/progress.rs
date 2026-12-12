//! Accessible, theme-aware [`Progress`] indicator widget supporting linear bars,
//! circular rings, determinate progress, and animated indeterminate states.
use std::{
    cell::Cell,
    f32::consts::{FRAC_PI_2, TAU},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    Context, Div, IntoElement, ReadContext, Render, SharedString, Signal, Styled, div,
    layout::{Origin, Size},
    px,
    semantics::Role,
    style::{Corners, Property, StyleRefinement},
    text,
};

use super::shared::circle_points;
use crate::{
    appearance::{
        ProgressSpec, ProgressState, ProgressStyle, WidgetThemeRuntime, resolve_widget_theme,
    },
    style::ControlSize,
};

type ProgressStyleFn = Rc<dyn Fn(&mut ProgressStyle, ProgressState)>;
type ProgressStyleCxFn =
    Rc<dyn Fn(&mut ProgressStyle, ProgressState, &ReadContext<'_>) -> Result<()>>;
type ProgressDecoratorFn =
    Box<dyn FnOnce(Div, Signal<ProgressState>, Signal<ProgressStyle>, &mut Context<'_>) -> Div>;

/// Visual geometry presented by [`Progress`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgressShape {
    /// Horizontal progress bar with an optional trailing percentage label.
    #[default]
    Bar,
    /// Circular progress ring with an optional centered percentage label.
    Ring,
    /// Horizontal wavy progress indicator with a flowing sine-wave active segment.
    Wavy,
    /// Circular wavy progress indicator with a flowing radial sine wave (flattens when paused).
    WavyRing,
}

#[derive(Clone)]
enum ProgressValueSource {
    Fixed(Option<f32>),
    SignalF32(Signal<f32>),
    SignalF64(Signal<f64>),
    SignalOptF32(Signal<Option<f32>>),
    SignalOptF64(Signal<Option<f64>>),
    PropertyF32(Property<f32>),
    PropertyF64(Property<f64>),
}

/// Reactive determinate (`0.0..=1.0`) or indeterminate (`None`) progress source passed to [`Progress::new`].
#[derive(Clone)]
pub struct ProgressValue(ProgressValueSource);

fn normalize_f64(value: f64) -> Option<f32> {
    value.is_finite().then_some((value as f32).clamp(0.0, 1.0))
}

fn normalize_f32(value: f32) -> Option<f32> {
    value.is_finite().then_some(value.clamp(0.0, 1.0))
}

impl ProgressValue {
    fn read(&self, r: &ReadContext<'_>) -> Result<Option<f32>> {
        Ok(match &self.0 {
            ProgressValueSource::Fixed(v) => *v,
            ProgressValueSource::SignalF32(sig) => normalize_f32(*r.read(*sig)?),
            ProgressValueSource::SignalF64(sig) => normalize_f64(*r.read(*sig)?),
            ProgressValueSource::SignalOptF32(sig) => r.read(*sig)?.and_then(normalize_f32),
            ProgressValueSource::SignalOptF64(sig) => r.read(*sig)?.and_then(normalize_f64),
            ProgressValueSource::PropertyF32(prop) => normalize_f32(r.read_prop(prop)?),
            ProgressValueSource::PropertyF64(prop) => normalize_f64(r.read_prop(prop)?),
        })
    }

    fn always_has_numeric(&self) -> bool {
        match &self.0 {
            ProgressValueSource::Fixed(v) => v.is_some(),
            ProgressValueSource::SignalF32(_)
            | ProgressValueSource::SignalF64(_)
            | ProgressValueSource::PropertyF32(_)
            | ProgressValueSource::PropertyF64(_) => true,
            ProgressValueSource::SignalOptF32(_) | ProgressValueSource::SignalOptF64(_) => false,
        }
    }
}

/// Conversions into a reactive [`ProgressValue`] accepted by [`Progress::new`].
pub trait IntoProgressValue {
    /// Converts `self` into a normalized progress source (`0.0..=1.0` or indeterminate `None`).
    fn into_progress_value(self) -> ProgressValue;
}

impl IntoProgressValue for ProgressValue {
    fn into_progress_value(self) -> ProgressValue {
        self
    }
}

impl IntoProgressValue for f32 {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(normalize_f32(self)))
    }
}

impl IntoProgressValue for f64 {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(normalize_f64(self)))
    }
}

impl IntoProgressValue for Option<f32> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(self.and_then(normalize_f32)))
    }
}

impl IntoProgressValue for Option<f64> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::Fixed(self.and_then(normalize_f64)))
    }
}

impl IntoProgressValue for Signal<f32> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalF32(self))
    }
}

impl IntoProgressValue for Signal<f64> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalF64(self))
    }
}

impl IntoProgressValue for Signal<Option<f32>> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalOptF32(self))
    }
}

impl IntoProgressValue for Signal<Option<f64>> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::SignalOptF64(self))
    }
}

impl IntoProgressValue for Property<f32> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::PropertyF32(self))
    }
}

impl IntoProgressValue for Property<f64> {
    fn into_progress_value(self) -> ProgressValue {
        ProgressValue(ProgressValueSource::PropertyF64(self))
    }
}

/// Non-interactive determinate or indeterminate progress bar/ring indicator.
pub struct Progress {
    value: ProgressValue,
    shape: ProgressShape,
    show_value: bool,
    animated: Property<bool>,
    accessible_label: Option<Property<SharedString>>,
    variant: Option<String>,
    size: ControlSize,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<ProgressStyleFn>,
    style_cx_override: Option<ProgressStyleCxFn>,
    decorator: Option<ProgressDecoratorFn>,
}

impl Progress {
    /// Creates a progress indicator displaying `value` (`0.0..=1.0`, or `None` / non-finite for indeterminate).
    pub fn new(value: impl IntoProgressValue) -> Self {
        Self {
            value: value.into_progress_value(),
            shape: ProgressShape::Bar,
            show_value: false,
            animated: true.into(),
            accessible_label: None,
            variant: None,
            size: ControlSize::Md,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
        }
    }

    /// Chooses linear [`ProgressShape::Bar`], [`ProgressShape::Wavy`], circular
    /// [`ProgressShape::Ring`], or [`ProgressShape::WavyRing`] rendering.
    pub fn shape(mut self, shape: ProgressShape) -> Self {
        self.shape = shape;
        self
    }

    /// Controls whether a percentage label (`"42%"`) is rendered while determinate.
    pub fn show_value(mut self, show: bool) -> Self {
        self.show_value = show;
        self
    }

    /// Controls whether indeterminate or wavy progress animates continuously (`true` by default).
    ///
    /// For [`ProgressShape::Wavy`] and [`ProgressShape::WavyRing`], setting this to `false`
    /// flattens the wave into a straight track and stops requesting animation frames.
    pub fn animated(mut self, animated: impl Into<Property<bool>>) -> Self {
        self.animated = animated.into();
        self
    }

    /// Sets the accessible label exposed on the [`Role::ProgressBar`] node.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Alias for [`Self::accessible_label`] setting the assistive label.
    pub fn label(self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label(label)
    }

    /// Selects a named variant (such as `"success"`, `"warning"`, or `"error"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ProgressStyle`] based on live [`ProgressState`].
    pub fn style_with(mut self, f: impl Fn(&mut ProgressStyle, ProgressState) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`ProgressStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut ProgressStyle, ProgressState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the progress indicator's root [`Div`].
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, Signal<ProgressState>, Signal<ProgressStyle>, &mut Context<'_>) -> Div
        + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Progress {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Progress {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let has_numeric = self.value.always_has_numeric();
        let value = self.value;
        let normalized = cx
            .derived(move |r| value.read(r))
            .expect("progress normalized signal");
        let is_indeterminate = cx
            .derived(move |r| Ok(r.read(normalized)?.is_none()))
            .expect("progress indeterminate signal");
        let state_sig = cx
            .derived(move |r| {
                Ok(ProgressState {
                    indeterminate: *r.read(is_indeterminate)?,
                })
            })
            .expect("progress state signal");
        let show_value = self.show_value;
        let show_pct = cx
            .derived(move |r| Ok(show_value && r.read(normalized)?.is_some()))
            .expect("progress show_pct signal");
        let pct_text = cx
            .derived(move |r| match *r.read(normalized)? {
                Some(v) => Ok(SharedString::from(format!(
                    "{}%",
                    (v * 100.0).round() as u32
                ))),
                None => Ok(SharedString::from_static("")),
            })
            .expect("progress pct_text signal");

        let shape = self.shape;
        let animated = self.animated;
        let variant = self.variant;
        let size = self.size;
        let custom_style = self.style_override;
        let custom_style_cx = self.style_cx_override;

        let visual = cx
            .derived(move |r| {
                let st = *r.read(state_sig)?;
                let spec = ProgressSpec {
                    variant: variant.as_deref(),
                    size,
                    shape,
                };
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.progress_style(spec, st),
                    None => ProgressStyle::unstyled(spec, st),
                };
                if let Some(f) = &custom_style {
                    f(&mut resolved, st);
                }
                if let Some(f) = &custom_style_cx {
                    f(&mut resolved, st, r)?;
                }
                Ok(resolved)
            })
            .expect("progress derived visual signal");

        let animate_indeterminate = cx
            .derived(move |r| {
                let is_animated = r.read_prop(&animated)?;
                let reduced = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.reduced_motion,
                    None => false,
                };
                Ok(is_animated && !reduced)
            })
            .expect("progress animate indeterminate signal");

        let phase = cx.signal(0.25_f32);
        let phase_active = cx
            .derived(move |r| {
                let indeterminate = *r.read(is_indeterminate)?;
                let wavy_moving = matches!(shape, ProgressShape::Wavy | ProgressShape::WavyRing)
                    && r.read(normalized)?.is_some_and(|v| v > 0.0 && v < 1.0);
                Ok((indeterminate || wavy_moving) && *r.read(animate_indeterminate)?)
            })
            .expect("progress phase_active signal");
        let anim_start = Rc::new(Cell::new(None::<Duration>));

        let graphic = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .bind_base_style(visual, true, |v, s| {
                s.w(v.graphic_width).h(v.graphic_height)
            })
            .paint(move |paint_cx| {
                let v = paint_cx.read(visual)?.clone();
                let current_val = *paint_cx.read(normalized)?;
                let anim_on = *paint_cx.read(animate_indeterminate)?;
                let cur_phase = if anim_on {
                    *paint_cx.read(phase)?
                } else {
                    0.25
                };
                let w = paint_cx.size.width.get();
                let h = paint_cx.size.height.get();
                if w <= 0.0 || h <= 0.0 {
                    return Ok(());
                }
                let raw_thickness = v.thickness.get().max(2.0);
                let raw_track_radius = v.track_radius.get().max(0.0);

                match shape {
                    ProgressShape::Bar => {
                        let thickness = raw_thickness.min(h).min(w);
                        if thickness <= 0.0 {
                            return Ok(());
                        }
                        let y = (h - thickness) * 0.5;
                        let radius = raw_track_radius.min(thickness * 0.5);
                        paint_cx.fill_rounded_rect(
                            Origin {
                                x: px(0.0),
                                y: px(y),
                            },
                            Size {
                                width: px(w),
                                height: px(thickness),
                            },
                            Corners::all(px(radius)),
                            v.track_fill,
                        )?;

                        let (start_frac, end_frac) = match current_val {
                            Some(val) => (0.0, val),
                            None => {
                                let center = (1.0 - (cur_phase * TAU).cos()) * 0.5;
                                (center * 0.68, center * 0.68 + 0.32)
                            }
                        };
                        if end_frac > start_frac {
                            let fill_w = (w * (end_frac - start_frac)).max(0.0);
                            if fill_w > 0.0 {
                                paint_cx.fill_rounded_rect(
                                    Origin {
                                        x: px(w * start_frac),
                                        y: px(y),
                                    },
                                    Size {
                                        width: px(fill_w),
                                        height: px(thickness),
                                    },
                                    Corners::all(px(radius.min(fill_w * 0.5))),
                                    v.fill_fill,
                                )?;
                            }
                        }
                    }
                    ProgressShape::Wavy => {
                        let stroke = raw_thickness.min(h * 0.45).max(2.0);
                        let cap_r = stroke * 0.5;
                        let center_y = h * 0.5;
                        let amp = ((h - stroke) * 0.42).clamp(2.0, 4.0);
                        let wavelength = 28.0_f32;
                        let gap = 6.0_f32;

                        let (start_frac, end_frac) = match current_val {
                            Some(val) => (0.0, val),
                            None => {
                                let center = (1.0 - (cur_phase * TAU).cos()) * 0.5;
                                (center * 0.65, center * 0.65 + 0.35)
                            }
                        };

                        let active_start = (w * start_frac + cap_r).min(w - cap_r);
                        let active_end = (w * end_frac - cap_r).max(0.0);

                        let wave_flowing =
                            anim_on && current_val.is_none_or(|val| val > 0.0 && val < 1.0);
                        if active_end > active_start + 1.0 {
                            if wave_flowing {
                                let span = active_end - active_start;
                                let steps = (span / 3.0).ceil().max(4.0) as usize;
                                let pts: Vec<Origin> = (0..=steps)
                                    .map(|i| {
                                        let t = i as f32 / steps as f32;
                                        let x = active_start + span * t;
                                        let edge = ((active_end - x) / 6.0).clamp(0.0, 1.0);
                                        let y = center_y
                                            + amp
                                                * edge
                                                * ((x / wavelength - cur_phase) * TAU).sin();
                                        Origin { x: px(x), y: px(y) }
                                    })
                                    .collect();
                                if let Some(&first) = pts.first() {
                                    paint_cx.fill_circle(first, px(cap_r), v.fill_color)?;
                                }
                                if let Some(&last) = pts.last() {
                                    paint_cx.fill_circle(last, px(cap_r), v.fill_color)?;
                                }
                                paint_cx.stroke_polyline(pts, px(stroke), v.fill_color)?;
                            } else {
                                let bar_x = w * start_frac;
                                let bar_w = (w * end_frac - bar_x).max(0.0);
                                if bar_w > 0.0 {
                                    paint_cx.fill_rounded_rect(
                                        Origin {
                                            x: px(bar_x),
                                            y: px(center_y - stroke * 0.5),
                                        },
                                        Size {
                                            width: px(bar_w),
                                            height: px(stroke),
                                        },
                                        Corners::all(px(cap_r.min(bar_w * 0.5))),
                                        v.fill_fill,
                                    )?;
                                }
                            }
                        }

                        let inactive_start = if end_frac > 0.0 {
                            (w * end_frac + gap).clamp(0.0, w)
                        } else {
                            0.0
                        };
                        let inactive_w = (w - inactive_start).max(0.0);
                        if inactive_w > 0.0 {
                            let y = center_y - stroke * 0.5;
                            let r = raw_track_radius.min(cap_r).min(inactive_w * 0.5);
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(inactive_start),
                                    y: px(y),
                                },
                                Size {
                                    width: px(inactive_w),
                                    height: px(stroke),
                                },
                                Corners::all(px(r)),
                                v.track_fill.clone(),
                            )?;
                            if current_val.is_some() && inactive_w >= stroke * 2.5 {
                                paint_cx.fill_circle(
                                    Origin {
                                        x: px(w - cap_r),
                                        y: px(center_y),
                                    },
                                    px(cap_r),
                                    v.fill_color,
                                )?;
                            }
                        }

                        if current_val.is_none() && start_frac > 0.0 {
                            let lead_w = (w * start_frac - gap).max(0.0);
                            if lead_w > 0.0 {
                                let y = center_y - stroke * 0.5;
                                let r = raw_track_radius.min(cap_r).min(lead_w * 0.5);
                                paint_cx.fill_rounded_rect(
                                    Origin {
                                        x: px(0.0),
                                        y: px(y),
                                    },
                                    Size {
                                        width: px(lead_w),
                                        height: px(stroke),
                                    },
                                    Corners::all(px(r)),
                                    v.track_fill,
                                )?;
                            }
                        }
                    }
                    ProgressShape::Ring | ProgressShape::WavyRing => {
                        let diameter = w.min(h);
                        let stroke = raw_thickness.min(diameter * 0.4).max(1.5);
                        let is_wavy_ring = shape == ProgressShape::WavyRing
                            && anim_on
                            && current_val.is_none_or(|val| val > 0.0 && val < 1.0);
                        let wave_amp = if is_wavy_ring {
                            (diameter * 0.055).clamp(1.6, 2.8)
                        } else {
                            0.0
                        };
                        let ring_radius = (diameter - stroke) * 0.5 - wave_amp;
                        if ring_radius <= 0.0 {
                            return Ok(());
                        }
                        let cx_pt = w * 0.5;
                        let cy_pt = h * 0.5;
                        let cap_r = stroke * 0.5;

                        let full_ring = circle_points(cx_pt, cy_pt, ring_radius, 48);
                        paint_cx.stroke_polygon(full_ring, px(stroke), v.track_color)?;

                        let (start_angle, sweep) = match current_val {
                            Some(val) => (-FRAC_PI_2, val * TAU),
                            None => (
                                cur_phase * TAU - FRAC_PI_2,
                                (0.20 + 0.22 * (1.0 - (cur_phase * TAU).cos()) * 0.5) * TAU,
                            ),
                        };
                        if sweep >= TAU - 1e-3 && !is_wavy_ring {
                            let arc_pts = circle_points(cx_pt, cy_pt, ring_radius, 48);
                            paint_cx.stroke_polygon(arc_pts, px(stroke), v.fill_color)?;
                        } else if sweep > 1e-3 {
                            let sample_count = if is_wavy_ring { 72.0 } else { 48.0 };
                            let steps = ((sweep / TAU) * sample_count).ceil().max(6.0) as usize;
                            let lobes = 8.0_f32;
                            let pts: Vec<Origin> = (0..=steps)
                                .map(|i| {
                                    let t = i as f32 / steps as f32;
                                    let angle = start_angle + sweep * t;
                                    let edge = if is_wavy_ring {
                                        let lead = (t * 8.0).clamp(0.0, 1.0);
                                        let trail = ((1.0 - t) * 8.0).clamp(0.0, 1.0);
                                        lead.min(trail)
                                    } else {
                                        0.0
                                    };
                                    let r = ring_radius
                                        + wave_amp
                                            * edge
                                            * (lobes * angle - cur_phase * TAU * 2.0).sin();
                                    Origin {
                                        x: px(cx_pt + r * angle.cos()),
                                        y: px(cy_pt + r * angle.sin()),
                                    }
                                })
                                .collect();
                            if is_wavy_ring {
                                if let Some(&first) = pts.first() {
                                    paint_cx.fill_circle(first, px(cap_r), v.fill_color)?;
                                }
                                if let Some(&last) = pts.last() {
                                    paint_cx.fill_circle(last, px(cap_r), v.fill_color)?;
                                }
                            }
                            paint_cx.stroke_polyline(pts, px(stroke), v.fill_color)?;
                        }
                    }
                }
                Ok(())
            })
            .on_frame_when(phase_active, move |now, cx| {
                let origin = match anim_start.get() {
                    Some(t) => t,
                    None => {
                        anim_start.set(Some(now));
                        now
                    }
                };
                let elapsed = now.saturating_sub(origin).as_secs_f32();
                cx.set(phase, (elapsed / 1.4).rem_euclid(1.0))
            });

        let label_user_style = self.user_style.clone();
        let pct_label = move || {
            let mut lbl = text(Property::from_signal(pct_text, Clone::clone)).bind_base_style(
                visual,
                true,
                |v, s| {
                    s.text_color(v.label_color)
                        .text_size(v.label_size)
                        .font_weight(v.label_weight)
                },
            );
            lbl.style().refine_text(&label_user_style);
            lbl
        };

        let mut root = match shape {
            ProgressShape::Bar | ProgressShape::Wavy => div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink(0.0)
                .bind_base_style(visual, true, |v, s| s.gap(v.gap).opacity(v.opacity))
                .child(graphic)
                .child_when(show_pct, pct_label),
            ProgressShape::Ring | ProgressShape::WavyRing => div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink(0.0)
                .bind_base_style(visual, false, |v, s| s.opacity(v.opacity))
                .child(graphic.child_when(show_pct, pct_label)),
        }
        .role(Role::ProgressBar)
        .value_range(0.0, 1.0)
        .value(Property::from_signal(pct_text, Clone::clone));

        if has_numeric {
            root = root.numeric_value(Property::from_signal(normalized, |v| {
                f64::from(v.unwrap_or(0.0))
            }));
        }

        if let Some(a11y_label) = self.accessible_label {
            root = root.label(a11y_label);
        }

        if let Some(decorator) = self.decorator {
            root = decorator(root, state_sig, visual, cx);
        }
        root.style().refine(&self.user_style);
        root
    }
}
