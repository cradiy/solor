//! Integration tests for [`NeutralTheme`] across flagship widgets, light/dark modes, and
//! custom palettes.
use anyhow::Result;
use solor::{
    Draw, Fill, SharedString, Styled, Ui, component, div, layout::Size, px, rgb,
    text::TextInputState,
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Accordion, AccordionItem, Alert, AlphaSlider, AppBar, Avatar, AvatarGroup, Badge, BottomSheet,
    Breadcrumb, BreadcrumbItem, Button, ButtonGroup, ButtonGroupItem, Calendar, CalendarState,
    Card, Checkbox, ColorPicker, ColorPickerState, ColorPickerTrigger, Combobox, ComboboxOption,
    CommandItem, CommandPalette, DatePicker, Dialog, Disclosure, Divider, DropdownMenu, EmptyState,
    FloatingToolbar, ListItem, MenuItem, NavigationBar, NavigationBarItem, NavigationRail,
    NavigationRailItem, NumberInput, Pagination, Progress, ProgressShape, RadioGroup, RadioOption,
    ReorderState, ReorderableList, ScrollArea, SearchBar, Segment, Segmented, Select, SelectOption,
    Skeleton, Slider, SplitButton, SplitPane, Switch, Tab, TabItem, TabStrip, Table, TableColumn,
    TableRow, Tabs, Tag, TagsInput, TagsInputState, TextArea, TextInput, ThemeMode, TitleBar,
    TitleBarPlatform, TitleBarWindowControls, Toast, ToastHandle, ToastHost, ToolbarItem, TreeNode,
    TreeView, WidgetTheme, WidgetThemeRuntime, YearCalendar, YearMonth, ZoomState, ZoomView,
    provide_widget_theme,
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

#[test]
fn neutral_theme_renders_all_m3a_controls_and_switches_live() -> Result<()> {
    let mut ui = Ui::new();
    let light = NeutralTheme::light();
    let dark = NeutralTheme::dark();
    let light_primary = light.palette().primary;
    let dark_primary = dark.palette().primary;

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;

    let radio_val = ui.context().signal(SharedString::from("a"));
    let slider_val = ui.context().signal(50.0_f64);
    let tab_val = ui.context().signal(SharedString::from("t1"));
    let seg_val = ui.context().signal(SharedString::from("day"));
    let group_val = ui.context().signal(SharedString::from("g1"));
    let nav_val = ui.context().signal(SharedString::from("home"));
    let rail_val = ui.context().signal(SharedString::from("inbox"));
    let tool_val = ui.context().signal(SharedString::from("draw"));

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(480.0))
                .p(px(12.0))
                .flex_col()
                .gap(px(8.0))
                .child(AppBar::new("Workspace"))
                .child(Divider::new().label("Controls"))
                .child(Alert::info("Synced").description("All checks green."))
                .child(Tag::new("Neutral").selectable(true).default_selected(true))
                .child(Badge::count(12usize))
                .child(RadioGroup::new(
                    [
                        RadioOption::new("a", "Alpha"),
                        RadioOption::new("b", "Beta"),
                    ],
                    radio_val,
                ))
                .child(Slider::new(slider_val))
                .child(Progress::new(0.65_f32).shape(ProgressShape::Bar))
                .child(Tabs::new(
                    [Tab::new("t1", "One"), Tab::new("t2", "Two")],
                    tab_val,
                ))
                .child(Segmented::new(
                    [Segment::new("day", "Day"), Segment::new("week", "Week")],
                    seg_val,
                ))
                .child(ButtonGroup::new(
                    group_val,
                    [
                        ButtonGroupItem::new(SharedString::from("g1"), "1x"),
                        ButtonGroupItem::new(SharedString::from("g2"), "2x"),
                    ],
                ))
                .child(SplitButton::new("Publish"))
                .child(NavigationBar::new(
                    nav_val,
                    [
                        NavigationBarItem::new(SharedString::from("home"), "Home"),
                        NavigationBarItem::new(SharedString::from("explore"), "Explore"),
                    ],
                ))
                .child(NavigationRail::new(
                    rail_val,
                    [
                        NavigationRailItem::new(SharedString::from("inbox"), "Inbox"),
                        NavigationRailItem::new(SharedString::from("sent"), "Sent"),
                    ],
                ))
                .child(FloatingToolbar::new(
                    tool_val,
                    [
                        ToolbarItem::new(SharedString::from("draw"), "Draw"),
                        ToolbarItem::new(SharedString::from("crop"), "Crop"),
                    ],
                )),
        )
    }))?;

    let viewport = Size {
        width: px(500.0),
        height: px(900.0),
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

    Ok(())
}

#[test]
fn neutral_theme_renders_m3b_overlays_and_switches_live() -> Result<()> {
    let mut ui = Ui::new();
    let light = NeutralTheme::light();
    let dark = NeutralTheme::dark();
    let light_raised = light.palette().surface_raised;
    let dark_raised = dark.palette().surface_raised;
    assert_ne!(light_raised, dark_raised);

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let dlg_open = ui.context().signal(true);
    let sheet_open = ui.context().signal(false);
    let sel_val = ui.context().signal(Some(SharedString::from("a")));
    let toast_handle = ToastHandle::new(&mut ui.context());
    toast_handle.show(Toast::new("Neutral toast"), &mut ui.context())?;

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(640.0))
                .h(px(480.0))
                .child(Select::new(
                    sel_val,
                    vec![
                        SelectOption::new("a", "Alpha"),
                        SelectOption::new("b", "Beta"),
                    ],
                ))
                .child(DropdownMenu::new(
                    "File",
                    vec![MenuItem::action("Open", |_| Ok(()))],
                ))
                .child(Dialog::new(dlg_open).title("Neutral Dialog"))
                .child(BottomSheet::new(sheet_open).title("Neutral Sheet"))
                .child(ToastHost::new(toast_handle.clone()).animated(false)),
        )
    }))?;
    let viewport = Size {
        width: px(640.0),
        height: px(480.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        ui.record_frame(view)
    };
    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => *c == target,
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }

    let f_light = present(&mut ui)?;
    assert!(has_fill(f_light.draws(), light_raised));

    runtime.set(&mut ui.context(), dark)?;
    let f_dark = present(&mut ui)?;
    assert!(has_fill(f_dark.draws(), dark_raised));
    Ok(())
}

#[test]
fn neutral_theme_renders_m3c_calendar_widgets_and_switches_live() -> Result<()> {
    let mut ui = Ui::new();
    let light = NeutralTheme::light();
    let dark = NeutralTheme::dark();
    let light_surface = light.palette().surface;
    let dark_surface = dark.palette().surface;
    assert_ne!(light_surface, dark_surface);

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let cal_state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let picker_state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let year_state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let picker_open = ui.context().signal(true);

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(1100.0))
                .p(px(16.0))
                .flex_col()
                .gap(px(12.0))
                .child(Calendar::new(cal_state.clone()))
                .child(DatePicker::new(picker_state.clone()).open(picker_open))
                .child(YearCalendar::new(year_state.clone()).columns(3)),
        )
    }))?;
    let viewport = Size {
        width: px(1100.0),
        height: px(1200.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        ui.record_frame(view)
    };
    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => *c == target,
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }

    let f_light = present(&mut ui)?;
    assert!(has_fill(f_light.draws(), light_surface));

    runtime.set(&mut ui.context(), dark)?;
    let f_dark = present(&mut ui)?;
    assert!(has_fill(f_dark.draws(), dark_surface));
    Ok(())
}

#[test]
fn neutral_theme_renders_m3d_structural_widgets_and_switches_live() -> Result<()> {
    let mut ui = Ui::new();
    let light = NeutralTheme::light();
    let dark = NeutralTheme::dark();
    let light_primary = light.palette().primary;
    let dark_primary = dark.palette().primary;
    let light_surface = light.palette().surface;
    let dark_surface = dark.palette().surface;
    assert_ne!(light_surface, dark_surface);

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;
    let zoom_state = ZoomState::new(
        &mut ui.context(),
        Size {
            width: px(400.0),
            height: px(240.0),
        },
    )?;

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(880.0))
                .p(px(16.0))
                .flex_col()
                .gap(px(12.0))
                .child(
                    TitleBar::new()
                        .platform(TitleBarPlatform::Linux)
                        .window_controls(TitleBarWindowControls::Always)
                        .title("Workspace"),
                )
                .child(Breadcrumb::new([
                    BreadcrumbItem::new("home", "Home"),
                    BreadcrumbItem::new("docs", "Docs"),
                    BreadcrumbItem::new("api", "API").current(true),
                ]))
                .child(
                    AvatarGroup::new([
                        Avatar::from_name("Ada Lovelace").variant("primary"),
                        Avatar::from_name("Grace Hopper"),
                        Avatar::from_name("Alan Turing"),
                    ])
                    .max_visible(2),
                )
                .child(Skeleton::text(2))
                .child(
                    EmptyState::new("No items")
                        .description("Create one to begin.")
                        .variant("card"),
                )
                .child(
                    Disclosure::new("Details", div().child("Expanded body"))
                        .variant("card")
                        .default_open(true),
                )
                .child(
                    Accordion::new([
                        AccordionItem::new("a", "Section A", div().child("Body A")),
                        AccordionItem::new("b", "Section B", div().child("Body B")),
                    ])
                    .variant("bordered")
                    .default_expanded(["a"]),
                )
                .child(Pagination::new(10).default_page(3).show_edges(true))
                .child(
                    ScrollArea::new(div().h(px(200.0)).child("Scrollable"))
                        .h(px(72.0))
                        .w(px(300.0)),
                )
                .child(
                    div().w(px(360.0)).h(px(72.0)).child(
                        SplitPane::horizontal(div().child("Left"), div().child("Right"))
                            .variant("grip"),
                    ),
                )
                .child(
                    div()
                        .w(px(240.0))
                        .h(px(120.0))
                        .child(ZoomView::new(zoom_state.clone(), div().w_full().h_full())),
                ),
        )
    }))?;

    let viewport = Size {
        width: px(880.0),
        height: px(1200.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        ui.flush()?;
        ui.layout(view, viewport)?;
        ui.record_frame(view)
    };
    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => *c == target,
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }

    let f_light = present(&mut ui)?;
    assert!(has_fill(f_light.draws(), light_surface));
    assert!(has_fill(f_light.draws(), light_primary));

    runtime.set(&mut ui.context(), dark)?;
    let f_dark = present(&mut ui)?;
    assert!(has_fill(f_dark.draws(), dark_surface));
    assert!(has_fill(f_dark.draws(), dark_primary));
    Ok(())
}

#[test]
fn neutral_theme_renders_m3e_data_widgets_and_switches_live() -> Result<()> {
    let mut ui = Ui::new();
    let light = NeutralTheme::light();
    let dark = NeutralTheme::dark();
    let light_surface = light.palette().surface;
    let dark_surface = dark.palette().surface;
    let light_primary_subtle = light.palette().primary_subtle;
    let dark_primary_subtle = dark.palette().primary_subtle;
    assert_ne!(light_surface, dark_surface);
    assert_ne!(light_primary_subtle, dark_primary_subtle);

    let runtime = WidgetThemeRuntime::new(&mut ui.context(), light);
    runtime.set_reduced_motion(&mut ui.context(), true)?;

    let color_state = ColorPickerState::new(&mut ui.context(), rgb(0x3b82f6));
    let tags_state = TagsInputState::new(&mut ui.context());
    let _ = tags_state.set_tags(&mut ui.context(), ["rust", "gui"])?;
    let reorder_state = ReorderState::new(&mut ui.context());
    let reorder_items = ui.context().signal(vec![
        SharedString::from("Alpha"),
        SharedString::from("Beta"),
    ]);
    let tabs = ui.context().signal(vec![
        TabItem::new("home", "Home"),
        TabItem::new("data", "Data"),
    ]);

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .w(px(960.0))
                .p(px(16.0))
                .flex_col()
                .gap(px(12.0))
                .child(TabStrip::new(tabs))
                .child(
                    NumberInput::new()
                        .default_value(42.0)
                        .prefix("Qty")
                        .suffix("px"),
                )
                .child(Combobox::new(
                    Some("us"),
                    vec![ComboboxOption::new("us", "US West")],
                ))
                .child(CommandPalette::inline(vec![
                    CommandItem::new("open", "Open File"),
                    CommandItem::new("save", "Save All"),
                ]))
                .child(ColorPickerTrigger::from_state(color_state))
                .child(ColorPicker::new(color_state))
                .child(AlphaSlider::new(color_state))
                .child(TagsInput::new(tags_state.clone()))
                .child(
                    ReorderableList::new(reorder_state.clone(), reorder_items, |id, _| {
                        div().h(px(36.0)).px(px(10.0)).child(id.clone())
                    })
                    .h(px(100.0)),
                )
                .child(
                    Table::new(
                        [
                            TableColumn::new("name", "Name").width(px(160.0)),
                            TableColumn::new("status", "Status").width(px(120.0)),
                        ],
                        [
                            TableRow::new("r1", ["API", "Healthy"]),
                            TableRow::new("r2", ["Worker", "Idle"]),
                        ],
                    )
                    .default_selected(["r1"])
                    .checkable(true)
                    .h(px(120.0)),
                )
                .child(
                    TreeView::new(vec![
                        TreeNode::new("src", "src").children([TreeNode::new("main", "main.rs")]),
                    ])
                    .default_expand_all(true)
                    .selected("src")
                    .h(px(120.0)),
                ),
        )
    }))?;

    let viewport = Size {
        width: px(960.0),
        height: px(1600.0),
    };
    let present = |ui: &mut Ui| -> Result<solor::ViewFrame> {
        for _ in 0..2 {
            ui.flush()?;
            ui.layout(view, viewport)?;
        }
        ui.record_frame(view)
    };
    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } => *c == target,
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }

    let f_light = present(&mut ui)?;
    assert!(has_fill(f_light.draws(), light_surface));
    assert!(has_fill(f_light.draws(), light_primary_subtle));

    runtime.set(&mut ui.context(), dark)?;
    let f_dark = present(&mut ui)?;
    assert!(has_fill(f_dark.draws(), dark_surface));
    assert!(has_fill(f_dark.draws(), dark_primary_subtle));
    Ok(())
}
