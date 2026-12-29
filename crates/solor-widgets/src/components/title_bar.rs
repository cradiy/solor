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
    AbsoluteLength, AnyElement, Context, Div, Fill, IntoElement, Length, Pixels, ReadContext,
    Render, ResizeEdge, Rgba, Signal, StyleRefinement, TextContent, component, div,
    platform::{TitleBarControls, WindowControl, WindowHandle, WindowState},
    px,
    semantics::Role,
    style::{Background, Cursor, Property, Styled},
    text,
};

use crate::{
    BuiltinIcon, WidgetIcons,
    appearance::{
        TitleBarButtonStyle, TitleBarSpec, TitleBarStyle, UnstyledTheme, WidgetTheme,
        WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::IconContext,
    provide_icons, resolve_icons,
    style::ControlSize,
};

const DEFAULT_TRAFFIC_LIGHT_INSET_PX: f32 = 72.0;
const TOP_RESIZE_STRIP_HEIGHT_PX: f32 = 4.0;
const TOP_CORNER_RESIZE_WIDTH_PX: f32 = 12.0;

type TitleBarStyleHook = Rc<dyn Fn(&mut TitleBarStyle, &ReadContext<'_>) -> Result<()>>;
type TitleBarDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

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

#[derive(Clone, Debug, PartialEq)]
struct CaptionButtonPaint {
    bg: Fill,
    fg: Rgba,
    opacity: f32,
}

fn caption_button_paint(
    btn: &TitleBarButtonStyle,
    hovered: bool,
    pressed: bool,
    active: bool,
) -> CaptionButtonPaint {
    let (bg, fg) = if pressed {
        (btn.bg_pressed.clone(), btn.fg_pressed)
    } else if hovered {
        (btn.bg_hover.clone(), btn.fg_hover)
    } else {
        (btn.bg_rest.clone(), btn.fg_rest)
    };
    let opacity = if active || hovered || pressed {
        1.0
    } else {
        0.65
    };
    CaptionButtonPaint { bg, fg, opacity }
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

/// Tracks client-side decorations and window state for the lifetime of the component.
pub fn window_frame_signals(
    cx: &mut Context<'_>,
    handle: &WindowHandle,
) -> (Signal<bool>, Signal<WindowState>) {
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
    platform: TitleBarPlatform,
    visual: Signal<TitleBarStyle>,
    state_signal: Signal<WindowState>,
    icons: WidgetIcons,
    explicit_theme: Option<WidgetThemeRuntime>,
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
                Ok(caption_button_paint(btn, is_hover, is_press, st.active))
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

        let btn = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .cursor(if platform == TitleBarPlatform::Windows {
                Cursor::Default
            } else {
                Cursor::Pointer
            })
            .w(Property::from_signal(visual, move |v| {
                Length::from(if is_close {
                    v.close_button.width
                } else {
                    v.control_button.width
                })
            }))
            .h(Property::from_signal(visual, move |v| {
                Length::from(if is_close {
                    v.close_button.height
                } else {
                    v.control_button.height
                })
            }))
            .rounded(Property::from_signal(visual, move |v| {
                AbsoluteLength::from(if is_close {
                    v.close_button.radius
                } else {
                    v.control_button.radius
                })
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

        let (btn, tip) = match action {
            CaptionAction::Minimize => (
                btn.window_minimize_button().label("Minimize window"),
                "Minimize",
            ),
            CaptionAction::Maximize => (
                btn.window_maximize_button().label("Maximize window"),
                "Maximize",
            ),
            CaptionAction::Restore => (
                btn.window_maximize_button().label("Restore window"),
                "Restore",
            ),
            CaptionAction::Close => (btn.window_close_button().label("Close window"), "Close"),
        };

        let native_snap = cfg!(target_os = "windows")
            && matches!(action, CaptionAction::Maximize | CaptionAction::Restore);
        let mut tooltip = crate::Tooltip::new(tip, btn).disabled(native_snap);
        if let Some(rt) = explicit_theme {
            tooltip = tooltip.theme(rt);
        }
        tooltip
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
    theme: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    user_style: StyleRefinement,
    style_hook: Option<TitleBarStyleHook>,
    decorator: Option<TitleBarDecorator>,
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
            variant: None,
            size: ControlSize::Md,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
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

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named variant (`"default"`, `"transparent"`, `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies a semantic control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Customizes the resolved [`TitleBarStyle`].
    pub fn style_with(mut self, f: impl Fn(&mut TitleBarStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`TitleBarStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut TitleBarStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for TitleBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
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
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);
        let icons = resolve_icons(cx, &self.icons);

        let (csd_signal, state_signal) = match &self.window {
            Some(handle) => window_frame_signals(cx, handle),
            None => (cx.signal(false), cx.signal(default_window_state())),
        };

        let window_controls_mode = self.window_controls;
        let show_csd = cx
            .derived(move |r| match window_controls_mode {
                TitleBarWindowControls::Always => Ok(true),
                TitleBarWindowControls::Hidden => Ok(false),
                TitleBarWindowControls::Auto => Ok(*r.read(csd_signal)?),
            })
            .expect("title_bar csd");

        let enabled = |control| {
            self.window
                .as_ref()
                .is_none_or(|w| w.window_control_enabled(control))
        };
        let minimizable = self.minimizable && enabled(WindowControl::Minimize);
        let maximizable = self.maximizable && enabled(WindowControl::ToggleMaximize);
        let closable = self.closable && enabled(WindowControl::Close);
        let has_any_caption_button = minimizable || maximizable || closable;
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

        let variant = self.variant;
        let size = self.size;
        let style_hook = self.style_hook;
        let visual = cx
            .derived(move |r| {
                let spec = TitleBarSpec {
                    variant: variant.as_deref(),
                    size,
                    platform: resolved_platform,
                };
                let mut style = match runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.title_bar_style(spec),
                    None => UnstyledTheme.title_bar_style(spec),
                };
                let default_pr = style.padding_right;
                if let Some(hook) = &style_hook {
                    hook(&mut style, r)?;
                }
                let pr_customized = style.padding_right != default_pr;
                if resolved_platform == TitleBarPlatform::Windows
                    && *r.read(show_caption_controls)?
                    && !pr_customized
                {
                    style.padding_right = px(0.0);
                }
                Ok(style)
            })
            .expect("title_bar visual");

        let top_resize_enabled =
            self.top_resize_edge && enabled(WindowControl::Resize(ResizeEdge::Top));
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

        let mut root = div()
            .relative()
            .w_full()
            .flex()
            .flex_row()
            .items_stretch()
            .overflow_hidden()
            .bind_base_style(visual, true, |v, s| {
                s.h(v.height)
                    .bg(Background::Fixed(v.bg.clone()))
                    .border_b(v.border_width)
                    .border_bottom_style(v.border_style)
                    .border_bottom_color(v.border_color)
                    .pl(v.padding_left)
                    .pr(v.padding_right)
                    .gap(v.gap)
            });

        if self.drag_region && enabled(WindowControl::Drag) {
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
                    .px(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.leading_padding_x)
                    }))
                    .gap(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.leading_gap)
                    }))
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
            .px(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.center_padding_x)
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.center_gap)
            }));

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
            center_box = center_box.child(
                text(title)
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.title_font_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.title_font_weight))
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
                    .px(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.trailing_padding_x)
                    }))
                    .gap(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.trailing_gap)
                    }))
                    .child(trailing),
            );
        }

        // Desktop CSD window controls (Linux / Windows).
        let controls_icons =
            if resolved_platform == TitleBarPlatform::Windows && cx.text_cell_size().is_none() {
                WidgetIcons::default()
                    .window_minimize(include_bytes!("title_bar/minimize.svg"))
                    .window_maximize(include_bytes!("title_bar/maximize.svg"))
                    .window_restore(include_bytes!("title_bar/restore.svg"))
                    .window_close(include_bytes!("title_bar/close.svg"))
                    .merge(&icons)
            } else {
                icons.clone()
            };
        root = root.child_when(show_caption_controls, move || {
            let mut controls = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink(0.0)
                .h_full()
                .px(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.controls_padding_x)
                }))
                .gap(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.controls_gap)
                }));

            if minimizable {
                controls = controls.child(build_caption_button(
                    CaptionAction::Minimize,
                    resolved_platform,
                    visual,
                    state_signal,
                    controls_icons.clone(),
                    explicit_theme,
                ));
            }
            if maximizable {
                let max_icons = controls_icons.clone();
                let restore_icons = controls_icons.clone();
                controls = controls
                    .child_when(is_not_maximized, move || {
                        build_caption_button(
                            CaptionAction::Maximize,
                            resolved_platform,
                            visual,
                            state_signal,
                            max_icons.clone(),
                            explicit_theme,
                        )
                    })
                    .child_when(is_maximized, move || {
                        build_caption_button(
                            CaptionAction::Restore,
                            resolved_platform,
                            visual,
                            state_signal,
                            restore_icons.clone(),
                            explicit_theme,
                        )
                    });
            }
            if closable {
                controls = controls.child(build_caption_button(
                    CaptionAction::Close,
                    resolved_platform,
                    visual,
                    state_signal,
                    controls_icons.clone(),
                    explicit_theme,
                ));
            }
            controls
        });

        root.style().refine(&self.user_style);
        let root_el = if let Some(decorator) = self.decorator {
            decorator(root, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element())
        } else {
            root.into_element()
        };

        provide_icons(icons, root_el)
    }
}
