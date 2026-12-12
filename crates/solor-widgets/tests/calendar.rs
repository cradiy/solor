//! Integration tests for [`Calendar`], [`CalendarState`], and [`DatePicker`].
use std::{cell::Cell, rc::Rc};

use anyhow::Result;
use solor::{
    Draw, Fill, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::Role,
};
use solor_widgets::{
    Calendar, CalendarDate, CalendarPanelView, CalendarSelection, CalendarSelectionMode,
    CalendarSpec, CalendarState, ControlSize, DatePicker, DatePickerSpec, DatePickerState,
    DateRange, UnstyledTheme, Weekday, WidgetTheme, YearCalendar, YearCalendarSpec, YearMonth,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_down(key: Key) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (_draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)
}

fn find_button_bounds(ui: &Ui, view: ViewId, label: &str) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds))
}

fn grid_is_focused(ui: &Ui, view: ViewId) -> Result<bool> {
    let Some(focused) = ui.focused(view)? else {
        return Ok(false);
    };
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .get(focused)
        .is_some_and(|node| node.role == Role::Group))
}

fn click_button(ui: &mut Ui, view: ViewId, width: f32, height: f32, label: &str) -> Result<()> {
    accept(ui, view, width, height)?;
    let bounds = find_button_bounds(ui, view, label)?
        .unwrap_or_else(|| panic!("expected button with label `{label}`"));
    let cx = bounds.origin.x.get() + bounds.size.width.get() * 0.5;
    let cy = bounds.origin.y.get() + bounds.size.height.get() * 0.5;
    let sample = mouse_sample(1, cx, cy);
    ui.dispatch_pointer(view, Move(sample))?;
    ui.dispatch_pointer(view, Down(sample, Primary))?;
    ui.dispatch_pointer(view, Up(sample, Primary))?;
    accept(ui, view, width, height)?;
    Ok(())
}

fn hover_button(ui: &mut Ui, view: ViewId, width: f32, height: f32, label: &str) -> Result<()> {
    accept(ui, view, width, height)?;
    let bounds = find_button_bounds(ui, view, label)?
        .unwrap_or_else(|| panic!("expected button with label `{label}`"));
    let cx = bounds.origin.x.get() + bounds.size.width.get() * 0.5;
    let cy = bounds.origin.y.get() + bounds.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Move(mouse_sample(1, cx, cy)))?;
    accept(ui, view, width, height)?;
    Ok(())
}

#[test]
fn calendar_and_date_picker_appearance_styles_and_overrides_work_unstyled() -> Result<()> {
    let theme = UnstyledTheme;
    for variant in ["default", "plain", "compact"] {
        let style = theme.calendar_style(CalendarSpec {
            variant: Some(variant),
        });
        assert!(style.width.get() > 0.0);
        if variant == "plain" {
            assert_eq!(style.border_width, px(0.0));
        }
    }

    for variant in ["default", "outlined", "filled", "subtle", "ghost"] {
        for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
            let rest = theme.date_picker_style(
                DatePickerSpec {
                    variant: Some(variant),
                    size,
                },
                DatePickerState::default(),
            );
            let open = theme.date_picker_style(
                DatePickerSpec {
                    variant: Some(variant),
                    size,
                },
                DatePickerState {
                    open: true,
                    ..DatePickerState::default()
                },
            );
            assert!(rest.height.get() > 0.0);
            assert_eq!(open.border_color, theme.palette().primary);
        }
    }

    let mut ui = Ui::new();
    let june_2026 = YearMonth::new(2026, 6).unwrap();
    let cal_state = CalendarState::new(&mut ui.context(), june_2026);
    let picker_state = CalendarState::new(&mut ui.context(), june_2026);
    let custom_bg = rgb(0x112233);
    let view = ui.mount(component(move |_| {
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                Calendar::new(cal_state.clone())
                    .style_with(move |s| {
                        s.bg = Fill::Solid(custom_bg);
                    })
                    .p(px(14.0)),
            )
            .child(
                DatePicker::new(picker_state.clone())
                    .size(ControlSize::Lg)
                    .style_with(move |s, _| {
                        s.bg = Fill::Solid(custom_bg);
                    }),
            )
    }))?;
    accept(&mut ui, view, 480.0, 560.0)?;
    let (draws, _) = ui.record_frame(view)?.into_parts();
    assert!(draws.iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == custom_bg
    )));

    Ok(())
}

#[test]
fn calendar_single_and_range_selection_with_hover_preview_and_footer_actions() -> Result<()> {
    let mut ui = Ui::new();
    let (mode_sig, state, last_sel) = {
        let mut cx = ui.context();
        (
            cx.signal(CalendarSelectionMode::Single),
            CalendarState::new(&mut cx, YearMonth::new(2026, 6).unwrap()),
            cx.signal(CalendarSelection::None),
        )
    };
    let callback_count = Rc::new(Cell::new(0_usize));
    let today = CalendarDate::from_ymd(2026, 6, 15).unwrap();

    let view = ui.mount(component({
        let state = state.clone();
        let callback_count = Rc::clone(&callback_count);
        move |_cx| {
            div().p(px(16.0)).child(
                Calendar::new(state.clone())
                    .selection_mode(mode_sig)
                    .today(today)
                    .show_today_button(true)
                    .show_clear_button(true)
                    .on_change({
                        let callback_count = Rc::clone(&callback_count);
                        move |sel, cx| {
                            callback_count.set(callback_count.get() + 1);
                            cx.set(last_sel, sel)
                        }
                    }),
            )
        }
    }))?;

    // Single selection.
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-10")?;
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Single(CalendarDate::from_ymd(2026, 6, 10).unwrap())
    );
    assert_eq!(callback_count.get(), 1);

    // Switch to range mode, pick end-before-start -> ordered normalization.
    ui.context().set(mode_sig, CalendarSelectionMode::Range)?;
    click_button(&mut ui, view, 420.0, 440.0, "Clear")?;
    assert_eq!(state.selection(&ui.context())?, CalendarSelection::None);

    click_button(&mut ui, view, 420.0, 440.0, "2026-06-20")?;
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Range {
            start: CalendarDate::from_ymd(2026, 6, 20).unwrap(),
            end: None,
        }
    );

    // Hover an earlier date to exercise range preview, then click it.
    hover_button(&mut ui, view, 420.0, 440.0, "2026-06-14")?;
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-14")?;
    assert_eq!(
        state.selection(&ui.context())?.range(),
        Some(DateRange::ordered(
            CalendarDate::from_ymd(2026, 6, 14).unwrap(),
            CalendarDate::from_ymd(2026, 6, 20).unwrap(),
        ))
    );

    // Cross-month range selection: June 28 -> Next -> July 4.
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-28")?;
    click_button(&mut ui, view, 420.0, 440.0, "Next")?;
    assert_eq!(
        state.displayed_month(&ui.context())?,
        YearMonth::new(2026, 7).unwrap()
    );
    click_button(&mut ui, view, 420.0, 440.0, "2026-07-04")?;
    assert_eq!(
        state.selection(&ui.context())?.range(),
        Some(DateRange::ordered(
            CalendarDate::from_ymd(2026, 6, 28).unwrap(),
            CalendarDate::from_ymd(2026, 7, 4).unwrap(),
        ))
    );

    // Clear and test Today footer button in single mode from a different month.
    ui.context().set(mode_sig, CalendarSelectionMode::Single)?;
    click_button(&mut ui, view, 420.0, 440.0, "Clear")?;
    click_button(&mut ui, view, 420.0, 440.0, "Previous")?;
    click_button(&mut ui, view, 420.0, 440.0, "Today")?;
    assert_eq!(
        state.displayed_month(&ui.context())?,
        YearMonth::new(2026, 6).unwrap()
    );
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Single(today)
    );
    assert_eq!(
        *ui.context().read(last_sel)?,
        CalendarSelection::Single(today)
    );

    Ok(())
}

#[test]
fn calendar_subview_drilldown_months_and_years() -> Result<()> {
    let mut ui = Ui::new();
    let state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());

    let view = ui.mount(component({
        let state = state.clone();
        move |_cx| div().p(px(16.0)).child(Calendar::new(state.clone()))
    }))?;

    // Open Months grid and pick Mar -> switches to 2026-03 Days view.
    click_button(&mut ui, view, 420.0, 440.0, "Choose month")?;
    assert_eq!(state.panel_view(&ui.context())?, CalendarPanelView::Months);
    click_button(&mut ui, view, 420.0, 440.0, "Mar")?;
    assert_eq!(state.panel_view(&ui.context())?, CalendarPanelView::Days);
    assert_eq!(
        state.displayed_month(&ui.context())?,
        YearMonth::new(2026, 3).unwrap()
    );

    // Open Years grid (2016..=2031), step backward 16 years -> 2000..=2015, then forward twice -> 2032..=2047.
    click_button(&mut ui, view, 420.0, 440.0, "Choose year")?;
    assert_eq!(state.panel_view(&ui.context())?, CalendarPanelView::Years);
    assert!(find_button_bounds(&ui, view, "2016")?.is_some());
    assert!(find_button_bounds(&ui, view, "2026")?.is_some());
    assert!(find_button_bounds(&ui, view, "2031")?.is_some());

    click_button(&mut ui, view, 420.0, 440.0, "Previous")?;
    assert!(find_button_bounds(&ui, view, "2008")?.is_some());

    click_button(&mut ui, view, 420.0, 440.0, "Next")?;
    click_button(&mut ui, view, 420.0, 440.0, "Next")?;
    assert!(find_button_bounds(&ui, view, "2035")?.is_some());

    // Select 2035 -> returns to Months view; then select Sep -> returns to Days view in 2035-09.
    click_button(&mut ui, view, 420.0, 440.0, "2035")?;
    assert_eq!(state.panel_view(&ui.context())?, CalendarPanelView::Months);
    click_button(&mut ui, view, 420.0, 440.0, "Sep")?;
    assert_eq!(state.panel_view(&ui.context())?, CalendarPanelView::Days);
    assert_eq!(
        state.displayed_month(&ui.context())?,
        YearMonth::new(2035, 9).unwrap()
    );

    Ok(())
}

#[test]
fn calendar_bounds_and_predicate_disable_pointer_and_keyboard_activation() -> Result<()> {
    let mut ui = Ui::new();
    let state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let today = CalendarDate::from_ymd(2026, 6, 15).unwrap();

    let view = ui.mount(component({
        let state = state.clone();
        move |_cx| {
            div().p(px(16.0)).child(
                Calendar::new(state.clone())
                    .today(today)
                    .min_date(CalendarDate::from_ymd(2026, 6, 5).unwrap())
                    .max_date(CalendarDate::from_ymd(2026, 6, 20).unwrap())
                    .date_enabled(|d| d.weekday() != Weekday::Wed),
            )
        }
    }))?;

    // Disabled by min_date, max_date, and predicate (2026-06-10 is Wednesday).
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-03")?;
    assert_eq!(state.selection(&ui.context())?, CalendarSelection::None);
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-25")?;
    assert_eq!(state.selection(&ui.context())?, CalendarSelection::None);
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-10")?;
    assert_eq!(state.selection(&ui.context())?, CalendarSelection::None);

    // Focus the calendar grid via Tab, move to 2026-06-10, and attempt keyboard Enter.
    state.set_focused_date(
        &mut ui.context(),
        CalendarDate::from_ymd(2026, 6, 11).unwrap(),
    )?;
    accept(&mut ui, view, 420.0, 440.0)?;
    for _ in 0..8 {
        ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Tab)))?;
        accept(&mut ui, view, 420.0, 440.0)?;
        if grid_is_focused(&ui, view)? {
            break;
        }
    }
    assert!(grid_is_focused(&ui, view)?);

    // Move left from June 11 (Thu) to June 10 (Wed, disabled by predicate) and press Enter.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowLeft)))?;
    accept(&mut ui, view, 420.0, 440.0)?;
    assert_eq!(
        state.focused_date(&ui.context())?,
        CalendarDate::from_ymd(2026, 6, 10).unwrap()
    );
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    accept(&mut ui, view, 420.0, 440.0)?;
    assert_eq!(state.selection(&ui.context())?, CalendarSelection::None);

    // Move right back to enabled June 11 and press Enter.
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight)))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter)))?;
    accept(&mut ui, view, 420.0, 440.0)?;
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Single(CalendarDate::from_ymd(2026, 6, 11).unwrap())
    );

    Ok(())
}

#[test]
fn calendar_keyboard_navigation_and_subview_escape() -> Result<()> {
    let mut ui = Ui::new();
    let start_focus = CalendarDate::from_ymd(2026, 6, 15).unwrap();
    let state = CalendarState::for_date(&mut ui.context(), start_focus);

    let view = ui.mount(component({
        let state = state.clone();
        move |_cx| {
            div()
                .p(px(16.0))
                .child(Calendar::new(state.clone()).today(start_focus))
        }
    }))?;

    accept(&mut ui, view, 420.0, 440.0)?;
    for _ in 0..8 {
        ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Tab)))?;
        accept(&mut ui, view, 420.0, 440.0)?;
        if grid_is_focused(&ui, view)? {
            break;
        }
    }
    assert!(
        grid_is_focused(&ui, view)?,
        "calendar grid should be keyboard focusable via Tab"
    );

    // ArrowRight (+1d): 2026-06-16 (Tue)
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight)))?;
    // ArrowDown (+7d): 2026-06-23 (Tue)
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?;
    // Home (start of week, Monday-first): 2026-06-22
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Home)))?;
    accept(&mut ui, view, 420.0, 440.0)?;
    assert_eq!(
        state.focused_date(&ui.context())?,
        CalendarDate::from_ymd(2026, 6, 22).unwrap()
    );

    // End (end of week, Sunday): 2026-06-28
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::End)))?;
    // PageDown (+1 month): 2026-07-28
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::PageDown)))?;
    accept(&mut ui, view, 420.0, 440.0)?;
    assert_eq!(
        state.focused_date(&ui.context())?,
        CalendarDate::from_ymd(2026, 7, 28).unwrap()
    );
    assert_eq!(
        state.displayed_month(&ui.context())?,
        YearMonth::new(2026, 7).unwrap()
    );

    // Space activates focused date.
    ui.dispatch_key(view, &key_down(Key::Character(' ')))?;
    accept(&mut ui, view, 420.0, 440.0)?;
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Single(CalendarDate::from_ymd(2026, 7, 28).unwrap())
    );

    // Escape closes sub-view back to Days while grid holds focus.
    state.set_panel_view(&mut ui.context(), CalendarPanelView::Months)?;
    accept(&mut ui, view, 420.0, 440.0)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
    accept(&mut ui, view, 420.0, 440.0)?;
    assert_eq!(state.panel_view(&ui.context())?, CalendarPanelView::Days);

    let focus_ring_borders = |ui: &mut Ui| -> Result<usize> {
        let (draws, _) = ui.record_frame(view)?.into_parts();
        Ok(draws
            .into_iter()
            .filter(|d| matches!(d, Draw::Border { paint, .. } if (paint.widths.top.get() - 2.0).abs() < 0.01))
            .count())
    };
    assert_eq!(focus_ring_borders(&mut ui)?, 1);

    // Clicking a day cell via mouse selects the date and clears the keyboard focus ring.
    click_button(&mut ui, view, 420.0, 440.0, "2026-07-18")?;
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Single(CalendarDate::from_ymd(2026, 7, 18).unwrap())
    );
    assert_eq!(focus_ring_borders(&mut ui)?, 0);

    Ok(())
}

#[test]
fn date_picker_popover_selection_clear_disabled_and_escape() -> Result<()> {
    let mut ui = Ui::new();
    let june_2026 = YearMonth::new(2026, 6).unwrap();
    let (single_state, single_open, range_state, range_open, disabled_state, disabled_open) = {
        let mut cx = ui.context();
        (
            CalendarState::new(&mut cx, june_2026),
            cx.signal(false),
            CalendarState::new(&mut cx, june_2026),
            cx.signal(false),
            CalendarState::new(&mut cx, june_2026),
            cx.signal(false),
        )
    };

    let view = ui.mount(component({
        let single_state = single_state.clone();
        let range_state = range_state.clone();
        let disabled_state = disabled_state.clone();
        move |_cx| {
            div()
                .w(px(720.0))
                .h(px(640.0))
                .p(px(24.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .bg(rgb(0xf8fafc))
                .child(
                    DatePicker::new(single_state.clone())
                        .open(single_open)
                        .placeholder("Pick single date")
                        .clearable(true)
                        .close_on_select(true),
                )
                .child(
                    DatePicker::new(range_state.clone())
                        .selection_mode(CalendarSelectionMode::Range)
                        .open(range_open)
                        .placeholder("Pick range")
                        .close_on_select(true),
                )
                .child(
                    DatePicker::new(disabled_state.clone())
                        .open(disabled_open)
                        .placeholder("Disabled picker")
                        .disabled(true),
                )
        }
    }))?;

    // Disabled picker does not open.
    click_button(&mut ui, view, 720.0, 640.0, "Disabled picker")?;
    assert!(!*ui.context().read(disabled_open)?);

    // Open single picker -> pick 2026-06-12 -> closes popover and formats trigger text.
    click_button(&mut ui, view, 720.0, 640.0, "Pick single date")?;
    assert!(*ui.context().read(single_open)?);
    click_button(&mut ui, view, 720.0, 640.0, "2026-06-12")?;
    assert_eq!(
        single_state.selection(&ui.context())?,
        CalendarSelection::Single(CalendarDate::from_ymd(2026, 6, 12).unwrap())
    );
    assert!(!*ui.context().read(single_open)?);
    assert!(find_button_bounds(&ui, view, "2026-06-12")?.is_some());

    // Inline Clear button clears selection without reopening popover.
    click_button(&mut ui, view, 720.0, 640.0, "Clear date")?;
    assert_eq!(
        single_state.selection(&ui.context())?,
        CalendarSelection::None
    );
    assert!(!*ui.context().read(single_open)?);

    // Range picker stays open on first endpoint, closes once end completes.
    click_button(&mut ui, view, 720.0, 640.0, "Pick range")?;
    assert!(*ui.context().read(range_open)?);
    click_button(&mut ui, view, 720.0, 640.0, "2026-06-05")?;
    assert!(*ui.context().read(range_open)?);
    click_button(&mut ui, view, 720.0, 640.0, "2026-06-18")?;
    assert!(!*ui.context().read(range_open)?);
    assert_eq!(
        range_state.selection(&ui.context())?.range(),
        Some(DateRange::ordered(
            CalendarDate::from_ymd(2026, 6, 5).unwrap(),
            CalendarDate::from_ymd(2026, 6, 18).unwrap(),
        ))
    );

    // Reopen single picker and close with Escape.
    click_button(&mut ui, view, 720.0, 640.0, "Pick single date")?;
    assert!(*ui.context().read(single_open)?);
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
    accept(&mut ui, view, 720.0, 640.0)?;
    assert!(!*ui.context().read(single_open)?);

    Ok(())
}

#[test]
fn year_calendar_appearance_styles_and_overrides_work_unstyled() -> Result<()> {
    let theme = UnstyledTheme;
    for variant in ["default", "plain", "compact"] {
        let style = theme.year_calendar_style(YearCalendarSpec {
            variant: Some(variant),
        });
        assert!(style.cell_height.get() > 0.0);
        if variant == "plain" {
            assert_eq!(style.border_width, px(0.0));
        }
    }

    let mut ui = Ui::new();
    let year_state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let custom_card = rgb(0x223344);
    let view = ui.mount(component(move |_| {
        div().w(px(1100.0)).h(px(1050.0)).child(
            YearCalendar::new(year_state.clone())
                .columns(3)
                .style_with(move |s| {
                    s.card_bg = Fill::Solid(custom_card);
                }),
        )
    }))?;
    accept(&mut ui, view, 1100.0, 1050.0)?;
    let (draws, _) = ui.record_frame(view)?.into_parts();
    assert!(draws.iter().any(|d| matches!(
        d,
        Draw::Fill { fill: Fill::Solid(c), .. } if *c == custom_card
    )));

    Ok(())
}

#[test]
fn year_calendar_displays_12_months_switches_years_and_supports_full_year_range_selection()
-> Result<()> {
    let mut ui = Ui::new();
    let state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let clicked_month = ui.context().signal(None::<YearMonth>);
    let today = CalendarDate::from_ymd(2026, 6, 15).unwrap();

    let view = ui.mount(component({
        let state = state.clone();
        move |_cx| {
            div().w(px(1100.0)).h(px(1050.0)).p(px(16.0)).child(
                YearCalendar::new(state.clone())
                    .columns(3)
                    .selection_mode(CalendarSelectionMode::Range)
                    .today(today)
                    .day_dot(|d| (d.day() == 15).then_some(rgb(0x2563eb)))
                    .on_month_click(move |ym, cx| cx.set(clicked_month, Some(ym))),
            )
        }
    }))?;

    accept(&mut ui, view, 1100.0, 1050.0)?;
    for month_name in [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ] {
        assert!(
            find_button_bounds(&ui, view, month_name)?.is_some(),
            "expected month header button `{month_name}`"
        );
    }

    // Clicking a month title updates displayed_month and invokes on_month_click.
    click_button(&mut ui, view, 1100.0, 1050.0, "March")?;
    assert_eq!(
        *ui.context().read(clicked_month)?,
        Some(YearMonth::new(2026, 3).unwrap())
    );
    assert_eq!(
        state.displayed_month(&ui.context())?,
        YearMonth::new(2026, 3).unwrap()
    );

    // Select a full-year cross-month range: February 14 -> November 20.
    click_button(&mut ui, view, 1100.0, 1050.0, "2026-02-14")?;
    click_button(&mut ui, view, 1100.0, 1050.0, "2026-11-20")?;
    assert_eq!(
        state.selection(&ui.context())?.range(),
        Some(DateRange::ordered(
            CalendarDate::from_ymd(2026, 2, 14).unwrap(),
            CalendarDate::from_ymd(2026, 11, 20).unwrap(),
        ))
    );

    // Step year forward and backward.
    click_button(&mut ui, view, 1100.0, 1050.0, "Next year")?;
    assert_eq!(state.displayed_month(&ui.context())?.year, 2027);
    assert!(find_button_bounds(&ui, view, "2027-01-15")?.is_some());

    click_button(&mut ui, view, 1100.0, 1050.0, "Previous year")?;
    assert_eq!(state.displayed_month(&ui.context())?.year, 2026);
    assert!(find_button_bounds(&ui, view, "2026-01-15")?.is_some());

    Ok(())
}

fn count_range_tint_fills(draws: &[Draw]) -> usize {
    draws
        .iter()
        .map(|draw| match draw {
            Draw::Fill {
                fill: Fill::Solid(c),
                ..
            } if c.alpha > 0 && c.alpha < 200 && c.blue > c.red => 1,
            Draw::Group { draws, .. } => count_range_tint_fills(draws),
            _ => 0,
        })
        .sum()
}

#[test]
fn calendar_and_year_calendar_range_hover_preview_does_not_flicker_across_cell_gaps() -> Result<()>
{
    let mut ui = Ui::new();
    let state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let today = CalendarDate::from_ymd(2026, 6, 15).unwrap();

    let view = ui.mount(component({
        let state = state.clone();
        move |_cx| {
            div().w(px(1100.0)).h(px(1050.0)).p(px(24.0)).child(
                YearCalendar::new(state.clone())
                    .columns(3)
                    .selection_mode(CalendarSelectionMode::Range)
                    .today(today),
            )
        }
    }))?;

    // Start range at 2026-06-05, then hover 2026-06-15 -> 10 days highlighted (June 6..=15).
    click_button(&mut ui, view, 1100.0, 1050.0, "2026-06-05")?;
    hover_button(&mut ui, view, 1100.0, 1050.0, "2026-06-15")?;

    let b15 = find_button_bounds(&ui, view, "2026-06-15")?.expect("2026-06-15 bounds");
    let b16 = find_button_bounds(&ui, view, "2026-06-16")?.expect("2026-06-16 bounds");

    let (draws_on_15, _) = ui.record_frame(view)?.into_parts();
    let active_tints = count_range_tint_fills(&draws_on_15);
    assert!(
        active_tints >= 9,
        "expected range preview tint fills across June 6..=15, got {active_tints}"
    );

    // Move cursor directly into the 1px gap between 2026-06-15 and 2026-06-16 -> highlight MUST remain latched.
    let gap_x = (b15.origin.x.get() + b15.size.width.get() + b16.origin.x.get()) * 0.5;
    let gap_y = b15.origin.y.get() + b15.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Move(mouse_sample(1, gap_x, gap_y)))?;
    accept(&mut ui, view, 1100.0, 1050.0)?;
    let (draws_in_gap, _) = ui.record_frame(view)?.into_parts();
    assert_eq!(
        count_range_tint_fills(&draws_in_gap),
        active_tints,
        "range preview must not disappear while crossing inter-cell gap"
    );

    // Also move into the gap between May and June cards -> still latched without flashing.
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(1, b15.origin.x.get() - 30.0, gap_y)),
    )?;
    accept(&mut ui, view, 1100.0, 1050.0)?;
    let (draws_between_cards, _) = ui.record_frame(view)?.into_parts();
    assert_eq!(
        count_range_tint_fills(&draws_between_cards),
        active_tints,
        "range preview must remain latched between month cards"
    );

    // Move outside the entire YearCalendar grid -> preview clears cleanly.
    ui.dispatch_pointer(view, Move(mouse_sample(1, 2.0, 2.0)))?;
    accept(&mut ui, view, 1100.0, 1050.0)?;
    let (draws_outside, _) = ui.record_frame(view)?.into_parts();
    assert_eq!(
        count_range_tint_fills(&draws_outside),
        0,
        "leaving YearCalendar grid must clear range preview"
    );

    Ok(())
}

#[test]
fn calendar_and_year_calendar_blur_cancels_incomplete_range_but_preserves_completed_selection()
-> Result<()> {
    // 1. Inline Calendar: internal Next keeps incomplete range; clicking outside cancels it;
    //    completed range survives blur.
    let mut ui = Ui::new();
    let cal_state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let cal_changes = Rc::new(Cell::new(0_usize));
    let last_cal_sel = ui.context().signal(CalendarSelection::None);
    let view = ui.mount(component({
        let cal_state = cal_state.clone();
        let cal_changes = Rc::clone(&cal_changes);
        move |_cx| {
            div().w(px(600.0)).h(px(540.0)).p(px(24.0)).child(
                Calendar::new(cal_state.clone())
                    .selection_mode(CalendarSelectionMode::Range)
                    .on_change({
                        let cal_changes = Rc::clone(&cal_changes);
                        move |sel, cx| {
                            cal_changes.set(cal_changes.get() + 1);
                            cx.set(last_cal_sel, sel)
                        }
                    }),
            )
        }
    }))?;

    // Start range at 2026-06-10, then click "Next" inside Calendar -> keeps incomplete range.
    click_button(&mut ui, view, 600.0, 540.0, "2026-06-10")?;
    click_button(&mut ui, view, 600.0, 540.0, "Next")?;
    assert_eq!(
        cal_state.selection(&ui.context())?,
        CalendarSelection::Range {
            start: CalendarDate::from_ymd(2026, 6, 10).unwrap(),
            end: None,
        }
    );

    // Click outside Calendar onto background -> focus leaves Calendar -> cancels incomplete range.
    let out = mouse_sample(1, 560.0, 500.0);
    ui.dispatch_pointer(view, Move(out))?;
    ui.dispatch_pointer(view, Down(out, Primary))?;
    ui.dispatch_pointer(view, Up(out, Primary))?;
    accept(&mut ui, view, 600.0, 540.0)?;
    assert_eq!(cal_state.selection(&ui.context())?, CalendarSelection::None);
    assert_eq!(*ui.context().read(last_cal_sel)?, CalendarSelection::None);
    assert_eq!(cal_changes.get(), 2);

    // Complete a range in July and click outside -> completed range is preserved.
    click_button(&mut ui, view, 600.0, 540.0, "2026-07-05")?;
    click_button(&mut ui, view, 600.0, 540.0, "2026-07-12")?;
    ui.dispatch_pointer(view, Down(out, Primary))?;
    ui.dispatch_pointer(view, Up(out, Primary))?;
    accept(&mut ui, view, 600.0, 540.0)?;
    assert_eq!(
        cal_state.selection(&ui.context())?.range(),
        Some(DateRange::ordered(
            CalendarDate::from_ymd(2026, 7, 5).unwrap(),
            CalendarDate::from_ymd(2026, 7, 12).unwrap(),
        ))
    );

    // 2. YearCalendar: Next year keeps incomplete range; clicking outside cancels it.
    let mut yui = Ui::new();
    let ystate = CalendarState::new(&mut yui.context(), YearMonth::new(2026, 6).unwrap());
    let yview = yui.mount(component({
        let ystate = ystate.clone();
        move |_cx| {
            div().w(px(1200.0)).h(px(1100.0)).p(px(24.0)).child(
                YearCalendar::new(ystate.clone())
                    .columns(3)
                    .selection_mode(CalendarSelectionMode::Range),
            )
        }
    }))?;

    click_button(&mut yui, yview, 1200.0, 1100.0, "2026-03-10")?;
    click_button(&mut yui, yview, 1200.0, 1100.0, "Next year")?;
    assert_eq!(
        ystate.selection(&yui.context())?,
        CalendarSelection::Range {
            start: CalendarDate::from_ymd(2026, 3, 10).unwrap(),
            end: None,
        }
    );

    let y_out = mouse_sample(1, 2.0, 2.0);
    yui.dispatch_pointer(yview, Move(y_out))?;
    yui.dispatch_pointer(yview, Down(y_out, Primary))?;
    yui.dispatch_pointer(yview, Up(y_out, Primary))?;
    accept(&mut yui, yview, 1200.0, 1100.0)?;
    assert_eq!(ystate.selection(&yui.context())?, CalendarSelection::None);

    // 3. DatePicker (Range): closing popover with Escape while incomplete cancels start selection.
    let mut pui = Ui::new();
    let (pstate, popen) = {
        let mut cx = pui.context();
        (
            CalendarState::new(&mut cx, YearMonth::new(2026, 6).unwrap()),
            cx.signal(false),
        )
    };
    let pview = pui.mount(component({
        let pstate = pstate.clone();
        move |_cx| {
            div().w(px(720.0)).h(px(640.0)).p(px(24.0)).child(
                DatePicker::new(pstate.clone())
                    .selection_mode(CalendarSelectionMode::Range)
                    .open(popen)
                    .placeholder("Pick range"),
            )
        }
    }))?;

    click_button(&mut pui, pview, 720.0, 640.0, "Pick range")?;
    click_button(&mut pui, pview, 720.0, 640.0, "2026-06-05")?;
    assert!(matches!(
        pstate.selection(&pui.context())?,
        CalendarSelection::Range { end: None, .. }
    ));
    pui.dispatch_key(pview, &key_down(Key::Named(NamedKey::Escape)))?;
    accept(&mut pui, pview, 720.0, 640.0)?;
    assert!(!*pui.context().read(popen)?);
    assert_eq!(pstate.selection(&pui.context())?, CalendarSelection::None);

    Ok(())
}

#[test]
fn calendar_accepts_jiff_civil_dates_directly() -> Result<()> {
    let mut ui = Ui::new();
    let j_today = solor_widgets::jiff::civil::date(2026, 6, 15);
    let j_min = solor_widgets::jiff::civil::date(2026, 6, 10);
    let j_max = solor_widgets::jiff::civil::date(2026, 6, 20);
    let state = CalendarState::for_date(&mut ui.context(), j_today);

    let view = ui.mount(component({
        let state = state.clone();
        move |_cx| {
            div().p(px(16.0)).child(
                Calendar::new(state.clone())
                    .today(j_today)
                    .min_date(j_min)
                    .max_date(j_max),
            )
        }
    }))?;

    // Disabled before j_min; enabled inside [j_min, j_max].
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-09")?;
    assert_eq!(state.selection(&ui.context())?, CalendarSelection::None);
    click_button(&mut ui, view, 420.0, 440.0, "2026-06-15")?;
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Single(CalendarDate::from(j_today))
    );

    Ok(())
}

#[test]
fn year_calendar_synthetic_day_nodes_advertise_and_handle_semantic_click() -> Result<()> {
    use solor::semantics::{SemanticAction, SemanticActionKind};

    let mut ui = Ui::new();
    let state = CalendarState::new(&mut ui.context(), YearMonth::new(2026, 6).unwrap());
    let min = CalendarDate::from_ymd(2026, 6, 10).unwrap();
    let target_enabled = CalendarDate::from_ymd(2026, 6, 15).unwrap();
    let changes = Rc::new(Cell::new(0_usize));

    let view = ui.mount(component({
        let state = state.clone();
        let changes = Rc::clone(&changes);
        move |_cx| {
            div().w(px(1100.0)).h(px(1050.0)).p(px(24.0)).child(
                YearCalendar::new(state.clone())
                    .columns(3)
                    .min_date(min)
                    .on_change({
                        let changes = Rc::clone(&changes);
                        move |_sel, _cx| {
                            changes.set(changes.get() + 1);
                            Ok(())
                        }
                    }),
            )
        }
    }))?;

    accept(&mut ui, view, 1100.0, 1050.0)?;
    let tree = ui.semantic_tree(view)?;
    let find_day = |iso: &str| {
        tree.nodes
            .values()
            .find(|node| node.role == Role::Button && node.label.as_deref() == Some(iso))
            .cloned()
            .unwrap_or_else(|| panic!("missing synthetic day node {iso}"))
    };

    let enabled_node = find_day("2026-06-15");
    assert!(!enabled_node.disabled);
    assert!(enabled_node.actions.contains(&SemanticActionKind::Click));

    let disabled_node = find_day("2026-06-05");
    assert!(disabled_node.disabled);
    assert!(!disabled_node.actions.contains(&SemanticActionKind::Click));

    // Semantic click on disabled date is rejected and does not fire on_change.
    assert!(!ui.dispatch_semantic_action(view, disabled_node.id, SemanticAction::Click)?);
    accept(&mut ui, view, 1100.0, 1050.0)?;
    assert_eq!(state.selection(&ui.context())?, CalendarSelection::None);
    assert_eq!(changes.get(), 0);

    // Semantic click on enabled date selects it and fires on_change.
    assert!(ui.dispatch_semantic_action(view, enabled_node.id, SemanticAction::Click)?);
    accept(&mut ui, view, 1100.0, 1050.0)?;
    assert_eq!(
        state.selection(&ui.context())?,
        CalendarSelection::Single(target_enabled)
    );
    assert_eq!(changes.get(), 1);

    Ok(())
}
