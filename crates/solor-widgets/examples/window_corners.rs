//! Custom window corners on a transparent desktop surface.
use anyhow::Result;
use solor::{AbsoluteLength, Styled, Ui, component, div, px, rgb, style::Property, text};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, current_platform};
use solor_widgets::{
    Button, TitleBar, WidgetThemeRuntime, provide_widget_theme, window_frame_signals,
};

fn main() -> Result<()> {
    current_platform()?.run(|app| {
        let options = WindowOptions::new("Window corners")
            .without_decorations()
            .transparent()
            .size(px(560.), px(280.))
            .min_size(px(460.), px(230.));
        app.open_window_with(options, Ui::new(), |window| {
            component(move |cx| {
                let theme = WidgetThemeRuntime::new(cx, NeutralTheme::light());
                let (custom, state) = window_frame_signals(cx, &window);
                let radius = cx.signal(24);
                let corners = cx
                    .derived(move |r| {
                        let state = r.read(state)?;
                        let rounded = *r.read(custom)? && !state.maximized && !state.fullscreen;
                        let size = if rounded { *r.read(radius)? } else { 0 };
                        Ok(AbsoluteLength::from(px(size as f32)))
                    })
                    .expect("window corner radius");
                let mut sizes = div().flex().gap(px(8.));
                for size in [0, 8, 16, 24, 32] {
                    sizes = sizes.child(
                        Button::new(format!("{size} px"))
                            .selected(Property::from_signal(radius, move |&n| n == size))
                            .on_press(move |cx| cx.set(radius, size)),
                    );
                }
                let title = TitleBar::new()
                    .window(window.clone())
                    .title("Window corners")
                    .top_resize_edge(true)
                    .h(px(44.));
                let always_on_top = window.is_always_on_top().map(|enabled| {
                    let pinned = cx.signal(enabled);
                    let window = window.clone();
                    Button::new("Always on top")
                        .selected(pinned)
                        .on_press(move |cx| {
                            let enabled = !*cx.read(pinned)?;
                            window.set_always_on_top(enabled)?;
                            cx.set(pinned, enabled)
                        })
                });
                let fullscreen = Button::new(Property::from_signal(state, |s| {
                    if s.fullscreen {
                        "Exit fullscreen"
                    } else {
                        "Fullscreen"
                    }
                }))
                .on_press(move |cx| {
                    window.set_fullscreen(!cx.read(state)?.fullscreen)?;
                    Ok(())
                });
                let root = div()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_col()
                    .rounded_g2(corners)
                    .overflow_hidden()
                    .bg(rgb(0xeaf1fa))
                    .child(title)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(16.))
                            .p(px(28.))
                            .child(text("Corner radius").text_size(px(22.)).font_weight(600))
                            .child(sizes)
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.))
                                    .child(fullscreen)
                                    .children(always_on_top),
                            ),
                    );
                provide_widget_theme(theme, root)
            })
        })?;
        Ok(())
    })
}
