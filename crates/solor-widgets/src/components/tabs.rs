//! Accessible horizontal [`Tabs`] and [`Tab`] navigation widget with roving focus,
//! automatic or manual activation, and retained panels.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation};
use anyhow::Result;
use solor::{
    AnyElement, Context, Div, Fill, FocusHandle, IntoElement, Length, ReadContext, Render,
    SemanticHandle, SharedString, Styled, Transition, TransitionProperty, div,
    layout::Size,
    px,
    semantics::{Orientation, Role},
    style::{Background, BorderStyle, Display, Property, StyleRefinement},
    text,
};

use super::{
    interaction::LazyFeedback,
    shared::{ActiveIndicatorMotion, IntoSelectionValue, SelectionValue, key_context},
};
use crate::{
    appearance::{
        TabItemState, TabItemStyle, TabsSpec, TabsStyle, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type TabsStyleFn = Rc<dyn Fn(&mut TabsStyle)>;
type TabItemStyleFn = Rc<dyn Fn(&mut TabItemStyle, TabItemState)>;
type TabItemStyleCxFn = Rc<dyn Fn(&mut TabItemStyle, TabItemState, &ReadContext<'_>) -> Result<()>>;
type TabsDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

/// Single tab entry with an optional retained panel element.
pub struct Tab {
    /// Unique identifier emitted when this tab is selected.
    pub value: SharedString,
    /// Visible and accessible label for the tab trigger.
    pub label: SharedString,
    /// Optional leading icon displayed before the tab label.
    pub icon: Option<IconSource>,
    /// Disables interaction and navigation for this tab.
    pub disabled: bool,
    panel: Option<AnyElement>,
}

impl Tab {
    /// Creates an enabled tab entry with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            icon: None,
            disabled: false,
            panel: None,
        }
    }

    /// Places a leading icon before [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this individual tab as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Attaches a retained panel element shown when this tab is active.
    ///
    /// Inactive panels are hidden with `Display::None`, preserving their mounted state
    /// without layout or paint work.
    pub fn panel(mut self, panel: impl IntoElement) -> Self {
        self.panel = Some(panel.into_element());
        self
    }
}

/// Accessible horizontal tab strip and retained content panel container.
pub struct Tabs {
    tabs: Vec<Tab>,
    selected: SelectionValue,
    manual_activation: bool,
    accessible_label: Option<Property<SharedString>>,
    on_change: Option<ChangeCallback>,
    variant: Option<String>,
    size: ControlSize,
    focus_handles: Vec<Option<FocusHandle>>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    chrome_override: Option<TabsStyleFn>,
    item_override: Option<TabItemStyleFn>,
    item_cx_override: Option<TabItemStyleCxFn>,
    decorator: Option<TabsDecoratorFn>,
}

impl Tabs {
    /// Creates a tab navigation container displaying `tabs` bound to `selected`.
    pub fn new(tabs: impl IntoIterator<Item = Tab>, selected: impl IntoSelectionValue) -> Self {
        let tabs: Vec<Tab> = tabs.into_iter().collect();
        let focus_handles = vec![None; tabs.len()];
        Self {
            tabs,
            selected: selected.into_selection_value(),
            manual_activation: false,
            accessible_label: None,
            on_change: None,
            variant: None,
            size: ControlSize::Md,
            focus_handles,
            transition_duration: Duration::from_millis(140),
            theme: None,
            user_style: StyleRefinement::default(),
            chrome_override: None,
            item_override: None,
            item_cx_override: None,
            decorator: None,
        }
    }

    /// Sets the callback invoked when a tab is activated.
    pub fn on_change(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Controls whether arrow keys only move focus (`true`) or immediately select (`false`, default).
    ///
    /// When `true`, `Space`, `Enter`, pointer click, or semantic `Click` activates the focused tab.
    pub fn manual_activation(mut self, manual: bool) -> Self {
        self.manual_activation = manual;
        self
    }

    /// Sets the accessible label on the [`Role::TabList`] bar.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Selects a named variant (`"underline"`, `"pill"`, or custom).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Attaches an explicit [`FocusHandle`] for a specific tab index.
    pub fn option_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the transition duration (`Duration::ZERO` disables transitions).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the container and panel [`TabsStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut TabsStyle) + 'static) -> Self {
        self.chrome_override = Some(Rc::new(f));
        self
    }

    /// Customizes each tab trigger's [`TabItemStyle`] based on its live [`TabItemState`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut TabItemStyle, TabItemState) + 'static,
    ) -> Self {
        self.item_override = Some(Rc::new(f));
        self
    }

    /// Customizes each tab trigger's [`TabItemStyle`] with reactive [`ReadContext`] access.
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut TabItemStyle, TabItemState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.item_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the tabs root [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Tabs {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Tabs {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let size = self.size;
        let chrome_override = self.chrome_override;
        let item_override = self.item_override;
        let item_cx_override = self.item_cx_override;

        let selected_prop = self.selected;
        let selected_writer = selected_prop.clone();
        let selected_sig = cx
            .derived(move |r| selected_prop.read(r))
            .expect("tabs selected signal");

        let chrome = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let spec = TabsSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let mut resolved = match theme_runtime {
                        Some(rt) => r.read(rt.state_signal())?.theme.tabs_style(spec),
                        None => TabsStyle::unstyled(spec),
                    };
                    if let Some(f) = &chrome_override {
                        f(&mut resolved);
                    }
                    Ok(resolved)
                }
            })
            .expect("tabs chrome visual signal");

        let tab_meta: Rc<[(SharedString, bool)]> = self
            .tabs
            .iter()
            .map(|tab| (tab.value.clone(), tab.disabled))
            .collect();

        let first_enabled = self.tabs.iter().position(|tab| !tab.disabled).unwrap_or(0);
        let initial_focused = cx
            .read(selected_sig)
            .ok()
            .and_then(|sel| {
                sel.as_ref()
                    .and_then(|val| tab_meta.iter().position(|(v, dis)| !*dis && v == val))
            })
            .unwrap_or(first_enabled);
        let focused_index = cx.signal(initial_focused);

        let manual = self.manual_activation;
        let effective_active = cx
            .derived({
                let tab_meta = Rc::clone(&tab_meta);
                move |r| {
                    if !manual {
                        let current = r.read(selected_sig)?;
                        if let Some(val) = current.as_ref()
                            && let Some(idx) =
                                tab_meta.iter().position(|(v, dis)| !*dis && v == val)
                        {
                            return Ok(idx);
                        }
                    }
                    let fb = *r.read(focused_index)?;
                    if tab_meta.get(fb).is_some_and(|(_, dis)| !*dis) {
                        return Ok(fb);
                    }
                    Ok(tab_meta.iter().position(|(_, dis)| !*dis).unwrap_or(0))
                }
            })
            .expect("tabs effective active index signal");

        let on_change = self.on_change;
        let roving = RovingFocus::new(effective_active, {
            let tab_meta = Rc::clone(&tab_meta);
            let on_change = on_change.clone();
            let selected_writer = selected_writer.clone();
            move |target_index, cx| {
                cx.set(focused_index, target_index)?;
                if manual {
                    return Ok(());
                }
                let Some((val, tab_disabled)) = tab_meta.get(target_index) else {
                    return Ok(());
                };
                if *tab_disabled {
                    return Ok(());
                }
                let already = cx.read(selected_sig)?.as_ref() == Some(val);
                if !already {
                    selected_writer.write(Some(val.clone()), cx);
                    if let Some(cb) = &on_change {
                        cb(val.clone(), cx)?;
                    }
                }
                Ok(())
            }
        })
        .orientation(RovingOrientation::Horizontal)
        .loop_navigation(true)
        .home_end(true);

        let (initial_reduced_motion, initial_touch) = theme_runtime
            .and_then(|rt| {
                cx.read(rt.state_signal())
                    .ok()
                    .map(|s| (s.reduced_motion, s.touch_min_target))
            })
            .unwrap_or((false, px(44.0)));
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();
        let transition_duration = self.transition_duration;
        let animate_sig = cx
            .derived(move |r| {
                if transition_duration.is_zero() {
                    return Ok(false);
                }
                match theme_runtime {
                    Some(rt) => Ok(!r.read(rt.state_signal())?.reduced_motion),
                    None => Ok(true),
                }
            })
            .expect("tabs animate signal");

        let mut list = div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .bind_base_style(chrome, true, |c, s| {
                s.gap(c.list_gap)
                    .border_b(px(1.0))
                    .border_bottom_style(BorderStyle::Solid)
                    .border_bottom_color(c.list_divider)
            })
            .role(Role::TabList)
            .orientation(Orientation::Horizontal);

        if let Some(a11y_label) = self.accessible_label {
            list = list.label(a11y_label);
        }

        let mut panels: Vec<Div> = Vec::new();

        for (index, tab) in self.tabs.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let tab_value = tab.value;
            let tab_disabled = tab.disabled;
            let item_disabled_prop: Property<bool> = tab_disabled.into();

            let is_selected = cx
                .derived({
                    let tab_value = tab_value.clone();
                    move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&tab_value))
                })
                .expect("tab selected signal");

            let visual = cx
                .derived({
                    let variant = variant.clone();
                    let item_override = item_override.clone();
                    let item_cx_override = item_cx_override.clone();
                    move |r| {
                        let st = TabItemState {
                            selected: *r.read(is_selected)?,
                            hovered: !tab_disabled && *r.read(hovered)?,
                            pressed: !tab_disabled && *r.read(pressed)?,
                            focused: !tab_disabled && *r.read(focus_visible)?,
                            disabled: tab_disabled,
                        };
                        let spec = TabsSpec {
                            variant: variant.as_deref(),
                            size,
                        };
                        let (mut resolved, reduced) = match theme_runtime {
                            Some(rt) => {
                                let state = r.read(rt.state_signal())?;
                                (state.theme.tab_item_style(spec, st), state.reduced_motion)
                            }
                            None => (TabItemStyle::unstyled(spec, st), false),
                        };
                        if reduced {
                            resolved.feedback.animations_enabled = false;
                        }
                        if tab_disabled {
                            resolved.feedback.state_opacity = 0.0;
                            resolved.feedback.ripple = None;
                        }
                        if let Some(f) = &item_override {
                            f(&mut resolved, st);
                        }
                        if let Some(f) = &item_cx_override {
                            f(&mut resolved, st, r)?;
                        }
                        Ok(resolved)
                    }
                })
                .expect("tab trigger visual signal");

            let feedback = LazyFeedback::new(cx);

            let tab_sem = SemanticHandle::new();
            let panel_sem = tab.panel.as_ref().map(|_| SemanticHandle::new());

            let press_behavior = Pressable::new({
                let on_change = on_change.clone();
                let tab_value = tab_value.clone();
                let selected_writer = selected_writer.clone();
                move |cx| {
                    if tab_disabled {
                        return Ok(());
                    }
                    cx.set(focused_index, index)?;
                    let already = cx.read(selected_sig)?.as_ref() == Some(&tab_value);
                    if !already {
                        selected_writer.write(Some(tab_value.clone()), cx);
                        if let Some(cb) = &on_change {
                            cb(tab_value.clone(), cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .pressed_signal(pressed);

            let mut roving_item = RovingItem::new(index).disabled(item_disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .bind_base_style(visual, true, |v, s| {
                    s.h(v.height)
                        .px(v.padding_x)
                        .gap(v.gap)
                        .rounded(v.radius)
                        .bg(Background::Fixed(v.bg.clone()))
                })
                .transition([TransitionProperty::BackgroundColor], timing);

            row = feedback.attach(
                row,
                visual,
                |v| v.feedback,
                move |cx| Ok(*cx.read(pressed)?),
                cx,
            );

            if let Some(icon) = tab.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.icon_color))
                    .expect("tab icon_fg");
                let icon_cx = IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                    color: icon_fg,
                };
                row = row.child(icon.render(&icon_cx, cx));
            }

            row = row.child(text(tab.label.clone()).whitespace_nowrap().bind_base_style(
                visual,
                true,
                |v, s| {
                    s.text_color(v.fg)
                        .text_size(v.font_size)
                        .font_weight(v.font_weight)
                },
            ));

            let indicator_active = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(v.indicator_color.alpha > 0 && v.indicator_height.get() > 0.0)
                })
                .expect("tab indicator active");
            let last_ind_color = Rc::new(std::cell::Cell::new(
                cx.read(visual)
                    .map(|v| v.indicator_color)
                    .unwrap_or(solor::Rgba::new(0, 0, 0, 0)),
            ));
            let indicator_motion = ActiveIndicatorMotion::new(cx, indicator_active, animate_sig);

            let indicator_bar = div()
                .w_full()
                .overflow_hidden()
                .bind_base_style(visual, true, |v, s| s.h(v.indicator_height))
                .child(
                    div()
                        .w_full()
                        .h_full()
                        .bind_base_style(visual, true, move |v, s| {
                            let color = if v.indicator_color.alpha > 0 {
                                last_ind_color.set(v.indicator_color);
                                v.indicator_color
                            } else {
                                last_ind_color.get()
                            };
                            s.rounded(v.indicator_radius)
                                .bg(Background::Fixed(Fill::Solid(color)))
                        })
                        .opacity(indicator_motion.opacity())
                        .transform(indicator_motion.transform())
                        .on_frame_when(indicator_motion.needs_frame(), {
                            let motion = indicator_motion.clone();
                            move |now, cx| motion.step(now, cx)
                        }),
                );

            let mut trigger = div()
                .flex()
                .flex_col()
                .items_stretch()
                .flex_shrink(0.0)
                .bind_base_style(visual, false, |v, s| {
                    s.opacity(v.opacity)
                        .outline_style(v.focus_ring.style)
                        .outline_width(v.focus_ring.width)
                        .outline_offset(v.focus_ring.offset)
                        .outline_color(v.focus_ring.color)
                        .cursor(v.cursor)
                })
                .transition([TransitionProperty::Opacity], timing)
                .role(Role::Tab)
                .selected(Property::from_signal(is_selected, |s| *s))
                .label(tab.label)
                .track_semantics(tab_sem)
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .pressable(press_behavior)
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(visual)?.feedback;
                        feedback.begin(spec, Some(event.local_position()), cx)?;
                    }
                    Ok(())
                })
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false))
                .child(row)
                .child(indicator_bar);

            if let Some(p_sem) = panel_sem {
                trigger = trigger.controls(p_sem);
            }

            list = list.child(trigger);

            if let (Some(panel_el), Some(p_sem)) = (tab.panel, panel_sem) {
                let panel_node = div()
                    .w_full()
                    .flex_col()
                    .items_stretch()
                    .display(Property::from_signal(is_selected, |&s| {
                        if s { Display::Flex } else { Display::None }
                    }))
                    .bind_base_style(chrome, true, |c, s| {
                        s.p(c.panel_padding)
                            .rounded(c.panel_radius)
                            .bg(Background::Fixed(c.panel_bg.clone()))
                            .border(c.panel_border_width)
                            .border_style(if c.panel_border_width.get() > 0.0 {
                                c.panel_border_style
                            } else {
                                BorderStyle::None
                            })
                            .border_color(c.panel_border_color)
                    })
                    .text_color(Property::from_signal(chrome, |c| c.panel_fg))
                    .text_size(Property::from_signal(chrome, |c| {
                        solor::AbsoluteLength::from(c.panel_font_size)
                    }))
                    .role(Role::TabPanel)
                    .track_semantics(p_sem)
                    .labelled_by(tab_sem)
                    .child(panel_el);
                panels.push(panel_node);
            }
        }

        let mut container = div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .key_context(key_context::TABS)
            .bind_base_style(chrome, true, |c, s| s.gap(c.root_gap))
            .child(list);

        for panel in panels {
            container = container.child(panel);
        }

        if let Some(decorator) = self.decorator {
            container = decorator(container, cx);
        }
        container.style().refine(&self.user_style);
        container
    }
}
