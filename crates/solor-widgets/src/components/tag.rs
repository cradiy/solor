//! Compact status, filter, or removable [`Tag`] chip widget.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Checked, Context, Fill, FocusHandle, IntoElement, Length, Pixels,
    Pressable, ReadContext, Render, Rgba, SharedString, Signal, Styled, Transition,
    TransitionProperty, div, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
    read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_background,
    resolved_border_fill, resolved_color, resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, PartName, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type SelectChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;

const TAG_PARTS: &[&str] = &["label", "icon", "close_button"];

/// Sub-part selectors exposed by [`Tag`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TagPart {
    /// Text label inside the tag.
    Label,
    /// Optional leading icon inside the tag.
    Icon,
    /// Optional trailing dismiss button when [`Tag::closable`] or [`Tag::on_close`] is set.
    CloseButton,
}

impl Part for TagPart {
    fn name(&self) -> &str {
        match self {
            Self::Label => "label",
            Self::Icon => "icon",
            Self::CloseButton => "close_button",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TagVisual {
    height: Length,
    min_width: Length,
    padding_top: Pixels,
    padding_right: Pixels,
    padding_bottom: Pixels,
    padding_left: Pixels,
    gap: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    label_fg: Rgba,
    label_size: Pixels,
    label_weight: u16,
    icon_size: Pixels,
    icon_fg: Rgba,
    close_size: Pixels,
    close_radius: Pixels,
    close_bg: Fill,
    close_fg: Rgba,
    close_outline_style: BorderStyle,
    close_outline_width: AbsoluteLength,
    close_outline_offset: AbsoluteLength,
    close_outline_color: Rgba,
    animations_enabled: bool,
}

impl TagVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            height: Length::from(px(26.0)),
            min_width: Length::Auto,
            padding_top: px(0.0),
            padding_right: px(9.0),
            padding_bottom: px(0.0),
            padding_left: px(9.0),
            gap: px(5.0),
            radius: px(6.0).into(),
            bg: Fill::Solid(rgb(0xf0f0f0)),
            fg: err,
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            opacity: 1.0,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            label_fg: err,
            label_size: px(12.5),
            label_weight: 500,
            icon_size: px(13.0),
            icon_fg: err,
            close_size: px(16.0),
            close_radius: px(4.0),
            close_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            close_fg: err,
            close_outline_style: BorderStyle::None,
            close_outline_width: px(0.0).into(),
            close_outline_offset: px(0.0).into(),
            close_outline_color: Rgba::new(0, 0, 0, 0),
            animations_enabled: false,
        }
    }
}

fn tag_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .h(px(22.0))
                .px(px(7.0))
                .gap(px(4.0))
                .text_size(px(11.5))
                .part(PartName("label".into()), |s| s.text_size(px(11.5)))
                .part(PartName("icon".into()), |s| s.w(px(12.0)).h(px(12.0)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(14.0)).h(px(14.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .h(px(30.0))
                .px(px(11.0))
                .gap(px(6.0))
                .text_size(px(13.5))
                .part(PartName("label".into()), |s| s.text_size(px(13.5)))
                .part(PartName("icon".into()), |s| s.w(px(15.0)).h(px(15.0)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(18.0)).h(px(18.0))
                }),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_tag_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
    instance_scopes: &[ThemeScope],
    variant: Option<&str>,
    size_layer: Option<&StylePatch>,
    instance_patch: &StylePatch,
    validation_cache: &PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    disabled_sig: Signal<bool>,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
    selected_sig: Signal<bool>,
    close_hovered: Signal<bool>,
    close_pressed: Signal<bool>,
    close_focus_visible: Signal<bool>,
    interactive: bool,
    pill: bool,
) -> Result<TagVisual> {
    let state = r.read(runtime.state_signal())?;
    let disabled = *r.read(disabled_sig)?;
    let is_hovered = interactive && !disabled && *r.read(hovered)?;
    let is_pressed = interactive && !disabled && *r.read(pressed)?;
    let is_focus_visible = interactive && !disabled && *r.read(focus_visible)?;
    let is_selected = *r.read(selected_sig)?;
    let is_close_hovered = !disabled && *r.read(close_hovered)?;
    let is_close_pressed = !disabled && *r.read(close_pressed)?;
    let is_close_fv = !disabled && *r.read(close_focus_visible)?;
    let material_mode = resolve_material_mode(r, runtime, material_pref)?;
    let dynamic_style = read_dynamic_style(r, dynamic_patch)?;

    let build_visual = || -> std::result::Result<TagVisual, StyleError> {
        let recipe = state.styles.recipe("tag")?;
        if recipe
            .parts
            .iter()
            .any(|part| !TAG_PARTS.contains(&part.as_str()))
        {
            return Err(StyleError::new("tag.parts", "unsupported tag part"));
        }

        let context = build_resolve_context(state, ancestor_scopes, instance_scopes)?;
        validation_cache.validate(state.revision, instance_patch, &context, TAG_PARTS)?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, TAG_PARTS)?;
        }

        let states = build_state_selector(
            disabled,
            is_hovered,
            is_pressed,
            is_focus_visible,
            is_selected,
            false,
        );
        let close_states = build_state_selector(
            disabled,
            is_close_hovered,
            is_close_pressed,
            is_close_fv,
            false,
            false,
        );

        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let label = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("label"),
        )?;
        let icon = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("icon"),
        )?;
        let close_btn = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            size_layer,
            instance_patch,
            dynamic_style,
            &context,
            &close_states,
            Some("close_button"),
        )?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let fg = resolved_color(&root.foreground, rgb(0x202126));
        let (outline_style, outline_width, outline_offset, outline_color) =
            focus_ring(is_focus_visible, disabled, &root.focus_ring_color);
        let (close_outline_style, close_outline_width, close_outline_offset, close_outline_color) =
            focus_ring(is_close_fv, disabled, &close_btn.focus_ring_color);

        let radius = if pill {
            px(999.0).into()
        } else {
            resolved_px(&root.radius, 6.0).into()
        };

        Ok(TagVisual {
            height: match root.height {
                crate::style::Resolved::Value(h) => Length::from(h),
                _ => Length::from(px(26.0)),
            },
            min_width: match root.min_width {
                crate::style::Resolved::Value(w) => Length::from(w),
                _ => Length::Auto,
            },
            padding_top: resolved_px(&root.padding_top, 0.0),
            padding_right: resolved_px(&root.padding_right, 9.0),
            padding_bottom: resolved_px(&root.padding_bottom, 0.0),
            padding_left: resolved_px(&root.padding_left, 9.0),
            gap: resolved_px(&root.gap, 5.0),
            radius,
            bg: resolved_background(&root, rgb(0xf0f0f0)),
            fg,
            border_width: resolved_px(&root.border_width, 1.0),
            border_style: root.border_style.unwrap_or(BorderStyle::Solid),
            border_fill: resolved_border_fill(&root, rgb(0xe7e9ee)),
            opacity: resolved_opacity(&root.opacity, 1.0),
            outline_style,
            outline_width,
            outline_offset,
            outline_color,
            label_fg: resolved_color(&label.foreground, fg),
            label_size: resolved_px(&label.font_size, 12.5),
            label_weight: label.font_weight.unwrap_or(500),
            icon_size: resolved_px(&icon.width, 13.0),
            icon_fg: resolved_color(&icon.foreground, fg),
            close_size: resolved_px(&close_btn.width, 16.0),
            close_radius: resolved_px(&close_btn.radius, 4.0),
            close_bg: resolved_background(&close_btn, transparent),
            close_fg: resolved_color(&close_btn.foreground, fg),
            close_outline_style,
            close_outline_width,
            close_outline_offset,
            close_outline_color,
            animations_enabled: !state.reduced_motion,
        })
    };

    Ok(build_visual().unwrap_or_else(|_| TagVisual::error_fallback()))
}

/// Interactive or informational tag/chip widget supporting semantic variants, selection, and dismissal.
#[derive(Clone)]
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
    size: Option<ControlSize>,
    variant: Option<String>,
    focus_handle: Option<FocusHandle>,
    icons: WidgetIcons,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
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
            size: None,
            variant: None,
            focus_handle: None,
            icons: WidgetIcons::default(),
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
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
        self.size = Some(size);
        self
    }

    /// Selects a named recipe variant (`"neutral"`, `"outline"`, `"primary"`, `"accent"`,
    /// `"success"`, `"warning"`, `"error"`, or `"info"`).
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

    /// Pins this tag to a fixed [`MaterialMode`].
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

    /// Validates this tag's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "tag",
            TAG_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Tag {
    type Part = TagPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Tag {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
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

        let variant = self.variant;
        let size_layer = self.size.and_then(tag_size_patch);
        let instance_scopes = self.scopes;
        let instance_patch = self.style;
        let dynamic_patch = self.dynamic_style;
        let material_pref = self.material;
        let pill = self.pill;
        let validation_cache = PatchValidationCache::default();

        let visual = cx
            .derived(move |r| {
                compute_tag_visual(
                    r,
                    runtime,
                    &ancestor_scopes,
                    &instance_scopes,
                    variant.as_deref(),
                    size_layer.as_ref(),
                    &instance_patch,
                    &validation_cache,
                    dynamic_patch,
                    material_pref,
                    is_disabled,
                    hovered,
                    pressed,
                    focus_visible,
                    selected_sig,
                    close_hovered,
                    close_pressed,
                    close_focus_visible,
                    is_interactive,
                    pill,
                )
            })
            .expect("tag derived visual signal");

        let anim_duration = cx
            .read(visual)
            .map(|v| {
                if v.animations_enabled {
                    Duration::from_millis(120)
                } else {
                    Duration::ZERO
                }
            })
            .unwrap_or(Duration::ZERO);
        let timing = Transition::new(anim_duration).ease_out();

        let icon_color = cx
            .derived(move |r| Ok(r.read(visual)?.icon_fg))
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

        let label_el = text(self.label.clone())
            .whitespace_nowrap()
            .text_color(Property::from_signal(visual, |v| v.label_fg))
            .text_size(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.label_size)
            }))
            .font_weight(Property::from_signal(visual, |v| v.label_weight));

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
                    .w(Property::from_signal(visual, |v| {
                        Length::from(v.close_size)
                    }))
                    .h(Property::from_signal(visual, |v| {
                        Length::from(v.close_size)
                    }))
                    .rounded(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.close_radius)
                    }))
                    .bg(Property::from_signal(visual, |v| {
                        Background::Fixed(v.close_bg.clone())
                    }))
                    .outline_style(Property::from_signal(visual, |v| v.close_outline_style))
                    .outline_width(Property::from_signal(visual, |v| v.close_outline_width))
                    .outline_offset(Property::from_signal(visual, |v| v.close_outline_offset))
                    .outline_color(Property::from_signal(visual, |v| v.close_outline_color))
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
            .h(Property::from_signal(visual, |v| v.height))
            .min_w(Property::from_signal(visual, |v| v.min_width))
            .pt(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_top)
            }))
            .pr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_right)
            }))
            .pb(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_bottom)
            }))
            .pl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_left)
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.gap)
            }))
            .rounded(Property::from_signal(visual, |v| v.radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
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
                    .gap(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.gap)
                    }))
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

        root
    }
}
