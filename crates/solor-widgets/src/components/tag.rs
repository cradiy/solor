//! Compact status, filter, or removable [`Tag`] chip widget.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable};
use anyhow::Result;
use solor::{
    AnyElement, Checked, Context, Div, FocusHandle, IntoElement, Length, ReadContext, Render,
    SharedString, Signal, Styled, Transition, TransitionProperty, div, px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property, StyleRefinement},
    text,
};

use crate::{
    appearance::{TagSpec, TagState, TagStyle, WidgetThemeRuntime, resolve_widget_theme},
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type SelectChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type TagStyleFn = Rc<dyn Fn(&mut TagStyle, TagState)>;
type TagStyleCxFn = Rc<dyn Fn(&mut TagStyle, TagState, &ReadContext<'_>) -> Result<()>>;
type TagDecoratorFn =
    Box<dyn FnOnce(Div, Signal<TagState>, Signal<TagStyle>, &mut Context<'_>) -> Div>;

/// Interactive or informational tag/chip widget supporting semantic variants, selection, and dismissal.
pub struct Tag {
    label: Property<SharedString>,
    icon: Option<IconSource>,
    closable: bool,
    on_close: Option<VoidCallback>,
    close_icon: Option<IconSource>,
    close_label: Property<SharedString>,
    selectable: bool,
    selected: Option<Property<bool>>,
    default_selected: bool,
    on_select_change: Option<SelectChangeCallback>,
    on_click: Option<VoidCallback>,
    disabled: Property<bool>,
    pill: bool,
    size: ControlSize,
    variant: Option<String>,
    focus_handle: Option<FocusHandle>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<TagStyleFn>,
    style_cx_override: Option<TagStyleCxFn>,
    decorator: Option<TagDecoratorFn>,
}

impl Tag {
    /// Creates a new tag displaying `label`.
    pub fn new(label: impl Into<Property<SharedString>>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            closable: false,
            on_close: None,
            close_icon: None,
            close_label: Property::from(SharedString::from_static("Remove")),
            selectable: false,
            selected: None,
            default_selected: false,
            on_select_change: None,
            on_click: None,
            disabled: Property::from(false),
            pill: false,
            size: ControlSize::Md,
            variant: None,
            focus_handle: None,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
        }
    }

    /// Adds a leading monochrome/custom icon inside the tag.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Shows or hides the trailing close button.
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Registers a close callback and enables [`Self::closable`].
    pub fn on_close(mut self, callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.closable = true;
        self.on_close = Some(Rc::new(callback));
        self
    }

    /// Overrides the icon rendered inside the close button (defaults to `BuiltinIcon::Clear`).
    pub fn close_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.close_icon = Some(icon.into());
        self
    }

    /// Sets the accessible label applied to the close button (defaults to `"Remove"`).
    pub fn close_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.close_label = label.into();
        self
    }

    /// Enables or disables checkable/selectable toggle behavior.
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Binds a controlled selected state (implies [`Self::selectable`]).
    pub fn selected(mut self, selected: impl Into<Property<bool>>) -> Self {
        self.selectable = true;
        self.selected = Some(selected.into());
        self
    }

    /// Sets the initial selected state when uncontrolled.
    pub fn default_selected(mut self, selected: bool) -> Self {
        self.default_selected = selected;
        self
    }

    /// Registers a callback invoked with the next selected state (implies [`Self::selectable`]).
    pub fn on_select_change(
        mut self,
        callback: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.selectable = true;
        self.on_select_change = Some(Rc::new(callback));
        self
    }

    /// Registers a click callback invoked when activating the tag body.
    pub fn on_click(mut self, callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_click = Some(Rc::new(callback));
        self
    }

    /// Disables user interaction on both the tag body and its close button.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Uses a fully rounded pill corner radius when `true`.
    pub fn pill(mut self, pill: bool) -> Self {
        self.pill = pill;
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"neutral"`, `"outline"`, `"primary"`, `"accent"`,
    /// `"success"`, `"warning"`, `"error"`, `"info"`, or M3 chip variants).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Reuses an application-managed [`FocusHandle`] for the interactive tag body.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Overrides the [`WidgetIcons`] set for this tag.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`TagStyle`] based on live [`TagState`].
    pub fn style_with(mut self, f: impl Fn(&mut TagStyle, TagState) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`TagStyle`] with live [`TagState`] and [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut TagStyle, TagState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the tag's root [`Div`].
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, Signal<TagState>, Signal<TagStyle>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Tag {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Tag {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let resolved_icons = resolve_icons(cx, &self.icons);

        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);
        let close_hovered = cx.signal(false);
        let close_pressed = cx.signal(false);
        let close_focus_visible = cx.signal(false);

        let is_selectable =
            self.selectable || self.selected.is_some() || self.on_select_change.is_some();
        let is_interactive = is_selectable || self.on_click.is_some();
        let is_closable = self.closable || self.on_close.is_some();

        let internal_selected = cx.signal(self.default_selected);
        let controlled_selected = self.selected;
        let selected_sig = cx
            .derived({
                let controlled_selected = controlled_selected.clone();
                move |r| {
                    if !is_selectable {
                        return Ok(false);
                    }
                    match &controlled_selected {
                        Some(prop) => Ok(r.read_prop(prop)?),
                        None => Ok(*r.read(internal_selected)?),
                    }
                }
            })
            .expect("tag selected signal");

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("tag disabled signal");

        let state_sig = cx
            .derived(move |r| {
                let disabled = *r.read(is_disabled)?;
                Ok(TagState {
                    hovered: is_interactive && !disabled && *r.read(hovered)?,
                    pressed: is_interactive && !disabled && *r.read(pressed)?,
                    focused: is_interactive && !disabled && *r.read(focus_visible)?,
                    selected: *r.read(selected_sig)?,
                    disabled,
                    close_hovered: is_closable && !disabled && *r.read(close_hovered)?,
                    close_pressed: is_closable && !disabled && *r.read(close_pressed)?,
                    close_focused: is_closable && !disabled && *r.read(close_focus_visible)?,
                })
            })
            .expect("tag state signal");

        let variant = self.variant;
        let size = self.size;
        let pill = self.pill;
        let custom_style = self.style_override;
        let custom_style_cx = self.style_cx_override;

        let visual = cx
            .derived(move |r| {
                let st = *r.read(state_sig)?;
                let spec = TagSpec {
                    variant: variant.as_deref(),
                    size,
                    interactive: is_interactive,
                    pill,
                };
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.tag_style(spec, st),
                    None => TagStyle::unstyled(spec, st),
                };
                if let Some(f) = &custom_style {
                    f(&mut resolved, st);
                }
                if let Some(f) = &custom_style_cx {
                    f(&mut resolved, st, r)?;
                }
                Ok(resolved)
            })
            .expect("tag derived visual signal");

        let reduced_motion = theme_runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);
        let timing = Transition::new(if reduced_motion {
            Duration::ZERO
        } else {
            Duration::from_millis(120)
        })
        .ease_out();

        let icon_color = cx
            .derived(move |r| Ok(r.read(visual)?.icon_color))
            .expect("tag icon color");
        let icon_el: Option<AnyElement> = self.icon.map(|source| {
            source.render(
                &IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                    color: icon_color,
                },
                cx,
            )
        });

        let mut label_el = text(self.label.clone())
            .whitespace_nowrap()
            .bind_base_style(visual, true, |v, s| {
                s.text_color(v.label_color)
                    .text_size(v.label_size)
                    .font_weight(v.label_weight)
            });
        label_el.style().refine_text(&self.user_style);

        let activate_body: Option<VoidCallback> = if is_interactive {
            let on_select_change = self.on_select_change;
            let on_click = self.on_click;
            let controlled = controlled_selected.is_some();
            Some(Rc::new(move |cx: &mut Context<'_>| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                if is_selectable {
                    let current = *cx.read(selected_sig)?;
                    let next = !current;
                    if !controlled {
                        cx.set(internal_selected, next)?;
                    }
                    if let Some(cb) = &on_select_change {
                        cb(next, cx)?;
                    }
                }
                if let Some(cb) = &on_click {
                    cb(cx)?;
                }
                Ok(())
            }))
        } else {
            None
        };

        let close_btn_el: Option<AnyElement> = if is_closable {
            let close_source = self
                .close_icon
                .unwrap_or_else(|| resolved_icons.resolve(BuiltinIcon::Clear));
            let close_color = cx
                .derived(move |r| Ok(r.read(visual)?.close_fg))
                .expect("tag close color");
            let close_icon_size = cx
                .derived(move |r| {
                    let s = (r.read(visual)?.close_size.get() * 0.65).max(8.0);
                    Ok(Length::from(px(s)))
                })
                .expect("tag close icon size");
            let close_glyph = close_source.render(
                &IconContext {
                    size: Property::from_signal(close_icon_size, |l| *l),
                    color: close_color,
                },
                cx,
            );
            let on_close = self.on_close;
            let close_press = Pressable::new(move |cx| {
                if *cx.read(is_disabled)? {
                    return Ok(());
                }
                if let Some(cb) = &on_close {
                    cb(cx)?;
                }
                Ok(())
            })
            .pressed_signal(close_pressed);

            Some(
                div()
                    .flex()
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .bind_base_style(visual, true, |v, s| {
                        s.w(v.close_size)
                            .h(v.close_size)
                            .rounded(v.close_radius)
                            .bg(Background::Fixed(v.close_bg.clone()))
                            .outline_style(v.close_focus_ring.style)
                            .outline_width(v.close_focus_ring.width)
                            .outline_offset(v.close_focus_ring.offset)
                            .outline_color(v.close_focus_ring.color)
                    })
                    .cursor(disabled_prop.clone().map(|d| {
                        if d {
                            Cursor::NotAllowed
                        } else {
                            Cursor::Pointer
                        }
                    }))
                    .role(Role::Button)
                    .label(self.close_label)
                    .disabled(disabled_prop.clone())
                    .tab_stop(disabled_prop.clone().map(|d| !d))
                    .on_hover(move |entered, cx| cx.set(close_hovered, entered))
                    .on_focus_visible(move |visible, cx| cx.set(close_focus_visible, visible))
                    .pressable(close_press)
                    .child(close_glyph)
                    .into_element(),
            )
        } else {
            None
        };

        let mut root = div()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_center()
            .bind_base_style(visual, true, |v, s| {
                s.h(v.height)
                    .min_w(v.min_width)
                    .pt(v.padding.top)
                    .pr(v.padding.right)
                    .pb(v.padding.bottom)
                    .pl(v.padding.left)
                    .gap(v.gap)
                    .rounded(v.radius)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border(v.border_width)
                    .border_style(if v.border_width.get() > 0.0 {
                        v.border_style
                    } else {
                        BorderStyle::None
                    })
                    .border_fill(v.border_fill.clone())
                    .shadow(v.shadows.clone())
                    .opacity(v.opacity)
                    .outline_style(v.focus_ring.style)
                    .outline_width(v.focus_ring.width)
                    .outline_offset(v.focus_ring.offset)
                    .outline_color(v.focus_ring.color)
            })
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            );

        if let Some(activate) = activate_body {
            if is_closable {
                // Keep outer pill as Role::Group so the body trigger and close button remain
                // sibling Role::Button targets rather than nested interactive buttons.
                let press = Pressable::new(move |cx| activate(cx)).pressed_signal(pressed);
                let mut body = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .bind_base_style(visual, true, |v, s| s.gap(v.gap))
                    .cursor(disabled_prop.clone().map(|d| {
                        if d {
                            Cursor::NotAllowed
                        } else {
                            Cursor::Pointer
                        }
                    }))
                    .role(Role::Button)
                    .label(self.label.clone())
                    .disabled(disabled_prop.clone())
                    .tab_stop(disabled_prop.clone().map(|d| !d))
                    .when_some(self.focus_handle, |d, handle| d.track_focus(handle))
                    .selected(selected_sig)
                    .when(is_selectable, |d| {
                        d.checked(Property::from_signal(selected_sig, |&s| Checked::from(s)))
                    })
                    .on_hover(move |entered, cx| cx.set(hovered, entered))
                    .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                    .pressable(press);
                if let Some(icon) = icon_el {
                    body = body.child(icon);
                }
                body = body.child(label_el);
                root = root
                    .role(Role::Group)
                    .label(self.label)
                    .child(body)
                    .when_some(close_btn_el, |d, btn| d.child(btn));
            } else {
                let press = Pressable::new(move |cx| activate(cx)).pressed_signal(pressed);
                root = root
                    .cursor(disabled_prop.clone().map(|d| {
                        if d {
                            Cursor::NotAllowed
                        } else {
                            Cursor::Pointer
                        }
                    }))
                    .role(Role::Button)
                    .label(self.label)
                    .disabled(disabled_prop.clone())
                    .tab_stop(disabled_prop.map(|d| !d))
                    .when_some(self.focus_handle, |d, handle| d.track_focus(handle))
                    .selected(selected_sig)
                    .when(is_selectable, |d| {
                        d.checked(Property::from_signal(selected_sig, |&s| Checked::from(s)))
                    })
                    .on_hover(move |entered, cx| cx.set(hovered, entered))
                    .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                    .pressable(press);
                if let Some(icon) = icon_el {
                    root = root.child(icon);
                }
                root = root.child(label_el);
            }
        } else {
            root = root.role(Role::Group).label(self.label);
            if let Some(icon) = icon_el {
                root = root.child(icon);
            }
            root = root
                .child(label_el)
                .when_some(close_btn_el, |d, btn| d.child(btn));
        }

        if let Some(decorator) = self.decorator {
            root = decorator(root, state_sig, visual, cx);
        }
        root.style().refine(&self.user_style);
        root
    }
}
