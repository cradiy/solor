use std::rc::Rc;

use solor::{
    Fill, Rgba,
    layout::Edges,
    px, rgb, rgba,
    semantics::Checked,
    style::{BorderStyle, Corners},
};
use solor_effects::{GlassLight, LiquidGlass};
use solor_widgets::{
    ActionButtonSpec, ActionButtonState, ActionButtonStyle, BackdropMotion, BadgeSpec, BadgeStyle,
    ButtonSpec, ButtonState, ButtonStyle, CardSpec, CardState, CardStyle, CheckboxSpec,
    CheckboxState, CheckboxStyle, ControlSize, CounterSpec, CounterStyle, DateReelSpec,
    DateReelStyle, FocusRingStyle, InputSpec, InputState, InputStyle, RadioSpec, RadioState,
    RadioStyle, SlideToConfirmSpec, SlideToConfirmState, SlideToConfirmStyle, SliderSpec,
    SliderState, SliderStyle, SwitchSpec, SwitchState, SwitchStyle, WidgetTheme, color_with_alpha,
};

use crate::{
    LiquidGlassTheme,
    palette::{TRANSPARENT, pill_surface_tint, vibrant_button_accent},
};

impl LiquidGlassTheme {
    pub(crate) fn resolve_button_style(
        &self,
        spec: ButtonSpec<'_>,
        state: ButtonState,
    ) -> ButtonStyle {
        let mut style = self.base.button_style(spec, state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        let icon_only = !spec.has_label && spec.has_icon;
        let (height, pad_x, gap, font_size, icon_size) = match spec.size {
            ControlSize::Sm => (
                px(32.0),
                px(13.0),
                px(6.0),
                px(13.5),
                if icon_only { px(17.0) } else { px(15.0) },
            ),
            ControlSize::Md => (
                px(40.0),
                px(18.0),
                px(8.0),
                px(16.0),
                if icon_only { px(21.0) } else { px(17.5) },
            ),
            ControlSize::Lg => (
                px(48.0),
                px(22.0),
                px(10.0),
                px(17.5),
                if icon_only { px(24.0) } else { px(20.0) },
            ),
        };
        let h_pad = if icon_only {
            px(((height.get() - icon_size.get()) * 0.5).max(0.0))
        } else {
            pad_x
        };
        style.height = height.into();
        style.padding = Edges {
            top: px(0.0),
            right: h_pad,
            bottom: px(0.0),
            left: h_pad,
        };
        style.gap = gap;
        style.label_size = font_size;
        style.label_weight = 400;
        style.icon_size = icon_size;
        style.radius = Corners::all(px(999.0));
        style.transform = Rc::from([]);

        if matches!(spec.variant, Some("ghost" | "text" | "link")) {
            let [idle, hover, pressed] = self.flat_button_colors;
            let (bg, link) = if state.disabled {
                idle
            } else if state.pressed {
                pressed
            } else if state.hovered {
                hover
            } else {
                idle
            };
            let fg = if spec.variant == Some("link") {
                link
            } else {
                p.foreground
            };
            style.backdrop = None;
            style.border_width = px(0.0);
            style.border_style = BorderStyle::None;
            style.border_fill = Fill::Solid(TRANSPARENT);
            style.shadows = Rc::from([]);
            style.bg = Fill::Solid(bg);
            style.label_color = fg;
            style.icon_color = fg;
            return style;
        }

        if state.disabled {
            style.backdrop = None;
            style.border_width = px(0.0);
            style.border_fill = Fill::Solid(TRANSPARENT);
            style.shadows = Rc::from([]);
            style.bg = Fill::Solid(color_with_alpha(p.surface, 0.45));
            return style;
        }

        let pressed_neutral_fg = color_with_alpha(p.foreground, if is_dark { 0.90 } else { 0.56 });
        let (glass, fg) = match spec.variant {
            Some("primary" | "filled") => {
                let tone = vibrant_button_accent(self.accent, is_dark);
                (
                    LiquidGlass::tinted(tone)
                        .pill()
                        .frost(0.48)
                        .bevel(px(15.0))
                        .refraction(px(9.0))
                        .dispersion(0.18)
                        .tint(Rgba::new(
                            tone.red,
                            tone.green,
                            tone.blue,
                            if is_dark { 232 } else { 226 },
                        ))
                        .rim_light(if is_dark { 0.76 } else { 0.82 })
                        .dark(is_dark),
                    rgb(0xffffff),
                )
            }
            Some("destructive") => {
                let tone = if is_dark {
                    rgb(0xff4238)
                } else {
                    rgb(0xff382e)
                };
                (
                    LiquidGlass::tinted(tone)
                        .pill()
                        .frost(0.48)
                        .bevel(px(15.0))
                        .refraction(px(9.0))
                        .dispersion(0.18)
                        .tint(Rgba::new(
                            tone.red,
                            tone.green,
                            tone.blue,
                            if is_dark { 234 } else { 228 },
                        ))
                        .rim_light(if is_dark { 0.76 } else { 0.82 })
                        .dark(is_dark),
                    rgb(0xffffff),
                )
            }
            Some("clear") => (
                LiquidGlass::clear()
                    .pill()
                    .frost(0.0)
                    .bevel(px(14.0))
                    .refraction(px(13.5))
                    .dispersion(0.32)
                    .magnification(0.03)
                    .rim_light(if is_dark { 0.68 } else { 0.64 })
                    .tint(rgba(if is_dark { 0xffffff08 } else { 0xffffff0e }))
                    .dark(is_dark),
                if state.pressed {
                    pressed_neutral_fg
                } else {
                    p.foreground
                },
            ),
            _ => (
                self.pill_surface_glass(),
                if state.pressed {
                    pressed_neutral_fg
                } else {
                    p.foreground
                },
            ),
        };

        let backdrop = self.interactive_backdrop(glass, GlassLight::studio(), 1.0);

        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_fill = Fill::Solid(TRANSPARENT);
        style.focus_ring = FocusRingStyle::NONE;
        style.shadows = Rc::clone(&self.control_shadows);
        style.label_color = fg;
        style.icon_color = fg;
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;
        style.backdrop = Some(backdrop.with_motion(BackdropMotion::jelly()));
        style
    }

    pub(crate) fn resolve_card_style(&self, spec: CardSpec<'_>, state: CardState) -> CardStyle {
        let mut style = self.base.card_style(spec, state);

        if matches!(spec.variant, Some("elevated" | "glass")) {
            let light = GlassLight::studio();
            style.radius = Corners::all(px(24.0));
            style.bg = Fill::Solid(TRANSPARENT);
            style.border_width = px(0.0);
            style.border_style = BorderStyle::None;
            style.border_fill = Fill::Solid(TRANSPARENT);
            style.shadows = Rc::clone(&self.elevation_shadows);
            style.backdrop = Some(self.backdrop(self.card_glass(px(24.0)), light, 1.0));
        } else {
            style.radius = Corners::all(px(16.0));
        }
        style
    }

    pub(crate) fn resolve_checkbox_style(
        &self,
        spec: CheckboxSpec<'_>,
        state: CheckboxState,
    ) -> CheckboxStyle {
        let mut style = self.base.checkbox_style(spec, state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        let (box_size, mark_size, font_size, radius) = match spec.size {
            ControlSize::Sm => (px(18.0), px(11.0), px(12.5), px(5.5)),
            ControlSize::Md => (px(22.0), px(13.0), px(14.0), px(6.5)),
            ControlSize::Lg => (px(28.0), px(16.0), px(15.5), px(8.5)),
        };
        let active = !matches!(state.checked, Checked::Unchecked);
        let well_bg = rgba(if is_dark { 0xffffff1e } else { 0x0f172a1c });
        let accent = if state.invalid { p.error } else { self.accent };

        style.indicator_width = box_size;
        style.indicator_height = box_size;
        style.indicator_radius = radius;
        style.mark_size = mark_size;
        style.label_size = font_size;
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;
        if state.invalid && !state.disabled {
            style.indicator_border_width = px(1.0);
            style.indicator_border_style = BorderStyle::Solid;
            style.indicator_border_color = p.error;
        } else {
            style.indicator_border_width = px(0.0);
            style.indicator_border_style = BorderStyle::None;
            style.indicator_border_color = TRANSPARENT;
        }

        if state.disabled {
            style.cap_backdrop = None;
            style.indicator_bg = Fill::Solid(if active {
                color_with_alpha(accent, 0.45)
            } else {
                well_bg
            });
            style.mark_color = rgba(0xffffffc0);
        } else {
            style.indicator_bg = Fill::Solid(if active { accent } else { well_bg });
            style.mark_color = rgb(0xffffff);
            style.cap_backdrop = Some(self.glass_cap_backdrop(px((radius.get() * 1.20).round())));
        }
        style
    }

    pub(crate) fn resolve_switch_style(
        &self,
        spec: SwitchSpec<'_>,
        state: SwitchState,
    ) -> SwitchStyle {
        let mut style = self.base.switch_style(spec, state);
        let is_dark = self.mode.is_dark();

        let (track_w, track_h, pad_x, pad_y, thumb_w, thumb_h) = match spec.size {
            ControlSize::Sm => (px(50.0), px(22.0), px(2.0), px(2.0), px(29.0), px(18.0)),
            ControlSize::Md => (px(64.0), px(28.0), px(2.0), px(2.0), px(38.0), px(24.0)),
            ControlSize::Lg => (px(82.0), px(36.0), px(3.0), px(3.0), px(48.0), px(30.0)),
        };
        style.track_width = track_w;
        style.track_height = track_h;
        style.track_padding_x = pad_x;
        style.track_padding_y = pad_y;
        style.thumb_width = Some(thumb_w);
        style.thumb_height = Some(thumb_h);

        if !state.disabled {
            if !state.invalid {
                style.track_border_width = px(0.0);
                style.track_border_style = BorderStyle::None;
                style.track_border_color = TRANSPARENT;
            }
            let track_fill = if state.checked {
                if is_dark {
                    rgb(0x30d158)
                } else {
                    rgb(0x34c759)
                }
            } else if is_dark {
                rgba(0xebebf542)
            } else {
                rgba(0x3c3c4348)
            };
            style.track_bg = Fill::Solid(track_fill);

            style.thumb_bg = Fill::Solid(rgb(0xffffff));
            style.thumb_shadows = Rc::clone(&self.control_shadows);
            style.thumb_backdrop = None;
            style.thumb_lens_backdrop = Some(
                self.interactive_backdrop(
                    self.lens_glass(px(11.0), px(4.2)),
                    GlassLight::studio(),
                    1.50,
                )
                .with_scale_xy(1.50, 1.68),
            );
        }
        style
    }

    pub(crate) fn resolve_input_style(&self, spec: InputSpec<'_>, state: InputState) -> InputStyle {
        let mut style = self.base.input_style(spec, state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        style.selection_bg = color_with_alpha(self.accent, if is_dark { 0.32 } else { 0.22 });
        if spec.multiline {
            style.radius = Corners::all(px(14.0));
            style.backdrop = None;
            return style;
        }

        let is_search = spec.variant == Some("search_bar");
        let (height, pad_x) = if is_search {
            (px(42.0), px(16.0))
        } else {
            match spec.size {
                ControlSize::Sm => (px(32.0), px(12.0)),
                ControlSize::Md => (px(40.0), px(16.0)),
                ControlSize::Lg => (px(48.0), px(18.0)),
            }
        };
        let active_focus = !state.disabled && (state.focused || state.focus_visible);
        let invalid = state.invalid || spec.variant == Some("invalid");

        style.height = height.into();
        style.padding = Edges {
            top: px(0.0),
            right: pad_x,
            bottom: px(0.0),
            left: pad_x,
        };
        style.radius = Corners::all(px(999.0));
        style.action_radius = px(999.0);
        style.border_width = px(1.0);
        style.border_style = BorderStyle::Solid;

        style.focus_ring = FocusRingStyle::NONE;
        if state.disabled {
            style.backdrop = None;
            style.bg = Fill::Solid(color_with_alpha(p.surface, 0.45));
            style.shadows = Rc::from([]);
            style.border_fill = Fill::Solid(rgba(if is_dark { 0xffffff18 } else { 0x0f172a14 }));
            return style;
        }

        style.bg = Fill::Solid(TRANSPARENT);
        style.shadows = Rc::clone(&self.control_shadows);
        style.placeholder_color = color_with_alpha(p.foreground, if is_dark { 0.62 } else { 0.56 });
        style.backdrop = Some(self.backdrop(
            self.field_glass(px(999.0), active_focus),
            GlassLight::studio(),
            1.0,
        ));
        if active_focus {
            style.border_fill = Fill::Solid(if invalid {
                p.error
            } else {
                rgba(if is_dark { 0xffffff38 } else { 0xffffff88 })
            });
        } else {
            let border_color = if invalid {
                p.error
            } else if state.hovered {
                rgba(if is_dark { 0xffffff22 } else { 0x0f172a18 })
            } else {
                rgba(if is_dark { 0xffffff12 } else { 0x0f172a0c })
            };
            style.border_fill = Fill::Solid(border_color);
        }
        style
    }

    pub(crate) fn resolve_badge_style(&self, spec: BadgeSpec<'_>) -> BadgeStyle {
        let mut style = self.base.badge_style(spec);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        style.radius = px(999.0);
        style.border_width = px(0.0);
        style.border_style = BorderStyle::None;
        style.border_fill = Fill::Solid(TRANSPARENT);
        style.shadows = Rc::clone(&self.control_shadows);
        style.bg = Fill::Solid(TRANSPARENT);

        let glass = match spec.variant {
            Some("neutral" | "secondary") => {
                style.label_color = p.foreground;
                self.pill_surface_glass()
                    .bevel(px(9.0))
                    .refraction(px(6.0))
                    .dispersion(0.24)
            }
            _ => {
                let tone = match spec.variant {
                    None | Some("primary" | "info") => self.accent,
                    Some("accent") => p.accent,
                    Some("success") => rgb(if is_dark { 0x30d158 } else { 0x34c759 }),
                    Some("warning") => rgb(if is_dark { 0xff9f0a } else { 0xff9500 }),
                    _ => rgb(if is_dark { 0xff453a } else { 0xff3b30 }),
                };
                style.label_color = rgb(0xffffff);
                LiquidGlass::tinted(tone)
                    .pill()
                    .bevel(px(9.0))
                    .refraction(px(6.0))
                    .dispersion(0.24)
                    .rim_light(if is_dark { 0.64 } else { 0.70 })
                    .dark(is_dark)
            }
        };
        style.backdrop = Some(self.backdrop(glass, GlassLight::studio(), 1.0));
        style
    }

    pub(crate) fn resolve_radio_style(&self, spec: RadioSpec<'_>, state: RadioState) -> RadioStyle {
        let mut style = self.base.radio_style(spec, state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        let (indicator_size, dot_size, label_size) = match spec.size {
            ControlSize::Sm => (px(18.0), px(7.0), px(12.5)),
            ControlSize::Md => (px(22.0), px(8.5), px(14.0)),
            ControlSize::Lg => (px(28.0), px(11.0), px(15.5)),
        };
        let well_bg = rgba(if is_dark { 0xffffff1e } else { 0x0f172a1c });
        let accent = if state.invalid { p.error } else { self.accent };

        style.indicator_size = indicator_size;
        style.indicator_radius = px(999.0);
        style.dot_size = dot_size;
        style.label_size = label_size;
        style.feedback.state_opacity = 0.0;
        style.feedback.ripple = None;
        if state.invalid && !state.disabled {
            style.indicator_border_width = px(1.0);
            style.indicator_border_style = BorderStyle::Solid;
            style.indicator_border_color = p.error;
        } else {
            style.indicator_border_width = px(0.0);
            style.indicator_border_style = BorderStyle::None;
            style.indicator_border_color = TRANSPARENT;
        }

        if state.disabled {
            style.cap_backdrop = None;
            style.indicator_bg = Fill::Solid(if state.selected {
                color_with_alpha(accent, 0.45)
            } else {
                well_bg
            });
            style.dot_bg = Fill::Solid(rgba(0xffffffc0));
        } else {
            style.indicator_bg = Fill::Solid(if state.selected { accent } else { well_bg });
            style.dot_bg = Fill::Solid(rgb(0xffffff));
            style.cap_backdrop = Some(self.glass_cap_backdrop(px(999.0)));
        }
        style
    }

    pub(crate) fn resolve_slider_style(
        &self,
        spec: SliderSpec<'_>,
        state: SliderState,
    ) -> SliderStyle {
        let mut style = self.base.slider_style(spec, state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        let (height, track_h, thumb_w, thumb_h) = match spec.size {
            ControlSize::Sm => (px(30.0), px(4.5), px(27.0), px(16.0)),
            ControlSize::Md => (px(36.0), px(6.0), px(35.0), px(21.0)),
            ControlSize::Lg => (px(44.0), px(8.0), px(44.0), px(26.0)),
        };
        style.height = height.into();
        style.track_height = track_h;
        style.track_bg = Fill::Solid(rgba(if is_dark { 0xebebf538 } else { 0x3c3c4338 }));
        style.inset_thumb = true;
        style.thumb_width = thumb_w;
        style.thumb_height = thumb_h;
        style.thumb_radius = px(999.0);
        style.thumb_border_width = px(0.0);
        style.thumb_border_color = TRANSPARENT;

        if !state.disabled {
            style.fill_bg = Fill::Solid(if state.invalid { p.error } else { self.accent });
            style.thumb_bg = Fill::Solid(rgb(0xffffff));
            style.thumb_shadows = Rc::clone(&self.control_shadows);
            style.thumb_backdrop = None;
            style.thumb_lens_backdrop = Some(self.interactive_backdrop(
                self.lens_glass(px(12.0), px(4.8)),
                GlassLight::studio(),
                1.64,
            ));
        }
        style
    }

    pub(crate) fn resolve_action_button_style(
        &self,
        spec: ActionButtonSpec<'_>,
        state: ActionButtonState,
    ) -> ActionButtonStyle {
        let mut style = self.base.action_button_style(spec, state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();

        style.padding_right_merged = px(10.0);
        style.droplet_gap = match spec.size {
            ControlSize::Sm => px(8.0),
            ControlSize::Md => px(10.0),
            ControlSize::Lg => px(12.0),
        };
        style.font_size = match spec.size {
            ControlSize::Sm => px(13.0),
            ControlSize::Md => px(14.0),
            ControlSize::Lg => px(15.0),
        };
        style.icon_size = match spec.size {
            ControlSize::Sm => px(14.0),
            ControlSize::Md => px(16.0),
            ControlSize::Lg => px(18.0),
        };
        style.focus_ring = FocusRingStyle::NONE;
        style.border_width = px(0.0);
        style.border_color = TRANSPARENT;

        if state.disabled {
            style.shadows = Rc::from([]);
            let dis = Fill::Solid(color_with_alpha(p.surface, 0.45));
            style.bg = dis.clone();
            style.droplet_bg = dis.clone();
            style.merged_bg = dis;
            return style;
        }

        let is_primary = matches!(spec.variant, Some("primary" | "tinted" | "filled"));
        let (base_glass, merged_glass, fg) = if is_primary {
            let tone = vibrant_button_accent(self.accent, is_dark);
            let tint = Rgba::new(
                tone.red,
                tone.green,
                tone.blue,
                if is_dark { 220 } else { 216 },
            );
            let rim = if is_dark { 0.72 } else { 0.78 };
            (
                LiquidGlass::tinted(tone)
                    .pill()
                    .frost(0.48)
                    .tint(tint)
                    .dark(is_dark)
                    .rim_light(rim),
                LiquidGlass::regular()
                    .pill()
                    .frost(0.48)
                    .bevel(px(14.0))
                    .refraction(px(7.5))
                    .dispersion(0.20)
                    .rim_light(rim)
                    .saturation(1.36)
                    .dark(is_dark)
                    .tint(tint),
                rgb(0xffffff),
            )
        } else {
            let tint = pill_surface_tint(is_dark);
            let rim = if is_dark { 0.72 } else { 0.78 };
            (
                self.pill_surface_glass(),
                LiquidGlass::regular()
                    .pill()
                    .frost(0.56)
                    .bevel(px(14.0))
                    .refraction(px(7.5))
                    .dispersion(0.22)
                    .rim_light(rim)
                    .saturation(1.28)
                    .dark(is_dark)
                    .tint(tint),
                p.foreground,
            )
        };

        let make_bd = |g: LiquidGlass| self.interactive_backdrop(g, GlassLight::studio(), 1.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.droplet_bg = Fill::Solid(TRANSPARENT);
        style.merged_bg = Fill::Solid(TRANSPARENT);
        style.fg = fg;
        style.shadows = Rc::clone(&self.control_shadows);
        style.pill_backdrop = Some(make_bd(base_glass));
        style.droplet_backdrop = Some(make_bd(base_glass));
        style.merged_backdrop = Some(make_bd(merged_glass));
        style
    }

    pub(crate) fn resolve_slide_to_confirm_style(
        &self,
        spec: SlideToConfirmSpec<'_>,
        state: SlideToConfirmState,
    ) -> SlideToConfirmStyle {
        let mut style = self.base.slide_to_confirm_style(spec, state);
        let p = self.base.neutral_palette();
        let is_dark = self.mode.is_dark();
        let is_neutral = spec.variant == Some("neutral");

        style.min_width = match spec.size {
            ControlSize::Sm => px(240.0),
            ControlSize::Md => px(280.0),
            ControlSize::Lg => px(320.0),
        };
        style.font_size = match spec.size {
            ControlSize::Sm => px(13.0),
            ControlSize::Md => px(14.0),
            ControlSize::Lg => px(15.0),
        };
        style.icon_size = match spec.size {
            ControlSize::Sm => px(16.0),
            ControlSize::Md => px(18.0),
            ControlSize::Lg => px(20.0),
        };
        style.focus_ring = FocusRingStyle::NONE;
        style.track_bg = Fill::Solid(rgba(if is_dark { 0xffffff1a } else { 0x0000000f }));
        style.track_border_width = px(0.0);
        style.track_border_color = TRANSPARENT;
        style.status_color = p.foreground;
        style.label_color = p.foreground_muted;
        style.label_active_color = rgb(0xffffff);
        style.thumb_fg = rgb(0x0f172a);
        style.thumb_traveling_fg = if is_dark {
            rgb(0xffffff)
        } else {
            rgb(0x0f172a)
        };

        if is_neutral {
            style.fill_color = if is_dark {
                rgb(0xffffff)
            } else {
                rgb(0x0f172a)
            };
            style.thumb_success_bg = Fill::Solid(style.fill_color);
            style.thumb_success_fg = if is_dark {
                rgb(0x0f172a)
            } else {
                rgb(0xffffff)
            };
        } else {
            style.fill_color = self.accent;
            style.thumb_success_bg = Fill::Solid(self.accent);
            style.thumb_success_fg = rgb(0xffffff);
        }

        if state.disabled {
            style.thumb_shadows = Rc::from([]);
            return style;
        }

        let resting_glass = self.regular_glass(px(999.0)).tint(if is_dark {
            Rgba::new(255, 255, 255, 210)
        } else {
            Rgba::new(255, 255, 255, 232)
        });
        let lens_glass = LiquidGlass::clear()
            .pill()
            .frost(0.0)
            .bevel(px(14.0))
            .refraction(px(11.0))
            .dispersion(0.45)
            .magnification(0.10)
            .rim_light(if is_dark { 0.88 } else { 0.96 })
            .dark(is_dark)
            .tint(rgba(if is_dark { 0xffffff22 } else { 0xffffff30 }));
        let success_glass = if is_neutral && is_dark {
            self.regular_glass(px(999.0))
                .tint(Rgba::new(255, 255, 255, 238))
        } else if is_neutral {
            LiquidGlass::tinted(rgb(0x14171f))
                .pill()
                .rim_light(0.56)
                .dark(false)
        } else {
            LiquidGlass::tinted(self.accent)
                .pill()
                .rim_light(if is_dark { 0.68 } else { 0.74 })
                .dark(is_dark)
        };

        style.thumb_shadows = Rc::clone(&self.control_shadows);
        style.thumb_resting_backdrop =
            Some(self.interactive_backdrop(resting_glass, GlassLight::studio(), 1.0));
        style.thumb_lens_backdrop =
            Some(self.interactive_backdrop(lens_glass, GlassLight::studio(), 1.0));
        style.thumb_success_backdrop =
            Some(self.interactive_backdrop(success_glass, GlassLight::studio(), 1.0));
        style
    }

    pub(crate) fn resolve_counter_style(&self, spec: CounterSpec<'_>) -> CounterStyle {
        let mut style = self.base.counter_style(spec);
        style.font_size = px(20.0);
        style.font_weight = 600;
        style
    }

    pub(crate) fn resolve_date_reel_style(&self, spec: DateReelSpec<'_>) -> DateReelStyle {
        let mut style = self.base.date_reel_style(spec);
        let is_dark = self.mode.is_dark();

        style.radius = px(18.0);
        style.bg = Fill::Solid(TRANSPARENT);
        style.border_width = px(1.0);
        style.border_color = rgba(if is_dark { 0xffffff20 } else { 0x0f172a12 });
        style.backdrop = Some(self.backdrop(self.tile_glass(px(18.0)), GlassLight::studio(), 1.0));
        style.shadows = Rc::clone(&self.control_shadows);
        style.band_radius = px(12.0);
        style.band_bg = Fill::Solid(rgba(if is_dark { 0xffffff1a } else { 0x0000000d }));
        style.band_border_color = TRANSPARENT;
        style.band_backdrop = None;
        style.focus_ring = FocusRingStyle::NONE;
        style
    }
}
