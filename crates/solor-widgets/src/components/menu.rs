//! Anchored dropdown (`DropdownMenu`) and right-click context (`ContextMenu`) menus with submenus.
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorHandle, AnchorOptions, AnyElement, Checked, Context, Fill, FocusHandle,
    IntoElement, Length, Overlay, OverlayAlignment, OverlayPlacement, ParentElement, Pixels,
    ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal, Styled, component, div,
    keyboard::{Key, Modifier, NamedKey, Shortcut},
    layout::{Origin, Size},
    px, rgb,
    semantics::{Role, SemanticActionKind},
    style::{Background, BorderStyle, BoxShadow, Cursor, Display, Property},
    text,
};

use super::{
    Button, ThemedScrollbar,
    shared::{
        EntranceMotion, PatchValidationCache, ShortcutHint, build_resolve_context,
        build_state_selector, focus_ring, key_context, placement_entrance_transform,
        read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_color,
        resolved_opacity, resolved_px, resolved_shadows, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{ComputedStyle, MaterialMode, Part, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type ActionCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type IndexCallback = Rc<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;
type ToggleCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type CustomTriggerFn = Box<dyn FnOnce(MenuTrigger) -> AnyElement>;
type ResolvedMenuParts = std::result::Result<(Vec<ComputedStyle>, bool, MaterialMode), StyleError>;

const MENU_PARTS: &[&str] = &[
    "popup",
    "item",
    "destructive_item",
    "label",
    "shortcut",
    "icon",
    "indicator",
    "chevron",
    "separator",
    "section",
];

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

/// Sub-part selectors exposed by [`DropdownMenu`] and [`ContextMenu`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuPart {
    /// Floating popup panel container.
    Popup,
    /// Interactive menu item row.
    Item,
    /// Override styles applied to menu items marked with [`MenuItem::destructive`].
    DestructiveItem,
    /// Primary item text label.
    Label,
    /// Trailing keyboard shortcut hint text.
    Shortcut,
    /// Leading optional item icon.
    Icon,
    /// Leading check or radio indicator slot.
    Indicator,
    /// Trailing submenu chevron indicator.
    Chevron,
    /// Horizontal divider line created by [`MenuItem::separator`].
    Separator,
    /// Non-interactive section heading created by [`MenuItem::section`].
    Section,
}

impl Part for MenuPart {
    fn name(&self) -> &str {
        match self {
            Self::Popup => "popup",
            Self::Item => "item",
            Self::DestructiveItem => "destructive_item",
            Self::Label => "label",
            Self::Shortcut => "shortcut",
            Self::Icon => "icon",
            Self::Indicator => "indicator",
            Self::Chevron => "chevron",
            Self::Separator => "separator",
            Self::Section => "section",
        }
    }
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

    /// Marks this item as a destructive action styled via [`MenuPart::DestructiveItem`].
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
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    transition_duration: Duration,
}

impl MenuStyleContext {
    fn resolve(
        &self,
        r: &ReadContext<'_>,
        states: crate::style::StateSelector,
        parts: &[&str],
    ) -> Result<ResolvedMenuParts> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<_, StyleError> {
            let recipe = state.styles.recipe("menu")?;
            if recipe
                .parts
                .iter()
                .any(|part| !MENU_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new("menu.parts", "unsupported menu part"));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                MENU_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, MENU_PARTS)?;
            }

            let variant = self.variant.as_deref();
            let mut resolved = Vec::with_capacity(parts.len());
            for part in parts {
                resolved.push(resolve_with_layers(
                    recipe,
                    variant,
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    &states,
                    Some(*part),
                )?);
            }
            Ok((
                resolved,
                !state.reduced_motion && !self.transition_duration.is_zero(),
                material_mode,
            ))
        };

        Ok(build())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct MenuPanelVisual {
    min_width: Length,
    padding_top: AbsoluteLength,
    padding_bottom: AbsoluteLength,
    padding_left: AbsoluteLength,
    padding_right: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    bg: Fill,
    shadows: Rc<[BoxShadow]>,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    separator_height: AbsoluteLength,
    separator_py: AbsoluteLength,
    separator_px: AbsoluteLength,
    separator_bg: Fill,
    section_px: AbsoluteLength,
    section_pt: AbsoluteLength,
    section_pb: AbsoluteLength,
    section_font_size: AbsoluteLength,
    section_font_weight: u16,
    section_fg: Rgba,
    item_min_height: AbsoluteLength,
    animations_enabled: bool,
    error: Option<StyleError>,
}

impl MenuPanelVisual {
    fn fallback(error: StyleError) -> Self {
        Self {
            min_width: px(184.0).into(),
            padding_top: px(4.0).into(),
            padding_bottom: px(4.0).into(),
            padding_left: px(4.0).into(),
            padding_right: px(4.0).into(),
            gap: px(2.0).into(),
            radius: px(8.0).into(),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: Rgba::new(226, 232, 240, 255),
            bg: Fill::from(rgb(0xffffff)),
            shadows: Rc::from([]),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            separator_height: px(1.0).into(),
            separator_py: px(4.0).into(),
            separator_px: px(6.0).into(),
            separator_bg: Fill::from(Rgba::new(226, 232, 240, 255)),
            section_px: px(10.0).into(),
            section_pt: px(6.0).into(),
            section_pb: px(3.0).into(),
            section_font_size: px(11.0).into(),
            section_font_weight: 600,
            section_fg: rgb(0x64748b),
            item_min_height: px(30.0).into(),
            animations_enabled: false,
            error: Some(error),
        }
    }

    fn row_reveal_bounds(&self, items: &[MenuItem], target_idx: usize) -> (Origin, Size) {
        let px_val = |len: AbsoluteLength| match len {
            AbsoluteLength::Pixels(p) => p.get(),
            AbsoluteLength::Rem(r) => r * 16.0,
        };
        let gap = px_val(self.gap);
        let item_h = px_val(self.item_min_height).max(24.0);
        let sep_h = px_val(self.separator_height) + 2.0 * px_val(self.separator_py);
        let sec_h = px_val(self.section_pt)
            + px_val(self.section_pb)
            + px_val(self.section_font_size) * 1.4;
        let mut y = px_val(self.padding_top);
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

#[derive(Clone, Debug, PartialEq)]
struct MenuItemVisual {
    min_height: Length,
    padding_x: AbsoluteLength,
    padding_y: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    shortcut_fg: Rgba,
    shortcut_font_size: AbsoluteLength,
    icon_size: Length,
    icon_fg: Rgba,
    indicator_size: Length,
    indicator_fg: Rgba,
    chevron_size: Length,
    chevron_fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    opacity: f32,
    cursor: Cursor,
    error: Option<StyleError>,
}

impl MenuItemVisual {
    fn fallback(error: StyleError) -> Self {
        Self {
            min_height: px(30.0).into(),
            padding_x: px(10.0).into(),
            padding_y: px(5.0).into(),
            gap: px(8.0).into(),
            radius: px(6.0).into(),
            bg: Fill::from(Rgba::new(0, 0, 0, 0)),
            fg: rgb(0x0f172a),
            shortcut_fg: rgb(0x64748b),
            shortcut_font_size: px(12.0).into(),
            icon_size: px(15.0).into(),
            icon_fg: rgb(0x475569),
            indicator_size: px(14.0).into(),
            indicator_fg: rgb(0x2563eb),
            chevron_size: px(13.0).into(),
            chevron_fg: rgb(0x64748b),
            font_size: px(14.0).into(),
            font_weight: 400,
            opacity: 1.0,
            cursor: Cursor::Default,
            error: Some(error),
        }
    }
}

fn menu_size_patch(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .min_w(px(160.0))
            .part(PartName_popup(), |s| s.min_w(px(160.0)).p(px(3.0)))
            .part(PartName_item(), |s| {
                s.min_h(px(26.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .gap(px(6.0))
                    .text_size(px(13.0))
            })
            .part(PartName_label(), |s| s.text_size(px(13.0)))
            .part(PartName_shortcut(), |s| s.text_size(px(11.0)))
            .part(PartName_icon(), |s| s.w(px(13.0)).h(px(13.0)))
            .part(PartName_indicator(), |s| s.w(px(12.0)).h(px(12.0)))
            .part(PartName_chevron(), |s| s.w(px(12.0)).h(px(12.0)))
            .part(PartName_section(), |s| {
                s.px(px(8.0)).pt(px(4.0)).pb(px(2.0)).text_size(px(10.5))
            }),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .min_w(px(210.0))
            .part(PartName_popup(), |s| s.min_w(px(210.0)).p(px(6.0)))
            .part(PartName_item(), |s| {
                s.min_h(px(36.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .gap(px(10.0))
                    .text_size(px(15.0))
            })
            .part(PartName_label(), |s| s.text_size(px(15.0)))
            .part(PartName_shortcut(), |s| s.text_size(px(13.0)))
            .part(PartName_icon(), |s| s.w(px(17.0)).h(px(17.0)))
            .part(PartName_indicator(), |s| s.w(px(15.0)).h(px(15.0)))
            .part(PartName_chevron(), |s| s.w(px(14.0)).h(px(14.0)))
            .part(PartName_section(), |s| {
                s.px(px(12.0)).pt(px(7.0)).pb(px(4.0)).text_size(px(12.0))
            }),
    })
}

#[allow(non_snake_case)]
fn PartName_popup() -> crate::style::PartName {
    crate::style::PartName("popup".into())
}
#[allow(non_snake_case)]
fn PartName_item() -> crate::style::PartName {
    crate::style::PartName("item".into())
}
#[allow(non_snake_case)]
fn PartName_label() -> crate::style::PartName {
    crate::style::PartName("label".into())
}
#[allow(non_snake_case)]
fn PartName_shortcut() -> crate::style::PartName {
    crate::style::PartName("shortcut".into())
}
#[allow(non_snake_case)]
fn PartName_icon() -> crate::style::PartName {
    crate::style::PartName("icon".into())
}
#[allow(non_snake_case)]
fn PartName_indicator() -> crate::style::PartName {
    crate::style::PartName("indicator".into())
}
#[allow(non_snake_case)]
fn PartName_chevron() -> crate::style::PartName {
    crate::style::PartName("chevron".into())
}
#[allow(non_snake_case)]
fn PartName_section() -> crate::style::PartName {
    crate::style::PartName("section".into())
}

fn compute_panel_visual(
    r: &ReadContext<'_>,
    style_cx: &MenuStyleContext,
    focus_visible: Signal<bool>,
) -> anyhow::Result<MenuPanelVisual> {
    let is_focus_visible = *r.read(focus_visible)?;
    let states = build_state_selector(false, false, false, is_focus_visible, false, false);
    let (resolved, animations_enabled) =
        match style_cx.resolve(r, states, &["popup", "separator", "section", "item"])? {
            Ok((parts, anim, _)) => (parts, anim),
            Err(err) => return Ok(MenuPanelVisual::fallback(err)),
        };
    let [popup, separator, section, item] =
        resolved.try_into().expect("resolved four menu panel parts");

    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring(is_focus_visible, false, &popup.focus_ring_color);

    let default_border = Rgba::new(226, 232, 240, 255);
    let surface_fill = Fill::from(resolved_color(&popup.background, rgb(0xffffff)));
    let separator_fill = Fill::from(resolved_color(&separator.background, default_border));

    Ok(MenuPanelVisual {
        min_width: Length::from(resolved_px(&popup.min_width, 184.0)),
        padding_top: resolved_px(&popup.padding_top, 4.0).into(),
        padding_bottom: resolved_px(&popup.padding_bottom, 4.0).into(),
        padding_left: resolved_px(&popup.padding_left, 4.0).into(),
        padding_right: resolved_px(&popup.padding_right, 4.0).into(),
        gap: resolved_px(&popup.gap, 2.0).into(),
        radius: resolved_px(&popup.radius, 8.0).into(),
        border_width: resolved_px(&popup.border_width, 1.0).into(),
        border_style: popup.border_style.unwrap_or(BorderStyle::Solid),
        border_color: resolved_color(&popup.border_color, default_border),
        bg: surface_fill,
        shadows: resolved_shadows(&popup.shadows),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        separator_height: resolved_px(&separator.height, 1.0).into(),
        separator_py: resolved_px(&separator.padding_top, 4.0).into(),
        separator_px: resolved_px(&separator.padding_left, 6.0).into(),
        separator_bg: separator_fill,
        section_px: resolved_px(&section.padding_left, 10.0).into(),
        section_pt: resolved_px(&section.padding_top, 6.0).into(),
        section_pb: resolved_px(&section.padding_bottom, 3.0).into(),
        section_font_size: resolved_px(&section.font_size, 11.0).into(),
        section_font_weight: section.font_weight.unwrap_or(600),
        section_fg: resolved_color(&section.foreground, rgb(0x64748b)),
        item_min_height: resolved_px(&item.min_height, 30.0).into(),
        animations_enabled,
        error: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_item_visual(
    r: &ReadContext<'_>,
    style_cx: &MenuStyleContext,
    idx: usize,
    destructive: bool,
    disabled_prop: &Property<bool>,
    highlighted: Signal<Option<usize>>,
    hovered: Signal<bool>,
) -> anyhow::Result<MenuItemVisual> {
    let disabled = r.read_prop(disabled_prop)?;
    let is_highlighted = !disabled && *r.read(highlighted)? == Some(idx);
    let is_hovered = !disabled && *r.read(hovered)?;
    let states = build_state_selector(disabled, is_hovered, false, false, is_highlighted, false);
    let parts = [
        "item",
        "destructive_item",
        "label",
        "shortcut",
        "icon",
        "indicator",
        "chevron",
    ];
    let resolved = match style_cx.resolve(r, states, &parts)? {
        Ok((resolved, _, _)) => resolved,
        Err(err) => return Ok(MenuItemVisual::fallback(err)),
    };
    let [
        item,
        destructive_item,
        label,
        shortcut,
        icon,
        indicator,
        chevron,
    ] = resolved.try_into().expect("resolved seven menu item parts");

    let transparent = Rgba::new(0, 0, 0, 0);
    let base_bg = Fill::from(resolved_color(&item.background, transparent));
    let bg = if destructive && !matches!(destructive_item.background, Resolved::Unset) {
        Fill::from(resolved_color(&destructive_item.background, transparent))
    } else {
        base_bg
    };

    let base_fg = resolved_color(
        &label.foreground,
        resolved_color(&item.foreground, rgb(0x0f172a)),
    );
    let fg = if destructive {
        resolved_color(&destructive_item.foreground, base_fg)
    } else {
        base_fg
    };
    let default_icon_fg = if destructive { fg } else { rgb(0x475569) };

    Ok(MenuItemVisual {
        min_height: Length::from(resolved_px(&item.min_height, 30.0)),
        padding_x: resolved_px(&item.padding_left, 10.0).into(),
        padding_y: resolved_px(&item.padding_top, 5.0).into(),
        gap: resolved_px(&item.gap, 8.0).into(),
        radius: resolved_px(&item.radius, 6.0).into(),
        bg,
        fg,
        shortcut_fg: resolved_color(&shortcut.foreground, rgb(0x64748b)),
        shortcut_font_size: resolved_px(&shortcut.font_size, 12.0).into(),
        icon_size: Length::from(resolved_px(&icon.width, 15.0)),
        icon_fg: if destructive && !disabled {
            fg
        } else {
            resolved_color(&icon.foreground, default_icon_fg)
        },
        indicator_size: Length::from(resolved_px(&indicator.width, 14.0)),
        indicator_fg: resolved_color(&indicator.foreground, rgb(0x2563eb)),
        chevron_size: Length::from(resolved_px(&chevron.width, 13.0)),
        chevron_fg: resolved_color(&chevron.foreground, rgb(0x64748b)),
        font_size: resolved_px(&label.font_size, resolved_px(&item.font_size, 14.0).get()).into(),
        font_weight: label.font_weight.or(item.font_weight).unwrap_or(400),
        opacity: if destructive {
            resolved_opacity(
                &destructive_item.opacity,
                resolved_opacity(&item.opacity, 1.0),
            )
        } else {
            resolved_opacity(&item.opacity, 1.0)
        },
        cursor: if disabled {
            Cursor::Default
        } else {
            Cursor::Pointer
        },
        error: None,
    })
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

struct TypeaheadState {
    query: String,
    last_key: Instant,
}

impl Default for TypeaheadState {
    fn default() -> Self {
        Self {
            query: String::new(),
            last_key: Instant::now() - TYPEAHEAD_TIMEOUT,
        }
    }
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
        if now.saturating_duration_since(self.last_key) > TYPEAHEAD_TIMEOUT {
            self.query.clear();
        }
        self.last_key = now;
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
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    accessible_label: Option<Property<SharedString>>,
    key_bindings: Vec<(Shortcut, MenuAction)>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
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
            size: None,
            variant: None,
            icons: WidgetIcons::default(),
            accessible_label: None,
            key_bindings: default_menu_bindings(),
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    fn style_context(
        &self,
        runtime: ThemeRuntime,
        ancestor_scopes: Rc<[ThemeScope]>,
    ) -> MenuStyleContext {
        MenuStyleContext {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes.clone(),
            variant: self.variant.clone(),
            size_layer: menu_size_patch(self.size),
            instance_patch: self.style.clone(),
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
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
    is_submenu: bool,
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
    let entrance = EntranceMotion::new(
        cx,
        initial_panel.animations_enabled,
        style_cx.transition_duration,
    );

    let panel_shell = div()
        .min_w(Property::from_signal(panel_visual, |v| v.min_width))
        .max_h(max_height)
        .relative()
        .flex()
        .flex_col()
        .items_stretch()
        .rounded(Property::from_signal(panel_visual, |v| v.radius))
        .border(Property::from_signal(panel_visual, |v| v.border_width))
        .border_style(Property::from_signal(panel_visual, |v| v.border_style))
        .border_color(Property::from_signal(panel_visual, |v| v.border_color))
        .bg(Property::from_signal(panel_visual, |v| {
            Background::Fixed(v.bg.clone())
        }))
        .shadow(Property::from_signal(panel_visual, |v| v.shadows.clone()))
        .outline_style(Property::from_signal(panel_visual, |v| v.outline_style))
        .outline_width(Property::from_signal(panel_visual, |v| v.outline_width))
        .outline_offset(Property::from_signal(panel_visual, |v| v.outline_offset))
        .outline_color(Property::from_signal(panel_visual, |v| v.outline_color))
        .opacity(Property::from_signal(entrance.progress(), |&p| p))
        .transform(Property::from_signal(entrance.progress(), move |&p| {
            placement_entrance_transform(placement, p, 6.0)
        }))
        .on_frame_when(entrance.active(), {
            let entrance = entrance.clone();
            move |now, cx| entrance.step(now, cx)
        })
        .focusable()
        .auto_focus()
        .key_context(key_context::MENU)
        .role(Role::Menu)
        .label(panel_label)
        .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
        .on_blur(move |cx| cx.set(focus_visible, false));

    let mut panel = div()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(&scroll_handle)
        .flex()
        .flex_col()
        .items_stretch()
        .pt(Property::from_signal(panel_visual, |v| v.padding_top))
        .pb(Property::from_signal(panel_visual, |v| v.padding_bottom))
        .pl(Property::from_signal(panel_visual, |v| v.padding_left))
        .pr(Property::from_signal(panel_visual, |v| v.padding_right))
        .gap(Property::from_signal(panel_visual, |v| v.gap));

    for (idx, item) in items.iter().enumerate() {
        match &item.kind {
            MenuItemKind::Separator => {
                panel = panel.child(
                    div()
                        .w_full()
                        .py(Property::from_signal(panel_visual, |v| v.separator_py))
                        .px(Property::from_signal(panel_visual, |v| v.separator_px))
                        .flex_shrink(0.0)
                        .child(
                            div()
                                .w_full()
                                .h(Property::from_signal(panel_visual, |v| v.separator_height))
                                .bg(Property::from_signal(panel_visual, |v| {
                                    Background::Fixed(v.separator_bg.clone())
                                })),
                        ),
                );
            }
            MenuItemKind::Section(label) => {
                panel = panel.child(
                    div()
                        .px(Property::from_signal(panel_visual, |v| v.section_px))
                        .pt(Property::from_signal(panel_visual, |v| v.section_pt))
                        .pb(Property::from_signal(panel_visual, |v| v.section_pb))
                        .flex_shrink(0.0)
                        .child(
                            text(label.clone())
                                .text_size(Property::from_signal(panel_visual, |v| {
                                    v.section_font_size
                                }))
                                .font_weight(Property::from_signal(panel_visual, |v| {
                                    v.section_font_weight
                                }))
                                .text_color(Property::from_signal(panel_visual, |v| v.section_fg))
                                .truncate(),
                        ),
                );
            }
            MenuItemKind::Action { .. }
            | MenuItemKind::Checkbox { .. }
            | MenuItemKind::Radio { .. }
            | MenuItemKind::Submenu { .. } => {
                let hovered = cx.signal(false);
                let destructive = item.destructive;
                let item_disabled = item.disabled.clone();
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
                                highlighted,
                                hovered,
                            )
                        }
                    })
                    .expect("menu item visual");

                let label_prop = item
                    .label_prop()
                    .expect("interactive menu item has label")
                    .clone();

                let mut row = div()
                    .w_full()
                    .min_h(Property::from_signal(item_visual, |v| v.min_height))
                    .px(Property::from_signal(item_visual, |v| v.padding_x))
                    .py(Property::from_signal(item_visual, |v| v.padding_y))
                    .gap(Property::from_signal(item_visual, |v| v.gap))
                    .rounded(Property::from_signal(item_visual, |v| v.radius))
                    .bg(Property::from_signal(item_visual, |v| {
                        Background::Fixed(v.bg.clone())
                    }))
                    .opacity(Property::from_signal(item_visual, |v| v.opacity))
                    .cursor(Property::from_signal(item_visual, |v| v.cursor))
                    .flex()
                    .items_center()
                    .flex_shrink(0.0)
                    .role(Role::MenuItem)
                    .label(label_prop.clone())
                    .disabled(item_disabled.clone());

                if has_indicators {
                    let indicator_size = Property::from_signal(item_visual, |v| v.indicator_size);
                    let indicator_color = cx
                        .derived(move |r| Ok(r.read(item_visual)?.indicator_fg))
                        .expect("indicator color");
                    let mut indicator_slot = div()
                        .w(indicator_size.clone())
                        .h(indicator_size.clone())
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
                            indicator_slot = indicator_slot.child(dot);
                        }
                        _ => {}
                    }
                    row = row.child(indicator_slot);
                }

                if has_icons {
                    let icon_size = Property::from_signal(item_visual, |v| v.icon_size);
                    let icon_color = cx
                        .derived(move |r| Ok(r.read(item_visual)?.icon_fg))
                        .expect("menu icon color");
                    let mut icon_slot = div()
                        .w(icon_size.clone())
                        .h(icon_size.clone())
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

                row = row.child(
                    div().flex_1().min_w(px(0.0)).child(
                        text(label_prop.clone())
                            .text_size(Property::from_signal(item_visual, |v| v.font_size))
                            .font_weight(Property::from_signal(item_visual, |v| v.font_weight))
                            .text_color(Property::from_signal(item_visual, |v| v.fg))
                            .truncate(),
                    ),
                );

                if let Some(shortcut) = &item.shortcut {
                    row = row.child(
                        text(shortcut.to_property())
                            .text_size(Property::from_signal(item_visual, |v| v.shortcut_font_size))
                            .text_color(Property::from_signal(item_visual, |v| v.shortcut_fg))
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
                    let chevron_size = Property::from_signal(item_visual, |v| v.chevron_size);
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

                    let sub_overlay = Overlay::new(Property::from_signal(is_sub_open, |&v| v), {
                        let sub_items_rc = Rc::clone(&sub_items_rc);
                        let style_cx = Rc::clone(&style_cx);
                        let resolved_icons = resolved_icons.clone();
                        let sub_label = sub_label.clone();
                        let key_bindings = Rc::clone(&key_bindings);
                        let close_sub = Rc::clone(&close_sub);
                        let close_all = Rc::clone(&close_all);
                        move || {
                            let sub_items_rc = Rc::clone(&sub_items_rc);
                            let style_cx = Rc::clone(&style_cx);
                            let resolved_icons = resolved_icons.clone();
                            let sub_label = sub_label.clone();
                            let key_bindings = Rc::clone(&key_bindings);
                            let close_sub = Rc::clone(&close_sub);
                            let close_all = Rc::clone(&close_all);
                            component(move |cx| {
                                render_menu_panel(
                                    Rc::clone(&sub_items_rc),
                                    Rc::clone(&style_cx),
                                    resolved_icons.clone(),
                                    max_height,
                                    sub_label.clone(),
                                    OverlayPlacement::Right,
                                    true,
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

                panel = panel.child(row);
            }
        }
    }

    let panel_shell = panel_shell
        .child(panel)
        .child(
            ThemedScrollbar::vertical(&scroll_handle)
                .variant("thin")
                .theme(style_cx.runtime)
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
        self.config.size = Some(size);
        self
    }

    /// Selects a named `"menu"` recipe variant (`"default"` or `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.config.variant = Some(name.into());
        self
    }

    /// Overrides the surface material preference resolved from [`crate::ThemeRuntime`].
    pub fn material(mut self, material: MaterialPreference) -> Self {
        self.config.material = material;
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.config.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.config.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.config.dynamic_style = Some(patch);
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

    /// Validates this menu's scopes, instance style patch, and optional variant against `context`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "menu",
            MENU_PARTS,
            &self.config.scopes,
            &self.config.style,
            self.config.variant.as_deref(),
        )
    }
}

impl WidgetStyled for DropdownMenu {
    type Part = MenuPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.config.style
    }
}

impl Render for DropdownMenu {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.config.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let style_cx = Rc::new(self.config.style_context(runtime, ancestor_scopes.clone()));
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

        let popup_overlay = Overlay::new(Property::from_signal(effective_open, |&v| v), {
            let items = Rc::clone(&items);
            let style_cx = Rc::clone(&style_cx);
            let resolved_icons = resolved_icons.clone();
            let panel_label = panel_label.clone();
            let key_bindings = Rc::clone(&key_bindings);
            let close_all = Rc::clone(&set_open);
            move || {
                let items = Rc::clone(&items);
                let style_cx = Rc::clone(&style_cx);
                let resolved_icons = resolved_icons.clone();
                let panel_label = panel_label.clone();
                let key_bindings = Rc::clone(&key_bindings);
                let close_all = Rc::clone(&close_all);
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
                        false,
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
                let chevron = resolved_icons.resolve(BuiltinIcon::ChevronDown);
                let mut button = Button::new(label)
                    .suffix_icon(chevron)
                    .disabled(disabled_prop.clone())
                    .selected(Property::from_signal(effective_open, |&open| open))
                    .expanded(Property::from_signal(effective_open, |&open| open))
                    .theme(runtime)
                    .transition_duration(self.config.transition_duration)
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
                match self.config.material {
                    MaterialPreference::Fixed(mode) => button = button.material_mode(mode),
                    MaterialPreference::Dynamic(sig) => button = button.material_mode_signal(sig),
                    MaterialPreference::Follow => {}
                }
                if let Some(handle) = self.focus_handle {
                    button = button.focus_handle(handle);
                }
                if let Some(size) = self.config.size {
                    button = button.size(size);
                }
                if let Some(variant) = variant {
                    button = button.variant(variant);
                }
                if let Some(icon) = icon {
                    button = button.icon(icon);
                }
                for scope in &self.config.scopes {
                    button = button.scope(scope.clone());
                }
                button.into_element()
            }
            DropdownTriggerKind::Custom(make) => {
                let handle = MenuTrigger {
                    effective_open,
                    set_open: Rc::clone(&set_open),
                };
                let func = make.borrow_mut().take().expect("dropdown custom trigger");
                func(handle)
            }
        };

        div()
            .flex()
            .items_center()
            .flex_shrink(0.0)
            .track_anchor(anchor)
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
        self.config.size = Some(size);
        self
    }

    /// Selects a named `"menu"` recipe variant (`"default"` or `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.config.variant = Some(name.into());
        self
    }

    /// Overrides the surface material preference resolved from [`crate::ThemeRuntime`].
    pub fn material(mut self, material: MaterialPreference) -> Self {
        self.config.material = material;
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.config.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.config.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.config.dynamic_style = Some(patch);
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

    /// Validates this menu's scopes, instance style patch, and optional variant against `context`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "menu",
            MENU_PARTS,
            &self.config.scopes,
            &self.config.style,
            self.config.variant.as_deref(),
        )
    }
}

impl WidgetStyled for ContextMenu {
    type Part = MenuPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.config.style
    }
}

impl Render for ContextMenu {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.config.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let style_cx = Rc::new(self.config.style_context(runtime, ancestor_scopes));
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

        let disabled_prop = self.config.disabled;
        let items: Rc<[MenuItem]> = Rc::from(self.config.items);
        let key_bindings: Rc<[(Shortcut, MenuAction)]> = Rc::from(self.config.key_bindings);
        let max_height = self.config.max_height;
        let panel_label = self
            .config
            .accessible_label
            .unwrap_or_else(|| SharedString::from("Context Menu").into());

        let make_overlay = |open_prop: Property<bool>| {
            let items = Rc::clone(&items);
            let style_cx = Rc::clone(&style_cx);
            let resolved_icons = resolved_icons.clone();
            let panel_label = panel_label.clone();
            let key_bindings = Rc::clone(&key_bindings);
            let close_all = Rc::clone(&set_open);
            Overlay::new(open_prop, move || {
                let items = Rc::clone(&items);
                let style_cx = Rc::clone(&style_cx);
                let resolved_icons = resolved_icons.clone();
                let panel_label = panel_label.clone();
                let key_bindings = Rc::clone(&key_bindings);
                let close_all = Rc::clone(&close_all);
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
                        false,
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

        let point_overlay = make_overlay(Property::from_signal(pointer_open, |&v| v)).at_point(
            point,
            AnchorOptions::new()
                .placement(OverlayPlacement::Below)
                .alignment(OverlayAlignment::Start)
                .gap(px(0.0))
                .viewport_padding(px(8.0))
                .flip(true)
                .clamp(true),
        );
        let anchored_overlay = make_overlay(Property::from_signal(keyboard_open, |&v| v)).anchored(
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
            .on_context_menu({
                let disabled_prop = disabled_prop.clone();
                let set_open = Rc::clone(&set_open);
                move |event, cx| {
                    if disabled_prop.read_in(cx)? {
                        return Ok(());
                    }
                    cx.set(opened_by_keyboard, false)?;
                    cx.set(point, event.sample.position)?;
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
