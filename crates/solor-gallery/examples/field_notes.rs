//! A shared window and terminal view for collecting field notes.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod desktop {
    use anyhow::Result;
    use clap::{Arg, ArgAction, Command};
    use solor::{
        Context, ImageAsset, Render, SharedString, Signal, SignalVec, Styled, Ui, component, div,
        image, px, rgb, text, text::TextInputState, uniform_list,
    };
    use solor_neutral::NeutralTheme;
    use solor_platform::{GraphicsProtocol, Tui, WindowOptions, run_window};
    use solor_widgets::{Button, TextInput, WidgetThemeRuntime, provide_widget_theme};

    fn add(
        cx: &mut Context<'_>,
        draft: Signal<TextInputState>,
        notes: SignalVec<SharedString>,
        status: Signal<SharedString>,
    ) -> Result<()> {
        let line = cx.read(draft)?.text().trim();
        if line.is_empty() {
            return Ok(());
        }
        notes.insert(0, line.to_owned().into(), cx)?;
        cx.update_in_place(draft, |state| *state = TextInputState::new(""))?;
        let count = notes.items(cx)?.len();
        cx.set(status, format!("{count} entries").into())
    }

    fn notebook(sky: ImageAsset) -> impl Render {
        component(move |cx| {
            let theme = WidgetThemeRuntime::new(cx, NeutralTheme::dark());
            let notes = cx.signal_vec(
                [
                    "First light on the western ridge",
                    "Mist over the trail",
                    "Camp at the lake",
                ]
                .map(SharedString::from),
            );
            let status = cx.signal(SharedString::from("3 entries"));
            let draft = cx.signal(TextInputState::new(""));
            let editor = TextInput::new(draft)
                .full_width(true)
                .placeholder("Add an observation")
                .auto_focus(true)
                .on_submit(move |_, cx| add(cx, draft, notes, status));
            provide_widget_theme(
                theme,
                div()
                    .w_full()
                    .h_full()
                    .flex_col()
                    .items_stretch()
                    .p(px(16.))
                    .gap(px(16.))
                    .bg(rgb(0x10191e))
                    .text_color(rgb(0xe3eeea))
                    .child(
                        div()
                            .flex_row()
                            .items_center()
                            .gap(px(16.))
                            .child(image(sky.clone()).w(px(112.)).h(px(64.)))
                            .child(
                                div()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .items_stretch()
                                    .gap(px(8.))
                                    .child(text("Field notes").text_size(px(24.)).font_weight(700))
                                    .child(
                                        text("North ridge  /  Base camp")
                                            .italic()
                                            .text_color(rgb(0x9acdbf)),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w(px(0.)).items_stretch().child(editor))
                            .child(
                                Button::new("Save")
                                    .primary()
                                    .on_press(move |cx| add(cx, draft, notes, status)),
                            ),
                    )
                    .child(
                        uniform_list(notes, px(32.), |line| {
                            div()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .child(text("•").text_color(rgb(0x91d6b9)))
                                .child(text(line).selectable(true).selection_color(rgb(0x29586a)))
                        })
                        .flex_1()
                        .min_h(px(0.)),
                    )
                    .child(text(status).text_color(rgb(0x9acdbf))),
            )
        })
    }

    pub fn main() -> Result<()> {
        let args = Command::new("field_notes")
            .arg(
                Arg::new("tui")
                    .long("tui")
                    .action(ArgAction::SetTrue)
                    .help("Use the current terminal"),
            )
            .arg(
                Arg::new("canvas")
                    .long("canvas")
                    .requires("tui")
                    .action(ArgAction::SetTrue)
                    .help("Render the entire interface as graphics when supported"),
            )
            .arg(
                Arg::new("graphics")
                    .long("graphics")
                    .requires("tui")
                    .value_parser(["kitty", "none"])
                    .help("Override automatic terminal graphics detection"),
            )
            .get_matches();
        let view = notebook(ImageAsset::from_bytes(include_bytes!("moonbound/sky.png"))?);
        if args.get_flag("tui") {
            let mut tui = Tui::default();
            if args.get_flag("canvas") {
                tui = tui.canvas_mode();
            }
            match args.get_one::<String>("graphics").map(String::as_str) {
                Some("kitty") => tui.graphics(GraphicsProtocol::Kitty),
                Some("none") => tui.graphics(GraphicsProtocol::None),
                _ => tui,
            }
            .run(Ui::new(), view)
        } else {
            run_window(
                WindowOptions::new("Field notes").size(px(640.), px(480.)),
                Ui::new(),
                view,
            )
        }
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> anyhow::Result<()> {
    desktop::main()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {}
