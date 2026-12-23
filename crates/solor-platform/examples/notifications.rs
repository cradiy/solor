//! Send, replace and withdraw a desktop notification from the same window.
use solor::{SharedString, Styled, Ui, component, div, px, rgb, text};
use solor_platform::{
    Notification, NotificationCenter, NotificationEvent, NotificationOptions, WindowOptions,
    run_window_with,
};

const APP_ID: &str = "org.solor.Notifications";

fn main() -> anyhow::Result<()> {
    let options = WindowOptions::new("Solor · Notifications")
        .app_id(APP_ID)
        .size(px(460.0), px(188.0));
    run_window_with(options, Ui::new(), |window| {
        component(move |cx| {
            let status = cx.signal(SharedString::from("Connecting to desktop…"));
            let service = cx.signal(None::<NotificationCenter>);
            cx.spawn(move |cx| async move {
                let center = match NotificationCenter::new(NotificationOptions::new(
                    APP_ID, "Solor",
                ))
                .await
                {
                    Ok(center) => center,
                    Err(error) => return cx.set(status, format!("{error:#}").into()),
                };
                cx.update_in_place(service, |slot| *slot = Some(center.clone()))?;
                cx.set(status, "Ready to send".into())?;
                while let Some(event) = center.next_event().await {
                    let message = match event {
                        NotificationEvent::Activated {
                            action,
                            activation_token,
                            ..
                        } => {
                            #[cfg(target_os = "linux")]
                            if let Some(token) = activation_token {
                                use solor_platform::WaylandWindowExt;
                                window.activate_with_token(token);
                            } else {
                                window.activate();
                            }
                            #[cfg(not(target_os = "linux"))]
                            {
                                let _ = activation_token;
                                window.activate();
                            }
                            format!("Activated · {}", action.as_deref().unwrap_or("default"))
                        }
                        NotificationEvent::Closed { reason, .. } => format!("Closed · {reason:?}"),
                    };
                    cx.set(status, message.into())?;
                }
                cx.update_in_place(service, |slot| *slot = None)?;
                cx.set(status, "Notification service disconnected".into())
            });

            let button = move |label: &'static str, progress: Option<u8>| {
                div()
                    .cursor_pointer()
                    .rounded_full()
                    .px(px(18.0))
                    .py(px(9.0))
                    .bg(rgb(if progress.is_some() {
                        0x155d54
                    } else {
                        0xdce7e4
                    }))
                    .text_color(rgb(if progress.is_some() {
                        0xffffff
                    } else {
                        0x153e39
                    }))
                    .child(label)
                    .on_click(move |cx| {
                        let Some(center) = cx.read(service)?.clone() else {
                            return Ok(());
                        };
                        cx.spawn(move |cx| async move {
                            let result = if let Some(percent) = progress {
                                let mut note = Notification::new(
                                    "export",
                                    "Exporting photos",
                                    format!("{percent}% complete"),
                                )
                                .icon("folder-pictures")
                                .progress(percent)
                                .silent(percent > 25);
                                if center.capabilities().actions {
                                    note = note.action("view", "View export");
                                }
                                center
                                    .show(note)
                                    .await
                                    .map(|()| format!("Sent · {percent}%"))
                            } else {
                                center
                                    .remove("export")
                                    .await
                                    .map(|()| "Withdrawn".to_owned())
                            };
                            cx.set(
                                status,
                                result.unwrap_or_else(|error| format!("{error:#}")).into(),
                            )
                        });
                        Ok(())
                    })
            };
            div()
                .w_full()
                .h_full()
                .p(px(24.0))
                .gap(px(12.0))
                .bg(rgb(0xf4f8f6))
                .text_color(rgb(0x153e39))
                .child(text("Desktop notifications").text_size(px(22.0)))
                .child(text(status).text_size(px(14.0)))
                .child(
                    div()
                        .flex_row()
                        .gap(px(10.0))
                        .child(button("Send", Some(25)))
                        .child(button("Update", Some(75)))
                        .child(button("Withdraw", None)),
                )
        })
    })
}
