//! Anchored floating content popover ([`Popover`]) for filters, forms, and inspector cards.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorHandle, AnchorOptions, AnyElement, Context, Fill, FocusHandle,
    IntoElement, Length, Overlay, OverlayAlignment, OverlayPlacement, ParentElement, Pixels,
    Pressable, ReadContext, Render, Rgba, ScrollHandle, SharedString, Signal, Styled, Transition,
    TransitionProperty, component, div,
    keyboard::{Key, NamedKey},
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Property},
    text,
};

use super::{
    Button, ThemedScrollbar,
    shared::{
        EntranceMotion, PatchValidationCache, build_resolve_context, build_state_selector,
        focus_ring, key_context, placement_entrance_transform, read_dynamic_style,
        resolve_material_mode, resolve_with_layers, resolved_color, resolved_px, resolved_shadows,
        validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{ComputedStyle, MaterialMode, Part, PartName, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type TriggerFactory = Box<dyn FnOnce(PopoverTrigger) -> AnyElement>;
type ContentFactory = Rc<dyn Fn(PopoverTrigger) -> AnyElement>;
type ResolvedPopoverParts =
    std::result::Result<(Vec<ComputedStyle>, bool, MaterialMode), StyleError>;

const POPOVER_PARTS: &[&str] = &[
    "popup",
    "header",
    "title",
    "description",
    "body",
    "close_button",
];

fn part(name: &str) -> PartName {
    PartName(name.into())
}

/// Sub-part selectors exposed by [`Popover`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PopoverPart {
    /// Anchored floating popover container box.
    Popup,
    /// Optional header container holding [`Self::Title`] and [`Self::Description`].
    Header,
    /// Popover heading text.
    Title,
    /// Secondary descriptive text beneath [`Self::Title`].
    Description,
    /// Body content wrapper inside the popover.
    Body,
    /// Optional top-right close button.
    CloseButton,
}

impl Part for PopoverPart {
    fn name(&self) -> &str {
        match self {
            Self::Popup => "popup",
            Self::Header => "header",
            Self::Title => "title",
            Self::Description => "description",
            Self::Body => "body",
            Self::CloseButton => "close_button",
        }
    }
}

/// Handle passed to [`Popover`] trigger and content builders to inspect or update open state.
#[derive(Clone)]
pub struct PopoverTrigger {
    effective_open: Signal<bool>,
    set_open: OpenChangeCallback,
}

impl PopoverTrigger {
    /// Returns the reactive boolean signal indicating whether the popover is currently open.
    pub fn open(&self) -> Signal<bool> {
        self.effective_open
    }

    /// Opens the popover if closed or closes it if open.
    pub fn toggle(&self, cx: &mut Context<'_>) -> Result<()> {
        let cur = *cx.read(self.effective_open)?;
        (self.set_open)(!cur, cx)
    }

    /// Opens the popover.
    pub fn open_popover(&self, cx: &mut Context<'_>) -> Result<()> {
        (self.set_open)(true, cx)
    }

    /// Closes the popover.
    pub fn close(&self, cx: &mut Context<'_>) -> Result<()> {
        (self.set_open)(false, cx)
    }
}

#[derive(Clone)]
struct PopoverStyleContext {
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

impl PopoverStyleContext {
    fn resolve(
        &self,
        r: &ReadContext<'_>,
        states: &crate::style::StateSelector,
        parts: &[&str],
    ) -> Result<ResolvedPopoverParts> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<_, StyleError> {
            let recipe = state.styles.recipe("popover")?;
            if recipe
                .parts
                .iter()
                .any(|p| !POPOVER_PARTS.contains(&p.as_str()))
            {
                return Err(StyleError::new("popover.parts", "unsupported popover part"));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                POPOVER_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, POPOVER_PARTS)?;
            }

            let variant = self.variant.as_deref();
            let mut resolved = Vec::with_capacity(parts.len());
            for part_name in parts {
                resolved.push(resolve_with_layers(
                    recipe,
                    variant,
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    states,
                    Some(*part_name),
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
struct PopoverVisual {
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
    header_gap: AbsoluteLength,
    title_font_size: AbsoluteLength,
    title_font_weight: u16,
    title_fg: Rgba,
    desc_font_size: AbsoluteLength,
    desc_font_weight: u16,
    desc_fg: Rgba,
    body_gap: AbsoluteLength,
    body_fg: Rgba,
    animations_enabled: bool,
}

impl PopoverVisual {
    fn fallback() -> Self {
        Self {
            min_width: px(240.0).into(),
            padding_top: px(14.0).into(),
            padding_bottom: px(14.0).into(),
            padding_left: px(14.0).into(),
            padding_right: px(14.0).into(),
            gap: px(10.0).into(),
            radius: px(10.0).into(),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: Rgba::new(226, 232, 240, 255),
            bg: Fill::from(rgb(0xffffff)),
            shadows: Rc::from([]),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            header_gap: px(2.0).into(),
            title_font_size: px(14.5).into(),
            title_font_weight: 600,
            title_fg: rgb(0x0f172a),
            desc_font_size: px(12.5).into(),
            desc_font_weight: 400,
            desc_fg: rgb(0x64748b),
            body_gap: px(8.0).into(),
            body_fg: rgb(0x0f172a),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PopoverCloseVisual {
    width: Length,
    height: Length,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
}

impl PopoverCloseVisual {
    fn fallback() -> Self {
        Self {
            width: px(24.0).into(),
            height: px(24.0).into(),
            radius: px(6.0).into(),
            bg: Fill::from(Rgba::new(0, 0, 0, 0)),
            fg: rgb(0x64748b),
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
        }
    }
}

fn popover_size_patch(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .min_w(px(200.0))
            .p(px(10.0))
            .gap(px(8.0))
            .part(part("popup"), |s| {
                s.min_w(px(200.0)).p(px(10.0)).gap(px(8.0))
            })
            .part(part("title"), |s| s.text_size(px(13.5)))
            .part(part("description"), |s| s.text_size(px(11.5))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .min_w(px(280.0))
            .p(px(18.0))
            .gap(px(12.0))
            .part(part("popup"), |s| {
                s.min_w(px(280.0)).p(px(18.0)).gap(px(12.0))
            })
            .part(part("title"), |s| s.text_size(px(15.5)))
            .part(part("description"), |s| s.text_size(px(13.5))),
    })
}

fn compute_popover_visual(
    r: &ReadContext<'_>,
    style_cx: &PopoverStyleContext,
    focus_visible: Signal<bool>,
) -> anyhow::Result<PopoverVisual> {
    let is_focus_visible = *r.read(focus_visible)?;
    let states = build_state_selector(false, false, false, is_focus_visible, false, false);
    let parts = ["popup", "header", "title", "description", "body"];
    let (resolved, animations_enabled) = match style_cx.resolve(r, &states, &parts)? {
        Ok((resolved, anim, _)) => (resolved, anim),
        Err(_) => return Ok(PopoverVisual::fallback()),
    };
    let [popup, header, title, description, body] =
        resolved.try_into().expect("resolved five popover parts");
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring(is_focus_visible, false, &popup.focus_ring_color);

    Ok(PopoverVisual {
        min_width: Length::from(resolved_px(&popup.min_width, 240.0)),
        padding_top: resolved_px(&popup.padding_top, 14.0).into(),
        padding_bottom: resolved_px(&popup.padding_bottom, 14.0).into(),
        padding_left: resolved_px(&popup.padding_left, 14.0).into(),
        padding_right: resolved_px(&popup.padding_right, 14.0).into(),
        gap: resolved_px(&popup.gap, 10.0).into(),
        radius: resolved_px(&popup.radius, 10.0).into(),
        border_width: resolved_px(&popup.border_width, 1.0).into(),
        border_style: popup.border_style.unwrap_or(BorderStyle::Solid),
        border_color: resolved_color(&popup.border_color, Rgba::new(226, 232, 240, 255)),
        bg: Fill::from(resolved_color(&popup.background, rgb(0xffffff))),
        shadows: resolved_shadows(&popup.shadows),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        header_gap: resolved_px(&header.gap, 2.0).into(),
        title_font_size: resolved_px(&title.font_size, 14.5).into(),
        title_font_weight: title.font_weight.unwrap_or(600),
        title_fg: resolved_color(&title.foreground, rgb(0x0f172a)),
        desc_font_size: resolved_px(&description.font_size, 12.5).into(),
        desc_font_weight: description.font_weight.unwrap_or(400),
        desc_fg: resolved_color(&description.foreground, rgb(0x64748b)),
        body_gap: resolved_px(&body.gap, 8.0).into(),
        body_fg: resolved_color(&body.foreground, rgb(0x0f172a)),
        animations_enabled,
    })
}

fn compute_popover_close_visual(
    r: &ReadContext<'_>,
    style_cx: &PopoverStyleContext,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
) -> anyhow::Result<PopoverCloseVisual> {
    let is_hovered = *r.read(hovered)?;
    let is_pressed = *r.read(pressed)?;
    let is_focus_visible = *r.read(focus_visible)?;
    let states = build_state_selector(
        false,
        is_hovered,
        is_pressed,
        is_focus_visible,
        false,
        false,
    );
    let resolved = match style_cx.resolve(r, &states, &["close_button"])? {
        Ok((resolved, _, _)) => resolved,
        Err(_) => return Ok(PopoverCloseVisual::fallback()),
    };
    let [close_btn] = resolved.try_into().expect("resolved close_button part");
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring(is_focus_visible, false, &close_btn.focus_ring_color);

    Ok(PopoverCloseVisual {
        width: Length::from(resolved_px(&close_btn.width, 24.0)),
        height: Length::from(resolved_px(&close_btn.height, 24.0)),
        radius: resolved_px(&close_btn.radius, 6.0).into(),
        bg: Fill::from(resolved_color(&close_btn.background, Rgba::new(0, 0, 0, 0))),
        fg: resolved_color(&close_btn.foreground, rgb(0x64748b)),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
    })
}

enum PopoverTriggerKind {
    Default {
        label: Property<SharedString>,
        variant: Option<String>,
        icon: Option<IconSource>,
    },
    Custom(RefCell<Option<TriggerFactory>>),
}

/// Anchored floating popover displaying rich interactive content near its trigger.
pub struct Popover {
    trigger: PopoverTriggerKind,
    content: ContentFactory,
    title: Option<Property<SharedString>>,
    description: Option<Property<SharedString>>,
    show_close_button: bool,
    placement: OverlayPlacement,
    alignment: OverlayAlignment,
    gap: Pixels,
    max_width: Pixels,
    max_height: Pixels,
    open: Option<Signal<bool>>,
    on_open_change: Option<OpenChangeCallback>,
    close_on_escape: bool,
    close_on_outside_click: bool,
    consume_outside_click: bool,
    disabled: Property<bool>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    accessible_label: Option<Property<SharedString>>,
    focus_handle: Option<FocusHandle>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    transition_duration: Duration,
}

impl Popover {
    /// Creates a popover with a built-in [`Button`] trigger displaying `label`.
    pub fn new<T: IntoElement>(
        label: impl Into<Property<SharedString>>,
        content: impl Fn(PopoverTrigger) -> T + 'static,
    ) -> Self {
        Self::with_trigger(
            PopoverTriggerKind::Default {
                label: label.into(),
                variant: None,
                icon: None,
            },
            content,
        )
    }

    /// Creates a popover driven by a caller-supplied trigger element constructed with [`PopoverTrigger`].
    pub fn custom<T: IntoElement, C: IntoElement>(
        trigger: impl FnOnce(PopoverTrigger) -> T + 'static,
        content: impl Fn(PopoverTrigger) -> C + 'static,
    ) -> Self {
        let boxed: TriggerFactory = Box::new(move |handle| trigger(handle).into_element());
        Self::with_trigger(
            PopoverTriggerKind::Custom(RefCell::new(Some(boxed))),
            content,
        )
    }

    fn with_trigger<C: IntoElement>(
        trigger: PopoverTriggerKind,
        content: impl Fn(PopoverTrigger) -> C + 'static,
    ) -> Self {
        Self {
            trigger,
            content: Rc::new(move |handle| content(handle).into_element()),
            title: None,
            description: None,
            show_close_button: false,
            placement: OverlayPlacement::Below,
            alignment: OverlayAlignment::Start,
            gap: px(6.0),
            max_width: px(360.0),
            max_height: px(420.0),
            open: None,
            on_open_change: None,
            close_on_escape: true,
            close_on_outside_click: true,
            consume_outside_click: true,
            disabled: false.into(),
            size: None,
            variant: None,
            icons: WidgetIcons::default(),
            accessible_label: None,
            focus_handle: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
            transition_duration: Duration::from_millis(120),
        }
    }

    /// Selects the recipe variant passed to the built-in trigger [`Button`] (ignored by [`Self::custom`]).
    pub fn trigger_variant(mut self, variant: impl Into<String>) -> Self {
        if let PopoverTriggerKind::Default { variant: slot, .. } = &mut self.trigger {
            *slot = Some(variant.into());
        }
        self
    }

    /// Places a leading icon on the built-in trigger [`Button`] (ignored by [`Self::custom`]).
    pub fn trigger_icon(mut self, icon: impl Into<IconSource>) -> Self {
        if let PopoverTriggerKind::Default { icon: slot, .. } = &mut self.trigger {
            *slot = Some(icon.into());
        }
        self
    }

    /// Sets an optional header title displayed at the top of the popover.
    pub fn title(mut self, title: impl Into<Property<SharedString>>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets an optional descriptive subtitle displayed under [`Self::title`].
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Controls whether a top-right dismiss button is shown inside the popover (`false` by default).
    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    /// Sets the preferred side of the trigger where the popover opens (`Below` by default).
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets cross-axis alignment against the trigger edge (`Start` by default).
    pub fn alignment(mut self, alignment: OverlayAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Sets spacing between the trigger and the popover along the placement axis (`6px` by default).
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap.max(px(0.0));
        self
    }

    /// Sets the maximum width of the popover panel (`360px` by default).
    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = width.max(px(120.0));
        self
    }

    /// Sets the maximum height of the popover panel before scrolling (`420px` by default).
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = height.max(px(80.0));
        self
    }

    /// Binds an external boolean signal controlling whether the popover is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Registers a callback invoked whenever user interaction opens or closes the popover.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Controls whether pressing `Escape` dismisses the popover (`true` by default).
    pub fn close_on_escape(mut self, close: bool) -> Self {
        self.close_on_escape = close;
        self
    }

    /// Controls whether clicking outside the popover dismisses it (`true` by default).
    pub fn close_on_outside_click(mut self, close: bool) -> Self {
        self.close_on_outside_click = close;
        self
    }

    /// Controls whether an outside click that dismisses the popover is consumed (`true` by default).
    pub fn consume_outside_click(mut self, consume: bool) -> Self {
        self.consume_outside_click = consume;
        self
    }

    /// Controls whether the built-in trigger ignores user interaction.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named `"popover"` recipe variant (`"default"` or `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Pins this popover to a fixed [`MaterialMode`], unsubscribing from global material changes.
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

    /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Overrides hover/open state transition duration.
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides built-in icons (close button glyph).
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets an explicit accessible label on the floating popover surface.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Attaches an external [`FocusHandle`] to the built-in trigger button.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Validates this popover's scopes, instance style patch, and optional variant against `"popover"`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "popover",
            POPOVER_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Popover {
    type Part = PopoverPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Popover {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let style_cx = Rc::new(PopoverStyleContext {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes.clone(),
            variant: self.variant,
            size_layer: popover_size_patch(self.size),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
            transition_duration: self.transition_duration,
        });

        let internal_open = cx.signal(false);
        let effective_open = self.open.unwrap_or(internal_open);
        let on_open_change = self.on_open_change;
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

        let trigger_handle = PopoverTrigger {
            effective_open,
            set_open: Rc::clone(&set_open),
        };

        let anchor = AnchorHandle::new();
        let disabled_prop = self.disabled;
        let title = self.title;
        let description = self.description;
        let show_close_button = self.show_close_button;
        let max_width = self.max_width;
        let max_height = self.max_height;
        let transition_duration = self.transition_duration;
        let placement = self.placement;
        let content_factory = self.content;

        let default_label: Property<SharedString> = match &self.trigger {
            PopoverTriggerKind::Default { label, .. } => label.clone(),
            PopoverTriggerKind::Custom(_) => SharedString::from("Popover").into(),
        };
        let panel_label = self
            .accessible_label
            .or_else(|| title.clone())
            .unwrap_or(default_label);

        let popup_overlay = Overlay::new(Property::from_signal(effective_open, |&v| v), {
            let style_cx = Rc::clone(&style_cx);
            let resolved_icons = Rc::clone(&resolved_icons);
            let set_open = Rc::clone(&set_open);
            let trigger_handle = trigger_handle.clone();
            move || {
                let style_cx = Rc::clone(&style_cx);
                let resolved_icons = Rc::clone(&resolved_icons);
                let set_open = Rc::clone(&set_open);
                let trigger_handle = trigger_handle.clone();
                let content_factory = Rc::clone(&content_factory);
                let title = title.clone();
                let description = description.clone();
                let panel_label = panel_label.clone();

                component(move |cx| {
                    let focus_visible = cx.signal(false);
                    let visual = cx
                        .derived({
                            let style_cx = Rc::clone(&style_cx);
                            move |r| compute_popover_visual(r, &style_cx, focus_visible)
                        })
                        .expect("popover visual");

                    let initial = cx.read(visual).expect("popover visual");
                    let timing = if initial.animations_enabled {
                        transition_duration
                    } else {
                        Duration::ZERO
                    };
                    let entrance = EntranceMotion::new(cx, initial.animations_enabled, timing);

                    let scroll_handle = ScrollHandle::new();

                    let panel = div()
                        .min_w(Property::from_signal(visual, |v| v.min_width))
                        .max_w(max_width)
                        .max_h(max_height)
                        .relative()
                        .rounded(Property::from_signal(visual, |v| v.radius))
                        .border(Property::from_signal(visual, |v| v.border_width))
                        .border_style(Property::from_signal(visual, |v| v.border_style))
                        .border_color(Property::from_signal(visual, |v| v.border_color))
                        .bg(Property::from_signal(visual, |v| {
                            Background::Fixed(v.bg.clone())
                        }))
                        .shadow(Property::from_signal(visual, |v| v.shadows.clone()))
                        .outline_style(Property::from_signal(visual, |v| v.outline_style))
                        .outline_width(Property::from_signal(visual, |v| v.outline_width))
                        .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
                        .outline_color(Property::from_signal(visual, |v| v.outline_color))
                        .opacity(Property::from_signal(entrance.progress(), |&p| p))
                        .transform(Property::from_signal(entrance.progress(), move |&p| {
                            placement_entrance_transform(placement, p, 6.0)
                        }))
                        .on_frame_when(entrance.active(), {
                            let entrance = entrance.clone();
                            move |now, cx| entrance.step(now, cx)
                        })
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .focusable()
                        .auto_focus()
                        .key_context(key_context::POPOVER)
                        .role(Role::Dialog)
                        .label(panel_label)
                        .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
                        .on_blur(move |cx| cx.set(focus_visible, false));

                    let mut viewport = div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .track_scroll(&scroll_handle)
                        .pt(Property::from_signal(visual, |v| v.padding_top))
                        .pb(Property::from_signal(visual, |v| v.padding_bottom))
                        .pl(Property::from_signal(visual, |v| v.padding_left))
                        .pr(Property::from_signal(visual, |v| v.padding_right))
                        .gap(Property::from_signal(visual, |v| v.gap));

                    let has_header = title.is_some() || description.is_some() || show_close_button;
                    if has_header {
                        let mut text_col = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap(Property::from_signal(visual, |v| v.header_gap));
                        if let Some(title_prop) = title {
                            text_col = text_col.child(
                                text(title_prop)
                                    .text_size(Property::from_signal(visual, |v| v.title_font_size))
                                    .font_weight(Property::from_signal(visual, |v| {
                                        v.title_font_weight
                                    }))
                                    .text_color(Property::from_signal(visual, |v| v.title_fg)),
                            );
                        }
                        if let Some(desc_prop) = description {
                            text_col = text_col.child(
                                text(desc_prop)
                                    .text_size(Property::from_signal(visual, |v| v.desc_font_size))
                                    .font_weight(Property::from_signal(visual, |v| {
                                        v.desc_font_weight
                                    }))
                                    .text_color(Property::from_signal(visual, |v| v.desc_fg)),
                            );
                        }

                        let mut header_row = div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(10.0))
                            .flex_shrink(0.0)
                            .child(text_col);

                        if show_close_button {
                            let close_hovered = cx.signal(false);
                            let close_pressed = cx.signal(false);
                            let close_focus_visible = cx.signal(false);
                            let close_visual = cx
                                .derived({
                                    let style_cx = Rc::clone(&style_cx);
                                    move |r| {
                                        compute_popover_close_visual(
                                            r,
                                            &style_cx,
                                            close_hovered,
                                            close_pressed,
                                            close_focus_visible,
                                        )
                                    }
                                })
                                .expect("popover close visual");
                            let icon_fg = cx
                                .derived(move |r| Ok(r.read(close_visual)?.fg))
                                .expect("popover close icon color");
                            let clear_icon = resolved_icons.resolve(BuiltinIcon::Clear).render(
                                &IconContext {
                                    size: Length::from(px(13.0)).into(),
                                    color: icon_fg,
                                },
                                cx,
                            );
                            let press_close = Pressable::new({
                                let set_open = Rc::clone(&set_open);
                                move |cx| set_open(false, cx)
                            })
                            .pressed_signal(close_pressed);

                            header_row = header_row.child(
                                div()
                                    .w(Property::from_signal(close_visual, |v| v.width))
                                    .h(Property::from_signal(close_visual, |v| v.height))
                                    .rounded(Property::from_signal(close_visual, |v| v.radius))
                                    .bg(Property::from_signal(close_visual, |v| {
                                        Background::Fixed(v.bg.clone())
                                    }))
                                    .outline_style(Property::from_signal(close_visual, |v| {
                                        v.outline_style
                                    }))
                                    .outline_width(Property::from_signal(close_visual, |v| {
                                        v.outline_width
                                    }))
                                    .outline_offset(Property::from_signal(close_visual, |v| {
                                        v.outline_offset
                                    }))
                                    .outline_color(Property::from_signal(close_visual, |v| {
                                        v.outline_color
                                    }))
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
                                    .on_focus_visible(move |vis, cx| {
                                        cx.set(close_focus_visible, vis)
                                    })
                                    .on_blur(move |cx| cx.set(close_focus_visible, false))
                                    .child(clear_icon),
                            );
                        }

                        viewport = viewport.child(header_row);
                    }

                    viewport = viewport.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_stretch()
                            .gap(Property::from_signal(visual, |v| v.body_gap))
                            .text_color(Property::from_signal(visual, |v| v.body_fg))
                            .child(content_factory(trigger_handle)),
                    );

                    panel.child(viewport).child(
                        ThemedScrollbar::vertical(&scroll_handle)
                            .variant("thin")
                            .theme(style_cx.runtime)
                            .overlay_vertical(px(4.0), px(4.0), px(2.0)),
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
        .dismiss_on_escape(self.close_on_escape)
        .dismiss_on_outside_pointer(self.close_on_outside_click)
        .consume_outside_pointer(self.consume_outside_click)
        .on_dismiss({
            let set_open = Rc::clone(&set_open);
            move |cx| set_open(false, cx)
        });

        let trigger_el = match self.trigger {
            PopoverTriggerKind::Default {
                label,
                variant,
                icon,
            } => {
                let mut button = Button::new(label)
                    .disabled(disabled_prop.clone())
                    .selected(Property::from_signal(effective_open, |&open| open))
                    .expanded(Property::from_signal(effective_open, |&open| open))
                    .theme(runtime)
                    .transition_duration(self.transition_duration)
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
                match self.material {
                    MaterialPreference::Fixed(mode) => button = button.material_mode(mode),
                    MaterialPreference::Dynamic(sig) => button = button.material_mode_signal(sig),
                    MaterialPreference::Follow => {}
                }
                if let Some(handle) = self.focus_handle {
                    button = button.focus_handle(handle);
                }
                if let Some(size) = self.size {
                    button = button.size(size);
                }
                if let Some(variant) = variant {
                    button = button.variant(variant);
                }
                if let Some(icon) = icon {
                    button = button.icon(icon);
                }
                for scope in &self.scopes {
                    button = button.scope(scope.clone());
                }
                button.into_element()
            }
            PopoverTriggerKind::Custom(make) => {
                let func = make.borrow_mut().take().expect("popover custom trigger");
                func(trigger_handle)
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
