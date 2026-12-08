//! Independent, system-adaptive window [`TitleBar`] component.
//!
//! `TitleBar` adapts to desktop client-side decorations (`client_decorations`),
//! window fullscreen/maximized/active states, and platform conventions (macOS
//! traffic-light safe inset, Windows flush full-height caption buttons, Linux
//! compact header buttons), while degrading cleanly to a frame-free bar on Web
//! or SSD desktop windows. It composes with any child widget (such as a standalone
//! `TabStrip`) via its `leading`, `center`, and `trailing` slots.
use std::{
    cell::RefCell,
    rc::Rc,
    task::{Poll, Waker},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Pixels, ReadContext, Render,
    ResizeEdge, Rgba, Signal, TextContent, component, div,
    platform::{TitleBarControls, WindowHandle, WindowState},
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Property, Styled},
    text,
};

use super::shared::{
    PatchValidationCache, StyleLayers, build_resolve_context, build_state_selector,
    read_dynamic_style, resolve_material_mode, resolved_color, resolved_px,
    validate_component_style,
};
use crate::{
    BuiltinIcon, WidgetIcons,
    icon::IconContext,
    provide_icons, resolve_icons,
    style::{MaterialMode, Part, PartName, StylePatch, StyleValue, Token, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

const TITLE_BAR_PARTS: &[&str] = &[
    "leading",
    "center",
    "title",
    "trailing",
    "controls",
    "control_button",
    "close_button",
];

const DEFAULT_TRAFFIC_LIGHT_INSET_PX: f32 = 72.0;
const TOP_RESIZE_STRIP_HEIGHT_PX: f32 = 4.0;
const TOP_CORNER_RESIZE_WIDTH_PX: f32 = 12.0;

fn part(name: &str) -> PartName {
    PartName(name.into())
}

/// Sub-part selectors exposed by [`TitleBar`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarPart {
    /// Leading slot container placed after any macOS traffic-light inset.
    Leading,
    /// Flexible center slot container hosting custom content or the title text.
    Center,
    /// Default title text leaf rendered when no custom `center` element is set.
    Title,
    /// Trailing slot container placed before desktop window control buttons.
    Trailing,
    /// Container wrapping minimize, maximize/restore, and close buttons.
    Controls,
    /// Minimize and maximize/restore caption buttons.
    ControlButton,
    /// Close caption button.
    CloseButton,
}

impl Part for TitleBarPart {
    fn name(&self) -> &str {
        match self {
            Self::Leading => "leading",
            Self::Center => "center",
            Self::Title => "title",
            Self::Trailing => "trailing",
            Self::Controls => "controls",
            Self::ControlButton => "control_button",
            Self::CloseButton => "close_button",
        }
    }
}

/// Platform convention targeted by [`TitleBar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TitleBarPlatform {
    /// Detect the current target platform at runtime/compile time (default).
    #[default]
    Auto,
    /// Reserve a leading inset for macOS traffic lights when CSD is active.
    MacOs,
    /// Render flush full-height Windows caption controls on the trailing edge.
    Windows,
    /// Render compact rounded headerbar controls on the trailing edge.
    Linux,
    /// Disable platform window controls and insets (e.g. Web or embedded panes).
    None,
}

impl TitleBarPlatform {
    /// Resolves [`Self::Auto`] to the active target platform convention.
    pub fn resolve(self) -> Self {
        match self {
            Self::Auto => {
                if cfg!(target_os = "macos") {
                    Self::MacOs
                } else if cfg!(target_os = "windows") {
                    Self::Windows
                } else if cfg!(target_os = "linux") {
                    Self::Linux
                } else {
                    Self::None
                }
            }
            explicit => explicit,
        }
    }
}

/// Policy controlling when [`TitleBar`] shows native frame controls / insets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TitleBarWindowControls {
    /// Follow `WindowHandle::client_decorations()`, or hide when no window is attached.
    #[default]
    Auto,
    /// Always present platform-appropriate CSD controls/insets regardless of window state.
    Always,
    /// Never present platform CSD controls or macOS traffic-light insets.
    Hidden,
}

/// Alignment for the built-in title text inside [`TitleBar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TitleAlignment {
    /// Center on macOS; align to start on Linux, Windows, and Web/None (default).
    #[default]
    Auto,
    /// Align title text to the leading edge of the center region.
    Start,
    /// Center title text inside the center region.
    Center,
}

impl TitleAlignment {
    fn is_centered(self, platform: TitleBarPlatform) -> bool {
        match self {
            Self::Auto => matches!(platform, TitleBarPlatform::MacOs),
            Self::Start => false,
            Self::Center => true,
        }
    }
}

#[derive(Clone)]
struct TitleBarStyleContext {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    platform_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    platform: TitleBarPlatform,
}

#[derive(Clone, Debug, PartialEq)]
struct CaptionButtonVisual {
    width: Length,
    height: Length,
    radius: AbsoluteLength,
    bg_rest: Fill,
    fg_rest: Rgba,
    bg_hover: Fill,
    fg_hover: Rgba,
    bg_pressed: Fill,
    fg_pressed: Rgba,
}

impl CaptionButtonVisual {
    fn paint_state(&self, hovered: bool, pressed: bool, active: bool) -> CaptionButtonPaint {
        let (bg, fg) = if pressed {
            (self.bg_pressed.clone(), self.fg_pressed)
        } else if hovered {
            (self.bg_hover.clone(), self.fg_hover)
        } else {
            (self.bg_rest.clone(), self.fg_rest)
        };
        let opacity = if active || hovered || pressed {
            1.0
        } else {
            0.65
        };
        CaptionButtonPaint { bg, fg, opacity }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CaptionButtonPaint {
    bg: Fill,
    fg: Rgba,
    opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct TitleBarVisual {
    height: AbsoluteLength,
    bg: Fill,
    border_width: AbsoluteLength,
    border_color: Rgba,
    border_style: BorderStyle,
    padding_left: AbsoluteLength,
    padding_right: AbsoluteLength,
    padding_right_custom: bool,
    gap: AbsoluteLength,
    leading_px: AbsoluteLength,
    leading_gap: AbsoluteLength,
    center_px: AbsoluteLength,
    center_gap: AbsoluteLength,
    title_fg: Rgba,
    title_muted_fg: Rgba,
    title_size: AbsoluteLength,
    title_weight: u16,
    trailing_px: AbsoluteLength,
    trailing_gap: AbsoluteLength,
    controls_px: AbsoluteLength,
    controls_gap: AbsoluteLength,
    control_button: CaptionButtonVisual,
    close_button: CaptionButtonVisual,
}

impl TitleBarVisual {
    fn fallback(platform: TitleBarPlatform) -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        let fg = rgb(0x202126);
        let is_win = platform == TitleBarPlatform::Windows;
        let btn_w = Length::from(px(if is_win { 46.0 } else { 28.0 }));
        let btn_h = Length::from(px(if is_win { 39.0 } else { 28.0 }));
        let btn_r: AbsoluteLength = px(if is_win { 0.0 } else { 6.0 }).into();
        Self {
            height: px(40.0).into(),
            bg: Fill::from(rgb(0xffffff)),
            border_width: px(1.0).into(),
            border_color: rgb(0xe7e9ee),
            border_style: BorderStyle::Solid,
            padding_left: px(8.0).into(),
            padding_right: px(if is_win { 0.0 } else { 8.0 }).into(),
            padding_right_custom: false,
            gap: px(8.0).into(),
            leading_px: px(2.0).into(),
            leading_gap: px(6.0).into(),
            center_px: px(4.0).into(),
            center_gap: px(6.0).into(),
            title_fg: fg,
            title_muted_fg: rgb(0x626c7b),
            title_size: px(13.0).into(),
            title_weight: 600,
            trailing_px: px(2.0).into(),
            trailing_gap: px(6.0).into(),
            controls_px: px(if is_win { 0.0 } else { 4.0 }).into(),
            controls_gap: px(if is_win { 0.0 } else { 4.0 }).into(),
            control_button: CaptionButtonVisual {
                width: btn_w,
                height: btn_h,
                radius: btn_r,
                bg_rest: Fill::from(transparent),
                fg_rest: fg,
                bg_hover: Fill::from(rgb(0xe9ecf1)),
                fg_hover: fg,
                bg_pressed: Fill::from(rgb(0xdce1e8)),
                fg_pressed: fg,
            },
            close_button: CaptionButtonVisual {
                width: btn_w,
                height: btn_h,
                radius: btn_r,
                bg_rest: Fill::from(transparent),
                fg_rest: fg,
                bg_hover: Fill::from(rgb(0xb91c1c)),
                fg_hover: rgb(0xffffff),
                bg_pressed: Fill::from(rgb(0x7f1d1d)),
                fg_pressed: rgb(0xffffff),
            },
        }
    }
}

fn title_bar_size_patch(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .h(px(34.0))
            .px(px(6.0))
            .gap(px(6.0))
            .part(part("title"), |s| s.text_size(px(12.0)))
            .part(part("control_button"), |s| s.w(px(24.0)).h(px(24.0)))
            .part(part("close_button"), |s| s.w(px(24.0)).h(px(24.0))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .h(px(48.0))
            .px(px(12.0))
            .gap(px(10.0))
            .part(part("title"), |s| s.text_size(px(14.0)))
            .part(part("control_button"), |s| s.w(px(32.0)).h(px(32.0)))
            .part(part("close_button"), |s| s.w(px(32.0)).h(px(32.0))),
    })
}

fn title_bar_platform_patch(platform: TitleBarPlatform) -> Option<StylePatch> {
    if platform != TitleBarPlatform::Windows {
        return None;
    }
    Some(
        StylePatch::default()
            .part(part("controls"), |s| s.gap(px(0.0)).px(px(0.0)))
            .part(part("control_button"), w_full_win_button)
            .part(part("close_button"), w_full_win_button),
    )
}

fn w_full_win_button(patch: StylePatch) -> StylePatch {
    patch.w(px(46.0)).rounded(px(0.0))
}

fn has_part_height_override(patch: Option<&StylePatch>, part_key: &str) -> bool {
    patch.is_some_and(|p| {
        p.parts
            .get(part_key)
            .is_some_and(|sub| !sub.properties.height.is_unset())
    })
}

fn compute_title_bar_visual(
    r: &ReadContext<'_>,
    style_cx: &TitleBarStyleContext,
) -> anyhow::Result<TitleBarVisual> {
    let state = r.read(style_cx.runtime.state_signal())?;
    let material_mode = resolve_material_mode(r, style_cx.runtime, style_cx.material_pref)?;
    let dynamic_style = read_dynamic_style(r, style_cx.dynamic_patch)?;

    let build = || -> Result<TitleBarVisual, StyleError> {
        let recipe = state.styles.recipe("title_bar")?;
        if recipe
            .parts
            .iter()
            .any(|p| !TITLE_BAR_PARTS.contains(&p.as_str()))
        {
            return Err(StyleError::new(
                "title_bar.parts",
                "unsupported title_bar part",
            ));
        }
        let context =
            build_resolve_context(state, &style_cx.ancestor_scopes, &style_cx.instance_scopes)?;
        style_cx.validation_cache.validate(
            state.revision,
            &style_cx.instance_patch,
            &context,
            TITLE_BAR_PARTS,
        )?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, TITLE_BAR_PARTS)?;
        }

        let mut layers = match &style_cx.platform_layer {
            Some(plat) => StyleLayers::from_parts(
                style_cx.size_layer.as_ref(),
                plat,
                Some(&style_cx.instance_patch),
            ),
            None => StyleLayers::from_parts(
                style_cx.size_layer.as_ref(),
                &style_cx.instance_patch,
                None,
            ),
        };
        if let Some(dynamic) = dynamic_style {
            layers.push(dynamic);
        }

        let variant = style_cx.variant.as_deref();
        let rest_state = build_state_selector(false, false, false, false, false, false);
        let hover_state = build_state_selector(false, true, false, false, false, false);
        let press_state = build_state_selector(false, true, true, false, false, false);

        let resolve_part = |part_name: Option<&str>, selector: &crate::style::StateSelector| {
            layers.resolve(
                recipe,
                variant,
                material_mode,
                &context,
                selector,
                part_name,
            )
        };

        let root = resolve_part(None, &rest_state)?;
        let leading = resolve_part(Some("leading"), &rest_state)?;
        let center = resolve_part(Some("center"), &rest_state)?;
        let title = resolve_part(Some("title"), &rest_state)?;
        let trailing = resolve_part(Some("trailing"), &rest_state)?;
        let controls = resolve_part(Some("controls"), &rest_state)?;

        let transparent = Rgba::new(0, 0, 0, 0);
        let fallback_fg = resolved_color(&root.foreground, rgb(0x202126));
        let muted_fallback =
            match context.resolve(&StyleValue::from(Token::new("foreground_muted"))) {
                Ok(c) => c,
                Err(_) => Rgba::new(
                    fallback_fg.red,
                    fallback_fg.green,
                    fallback_fg.blue,
                    ((fallback_fg.alpha as f32) * 0.6).round() as u8,
                ),
            };

        let root_height_px = resolved_px(&root.height, 40.0);
        let border_width_px = resolved_px(&root.border_width, 1.0);
        let inner_height_px = (root_height_px - border_width_px).max(px(0.0));

        let is_win = style_cx.platform == TitleBarPlatform::Windows;
        let resolve_button = |part_key: &str, default_hover: Rgba, default_hover_fg: Rgba| {
            let b_rest = resolve_part(Some(part_key), &rest_state)?;
            let b_hover = resolve_part(Some(part_key), &hover_state)?;
            let b_press = resolve_part(Some(part_key), &press_state)?;

            let height = if is_win
                && !has_part_height_override(Some(&style_cx.instance_patch), part_key)
                && !has_part_height_override(dynamic_style, part_key)
            {
                Length::from(inner_height_px)
            } else {
                Length::from(resolved_px(&b_rest.height, 28.0))
            };

            Ok::<_, StyleError>(CaptionButtonVisual {
                width: Length::from(resolved_px(&b_rest.width, if is_win { 46.0 } else { 28.0 })),
                height,
                radius: resolved_px(&b_rest.radius, if is_win { 0.0 } else { 6.0 }).into(),
                bg_rest: Fill::from(resolved_color(&b_rest.background, transparent)),
                fg_rest: resolved_color(&b_rest.foreground, fallback_fg),
                bg_hover: Fill::from(resolved_color(&b_hover.background, default_hover)),
                fg_hover: resolved_color(&b_hover.foreground, default_hover_fg),
                bg_pressed: Fill::from(resolved_color(&b_press.background, default_hover)),
                fg_pressed: resolved_color(&b_press.foreground, default_hover_fg),
            })
        };

        let control_button = resolve_button("control_button", rgb(0xe9ecf1), fallback_fg)?;
        let close_button = resolve_button("close_button", rgb(0xb91c1c), rgb(0xffffff))?;

        let border_style = root.border_style.unwrap_or(if border_width_px > px(0.0) {
            BorderStyle::Solid
        } else {
            BorderStyle::None
        });
        let padding_right_custom = !style_cx.instance_patch.properties.padding_right.is_unset()
            || dynamic_style
                .as_ref()
                .is_some_and(|d| !d.properties.padding_right.is_unset());

        Ok(TitleBarVisual {
            height: root_height_px.into(),
            bg: Fill::from(resolved_color(&root.background, rgb(0xffffff))),
            border_width: border_width_px.into(),
            border_color: resolved_color(&root.border_color, rgb(0xe7e9ee)),
            border_style,
            padding_left: resolved_px(&root.padding_left, 8.0).into(),
            padding_right: resolved_px(&root.padding_right, 8.0).into(),
            padding_right_custom,
            gap: resolved_px(&root.gap, 8.0).into(),
            leading_px: resolved_px(&leading.padding_left, 2.0).into(),
            leading_gap: resolved_px(&leading.gap, 6.0).into(),
            center_px: resolved_px(&center.padding_left, 4.0).into(),
            center_gap: resolved_px(&center.gap, 6.0).into(),
            title_fg: resolved_color(&title.foreground, fallback_fg),
            title_muted_fg: muted_fallback,
            title_size: resolved_px(&title.font_size, 13.0).into(),
            title_weight: title.font_weight.unwrap_or(600),
            trailing_px: resolved_px(&trailing.padding_left, 2.0).into(),
            trailing_gap: resolved_px(&trailing.gap, 6.0).into(),
            controls_px: resolved_px(&controls.padding_left, 4.0).into(),
            controls_gap: resolved_px(&controls.gap, 4.0).into(),
            control_button,
            close_button,
        })
    };

    Ok(build().unwrap_or_else(|_| TitleBarVisual::fallback(style_cx.platform)))
}

struct WindowObserverState {
    csd: bool,
    window_state: WindowState,
    dirty: bool,
    waker: Option<Waker>,
}

fn default_window_state() -> WindowState {
    WindowState {
        active: true,
        maximized: false,
        fullscreen: false,
    }
}

fn bind_window_signals(
    cx: &mut Context<'_>,
    window: Option<&WindowHandle>,
) -> (Signal<bool>, Signal<WindowState>) {
    let Some(handle) = window else {
        return (cx.signal(false), cx.signal(default_window_state()));
    };

    let initial_csd = handle.client_decorations();
    let initial_state = handle.state().unwrap_or_else(default_window_state);
    let csd_signal = cx.signal(initial_csd);
    let state_signal = cx.signal(initial_state);

    let shared = Rc::new(RefCell::new(WindowObserverState {
        csd: initial_csd,
        window_state: initial_state,
        dirty: false,
        waker: None,
    }));

    {
        let shared_csd = shared.clone();
        handle
            .observe_client_decorations(move |enabled| {
                let mut guard = shared_csd.borrow_mut();
                if guard.csd != enabled {
                    guard.csd = enabled;
                    guard.dirty = true;
                    if let Some(waker) = guard.waker.take() {
                        waker.wake();
                    }
                }
            })
            .bind_to(cx);
    }

    {
        let shared_state = shared.clone();
        handle
            .observe_state(move |next_state| {
                let mut guard = shared_state.borrow_mut();
                if guard.window_state != next_state {
                    guard.window_state = next_state;
                    guard.dirty = true;
                    if let Some(waker) = guard.waker.take() {
                        waker.wake();
                    }
                }
            })
            .bind_to(cx);
    }

    cx.spawn(move |async_cx| async move {
        let mut last_csd = initial_csd;
        let mut last_state = initial_state;
        loop {
            let (next_csd, next_state) = std::future::poll_fn(|task_cx| {
                let mut guard = shared.borrow_mut();
                if guard.dirty {
                    guard.dirty = false;
                    Poll::Ready((guard.csd, guard.window_state))
                } else {
                    guard.waker = Some(task_cx.waker().clone());
                    Poll::Pending
                }
            })
            .await;

            if next_csd != last_csd {
                last_csd = next_csd;
                if async_cx.set(csd_signal, next_csd).is_err() {
                    break;
                }
            }
            if next_state != last_state {
                last_state = next_state;
                if async_cx.set(state_signal, next_state).is_err() {
                    break;
                }
            }
        }
        Ok(())
    })
    .detach();

    (csd_signal, state_signal)
}

enum CaptionAction {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn build_caption_button(
    action: CaptionAction,
    visual: Signal<TitleBarVisual>,
    state_signal: Signal<WindowState>,
    icons: WidgetIcons,
) -> impl IntoElement {
    component(move |cx| {
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let is_close = matches!(action, CaptionAction::Close);

        let paint = cx
            .derived(move |r| {
                let vis = r.read(visual)?;
                let st = r.read(state_signal)?;
                let is_hover = *r.read(hovered)?;
                let is_press = *r.read(pressed)?;
                let btn = if is_close {
                    &vis.close_button
                } else {
                    &vis.control_button
                };
                Ok(btn.paint_state(is_hover, is_press, st.active))
            })
            .expect("caption button paint");

        let icon_color = cx
            .derived(move |r| Ok(r.read(paint)?.fg))
            .expect("caption icon color");

        let icon_source = match action {
            CaptionAction::Minimize => icons.resolve(BuiltinIcon::WindowMinimize),
            CaptionAction::Maximize => icons.resolve(BuiltinIcon::WindowMaximize),
            CaptionAction::Restore => icons.resolve(BuiltinIcon::WindowRestore),
            CaptionAction::Close => icons.resolve(BuiltinIcon::WindowClose),
        };
        let icon_cx = IconContext {
            size: Property::from(Length::from(px(12.0))),
            color: icon_color,
        };

        let mut btn = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .w(Property::from_signal(visual, move |v| {
                if is_close {
                    v.close_button.width
                } else {
                    v.control_button.width
                }
            }))
            .h(Property::from_signal(visual, move |v| {
                if is_close {
                    v.close_button.height
                } else {
                    v.control_button.height
                }
            }))
            .rounded(Property::from_signal(visual, move |v| {
                if is_close {
                    v.close_button.radius
                } else {
                    v.control_button.radius
                }
            }))
            .bg(Property::from_signal(paint, |p| {
                Background::from(p.bg.clone())
            }))
            .opacity(Property::from_signal(paint, |p| p.opacity))
            .role(Role::Button)
            .on_hover(move |inside, cx| {
                if !inside {
                    let _ = cx.set(pressed, false);
                }
                cx.set(hovered, inside)
            })
            .on_pointer_down(move |event, cx| {
                // Intentionally do not capture pointer so Solor's WindowControl dispatch
                // completes normally on pointer release.
                if event.is_primary_action() {
                    cx.set(pressed, true)?;
                }
                Ok(())
            })
            .on_pointer_up(move |_, cx| cx.set(pressed, false))
            .on_pointer_cancel(move |_, cx| cx.set(pressed, false))
            .child(icon_source.render(&icon_cx, cx));

        btn = match action {
            CaptionAction::Minimize => btn
                .window_minimize_button()
                .label("Minimize window")
                .tooltip("Minimize"),
            CaptionAction::Maximize => btn
                .window_maximize_button()
                .label("Maximize window")
                .tooltip("Maximize"),
            CaptionAction::Restore => btn
                .window_maximize_button()
                .label("Restore window")
                .tooltip("Restore"),
            CaptionAction::Close => btn
                .window_close_button()
                .label("Close window")
                .tooltip("Close"),
        };

        btn
    })
}

/// Independent, system-adaptive window title bar component.
///
/// Combines system chrome awareness (client-side decoration visibility, macOS
/// traffic-light safe inset, Windows/Linux window control buttons, window drag
/// region, optional top resize edge) with composable `leading`, `center`, and
/// `trailing` slots.
pub struct TitleBar {
    window: Option<WindowHandle>,
    platform: TitleBarPlatform,
    window_controls: TitleBarWindowControls,
    title: Option<TextContent>,
    title_alignment: TitleAlignment,
    leading: Option<AnyElement>,
    center: Option<AnyElement>,
    trailing: Option<AnyElement>,
    minimizable: bool,
    maximizable: bool,
    closable: bool,
    drag_region: bool,
    top_resize_edge: bool,
    native_controls_inset: Option<Pixels>,
    icons: WidgetIcons,
    theme: Option<ThemeRuntime>,
    scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    material: MaterialPreference,
}

impl Default for TitleBar {
    fn default() -> Self {
        Self::new()
    }
}

impl TitleBar {
    /// Creates an unattached [`TitleBar`] with neutral defaults.
    pub fn new() -> Self {
        Self {
            window: None,
            platform: TitleBarPlatform::Auto,
            window_controls: TitleBarWindowControls::Auto,
            title: None,
            title_alignment: TitleAlignment::Auto,
            leading: None,
            center: None,
            trailing: None,
            minimizable: true,
            maximizable: true,
            closable: true,
            drag_region: true,
            top_resize_edge: false,
            native_controls_inset: None,
            icons: WidgetIcons::default(),
            theme: None,
            scopes: Vec::new(),
            variant: None,
            size: None,
            style: StylePatch::default(),
            dynamic_style: None,
            material: MaterialPreference::default(),
        }
    }

    /// Binds a native/browser [`WindowHandle`] to observe `client_decorations` and [`WindowState`].
    pub fn window(mut self, window: WindowHandle) -> Self {
        self.window = Some(window);
        self
    }

    /// Overrides the target platform convention (`Auto` detects at runtime/compile time).
    pub fn platform(mut self, platform: TitleBarPlatform) -> Self {
        self.platform = platform;
        self
    }

    /// Configures when platform CSD window controls and insets are shown.
    pub fn window_controls(mut self, mode: TitleBarWindowControls) -> Self {
        self.window_controls = mode;
        self
    }

    /// Sets the fallback title text displayed when no custom [`Self::center`] element is supplied.
    pub fn title(mut self, content: impl Into<TextContent>) -> Self {
        self.title = Some(content.into());
        self
    }

    /// Controls alignment of the built-in title text inside the center region.
    pub fn title_alignment(mut self, alignment: TitleAlignment) -> Self {
        self.title_alignment = alignment;
        self
    }

    /// Places a custom element in the leading slot (after any macOS traffic-light inset).
    pub fn leading(mut self, child: impl IntoElement) -> Self {
        self.leading = Some(child.into_element());
        self
    }

    /// Places custom content (for example a `TabStrip` or breadcrumb bar) in the flexible center slot.
    pub fn center(mut self, child: impl IntoElement) -> Self {
        self.center = Some(child.into_element());
        self
    }

    /// Places a custom element in the trailing slot (before desktop window control buttons).
    pub fn trailing(mut self, child: impl IntoElement) -> Self {
        self.trailing = Some(child.into_element());
        self
    }

    /// Controls whether the minimize button is included when caption controls are visible.
    pub fn minimizable(mut self, enabled: bool) -> Self {
        self.minimizable = enabled;
        self
    }

    /// Controls whether the maximize/restore button is included when caption controls are visible.
    pub fn maximizable(mut self, enabled: bool) -> Self {
        self.maximizable = enabled;
        self
    }

    /// Controls whether the close button is included when caption controls are visible.
    pub fn closable(mut self, enabled: bool) -> Self {
        self.closable = enabled;
        self
    }

    /// Enables or disables `.window_drag_region()` on the title bar surface (default: `true`).
    pub fn drag_region(mut self, enabled: bool) -> Self {
        self.drag_region = enabled;
        self
    }

    /// Enables or disables the thin top CSD resize edge overlay when not maximized/fullscreen (default: `false`).
    pub fn top_resize_edge(mut self, enabled: bool) -> Self {
        self.top_resize_edge = enabled;
        self
    }

    /// Overrides the leading inset recommended for native title-bar controls.
    pub fn native_controls_inset(mut self, width: Pixels) -> Self {
        self.native_controls_inset = Some(width.max(px(0.0)));
        self
    }

    /// Overrides the window control glyphs used by this [`TitleBar`].
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading it from ancestor `provide_theme`.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named recipe variant (`"default"`, `"transparent"`, `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies a semantic control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Overrides the surface material mode.
    pub fn material(mut self, material: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(material);
        self
    }

    /// Validates style patches against the resolved theme and `"title_bar"` recipe.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "title_bar",
            TITLE_BAR_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for TitleBar {
    type Part = TitleBarPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for TitleBar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let controls = self.window.as_ref().map(WindowHandle::title_bar_controls);
        let resolved_platform = match (self.platform, controls) {
            (TitleBarPlatform::Auto, Some(TitleBarControls::None)) => TitleBarPlatform::None,
            (TitleBarPlatform::Auto, Some(TitleBarControls::NativeLeading { .. })) => {
                TitleBarPlatform::MacOs
            }
            (TitleBarPlatform::Auto, Some(TitleBarControls::Application))
                if !cfg!(target_os = "windows") =>
            {
                TitleBarPlatform::Linux
            }
            _ => self.platform.resolve(),
        };
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let icons = resolve_icons(cx, &self.icons);

        let style_cx = Rc::new(TitleBarStyleContext {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: title_bar_size_patch(self.size),
            platform_layer: title_bar_platform_patch(resolved_platform),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
            platform: resolved_platform,
        });

        let visual = cx
            .derived({
                let style_cx = Rc::clone(&style_cx);
                move |r| compute_title_bar_visual(r, &style_cx)
            })
            .expect("title_bar visual");

        let (csd_signal, state_signal) = bind_window_signals(cx, self.window.as_ref());

        let window_controls_mode = self.window_controls;
        let show_csd = cx
            .derived(move |r| match window_controls_mode {
                TitleBarWindowControls::Always => Ok(true),
                TitleBarWindowControls::Hidden => Ok(false),
                TitleBarWindowControls::Auto => Ok(*r.read(csd_signal)?),
            })
            .expect("title_bar csd");

        let has_any_caption_button = self.minimizable || self.maximizable || self.closable;
        let show_mac_inset = cx
            .derived(move |r| {
                let csd = *r.read(show_csd)?;
                let st = r.read(state_signal)?;
                Ok(resolved_platform == TitleBarPlatform::MacOs && csd && !st.fullscreen)
            })
            .expect("title_bar mac inset");

        let show_caption_controls = cx
            .derived(move |r| {
                let csd = *r.read(show_csd)?;
                Ok(matches!(
                    resolved_platform,
                    TitleBarPlatform::Linux | TitleBarPlatform::Windows
                ) && csd
                    && has_any_caption_button)
            })
            .expect("title_bar caption controls");

        let top_resize_enabled = self.top_resize_edge;
        let show_top_resize = cx
            .derived(move |r| {
                if !top_resize_enabled || resolved_platform == TitleBarPlatform::None {
                    return Ok(false);
                }
                let csd = *r.read(show_csd)?;
                let st = r.read(state_signal)?;
                Ok(csd && !st.maximized && !st.fullscreen)
            })
            .expect("title_bar top resize");

        let is_maximized = cx
            .derived(move |r| Ok(r.read(state_signal)?.maximized))
            .expect("title_bar maximized");
        let is_not_maximized = cx
            .derived(move |r| Ok(!r.read(state_signal)?.maximized))
            .expect("title_bar not maximized");

        let root_pr = cx
            .derived(move |r| {
                let vis = r.read(visual)?;
                let caption_visible = *r.read(show_caption_controls)?;
                if resolved_platform == TitleBarPlatform::Windows
                    && caption_visible
                    && !vis.padding_right_custom
                {
                    Ok(AbsoluteLength::from(px(0.0)))
                } else {
                    Ok(vis.padding_right)
                }
            })
            .expect("title_bar padding_right");

        let mut root = div()
            .relative()
            .w_full()
            .flex()
            .flex_row()
            .items_stretch()
            .overflow_hidden()
            .h(Property::from_signal(visual, |v| Length::from(v.height)))
            .bg(Property::from_signal(visual, |v| {
                Background::from(v.bg.clone())
            }))
            .border_b(Property::from_signal(visual, |v| v.border_width))
            .border_bottom_style(Property::from_signal(visual, |v| v.border_style))
            .border_bottom_color(Property::from_signal(visual, |v| v.border_color))
            .pl(Property::from_signal(visual, |v| v.padding_left))
            .pr(Property::from_signal(root_pr, |p| *p))
            .gap(Property::from_signal(visual, |v| v.gap));

        if self.drag_region {
            root = root.window_drag_region();
        }

        // Top resize strip sits above titlebar slots along the top 4px edge when unmaximized.
        root = root.child_when(show_top_resize, || {
            div()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .h(px(TOP_RESIZE_STRIP_HEIGHT_PX))
                .z_index(10)
                .flex()
                .flex_row()
                .items_stretch()
                .child(
                    div()
                        .w(px(TOP_CORNER_RESIZE_WIDTH_PX))
                        .h_full()
                        .window_resize_region(ResizeEdge::TopLeft),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .window_resize_region(ResizeEdge::Top),
                )
                .child(
                    div()
                        .w(px(TOP_CORNER_RESIZE_WIDTH_PX))
                        .h_full()
                        .window_resize_region(ResizeEdge::TopRight),
                )
        });

        // macOS CSD traffic-light safe area.
        let mac_inset = self
            .native_controls_inset
            .unwrap_or_else(|| match controls {
                Some(TitleBarControls::NativeLeading { inset }) => inset,
                _ => px(DEFAULT_TRAFFIC_LIGHT_INSET_PX),
            });
        root = root.child_when(show_mac_inset, move || {
            div().flex_shrink(0.0).w(mac_inset).h_full()
        });

        // Leading slot.
        if let Some(leading) = self.leading {
            root = root.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_shrink(0.0)
                    .px(Property::from_signal(visual, |v| v.leading_px))
                    .gap(Property::from_signal(visual, |v| v.leading_gap))
                    .child(leading),
            );
        }

        // Center slot (always present to absorb flexible width and keep drag-region ergonomics).
        let has_custom_center = self.center.is_some();
        let mut center_box = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_row()
            .items_center()
            .px(Property::from_signal(visual, |v| v.center_px))
            .gap(Property::from_signal(visual, |v| v.center_gap));

        if !has_custom_center && self.title_alignment.is_centered(resolved_platform) {
            center_box = center_box.justify_center();
        } else {
            center_box = center_box.justify_start();
        }

        if let Some(center) = self.center {
            center_box = center_box.child(center);
        } else if let Some(title) = self.title {
            let title_fg = cx
                .derived(move |r| {
                    let vis = r.read(visual)?;
                    let st = r.read(state_signal)?;
                    Ok(if st.active {
                        vis.title_fg
                    } else {
                        vis.title_muted_fg
                    })
                })
                .expect("title_bar title color");
            let initial_weight = cx.read(visual).map(|v| v.title_weight).unwrap_or(600);
            center_box = center_box.child(
                text(title)
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(Property::from_signal(visual, |v| v.title_size))
                    .font_weight(initial_weight)
                    .text_color(Property::from_signal(title_fg, |c| *c)),
            );
        }
        root = root.child(center_box);

        // Trailing slot.
        if let Some(trailing) = self.trailing {
            root = root.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .flex_shrink(0.0)
                    .px(Property::from_signal(visual, |v| v.trailing_px))
                    .gap(Property::from_signal(visual, |v| v.trailing_gap))
                    .child(trailing),
            );
        }

        // Desktop CSD window controls (Linux / Windows).
        let minimizable = self.minimizable;
        let maximizable = self.maximizable;
        let closable = self.closable;
        let controls_icons = icons.clone();
        root = root.child_when(show_caption_controls, move || {
            let mut controls = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink(0.0)
                .h_full()
                .px(Property::from_signal(visual, |v| v.controls_px))
                .gap(Property::from_signal(visual, |v| v.controls_gap));

            if minimizable {
                controls = controls.child(build_caption_button(
                    CaptionAction::Minimize,
                    visual,
                    state_signal,
                    controls_icons.clone(),
                ));
            }
            if maximizable {
                let max_icons = controls_icons.clone();
                let restore_icons = controls_icons.clone();
                controls = controls
                    .child_when(is_not_maximized, move || {
                        build_caption_button(
                            CaptionAction::Maximize,
                            visual,
                            state_signal,
                            max_icons.clone(),
                        )
                    })
                    .child_when(is_maximized, move || {
                        build_caption_button(
                            CaptionAction::Restore,
                            visual,
                            state_signal,
                            restore_icons.clone(),
                        )
                    });
            }
            if closable {
                controls = controls.child(build_caption_button(
                    CaptionAction::Close,
                    visual,
                    state_signal,
                    controls_icons.clone(),
                ));
            }
            controls
        });

        provide_icons(icons, root)
    }
}
