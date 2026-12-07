//! Modal dialogs ([`Dialog`]) and confirmation alerts ([`AlertDialog`]) with focus trapping.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Overlay, OverlayPosition,
    ParentElement, Pixels, Pressable, ReadContext, Render, Rgba, ScrollHandle, SharedString,
    Signal, Styled, Transition, TransitionProperty, component, div, percent, provide_context, px,
    rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Display, Property, Transform},
    text,
};

use super::{
    Button, ThemedScrollbar,
    shared::{
        EntranceMotion, PatchValidationCache, build_resolve_context, build_state_selector,
        focus_ring, key_context, read_dynamic_style, resolve_material_mode, resolve_with_layers,
        resolved_color, resolved_px, resolved_shadows, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{ComputedStyle, MaterialMode, Part, PartName, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type SlotFactory = Rc<dyn Fn() -> AnyElement>;
type ActionCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;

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
type ResolvedDialogParts =
    std::result::Result<(Vec<ComputedStyle>, bool, MaterialMode), StyleError>;

const DIALOG_PARTS: &[&str] = &[
    "backdrop",
    "surface",
    "header",
    "title",
    "description",
    "body",
    "footer",
    "close_button",
];

const DEFAULT_BODY_CLIP_INSET: f32 = 6.0;

fn part(name: &str) -> PartName {
    PartName(name.into())
}

/// Sub-part selectors exposed by [`Dialog`] and [`AlertDialog`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogPart {
    /// Full-viewport modal scrim behind the dialog surface.
    Backdrop,
    /// Centered floating dialog container box.
    Surface,
    /// Header section grouping [`Self::Title`] and [`Self::Description`].
    Header,
    /// Dialog heading text.
    Title,
    /// Secondary subtitle / description text below the title.
    Description,
    /// Scrollable body content container.
    Body,
    /// Footer action strip aligned to the trailing edge.
    Footer,
    /// Optional top-right dismiss icon button.
    CloseButton,
}

impl Part for DialogPart {
    fn name(&self) -> &str {
        match self {
            Self::Backdrop => "backdrop",
            Self::Surface => "surface",
            Self::Header => "header",
            Self::Title => "title",
            Self::Description => "description",
            Self::Body => "body",
            Self::Footer => "footer",
            Self::CloseButton => "close_button",
        }
    }
}

#[derive(Clone)]
struct DialogStyleContext {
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
    width_override: Option<Pixels>,
}

impl DialogStyleContext {
    fn resolve(
        &self,
        r: &ReadContext<'_>,
        states: &crate::style::StateSelector,
        parts: &[&str],
    ) -> Result<ResolvedDialogParts> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<_, StyleError> {
            let recipe = state.styles.recipe("dialog")?;
            if recipe
                .parts
                .iter()
                .any(|p| !DIALOG_PARTS.contains(&p.as_str()))
            {
                return Err(StyleError::new("dialog.parts", "unsupported dialog part"));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                DIALOG_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, DIALOG_PARTS)?;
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
struct DialogVisual {
    backdrop_bg: Fill,
    surface_width: Length,
    surface_min_width: Length,
    surface_padding_top: Pixels,
    surface_padding_bottom: Pixels,
    surface_padding_left: Pixels,
    surface_padding_right: Pixels,
    surface_gap: Pixels,
    surface_radius: AbsoluteLength,
    surface_border_width: AbsoluteLength,
    surface_border_style: BorderStyle,
    surface_border_color: Rgba,
    surface_bg: Fill,
    surface_shadows: Rc<[BoxShadow]>,
    surface_outline_style: BorderStyle,
    surface_outline_width: AbsoluteLength,
    surface_outline_offset: AbsoluteLength,
    surface_outline_color: Rgba,
    header_gap: AbsoluteLength,
    title_font_size: AbsoluteLength,
    title_font_weight: u16,
    title_fg: Rgba,
    desc_font_size: AbsoluteLength,
    desc_font_weight: u16,
    desc_fg: Rgba,
    body_padding_top: Pixels,
    body_padding_bottom: Pixels,
    body_padding_left: Pixels,
    body_padding_right: Pixels,
    body_gap: AbsoluteLength,
    body_fg: Rgba,
    footer_gap: AbsoluteLength,
    animations_enabled: bool,
}

impl DialogVisual {
    fn fallback() -> Self {
        Self {
            backdrop_bg: Fill::from(Rgba::new(15, 23, 42, 115)),
            surface_width: px(460.0).into(),
            surface_min_width: px(300.0).into(),
            surface_padding_top: px(20.0),
            surface_padding_bottom: px(20.0),
            surface_padding_left: px(20.0),
            surface_padding_right: px(20.0),
            surface_gap: px(16.0),
            surface_radius: px(12.0).into(),
            surface_border_width: px(1.0).into(),
            surface_border_style: BorderStyle::Solid,
            surface_border_color: Rgba::new(226, 232, 240, 255),
            surface_bg: Fill::from(rgb(0xffffff)),
            surface_shadows: Rc::from([]),
            surface_outline_style: BorderStyle::None,
            surface_outline_width: px(0.0).into(),
            surface_outline_offset: px(0.0).into(),
            surface_outline_color: Rgba::new(0, 0, 0, 0),
            header_gap: px(4.0).into(),
            title_font_size: px(17.0).into(),
            title_font_weight: 600,
            title_fg: rgb(0x0f172a),
            desc_font_size: px(13.5).into(),
            desc_font_weight: 400,
            desc_fg: rgb(0x64748b),
            body_padding_top: px(DEFAULT_BODY_CLIP_INSET),
            body_padding_bottom: px(DEFAULT_BODY_CLIP_INSET),
            body_padding_left: px(0.0),
            body_padding_right: px(0.0),
            body_gap: px(12.0).into(),
            body_fg: rgb(0x0f172a),
            footer_gap: px(8.0).into(),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CloseButtonVisual {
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

impl CloseButtonVisual {
    fn fallback() -> Self {
        Self {
            width: px(28.0).into(),
            height: px(28.0).into(),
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

fn dialog_size_patch(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .w(px(380.0))
            .p(px(16.0))
            .gap(px(12.0))
            .part(part("surface"), |s| {
                s.w(px(380.0)).p(px(16.0)).gap(px(12.0))
            })
            .part(part("title"), |s| s.text_size(px(15.5)))
            .part(part("description"), |s| s.text_size(px(12.5))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .w(px(540.0))
            .p(px(24.0))
            .gap(px(20.0))
            .part(part("surface"), |s| {
                s.w(px(540.0)).p(px(24.0)).gap(px(20.0))
            })
            .part(part("title"), |s| s.text_size(px(19.0)))
            .part(part("description"), |s| s.text_size(px(14.5))),
    })
}

fn compute_dialog_visual(
    r: &ReadContext<'_>,
    style_cx: &DialogStyleContext,
    focus_visible: Signal<bool>,
) -> anyhow::Result<DialogVisual> {
    let is_focus_visible = *r.read(focus_visible)?;
    let states = build_state_selector(false, false, false, is_focus_visible, false, false);
    let parts = [
        "backdrop",
        "surface",
        "header",
        "title",
        "description",
        "body",
        "footer",
    ];
    let (resolved, animations_enabled) = match style_cx.resolve(r, &states, &parts)? {
        Ok((resolved, anim, _)) => (resolved, anim),
        Err(_) => return Ok(DialogVisual::fallback()),
    };
    let [backdrop, surface, header, title, description, body, footer] =
        resolved.try_into().expect("resolved seven dialog parts");

    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring(is_focus_visible, false, &surface.focus_ring_color);

    let width = style_cx
        .width_override
        .unwrap_or_else(|| resolved_px(&surface.width, 460.0));

    Ok(DialogVisual {
        backdrop_bg: Fill::from(resolved_color(
            &backdrop.background,
            Rgba::new(15, 23, 42, 115),
        )),
        surface_width: Length::from(width),
        surface_min_width: Length::from(resolved_px(&surface.min_width, 300.0)),
        surface_padding_top: resolved_px(&surface.padding_top, 20.0),
        surface_padding_bottom: resolved_px(&surface.padding_bottom, 20.0),
        surface_padding_left: resolved_px(&surface.padding_left, 20.0),
        surface_padding_right: resolved_px(&surface.padding_right, 20.0),
        surface_gap: resolved_px(&surface.gap, 16.0),
        surface_radius: resolved_px(&surface.radius, 12.0).into(),
        surface_border_width: resolved_px(&surface.border_width, 1.0).into(),
        surface_border_style: surface.border_style.unwrap_or(BorderStyle::Solid),
        surface_border_color: resolved_color(&surface.border_color, Rgba::new(226, 232, 240, 255)),
        surface_bg: Fill::from(resolved_color(&surface.background, rgb(0xffffff))),
        surface_shadows: resolved_shadows(&surface.shadows),
        surface_outline_style: outline_style,
        surface_outline_width: outline_width,
        surface_outline_offset: outline_offset,
        surface_outline_color: outline_color,
        header_gap: resolved_px(&header.gap, 4.0).into(),
        title_font_size: resolved_px(&title.font_size, 17.0).into(),
        title_font_weight: title.font_weight.unwrap_or(600),
        title_fg: resolved_color(&title.foreground, rgb(0x0f172a)),
        desc_font_size: resolved_px(&description.font_size, 13.5).into(),
        desc_font_weight: description.font_weight.unwrap_or(400),
        desc_fg: resolved_color(&description.foreground, rgb(0x64748b)),
        body_padding_top: resolved_px(&body.padding_top, DEFAULT_BODY_CLIP_INSET),
        body_padding_bottom: resolved_px(&body.padding_bottom, DEFAULT_BODY_CLIP_INSET),
        body_padding_left: resolved_px(&body.padding_left, 0.0),
        body_padding_right: resolved_px(&body.padding_right, 0.0),
        body_gap: resolved_px(&body.gap, 12.0).into(),
        body_fg: resolved_color(&body.foreground, rgb(0x0f172a)),
        footer_gap: resolved_px(&footer.gap, 8.0).into(),
        animations_enabled,
    })
}

fn compute_close_button_visual(
    r: &ReadContext<'_>,
    style_cx: &DialogStyleContext,
    hovered: Signal<bool>,
    pressed: Signal<bool>,
    focus_visible: Signal<bool>,
) -> anyhow::Result<CloseButtonVisual> {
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
        Err(_) => return Ok(CloseButtonVisual::fallback()),
    };
    let [close_btn] = resolved.try_into().expect("resolved close_button part");
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring(is_focus_visible, false, &close_btn.focus_ring_color);

    Ok(CloseButtonVisual {
        width: Length::from(resolved_px(&close_btn.width, 28.0)),
        height: Length::from(resolved_px(&close_btn.height, 28.0)),
        radius: resolved_px(&close_btn.radius, 6.0).into(),
        bg: Fill::from(resolved_color(&close_btn.background, Rgba::new(0, 0, 0, 0))),
        fg: resolved_color(&close_btn.foreground, rgb(0x64748b)),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
    })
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
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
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
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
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

    /// Selects a named `"dialog"` recipe variant (`"default"`, `"alert"`, or `"wide"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Pins this dialog to a fixed [`MaterialMode`], unsubscribing from global material changes.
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

    /// Validates this dialog's scopes, instance style patch, and optional variant against `"dialog"`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "dialog",
            DIALOG_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Dialog {
    type Part = DialogPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Dialog {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let style_cx = Rc::new(DialogStyleContext {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: dialog_size_patch(self.size),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
            transition_duration: self.transition_duration,
            width_override: self.width,
        });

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

        let mut modal_overlay = Overlay::new(Property::from_signal(open, |&v| v), {
            let style_cx = Rc::clone(&style_cx);
            let resolved_icons = Rc::clone(&resolved_icons);
            let close_dialog = Rc::clone(&close_dialog);
            let registry_holder = Rc::clone(&registry_holder);
            move || {
                let style_cx = Rc::clone(&style_cx);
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
                        .derived({
                            let style_cx = Rc::clone(&style_cx);
                            move |r| compute_dialog_visual(r, &style_cx, surface_focus_visible)
                        })
                        .expect("dialog visual");

                    let initial = cx.read(dialog_visual).expect("dialog visual");
                    let timing = if initial.animations_enabled {
                        transition_duration
                    } else {
                        Duration::ZERO
                    };
                    let entrance = EntranceMotion::new(cx, initial.animations_enabled, timing);
                    let entrance_progress = entrance.progress();
                    let backdrop_fill = cx
                        .derived(move |r| {
                            let p = *r.read(entrance_progress)?;
                            let fill = &r.read(dialog_visual)?.backdrop_bg;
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
                        .w(Property::from_signal(dialog_visual, |v| v.surface_width))
                        .min_w(Property::from_signal(dialog_visual, |v| {
                            v.surface_min_width
                        }))
                        .max_w(percent(100.0))
                        .max_h(max_height)
                        // Horizontal padding lives on each section so the scrollable body spans
                        // the full inner width and protects child focus rings from horizontal clipping.
                        .pt(Property::from_signal(dialog_visual, move |v| {
                            let top = if has_body && !has_header {
                                (v.surface_padding_top.get()
                                    - v.body_padding_top.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0)
                            } else {
                                v.surface_padding_top.get()
                            };
                            AbsoluteLength::from(px(top))
                        }))
                        .pb(Property::from_signal(dialog_visual, move |v| {
                            let bottom = if has_body && !has_footer {
                                (v.surface_padding_bottom.get()
                                    - v.body_padding_bottom.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0)
                            } else {
                                v.surface_padding_bottom.get()
                            };
                            AbsoluteLength::from(px(bottom))
                        }))
                        .gap(Property::from_signal(dialog_visual, move |v| {
                            if has_body {
                                AbsoluteLength::from(px(0.0))
                            } else {
                                AbsoluteLength::from(v.surface_gap)
                            }
                        }))
                        .rounded(Property::from_signal(dialog_visual, |v| v.surface_radius))
                        .border(Property::from_signal(dialog_visual, |v| {
                            v.surface_border_width
                        }))
                        .border_style(Property::from_signal(dialog_visual, |v| {
                            v.surface_border_style
                        }))
                        .border_color(Property::from_signal(dialog_visual, |v| {
                            v.surface_border_color
                        }))
                        .bg(Property::from_signal(dialog_visual, |v| {
                            Background::Fixed(v.surface_bg.clone())
                        }))
                        .shadow(Property::from_signal(dialog_visual, |v| {
                            v.surface_shadows.clone()
                        }))
                        .outline_style(Property::from_signal(dialog_visual, |v| {
                            v.surface_outline_style
                        }))
                        .outline_width(Property::from_signal(dialog_visual, |v| {
                            v.surface_outline_width
                        }))
                        .outline_offset(Property::from_signal(dialog_visual, |v| {
                            v.surface_outline_offset
                        }))
                        .outline_color(Property::from_signal(dialog_visual, |v| {
                            v.surface_outline_color
                        }))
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
                        .on_frame_when(entrance.active(), {
                            let entrance = entrance.clone();
                            move |now, cx| entrance.step(now, cx)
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

                    if auto_focus_surface {
                        surface = surface.focusable().auto_focus();
                    }

                    if has_header {
                        let mut text_col = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap(Property::from_signal(dialog_visual, |v| v.header_gap));
                        if let Some(title_prop) = title {
                            text_col = text_col.child(
                                text(title_prop)
                                    .text_size(Property::from_signal(dialog_visual, |v| {
                                        v.title_font_size
                                    }))
                                    .font_weight(Property::from_signal(dialog_visual, |v| {
                                        v.title_font_weight
                                    }))
                                    .text_color(Property::from_signal(dialog_visual, |v| {
                                        v.title_fg
                                    })),
                            );
                        }
                        if let Some(desc_prop) = description {
                            text_col = text_col.child(
                                text(desc_prop)
                                    .text_size(Property::from_signal(dialog_visual, |v| {
                                        v.desc_font_size
                                    }))
                                    .font_weight(Property::from_signal(dialog_visual, |v| {
                                        v.desc_font_weight
                                    }))
                                    .text_color(Property::from_signal(dialog_visual, |v| {
                                        v.desc_fg
                                    })),
                            );
                        }

                        let mut header_row = div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .pl(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(v.surface_padding_left)
                            }))
                            .pr(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(v.surface_padding_right)
                            }))
                            .flex_shrink(0.0)
                            .child(text_col);

                        if has_body {
                            header_row = header_row.pb(Property::from_signal(dialog_visual, |v| {
                                let gap = (v.surface_gap.get()
                                    - v.body_padding_top.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0);
                                AbsoluteLength::from(px(gap))
                            }));
                        }

                        if show_close_button {
                            let close_hovered = cx.signal(false);
                            let close_pressed = cx.signal(false);
                            let close_focus_visible = cx.signal(false);
                            let close_visual = cx
                                .derived({
                                    let style_cx = Rc::clone(&style_cx);
                                    move |r| {
                                        compute_close_button_visual(
                                            r,
                                            &style_cx,
                                            close_hovered,
                                            close_pressed,
                                            close_focus_visible,
                                        )
                                    }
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
                                .on_focus_visible(move |vis, cx| cx.set(close_focus_visible, vis))
                                .on_blur(move |cx| cx.set(close_focus_visible, false))
                                .child(clear_icon);
                            header_row = header_row.child(close_btn);
                        }

                        surface = surface.child(header_row);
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
                            .pt(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(v.body_padding_top)
                            }))
                            .pb(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(v.body_padding_bottom)
                            }))
                            .pl(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(px(
                                    v.surface_padding_left.get() + v.body_padding_left.get()
                                ))
                            }))
                            .pr(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(px(
                                    v.surface_padding_right.get() + v.body_padding_right.get()
                                ))
                            }))
                            .gap(Property::from_signal(dialog_visual, |v| v.body_gap))
                            .text_color(Property::from_signal(dialog_visual, |v| v.body_fg))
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
                                    .theme(style_cx.runtime)
                                    .overlay_vertical(px(4.0), px(4.0), px(2.0)),
                            );

                        surface = surface.child(body_container);
                    }

                    if let Some(footer_factory) = footer {
                        let mut footer_row = div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(Property::from_signal(dialog_visual, |v| v.footer_gap))
                            .pl(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(v.surface_padding_left)
                            }))
                            .pr(Property::from_signal(dialog_visual, |v| {
                                AbsoluteLength::from(v.surface_padding_right)
                            }))
                            .flex_shrink(0.0)
                            .child(provide_context(footer_registry, footer_factory()));
                        if has_body {
                            footer_row = footer_row.pt(Property::from_signal(dialog_visual, |v| {
                                let gap = (v.surface_gap.get()
                                    - v.body_padding_bottom.get().min(DEFAULT_BODY_CLIP_INSET))
                                .max(0.0);
                                AbsoluteLength::from(px(gap))
                            }));
                        }
                        surface = surface.child(footer_row);
                    }

                    div()
                        .w_full()
                        .h_full()
                        .p(px(24.0))
                        .flex()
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
                        })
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
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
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
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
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

    /// Selects a named `"dialog"` recipe variant (`"alert"` by default).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Pins this dialog to a fixed [`MaterialMode`], unsubscribing from global material changes.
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

    /// Validates this alert dialog's scopes, style patch, and variant against `"dialog"`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "dialog",
            DIALOG_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for AlertDialog {
    type Part = DialogPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for AlertDialog {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let open = self.open;
        let on_cancel = self.on_cancel;
        let on_confirm = self.on_confirm;
        let on_open_change = self.on_open_change;
        let keep_open_on_confirm = self.keep_open_on_confirm;
        let destructive = self.destructive;
        let confirm_label = self.confirm_label;
        let cancel_label = self.cancel_label;
        let size = self.size;
        let material = self.material;
        let scopes = self.scopes;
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
            .theme(runtime)
            .icons(self.icons)
            .transition_duration(transition_duration)
            .on_close(move |cx| on_dismiss_cancel(cx));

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
        match material {
            MaterialPreference::Fixed(mode) => dialog = dialog.material_mode(mode),
            MaterialPreference::Dynamic(sig) => dialog = dialog.material_mode_signal(sig),
            MaterialPreference::Follow => {}
        }
        for scope in &scopes {
            dialog = dialog.scope(scope.clone());
        }
        dialog.style = self.style;
        dialog.dynamic_style = self.dynamic_style;

        let button_scopes = scopes;
        dialog = dialog.footer(move || {
            let mut cancel_btn = Button::new(cancel_label.clone())
                .variant("secondary")
                .auto_focus(destructive)
                .theme(runtime)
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
                .auto_focus(!destructive)
                .theme(runtime)
                .transition_duration(transition_duration)
                .on_press({
                    let confirm_action = Rc::clone(&confirm_action);
                    move |cx| confirm_action(cx)
                });
            if let Some(size) = size {
                cancel_btn = cancel_btn.size(size);
                confirm_btn = confirm_btn.size(size);
            }
            match material {
                MaterialPreference::Fixed(mode) => {
                    cancel_btn = cancel_btn.material_mode(mode);
                    confirm_btn = confirm_btn.material_mode(mode);
                }
                MaterialPreference::Dynamic(sig) => {
                    cancel_btn = cancel_btn.material_mode_signal(sig);
                    confirm_btn = confirm_btn.material_mode_signal(sig);
                }
                MaterialPreference::Follow => {}
            }
            for scope in &button_scopes {
                cancel_btn = cancel_btn.scope(scope.clone());
                confirm_btn = confirm_btn.scope(scope.clone());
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
