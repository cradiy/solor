use super::*;

#[test]
fn authorization_status_maps_to_solor_permission() {
    assert_eq!(
        map_authorization_status(UNAuthorizationStatus::Authorized),
        NotificationPermission::Granted
    );
    assert_eq!(
        map_authorization_status(UNAuthorizationStatus::Provisional),
        NotificationPermission::Granted
    );
    assert_eq!(
        map_authorization_status(UNAuthorizationStatus::Ephemeral),
        NotificationPermission::Granted
    );
    assert_eq!(
        map_authorization_status(UNAuthorizationStatus::Denied),
        NotificationPermission::Denied
    );
    assert_eq!(
        map_authorization_status(UNAuthorizationStatus::NotDetermined),
        NotificationPermission::NotDetermined
    );
}

#[test]
fn classify_response_distinguishes_default_button_reply_and_dismiss() {
    assert_eq!(
        classify_notification_response("export".into(), "default", "default", "dismiss", None),
        NotificationEvent::Activated {
            group: None,
            id: "export".into(),
            action: None,
            activation_token: None,
            inputs: BTreeMap::new(),
        }
    );
    assert_eq!(
        classify_notification_response("export".into(), "view", "default", "dismiss", None),
        NotificationEvent::Activated {
            group: None,
            id: "export".into(),
            action: Some("view".into()),
            activation_token: None,
            inputs: BTreeMap::new(),
        }
    );
    assert_eq!(
        classify_notification_response(
            "export".into(),
            "comment",
            "default",
            "dismiss",
            Some("Looks great".into()),
        ),
        NotificationEvent::Replied {
            group: None,
            id: "export".into(),
            action: "comment".into(),
            text: "Looks great".into(),
            inputs: BTreeMap::new(),
        }
    );
    assert_eq!(
        classify_notification_response("export".into(), "dismiss", "default", "dismiss", None),
        NotificationEvent::Closed {
            group: None,
            id: "export".into(),
            reason: NotificationCloseReason::Dismissed,
        }
    );
}

#[test]
fn unbundled_test_process_fails_gracefully_without_crashing() {
    use std::task::{Context, Poll, Waker};

    let mut fut = Box::pin(NotificationCenter::new(NotificationOptions::new(
        "org.solor.Test",
        "Solor",
    )));
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    let Poll::Ready(result) = fut.as_mut().poll(&mut cx) else {
        panic!("expected immediate bundle validation failure in unbundled cargo test process");
    };
    let err = result
        .err()
        .expect("unbundled test binary has no CFBundleIdentifier");
    assert!(
        err.to_string().contains("CFBundleIdentifier"),
        "unexpected error: {err:#}"
    );
}
