//! Anchored dropdown (`DropdownMenu`) and right-click context (`ContextMenu`) menus with submenus.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AnchorHandle, AnchorOptions, AnyElement, Checked, Context, Div, Fill, FocusHandle, Instant,
    IntoElement, Length, Overlay, OverlayAlignment, OverlayPlacement, ParentElement, Pixels,
    ReadContext, Render, ScrollHandle, SharedString, Signal, StyleRefinement, Styled, Transition,
    TransitionProperty, component, div,
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    layout::{Origin, Size},
    percent,
    platform::SurfaceRect,
    px,
    semantics::{Role, SemanticActionKind},
    style::{Background, BorderStyle, Display, PointerEvents, Property, Transform},
    text,
};

use super::{
    Button, ThemedScrollbar,
    shared::{
        EntranceMotion, PopupMorphSpring, PopupMorphTarget, PopupOpeningMode, ShortcutHint,
        key_context, paint_morphed_surface_chrome, placement_entrance_transform,
        relative_trigger_box, stagger_item_reveal,
    },
};
use crate::{
    LazyFeedback,
    appearance::{
        FocusRingStyle, MenuItemState, MenuItemStyle, MenuOpeningMode, MenuSpec, MenuStyle,
        WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type ActionCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type IndexCallback = Rc<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;
type ToggleCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type CustomTriggerFn = Box<dyn FnOnce(MenuTrigger) -> AnyElement>;
type MenuStyleOverride = Rc<dyn Fn(&mut MenuStyle)>;
type MenuStyleCxOverride = Rc<dyn Fn(&mut MenuStyle, &ReadContext<'_>) -> Result<()>>;
type MenuItemStyleOverride = Rc<dyn Fn(&mut MenuItemStyle, MenuItemState)>;
type MenuItemStyleCxOverride =
    Rc<dyn Fn(&mut MenuItemStyle, MenuItemState, &ReadContext<'_>) -> Result<()>>;
type MenuDecorator = Rc<dyn Fn(Div, &mut Context<'_>) -> Div>;

const TYPEAHEAD_TIMEOUT: Duration = Duration::from_millis(600);

/// Keyboard navigation and command actions supported by [`DropdownMenu`] and [`ContextMenu`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuAction {
    /// Highlight the previous enabled item.
    Previous,
    /// Highlight the next enabled item.
    Next,
    /// Highlight the first enabled item.
    First,
    /// Highlight the last enabled item.
    Last,
    /// Open the highlighted submenu, if any.
    OpenSubmenu,
    /// Close the active submenu level.
    CloseSubmenu,
    /// Activate the highlighted item or open its submenu.
    Confirm,
    /// Dismiss the active menu level or entire menu stack.
    Dismiss,
}

fn default_menu_bindings() -> Vec<(Shortcut, MenuAction)> {
    vec![
        (Key::ArrowUp.into(), MenuAction::Previous),
        (Key::ArrowDown.into(), MenuAction::Next),
        (Key::Home.into(), MenuAction::First),
        (Key::End.into(), MenuAction::Last),
        (Key::ArrowRight.into(), MenuAction::OpenSubmenu),
        (Key::ArrowLeft.into(), MenuAction::CloseSubmenu),
        (Key::Enter.into(), MenuAction::Confirm),
        (Key::Space.into(), MenuAction::Confirm),
        (Key::Escape.into(), MenuAction::Dismiss),
    ]
}

#[derive(Clone)]
enum MenuItemKind {
    Action {
        label: Property<SharedString>,
        on_select: ActionCallback,
    },
    Checkbox {
        label: Property<SharedString>,
        checked: Property<bool>,
        on_toggle: ToggleCallback,
    },
    Radio {
        label: Property<SharedString>,
        selected: Property<bool>,
        on_select: ActionCallback,
    },
    Submenu {
        label: Property<SharedString>,
        items: Vec<MenuItem>,
    },
    Separator,
    Section(Property<SharedString>),
}

/// One entry inside a [`DropdownMenu`] or [`ContextMenu`].
#[derive(Clone)]
pub struct MenuItem {
    kind: MenuItemKind,
    icon: Option<IconSource>,
    shortcut: Option<ShortcutHint>,
    disabled: Property<bool>,
    destructive: bool,
    keep_open: bool,
}

impl MenuItem {
    /// Creates an actionable command item that runs `on_select` when activated.
    pub fn action(
        label: impl Into<Property<SharedString>>,
        on_select: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        Self {
            kind: MenuItemKind::Action {
                label: label.into(),
                on_select: Rc::new(on_select),
            },
            icon: None,
            shortcut: None,
            disabled: false.into(),
            destructive: false,
            keep_open: false,
        }
    }

    /// Creates a toggleable checkbox menu item bound to `checked`.
    pub fn checkbox(
        label: impl Into<Property<SharedString>>,
        checked: impl Into<Property<bool>>,
        on_toggle: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        Self {
            kind: MenuItemKind::Checkbox {
                label: label.into(),
                checked: checked.into(),
                on_toggle: Rc::new(on_toggle),
            },
            icon: None,
            shortcut: None,
            disabled: false.into(),
            destructive: false,
            keep_open: false,
        }
    }

    /// Creates a mutually exclusive radio menu item bound to `selected`.
    pub fn radio(
        label: impl Into<Property<SharedString>>,
        selected: impl Into<Property<bool>>,
        on_select: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        Self {
            kind: MenuItemKind::Radio {
                label: label.into(),
                selected: selected.into(),
                on_select: Rc::new(on_select),
            },
            icon: None,
            shortcut: None,
            disabled: false.into(),
            destructive: false,
            keep_open: false,
        }
    }

    /// Creates a nested submenu entry that expands `items` to the side.
    pub fn submenu(label: impl Into<Property<SharedString>>, items: Vec<MenuItem>) -> Self {
        Self {
            kind: MenuItemKind::Submenu {
                label: label.into(),
                items,
            },
            icon: None,
            shortcut: None,
            disabled: false.into(),
            destructive: false,
            keep_open: false,
        }
    }

    /// Creates a horizontal visual divider between menu groups.
    pub fn separator() -> Self {
        Self {
            kind: MenuItemKind::Separator,
            icon: None,
            shortcut: None,
            disabled: false.into(),
            destructive: false,
            keep_open: false,
        }
    }

    /// Creates a non-interactive section heading label.
    pub fn section(label: impl Into<Property<SharedString>>) -> Self {
        Self {
            kind: MenuItemKind::Section(label.into()),
            icon: None,
            shortcut: None,
            disabled: false.into(),
            destructive: false,
            keep_open: false,
        }
    }

    /// Sets an optional leading icon displayed before the item label.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets trailing shortcut hint text (for example `"Ctrl+S"` or `Key::S.with(Modifier::Secondary)`).
    pub fn shortcut(mut self, shortcut: impl Into<ShortcutHint>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Controls whether this item ignores pointer, keyboard, and semantic activation.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Marks this item as a destructive action.
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Keeps the menu open after activating this item (`false` by default).
    pub fn keep_open(mut self, keep_open: bool) -> Self {
        self.keep_open = keep_open;
        self
    }

    fn is_interactive(&self) -> bool {
        !matches!(
            self.kind,
            MenuItemKind::Separator | MenuItemKind::Section(_)
        )
    }

    fn has_indicator(&self) -> bool {
        matches!(
            self.kind,
            MenuItemKind::Checkbox { .. } | MenuItemKind::Radio { .. }
        )
    }

    fn label_prop(&self) -> Option<&Property<SharedString>> {
        match &self.kind {
            MenuItemKind::Action { label, .. }
            | MenuItemKind::Checkbox { label, .. }
            | MenuItemKind::Radio { label, .. }
            | MenuItemKind::Submenu { label, .. }
            | MenuItemKind::Section(label) => Some(label),
            MenuItemKind::Separator => None,
        }
    }
}

/// Handle passed to [`DropdownMenu::custom`] so custom triggers can inspect and control open state.
#[derive(Clone)]
pub struct MenuTrigger {
    effective_open: Signal<bool>,
    set_open: OpenChangeCallback,
}

impl MenuTrigger {
    /// Returns the reactive boolean signal indicating whether the menu is currently open.
    pub fn open(&self) -> Signal<bool> {
        self.effective_open
    }

    /// Opens the menu if closed or closes it if open.
    pub fn toggle(&self, cx: &mut Context<'_>) -> Result<()> {
        let cur = *cx.read(self.effective_open)?;
        (self.set_open)(!cur, cx)
    }

    /// Opens the menu.
    pub fn open_menu(&self, cx: &mut Context<'_>) -> Result<()> {
        (self.set_open)(true, cx)
    }

    /// Closes the menu.
    pub fn close(&self, cx: &mut Context<'_>) -> Result<()> {
        (self.set_open)(false, cx)
    }
}

#[derive(Clone)]
struct MenuStyleContext {
    theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_override: Option<MenuStyleOverride>,
    style_cx_override: Option<MenuStyleCxOverride>,
    item_style_override: Option<MenuItemStyleOverride>,
    item_style_cx_override: Option<MenuItemStyleCxOverride>,
    user_style: StyleRefinement,
    decorator: Option<MenuDecorator>,
    transition_duration: Duration,
}

#[derive(Clone, Debug, PartialEq)]
struct MenuPanelVisual {
    style: MenuStyle,
    focus_ring: FocusRingStyle,
    animations_enabled: bool,
}

impl MenuPanelVisual {
    fn row_reveal_bounds(&self, items: &[MenuItem], target_idx: usize) -> (Origin, Size) {
        let st = &self.style;
        let gap = st.gap.get();
        let item_h = st.item_min_height.get().max(0.0);
        let sep_h = st.separator_height.get() + 2.0 * st.separator_py.get();
        let sec_h = st.section_pt.get() + st.section_pb.get() + st.section_font_size.get() * 1.4;
        let mut y = st.padding.top.get();
        for (idx, item) in items.iter().enumerate() {
            let h = match item.kind {
                MenuItemKind::Separator => sep_h,
                MenuItemKind::Section(_) => sec_h,
                _ => item_h,
            };
            if idx == target_idx {
                return (
                    Origin {
                        x: px(0.0),
                        y: px(y),
                    },
                    Size {
                        width: px(180.0),
                        height: px(h),
                    },
                );
            }
            y += h + gap;
        }
        (
            Origin {
                x: px(0.0),
                y: px(y),
            },
            Size {
                width: px(180.0),
                height: px(item_h),
            },
        )
    }
}

fn compute_panel_visual(
    r: &ReadContext<'_>,
    style_cx: &MenuStyleContext,
    focus_visible: Signal<bool>,
) -> anyhow::Result<MenuPanelVisual> {
    let is_focus_visible = *r.read(focus_visible)?;
    let spec = MenuSpec {
        variant: style_cx.variant.as_deref(),
        size: style_cx.size,
    };
    let (mut style, reduced) = match style_cx.theme {
        Some(rt) => {
            let state = r.read(rt.state_signal())?;
            (state.theme.menu_style(spec), state.reduced_motion)
        }
        None => (MenuStyle::unstyled(spec), false),
    };
    if let Some(f) = &style_cx.style_override {
        f(&mut style);
    }
    if let Some(f) = &style_cx.style_cx_override {
        f(&mut style, r)?;
    }
    let focus_ring = if is_focus_visible {
        style.focus_ring
    } else {
        FocusRingStyle::NONE
    };
    Ok(MenuPanelVisual {
        style,
        focus_ring,
        animations_enabled: !reduced && !style_cx.transition_duration.is_zero(),
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_item_visual(
    r: &ReadContext<'_>,
    style_cx: &MenuStyleContext,
    idx: usize,
    destructive: bool,
    disabled_prop: &Property<bool>,
    selected_prop: Option<&Property<bool>>,
    highlighted: Signal<Option<usize>>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
) -> anyhow::Result<MenuItemStyle> {
    let disabled = r.read_prop(disabled_prop)?;
    let selected = match selected_prop {
        Some(prop) => r.read_prop(prop)?,
        None => false,
    };
    let is_highlighted = !disabled && *r.read(highlighted)? == Some(idx);
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_pressed = !disabled && *r.read(pressed)?;
    let spec = MenuSpec {
        variant: style_cx.variant.as_deref(),
        size: style_cx.size,
    };
    let st = MenuItemState {
        selected,
        highlighted: is_highlighted,
        hovered: is_hovered,
        pressed: is_pressed,
        focused: false,
        disabled,
        destructive,
    };
    let (mut resolved, reduced) = match style_cx.theme {
        Some(rt) => {
            let state = r.read(rt.state_signal())?;
            (state.theme.menu_item_style(spec, st), state.reduced_motion)
        }
        None => (MenuItemStyle::unstyled(spec, st), false),
    };
    if reduced {
        resolved.feedback.animations_enabled = false;
    }
    if disabled {
        resolved.feedback.state_opacity = 0.0;
        resolved.feedback.ripple = None;
    }
    if let Some(f) = &style_cx.item_style_override {
        f(&mut resolved, st);
    }
    if let Some(f) = &style_cx.item_style_cx_override {
        f(&mut resolved, st, r)?;
    }
    Ok(resolved)
}

fn is_item_enabled(item: &MenuItem, cx: &Context<'_>) -> Result<bool> {
    Ok(item.is_interactive() && !item.disabled.read_in(cx)?)
}

fn find_enabled(
    items: &[MenuItem],
    start: usize,
    forward: bool,
    cx: &Context<'_>,
) -> Result<Option<usize>> {
    if items.is_empty() {
        return Ok(None);
    }
    if forward {
        for (idx, item) in items.iter().enumerate().skip(start) {
            if is_item_enabled(item, cx)? {
                return Ok(Some(idx));
            }
        }
    } else {
        for idx in (0..=start.min(items.len() - 1)).rev() {
            if is_item_enabled(&items[idx], cx)? {
                return Ok(Some(idx));
            }
        }
    }
    Ok(None)
}

fn step_enabled(
    items: &[MenuItem],
    current: Option<usize>,
    delta: isize,
    cx: &Context<'_>,
) -> Result<Option<usize>> {
    if items.is_empty() {
        return Ok(None);
    }
    match (current, delta >= 0) {
        (None, true) => find_enabled(items, 0, true, cx),
        (None, false) => find_enabled(items, items.len() - 1, false, cx),
        (Some(idx), true) => {
            Ok(
                find_enabled(items, idx.saturating_add(1).min(items.len()), true, cx)?
                    .or(Some(idx)),
            )
        }
        (Some(0), false) => Ok(Some(0)),
        (Some(idx), false) => Ok(find_enabled(items, idx - 1, false, cx)?.or(Some(idx))),
    }
}

#[derive(Default)]
struct TypeaheadState {
    query: String,
    last_key: Option<Instant>,
}

impl TypeaheadState {
    fn push_and_find(
        &mut self,
        ch: char,
        items: &[MenuItem],
        current: Option<usize>,
        cx: &Context<'_>,
    ) -> Result<Option<usize>> {
        if items.is_empty() {
            return Ok(None);
        }
        let now = Instant::now();
        if let Some(previous) = self.last_key.replace(now)
            && now.saturating_duration_since(previous) > TYPEAHEAD_TIMEOUT
        {
            self.query.clear();
        }
        for lower in ch.to_lowercase() {
            self.query.push(lower);
        }

        let start = current.map_or(0, |idx| (idx + 1) % items.len());
        let matches_query = |item: &MenuItem, needle: &str| -> Result<bool> {
            if !is_item_enabled(item, cx)? {
                return Ok(false);
            }
            let Some(label_prop) = item.label_prop() else {
                return Ok(false);
            };
            let label = label_prop.read_in(cx)?;
            Ok(label.to_lowercase().starts_with(needle))
        };

        for offset in 0..items.len() {
            let idx = (start + offset) % items.len();
            if matches_query(&items[idx], &self.query)? {
                return Ok(Some(idx));
            }
        }

        if self.query.chars().count() > 1
            && self
                .query
                .chars()
                .all(|c| c == self.query.chars().next().unwrap())
        {
            self.query = ch.to_lowercase().collect();
            for offset in 0..items.len() {
                let idx = (start + offset) % items.len();
                if matches_query(&items[idx], &self.query)? {
                    return Ok(Some(idx));
                }
            }
        }
        Ok(None)
    }
}

#[derive(Clone)]
struct MenuConfig {
    items: Vec<MenuItem>,
    max_height: Pixels,
    disabled: Property<bool>,
    open: Option<Signal<bool>>,
    on_open_change: Option<OpenChangeCallback>,
    size: ControlSize,
    variant: Option<String>,
    icons: WidgetIcons,
    accessible_label: Option<Property<SharedString>>,
    key_bindings: Vec<(Shortcut, MenuAction)>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<MenuStyleOverride>,
    style_cx_override: Option<MenuStyleCxOverride>,
    item_style_override: Option<MenuItemStyleOverride>,
    item_style_cx_override: Option<MenuItemStyleCxOverride>,
    decorator: Option<MenuDecorator>,
    transition_duration: Duration,
}

impl MenuConfig {
    fn new(items: Vec<MenuItem>) -> Self {
        Self {
            items,
            max_height: px(320.0),
            disabled: false.into(),
            open: None,
            on_open_change: None,
            size: ControlSize::Md,
            variant: None,
            icons: WidgetIcons::default(),
            accessible_label: None,
            key_bindings: default_menu_bindings(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            item_style_override: None,
            item_style_cx_override: None,
            decorator: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    fn style_context(&self, theme: Option<WidgetThemeRuntime>) -> MenuStyleContext {
        MenuStyleContext {
            theme,
            variant: self.variant.clone(),
            size: self.size,
            style_override: self.style_override.clone(),
            style_cx_override: self.style_cx_override.clone(),
            item_style_override: self.item_style_override.clone(),
            item_style_cx_override: self.item_style_cx_override.clone(),
            user_style: self.user_style.clone(),
            decorator: self.decorator.clone(),
            transition_duration: self.transition_duration,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_menu_panel(
    items: Rc<[MenuItem]>,
    style_cx: Rc<MenuStyleContext>,
    resolved_icons: WidgetIcons,
    max_height: Pixels,
    panel_label: Property<SharedString>,
    placement: OverlayPlacement,
    alignment: OverlayAlignment,
    opening_mode: PopupOpeningMode,
    trigger_bounds: Rc<Cell<Option<SurfaceRect>>>,
    trigger_fx: Option<Signal<(f32, f32, f32)>>,
    is_submenu: bool,
    open_state: Option<(Signal<bool>, Signal<bool>)>,
    key_bindings: Rc<[(Shortcut, MenuAction)]>,
    close_self: ActionCallback,
    close_all: ActionCallback,
    cx: &mut Context<'_>,
) -> AnyElement {
    let highlighted = cx.signal(None::<usize>);
    let open_submenu = cx.signal(None::<usize>);
    let focus_visible = cx.signal(false);
    let scroll_handle = ScrollHandle::new();
    let typeahead = Rc::new(RefCell::new(TypeaheadState::default()));

    if is_submenu && let Ok(Some(first)) = find_enabled(&items, 0, true, cx) {
        let _ = cx.set(highlighted, Some(first));
    }

    let panel_visual = cx
        .derived({
            let style_cx = Rc::clone(&style_cx);
            move |r| compute_panel_visual(r, &style_cx, focus_visible)
        })
        .expect("menu panel visual");

    let has_indicators = items.iter().any(MenuItem::has_indicator);
    let has_icons = items.iter().any(|item| item.icon.is_some());
    let has_dual_leading = items
        .iter()
        .any(|item| item.has_indicator() && item.icon.is_some());

    let reveal_index = {
        let items = Rc::clone(&items);
        let scroll_handle = scroll_handle.clone();
        move |idx: usize, cx: &Context<'_>| -> Result<()> {
            let pv = cx.read(panel_visual)?;
            let (origin, size) = pv.row_reveal_bounds(&items, idx);
            scroll_handle.scroll_to_reveal(origin, size)
        }
    };

    let activate_index: IndexCallback = {
        let items = Rc::clone(&items);
        let close_all = Rc::clone(&close_all);
        Rc::new(move |idx: usize, cx: &mut Context<'_>| -> Result<()> {
            let Some(item) = items.get(idx) else {
                return Ok(());
            };
            if !item.is_interactive() || item.disabled.read_in(cx)? {
                return Ok(());
            }
            match &item.kind {
                MenuItemKind::Action { on_select, .. } => {
                    on_select(cx)?;
                    if !item.keep_open {
                        close_all(cx)?;
                    }
                }
                MenuItemKind::Checkbox {
                    checked, on_toggle, ..
                } => {
                    let current = checked.read_in(cx)?;
                    on_toggle(!current, cx)?;
                    if !item.keep_open {
                        close_all(cx)?;
                    }
                }
                MenuItemKind::Radio { on_select, .. } => {
                    on_select(cx)?;
                    if !item.keep_open {
                        close_all(cx)?;
                    }
                }
                MenuItemKind::Submenu { .. } => {
                    cx.set(open_submenu, Some(idx))?;
                }
                MenuItemKind::Separator | MenuItemKind::Section(_) => {}
            }
            Ok(())
        })
    };

    let check_icon = resolved_icons.resolve(BuiltinIcon::Check);
    let chevron_right = resolved_icons.resolve(BuiltinIcon::ChevronRight);
    let initial_panel = cx.read(panel_visual).expect("menu panel visual");
    let animations_enabled = initial_panel.animations_enabled;
    let use_spring = initial_panel.style.spring_motion;
    let entrance = (!use_spring)
        .then(|| EntranceMotion::new(cx, animations_enabled, style_cx.transition_duration));
    let spring = use_spring.then(|| {
        let (open_s, exiting_s) = open_state.unwrap_or_else(|| (cx.signal(true), cx.signal(false)));
        PopupMorphSpring::new(
            cx,
            open_s,
            exiting_s,
            trigger_fx,
            opening_mode,
            animations_enabled,
        )
    });
    let panel_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));
    let timing = if animations_enabled {
        style_cx.transition_duration
    } else {
        Duration::ZERO
    };

    let mut panel_shell = div()
        .max_h(max_height)
        .relative()
        .flex()
        .flex_col()
        .items_stretch()
        .bind_base_style(panel_visual, true, move |v, s| {
            let st = &v.style;
            let mut styled = s
                .min_w(st.min_width)
                .rounded(st.radius)
                .border(st.border_width)
                .border_style(if st.border_width.get() > 0.0 {
                    st.border_style
                } else {
                    BorderStyle::None
                })
                .border_color(if use_spring {
                    solor::rgba(0)
                } else {
                    st.border_color
                })
                .bg(Background::Fixed(if use_spring {
                    solor::Fill::Solid(solor::rgba(0))
                } else {
                    st.bg.clone()
                }))
                .outline_style(v.focus_ring.style)
                .outline_width(v.focus_ring.width)
                .outline_offset(v.focus_ring.offset)
                .outline_color(v.focus_ring.color);
            if !use_spring {
                styled = styled.shadow(Rc::clone(&st.shadows));
            }
            styled
        })
        .focusable()
        .auto_focus()
        .key_context(key_context::MENU)
        .role(Role::Menu)
        .label(panel_label)
        .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
        .on_blur(move |cx| cx.set(focus_visible, false));
    if let Some((open_s, _)) = open_state {
        panel_shell = panel_shell.pointer_events(Property::from_signal(open_s, |&o| {
            if o {
                PointerEvents::Auto
            } else {
                PointerEvents::None
            }
        }));
    }
    if let Some(sp) = spring.clone() {
        let sample_sig = sp.sample();
        let panel_bounds_paint = Rc::clone(&panel_bounds);
        let trigger_bounds_paint = Rc::clone(&trigger_bounds);
        let panel_bounds_step = Rc::clone(&panel_bounds);
        let trigger_bounds_step = Rc::clone(&trigger_bounds);
        panel_shell = panel_shell
            .paint(move |paint_cx| {
                let pb = paint_cx.view_bounds();
                panel_bounds_paint.set(Some(pb));
                let v = paint_cx.read(panel_visual)?;
                let sample = *paint_cx.read(sample_sig)?;
                let (panel_box, trig_box) =
                    relative_trigger_box(pb, trigger_bounds_paint.get(), placement, alignment);
                let geom = sample.evaluate(panel_box, trig_box, v.style.radius.get());
                paint_morphed_surface_chrome(
                    paint_cx,
                    geom.origin,
                    geom.size,
                    px(geom.radius),
                    &v.style.shadows,
                    geom.shadow_fade,
                    &v.style.bg,
                    v.style.border_width,
                    v.style.border_style,
                    v.style.border_color,
                    geom.glass_fade,
                    |cx| {
                        if let Some(backdrop) = &v.style.backdrop {
                            backdrop.paint_in_morphed(
                                cx,
                                geom.origin,
                                geom.size,
                                Some(geom.shader_radius),
                                None,
                                geom.glass_fade,
                            )?;
                        }
                        Ok(())
                    },
                )
            })
            .on_frame_when(sp.needs_tick(cx), move |now, cx| {
                let r = cx.read(panel_visual)?.style.radius.get();
                sp.step(
                    now,
                    PopupMorphTarget {
                        panel: panel_bounds_step.get(),
                        trigger: trigger_bounds_step.get(),
                        placement,
                        alignment,
                        panel_radius: r,
                    },
                    cx,
                )
            });
    } else if let Some(ent) = entrance {
        panel_shell = panel_shell
            .opacity(Property::from_signal(ent.progress(), |&p| p))
            .transform(Property::from_signal(ent.progress(), move |&p| {
                placement_entrance_transform(placement, p, 6.0)
            }))
            .on_frame_when(ent.active(), move |now, cx| ent.step(now, cx));
        panel_shell = crate::appearance::attach_surface_backdrop(
            panel_shell,
            panel_visual,
            |v| v.style.backdrop.as_ref(),
            cx,
        );
    }

    let mut panel = div()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&scroll_handle)
        .flex()
        .flex_col()
        .items_stretch()
        .bind_base_style(panel_visual, true, |v, s| {
            let st = &v.style;
            s.pt(st.padding.top)
                .pb(st.padding.bottom)
                .pl(st.padding.left)
                .pr(st.padding.right)
                .gap(st.gap)
        });
    if let Some(sp) = spring.as_ref() {
        let pose_sig = sp.content_pose();
        let active_sig = sp.active();
        let content_tr = cx
            .derived(move |r| {
                if !*r.read(active_sig)? {
                    Ok(Rc::from([]))
                } else {
                    let (tx, ty, sx, sy, _) = *r.read(pose_sig)?;
                    Ok(Rc::from([
                        Transform::Translate(px(tx).into(), px(ty).into()),
                        Transform::Scale(sx, sy),
                    ]))
                }
            })
            .expect("menu content transform");
        panel = panel
            .transform_origin_x(percent(50.0))
            .transform_origin_y(percent(50.0))
            .opacity(Property::from_signal(pose_sig, |&(_, _, _, _, op)| op))
            .transform(Property::from_signal(content_tr, Clone::clone));
    }

    let mut interactive_idx = 0_usize;
    for (idx, item) in items.iter().enumerate() {
        match &item.kind {
            MenuItemKind::Separator => {
                panel = panel.child(
                    div()
                        .w_full()
                        .bind_base_style(panel_visual, true, |v, s| {
                            s.py(v.style.separator_py).px(v.style.separator_px)
                        })
                        .flex_shrink(0.0)
                        .child(div().w_full().bind_base_style(panel_visual, true, |v, s| {
                            s.h(v.style.separator_height)
                                .bg(Background::Fixed(Fill::Solid(v.style.separator_color)))
                        })),
                );
            }
            MenuItemKind::Section(label) => {
                panel = panel.child(
                    div()
                        .bind_base_style(panel_visual, true, |v, s| {
                            s.px(v.style.section_px)
                                .pt(v.style.section_pt)
                                .pb(v.style.section_pb)
                        })
                        .flex_shrink(0.0)
                        .child(
                            text(label.clone())
                                .bind_base_style(panel_visual, true, |v, s| {
                                    s.text_size(v.style.section_font_size)
                                        .font_weight(v.style.section_font_weight)
                                        .text_color(v.style.section_fg)
                                })
                                .truncate(),
                        ),
                );
            }
            MenuItemKind::Action { .. }
            | MenuItemKind::Checkbox { .. }
            | MenuItemKind::Radio { .. }
            | MenuItemKind::Submenu { .. } => {
                let item_slot_idx = interactive_idx;
                interactive_idx += 1;
                let hovered = cx.signal(false);
                let pressed = cx.signal(false);
                let destructive = item.destructive;
                let item_disabled = item.disabled.clone();
                let selected_prop = match &item.kind {
                    MenuItemKind::Checkbox { checked, .. } => Some(checked.clone()),
                    MenuItemKind::Radio { selected, .. } => Some(selected.clone()),
                    _ => None,
                };
                let item_visual = cx
                    .derived({
                        let style_cx = Rc::clone(&style_cx);
                        let item_disabled = item_disabled.clone();
                        move |r| {
                            compute_item_visual(
                                r,
                                &style_cx,
                                idx,
                                destructive,
                                &item_disabled,
                                selected_prop.as_ref(),
                                highlighted,
                                hovered,
                                pressed,
                            )
                        }
                    })
                    .expect("menu item visual");

                let label_prop = item
                    .label_prop()
                    .expect("interactive menu item has label")
                    .clone();

                let feedback = LazyFeedback::new(cx);
                let feedback_down = feedback.clone();

                let mut row = div()
                    .relative()
                    .overflow_hidden()
                    .w_full()
                    .bind_base_style(item_visual, true, |v, s| {
                        s.min_h(v.min_height)
                            .px(v.padding_x)
                            .py(v.padding_y)
                            .gap(v.gap)
                            .rounded(v.radius)
                            .bg(Background::Fixed(v.bg.clone()))
                            .opacity(v.opacity)
                            .cursor(v.cursor)
                    })
                    .transition(
                        [TransitionProperty::BackgroundColor],
                        Transition::new(timing),
                    )
                    .flex()
                    .items_center()
                    .flex_shrink(0.0)
                    .role(Role::MenuItem)
                    .label(label_prop.clone())
                    .disabled(item_disabled.clone());

                if let Some(sp) = spring.as_ref()
                    && opening_mode == PopupOpeningMode::Stretch
                {
                    let sample_sig = sp.sample();
                    let open_sig = sp.open_signal();
                    let active_sig = sp.active();
                    let row_opacity = cx
                        .derived(move |r| {
                            let base = r.read(item_visual)?.opacity;
                            let rev = stagger_item_reveal(
                                r.read(sample_sig)?.a,
                                *r.read(open_sig)?,
                                item_slot_idx,
                            );
                            Ok(base * rev)
                        })
                        .expect("menu item stagger opacity");
                    let row_tr = cx
                        .derived(move |r| {
                            if !*r.read(active_sig)? {
                                return Ok(Rc::from([]));
                            }
                            let rev = stagger_item_reveal(
                                r.read(sample_sig)?.a,
                                *r.read(open_sig)?,
                                item_slot_idx,
                            );
                            let dy = (1.0 - rev) * 6.0;
                            if dy.abs() < 0.05 {
                                Ok(Rc::from([]))
                            } else {
                                Ok(Rc::from([Transform::Translate(
                                    px(0.0).into(),
                                    px(dy).into(),
                                )]))
                            }
                        })
                        .expect("menu item stagger transform");
                    row = row
                        .opacity(Property::from_signal(row_opacity, |&o| o))
                        .transform(Property::from_signal(row_tr, Clone::clone));
                }

                if has_dual_leading {
                    if has_indicators {
                        let indicator_size =
                            Property::from_signal(item_visual, |v| Length::from(v.indicator_size));
                        let indicator_color = cx
                            .derived(move |r| Ok(r.read(item_visual)?.indicator_fg))
                            .expect("indicator color");
                        let mut indicator_slot = div()
                            .bind_base_style(item_visual, true, |v, s| {
                                s.w(v.indicator_size).h(v.indicator_size)
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink(0.0);

                        match &item.kind {
                            MenuItemKind::Checkbox { checked, .. } => {
                                let check_el = check_icon.render(
                                    &IconContext {
                                        size: indicator_size,
                                        color: indicator_color,
                                    },
                                    cx,
                                );
                                row = row.checked(checked.clone().map(Checked::from));
                                let checked = checked.clone();
                                indicator_slot =
                                    indicator_slot.child(
                                        div()
                                            .display(checked.map(|v| {
                                                if v { Display::Flex } else { Display::None }
                                            }))
                                            .child(check_el),
                                    );
                            }
                            MenuItemKind::Radio { selected, .. } => {
                                row = row.checked(selected.clone().map(Checked::from));
                                let selected = selected.clone();
                                let dot =
                                    div()
                                        .w(px(7.0))
                                        .h(px(7.0))
                                        .rounded(px(999.0))
                                        .bg(Property::from_signal(item_visual, |v| {
                                            Background::Fixed(Fill::from(v.indicator_fg))
                                        }))
                                        .display(selected.map(|v| {
                                            if v { Display::Flex } else { Display::None }
                                        }));
                                indicator_slot = indicator_slot.child(dot);
                            }
                            _ => {}
                        }
                        row = row.child(indicator_slot);
                    }

                    if has_icons {
                        let icon_size =
                            Property::from_signal(item_visual, |v| Length::from(v.icon_size));
                        let icon_color = cx
                            .derived(move |r| Ok(r.read(item_visual)?.icon_fg))
                            .expect("menu icon color");
                        let mut icon_slot = div()
                            .bind_base_style(item_visual, true, |v, s| {
                                s.w(v.icon_size).h(v.icon_size)
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink(0.0);
                        if let Some(icon) = &item.icon {
                            icon_slot = icon_slot.child(icon.render(
                                &IconContext {
                                    size: icon_size,
                                    color: icon_color,
                                },
                                cx,
                            ));
                        }
                        row = row.child(icon_slot);
                    }
                } else if has_indicators || has_icons {
                    let mut leading_slot = div()
                        .bind_base_style(item_visual, true, |v, s| {
                            let sz = px(v.indicator_size.get().max(v.icon_size.get()));
                            s.w(sz).h(sz)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink(0.0);

                    match &item.kind {
                        MenuItemKind::Checkbox { checked, .. } => {
                            let indicator_size = Property::from_signal(item_visual, |v| {
                                Length::from(v.indicator_size)
                            });
                            let indicator_color = cx
                                .derived(move |r| Ok(r.read(item_visual)?.indicator_fg))
                                .expect("indicator color");
                            let check_el = check_icon.render(
                                &IconContext {
                                    size: indicator_size,
                                    color: indicator_color,
                                },
                                cx,
                            );
                            row = row.checked(checked.clone().map(Checked::from));
                            let checked = checked.clone();
                            leading_slot =
                                leading_slot.child(
                                    div()
                                        .display(
                                            checked.map(|v| {
                                                if v { Display::Flex } else { Display::None }
                                            }),
                                        )
                                        .child(check_el),
                                );
                        }
                        MenuItemKind::Radio { selected, .. } => {
                            row = row.checked(selected.clone().map(Checked::from));
                            let selected = selected.clone();
                            let dot = div()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(999.0))
                                .bg(Property::from_signal(item_visual, |v| {
                                    Background::Fixed(Fill::from(v.indicator_fg))
                                }))
                                .display(
                                    selected.map(|v| if v { Display::Flex } else { Display::None }),
                                );
                            leading_slot = leading_slot.child(dot);
                        }
                        _ => {
                            if let Some(icon) = &item.icon {
                                let icon_size = Property::from_signal(item_visual, |v| {
                                    Length::from(v.icon_size)
                                });
                                let icon_color = cx
                                    .derived(move |r| Ok(r.read(item_visual)?.icon_fg))
                                    .expect("menu icon color");
                                leading_slot = leading_slot.child(icon.render(
                                    &IconContext {
                                        size: icon_size,
                                        color: icon_color,
                                    },
                                    cx,
                                ));
                            }
                        }
                    }
                    row = row.child(leading_slot);
                }

                row = row.child(
                    div().flex_1().min_w(px(0.0)).child(
                        text(label_prop.clone())
                            .bind_base_style(item_visual, true, |v, s| {
                                s.text_size(v.font_size)
                                    .font_weight(v.font_weight)
                                    .text_color(v.fg)
                            })
                            .truncate(),
                    ),
                );

                if let Some(shortcut) = &item.shortcut {
                    row = row.child(
                        text(shortcut.to_property())
                            .bind_base_style(item_visual, true, |v, s| {
                                s.text_size(v.shortcut_font_size).text_color(v.shortcut_fg)
                            })
                            .flex_shrink(0.0),
                    );
                }

                let is_submenu_item = matches!(item.kind, MenuItemKind::Submenu { .. });
                if let MenuItemKind::Submenu {
                    label: sub_label,
                    items: sub_items,
                } = &item.kind
                {
                    let sub_anchor = AnchorHandle::new();
                    let chevron_size =
                        Property::from_signal(item_visual, |v| Length::from(v.chevron_size));
                    let chevron_color = cx
                        .derived(move |r| Ok(r.read(item_visual)?.chevron_fg))
                        .expect("submenu chevron color");
                    let chevron_el = chevron_right.render(
                        &IconContext {
                            size: chevron_size,
                            color: chevron_color,
                        },
                        cx,
                    );
                    let is_sub_open = cx
                        .derived(move |r| Ok(*r.read(open_submenu)? == Some(idx)))
                        .expect("submenu open state");

                    let sub_items_rc: Rc<[MenuItem]> = Rc::from(sub_items.clone());
                    let close_sub: ActionCallback = Rc::new(move |cx| cx.set(open_submenu, None));

                    let sub_row_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));
                    let sub_overlay = Overlay::new(Property::from_signal(is_sub_open, |&v| v), {
                        let sub_items_rc = Rc::clone(&sub_items_rc);
                        let style_cx = Rc::clone(&style_cx);
                        let resolved_icons = resolved_icons.clone();
                        let sub_label = sub_label.clone();
                        let key_bindings = Rc::clone(&key_bindings);
                        let close_sub = Rc::clone(&close_sub);
                        let close_all = Rc::clone(&close_all);
                        let sub_row_bounds = Rc::clone(&sub_row_bounds);
                        move || {
                            let sub_items_rc = Rc::clone(&sub_items_rc);
                            let style_cx = Rc::clone(&style_cx);
                            let resolved_icons = resolved_icons.clone();
                            let sub_label = sub_label.clone();
                            let key_bindings = Rc::clone(&key_bindings);
                            let close_sub = Rc::clone(&close_sub);
                            let close_all = Rc::clone(&close_all);
                            let sub_row_bounds = Rc::clone(&sub_row_bounds);
                            component(move |cx| {
                                render_menu_panel(
                                    Rc::clone(&sub_items_rc),
                                    Rc::clone(&style_cx),
                                    resolved_icons.clone(),
                                    max_height,
                                    sub_label.clone(),
                                    OverlayPlacement::Right,
                                    OverlayAlignment::Start,
                                    PopupOpeningMode::Stretch,
                                    Rc::clone(&sub_row_bounds),
                                    None,
                                    true,
                                    None,
                                    Rc::clone(&key_bindings),
                                    Rc::clone(&close_sub),
                                    Rc::clone(&close_all),
                                    cx,
                                )
                            })
                        }
                    })
                    .anchored(
                        sub_anchor,
                        AnchorOptions::new()
                            .placement(OverlayPlacement::Right)
                            .alignment(OverlayAlignment::Start)
                            .gap(px(2.0))
                            .viewport_padding(px(8.0))
                            .flip(true)
                            .clamp(true),
                    )
                    .restore_focus(true)
                    .dismiss_on_escape(false)
                    .dismiss_on_outside_pointer(false);

                    row = row
                        .track_anchor(sub_anchor)
                        .paint(move |paint_cx| {
                            sub_row_bounds.set(Some(paint_cx.view_bounds()));
                            Ok(())
                        })
                        .expanded(Property::from_signal(is_sub_open, |&v| v))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_shrink(0.0)
                                .child(chevron_el),
                        )
                        .overlay(sub_overlay);
                }

                let item_disabled_hover = item_disabled.clone();
                let item_disabled_down = item_disabled.clone();
                let item_disabled_click = item_disabled.clone();
                let item_disabled_sem = item_disabled.clone();
                let activate_click = Rc::clone(&activate_index);
                let activate_sem = Rc::clone(&activate_index);
                row = row
                    .on_hover(move |entered, cx| {
                        cx.set(hovered, entered)?;
                        if entered && !item_disabled_hover.read_in(cx)? {
                            cx.set(highlighted, Some(idx))?;
                            if is_submenu_item {
                                cx.set(open_submenu, Some(idx))?;
                            } else {
                                cx.set(open_submenu, None)?;
                            }
                        }
                        Ok(())
                    })
                    .on_pointer_down(move |event, cx| {
                        if event.is_primary_action() && !item_disabled_down.read_in(cx)? {
                            cx.set(pressed, true)?;
                            let spec = cx.read(item_visual)?.feedback;
                            feedback_down.begin(spec, Some(event.local_position()), cx)?;
                        }
                        Ok(())
                    })
                    .on_pointer_up(move |_, cx| cx.set(pressed, false))
                    .on_pointer_cancel(move |_, cx| cx.set(pressed, false))
                    .on_click(move |cx| {
                        if item_disabled_click.read_in(cx)? {
                            return Ok(());
                        }
                        activate_click(idx, cx)
                    })
                    .on_semantic_action(move |action, cx| {
                        if action.kind() == SemanticActionKind::Click
                            && !item_disabled_sem.read_in(cx)?
                        {
                            activate_sem(idx, cx)?;
                            return Ok(true);
                        }
                        Ok(false)
                    });

                row = feedback.attach(
                    row,
                    item_visual,
                    |v| v.feedback,
                    move |cx| Ok(*cx.read(pressed)?),
                    cx,
                );

                panel = panel.child(row);
            }
        }
    }

    let mut panel_shell = panel_shell
        .child(panel)
        .child(
            ThemedScrollbar::vertical(&scroll_handle)
                .variant("thin")
                .overlay_vertical(px(4.0), px(4.0), px(2.0)),
        )
        .on_key_down({
            let items = Rc::clone(&items);
            let key_bindings = Rc::clone(&key_bindings);
            let close_self = Rc::clone(&close_self);
            let close_all = Rc::clone(&close_all);
            let activate_index = Rc::clone(&activate_index);
            let typeahead = Rc::clone(&typeahead);
            move |event, cx| {
                if event.key == Key::Named(NamedKey::Tab) {
                    close_all(cx)?;
                    return Ok(());
                }
                if let Some((_, action)) = key_bindings.iter().rev().find(|(s, _)| s.matches(event))
                {
                    match action {
                        MenuAction::Dismiss => {
                            if is_submenu {
                                close_self(cx)?;
                            } else {
                                close_all(cx)?;
                            }
                            cx.prevent_default();
                        }
                        MenuAction::CloseSubmenu => {
                            if is_submenu {
                                close_self(cx)?;
                                cx.prevent_default();
                            }
                        }
                        MenuAction::OpenSubmenu => {
                            if let Some(idx) = *cx.read(highlighted)?
                                && let Some(item) = items.get(idx)
                                && matches!(item.kind, MenuItemKind::Submenu { .. })
                                && !item.disabled.read_in(cx)?
                            {
                                cx.set(open_submenu, Some(idx))?;
                                cx.prevent_default();
                            }
                        }
                        MenuAction::Next => {
                            let cur = *cx.read(highlighted)?;
                            if let Some(next) = step_enabled(&items, cur, 1, cx)? {
                                cx.set(highlighted, Some(next))?;
                                cx.set(open_submenu, None)?;
                                reveal_index(next, cx)?;
                            }
                            cx.prevent_default();
                        }
                        MenuAction::Previous => {
                            let cur = *cx.read(highlighted)?;
                            if let Some(next) = step_enabled(&items, cur, -1, cx)? {
                                cx.set(highlighted, Some(next))?;
                                cx.set(open_submenu, None)?;
                                reveal_index(next, cx)?;
                            }
                            cx.prevent_default();
                        }
                        MenuAction::First => {
                            if let Some(first) = find_enabled(&items, 0, true, cx)? {
                                cx.set(highlighted, Some(first))?;
                                cx.set(open_submenu, None)?;
                                reveal_index(first, cx)?;
                            }
                            cx.prevent_default();
                        }
                        MenuAction::Last => {
                            if !items.is_empty()
                                && let Some(last) =
                                    find_enabled(&items, items.len() - 1, false, cx)?
                            {
                                cx.set(highlighted, Some(last))?;
                                cx.set(open_submenu, None)?;
                                reveal_index(last, cx)?;
                            }
                            cx.prevent_default();
                        }
                        MenuAction::Confirm => {
                            if let Some(idx) = *cx.read(highlighted)? {
                                activate_index(idx, cx)?;
                                cx.prevent_default();
                            }
                        }
                    }
                    return Ok(());
                }
                if let Key::Character(ch) = event.key
                    && !event.modifiers.control
                    && !event.modifiers.alt
                    && !event.modifiers.meta
                {
                    if let Some(found) = typeahead.borrow_mut().push_and_find(
                        ch,
                        &items,
                        *cx.read(highlighted)?,
                        cx,
                    )? {
                        cx.set(highlighted, Some(found))?;
                        cx.set(open_submenu, None)?;
                        reveal_index(found, cx)?;
                    }
                    cx.prevent_default();
                }
                Ok(())
            }
        });

    if let Some(decorator) = &style_cx.decorator {
        panel_shell = decorator(panel_shell, cx);
    }
    panel_shell.style().refine(&style_cx.user_style);

    panel_shell.into_element()
}

fn setup_open_state(
    controlled: Option<Signal<bool>>,
    on_open_change: Option<OpenChangeCallback>,
    cx: &mut Context<'_>,
) -> (Signal<bool>, OpenChangeCallback) {
    let internal_open = cx.signal(false);
    let effective_open = controlled.unwrap_or(internal_open);
    let set_open: OpenChangeCallback = Rc::new(move |next, cx| {
        let cur = *cx.read(effective_open)?;
        if cur != next {
            cx.set(effective_open, next)?;
            if let Some(cb) = &on_open_change {
                cb(next, cx)?;
            }
        }
        Ok(())
    });
    (effective_open, set_open)
}

enum DropdownTriggerKind {
    Default {
        label: Property<SharedString>,
        variant: Option<String>,
        icon: Option<IconSource>,
    },
    Custom(Rc<RefCell<Option<CustomTriggerFn>>>),
}

/// Button-triggered anchored dropdown menu supporting actions, checkboxes, radios, and submenus.
pub struct DropdownMenu {
    trigger: DropdownTriggerKind,
    config: MenuConfig,
    placement: OverlayPlacement,
    alignment: OverlayAlignment,
    gap: Pixels,
    focus_handle: Option<FocusHandle>,
}

impl DropdownMenu {
    /// Creates a dropdown menu with a built-in [`Button`] trigger displaying `label`.
    pub fn new(label: impl Into<Property<SharedString>>, items: Vec<MenuItem>) -> Self {
        Self {
            trigger: DropdownTriggerKind::Default {
                label: label.into(),
                variant: None,
                icon: None,
            },
            config: MenuConfig::new(items),
            placement: OverlayPlacement::Below,
            alignment: OverlayAlignment::Start,
            gap: px(4.0),
            focus_handle: None,
        }
    }

    /// Creates a dropdown menu driven by a custom trigger element constructed with [`MenuTrigger`].
    pub fn custom<T: IntoElement>(
        items: Vec<MenuItem>,
        trigger: impl FnOnce(MenuTrigger) -> T + 'static,
    ) -> Self {
        let boxed: CustomTriggerFn = Box::new(move |handle| trigger(handle).into_element());
        Self {
            trigger: DropdownTriggerKind::Custom(Rc::new(RefCell::new(Some(boxed)))),
            config: MenuConfig::new(items),
            placement: OverlayPlacement::Below,
            alignment: OverlayAlignment::Start,
            gap: px(4.0),
            focus_handle: None,
        }
    }

    /// Selects the recipe variant passed to the built-in trigger [`Button`] (ignored by [`Self::custom`]).
    pub fn trigger_variant(mut self, variant: impl Into<String>) -> Self {
        if let DropdownTriggerKind::Default { variant: slot, .. } = &mut self.trigger {
            *slot = Some(variant.into());
        }
        self
    }

    /// Places a leading icon on the built-in trigger [`Button`] (ignored by [`Self::custom`]).
    pub fn trigger_icon(mut self, icon: impl Into<IconSource>) -> Self {
        if let DropdownTriggerKind::Default { icon: slot, .. } = &mut self.trigger {
            *slot = Some(icon.into());
        }
        self
    }

    /// Sets the preferred side of the trigger where the popup appears (`Below` by default).
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets cross-axis alignment against the trigger edge (`Start` by default).
    pub fn alignment(mut self, alignment: OverlayAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets the gap between the trigger and popup along the placement axis (`4px` by default).
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap.max(px(0.0));
        self
    }

    /// Sets the maximum height of the scrollable popup panel (`320px` by default).
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.config.max_height = height.max(px(64.0));
        self
    }

    /// Binds an external boolean signal controlling whether the menu popup is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.config.open = Some(open);
        self
    }

    /// Registers a callback invoked when interaction opens or closes the menu.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.config.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Controls whether the menu trigger ignores user interaction.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.config.disabled = disabled.into();
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.config.size = size;
        self
    }

    /// Selects a named menu variant (`"default"`, `"vibrant"`, or `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.config.variant = Some(name.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.config.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`MenuStyle`] after theme resolution.
    pub fn style_with(mut self, f: impl Fn(&mut MenuStyle) + 'static) -> Self {
        self.config.style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes the resolved [`MenuStyle`] using a [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut MenuStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.config.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Customizes each item's resolved [`MenuItemStyle`] after theme resolution.
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut MenuItemStyle, MenuItemState) + 'static,
    ) -> Self {
        self.config.item_style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes each item's resolved [`MenuItemStyle`] using a [`ReadContext`].
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut MenuItemStyle, MenuItemState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.config.item_style_cx_override = Some(Rc::new(f));
        self
    }

    /// Decorates the built menu panel [`Div`] before final user style refinement.
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.config.decorator = Some(Rc::new(f));
        self
    }

    /// Overrides hover/open state transition duration.
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.config.transition_duration = duration;
        self
    }

    /// Overrides the accessible label assigned to the floating `Menu` panel.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.config.accessible_label = Some(label.into());
        self
    }

    /// Overrides built-in menu icons (checkmarks and submenu chevrons).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.config.icons = icons;
        self
    }

    /// Binds a custom keyboard `shortcut` to a [`MenuAction`], taking precedence over earlier bindings for the same shortcut.
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: MenuAction) -> Self {
        self.config.key_bindings.push((shortcut.into(), action));
        self
    }

    /// Attaches an external [`FocusHandle`] to the built-in trigger button.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }
}

impl Styled for DropdownMenu {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.config.user_style
    }
}

impl Render for DropdownMenu {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme = resolve_widget_theme(cx, self.config.theme);
        let style_cx = Rc::new(self.config.style_context(theme));
        let resolved_icons = resolve_icons(cx, &self.config.icons);

        let (effective_open, set_open) =
            setup_open_state(self.config.open, self.config.on_open_change, cx);

        let anchor = AnchorHandle::new();
        let disabled_prop = self.config.disabled;
        let items: Rc<[MenuItem]> = Rc::from(self.config.items);
        let key_bindings: Rc<[(Shortcut, MenuAction)]> = Rc::from(self.config.key_bindings);
        let max_height = self.config.max_height;
        let default_label: Property<SharedString> = match &self.trigger {
            DropdownTriggerKind::Default { label, .. } => label.clone(),
            DropdownTriggerKind::Custom(_) => SharedString::from("Menu").into(),
        };
        let panel_label = self.config.accessible_label.unwrap_or(default_label);
        let placement = self.placement;
        let alignment = self.alignment;

        let opening_mode = {
            let spec = MenuSpec {
                variant: style_cx.variant.as_deref(),
                size: style_cx.size,
            };
            let mut resolved = match style_cx.theme {
                Some(rt) => cx
                    .read(rt.state_signal())
                    .map(|s| s.theme.menu_style(spec))
                    .unwrap_or_else(|_| MenuStyle::unstyled(spec)),
                None => MenuStyle::unstyled(spec),
            };
            if let Some(f) = &style_cx.style_override {
                f(&mut resolved);
            }
            match resolved.opening_mode {
                MenuOpeningMode::Grow => PopupOpeningMode::Grow,
                MenuOpeningMode::Stretch => PopupOpeningMode::Stretch,
            }
        };
        let exiting = cx.signal(false);
        let trigger_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));
        let trigger_fx = cx.signal((1.0_f32, 0.0_f32, 0.0_f32));
        let mounted = cx
            .derived(move |r| {
                let is_open = *r.read(effective_open)?;
                let is_exiting = *r.read(exiting)?;
                Ok(is_open || is_exiting)
            })
            .expect("dropdown menu mounted");

        let popup_overlay = Overlay::new(Property::from_signal(mounted, |&v| v), {
            let items = Rc::clone(&items);
            let style_cx = Rc::clone(&style_cx);
            let resolved_icons = resolved_icons.clone();
            let panel_label = panel_label.clone();
            let key_bindings = Rc::clone(&key_bindings);
            let close_all = Rc::clone(&set_open);
            let trigger_bounds = Rc::clone(&trigger_bounds);
            move || {
                let items = Rc::clone(&items);
                let style_cx = Rc::clone(&style_cx);
                let resolved_icons = resolved_icons.clone();
                let panel_label = panel_label.clone();
                let key_bindings = Rc::clone(&key_bindings);
                let close_all = Rc::clone(&close_all);
                let trigger_bounds = Rc::clone(&trigger_bounds);
                component(move |cx| {
                    let close_root: ActionCallback = {
                        let close_all = Rc::clone(&close_all);
                        Rc::new(move |cx| close_all(false, cx))
                    };
                    render_menu_panel(
                        Rc::clone(&items),
                        Rc::clone(&style_cx),
                        resolved_icons.clone(),
                        max_height,
                        panel_label.clone(),
                        placement,
                        alignment,
                        opening_mode,
                        Rc::clone(&trigger_bounds),
                        Some(trigger_fx),
                        false,
                        Some((effective_open, exiting)),
                        Rc::clone(&key_bindings),
                        Rc::clone(&close_root),
                        close_root,
                        cx,
                    )
                })
            }
        })
        .anchored(
            anchor,
            AnchorOptions::new()
                .placement(self.placement)
                .alignment(self.alignment)
                .gap(self.gap)
                .viewport_padding(px(8.0))
                .flip(true)
                .clamp(true),
        )
        .restore_focus(true)
        .dismiss_on_escape(true)
        .dismiss_on_outside_pointer(true)
        .on_dismiss({
            let set_open = Rc::clone(&set_open);
            move |cx| set_open(false, cx)
        });

        let trigger_el = match self.trigger {
            DropdownTriggerKind::Default {
                label,
                variant,
                icon,
            } => {
                let mut button = Button::new(label)
                    .disabled(disabled_prop.clone())
                    .selected(Property::from_signal(effective_open, |&open| open))
                    .expanded(Property::from_signal(effective_open, |&open| open))
                    .transition_duration(self.config.transition_duration)
                    .popup_handoff(trigger_fx)
                    .on_key_down({
                        let disabled_prop = disabled_prop.clone();
                        let set_open = Rc::clone(&set_open);
                        move |event, cx| {
                            if disabled_prop.read_in(cx)? || *cx.read(effective_open)? {
                                return Ok(());
                            }
                            if matches!(
                                event.key,
                                Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)
                            ) {
                                set_open(true, cx)?;
                                cx.prevent_default();
                            }
                            Ok(())
                        }
                    })
                    .on_press({
                        let set_open = Rc::clone(&set_open);
                        let disabled_prop = disabled_prop.clone();
                        move |cx| {
                            if disabled_prop.read_in(cx)? {
                                return Ok(());
                            }
                            let cur = *cx.read(effective_open)?;
                            set_open(!cur, cx)
                        }
                    });
                if opening_mode != PopupOpeningMode::Grow {
                    let chevron = resolved_icons.resolve(BuiltinIcon::ChevronDown);
                    button = button.suffix_icon(chevron);
                }
                if let Some(handle) = self.focus_handle {
                    button = button.focus_handle(handle);
                }
                button = button.size(self.config.size);
                if let Some(rt) = theme {
                    button = button.theme(rt);
                }
                if let Some(variant) = variant {
                    button = button.variant(variant);
                }
                if let Some(icon) = icon {
                    button = button.icon(icon);
                }
                button.into_element()
            }
            DropdownTriggerKind::Custom(make) => {
                let handle = MenuTrigger {
                    effective_open,
                    set_open: Rc::clone(&set_open),
                };
                let func = make.borrow_mut().take().expect("dropdown custom trigger");
                div()
                    .opacity(Property::from_signal(trigger_fx, |&(vis, _, _)| {
                        vis.clamp(0.0, 1.0)
                    }))
                    .child(func(handle))
                    .into_element()
            }
        };

        div()
            .flex()
            .items_center()
            .flex_shrink(0.0)
            .track_anchor(anchor)
            .paint(move |paint_cx| {
                trigger_bounds.set(Some(paint_cx.view_bounds()));
                Ok(())
            })
            .child(trigger_el)
            .overlay(popup_overlay)
    }
}

/// Right-click / secondary-action context menu attached around an arbitrary target subtree.
pub struct ContextMenu {
    target: Rc<RefCell<Option<AnyElement>>>,
    config: MenuConfig,
}

impl ContextMenu {
    /// Wraps `target` so secondary clicks open a floating menu containing `items`.
    pub fn new(target: impl IntoElement, items: Vec<MenuItem>) -> Self {
        Self {
            target: Rc::new(RefCell::new(Some(target.into_element()))),
            config: MenuConfig::new(items),
        }
    }

    /// Sets the maximum height of the scrollable popup panel (`320px` by default).
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.config.max_height = height.max(px(64.0));
        self
    }

    /// Binds an external boolean signal controlling whether the context menu is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.config.open = Some(open);
        self
    }

    /// Registers a callback invoked when interaction opens or closes the context menu.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.config.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Controls whether secondary clicks ignore opening this context menu.
    ///
    /// Interactive controls inside the wrapped `target` remain clickable even when `disabled` is `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.config.disabled = disabled.into();
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.config.size = size;
        self
    }

    /// Selects a named menu variant (`"default"`, `"vibrant"`, or `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.config.variant = Some(name.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.config.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`MenuStyle`] after theme resolution.
    pub fn style_with(mut self, f: impl Fn(&mut MenuStyle) + 'static) -> Self {
        self.config.style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes the resolved [`MenuStyle`] using a [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut MenuStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.config.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Customizes each item's resolved [`MenuItemStyle`] after theme resolution.
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut MenuItemStyle, MenuItemState) + 'static,
    ) -> Self {
        self.config.item_style_override = Some(Rc::new(f));
        self
    }

    /// Reactively customizes each item's resolved [`MenuItemStyle`] using a [`ReadContext`].
    pub fn item_style_with_cx(
        mut self,
        f: impl Fn(&mut MenuItemStyle, MenuItemState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.config.item_style_cx_override = Some(Rc::new(f));
        self
    }

    /// Decorates the built menu panel [`Div`] before final user style refinement.
    pub fn decorate(mut self, f: impl Fn(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.config.decorator = Some(Rc::new(f));
        self
    }

    /// Overrides hover/open state transition duration.
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.config.transition_duration = duration;
        self
    }

    /// Overrides the accessible label assigned to the floating `Menu` panel.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.config.accessible_label = Some(label.into());
        self
    }

    /// Overrides built-in menu icons (checkmarks and submenu chevrons).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.config.icons = icons;
        self
    }

    /// Binds a custom keyboard `shortcut` to a [`MenuAction`], taking precedence over earlier bindings for the same shortcut.
    pub fn key_binding(mut self, shortcut: impl Into<Shortcut>, action: MenuAction) -> Self {
        self.config.key_bindings.push((shortcut.into(), action));
        self
    }
}

impl Styled for ContextMenu {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.config.user_style
    }
}

impl Render for ContextMenu {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme = resolve_widget_theme(cx, self.config.theme);
        let style_cx = Rc::new(self.config.style_context(theme));
        let resolved_icons = resolve_icons(cx, &self.config.icons);

        let (effective_open, set_open) =
            setup_open_state(self.config.open, self.config.on_open_change, cx);
        let anchor = AnchorHandle::new();
        let opened_by_keyboard = cx.signal(false);
        let point = cx.signal(Origin::default());

        let pointer_open = cx
            .derived(move |r| Ok(*r.read(effective_open)? && !*r.read(opened_by_keyboard)?))
            .expect("context menu pointer open");
        let keyboard_open = cx
            .derived(move |r| Ok(*r.read(effective_open)? && *r.read(opened_by_keyboard)?))
            .expect("context menu keyboard open");
        let pointer_exiting = cx.signal(false);
        let keyboard_exiting = cx.signal(false);
        let pointer_mounted = cx
            .derived(move |r| {
                let o = *r.read(pointer_open)?;
                let e = *r.read(pointer_exiting)?;
                Ok(o || e)
            })
            .expect("context menu pointer mounted");
        let keyboard_mounted = cx
            .derived(move |r| {
                let o = *r.read(keyboard_open)?;
                let e = *r.read(keyboard_exiting)?;
                Ok(o || e)
            })
            .expect("context menu keyboard mounted");
        let point_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));
        let trigger_bounds: Rc<Cell<Option<SurfaceRect>>> = Rc::new(Cell::new(None));

        let disabled_prop = self.config.disabled;
        let items: Rc<[MenuItem]> = Rc::from(self.config.items);
        let key_bindings: Rc<[(Shortcut, MenuAction)]> = Rc::from(self.config.key_bindings);
        let max_height = self.config.max_height;
        let panel_label = self
            .config
            .accessible_label
            .unwrap_or_else(|| SharedString::from("Context Menu").into());

        let make_overlay = |mounted_prop: Property<bool>,
                            open_sig: Signal<bool>,
                            exit_sig: Signal<bool>,
                            bounds_cell: Rc<Cell<Option<SurfaceRect>>>| {
            let items = Rc::clone(&items);
            let style_cx = Rc::clone(&style_cx);
            let resolved_icons = resolved_icons.clone();
            let panel_label = panel_label.clone();
            let key_bindings = Rc::clone(&key_bindings);
            let close_all = Rc::clone(&set_open);
            Overlay::new(mounted_prop, move || {
                let items = Rc::clone(&items);
                let style_cx = Rc::clone(&style_cx);
                let resolved_icons = resolved_icons.clone();
                let panel_label = panel_label.clone();
                let key_bindings = Rc::clone(&key_bindings);
                let close_all = Rc::clone(&close_all);
                let bounds_cell = Rc::clone(&bounds_cell);
                component(move |cx| {
                    let close_root: ActionCallback = {
                        let close_all = Rc::clone(&close_all);
                        Rc::new(move |cx| close_all(false, cx))
                    };
                    render_menu_panel(
                        Rc::clone(&items),
                        Rc::clone(&style_cx),
                        resolved_icons.clone(),
                        max_height,
                        panel_label.clone(),
                        OverlayPlacement::Below,
                        OverlayAlignment::Start,
                        PopupOpeningMode::Grow,
                        Rc::clone(&bounds_cell),
                        None,
                        false,
                        Some((open_sig, exit_sig)),
                        Rc::clone(&key_bindings),
                        Rc::clone(&close_root),
                        close_root,
                        cx,
                    )
                })
            })
            .restore_focus(true)
            .dismiss_on_escape(true)
            .dismiss_on_outside_pointer(true)
            .on_dismiss({
                let set_open = Rc::clone(&set_open);
                move |cx| set_open(false, cx)
            })
        };

        let point_overlay = make_overlay(
            Property::from_signal(pointer_mounted, |&v| v),
            pointer_open,
            pointer_exiting,
            Rc::clone(&point_bounds),
        )
        .at_point(
            point,
            AnchorOptions::new()
                .placement(OverlayPlacement::Below)
                .alignment(OverlayAlignment::Start)
                .gap(px(0.0))
                .viewport_padding(px(8.0))
                .flip(true)
                .clamp(true),
        );
        let anchored_overlay = make_overlay(
            Property::from_signal(keyboard_mounted, |&v| v),
            keyboard_open,
            keyboard_exiting,
            Rc::clone(&trigger_bounds),
        )
        .anchored(
            anchor,
            AnchorOptions::new()
                .placement(OverlayPlacement::Below)
                .alignment(OverlayAlignment::Start)
                .gap(px(4.0))
                .viewport_padding(px(8.0))
                .flip(true)
                .clamp(true),
        );

        let target_el = self
            .target
            .borrow_mut()
            .take()
            .expect("context menu target");

        div()
            .track_anchor(anchor)
            .paint(move |paint_cx| {
                trigger_bounds.set(Some(paint_cx.view_bounds()));
                Ok(())
            })
            .on_context_menu({
                let disabled_prop = disabled_prop.clone();
                let set_open = Rc::clone(&set_open);
                move |event, cx| {
                    if disabled_prop.read_in(cx)? {
                        return Ok(());
                    }
                    cx.set(opened_by_keyboard, false)?;
                    let pos = event.sample.position;
                    point_bounds.set(Some(SurfaceRect {
                        origin: Origin {
                            x: px(pos.x.get() - 12.0),
                            y: px(pos.y.get() - 12.0),
                        },
                        size: Size {
                            width: px(24.0),
                            height: px(24.0),
                        },
                    }));
                    cx.set(point, pos)?;
                    set_open(true, cx)
                }
            })
            .on_key_down({
                let disabled_prop = disabled_prop;
                let set_open = set_open;
                let shift_f10 = Key::F10.with(Modifier::Shift);
                let menu_key = Shortcut::from(Key::Named(NamedKey::ContextMenu));
                move |event, cx| {
                    if event.repeat
                        || (!shift_f10.matches(event) && !menu_key.matches(event))
                        || disabled_prop.read_in(cx)?
                        || *cx.read(effective_open)?
                    {
                        return Ok(());
                    }
                    cx.set(opened_by_keyboard, true)?;
                    set_open(true, cx)?;
                    cx.prevent_default();
                    Ok(())
                }
            })
            .child(target_el)
            .overlay(point_overlay)
            .overlay(anchored_overlay)
    }
}
