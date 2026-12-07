//! Accessible horizontal [`Tabs`] and [`Tab`] navigation widget with roving focus,
//! automatic or manual activation, and retained panels.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, IntoElement, Length, Pixels, Pressable,
    ReadContext, Render, Rgba, RovingFocus, RovingItem, RovingOrientation, SemanticHandle,
    SharedString, Signal, Styled, Transition, TransitionProperty, div,
    layout::Size,
    px, rgb,
    semantics::{Orientation, Role},
    style::{Background, BorderStyle, Cursor, Display, Property},
    text,
};

use super::shared::{
    IntoSelectionValue, PatchValidationCache, SelectionValue, build_resolve_context,
    build_state_selector, focus_ring, key_context, read_dynamic_style, resolve_material_mode,
    resolve_with_layers, resolved_color, resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    icon::{IconContext, IconSource},
    style::{MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;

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

/// Sub-part selectors exposed by [`Tabs`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabsPart {
    /// Horizontal tab list bar container (`Role::TabList`).
    List,
    /// Individual clickable tab trigger (`Role::Tab`).
    Tab,
    /// Active bottom underline indicator bar.
    Indicator,
    /// Optional leading icon inside a tab trigger.
    Icon,
    /// Content panel container (`Role::TabPanel`).
    Panel,
}

impl Part for TabsPart {
    fn name(&self) -> &str {
        match self {
            Self::List => "list",
            Self::Tab => "tab",
            Self::Indicator => "indicator",
            Self::Icon => "icon",
            Self::Panel => "panel",
        }
    }
}

#[derive(Clone)]
struct TabsStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

#[derive(Clone, Debug, PartialEq)]
struct TabsChromeVisual {
    root_gap: AbsoluteLength,
    list_gap: AbsoluteLength,
    list_divider: Rgba,
    panel_padding: AbsoluteLength,
    panel_radius: AbsoluteLength,
    panel_bg: Fill,
    panel_border_width: AbsoluteLength,
    panel_border_style: BorderStyle,
    panel_border_color: Rgba,
    panel_fg: Rgba,
    panel_font_size: AbsoluteLength,
}

impl TabsChromeVisual {
    fn error_fallback() -> Self {
        Self {
            root_gap: px(12.0).into(),
            list_gap: px(4.0).into(),
            list_divider: rgb(0xe7e9ee),
            panel_padding: px(16.0).into(),
            panel_radius: px(8.0).into(),
            panel_bg: Fill::Solid(rgb(0xffffff)),
            panel_border_width: px(1.0).into(),
            panel_border_style: BorderStyle::Solid,
            panel_border_color: rgb(0xe7e9ee),
            panel_fg: rgb(0x202126),
            panel_font_size: px(14.0).into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TabTriggerVisual {
    height: Length,
    padding_x: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    opacity: f32,
    indicator_height: Length,
    indicator_radius: AbsoluteLength,
    indicator_bg: Fill,
    icon_size: Length,
    icon_fg: Rgba,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    cursor: Cursor,
    touch_min_target: Pixels,
}

impl TabTriggerVisual {
    fn error_fallback() -> Self {
        Self {
            height: px(38.0).into(),
            padding_x: px(14.0).into(),
            gap: px(8.0).into(),
            radius: px(8.0).into(),
            bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            fg: rgb(0xb91c1c),
            font_size: px(14.0).into(),
            font_weight: 500,
            opacity: 1.0,
            indicator_height: px(2.5).into(),
            indicator_radius: px(999.0).into(),
            indicator_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            icon_size: px(15.0).into(),
            icon_fg: rgb(0xb91c1c),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            cursor: Cursor::Default,
            touch_min_target: px(44.0),
        }
    }
}

fn tabs_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(8.0))
                .part(PartName("tab".into()), |s| {
                    s.h(px(32.0)).px(px(10.0)).gap(px(6.0)).text_size(px(12.5))
                })
                .part(PartName("icon".into()), |s| s.w(px(13.0)).h(px(13.0)))
                .part(PartName("panel".into()), |s| s.p(px(12.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(16.0))
                .part(PartName("tab".into()), |s| {
                    s.h(px(44.0)).px(px(18.0)).gap(px(10.0)).text_size(px(15.5))
                })
                .part(PartName("icon".into()), |s| s.w(px(17.0)).h(px(17.0)))
                .part(PartName("panel".into()), |s| s.p(px(20.0))),
        ),
    }
}

fn compute_tabs_chrome(r: &ReadContext<'_>, cfg: &TabsStyleConfig) -> Result<TabsChromeVisual> {
    let state = r.read(cfg.runtime.state_signal())?;
    let material_mode = resolve_material_mode(r, cfg.runtime, cfg.material_pref)?;
    let dynamic_style = read_dynamic_style(r, cfg.dynamic_patch)?;

    let build = || -> std::result::Result<TabsChromeVisual, StyleError> {
        let recipe = state.styles.recipe("tabs")?;
        let part_names = ["list", "tab", "indicator", "icon", "panel"];
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new("tabs.parts", "unsupported tabs part"));
        }

        let context = build_resolve_context(state, &cfg.ancestor_scopes, &cfg.instance_scopes)?;
        cfg.validation_cache.validate(
            state.revision,
            &cfg.instance_patch,
            &context,
            &part_names,
        )?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, &part_names)?;
        }

        let states = build_state_selector(false, false, false, false, false, false);
        let variant = cfg.variant.as_deref();
        let size_layer = cfg.size_layer.as_ref();
        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let list = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("list"),
        )?;
        let panel = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("panel"),
        )?;

        let root_fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
        let root_font_size = resolved_px(&root.font_size, 14.0);
        let panel_bg = if let Some(grad) = &panel.background_gradient {
            Fill::Gradient(grad.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(
                &panel.background,
                Rgba::new(255, 255, 255, 255),
            ))
        };

        Ok(TabsChromeVisual {
            root_gap: resolved_px(&root.gap, 12.0).into(),
            list_gap: resolved_px(&list.gap, 4.0).into(),
            list_divider: resolved_color(&list.border_color, Rgba::new(231, 233, 238, 255)),
            panel_padding: resolved_px(&panel.padding_top, 16.0).into(),
            panel_radius: resolved_px(&panel.radius, 8.0).into(),
            panel_bg,
            panel_border_width: resolved_px(&panel.border_width, 1.0).into(),
            panel_border_style: panel.border_style.unwrap_or(BorderStyle::Solid),
            panel_border_color: resolved_color(&panel.border_color, Rgba::new(231, 233, 238, 255)),
            panel_fg: resolved_color(&panel.foreground, root_fg),
            panel_font_size: resolved_px(&panel.font_size, root_font_size.get()).into(),
        })
    };

    Ok(build().unwrap_or_else(|err| {
        log::warn!("Tabs style error: {err}");
        TabsChromeVisual::error_fallback()
    }))
}

fn compute_tab_trigger(
    r: &ReadContext<'_>,
    cfg: &TabsStyleConfig,
    disabled_sig: Signal<bool>,
    selected_sig: Signal<bool>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
) -> Result<TabTriggerVisual> {
    let state = r.read(cfg.runtime.state_signal())?;
    let disabled = *r.read(disabled_sig)?;
    let selected = *r.read(selected_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let material_mode = resolve_material_mode(r, cfg.runtime, cfg.material_pref)?;
    let dynamic_style = read_dynamic_style(r, cfg.dynamic_patch)?;

    let build = || -> std::result::Result<TabTriggerVisual, StyleError> {
        let recipe = state.styles.recipe("tabs")?;
        let context = build_resolve_context(state, &cfg.ancestor_scopes, &cfg.instance_scopes)?;
        let states = build_state_selector(
            disabled,
            is_hovered,
            is_pressed,
            is_focus_visible,
            selected,
            false,
        );

        let variant = cfg.variant.as_deref();
        let size_layer = cfg.size_layer.as_ref();
        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let tab = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("tab"),
        )?;
        let indicator = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("indicator"),
        )?;
        let icon = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            &cfg.instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("icon"),
        )?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let root_fg = resolved_color(&root.foreground, Rgba::new(32, 33, 38, 255));
        let fg = resolved_color(&tab.foreground, root_fg);
        let root_font_size = resolved_px(&root.font_size, 14.0);
        let root_font_weight = root.font_weight.unwrap_or(500);

        let tab_bg = if let Some(grad) = &tab.background_gradient {
            Fill::Gradient(grad.to_solor(0.0))
        } else {
            Fill::Solid(resolved_color(&tab.background, transparent))
        };

        let indicator_bg = if selected {
            if let Some(grad) = &indicator.background_gradient {
                Fill::Gradient(grad.to_solor(0.0))
            } else {
                Fill::Solid(resolved_color(
                    &indicator.background,
                    Rgba::new(22, 119, 255, 255),
                ))
            }
        } else {
            Fill::Solid(transparent)
        };

        let icon_extent = match icon.width {
            Resolved::Value(v) => v,
            _ => px(15.0),
        };
        let (outline_style, outline_width, outline_offset, outline_color) =
            focus_ring(is_focus_visible, disabled, &tab.focus_ring_color);

        Ok(TabTriggerVisual {
            height: Length::from(resolved_px(&tab.height, 38.0)),
            padding_x: resolved_px(&tab.padding_left, 14.0).into(),
            gap: resolved_px(&tab.gap, 8.0).into(),
            radius: resolved_px(&tab.radius, 8.0).into(),
            bg: tab_bg,
            fg,
            font_size: resolved_px(&tab.font_size, root_font_size.get()).into(),
            font_weight: tab.font_weight.unwrap_or(root_font_weight),
            opacity: resolved_opacity(&tab.opacity, 1.0),
            indicator_height: Length::from(resolved_px(&indicator.height, 2.5)),
            indicator_radius: resolved_px(&indicator.radius, 999.0).into(),
            indicator_bg,
            icon_size: Length::from(icon_extent),
            icon_fg: resolved_color(&icon.foreground, fg),
            outline_style,
            outline_width,
            outline_offset,
            outline_color,
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
            touch_min_target: state.touch_min_target,
        })
    };

    Ok(build().unwrap_or_else(|_| TabTriggerVisual::error_fallback()))
}

/// Accessible horizontal tab strip and retained content panel container.
pub struct Tabs {
    tabs: Vec<Tab>,
    selected: SelectionValue,
    manual_activation: bool,
    accessible_label: Option<Property<SharedString>>,
    on_change: Option<ChangeCallback>,
    variant: Option<String>,
    size: Option<ControlSize>,
    focus_handles: Vec<Option<FocusHandle>>,
    transition_duration: Duration,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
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
            size: None,
            focus_handles,
            transition_duration: Duration::from_millis(140),
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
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

    /// Selects a named recipe variant.
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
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

    /// Pins this tabs control to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this tabs control's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "tabs",
            &["list", "tab", "indicator", "icon", "panel"],
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Tabs {
    type Part = TabsPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Tabs {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let cfg = Rc::new(TabsStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(tabs_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });

        let selected_prop = self.selected;
        let selected_sig = cx
            .derived(move |r| selected_prop.read(r))
            .expect("tabs selected signal");

        let chrome = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                move |r| compute_tabs_chrome(r, &cfg)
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
                if !already && let Some(cb) = &on_change {
                    cb(val.clone(), cx)?;
                }
                Ok(())
            }
        })
        .orientation(RovingOrientation::Horizontal)
        .loop_navigation(true)
        .home_end(true);

        let initial_reduced_motion = cx
            .read(runtime.state_signal())
            .map(|s| s.reduced_motion)
            .unwrap_or(false);
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();

        let mut list = div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .gap(Property::from_signal(chrome, |c| c.list_gap))
            .border_b(px(1.0))
            .border_bottom_style(BorderStyle::Solid)
            .border_bottom_color(Property::from_signal(chrome, |c| c.list_divider))
            .role(Role::TabList)
            .orientation(Orientation::Horizontal);

        if let Some(a11y_label) = self.accessible_label {
            list = list.label(a11y_label);
        }

        let mut panels: Vec<solor::Div> = Vec::new();

        for (index, tab) in self.tabs.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let tab_value = tab.value;
            let tab_disabled = tab.disabled;
            let item_disabled_prop: Property<bool> = tab_disabled.into();
            let item_disabled_sig = cx.signal(tab_disabled);

            let is_selected = cx
                .derived({
                    let tab_value = tab_value.clone();
                    move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&tab_value))
                })
                .expect("tab selected signal");

            let visual = cx
                .derived({
                    let cfg = Rc::clone(&cfg);
                    move |r| {
                        compute_tab_trigger(
                            r,
                            &cfg,
                            item_disabled_sig,
                            is_selected,
                            hovered,
                            pressed,
                            focus_visible,
                        )
                    }
                })
                .expect("tab trigger visual signal");

            let initial_touch = cx
                .read(visual)
                .map(|v| v.touch_min_target)
                .unwrap_or_else(|_| px(44.0));

            let tab_sem = SemanticHandle::new();
            let panel_sem = tab.panel.as_ref().map(|_| SemanticHandle::new());

            let press_behavior = Pressable::new({
                let on_change = on_change.clone();
                let tab_value = tab_value.clone();
                move |cx| {
                    if tab_disabled {
                        return Ok(());
                    }
                    cx.set(focused_index, index)?;
                    let already = cx.read(selected_sig)?.as_ref() == Some(&tab_value);
                    if !already && let Some(cb) = &on_change {
                        cb(tab_value.clone(), cx)?;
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
                .h(Property::from_signal(visual, |v| v.height))
                .pl(Property::from_signal(visual, |v| v.padding_x))
                .pr(Property::from_signal(visual, |v| v.padding_x))
                .gap(Property::from_signal(visual, |v| v.gap))
                .rounded(Property::from_signal(visual, |v| v.radius))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.bg.clone())
                }))
                .transition([TransitionProperty::BackgroundColor], timing);

            if let Some(icon) = tab.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.icon_fg))
                    .expect("tab icon_fg");
                let icon_cx = IconContext {
                    size: Property::from_signal(visual, |v| v.icon_size),
                    color: icon_fg,
                };
                row = row.child(icon.render(&icon_cx, cx));
            }

            row = row.child(
                text(tab.label.clone())
                    .whitespace_nowrap()
                    .text_color(Property::from_signal(visual, |v| v.fg))
                    .text_size(Property::from_signal(visual, |v| v.font_size))
                    .font_weight(Property::from_signal(visual, |v| v.font_weight)),
            );

            let indicator_bar = div()
                .w_full()
                .h(Property::from_signal(visual, |v| v.indicator_height))
                .rounded(Property::from_signal(visual, |v| v.indicator_radius))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.indicator_bg.clone())
                }))
                .transition([TransitionProperty::BackgroundColor], timing);

            let mut trigger = div()
                .flex()
                .flex_col()
                .items_stretch()
                .flex_shrink(0.0)
                .opacity(Property::from_signal(visual, |v| v.opacity))
                .outline_style(Property::from_signal(visual, |v| v.outline_style))
                .outline_width(Property::from_signal(visual, |v| v.outline_width))
                .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
                .outline_color(Property::from_signal(visual, |v| v.outline_color))
                .cursor(Property::from_signal(visual, |v| v.cursor))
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
                    .p(Property::from_signal(chrome, |c| c.panel_padding))
                    .rounded(Property::from_signal(chrome, |c| c.panel_radius))
                    .bg(Property::from_signal(chrome, |c| {
                        Background::Fixed(c.panel_bg.clone())
                    }))
                    .border(Property::from_signal(chrome, |c| c.panel_border_width))
                    .border_style(Property::from_signal(chrome, |c| c.panel_border_style))
                    .border_color(Property::from_signal(chrome, |c| c.panel_border_color))
                    .text_color(Property::from_signal(chrome, |c| c.panel_fg))
                    .text_size(Property::from_signal(chrome, |c| c.panel_font_size))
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
            .gap(Property::from_signal(chrome, |c| c.root_gap))
            .child(list);

        for panel in panels {
            container = container.child(panel);
        }

        container
    }
}
