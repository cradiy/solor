use super::button;
use crate::{MUTED, label, theme_color};
use solor::{Context, Div, SharedString, Styled, div, px, text, uniform_list};
use solor_platform::{authorize_audio_outputs, observe_audio_outputs, request_audio_output};
use std::io::{Error, ErrorKind};

pub(super) fn panel(cx: &mut Context<'_>) -> Option<Div> {
    let updates = observe_audio_outputs();
    if let Err(error) = &updates
        && error
            .downcast_ref::<Error>()
            .is_some_and(|error| error.kind() == ErrorKind::Unsupported)
    {
        return None;
    }

    let rows = cx.signal(Vec::<(String, String)>::new());
    let current = cx.signal(SharedString::from("Reading audio outputs…"));
    let bluetooth_permission_required = cx.signal(false);
    let message = cx.signal(SharedString::default());
    let show_message = cx.signal(false);
    let transfer_failure = cx.signal(SharedString::default());
    let show_transfer_failure = cx.signal(false);
    let show_outputs = cx.signal(false);

    cx.spawn(move |cx| async move {
        let mut updates = match updates {
            Ok(updates) => updates,
            Err(error) => return cx.set(current, format!("{error:#}").into()),
        };
        while let Some(state) = updates.next().await {
            let state = match state {
                Ok(state) => state,
                Err(error) => {
                    cx.set(current, format!("{error:#}").into())?;
                    cx.set(show_outputs, false)?;
                    cx.set(bluetooth_permission_required, false)?;
                    cx.set(show_transfer_failure, false)?;
                    continue;
                }
            };
            let outputs = &state.outputs;
            let selected = outputs
                .iter()
                .filter(|output| output.selected)
                .map(|output| output.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let description = if selected.is_empty() {
                SharedString::from("No output selected")
            } else {
                format!("Current output: {selected}").into()
            };
            cx.set(current, description)?;
            cx.set(show_outputs, !outputs.is_empty())?;
            cx.set(
                bluetooth_permission_required,
                state.bluetooth_permission_required,
            )?;
            cx.set(show_transfer_failure, state.failed_output.is_some())?;
            if let Some(failed) = state.failed_output {
                let name = outputs
                    .iter()
                    .find(|output| output.id == failed)
                    .map_or("the requested output", |output| output.name.as_str());
                cx.set(
                    transfer_failure,
                    format!("Could not switch to {name}").into(),
                )?;
            }
            cx.set(
                rows,
                state
                    .outputs
                    .into_iter()
                    .map(|output| (output.id, output.name))
                    .collect(),
            )?;
        }
        Ok(())
    });

    let muted = theme_color(cx, "foreground_secondary", MUTED);

    Some(
        div()
            .gap(px(8.))
            .items_stretch()
            .child(label("Audio output", 17., 24.))
            .child(text(current))
            .child_when(bluetooth_permission_required, move || {
                button("Allow Bluetooth audio outputs", false, move |cx| {
                    cx.spawn(move |cx| async move {
                        let result = authorize_audio_outputs().await;
                        let detail = match result {
                            Ok(true) => None,
                            Ok(false) => {
                                Some(SharedString::from("Bluetooth permission was not granted"))
                            }
                            Err(error) => Some(format!("{error:#}").into()),
                        };
                        cx.set(show_message, detail.is_some())?;
                        cx.set(message, detail.unwrap_or_default())
                    });
                    Ok(())
                })
            })
            .child_when(show_outputs, move || {
                uniform_list(rows, px(36.), move |(id, name)| {
                    button(name, false, move |cx| {
                        let result = request_audio_output(&id);
                        cx.set(show_message, result.is_err())?;
                        if let Err(error) = result {
                            cx.set(message, format!("{error:#}").into())?;
                        }
                        Ok(())
                    })
                })
                .h(px(108.))
            })
            .child_when(show_transfer_failure, move || {
                text(transfer_failure).text_color(muted)
            })
            .child_when(show_message, move || text(message).text_color(muted)),
    )
}
