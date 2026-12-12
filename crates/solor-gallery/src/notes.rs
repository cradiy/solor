use solor::{
    Context, Div, IntoElement, SharedString, Signal, Styled,
    clipboard::Clipboard,
    component, div, px, rgb,
    style::Property,
    text,
    text::{TextInputState, TextSelection},
};
use solor_widgets::{Button, Checkbox, Segment, Segmented, TextArea, TextView, WidgetThemeRuntime};

use crate::{INK, LINE, MUTED, design, specimen_view, theme_color};

pub(super) const FIRST_NOTE: &str = "# Field recording session\nFriday morning at the harbor. Meet at the east pier before the first ferry.\n\n## Recording plan\n- Capture one minute of room tone before each take.\n- Record both the dock ambience and the ferry from the shore.\n\n## Equipment checklist\n- [x] Charge the recorder\n- [ ] Pack the windscreen\n- [ ] Format the spare memory card";

pub(super) fn notebook(
    draft: Signal<TextInputState>,
    clipboard: Clipboard,
    compact: bool,
) -> impl IntoElement {
    component(move |cx| {
        let muted = theme_color(cx, "foreground_secondary", MUTED);
        let mode = cx.signal(SharedString::from("Preview"));
        let editing = cx
            .derived(move |r| Ok(r.read(mode)?.as_str() == "Write"))
            .expect("notebook mode");
        let previewing = cx
            .derived(move |r| Ok(!*r.read(editing)?))
            .expect("notebook preview");
        let words = Property::from_signal(draft, |doc| {
            SharedString::from(format!(
                "{} words",
                doc.text()
                    .split_whitespace()
                    .filter(|word| word.chars().any(char::is_alphanumeric)
                        && !matches!(*word, "[x]" | "[X]"))
                    .count()
            ))
        });
        let status = cx.signal(SharedString::default());
        let toolbar = div()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div().w(px(188.)).child(
                    Segmented::new(["Write", "Preview"].map(|v| Segment::new(v, v)), mode)
                        .full_width(true)
                        .on_change(move |value, cx| {
                            cx.set(status, "".into())?;
                            cx.set(mode, value)
                        }),
                ),
            )
            .child(
                Button::new("Copy Markdown")
                    .variant("secondary")
                    .on_press(move |cx| {
                        let write = clipboard.write_text_async(cx.read(draft)?.text());
                        cx.spawn(move |cx| async move {
                            let message = match write.await {
                                Ok(()) => "Copied to clipboard",
                                Err(error) => {
                                    log::warn!("Could not copy the note: {error}");
                                    "Clipboard unavailable"
                                }
                            };
                            cx.set(status, message.into())
                        });
                        Ok(())
                    }),
            );
        specimen_view(
            div()
                .items_stretch()
                .p(px(if compact { 14. } else { 20. }))
                .gap(px(14.))
                .child(
                    text("Notebook")
                        .text_size(px(if compact { 26. } else { 30. }))
                        .font_weight(650),
                )
                .child(toolbar)
                .child_when(editing, move || {
                    TextArea::new(draft)
                        .accessible_label("Note source")
                        .placeholder("Write your note…")
                        .full_width(true)
                        .rows(14)
                        .on_change(move |_, cx| cx.set(status, "".into()))
                })
                .child_when(previewing, move || {
                    component(move |cx| preview(cx, draft, status, compact))
                })
                .child(
                    div()
                        .flex_row()
                        .flex_wrap()
                        .justify_between()
                        .gap(px(8.))
                        .text_color(muted)
                        .child(text(words))
                        .child(text(status)),
                ),
        )
    })
}

fn preview(
    cx: &mut Context<'_>,
    draft: Signal<TextInputState>,
    status: Signal<SharedString>,
    compact: bool,
) -> Div {
    let muted = theme_color(cx, "foreground_secondary", MUTED);
    let mut page = div()
        .selection_scope(true)
        .items_stretch()
        .p(px(if compact { 16. } else { 22. }))
        .gap(px(9.))
        .rounded(px(14.))
        .border(px(1.));
    page = if let Some(&theme) = cx.use_context::<WidgetThemeRuntime>() {
        page.border_color(design::themed_color(cx, theme, "edge"))
            .bg(design::themed_color(cx, theme, "surface"))
            .text_color(design::themed_color(cx, theme, "foreground"))
    } else {
        page.border_color(LINE).bg(rgb(0xffffff)).text_color(INK)
    };
    let source = cx.read(draft).expect("mounted notebook draft").text();
    if source.trim().is_empty() {
        return page.child(text("Empty note").text_color(muted));
    }
    let mut start = 0;
    for raw in source.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        page = if let Some(title) = line.strip_prefix("# ") {
            page.child(
                TextView::new(title.to_owned())
                    .w_full()
                    .font_family(solor::GenericFontFamily::Serif)
                    .text_size(px(if compact { 26. } else { 32. }))
                    .line_height(px(if compact { 34. } else { 40. })),
            )
        } else if let Some(title) = line.strip_prefix("## ") {
            page.child(
                TextView::new(title.to_owned())
                    .w_full()
                    .font_weight(650)
                    .text_size(px(19.))
                    .pt(px(6.)),
            )
        } else if let Some(label) = ["- [ ] ", "- [x] ", "- [X] "]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix))
        {
            let marker = start + 3;
            let checked = Property::from_signal(draft, move |doc| {
                matches!(doc.text().as_bytes().get(marker), Some(b'x' | b'X'))
            });
            page.child(
                div()
                    .flex_row()
                    .items_center()
                    .gap(px(9.))
                    .child(
                        Checkbox::new(checked)
                            .accessible_label(label.to_owned())
                            .on_change(move |checked, cx| {
                                cx.update_in_place(draft, |doc| -> anyhow::Result<()> {
                                    doc.select(TextSelection {
                                        anchor: marker,
                                        head: marker + 1,
                                    })?;
                                    doc.commit(if checked { "x" } else { " " });
                                    Ok(())
                                })??;
                                cx.set(status, "".into())
                            }),
                    )
                    .child(
                        TextView::new(label.to_owned())
                            .flex_1()
                            .min_w(px(0.))
                            .line_height(px(24.)),
                    ),
            )
        } else if let Some(item) = line.strip_prefix("- ") {
            page.child(
                div()
                    .flex_row()
                    .gap(px(9.))
                    .child(text("•").text_color(muted).line_height(px(24.)))
                    .child(
                        TextView::new(item.to_owned())
                            .flex_1()
                            .min_w(px(0.))
                            .line_height(px(24.)),
                    ),
            )
        } else if line.is_empty() {
            page
        } else {
            page.child(TextView::new(line.to_owned()).w_full().line_height(px(24.)))
        };
        start += raw.len();
    }
    page
}
