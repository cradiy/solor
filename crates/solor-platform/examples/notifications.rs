//! Send, update and withdraw a system notification from the same window.
use solor::{SharedString, Styled, Ui, component, div, px, rgb, text};
use solor_platform::{
    Notification, NotificationCenter, NotificationEvent, NotificationOptions,
    NotificationPermission, NotificationSelection, WindowOptions, run_window_with,
};

const APP_ID: &str = "org.solor.Notifications";
const APP_NAME: &str = "Solor";
const INITIAL_PROGRESS: u8 = 25;

#[derive(Clone, Copy)]
enum Action {
    Send(u8),
    Withdraw,
    #[cfg(target_os = "windows")]
    Schedule,
    #[cfg(target_os = "windows")]
    Cancel,
    #[cfg(target_os = "windows")]
    Status,
}

impl Action {
    async fn run(self, center: &NotificationCenter) -> anyhow::Result<String> {
        match self {
            Self::Send(percent) => send(center, percent).await,
            Self::Withdraw => {
                center.remove("export").await?;
                Ok("Withdrawn".into())
            }
            #[cfg(target_os = "windows")]
            Self::Schedule => {
                use solor_platform::NotificationScenario;

                let at = jiff::Timestamp::now().checked_add(std::time::Duration::from_secs(10))?;
                let note =
                    Notification::new("reminder", "Photos ready", "Your export is complete.")
                        .scenario(NotificationScenario::Reminder)
                        .selection(
                            NotificationSelection::new(
                                "delay",
                                [("1", "1 minute"), ("5", "5 minutes"), ("15", "15 minutes")],
                            )
                            .selected("5"),
                        )
                        .snooze(Some("delay"))
                        .dismiss_button();
                center.schedule(note, at).await?;
                Ok("Scheduled in 10 seconds".into())
            }
            #[cfg(target_os = "windows")]
            Self::Cancel => {
                let canceled = center.cancel_scheduled("reminder").await?;
                Ok(if canceled {
                    "Schedule canceled"
                } else {
                    "No pending reminder"
                }
                .into())
            }
            #[cfg(target_os = "windows")]
            Self::Status => {
                let export = if center.is_in_history("export").await? {
                    "in history"
                } else {
                    "absent"
                };
                let reminder = match center.scheduled_at("reminder").await? {
                    Some(at) => format!(
                        "due in {}s",
                        (at.as_second() - jiff::Timestamp::now().as_second()).max(0)
                    ),
                    None => "not scheduled".into(),
                };
                Ok(format!("Export · {export}    Reminder · {reminder}"))
            }
        }
    }
}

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
    let options = options.windows_cold_start();
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let options = options
        .app_icon(WEB_ICON)
        .web_service_worker("./solor-notifications.js");
    options
}

async fn send(center: &NotificationCenter, percent: u8) -> anyhow::Result<String> {
    let status = format!("{percent}% complete");
    let updating = percent != INITIAL_PROGRESS;
    #[cfg(target_os = "windows")]
    if updating {
        let found = center.update_progress("export", percent, &status).await?;
        return Ok(if found {
            format!("Updated · {percent}%")
        } else {
            "Send a notification first".into()
        });
    }
    let mut note = Notification::new("export", "Exporting photos", status).silent(updating);
    let capabilities = center.capabilities();
    if capabilities.progress {
        note = note.progress(percent);
    }
    if capabilities.selection {
        note = note.selection(
            NotificationSelection::new(
                "album",
                [("library", "Library"), ("favorites", "Favorites")],
            )
            .selected("library"),
        );
    }
    if capabilities.inline_reply {
        note = note.reply("comment", "Comment", "Add a comment");
    }
    if capabilities.actions {
        note = note.action("view", "View export");
    }
    center.show(note).await?;
    Ok(format!("Sent · {percent}%"))
}

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    let height = if cfg!(target_os = "windows") {
        228.0
    } else {
        188.0
    };
    let options = WindowOptions::new("Solor · Notifications")
        .app_id(APP_ID)
        .size(px(460.0), px(height));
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
                    let (mut message, inputs) = match event {
                        NotificationEvent::Replied { text, inputs, .. } => {
                            (format!("Reply · {text}"), inputs)
                        }
                        NotificationEvent::Activated {
                            action,
                            activation_token,
                            inputs,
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
                            (
                                format!("Activated · {}", action.as_deref().unwrap_or("default")),
                                inputs,
                            )
                        }
                        NotificationEvent::Failed { message, .. } => (message, Default::default()),
                        NotificationEvent::Closed { reason, .. } => {
                            (format!("Closed · {reason:?}"), Default::default())
                        }
                    };
                    if let Some(album) = inputs.get("album") {
                        message.push_str(" · ");
                        message.push_str(album);
                    }
                    cx.set(status, message.into())?;
                }
                cx.update_in_place(service, |slot| *slot = None)?;
                cx.set(status, "Notification service disconnected".into())
            });

            let button = move |label: &'static str, action: Action| {
                let posting = match action {
                    Action::Send(_) => true,
                    Action::Withdraw => false,
                    #[cfg(target_os = "windows")]
                    Action::Schedule => true,
                    #[cfg(target_os = "windows")]
                    Action::Cancel | Action::Status => false,
                };
                div()
                    .cursor_pointer()
                    .rounded_full()
                    .px(px(12.0))
                    .py(px(9.0))
                    .bg(rgb(if posting { 0x155d54 } else { 0xdce7e4 }))
                    .text_color(rgb(if posting { 0xffffff } else { 0x153e39 }))
                    .child(label)
                    .on_click(move |cx| {
                        let Some(center) = cx.read(service)?.clone() else {
                            return Ok(());
                        };
                        let request = posting.then(|| center.request_permission());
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
                            let result = action.run(&center).await;
                            cx.set(
                                status,
                                result.unwrap_or_else(|error| format!("{error:#}")).into(),
                            )
                        });
                        Ok(())
                    })
            };
            let controls = div()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .child(button("Send", Action::Send(INITIAL_PROGRESS)))
                .child(button("Update", Action::Send(75)))
                .child(button("Withdraw", Action::Withdraw));
            #[cfg(target_os = "windows")]
            let controls = div().gap(px(10.0)).child(controls).child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(10.0))
                    .child(button("Remind in 10s", Action::Schedule))
                    .child(button("Cancel reminder", Action::Cancel))
                    .child(button("Status", Action::Status)),
            );
            div()
                .w_full()
                .h_full()
                .p(px(16.0))
                .gap(px(12.0))
                .bg(rgb(0xf4f8f6))
                .text_color(rgb(0x153e39))
                .child(text("System notifications").text_size(px(22.0)))
                .child(text(status).text_size(px(14.0)))
                .child(controls)
        })
    })
}
