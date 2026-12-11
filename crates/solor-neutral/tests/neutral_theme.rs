//! Integration tests for [`NeutralTheme`] across flagship widgets, light/dark modes, and
//! custom palettes.
use anyhow::Result;
use solor::{Draw, Fill, Styled, Ui, component, div, layout::Size, px, rgb, text::TextInputState};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Button, Card, Checkbox, ListItem, SearchBar, Switch, TextArea, TextInput, ThemeMode,
    WidgetTheme, WidgetThemeRuntime, provide_widget_theme,
};

#[test]
fn neutral_theme_light_dark_and_custom_palette_drive_flagship_widgets() -> Result<()> {
    let light = NeutralTheme::light();
    let dark = NeutralTheme::dark();
    assert_eq!(light.name(), "neutral");
    assert_eq!(light.mode(), ThemeMode::Light);
    assert_eq!(dark.mode(), ThemeMode::Dark);
    assert_ne!(light.palette().canvas, dark.palette().canvas);
    assert_ne!(light.palette().primary, dark.palette().primary);

    let teal_primary = rgb(0x0d9488);
    let custom = NeutralTheme::light().with_palette(|p| {
        p.primary = teal_primary;
    });

    let light_primary = light.palette().primary;
    let dark_primary = dark.palette().primary;

    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let checked = ui.context().signal(true);
    let switched = ui.context().signal(true);
    let input_state = ui.context().signal(TextInputState::new("Neutral"));
    let area_state = ui.context().signal(TextInputState::new("Multiline"));
    let search_state = ui.context().signal(TextInputState::new(""));

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(400.0))
                .p(px(12.0))
                .flex_col()
                .gap(px(8.0))
                .child(Button::new("Primary").primary())
                .child(Card::new().title("Summary").subtitle("Clean neutral card"))
                .child(ListItem::new("General").selected(true))
                .child(Checkbox::new(checked).label("Auto update"))
                .child(Switch::new(switched).label("Enabled"))
                .child(TextInput::new(input_state).label("Name"))
                .child(TextArea::new(area_state).rows(2))
                .child(SearchBar::new(search_state)),
        )
    }))?;
    let viewport = Size {
        width: px(420.0),
        height: px(600.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        ui.record_frame(view)
    };

    let f_light = present(&mut ui)?;
    assert!(f_light.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == light_primary
    )));

    runtime.set(&mut ui.context(), dark)?;
    let f_dark = present(&mut ui)?;
    assert!(f_dark.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == dark_primary
    )));

    runtime.set(&mut ui.context(), custom)?;
    let f_custom = present(&mut ui)?;
    assert!(f_custom.draws().iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == teal_primary
    )));

    Ok(())
}
