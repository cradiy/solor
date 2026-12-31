use super::*;

#[test]
fn classifies_notification_activation_reply_and_dismissal() {
    assert_eq!(category_identifier_for("msg-1"), "solor.notification.msg-1");

    let default_tap =
        classify_notification_response("n1".into(), "default", "default", "dismiss", None);
    assert!(matches!(
        default_tap,
        NotificationEvent::Activated {
            id,
            action: None,
            ..
        } if id == "n1"
    ));

    let reply = classify_notification_response(
        "n2".into(),
        "reply",
        "default",
        "dismiss",
        Some("Hello".into()),
    );
    assert!(matches!(
        reply,
        NotificationEvent::Replied {
            id,
            action,
            text,
            ..
        } if id == "n2" && action == "reply" && text == "Hello"
    ));

    let dismissed =
        classify_notification_response("n3".into(), "dismiss", "default", "dismiss", None);
    assert!(matches!(
        dismissed,
        NotificationEvent::Closed {
            id,
            reason: NotificationCloseReason::Dismissed,
            ..
        } if id == "n3"
    ));
}
