//! Round trip against an isolated desktop notification service.
#![cfg(all(target_os = "linux", feature = "notifications"))]

use anyhow::Result;
use solor::platform::{
    Notification, NotificationCloseReason, NotificationEvent, NotificationOptions,
};
use solor_linux::NotificationCenter;
use std::collections::HashMap;
use zbus::{object_server::SignalEmitter, zvariant::OwnedValue};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

struct Server(async_channel::Sender<u32>);

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&str> {
        vec!["actions", "body", "body-markup"]
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        _app: &str,
        replaces: u32,
        _icon: &str,
        _title: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _timeout: i32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<u32> {
        if body != "A &amp; B"
            || actions != ["default", "Open", "view", "View"]
            || hints.get("value").and_then(|v| i32::try_from(v).ok()) != Some(75)
        {
            return Err(zbus::fdo::Error::InvalidArgs("invalid content".into()));
        }
        self.0.try_send(replaces).unwrap();
        // A desktop can dispatch a response before the caller processes the method reply.
        emitter
            .emit(SERVICE, "ActivationToken", &(42u32, "token"))
            .await?;
        emitter
            .emit(SERVICE, "ActionInvoked", &(42u32, "view"))
            .await?;
        Ok(42)
    }

    fn close_notification(&self, id: u32) {
        self.0.try_send(id).unwrap();
    }
}

#[test]
#[ignore = "SOLOR_TEST_BUS=1 dbus-run-session -- cargo test -p solor-linux --features notifications --test notifications -- --ignored"]
fn notification_identity_tracks_replacement_immediate_activation_and_daemon_exit() -> Result<()> {
    assert_eq!(std::env::var("SOLOR_TEST_BUS").as_deref(), Ok("1"));
    futures_lite::future::block_on(async {
        let (tx, calls) = async_channel::bounded(4);
        let server = zbus::connection::Builder::session()?
            .name(SERVICE)?
            .serve_at(PATH, Server(tx))?
            .build()
            .await?;
        let center =
            NotificationCenter::new(NotificationOptions::new("org.solor.Test", "Test")).await?;
        let note = Notification::new("export", "Export", "A & B")
            .action("view", "View")
            .progress(75);
        for replaces in [0, 42] {
            center.clone().show(note.clone()).await?;
            assert_eq!(calls.try_recv()?, replaces);
            assert_eq!(
                center.next_event().await,
                Some(NotificationEvent::Activated {
                    group: None,
                    id: "export".into(),
                    action: Some("view".into()),
                    activation_token: Some("token".into()),
                    inputs: Default::default(),
                })
            );
        }
        server
            .emit_signal(
                None::<&str>,
                PATH,
                SERVICE,
                "NotificationClosed",
                &(42u32, 2u32),
            )
            .await?;
        assert_eq!(
            center.next_event().await,
            Some(NotificationEvent::Closed {
                group: None,
                id: "export".into(),
                reason: NotificationCloseReason::Dismissed
            })
        );
        center.show(note).await?;
        assert_eq!(calls.try_recv()?, 0);
        assert!(matches!(
            center.next_event().await,
            Some(NotificationEvent::Activated { .. })
        ));
        center.remove("export").await?;
        assert_eq!(calls.try_recv()?, 42);
        server.release_name(SERVICE).await?;
        assert_eq!(center.next_event().await, None);
        Ok(())
    })
}
