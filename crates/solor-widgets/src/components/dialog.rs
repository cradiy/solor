//! Modal dialogs ([`Dialog`]) and confirmation alerts ([`AlertDialog`]) with focus trapping.
use std::{cell::RefCell, rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, IntoElement, Length, Overlay, OverlayPosition,
    ParentElement, Pixels, ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal, Styled,
    Transition, TransitionProperty, component, div, percent,
    platform::WindowInsets,
    provide_context, px,
    semantics::Role,
    style::{
        Background, BorderStyle, Cursor, Display, PointerEvents, Property, StyleRefinement,
        Transform,
    },
    text,
};

use super::{
    Button, ThemedScrollbar,
    shared::{
        EntranceMotion, SpringOverlayMotion, key_context, paint_morphed_surface_chrome, smoothstep,
    },
};
use crate::{
    appearance::{
        DialogSpec, DialogStyle, FocusRingStyle, WidgetThemeRuntime, resolve_widget_theme,
        resolve_window_insets,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type SlotFactory = Rc<dyn Fn() -> AnyElement>;
type ActionCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type DialogStyleFn = Rc<dyn Fn(&mut DialogStyle)>;
type DialogStyleCxFn = Rc<dyn Fn(&mut DialogStyle, &ReadContext<'_>) -> Result<()>>;
type DialogDecoratorFn = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

#[derive(Clone)]
pub(crate) struct DialogDefaultActionRegistry(Rc<RefCell<Vec<DialogFooterButton>>>);

struct DialogFooterButton {
    priority: u8,
    disabled: Property<bool>,
    on_press: ActionCallback,
}

impl DialogDefaultActionRegistry {
    pub(crate) fn new() -> Self {
        Self(Rc::new(RefCell::new(Vec::new())))
    }

    pub(crate) fn register(
        &self,
        priority: u8,
        disabled: Property<bool>,
        on_press: ActionCallback,
    ) {
        self.0.borrow_mut().push(DialogFooterButton {
            priority,
            disabled,
            on_press,
        });
    }

    pub(crate) fn invoke_default(&self, cx: &mut Context<'_>) -> Result<bool> {
        let target = {
            let buttons = self.0.borrow();
            buttons
                .iter()
                .enumerate()
                .max_by_key(|(idx, btn)| (btn.priority, *idx))
                .map(|(_, btn)| (btn.disabled.clone(), Rc::clone(&btn.on_press)))
        };
        let Some((disabled, on_press)) = target else {
            return Ok(false);
        };
        if disabled.read_in(cx)? {
            return Ok(false);
        }
        on_press(cx)?;
        Ok(true)
    }
}
const DEFAULT_BODY_CLIP_INSET: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
struct DialogVisual {
    style: DialogStyle,
    focus_ring: FocusRingStyle,
    animations_enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct CloseButtonVisual {
    size: Pixels,
    radius: Pixels,
    bg: Fill,
    fg: Rgba,
    focus_ring: FocusRingStyle,
}

/// Modal viewport dialog with backdrop scrim, focus trap, focus restoration, and scrollable body.
pub struct Dialog {
    open: Signal<bool>,
    title: Option<Property<SharedString>>,
    description: Option<Property<SharedString>>,
    body: Option<SlotFactory>,
    footer: Option<SlotFactory>,
    on_open_change: Option<OpenChangeCallback>,
    on_close: Option<ActionCallback>,
    on_confirm: Option<ActionCallback>,
    confirm_on_enter: bool,
    close_on_escape: bool,
    close_on_backdrop: bool,
    show_close_button: bool,
    auto_focus_surface: bool,
    role: Role,
    width: Option<Pixels>,
    max_height: Pixels,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    accessible_label: Option<Property<SharedString>>,
    theme: Option<WidgetThemeRuntime>,
    insets: Option<Signal<WindowInsets>>,
    user_style: StyleRefinement,
    style_override: Option<DialogStyleFn>,
    style_cx_override: Option<DialogStyleCxFn>,
    decorator: Option<DialogDecoratorFn>,
    transition_duration: Duration,
}

impl Dialog {
    /// Creates a modal dialog whose open state is driven by `open`.
    pub fn new(open: Signal<bool>) -> Self {
        Self {
            open,
            title: None,
            description: None,
            body: None,
            footer: None,
            on_open_change: None,
            on_close: None,
            on_confirm: None,
            confirm_on_enter: true,
            close_on_escape: true,
            close_on_backdrop: true,
            show_close_button: true,
            auto_focus_surface: true,
            role: Role::Dialog,
            width: None,
            max_height: px(640.0),
            size: None,
            variant: None,
            icons: WidgetIcons::default(),
            accessible_label: None,
            theme: None,
            insets: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    /// Sets the heading text rendered at the top of the dialog.
    pub fn title(mut self, title: impl Into<Property<SharedString>>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets the descriptive subtitle rendered beneath [`Self::title`].
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Supplies a factory building the scrollable main body content each time the dialog opens.
    pub fn body<T: IntoElement>(mut self, content: impl Fn() -> T + 'static) -> Self {
        self.body = Some(Rc::new(move || content().into_element()));
        self
    }

    /// Supplies a factory building the bottom action footer each time the dialog opens.
    pub fn footer<T: IntoElement>(mut self, content: impl Fn() -> T + 'static) -> Self {
        self.footer = Some(Rc::new(move || content().into_element()));
        self
    }

    /// Registers a callback invoked when user dismissal changes the dialog's open state.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when the dialog is dismissed via Escape, backdrop, or close button.
    pub fn on_close(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Registers an explicit confirmation callback invoked when pressing `Enter` while
    /// [`Self::confirm_on_enter`] is enabled, taking precedence over auto-discovered footer buttons.
    pub fn on_confirm(
        mut self,
        handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    /// Controls whether an unhandled `Enter` key press triggers [`Self::on_confirm`] or the
    /// default footer action button (`true` by default; pass `false` to disable explicitly).
    pub fn confirm_on_enter(mut self, confirm: bool) -> Self {
        self.confirm_on_enter = confirm;
        self
    }

    /// Controls whether pressing `Escape` dismisses the dialog (`true` by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Controls whether clicking the modal backdrop scrim dismisses the dialog (`true` by default).
    pub fn close_on_backdrop(mut self, close: bool) -> Self {
        self.close_on_backdrop = close;
        self
    }

    /// Controls whether the top-right dismiss icon button is shown (`true` by default).
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    /// Controls whether opening the dialog automatically focuses the dialog surface (`true` by default).
    pub fn auto_focus_surface(mut self, auto_focus: bool) -> Self {
        self.auto_focus_surface = auto_focus;
        self
    }

    /// Overrides the semantic role (`Role::Dialog` by default, or `Role::AlertDialog`).
    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    /// Sets an explicit width for the centered dialog surface.
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width.max(px(200.0)));
        self
    }

    /// Sets the maximum height of the dialog surface before the body scrolls (`640px` by default).
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = height.max(px(160.0));
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named variant (`"default"`, `"alert"`, or `"wide"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Overrides the [`WindowInsets`] signal used for safe-area and software-keyboard avoidance
    /// instead of reading the nearest ancestor [`crate::provide_window_insets`].
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.insets = Some(insets);
        self
    }

    /// Customizes the resolved [`DialogStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut DialogStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`DialogStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut DialogStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the centered dialog surface [`Div`].
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }

    /// Overrides transition duration.
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides built-in dialog icons (close button glyph).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets an explicit accessible label on the dialog surface (falls back to `title` or `"Dialog"`).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

impl Styled for Dialog {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Dialog {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let insets_sig = resolve_window_insets(cx, self.insets);
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let size = self.size.unwrap_or(ControlSize::Md);
        let width_override = self.width;
        let style_override = self.style_override;
        let style_cx_override = self.style_cx_override;
        let decorator = self.decorator;
        let user_style = Rc::new(self.user_style);

        let open = self.open;
        let on_close = self.on_close;
        let on_confirm = self.on_confirm;
        let confirm_on_enter = self.confirm_on_enter;
        let on_open_change = self.on_open_change;
        let close_dialog: ActionCallback = Rc::new(move |cx| {
            if *cx.read(open)? {
                cx.set(open, false)?;
                if let Some(cb) = &on_close {
                    cb(cx)?;
                }
                if let Some(cb) = &on_open_change {
                    cb(false, cx)?;
                }
            }
            Ok(())
        });

        let title = self.title;
        let description = self.description;
        let body = self.body;
        let footer = self.footer;
        let close_on_backdrop = self.close_on_backdrop;
        let show_close_button = self.show_close_button;
        let auto_focus_surface = self.auto_focus_surface;
        let role = self.role;
        let max_height = self.max_height;
        let transition_duration = self.transition_duration;
        let surface_label = self
            .accessible_label
            .or_else(|| title.clone())
            .unwrap_or_else(|| SharedString::from("Dialog").into());

        let registry_holder: Rc<RefCell<Option<DialogDefaultActionRegistry>>> =
            Rc::new(RefCell::new(None));

        let exiting = cx.signal(false);
        let mounted = cx
            .derived(move |r| {
                let is_open = *r.read(open)?;
                let is_exiting = *r.read(exiting)?;
                Ok(is_open || is_exiting)
            })
            .expect("dialog mounted");

        let mut modal_overlay = Overlay::new(Property::from_signal(mounted, |&v| v), {
            let resolved_icons = Rc::clone(&resolved_icons);
            let close_dialog = Rc::clone(&close_dialog);
            let registry_holder = Rc::clone(&registry_holder);
            move || {
                let variant = variant.clone();
                let style_override = style_override.clone();
                let style_cx_override = style_cx_override.clone();
                let decorator = decorator.clone();
                let user_style = Rc::clone(&user_style);
                let resolved_icons = Rc::clone(&resolved_icons);
                let close_dialog = Rc::clone(&close_dialog);
                let registry_holder = Rc::clone(&registry_holder);
                let title = title.clone();
                let description = description.clone();
                let body = body.clone();
                let footer = footer.clone();
                let surface_label = surface_label.clone();

                component(move |cx| {
                    let footer_registry = DialogDefaultActionRegistry::new();
                    *registry_holder.borrow_mut() = Some(footer_registry.clone());
                    let surface_focus_visible = cx.signal(false);
                    let dialog_visual = cx
                        .derived(move |r| {
                            let is_focus = *r.read(surface_focus_visible)?;
                            let spec = DialogSpec {
                                variant: variant.as_deref(),
                                size,
                            };
                            let (mut resolved, reduced) = match theme_runtime {
                                Some(rt) => {
                                    let st = r.read(rt.state_signal())?;
                                    (st.theme.dialog_style(spec), st.reduced_motion)
                                }
                                None => (DialogStyle::unstyled(spec), false),
                            };
                            if let Some(w) = width_override {
                                resolved.surface_width = w.into();
                            }
                            if let Some(f) = &style_override {
                                f(&mut resolved);
                            }
                            if let Some(f) = &style_cx_override {
                                f(&mut resolved, r)?;
                            }
                            let focus_ring = if is_focus {
                                resolved.focus_ring
                            } else {
                                FocusRingStyle::NONE
                            };
                            Ok(DialogVisual {
                                style: resolved,
                                focus_ring,
                                animations_enabled: !reduced && !transition_duration.is_zero(),
                            })
                        })
                        .expect("dialog visual");

                    let (use_spring, animations_enabled) = {
                        let initial = cx.read(dialog_visual).expect("dialog visual");
                        (initial.style.spring_motion, initial.animations_enabled)
                    };
                    let timing = if animations_enabled {
                        transition_duration
                    } else {
                        Duration::ZERO
                    };
                    let entrance =
                        (!use_spring).then(|| EntranceMotion::new(cx, animations_enabled, timing));
                    let spring = use_spring.then(|| {
                        SpringOverlayMotion::dialog(cx, open, exiting, animations_enabled)
                    });
                    let entrance_progress = spring
                        .as_ref()
                        .map(|s| s.progress())
                        .unwrap_or_else(|| entrance.as_ref().unwrap().progress());
                    let backdrop_fill = cx
                        .derived(move |r| {
                            let p = *r.read(entrance_progress)?;
                            let fill = &r.read(dialog_visual)?.style.backdrop_bg;
                            Ok(match fill {
                                Fill::Solid(c) => {
                                    let alpha =
                                        ((c.alpha as f32) * p).round().clamp(0.0, 255.0) as u8;
                                    Fill::Solid(Rgba::new(c.red, c.green, c.blue, alpha))
                                }
                                other => other.clone(),
                            })
                        })
                        .expect("dialog backdrop fill");

                    let has_header = title.is_some() || description.is_some() || show_close_button;
                    let has_body = body.is_some();
                    let has_footer = footer.is_some();

                    let mut surface = div()
                        .max_w(percent(100.0))
                        .min_h(px(0.0))
                        .max_h(max_height)
                        .flex_shrink(1.0)
                        // Horizontal padding lives on each section so the scrollable body spans
                        // the full inner width and protects child focus rings from horizontal clipping.
                        .bind_base_style(dialog_visual, true, move |v, s| {
                            let st = &v.style;
                            let top = if has_body && !has_header {
                                (st.surface_padding.top.get()
                                    - st.body_padding.top.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0)
                            } else {
                                st.surface_padding.top.get()
                            };
                            let bottom = if has_body && !has_footer {
                                (st.surface_padding.bottom.get()
                                    - st.body_padding.bottom.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0)
                            } else {
                                st.surface_padding.bottom.get()
                            };
                            let mut styled = s
                                .w(st.surface_width)
                                .min_w(st.surface_min_width)
                                .pt(px(top))
                                .pb(px(bottom))
                                .gap(if has_body || use_spring {
                                    px(0.0)
                                } else {
                                    st.surface_gap
                                })
                                .rounded(st.surface_radius)
                                .border(st.surface_border_width)
                                .border_style(if st.surface_border_width.get() > 0.0 {
                                    st.surface_border_style
                                } else {
                                    BorderStyle::None
                                })
                                .border_color(if use_spring {
                                    solor::rgba(0)
                                } else {
                                    st.surface_border_color
                                })
                                .bg(Background::Fixed(if use_spring {
                                    Fill::Solid(solor::rgba(0))
                                } else {
                                    st.surface_bg.clone()
                                }))
                                .outline_style(v.focus_ring.style)
                                .outline_width(v.focus_ring.width)
                                .outline_offset(v.focus_ring.offset)
                                .outline_color(v.focus_ring.color);
                            if !use_spring {
                                styled = styled.shadow(Rc::clone(&st.surface_shadows));
                            }
                            styled
                        })
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .key_context(key_context::DIALOG)
                        .role(role)
                        .label(surface_label)
                        .on_focus_visible(move |visible, cx| cx.set(surface_focus_visible, visible))
                        .on_blur(move |cx| cx.set(surface_focus_visible, false))
                        // Absorb interior presses so clicking empty areas inside the surface does not hit the backdrop.
                        .on_pointer_down(|_, _| Ok(()));
                    if let Some(sp) = spring.clone() {
                        let scale_sig = sp.scale_xy();
                        let prog_sig = sp.progress();
                        surface = surface
                            .relative()
                            .paint(move |paint_cx| {
                                let v = paint_cx.read(dialog_visual)?;
                                let st = &v.style;
                                let (sx, sy) = *paint_cx.read(scale_sig)?;
                                let p = *paint_cx.read(prog_sig)?;
                                let pad_top = if has_body && !has_header {
                                    (st.surface_padding.top.get()
                                        - st.body_padding.top.get().min(DEFAULT_BODY_CLIP_INSET))
                                    .max(0.0)
                                } else {
                                    st.surface_padding.top.get()
                                };
                                let pad_bottom = if has_body && !has_footer {
                                    (st.surface_padding.bottom.get()
                                        - st.body_padding.bottom.get().min(DEFAULT_BODY_CLIP_INSET))
                                    .max(0.0)
                                } else {
                                    st.surface_padding.bottom.get()
                                };
                                let w = paint_cx.size.width.get();
                                let h = paint_cx.size.height.get();
                                let full_origin = solor::layout::Origin {
                                    x: px(0.0),
                                    y: px(-pad_top),
                                };
                                let full_size = solor::layout::Size {
                                    width: px(w),
                                    height: px(h + pad_top + pad_bottom),
                                };
                                let fw = full_size.width.get();
                                let fh = full_size.height.get();
                                let rw = (fw * sx.max(0.1)).max(1.0);
                                let rh = (fh * sy.max(0.1)).max(1.0);
                                let sh_origin = solor::layout::Origin {
                                    x: px((fw - rw) * 0.5),
                                    y: px(-pad_top + (fh - rh) * 0.5),
                                };
                                let sh_size = solor::layout::Size {
                                    width: px(rw),
                                    height: px(rh),
                                };
                                let r = st.surface_radius.get().min(rw * 0.5).min(rh * 0.5);
                                let sh_fade = smoothstep(0.0, 0.75, p);
                                let fade = smoothstep(0.0, 0.72, p);
                                paint_morphed_surface_chrome(
                                    paint_cx,
                                    sh_origin,
                                    sh_size,
                                    px(r),
                                    &st.surface_shadows,
                                    sh_fade,
                                    &st.surface_bg,
                                    st.surface_border_width,
                                    st.surface_border_style,
                                    st.surface_border_color,
                                    fade,
                                    |cx| {
                                        if let Some(bd) = &st.surface_backdrop {
                                            bd.paint_in_transformed(
                                                cx,
                                                full_origin,
                                                full_size,
                                                sx,
                                                sy,
                                                None,
                                                fade,
                                            )?;
                                        }
                                        Ok(())
                                    },
                                )
                            })
                            .on_frame_when(sp.needs_tick(cx), move |now, cx| sp.step(now, cx));
                    } else if let Some(ent) = entrance {
                        surface = surface
                            .opacity(Property::from_signal(entrance_progress, |&p| p))
                            .transform(Property::from_signal(entrance_progress, |&p| {
                                if p >= 1.0 - 1e-4 {
                                    Rc::from([])
                                } else {
                                    Rc::from([Transform::Translate(
                                        px(0.0).into(),
                                        px(12.0 * (1.0 - p)).into(),
                                    )])
                                }
                            }))
                            .on_frame_when(ent.active(), move |now, cx| ent.step(now, cx));
                        surface = crate::appearance::attach_surface_backdrop(
                            surface,
                            dialog_visual,
                            |v| v.style.surface_backdrop.as_ref(),
                            cx,
                        );
                    }

                    if auto_focus_surface {
                        surface = surface.focusable().auto_focus();
                    }

                    let mut content_host = spring.map(|sp| {
                        let prog_sig = sp.progress();
                        let scale_sig = sp.scale_xy();
                        let active_sig = sp.active();
                        let scale_tr = cx
                            .derived(move |r| {
                                if !*r.read(active_sig)? {
                                    Ok(Rc::from([]))
                                } else {
                                    let (sx, sy) = *r.read(scale_sig)?;
                                    Ok(Rc::from([Transform::Scale(sx, sy)]))
                                }
                            })
                            .expect("dialog content scale");
                        div()
                            .w_full()
                            .flex_1()
                            .min_h(px(0.0))
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .bind_base_style(dialog_visual, true, move |v, s| {
                                s.gap(if has_body {
                                    px(0.0)
                                } else {
                                    v.style.surface_gap
                                })
                            })
                            .opacity(Property::from_signal(prog_sig, |&p| {
                                smoothstep(0.0, 0.72, p)
                            }))
                            .transform(Property::from_signal(scale_tr, Clone::clone))
                    });

                    if has_header {
                        let mut text_col = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .bind_base_style(dialog_visual, true, |v, s| s.gap(v.style.header_gap));
                        if let Some(title_prop) = title {
                            text_col = text_col.child(text(title_prop).bind_base_style(
                                dialog_visual,
                                true,
                                |v, s| {
                                    let st = &v.style;
                                    s.text_size(st.title_size)
                                        .font_weight(st.title_weight)
                                        .text_color(st.title_color)
                                },
                            ));
                        }
                        if let Some(desc_prop) = description {
                            text_col = text_col.child(text(desc_prop).bind_base_style(
                                dialog_visual,
                                true,
                                |v, s| {
                                    let st = &v.style;
                                    s.text_size(st.description_size)
                                        .font_weight(st.description_weight)
                                        .text_color(st.description_color)
                                },
                            ));
                        }

                        let mut header_row = div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .bind_base_style(dialog_visual, true, move |v, s| {
                                let st = &v.style;
                                let pb = if has_body {
                                    (st.surface_gap.get()
                                        - st.body_padding.top.get().min(DEFAULT_BODY_CLIP_INSET))
                                    .max(0.0)
                                } else {
                                    0.0
                                };
                                s.pl(st.surface_padding.left)
                                    .pr(st.surface_padding.right)
                                    .pb(px(pb))
                            })
                            .flex_shrink(0.0)
                            .child(text_col);

                        if show_close_button {
                            let close_hovered = cx.signal(false);
                            let close_pressed = cx.signal(false);
                            let close_focus_visible = cx.signal(false);
                            let close_visual = cx
                                .derived(move |r| {
                                    let st = &r.read(dialog_visual)?.style;
                                    let hov = *r.read(close_hovered)?;
                                    let prs = *r.read(close_pressed)?;
                                    let foc = *r.read(close_focus_visible)?;
                                    Ok(CloseButtonVisual {
                                        size: st.close_size,
                                        radius: st.close_radius,
                                        bg: Fill::Solid(if prs {
                                            st.close_press_bg
                                        } else if hov {
                                            st.close_hover_bg
                                        } else {
                                            st.close_bg
                                        }),
                                        fg: if hov || prs {
                                            st.close_hover_fg
                                        } else {
                                            st.close_fg
                                        },
                                        focus_ring: if foc {
                                            st.close_focus_ring
                                        } else {
                                            FocusRingStyle::NONE
                                        },
                                    })
                                })
                                .expect("close button visual");
                            let icon_fg = cx
                                .derived(move |r| Ok(r.read(close_visual)?.fg))
                                .expect("close icon color");
                            let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear).render(
                                &IconContext {
                                    size: Length::from(px(14.0)).into(),
                                    color: icon_fg,
                                },
                                cx,
                            );
                            let press_close = Pressable::new({
                                let close_dialog = Rc::clone(&close_dialog);
                                move |cx| close_dialog(cx)
                            })
                            .pressed_signal(close_pressed);

                            let close_btn = div()
                                .bind_base_style(close_visual, true, |v, s| {
                                    s.w(v.size)
                                        .h(v.size)
                                        .rounded(v.radius)
                                        .bg(Background::Fixed(v.bg.clone()))
                                        .outline_style(v.focus_ring.style)
                                        .outline_width(v.focus_ring.width)
                                        .outline_offset(v.focus_ring.offset)
                                        .outline_color(v.focus_ring.color)
                                })
                                .cursor(Cursor::Pointer)
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink(0.0)
                                .transition(
                                    [TransitionProperty::BackgroundColor],
                                    Transition::new(timing),
                                )
                                .role(Role::Button)
                                .label("Close")
                                .pressable(press_close)
                                .on_hover(move |entered, cx| cx.set(close_hovered, entered))
                                .on_focus_visible(move |vis, cx| cx.set(close_focus_visible, vis))
                                .on_blur(move |cx| cx.set(close_focus_visible, false))
                                .child(clear_icon);
                            header_row = header_row.child(close_btn);
                        }

                        if let Some(host) = content_host.take() {
                            content_host = Some(host.child(header_row));
                        } else {
                            surface = surface.child(header_row);
                        }
                    }

                    if let Some(body_factory) = body {
                        let body_scroll = ScrollHandle::new();
                        let body_viewport = div()
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .track_scroll(&body_scroll)
                            .bind_base_style(dialog_visual, true, |v, s| {
                                let st = &v.style;
                                s.pt(st.body_padding.top)
                                    .pb(st.body_padding.bottom)
                                    .pl(px(
                                        st.surface_padding.left.get() + st.body_padding.left.get()
                                    ))
                                    .pr(px(st.surface_padding.right.get()
                                        + st.body_padding.right.get()))
                                    .gap(st.body_gap)
                            })
                            .text_color(Property::from_signal(dialog_visual, |v| {
                                v.style.body_color
                            }))
                            .child(body_factory());

                        let body_container = div()
                            .relative()
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .flex_1()
                            .min_h(px(0.0))
                            .child(body_viewport)
                            .child(
                                ThemedScrollbar::vertical(&body_scroll)
                                    .variant("thin")
                                    .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                            );

                        if let Some(host) = content_host.take() {
                            content_host = Some(host.child(body_container));
                        } else {
                            surface = surface.child(body_container);
                        }
                    }

                    if let Some(footer_factory) = footer {
                        let footer_row = div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .bind_base_style(dialog_visual, true, move |v, s| {
                                let st = &v.style;
                                let pt = if has_body {
                                    (st.surface_gap.get()
                                        - st.body_padding.bottom.get().min(DEFAULT_BODY_CLIP_INSET))
                                    .max(0.0)
                                } else {
                                    0.0
                                };
                                s.gap(st.footer_gap)
                                    .pl(st.surface_padding.left)
                                    .pr(st.surface_padding.right)
                                    .pt(px(pt))
                            })
                            .flex_shrink(0.0)
                            .child(provide_context(footer_registry, footer_factory()));
                        if let Some(host) = content_host.take() {
                            content_host = Some(host.child(footer_row));
                        } else {
                            surface = surface.child(footer_row);
                        }
                    }

                    if let Some(host) = content_host {
                        surface = surface.child(host);
                    }

                    if let Some(decorator) = decorator {
                        surface = decorator(surface, cx);
                    }
                    surface.style().refine(&user_style);

                    let backdrop = div()
                        .w_full()
                        .h_full()
                        .pointer_events(Property::from_signal(open, |&o| {
                            if o {
                                PointerEvents::Auto
                            } else {
                                PointerEvents::None
                            }
                        }))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .bg(Property::from_signal(backdrop_fill, |fill| {
                            Background::Fixed(fill.clone())
                        }))
                        .on_pointer_down({
                            let close_dialog = Rc::clone(&close_dialog);
                            move |event, cx| {
                                if close_on_backdrop && event.is_primary_action() {
                                    close_dialog(cx)?;
                                }
                                Ok(())
                            }
                        });
                    backdrop
                        .pt(Property::from_signal(insets_sig, |i| {
                            AbsoluteLength::from(px(24.0 + i.effective().top.get()))
                        }))
                        .pr(Property::from_signal(insets_sig, |i| {
                            AbsoluteLength::from(px(24.0 + i.effective().right.get()))
                        }))
                        .pb(Property::from_signal(insets_sig, |i| {
                            AbsoluteLength::from(px(24.0 + i.effective().bottom.get()))
                        }))
                        .pl(Property::from_signal(insets_sig, |i| {
                            AbsoluteLength::from(px(24.0 + i.effective().left.get()))
                        }))
                        .child(surface)
                })
            }
        })
        .position(OverlayPosition::Viewport)
        .modal(true)
        .restore_focus(true)
        .dismiss_on_escape(self.close_on_escape)
        .dismiss_on_outside_pointer(false)
        .on_dismiss({
            let close_dialog = Rc::clone(&close_dialog);
            move |cx| close_dialog(cx)
        });

        if confirm_on_enter {
            modal_overlay = modal_overlay.on_enter(move |cx| {
                if !*cx.read(open)? {
                    return Ok(false);
                }
                if let Some(cb) = &on_confirm {
                    cb(cx)?;
                    return Ok(true);
                }
                let registry = registry_holder.borrow().clone();
                if let Some(registry) = registry {
                    return registry.invoke_default(cx);
                }
                Ok(false)
            });
        }

        div().display(Display::None).overlay(modal_overlay)
    }
}

/// Focused confirmation modal (`Role::AlertDialog`) with safe default focus and Confirm/Cancel actions.
pub struct AlertDialog {
    open: Signal<bool>,
    title: Property<SharedString>,
    description: Option<Property<SharedString>>,
    body: Option<SlotFactory>,
    confirm_label: Property<SharedString>,
    cancel_label: Property<SharedString>,
    destructive: bool,
    keep_open_on_confirm: bool,
    confirm_on_enter: bool,
    close_on_escape: bool,
    close_on_backdrop: bool,
    on_confirm: Option<ActionCallback>,
    on_cancel: Option<ActionCallback>,
    on_open_change: Option<OpenChangeCallback>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    insets: Option<Signal<WindowInsets>>,
    user_style: StyleRefinement,
    style_override: Option<DialogStyleFn>,
    style_cx_override: Option<DialogStyleCxFn>,
    decorator: Option<DialogDecoratorFn>,
    transition_duration: Duration,
}

impl AlertDialog {
    /// Creates an alert confirmation dialog driven by `open` with heading `title`.
    pub fn new(open: Signal<bool>, title: impl Into<Property<SharedString>>) -> Self {
        Self {
            open,
            title: title.into(),
            description: None,
            body: None,
            confirm_label: SharedString::from("Confirm").into(),
            cancel_label: SharedString::from("Cancel").into(),
            destructive: false,
            keep_open_on_confirm: false,
            confirm_on_enter: true,
            close_on_escape: true,
            close_on_backdrop: false,
            on_confirm: None,
            on_cancel: None,
            on_open_change: None,
            size: None,
            variant: Some("alert".into()),
            icons: WidgetIcons::default(),
            theme: None,
            insets: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    /// Sets explanatory message text displayed below `title`.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Optional custom body content inserted between the description and footer buttons.
    pub fn body<T: IntoElement>(mut self, content: impl Fn() -> T + 'static) -> Self {
        self.body = Some(Rc::new(move || content().into_element()));
        self
    }

    /// Sets the confirmation button label (`"Confirm"` by default).
    pub fn confirm_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.confirm_label = label.into();
        self
    }

    /// Sets the cancellation button label (`"Cancel"` by default).
    pub fn cancel_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.cancel_label = label.into();
        self
    }

    /// Marks the confirmation action as destructive (styles confirm red and focuses Cancel by default).
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Keeps the dialog open after invoking `on_confirm` (`false` by default).
    pub fn keep_open_on_confirm(mut self, keep_open: bool) -> Self {
        self.keep_open_on_confirm = keep_open;
        self
    }

    /// Controls whether an unhandled `Enter` key press triggers confirmation (`true` by default;
    /// pass `false` to require explicit button activation).
    pub fn confirm_on_enter(mut self, confirm: bool) -> Self {
        self.confirm_on_enter = confirm;
        self
    }

    /// Controls whether pressing `Escape` cancels and closes the alert dialog (`true` by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Controls whether clicking the backdrop scrim cancels the alert dialog (`false` by default).
    pub fn close_on_backdrop(mut self, close: bool) -> Self {
        self.close_on_backdrop = close;
        self
    }

    /// Registers the handler invoked when the confirmation button is activated.
    pub fn on_confirm(
        mut self,
        handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    /// Registers the handler invoked when the dialog is cancelled via Cancel, Escape, or backdrop.
    pub fn on_cancel(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when confirmation or cancellation closes the dialog.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named variant (`"alert"` by default).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Overrides the [`WindowInsets`] signal used for safe-area and software-keyboard avoidance
    /// instead of reading the nearest ancestor [`crate::provide_window_insets`].
    pub fn insets(mut self, insets: Signal<WindowInsets>) -> Self {
        self.insets = Some(insets);
        self
    }

    /// Customizes the resolved [`DialogStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut DialogStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`DialogStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut DialogStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the centered alert dialog surface [`Div`].
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Rc::new(f));
        self
    }

    /// Overrides transition duration.
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides built-in dialog icons.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }
}

impl Styled for AlertDialog {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for AlertDialog {
    fn render(self, _cx: &mut Context<'_>) -> impl IntoElement {
        let open = self.open;
        let on_cancel = self.on_cancel;
        let on_confirm = self.on_confirm;
        let on_open_change = self.on_open_change;
        let keep_open_on_confirm = self.keep_open_on_confirm;
        let destructive = self.destructive;
        let confirm_label = self.confirm_label;
        let cancel_label = self.cancel_label;
        let size = self.size;
        let transition_duration = self.transition_duration;

        let cancel_action: ActionCallback = {
            let on_cancel = on_cancel.clone();
            let on_open_change = on_open_change.clone();
            Rc::new(move |cx| {
                if *cx.read(open)? {
                    cx.set(open, false)?;
                    if let Some(cb) = &on_cancel {
                        cb(cx)?;
                    }
                    if let Some(cb) = &on_open_change {
                        cb(false, cx)?;
                    }
                }
                Ok(())
            })
        };

        // When Escape/backdrop dismisses `Dialog`, `Dialog` already sets `open = false` before invoking `on_close`.
        let on_dismiss_cancel: ActionCallback = {
            let on_cancel = on_cancel;
            let on_open_change = on_open_change.clone();
            Rc::new(move |cx| {
                if let Some(cb) = &on_cancel {
                    cb(cx)?;
                }
                if let Some(cb) = &on_open_change {
                    cb(false, cx)?;
                }
                Ok(())
            })
        };

        let confirm_action: ActionCallback = Rc::new(move |cx| {
            if let Some(cb) = &on_confirm {
                cb(cx)?;
            }
            if !keep_open_on_confirm && *cx.read(open)? {
                cx.set(open, false)?;
                if let Some(cb) = &on_open_change {
                    cb(false, cx)?;
                }
            }
            Ok(())
        });

        let mut dialog = Dialog::new(open)
            .title(self.title)
            .role(Role::AlertDialog)
            .confirm_on_enter(self.confirm_on_enter)
            .close_on_escape(self.close_on_escape)
            .close_on_backdrop(self.close_on_backdrop)
            .show_close_button(false)
            .auto_focus_surface(false)
            .icons(self.icons)
            .transition_duration(transition_duration)
            .on_close(move |cx| on_dismiss_cancel(cx));

        let explicit_theme = self.theme;
        if let Some(theme) = explicit_theme {
            dialog = dialog.theme(theme);
        }
        if let Some(desc) = self.description {
            dialog = dialog.description(desc);
        }
        if let Some(body) = self.body {
            dialog.body = Some(body);
        }
        if let Some(size) = size {
            dialog = dialog.size(size);
        }
        if let Some(variant) = self.variant {
            dialog = dialog.variant(variant);
        }
        if let Some(insets) = self.insets {
            dialog = dialog.insets(insets);
        }
        dialog.user_style = self.user_style;
        dialog.style_override = self.style_override;
        dialog.style_cx_override = self.style_cx_override;
        dialog.decorator = self.decorator;

        dialog = dialog.footer(move || {
            let mut cancel_btn = Button::new(cancel_label.clone())
                .variant("secondary")
                .auto_focus(destructive)
                .transition_duration(transition_duration)
                .on_press({
                    let cancel_action = Rc::clone(&cancel_action);
                    move |cx| cancel_action(cx)
                });
            let mut confirm_btn = Button::new(confirm_label.clone())
                .variant(if destructive {
                    "destructive"
                } else {
                    "primary"
                })
                .default_action(!destructive)
                .auto_focus(!destructive)
                .transition_duration(transition_duration)
                .on_press({
                    let confirm_action = Rc::clone(&confirm_action);
                    move |cx| confirm_action(cx)
                });
            if let Some(theme) = explicit_theme {
                cancel_btn = cancel_btn.theme(theme);
                confirm_btn = confirm_btn.theme(theme);
            }
            if let Some(size) = size {
                cancel_btn = cancel_btn.size(size);
                confirm_btn = confirm_btn.size(size);
            }
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(cancel_btn)
                .child(confirm_btn)
        });

        dialog
    }
}
