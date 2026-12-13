//! Cross-platform Liquid Glass optical showcase across Light/Dark canvas backdrops.
use anyhow::Result;
use solor::{
    Context, Div, Fill, IntoElement, Rgba, SharedString, Signal, Styled, Ui, color_stop, component,
    div,
    layout::Origin,
    linear_gradient,
    pointer::PointerEvent,
    px, rgb, rgba,
    style::{Property, Transform},
    text,
};
use solor_effects::{GlassLight, GlassSpring, LiquidGlass};
use solor_platform::{WindowOptions, run_window};
use std::{rc::Rc, time::Duration};

#[derive(Clone, Copy)]
struct SceneSignals {
    dark: Signal<bool>,
    title_fg: Signal<Rgba>,
    body_fg: Signal<Rgba>,
    hint_fg: Signal<Rgba>,
    bg_text_primary: Signal<Rgba>,
    bg_text_secondary: Signal<Rgba>,
    toggle_label: Signal<SharedString>,
}

impl SceneSignals {
    fn new(cx: &mut Context<'_>) -> Self {
        Self {
            dark: cx.signal(false),
            title_fg: cx.signal(rgb(0x0f172a)),
            body_fg: cx.signal(rgba(0x111827cc)),
            hint_fg: cx.signal(rgba(0x1f2937aa)),
            bg_text_primary: cx.signal(rgba(0x0f172a28)),
            bg_text_secondary: cx.signal(rgba(0x0f172a20)),
            toggle_label: cx.signal("Switch to Dark".into()),
        }
    }

    fn toggle(self, cx: &mut Context<'_>) -> Result<()> {
        let next = !*cx.read(self.dark)?;
        cx.set(self.dark, next)?;
        if next {
            cx.set(self.title_fg, rgb(0xf8fafc))?;
            cx.set(self.body_fg, rgba(0xf8fafcd0))?;
            cx.set(self.hint_fg, rgba(0xe2e8f0a8))?;
            cx.set(self.bg_text_primary, rgba(0xffffff30))?;
            cx.set(self.bg_text_secondary, rgba(0x38bdf83c))?;
            cx.set(self.toggle_label, "Switch to Light".into())?;
        } else {
            cx.set(self.title_fg, rgb(0x0f172a))?;
            cx.set(self.body_fg, rgba(0x111827cc))?;
            cx.set(self.hint_fg, rgba(0x1f2937aa))?;
            cx.set(self.bg_text_primary, rgba(0x0f172a28))?;
            cx.set(self.bg_text_secondary, rgba(0x0f172a20))?;
            cx.set(self.toggle_label, "Switch to Dark".into())?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct InteractiveState {
    hovered: bool,
    pressed: bool,
    pointer_x: f32,
    pointer_y: f32,
    press_x: f32,
    press_y: f32,
    pulse_remaining: f32,
    scale: GlassSpring,
    glow: GlassSpring,
    lean: GlassSpring,
    focus_x: GlassSpring,
    focus_y: GlassSpring,
    last_frame: Option<Duration>,
}

impl Default for InteractiveState {
    fn default() -> Self {
        Self {
            hovered: false,
            pressed: false,
            pointer_x: 0.25,
            pointer_y: 0.2,
            press_x: 0.5,
            press_y: 0.5,
            pulse_remaining: 0.0,
            scale: GlassSpring::settled(1.0),
            glow: GlassSpring::settled(0.0),
            lean: GlassSpring::settled(0.0),
            focus_x: GlassSpring::settled(0.25),
            focus_y: GlassSpring::settled(0.2),
            last_frame: None,
        }
    }
}

fn normalized_point(event: &PointerEvent) -> (f32, f32) {
    let size = event.content_size();
    let pos = event.content_position();
    let nx = (pos.x.get() / size.width.get().max(1.0)).clamp(0.0, 1.0);
    let ny = (pos.y.get() / size.height.get().max(1.0)).clamp(0.0, 1.0);
    (nx, ny)
}

#[derive(Clone, Copy)]
struct SurfaceMotion {
    press_scale: f32,
    hover_scale: f32,
    outer_radius: solor::Pixels,
}

fn interactive_glass_surface(
    cx: &mut Context<'_>,
    glass: impl Fn(bool) -> LiquidGlass + Copy + 'static,
    dark: Signal<bool>,
    motion: SurfaceMotion,
    wrapper: Div,
    content: Div,
) -> Div {
    let animating = cx.signal(false);
    let scale_sig = cx.signal(1.0_f32);
    let light_sig = cx.signal(GlassLight::studio());
    let state = Rc::new(std::cell::RefCell::new(InteractiveState::default()));

    let state_frame = Rc::clone(&state);
    let state_hover = Rc::clone(&state);
    let state_move = Rc::clone(&state);
    let state_down = Rc::clone(&state);
    let state_up = Rc::clone(&state);
    let state_cancel = Rc::clone(&state);

    wrapper
        .rounded(motion.outer_radius)
        .shadow(Property::from_signal(dark, |&is_dark| {
            LiquidGlass::elevation_shadows(is_dark)
        }))
        .cursor_pointer()
        .child(
            div()
                .w_full()
                .h_full()
                .paint(move |cx| {
                    let is_dark = *cx.read(dark)?;
                    let current_light = *cx.read(light_sig)?;
                    let scale = *cx.read(scale_sig)?;
                    glass(is_dark).paint_scaled(cx, current_light, scale)
                })
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .transform(Property::from_signal(scale_sig, |&s| {
                            Rc::from([Transform::Scale(s, s)])
                        }))
                        .child(content),
                ),
        )
        .on_frame_when(animating, move |now, cx| {
            let mut st = state_frame.borrow_mut();
            let dt = st.last_frame.map_or(1.0 / 60.0, |prev| {
                now.saturating_sub(prev).as_secs_f32().clamp(0.001, 0.05)
            });
            st.last_frame = Some(now);

            if st.pulse_remaining > 0.0 {
                st.pulse_remaining = (st.pulse_remaining - dt).max(0.0);
            }
            let target_scale = if st.pressed {
                motion.press_scale
            } else if st.hovered {
                motion.hover_scale
            } else {
                1.0
            };
            let pulse_active = st.pressed && st.pulse_remaining > 0.0;
            let target_glow = if pulse_active { 1.0 } else { 0.0 };
            let target_lean = if st.pressed {
                0.72
            } else if st.hovered {
                0.42
            } else {
                0.0
            };
            let (target_x, target_y) = if st.pressed || st.glow.value > 0.01 {
                (st.press_x, st.press_y)
            } else if st.hovered {
                (st.pointer_x, st.pointer_y)
            } else {
                (0.25, 0.2)
            };

            let glow_omega = if pulse_active { 26.0 } else { 8.5 };
            let mut moving = st.scale.step(target_scale, 16.0, 0.58, dt);
            moving |= st.glow.step(target_glow, glow_omega, 1.0, dt);
            moving |= st.lean.step(target_lean, 14.0, 0.85, dt);
            moving |= st.focus_x.step(target_x, 22.0, 1.0, dt);
            moving |= st.focus_y.step(target_y, 22.0, 1.0, dt);
            moving |= pulse_active;

            cx.set(scale_sig, st.scale.value)?;
            cx.set(
                light_sig,
                GlassLight::at(st.focus_x.value, st.focus_y.value)
                    .cursor_lean(st.lean.value)
                    .press_glow(st.glow.value),
            )?;
            if !moving {
                st.last_frame = None;
                cx.set(animating, false)?;
            }
            Ok(())
        })
        .on_hover(move |inside, cx| {
            let mut st = state_hover.borrow_mut();
            st.hovered = inside;
            if !inside {
                st.pressed = false;
                st.pulse_remaining = 0.0;
            }
            cx.set(animating, true)
        })
        .on_pointer_move(move |e, cx| {
            let (x, y) = normalized_point(e);
            let mut st = state_move.borrow_mut();
            st.pointer_x = x;
            st.pointer_y = y;
            if st.hovered && !st.pressed {
                cx.set(animating, true)?;
            }
            Ok(())
        })
        .on_pointer_down(move |e, cx| {
            if e.is_primary_action() {
                let (x, y) = normalized_point(e);
                let mut st = state_down.borrow_mut();
                st.pressed = true;
                st.press_x = x;
                st.press_y = y;
                st.pointer_x = x;
                st.pointer_y = y;
                st.pulse_remaining = 0.18;
                cx.set(animating, true)?;
            }
            Ok(())
        })
        .on_pointer_up(move |e, cx| {
            if e.is_primary_action() {
                let (x, y) = normalized_point(e);
                let mut st = state_up.borrow_mut();
                st.pressed = false;
                st.pulse_remaining = 0.0;
                st.pointer_x = x;
                st.pointer_y = y;
                cx.set(animating, true)?;
            }
            Ok(())
        })
        .on_pointer_cancel(move |_, cx| {
            let mut st = state_cancel.borrow_mut();
            st.pressed = false;
            st.pulse_remaining = 0.0;
            cx.set(animating, true)
        })
}

fn showcase_card(
    glass: impl Fn(bool) -> LiquidGlass + Copy + 'static,
    signals: SceneSignals,
    title: &'static str,
    subtitle: &'static str,
    caption: &'static str,
    always_light_text: bool,
) -> Div {
    let dark = signals.dark;
    let body = div()
        .w_full()
        .h_full()
        .flex_col()
        .justify_between()
        .p(px(20.0))
        .child(
            div()
                .flex_col()
                .gap(px(8.0))
                .child(if always_light_text {
                    text(title)
                        .text_size(px(20.0))
                        .font_weight(600)
                        .text_color(rgb(0xf8fafc))
                } else {
                    text(title)
                        .text_size(px(20.0))
                        .font_weight(600)
                        .text_color(signals.title_fg)
                })
                .child(if always_light_text {
                    text(subtitle)
                        .text_size(px(13.0))
                        .text_color(rgba(0xf8fafcd8))
                } else {
                    text(subtitle)
                        .text_size(px(13.0))
                        .text_color(signals.body_fg)
                }),
        )
        .child(if always_light_text {
            text(caption)
                .text_size(px(11.5))
                .text_color(rgba(0xe2e8f0b8))
        } else {
            text(caption)
                .text_size(px(11.5))
                .text_color(signals.hint_fg)
        });

    div()
        .flex_1()
        .h(px(210.0))
        .rounded(px(22.0))
        .shadow(Property::from_signal(dark, |&is_dark| {
            LiquidGlass::elevation_shadows(is_dark)
        }))
        .paint(move |cx| {
            let is_dark = *cx.read(dark)?;
            glass(is_dark).paint(cx, GlassLight::studio());
            Ok(())
        })
        .child(body)
}

fn glass_pill_button(
    cx: &mut Context<'_>,
    glass: impl Fn(bool) -> LiquidGlass + Copy + 'static,
    signals: SceneSignals,
    label: &'static str,
    always_light_text: bool,
) -> Div {
    let inner = div()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .px(px(22.0))
        .py(px(10.0))
        .child(if always_light_text {
            text(label)
                .text_size(px(14.0))
                .font_weight(600)
                .text_color(rgb(0xffffff))
        } else {
            text(label)
                .text_size(px(14.0))
                .font_weight(600)
                .text_color(signals.title_fg)
        });

    interactive_glass_surface(
        cx,
        glass,
        signals.dark,
        SurfaceMotion {
            press_scale: 1.055,
            hover_scale: 1.025,
            outer_radius: px(999.0),
        },
        div().h(px(42.0)),
        inner,
    )
}

fn backdrop_scene(signals: SceneSignals) -> impl IntoElement {
    let dark = signals.dark;
    div()
        .absolute()
        .inset(px(0.0))
        .paint(move |cx| {
            let is_dark = *cx.read(dark)?;
            let w = cx.size.width.get();
            let h = cx.size.height.get();
            let grad = if is_dark {
                linear_gradient(
                    135.0,
                    [
                        color_stop(rgb(0x0b1220), 0.0),
                        color_stop(rgb(0x1e1b4b), 0.48),
                        color_stop(rgb(0x0f3d4c), 1.0),
                    ],
                )?
            } else {
                linear_gradient(
                    135.0,
                    [
                        color_stop(rgb(0xffecd2), 0.0),
                        color_stop(rgb(0xfcb69f), 0.45),
                        color_stop(rgb(0x8fd3f4), 1.0),
                    ],
                )?
            };
            cx.fill(cx.size, grad);

            let (orb1, orb2, orb3, stripe) = if is_dark {
                (
                    rgba(0x38bdf882),
                    rgba(0xf472b692),
                    rgba(0xa78bfa7a),
                    rgba(0xffffff22),
                )
            } else {
                (
                    rgba(0xff6b6b92),
                    rgba(0x38bdf892),
                    rgba(0xfacc157e),
                    rgba(0x0f172a1c),
                )
            };

            cx.fill_circle(
                Origin {
                    x: px(w * 0.16),
                    y: px(h * 0.34),
                },
                px(h * 0.30),
                orb1,
            )?;
            cx.fill_circle(
                Origin {
                    x: px(w * 0.80),
                    y: px(h * 0.38),
                },
                px(h * 0.32),
                orb2,
            )?;
            cx.fill_circle(
                Origin {
                    x: px(w * 0.50),
                    y: px(h * 0.78),
                },
                px(h * 0.28),
                orb3,
            )?;

            for i in 0..20 {
                let y = h * 0.06 + i as f32 * 26.0;
                let pts: std::rc::Rc<[Origin]> = [
                    Origin {
                        x: px(-20.0),
                        y: px(y),
                    },
                    Origin {
                        x: px(w + 20.0),
                        y: px(y - 68.0),
                    },
                ]
                .into();
                cx.stroke_polyline(pts, px(3.0), stripe)?;
            }
            Ok(())
        })
        .child(
            div().absolute().left(px(36.0)).top(px(142.0)).child(
                text("OPTICAL REFRACTION · DISPERSION · FRESNEL")
                    .text_size(px(32.0))
                    .font_weight(800)
                    .text_color(signals.bg_text_primary),
            ),
        )
        .child(
            div().absolute().left(px(48.0)).bottom(px(82.0)).child(
                text("SOLOR LIQUID GLASS · CROSS-PLATFORM")
                    .text_size(px(28.0))
                    .font_weight(700)
                    .text_color(signals.bg_text_secondary),
            ),
        )
}

#[solor_platform::main]
fn main() -> Result<()> {
    let scene = component(|cx| {
        let signals = SceneSignals::new(cx);
        let dark = signals.dark;
        let accent: Rgba = rgb(0x0a84ff);
        let top_light = cx.signal(GlassLight::studio());

        div()
            .w_full()
            .h_full()
            .relative()
            .overflow_hidden()
            .child(backdrop_scene(signals))
            .child(
                div()
                    .w_full()
                    .h_full()
                    .flex_col()
                    .justify_between()
                    .p(px(24.0))
                    .gap(px(20.0))
                    .child(
                        div()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(20.0))
                            .py(px(10.0))
                            .rounded(px(999.0))
                            .shadow(Property::from_signal(dark, |&is_dark| {
                                LiquidGlass::elevation_shadows(is_dark)
                            }))
                            .paint(move |cx| {
                                let is_dark = *cx.read(dark)?;
                                let light = *cx.read(top_light)?;
                                LiquidGlass::regular()
                                    .pill()
                                    .dark(is_dark)
                                    .paint(cx, light);
                                Ok(())
                            })
                            .child(
                                text("Liquid Glass · Universal Effect")
                                    .text_size(px(15.0))
                                    .font_weight(600)
                                    .text_color(signals.title_fg),
                            )
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(6.0))
                                    .rounded(px(999.0))
                                    .cursor_pointer()
                                    .bg(Fill::Solid(rgba(0x0a84ffdd)))
                                    .child(
                                        text(signals.toggle_label)
                                            .text_size(px(12.5))
                                            .font_weight(600)
                                            .text_color(rgb(0xffffff)),
                                    )
                                    .on_click(move |cx| signals.toggle(cx)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex_row()
                            .gap(px(18.0))
                            .items_stretch()
                            .child(showcase_card(
                                |is_dark| LiquidGlass::regular().radius(px(22.0)).dark(is_dark),
                                signals,
                                "Regular",
                                "Multi-pass macOS frost + directional specular rim for bars and cards.",
                                "Calm surface · Frosted legibility",
                                false,
                            ))
                            .child(showcase_card(
                                |is_dark| LiquidGlass::clear().radius(px(22.0)).dark(is_dark),
                                signals,
                                "Clear",
                                "Spherical bezel refraction with subtle RGB dispersion and high clarity.",
                                "Calm surface · Optical lens",
                                false,
                            ))
                            .child(showcase_card(
                                move |is_dark| {
                                    LiquidGlass::tinted(accent).radius(px(22.0)).dark(is_dark)
                                },
                                signals,
                                "Tinted",
                                "Accent-infused body that thins gracefully into a crisp specular lip.",
                                "Calm surface · Accent tint",
                                true,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(14.0))
                            .child(glass_pill_button(
                                cx,
                                |is_dark| LiquidGlass::clear().pill().dark(is_dark),
                                signals,
                                "Clear Pill",
                                false,
                            ))
                            .child(glass_pill_button(
                                cx,
                                |is_dark| LiquidGlass::regular().pill().dark(is_dark),
                                signals,
                                "Regular Pill",
                                false,
                            ))
                            .child(glass_pill_button(
                                cx,
                                move |is_dark| LiquidGlass::tinted(accent).pill().dark(is_dark),
                                signals,
                                "Deploy Action",
                                true,
                            )),
                    ),
            )
    });

    run_window(
        WindowOptions::new("Solor · Liquid Glass")
            .size(px(900.0), px(500.0))
            .min_size(px(640.0), px(380.0)),
        Ui::new(),
        scene,
    )
}
