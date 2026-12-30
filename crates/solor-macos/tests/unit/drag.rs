use super::*;
use solor::platform::SystemDragOptions;

#[test]
fn internal_drag_payload_round_trips_and_rejects_foreign_values() {
    let id = SystemDragId::new(42);
    let encoded = encode_internal_drag_payload(9182, id);
    assert_eq!(parse_internal_drag_payload(&encoded), Some((9182, id)));

    assert_eq!(parse_internal_drag_payload("text/uri-list"), None);
    assert_eq!(parse_internal_drag_payload("pid=abc;id=1"), None);
    assert_eq!(parse_internal_drag_payload("pid=12"), None);
}

#[test]
fn drag_frame_in_view_applies_top_left_hotspot_in_appkit_coords() {
    let size = Size {
        width: px(160.0),
        height: px(48.0),
    };
    let origin = drag_frame_in_view(
        NSPoint::new(200.0, 300.0),
        size,
        Origin {
            x: px(0.0),
            y: px(0.0),
        },
    );
    assert_eq!(
        origin,
        NSRect::new(NSPoint::new(200.0, 252.0), NSSize::new(160.0, 48.0))
    );

    let centered = drag_frame_in_view(
        NSPoint::new(200.0, 300.0),
        size,
        Origin {
            x: px(80.0),
            y: px(24.0),
        },
    );
    assert_eq!(
        centered,
        NSRect::new(NSPoint::new(120.0, 276.0), NSSize::new(160.0, 48.0))
    );
}

#[test]
fn validate_drag_options_checks_finite_positive_icon_size_and_finite_hotspot() {
    assert!(validate_drag_options(&SystemDragOptions::default()).is_ok());
    assert!(
        validate_drag_options(&SystemDragOptions::new().icon_size(Size {
            width: px(120.0),
            height: px(36.0),
        }))
        .is_ok()
    );
    assert!(
        validate_drag_options(&SystemDragOptions::new().icon_size(Size {
            width: px(0.0),
            height: px(36.0),
        }))
        .is_err()
    );
    assert!(
        validate_drag_options(&SystemDragOptions::new().icon_size(Size {
            width: px(120.0),
            height: px(f32::NAN),
        }))
        .is_err()
    );
    assert!(
        validate_drag_options(&SystemDragOptions::new().icon_hotspot(Origin {
            x: px(f32::INFINITY),
            y: px(0.0),
        }))
        .is_err()
    );
}

#[test]
fn resolve_drag_end_distinguishes_dropped_unaccepted_and_cancelled() {
    let target = WindowHandle::new(std::rc::Weak::<crate::life::WindowLife>::new());
    let pos = Origin {
        x: px(120.0),
        y: px(24.0),
    };

    assert_eq!(
        resolve_drag_end(
            NSDragOperation::Move,
            Some((target.clone(), pos)),
            true,
            false,
            false,
        ),
        SystemDragEnd::Dropped {
            target: target.clone(),
            position: pos,
        }
    );

    assert_eq!(
        resolve_drag_end(NSDragOperation::None, None, false, false, false),
        SystemDragEnd::Unaccepted
    );

    assert_eq!(
        resolve_drag_end(NSDragOperation::None, None, true, false, false),
        SystemDragEnd::Cancelled
    );

    assert_eq!(
        resolve_drag_end(NSDragOperation::None, None, false, true, false),
        SystemDragEnd::Cancelled
    );

    assert_eq!(
        resolve_drag_end(
            NSDragOperation::Move,
            Some((target, pos)),
            true,
            false,
            true,
        ),
        SystemDragEnd::Cancelled
    );
}

#[test]
fn system_drag_session_validates_inputs_and_clears_after_completion() {
    let revisit = Rc::new(Cell::new(false));
    let id = SystemDragId::new(7);
    let session = MacDragSession::new(
        id,
        &SystemDragOptions::default(),
        revisit.clone(),
        Rc::new(|| {}),
    );
    let handle = session.handle();

    assert!(handle.is_active());
    assert_eq!(handle.id(), id);

    assert!(
        handle
            .update_icon(
                Size {
                    width: px(0.0),
                    height: px(40.0),
                },
                Origin::default()
            )
            .is_err()
    );
    assert!(
        handle
            .update_icon(
                Size {
                    width: px(100.0),
                    height: px(40.0),
                },
                Origin {
                    x: px(f32::NAN),
                    y: px(0.0),
                }
            )
            .is_err()
    );

    handle
        .update_icon(
            Size {
                width: px(220.0),
                height: px(44.0),
            },
            Origin {
                x: px(16.0),
                y: px(12.0),
            },
        )
        .unwrap();
    assert!(revisit.replace(false));
    assert!(session.take_icon_dirty());

    handle.set_icon_visible(false).unwrap();
    assert!(revisit.replace(false));
    assert!(!session.icon_visible());
    assert!(session.take_icon_dirty());

    handle.request_icon_redraw();
    assert!(revisit.replace(false));
    assert!(session.take_icon_dirty());

    handle.cancel();
    assert!(revisit.replace(false));
    assert!(session.cancel_requested());

    session.deactivate();
    assert!(!handle.is_active());
    assert!(handle.set_icon_visible(true).is_err());
    assert!(
        handle
            .update_icon(
                Size {
                    width: px(100.0),
                    height: px(40.0),
                },
                Origin::default()
            )
            .is_err()
    );
}

#[test]
fn file_drag_validates_paths_popup_and_closed_windows() {
    use std::path::PathBuf;
    use std::task::{Context, Poll, Waker};

    fn poll_ready(mut fut: solor::platform::FileDrag) -> std::io::Result<bool> {
        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(res) => res,
            Poll::Pending => panic!("expected immediate result"),
        }
    }

    let revisit = Rc::new(Cell::new(false));
    let popup = crate::life::WindowLife::new_popup(revisit.clone(), Rc::new(|| {}));
    let popup_handle = popup.handle();
    let popup_res = poll_ready(popup_handle.drag_files(vec![PathBuf::from("/tmp/test")]));
    assert_eq!(
        popup_res.unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );

    let life = crate::life::WindowLife::new(revisit, Weak::new(), false, Rc::new(|| {}));
    let handle = life.handle();

    let empty_res = poll_ready(handle.drag_files(Vec::new()));
    assert_eq!(
        empty_res.unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );

    let rel_res = poll_ready(handle.drag_files(vec![PathBuf::from("relative.txt")]));
    assert_eq!(
        rel_res.unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );

    handle.close();
    let closed_res = poll_ready(handle.drag_files(vec![PathBuf::from("/tmp/test")]));
    assert_eq!(
        closed_res.unwrap_err().kind(),
        std::io::ErrorKind::BrokenPipe
    );
}
