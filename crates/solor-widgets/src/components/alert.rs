//! Inline status and feedback [`Alert`] banner with semantic kinds, optional description,
//! action controls, and dismissible close button.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AnyElement, Context, Div, Fill, IntoElement, Length, ReadContext, Render, SharedString, Signal,
    Styled, Transition, TransitionProperty, div, px,
    semantics::{LiveRegion, Role},
    style::{Background, BorderStyle, Cursor, Display, Property, StyleRefinement},
    text,
};

use crate::{
    appearance::{AlertSpec, AlertStyle, FocusRingStyle, WidgetThemeRuntime, resolve_widget_theme},
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type AlertStyleFn = Rc<dyn Fn(&mut AlertStyle)>;
type AlertStyleCxFn = Rc<dyn Fn(&mut AlertStyle, &ReadContext<'_>) -> Result<()>>;
type AlertDecoratorFn = Box<dyn FnOnce(Div, Signal<AlertStyle>, &mut Context<'_>) -> Div>;

/// Semantic tone of an [`Alert`] banner, controlling default icon, variant, and live region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlertKind {
    /// Neutral informational note (`Role::Status`, `LiveRegion::Polite`).
    Neutral,
    /// General informational banner (`Role::Status`, `LiveRegion::Polite`).
    #[default]
    Info,
    /// Positive completion confirmation (`Role::Status`, `LiveRegion::Polite`).
    Success,
    /// Cautionary warning notice (`Role::Alert`, `LiveRegion::Assertive`).
    Warning,
    /// Error or failure notice (`Role::Alert`, `LiveRegion::Assertive`).
    Error,
}

impl AlertKind {
    fn default_icon(self) -> BuiltinIcon {
        match self {
            Self::Neutral | Self::Info => BuiltinIcon::Info,
            Self::Success => BuiltinIcon::CircleCheck,
            Self::Warning => BuiltinIcon::CircleAlert,
            Self::Error => BuiltinIcon::CircleX,
        }
    }

    fn semantics(self) -> (Role, LiveRegion) {
        match self {
            Self::Warning | Self::Error => (Role::Alert, LiveRegion::Assertive),
            Self::Neutral | Self::Info | Self::Success => (Role::Status, LiveRegion::Polite),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CloseButtonVisual {
    size: solor::Pixels,
    radius: solor::Pixels,
    bg: solor::Rgba,
    fg: solor::Rgba,
    focus_ring: FocusRingStyle,
}

/// Inline status banner displaying a semantic icon, title, optional description,
/// action elements, and an optional dismiss button.
pub struct Alert {
    kind: AlertKind,
    title: Property<SharedString>,
    description: Option<Property<SharedString>>,
    icon: Option<IconSource>,
    show_icon: bool,
    actions: Vec<AnyElement>,
    closable: bool,
    on_close: Option<VoidCallback>,
    open: Option<Property<bool>>,
    size: ControlSize,
    variant: Option<String>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<AlertStyleFn>,
    style_cx_override: Option<AlertStyleCxFn>,
    decorator: Option<AlertDecoratorFn>,
}

impl Alert {
    /// Creates an informational [`Alert`] with the given `title`.
    pub fn new(title: impl Into<Property<SharedString>>) -> Self {
        Self {
            kind: AlertKind::Info,
            title: title.into(),
            description: None,
            icon: None,
            show_icon: true,
            actions: Vec::new(),
            closable: false,
            on_close: None,
            open: None,
            size: ControlSize::Md,
            variant: None,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
        }
    }

    /// Creates an informational [`AlertKind::Info`] banner.
    pub fn info(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Info)
    }

    /// Creates a positive [`AlertKind::Success`] banner.
    pub fn success(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Success)
    }

    /// Creates a cautionary [`AlertKind::Warning`] banner.
    pub fn warning(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Warning)
    }

    /// Creates an error [`AlertKind::Error`] banner.
    pub fn error(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Error)
    }

    /// Creates a neutral [`AlertKind::Neutral`] banner.
    pub fn neutral(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Neutral)
    }

    /// Sets supporting description copy displayed beneath the alert title.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Changes the semantic [`AlertKind`], updating the default icon, variant, and live role.
    pub fn kind(mut self, kind: AlertKind) -> Self {
        self.kind = kind;
        self
    }

    /// Overrides the leading semantic status icon.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self.show_icon = true;
        self
    }

    /// Hides the leading icon.
    pub fn hide_icon(mut self) -> Self {
        self.show_icon = false;
        self
    }

    /// Appends an action element (such as a [`super::Button`]) inside the alert actions row.
    pub fn action(mut self, action: impl IntoElement + 'static) -> Self {
        self.actions.push(action.into_element());
        self
    }

    /// Shows or hides the trailing dismiss button.
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Registers a dismiss callback and implicitly enables [`Alert::closable`].
    pub fn on_close(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self.closable = true;
        self
    }

    /// Controls visibility externally; when omitted, clicking dismiss hides the banner locally.
    pub fn open(mut self, open: impl Into<Property<bool>>) -> Self {
        self.open = Some(open.into());
        self
    }

    /// Applies a [`ControlSize`] density preset (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"neutral"`, `"info"`, `"success"`, `"warning"`, `"error"`, or `"solid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides icon slots resolved for the status or dismiss icon.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] used by this widget.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`AlertStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut AlertStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`AlertStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut AlertStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the alert's root [`Div`].
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, Signal<AlertStyle>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Alert {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Alert {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let resolved_icons = resolve_icons(cx, &self.icons);
        let kind = self.kind;
        let size = self.size;
        let variant = self.variant;
        let custom_style = self.style_override;
        let custom_style_cx = self.style_cx_override;

        let visual = cx
            .derived(move |r| {
                let spec = AlertSpec {
                    kind,
                    variant: variant.as_deref(),
                    size,
                };
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.alert_style(spec),
                    None => AlertStyle::unstyled(spec),
                };
                if let Some(f) = &custom_style {
                    f(&mut resolved);
                }
                if let Some(f) = &custom_style_cx {
                    f(&mut resolved, r)?;
                }
                Ok(resolved)
            })
            .expect("alert visual");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);

        let dismissed = cx.signal(false);
        let open_prop = self.open;
        let has_controlled_open = open_prop.is_some();
        let is_open = cx
            .derived(move |r| match &open_prop {
                Some(prop) => Ok(r.read_prop(prop)?),
                None => Ok(!*r.read(dismissed)?),
            })
            .expect("alert open state");

        let icon_fg = cx
            .derived(move |r| Ok(r.read(visual)?.icon_color))
            .expect("alert icon fg");

        let leading_icon = self.show_icon.then(|| {
            let source = self
                .icon
                .unwrap_or_else(|| resolved_icons.resolve(self.kind.default_icon()));
            let el = source.render(
                &IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                    color: icon_fg,
                },
                cx,
            );
            div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .pt(px(1.0))
                .child(el)
        });

        let mut title_el = text(self.title.clone()).bind_base_style(visual, true, |v, s| {
            s.text_color(v.title_color)
                .text_size(v.title_size)
                .font_weight(v.title_weight)
        });
        title_el.style().refine_text(&self.user_style);

        let mut text_col = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(title_el);

        if let Some(desc_prop) = self.description {
            text_col = text_col.child(text(desc_prop).bind_base_style(visual, true, |v, s| {
                s.text_color(v.description_color)
                    .text_size(v.description_size)
                    .font_weight(v.description_weight)
            }));
        }

        if !self.actions.is_empty() {
            let mut actions_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .pt(px(4.0))
                .bind_base_style(visual, true, |v, s| s.gap(v.actions_gap));
            for action in self.actions {
                actions_row = actions_row.child(action);
            }
            text_col = text_col.child(actions_row);
        }

        let close_btn = self.closable.then(|| {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let btn_vis = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    let h = *r.read(hovered)?;
                    let p = *r.read(pressed)?;
                    let fv = *r.read(focus_visible)?;
                    Ok(CloseButtonVisual {
                        size: v.close_size,
                        radius: v.close_radius,
                        bg: if p {
                            v.close_press_bg
                        } else if h {
                            v.close_hover_bg
                        } else {
                            v.close_bg
                        },
                        fg: if h || p { v.close_hover_fg } else { v.close_fg },
                        focus_ring: if fv {
                            v.close_focus_ring
                        } else {
                            FocusRingStyle::NONE
                        },
                    })
                })
                .expect("alert close button visual");

            let timing = Transition::new(if reduced_motion {
                Duration::ZERO
            } else {
                Duration::from_millis(120)
            })
            .ease_out();

            let fg_sig = cx
                .derived(move |r| Ok(r.read(btn_vis)?.fg))
                .expect("alert close fg");
            let glyph = resolved_icons.resolve(BuiltinIcon::Clear).render(
                &IconContext {
                    size: Property::from(Length::from(px(12.0))),
                    color: fg_sig,
                },
                cx,
            );

            let on_close = self.on_close;
            let press = Pressable::new(move |cx| {
                if !has_controlled_open {
                    cx.set(dismissed, true)?;
                }
                if let Some(cb) = &on_close {
                    cb(cx)?;
                }
                Ok(())
            })
            .pressed_signal(pressed);

            div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .bind_base_style(btn_vis, true, |v, s| {
                    s.w(v.size)
                        .h(v.size)
                        .rounded(v.radius)
                        .bg(Background::Fixed(Fill::Solid(v.bg)))
                        .outline_style(v.focus_ring.style)
                        .outline_width(v.focus_ring.width)
                        .outline_offset(v.focus_ring.offset)
                        .outline_color(v.focus_ring.color)
                })
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::OutlineColor,
                    ],
                    timing,
                )
                .cursor(Cursor::Pointer)
                .role(Role::Button)
                .label("Dismiss alert")
                .tab_stop(true)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .pressable(press)
                .child(glyph)
        });

        let (role, live_region) = self.kind.semantics();

        let mut root = div()
            .display(Property::from_signal(is_open, |&open| {
                if open { Display::Flex } else { Display::None }
            }))
            .flex_row()
            .items_start()
            .bind_base_style(visual, true, |v, s| {
                s.w(v.width)
                    .pt(v.padding.top)
                    .pr(v.padding.right)
                    .pb(v.padding.bottom)
                    .pl(v.padding.left)
                    .gap(v.gap)
                    .rounded(v.radius)
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        v.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_fill(v.border_fill.clone())
                    .bg(Background::Fixed(v.bg.clone()))
                    .opacity(v.opacity)
            })
            .role(role)
            .live(live_region)
            .label(self.title)
            .when_some(leading_icon, |d, icon| d.child(icon))
            .child(text_col)
            .when_some(close_btn, |d, btn| d.child(btn));

        if let Some(decorator) = self.decorator {
            root = decorator(root, visual, cx);
        }
        root.style().refine(&self.user_style);
        root
    }
}
