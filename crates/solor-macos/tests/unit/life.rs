use super::*;
use solor::platform::{
    AppMenu, AppMenuItem, AppMenuPresentation, PlatformWindow, SystemDragEvent, SystemDragId,
    SystemDragResponse, TitleBarControls, WindowControl, WindowPlacement, WindowState,
};

fn make_life(revisit: Rc<Cell<bool>>, parent: Weak<WindowLife>) -> Rc<WindowLife> {
    WindowLife::new(revisit, parent, false, Rc::new(|| {}))
}

#[test]
fn close_guard_and_idempotent_close() {
    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit.clone(), Weak::new());
    let handle = life.handle();

    let allow = Rc::new(Cell::new(false));
    let allow_ref = allow.clone();
    handle.set_close_guard(move || allow_ref.get());

    assert!(handle.is_open());
    assert!(!life.request_close());
    assert!(handle.is_open());

    allow.set(true);
    assert!(life.request_close());
    assert!(!handle.is_open());
    assert!(revisit.get());

    // Repeated closes and requests after closing stay harmless.
    assert!(!life.request_close());
    handle.close();
    assert!(!handle.is_open());
}

#[test]
fn modal_blocks_parent_redirects_activation_and_cascades_close() {
    let revisit = Rc::new(Cell::new(false));
    let parent = make_life(revisit.clone(), Weak::new());
    let child = make_life(revisit.clone(), Rc::downgrade(&parent));
    child.attach_modal(&parent);

    assert!(parent.blocked());
    assert!(parent.take_pointer_cancel());
    assert!(!parent.take_pointer_cancel());
    assert!(!parent.request_close());

    parent.activate();
    assert!(!parent.take_activate_request());
    assert!(child.take_activate_request());

    parent.close();
    assert!(!parent.is_open());
    assert!(!child.is_open());
    assert!(!parent.blocked());
}

#[test]
fn state_listeners_deduplicate_and_unsubscribe() {
    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit, Weak::new());
    let handle = life.handle();

    let observed_ref = Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed_clone = observed_ref.clone();
    let sub = handle.observe_state(move |state| {
        observed_clone.borrow_mut().push(state);
    });

    let active = WindowState {
        active: true,
        maximized: false,
        fullscreen: false,
    };
    assert!(life.confirm_state(active));
    assert!(!life.confirm_state(active));
    assert_eq!(observed_ref.borrow().len(), 1);
    assert_eq!(handle.state(), Some(active));

    drop(sub);
    let fullscreen = WindowState {
        active: true,
        maximized: false,
        fullscreen: true,
    };
    assert!(life.confirm_state(fullscreen));
    assert_eq!(observed_ref.borrow().len(), 1);
}

#[test]
fn blur_region_updates_mark_revisit_and_drain_once() {
    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit.clone(), Weak::new());
    let handle = life.handle();

    let rect = SurfaceRect::new(
        solor::px(12.0),
        solor::px(24.0),
        solor::px(120.0),
        solor::px(80.0),
    );
    handle.set_background_blur_region(&[rect]).unwrap();
    assert!(revisit.get());
    assert_eq!(
        life.take_blur_region(),
        Some(vec![BlurRegionEntry {
            rect,
            radii: Corners::default(),
        }])
    );
    assert_eq!(life.take_blur_region(), None);

    handle.set_background_blur_region(&[]).unwrap();
    assert_eq!(life.take_blur_region(), Some(Vec::new()));
}

#[test]
fn backdrop_regions_advertise_standard_blur_validate_and_filter_fallback() {
    use solor::platform::{BackdropFallback, BackdropMaterial, BackdropRegion};

    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit.clone(), Weak::new());
    let handle = life.handle();

    assert!(handle.backdrop_capabilities().standard_blur);
    assert!(!handle.backdrop_capabilities().refraction);

    let blur_region = BackdropRegion::new(
        SurfaceRect::new(
            solor::px(10.0),
            solor::px(20.0),
            solor::px(100.0),
            solor::px(50.0),
        ),
        BackdropMaterial::default(),
    )
    .rounded(solor::px(12.0));
    let mut skipped_region = blur_region;
    skipped_region.fallback = BackdropFallback::None;

    handle
        .set_backdrop_regions(&[blur_region, skipped_region])
        .unwrap();
    assert!(revisit.replace(false));
    assert_eq!(
        life.take_blur_region(),
        Some(vec![BlurRegionEntry {
            rect: blur_region.bounds,
            radii: blur_region.radii,
        }])
    );

    let mut invalid = blur_region;
    invalid.bounds.size.width = solor::px(0.0);
    assert_eq!(
        handle.set_backdrop_regions(&[invalid]).unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert_eq!(
        handle
            .set_backdrop_regions(&[blur_region; MAX_BACKDROP_REGIONS + 1])
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );

    assert_eq!(
        map_haptic_pattern(HapticFeedback::Selection),
        NSHapticFeedbackPattern::Alignment
    );
    assert_eq!(
        map_haptic_pattern(HapticFeedback::Confirm),
        NSHapticFeedbackPattern::LevelChange
    );
    assert_eq!(
        map_haptic_pattern(HapticFeedback::LongPress),
        NSHapticFeedbackPattern::Generic
    );
}

#[test]
fn accent_color_converts_srgb_and_notifies_until_close() {
    assert_eq!(
        srgb_components_to_rgba(0.0, 0.5, 1.0, 1.0),
        Some(Rgba::new(0, 128, 255, 255))
    );
    assert_eq!(
        srgb_components_to_rgba(1.2, -0.1, 0.25, 1.0),
        Some(Rgba::new(255, 0, 64, 255))
    );
    assert_eq!(srgb_components_to_rgba(f64::NAN, 0.5, 0.5, 1.0), None);

    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit, Weak::new());
    let handle = life.handle();

    let observed = Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = observed.clone();
    let _sub = handle.observe_accent_color(move |accent| {
        recorded.borrow_mut().push(accent);
    });

    let blue = solor::rgb(0x007aff);
    let purple = solor::rgb(0xaf52de);
    assert_eq!(handle.accent_color(), None);
    life.set_accent_color(Some(blue));
    life.set_accent_color(Some(blue));
    assert_eq!(handle.accent_color(), Some(blue));
    life.set_accent_color(Some(purple));
    handle.close();
    life.set_accent_color(None);
    assert_eq!(*observed.borrow(), [Some(blue), Some(purple)]);
}

#[test]
fn fullscreen_requests_mark_revisit_drain_once_and_fail_after_close() {
    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit.clone(), Weak::new());
    let handle = life.handle();

    assert_eq!(life.take_fullscreen_request(), None);
    handle.set_fullscreen(true).unwrap();
    assert!(revisit.get());
    assert_eq!(life.take_fullscreen_request(), Some(true));
    assert_eq!(life.take_fullscreen_request(), None);

    revisit.set(false);
    handle.set_fullscreen(false).unwrap();
    assert!(revisit.get());
    assert_eq!(life.take_fullscreen_request(), Some(false));

    handle.close();
    let err = handle.set_fullscreen(true).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(life.take_fullscreen_request(), None);
}

#[test]
fn app_menu_presentation_actions_and_close_cleanup() {
    let revisit = Rc::new(Cell::new(false));
    let parent = make_life(revisit.clone(), Weak::new());
    let parent_handle = parent.handle();

    let presentations = Rc::new(std::cell::RefCell::new(Vec::new()));
    let presentations_ref = presentations.clone();
    let _pres_sub = parent_handle.observe_app_menu_presentation(move |mode| {
        presentations_ref.borrow_mut().push(mode);
    });

    let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
    let actions_ref = actions.clone();
    let _act_sub = parent_handle.observe_app_menu_actions(move |id| {
        actions_ref.borrow_mut().push(id);
    });

    assert_eq!(
        parent_handle.app_menu_presentation(),
        AppMenuPresentation::Local
    );
    let menu = AppMenu::new(vec![AppMenuItem::submenu(
        "_File",
        vec![AppMenuItem::action("file.new", "_New")],
    )]);
    parent_handle.set_app_menu(Some(menu)).unwrap();
    assert_eq!(
        parent_handle.app_menu_presentation(),
        AppMenuPresentation::Global
    );
    let gen1 = parent.app_menu_generation();
    assert!(gen1 > 0);
    assert_eq!(*presentations.borrow(), [AppMenuPresentation::Global]);

    parent.notify_app_menu_action("file.new".to_owned());
    assert_eq!(*actions.borrow(), ["file.new"]);

    let modal = make_life(revisit.clone(), Rc::downgrade(&parent));
    modal.attach_modal(&parent);
    parent.notify_app_menu_action("file.blocked".to_owned());
    assert_eq!(actions.borrow().len(), 1);
    modal.close();

    parent.notify_app_menu_action("file.after".to_owned());
    assert_eq!(*actions.borrow(), ["file.new", "file.after"]);

    parent_handle.set_app_menu(None).unwrap();
    assert_eq!(
        parent_handle.app_menu_presentation(),
        AppMenuPresentation::Local
    );
    assert!(parent.app_menu_generation() > gen1);
    assert_eq!(
        *presentations.borrow(),
        [AppMenuPresentation::Global, AppMenuPresentation::Local]
    );

    parent_handle.close();
    parent.notify_app_menu_action("file.closed".to_owned());
    assert_eq!(actions.borrow().len(), 2);
    assert_eq!(
        parent_handle.set_app_menu(None).unwrap_err().kind(),
        std::io::ErrorKind::BrokenPipe
    );
}

#[test]
fn popup_life_reports_none_titlebar_and_rejects_toplevel_operations() {
    let revisit = Rc::new(Cell::new(false));
    let life = WindowLife::new_popup(revisit, Rc::new(|| {}));
    let handle = life.handle();

    assert!(life.is_popup());
    assert_eq!(handle.title_bar_controls(), TitleBarControls::None);
    assert!(!handle.client_decorations());
    assert_eq!(
        handle.set_title("Popup").unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(
        handle.set_fullscreen(true).unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(
        handle.set_app_menu(None).unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(
        handle.minimize().unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(
        handle.set_maximized(true).unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(
        handle.set_always_on_top(true).unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    assert_eq!(handle.is_always_on_top(), None);
    assert!(!handle.window_control_enabled(WindowControl::Minimize));
    assert!(!handle.window_control_enabled(WindowControl::ToggleMaximize));
    assert!(!handle.window_control_enabled(WindowControl::ToggleDecorations));
}

#[test]
fn p0_window_life_controls_placement_and_frame_stats() {
    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit.clone(), Weak::new());
    let handle = life.handle();

    assert_eq!(handle.is_always_on_top(), Some(false));
    handle.set_always_on_top(true).unwrap();
    assert_eq!(handle.is_always_on_top(), Some(true));
    assert_eq!(life.take_always_on_top_request(), Some(true));

    assert!(life.visible_requested());
    handle.set_visible(false).unwrap();
    assert!(!life.visible_requested());
    assert_eq!(life.take_visibility_request(), Some(false));

    handle.minimize().unwrap();
    assert!(life.take_minimize_request());
    assert!(!life.take_minimize_request());

    assert!(handle.window_control_enabled(WindowControl::ToggleMaximize));
    assert!(handle.window_control_enabled(WindowControl::Minimize));
    life.set_resizable(false);
    assert!(!handle.window_control_enabled(WindowControl::ToggleMaximize));
    assert!(handle.window_control_enabled(WindowControl::Minimize));
    assert_eq!(
        handle.set_maximized(true).unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );

    life.set_resizable(true);
    let initial = WindowPlacement {
        display_id: "1".into(),
        position: solor::layout::Origin {
            x: solor::px(40.0),
            y: solor::px(60.0),
        },
        size: solor::layout::Size {
            width: solor::px(900.0),
            height: solor::px(600.0),
        },
        maximized: false,
        fullscreen: false,
    };
    handle.set_placement(&initial).unwrap();
    handle.set_maximized(true).unwrap();
    handle.set_fullscreen(true).unwrap();
    let updated = handle.placement().unwrap();
    assert!(updated.maximized);
    assert!(updated.fullscreen);
    assert_eq!(updated.size, initial.size);

    assert_eq!(handle.frame_stats().unwrap().rendered, 0);
    life.record_rendered(false);
    life.record_rendered(true);
    let stats = handle.frame_stats().unwrap();
    assert_eq!(stats.rendered, 2);
    assert_eq!(stats.submitted, 1);
    assert_eq!(stats.presented, None);
}

#[test]
fn system_drag_handler_subscription_clears_matching_token_only() {
    let revisit = Rc::new(Cell::new(false));
    let life = make_life(revisit, Weak::new());
    let handle = life.handle();

    let sub1 = life.set_system_drag_handler(Box::new(|_| SystemDragResponse::accept()));
    let _sub2 = life.set_system_drag_handler(Box::new(|_| SystemDragResponse::reject()));

    // Dropping a superseded subscription must NOT unregister the active handler.
    drop(sub1);

    let res = life.dispatch_system_drag(SystemDragEvent::Enter {
        id: SystemDragId::new(1),
        source: handle.clone(),
        position: solor::layout::Origin::default(),
    });
    assert!(!res.accept);

    // Replacing via WindowHandle and dropping the current subscription resets to reject.
    let sub3 = handle.set_system_drag_handler(|_| SystemDragResponse::accept());
    assert!(
        life.dispatch_system_drag(SystemDragEvent::Enter {
            id: SystemDragId::new(2),
            source: handle.clone(),
            position: solor::layout::Origin::default(),
        })
        .accept
    );
    drop(sub3);
    assert!(
        !life
            .dispatch_system_drag(SystemDragEvent::Enter {
                id: SystemDragId::new(3),
                source: handle.clone(),
                position: solor::layout::Origin::default(),
            })
            .accept
    );

    // Close clears active handler and suppresses subsequent events.
    let _sub4 = handle.set_system_drag_handler(|_| SystemDragResponse::accept());
    handle.close();
    assert!(
        !life
            .dispatch_system_drag(SystemDragEvent::Enter {
                id: SystemDragId::new(4),
                source: handle,
                position: solor::layout::Origin::default(),
            })
            .accept
    );
}
