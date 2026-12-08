//! Integration tests for [`TitleBar`] layout, system adaptation, recipes, and pointer routing.
use std::{cell::RefCell, rc::Rc, task::Waker};

use anyhow::Result;
use solor::{
    ResizeEdge, Styled, Ui, ViewId, WindowControl, component, div,
    layout::{Origin, Size},
    platform::{PlatformWindow, SurfaceRect, WindowHandle, WindowState, WindowSubscription},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    semantics::{Role, SemanticNode},
};
use solor_widgets::{
    Button, ControlSize, IconContext, IconSource, ResolveContext, TitleAlignment, TitleBar,
    TitleBarPart, TitleBarPlatform, TitleBarWindowControls, Token, WidgetIcons, WidgetStyled,
    default_styles, default_theme, provide_icons,
};

type BoolListener = Box<dyn FnMut(bool)>;
type StateListener = Box<dyn FnMut(WindowState)>;

struct MockWindowState {
    client_decorations: bool,
    state: WindowState,
    decoration_listeners: Vec<Option<BoolListener>>,
    state_listeners: Vec<Option<StateListener>>,
}

impl MockWindowState {
    fn new(client_decorations: bool) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            client_decorations,
            state: WindowState {
                active: true,
                maximized: false,
                fullscreen: false,
            },
            decoration_listeners: Vec::new(),
            state_listeners: Vec::new(),
        }))
    }

    fn set_client_decorations(window: &Rc<RefCell<Self>>, enabled: bool) {
        let mut listeners = {
            let mut inner = window.borrow_mut();
            inner.client_decorations = enabled;
            inner
                .decoration_listeners
                .iter_mut()
                .map(Option::take)
                .collect::<Vec<_>>()
        };
        for listener in listeners.iter_mut().flatten() {
            listener(enabled);
        }
        let mut inner = window.borrow_mut();
        for (idx, listener) in listeners.into_iter().enumerate() {
            if idx < inner.decoration_listeners.len() {
                inner.decoration_listeners[idx] = listener;
            }
        }
    }

    fn update_state(window: &Rc<RefCell<Self>>, update: impl FnOnce(&mut WindowState)) {
        let (next_state, mut listeners) = {
            let mut inner = window.borrow_mut();
            update(&mut inner.state);
            let listeners = inner
                .state_listeners
                .iter_mut()
                .map(Option::take)
                .collect::<Vec<_>>();
            (inner.state, listeners)
        };
        for listener in listeners.iter_mut().flatten() {
            listener(next_state);
        }
        let mut inner = window.borrow_mut();
        for (idx, listener) in listeners.into_iter().enumerate() {
            if idx < inner.state_listeners.len() {
                inner.state_listeners[idx] = listener;
            }
        }
    }
}

struct MockPlatformWindow(Rc<RefCell<MockWindowState>>);

impl PlatformWindow for MockPlatformWindow {
    fn title_bar_controls(&self) -> solor::platform::TitleBarControls {
        solor::platform::TitleBarControls::NativeLeading { inset: px(88.0) }
    }

    fn is_open(&self) -> bool {
        true
    }

    fn client_decorations(&self) -> bool {
        self.0.borrow().client_decorations
    }

    fn observe_client_decorations(&self, listener: BoolListener) -> WindowSubscription {
        let mut inner = self.0.borrow_mut();
        let idx = inner.decoration_listeners.len();
        inner.decoration_listeners.push(Some(listener));
        let weak = Rc::downgrade(&self.0);
        WindowSubscription::new(move || {
            if let Some(owner) = weak.upgrade()
                && let Some(slot) = owner.borrow_mut().decoration_listeners.get_mut(idx)
            {
                slot.take();
            }
        })
    }

    fn state(&self) -> Option<WindowState> {
        Some(self.0.borrow().state)
    }

    fn observe_state(&self, listener: StateListener) -> WindowSubscription {
        let mut inner = self.0.borrow_mut();
        let idx = inner.state_listeners.len();
        inner.state_listeners.push(Some(listener));
        let weak = Rc::downgrade(&self.0);
        WindowSubscription::new(move || {
            if let Some(owner) = weak.upgrade()
                && let Some(slot) = owner.borrow_mut().state_listeners.get_mut(idx)
            {
                slot.take();
            }
        })
    }

    fn set_close_guard(&self, _handler: Rc<dyn Fn() -> bool>) {}

    fn close(&self) {}
}

fn mouse_sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.poll_tasks(Waker::noop())?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (_, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(())
}

fn button_nodes(ui: &mut Ui, view: ViewId) -> Result<Vec<SemanticNode>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .filter(|n| n.role == Role::Button)
        .cloned()
        .collect())
}

fn find_button_bounds(ui: &mut Ui, view: ViewId, label: &str) -> Result<Option<SurfaceRect>> {
    let nodes = button_nodes(ui, view)?;
    Ok(nodes
        .into_iter()
        .find(|n| n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds))
}

fn click_at(ui: &mut Ui, view: ViewId, x: f32, y: f32) -> Result<Option<WindowControl>> {
    let sample = mouse_sample(x, y);
    let down = ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?;
    let up = ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?;
    Ok(down.or(up))
}

#[test]
fn title_bar_recipe_validates_parts_variants_sizes_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["default", "transparent", "compact"] {
            for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
                let bar = TitleBar::new()
                    .variant(variant)
                    .size(size)
                    .part(TitleBarPart::Leading, |s| s.gap(px(4.0)))
                    .part(TitleBarPart::Center, |s| s.gap(px(4.0)))
                    .part(TitleBarPart::Title, |s| s.text_size(px(14.0)))
                    .part(TitleBarPart::Trailing, |s| s.gap(px(4.0)))
                    .part(TitleBarPart::Controls, |s| s.gap(px(4.0)))
                    .part(TitleBarPart::ControlButton, |s| s.w(px(28.0)))
                    .part(TitleBarPart::CloseButton, |s| s.w(px(28.0)));
                bar.validate(&ctx, &styles)?;
            }
        }

        assert!(
            TitleBar::new()
                .variant("unknown_variant")
                .validate(&ctx, &styles)
                .is_err()
        );
        assert!(
            TitleBar::new()
                .part(TitleBarPart::Title, |s| {
                    s.text_color(Token::new("missing_token"))
                })
                .validate(&ctx, &styles)
                .is_err()
        );
    }

    Ok(())
}

#[test]
fn title_bar_adapts_controls_and_mac_inset_to_window_state_and_csd() -> Result<()> {
    // 1. Linux CSD -> toggles off on SSD -> maximizes switches Maximize -> Restore.
    let mock_linux = MockWindowState::new(true);
    let platform_linux: Rc<dyn PlatformWindow> = Rc::new(MockPlatformWindow(mock_linux.clone()));
    let handle_linux = WindowHandle::new(Rc::downgrade(&platform_linux));

    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        TitleBar::new()
            .window(handle_linux.clone())
            .platform(TitleBarPlatform::Linux)
            .title("Document")
    }))?;
    accept(&mut ui, view, 640.0, 200.0)?;

    assert!(find_button_bounds(&mut ui, view, "Minimize window")?.is_some());
    assert!(find_button_bounds(&mut ui, view, "Maximize window")?.is_some());
    assert!(find_button_bounds(&mut ui, view, "Restore window")?.is_none());
    assert!(find_button_bounds(&mut ui, view, "Close window")?.is_some());

    MockWindowState::update_state(&mock_linux, |s| s.maximized = true);
    accept(&mut ui, view, 640.0, 200.0)?;
    assert!(find_button_bounds(&mut ui, view, "Maximize window")?.is_none());
    assert!(find_button_bounds(&mut ui, view, "Restore window")?.is_some());

    MockWindowState::set_client_decorations(&mock_linux, false);
    accept(&mut ui, view, 640.0, 200.0)?;
    assert!(button_nodes(&mut ui, view)?.is_empty());

    // 2. Windows CSD renders flush full-height 46px caption controls.
    let mock_win = MockWindowState::new(true);
    let platform_win: Rc<dyn PlatformWindow> = Rc::new(MockPlatformWindow(mock_win.clone()));
    let handle_win = WindowHandle::new(Rc::downgrade(&platform_win));
    let mut win_ui = Ui::new();
    let win_view = win_ui.mount(component(move |_| {
        TitleBar::new()
            .window(handle_win.clone())
            .platform(TitleBarPlatform::Windows)
            .title("Windows App")
    }))?;
    accept(&mut win_ui, win_view, 600.0, 200.0)?;

    let close_bounds = find_button_bounds(&mut win_ui, win_view, "Close window")?
        .expect("Windows close button bounds");
    assert_eq!(close_bounds.size.width, px(46.0));
    assert!(close_bounds.origin.x + close_bounds.size.width >= px(599.0));
    assert!(close_bounds.size.height >= px(38.0));

    // 3. macOS CSD reserves traffic-light inset on the left; collapses on fullscreen & SSD.
    let mock_mac = MockWindowState::new(true);
    let platform_mac: Rc<dyn PlatformWindow> = Rc::new(MockPlatformWindow(mock_mac.clone()));
    let handle_mac = WindowHandle::new(Rc::downgrade(&platform_mac));
    let mut mac_ui = Ui::new();
    let mac_view = mac_ui.mount(component(move |_| {
        TitleBar::new()
            .window(handle_mac.clone())
            .title_alignment(TitleAlignment::Auto)
            .leading(Button::new("Leading").accessible_label("Leading Action"))
            .title("macOS App")
    }))?;
    accept(&mut mac_ui, mac_view, 600.0, 200.0)?;

    let leading_csd = find_button_bounds(&mut mac_ui, mac_view, "Leading Action")?
        .expect("leading button in macOS CSD");
    assert!(leading_csd.origin.x >= px(88.0));
    assert!(find_button_bounds(&mut mac_ui, mac_view, "Close window")?.is_none());

    MockWindowState::update_state(&mock_mac, |s| s.fullscreen = true);
    accept(&mut mac_ui, mac_view, 600.0, 200.0)?;
    let leading_fullscreen = find_button_bounds(&mut mac_ui, mac_view, "Leading Action")?
        .expect("leading button in fullscreen");
    assert!(leading_fullscreen.origin.x < px(24.0));

    MockWindowState::update_state(&mock_mac, |s| s.fullscreen = false);
    MockWindowState::set_client_decorations(&mock_mac, false);
    accept(&mut mac_ui, mac_view, 600.0, 200.0)?;
    let leading_ssd = find_button_bounds(&mut mac_ui, mac_view, "Leading Action")?
        .expect("leading button in SSD");
    assert!(leading_ssd.origin.x < px(24.0));

    // 4. Web / unmanaged window (`window: None` with `Auto`) renders no system buttons or inset.
    let mut web_ui = Ui::new();
    let web_view = web_ui.mount(component(|_| {
        TitleBar::new()
            .platform(TitleBarPlatform::MacOs)
            .window_controls(TitleBarWindowControls::Auto)
            .leading(Button::new("Action").accessible_label("Leading Action"))
            .title("Web App")
    }))?;
    accept(&mut web_ui, web_view, 600.0, 200.0)?;
    let leading_web = find_button_bounds(&mut web_ui, web_view, "Leading Action")?
        .expect("leading button in unmanaged mode");
    assert!(leading_web.origin.x < px(24.0));
    assert!(find_button_bounds(&mut web_ui, web_view, "Close window")?.is_none());

    Ok(())
}

#[test]
fn title_bar_routes_drag_resize_window_controls_and_slot_children() -> Result<()> {
    let mock = MockWindowState::new(true);
    let platform: Rc<dyn PlatformWindow> = Rc::new(MockPlatformWindow(mock.clone()));
    let handle = WindowHandle::new(Rc::downgrade(&platform));

    let mut ui = Ui::new();
    let leading_clicks = ui.context().signal(0_u32);
    let center_clicks = ui.context().signal(0_u32);

    let view = ui.mount(component(move |_| {
        TitleBar::new()
            .window(handle.clone())
            .platform(TitleBarPlatform::Linux)
            .window_controls(TitleBarWindowControls::Always)
            .top_resize_edge(true)
            .leading(
                Button::new("Menu")
                    .accessible_label("Leading Action")
                    .on_press(move |cx| {
                        let next = *cx.read(leading_clicks)? + 1;
                        cx.set(leading_clicks, next)
                    }),
            )
            .center(
                div().w(px(140.0)).h(px(28.0)).child(
                    Button::new("Tab")
                        .accessible_label("Center Child")
                        .on_press(move |cx| {
                            let next = *cx.read(center_clicks)? + 1;
                            cx.set(center_clicks, next)
                        }),
                ),
            )
    }))?;

    accept(&mut ui, view, 640.0, 200.0)?;

    // Empty area inside center flex slot routes to WindowControl::Drag on press.
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Down(mouse_sample(360.0, 20.0), PointerButton::Primary)
        )?,
        Some(WindowControl::Drag)
    );
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Up(mouse_sample(360.0, 20.0), PointerButton::Primary)
        )?,
        None
    );

    // Top 4px resize edge routes to TopLeft corner and Top edge while unmaximized.
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Down(mouse_sample(2.0, 1.0), PointerButton::Primary)
        )?,
        Some(WindowControl::Resize(ResizeEdge::TopLeft))
    );
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Up(mouse_sample(2.0, 1.0), PointerButton::Primary)
        )?,
        None
    );
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Down(mouse_sample(360.0, 1.0), PointerButton::Primary)
        )?,
        Some(WindowControl::Resize(ResizeEdge::Top))
    );
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Up(mouse_sample(360.0, 1.0), PointerButton::Primary)
        )?,
        None
    );

    // Click leading button -> invokes handler without initiating window drag.
    let leading_rect =
        find_button_bounds(&mut ui, view, "Leading Action")?.expect("leading bounds");
    let lx = (leading_rect.origin.x + leading_rect.size.width * 0.5).get();
    let ly = (leading_rect.origin.y + leading_rect.size.height * 0.5).get();
    assert_eq!(click_at(&mut ui, view, lx, ly)?, None);
    assert_eq!(*ui.context().read(leading_clicks)?, 1);

    // Click center child -> invokes handler without initiating window drag.
    let center_rect = find_button_bounds(&mut ui, view, "Center Child")?.expect("center bounds");
    let cx_pos = (center_rect.origin.x + center_rect.size.width * 0.5).get();
    let cy_pos = (center_rect.origin.y + center_rect.size.height * 0.5).get();
    assert_eq!(click_at(&mut ui, view, cx_pos, cy_pos)?, None);
    assert_eq!(*ui.context().read(center_clicks)?, 1);

    // Click Minimize, Maximize, Close buttons -> route to corresponding WindowControl.
    for (label, expected) in [
        ("Minimize window", WindowControl::Minimize),
        ("Maximize window", WindowControl::ToggleMaximize),
        ("Close window", WindowControl::Close),
    ] {
        let rect = find_button_bounds(&mut ui, view, label)?.expect("caption button bounds");
        let x = (rect.origin.x + rect.size.width * 0.5).get();
        let y = (rect.origin.y + rect.size.height * 0.5).get();
        let sample = mouse_sample(x, y);
        assert_eq!(
            ui.dispatch_pointer(view, PointerInput::Down(sample, PointerButton::Primary))?,
            None
        );
        assert_eq!(
            ui.dispatch_pointer(view, PointerInput::Up(sample, PointerButton::Primary))?,
            Some(expected)
        );
    }

    // Once maximized, top resize strip hides and (360.0, 1.0) becomes WindowControl::Drag.
    MockWindowState::update_state(&mock, |s| s.maximized = true);
    accept(&mut ui, view, 640.0, 200.0)?;
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Down(mouse_sample(360.0, 1.0), PointerButton::Primary)
        )?,
        Some(WindowControl::Drag)
    );

    Ok(())
}

#[test]
fn title_bar_respects_custom_icons_and_disabled_buttons() -> Result<()> {
    let custom_draws = Rc::new(RefCell::new(0_u32));
    let counter = custom_draws.clone();
    let custom_close = IconSource::custom(move |icon_cx: &IconContext, _| {
        let counter = counter.clone();
        let color = icon_cx.color;
        div()
            .w(icon_cx.size.clone())
            .h(icon_cx.size.clone())
            .paint(move |paint_cx| {
                let _ = paint_cx.read(color);
                *counter.borrow_mut() += 1;
                Ok(())
            })
    });

    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        provide_icons(
            WidgetIcons::default().window_close(custom_close.clone()),
            TitleBar::new()
                .platform(TitleBarPlatform::Linux)
                .window_controls(TitleBarWindowControls::Always)
                .minimizable(false)
                .maximizable(false)
                .title("Custom Icons"),
        )
    }))?;

    accept(&mut ui, view, 480.0, 120.0)?;
    assert!(find_button_bounds(&mut ui, view, "Minimize window")?.is_none());
    assert!(find_button_bounds(&mut ui, view, "Maximize window")?.is_none());
    assert!(find_button_bounds(&mut ui, view, "Close window")?.is_some());
    assert_eq!(*custom_draws.borrow(), 1);

    Ok(())
}
