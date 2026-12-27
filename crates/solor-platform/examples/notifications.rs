//! Send, replace and withdraw a system notification from the same window.
use solor::{SharedString, Styled, Ui, component, div, px, rgb, text};
use solor_platform::{
    Notification, NotificationCenter, NotificationEvent, NotificationOptions,
    NotificationPermission, WindowOptions, run_window_with,
};

const APP_ID: &str = "org.solor.Notifications";
const APP_NAME: &str = "Solor";

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
const WEB_ICON: &str = concat!(
    "data:image/svg+xml,",
    "<svg xmlns='http://www.w3.org/2000/svg' width='192' height='192' viewBox='0 0 64 64'>",
    "<rect width='64' height='64' rx='16' fill='%23155d54'/>",
    "<path d='M35 15H25a8.5 8.5 0 0 0 0 17h14a8.5 8.5 0 0 1 0 17H17'",
    " fill='none' stroke='white' stroke-width='7' stroke-linecap='round'/>",
    "<circle cx='47' cy='15' r='5' fill='%23c4ed82'/></svg>",
);

fn notification_options() -> NotificationOptions {
    let options = NotificationOptions::new(APP_ID, APP_NAME).android_channel("exports", "Exports");
    #[cfg(target_os = "windows")]
    let options = options.windows_register_application();
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let options = options
        .app_icon(WEB_ICON)
        .web_service_worker("./solor-notifications.js");
    options
}

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    let options = WindowOptions::new("Solor · Notifications")
        .app_id(APP_ID)
        .size(px(460.0), px(188.0));
    run_window_with(options, Ui::new(), |window| {
        component(move |cx| {
            let status = cx.signal(SharedString::from("Connecting…"));
            let service = cx.signal(None::<NotificationCenter>);
            cx.spawn(move |cx| async move {
                let center = match NotificationCenter::new(notification_options()).await {
                    Ok(center) => center,
                    Err(error) => return cx.set(status, format!("{error:#}").into()),
                };
                cx.update_in_place(service, |slot| *slot = Some(center.clone()))?;
                cx.set(status, "Ready to send".into())?;
                while let Some(event) = center.next_event().await {
                    let message = match event {
                        NotificationEvent::Replied { text, .. } => format!("Reply · {text}"),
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
                        NotificationEvent::Failed { message, .. } => message,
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
                    .px(px(12.0))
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
                        let request = progress.map(|_| center.request_permission());
                        cx.spawn(move |cx| async move {
                            if let Some(request) = request {
                                match request.await {
                                    Ok(NotificationPermission::Granted) => {}
                                    Ok(_) => {
                                        return cx.set(status, "Notifications are disabled".into());
                                    }
                                    Err(error) => {
                                        return cx.set(status, format!("{error:#}").into());
                                    }
                                }
                            }
                            let result = if let Some(percent) = progress {
                                let mut note = Notification::new(
                                    "export",
                                    "Exporting photos",
                                    format!("{percent}% complete"),
                                )
                                .silent(percent > 25);
                                if center.capabilities().progress {
                                    note = note.progress(percent);
                                }
                                if center.capabilities().inline_reply {
                                    note = note.reply("comment", "Comment", "Add a comment");
                                }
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
                .p(px(16.0))
                .gap(px(12.0))
                .bg(rgb(0xf4f8f6))
                .text_color(rgb(0x153e39))
                .child(text("System notifications").text_size(px(22.0)))
                .child(text(status).text_size(px(14.0)))
                .child(
                    div()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(button("Send", Some(25)))
                        .child(button("Update", Some(75)))
                        .child(button("Withdraw", None)),
                )
        })
    })
}
