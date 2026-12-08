//! Release benchmark for the 12-month [`YearCalendar`] widget across initial mount,
//! full-year switching, single-date clicks, single/range hover preview, and theme mode flips.
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    Styled, Ui, ViewId, component, div,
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
    CalendarDate, CalendarSelectionMode, CalendarState, ThemeRuntime, ThemeStore, YearCalendar,
    YearMonth, default_theme, provide_theme,
};

const VIEWPORT: Size = Size {
    width: px(1280.0),
    height: px(900.0),
};

fn mouse_sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn count_dom_nodes(ui: &Ui, view: ViewId) -> Result<usize> {
    let root = ui.root(view)?;
    let mut stack = vec![root];
    let mut count = 0_usize;
    while let Some(node) = stack.pop() {
        count += 1;
        stack.extend(ui.children(view, node)?);
    }
    Ok(count)
}

fn accept(ui: &mut Ui, view: ViewId) -> Result<(usize, usize)> {
    ui.flush()?;
    ui.layout(view, VIEWPORT)?;
    let (draws, pointer) = ui.record_frame(view)?.into_parts();
    let draw_count = draws.len();
    ui.accept_pointer_frame(pointer)?;
    Ok((draw_count, count_dom_nodes(ui, view)?))
}

fn step_frame(ui: &mut Ui, view: ViewId) -> Result<Duration> {
    let start = Instant::now();
    ui.flush()?;
    ui.layout(view, VIEWPORT)?;
    let (draws, pointer) = ui.record_frame(view)?.into_parts();
    black_box(draws.len());
    ui.accept_pointer_frame(pointer)?;
    Ok(start.elapsed())
}

fn collect_day_centers(ui: &Ui, view: ViewId) -> Result<Vec<(f32, f32)>> {
    let tree = ui.semantic_tree(view)?;
    let mut coords = Vec::with_capacity(366);
    for node in tree.nodes.values() {
        if node.role == Role::Button
            && let Some(label) = node.label.as_deref()
            && label.len() == 10
            && label.as_bytes()[4] == b'-'
            && let Some(bounds) = node.bounds
        {
            coords.push(center_of(bounds));
        }
    }
    Ok(coords)
}

fn center_of(bounds: SurfaceRect) -> (f32, f32) {
    (
        bounds.origin.x.get() + bounds.size.width.get() * 0.5,
        bounds.origin.y.get() + bounds.size.height.get() * 0.5,
    )
}

fn sample_dot(date: CalendarDate) -> Option<solor::Rgba> {
    match date.day() {
        1 | 15 => Some(rgb(0x2563eb)),
        5 | 20 => Some(rgb(0x16a34a)),
        10 => Some(rgb(0xdc2626)),
        _ => None,
    }
}

fn report(case: &str, count: usize, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let p = |pct: usize| -> f64 {
        let idx = (samples.len() - 1) * pct / 100;
        samples[idx].as_secs_f64() * 1_000.0
    };
    println!(
        "{case:28} {count:4} iters   median {:7.3} ms   p95 {:7.3} ms",
        p(50),
        p(95)
    );
}

fn main() -> Result<()> {
    let mut mount_samples = Vec::with_capacity(12);
    let mut initial_draws = 0;
    let mut initial_nodes = 0;

    for i in 0..12 {
        let mut ui = Ui::new();
        let start = Instant::now();
        let today = CalendarDate::from_ymd(2026, 6, 15).unwrap();
        let state = CalendarState::new(
            &mut ui.context(),
            YearMonth::new(2026 + (i % 3), 6).unwrap(),
        );
        let view = ui.mount(component({
            let state = state.clone();
            move |cx| {
                let store = ThemeStore::new(default_theme(), "light").expect("theme");
                let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
                provide_theme(
                    runtime,
                    div().w(VIEWPORT.width).h(VIEWPORT.height).child(
                        YearCalendar::new(state.clone())
                            .columns(3)
                            .today(today)
                            .day_dot(sample_dot),
                    ),
                )
            }
        }))?;
        let (draws, nodes) = accept(&mut ui, view)?;
        mount_samples.push(start.elapsed());
        initial_draws = draws;
        initial_nodes = nodes;
    }

    println!(
        "YearCalendar (12 months, 3 cols, dot indicators) @ 1280x900: nodes={initial_nodes}, draws={initial_draws}"
    );
    report("cold_mount_first_frame", 12, mount_samples);

    // Warm persistent instance for steady-state interactions.
    let mut ui = Ui::new();
    let today = CalendarDate::from_ymd(2026, 6, 15).unwrap();
    let (state, mode_sig) = {
        let mut cx = ui.context();
        (
            CalendarState::new(&mut cx, YearMonth::new(2026, 6).unwrap()),
            cx.signal(CalendarSelectionMode::Single),
        )
    };
    let runtime_slot = std::rc::Rc::new(std::cell::Cell::new(None::<ThemeRuntime>));
    let view = ui.mount(component({
        let state = state.clone();
        let runtime_slot = std::rc::Rc::clone(&runtime_slot);
        move |cx| {
            let store = ThemeStore::new(default_theme(), "light").expect("theme");
            let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
            runtime_slot.set(Some(runtime));
            provide_theme(
                runtime,
                div().w(VIEWPORT.width).h(VIEWPORT.height).child(
                    YearCalendar::new(state.clone())
                        .columns(3)
                        .selection_mode(mode_sig)
                        .today(today)
                        .day_dot(sample_dot),
                ),
            )
        }
    }))?;
    accept(&mut ui, view)?;
    let day_coords = collect_day_centers(&ui, view)?;
    let runtime = runtime_slot.get().expect("mounted runtime");
    assert!(
        day_coords.len() >= 250,
        "expected visible day cells across 12 months, found {}",
        day_coords.len()
    );

    // 1. Year switch (updates all 12 months' grids and 365+ labels/dots).
    let mut year_samples = Vec::with_capacity(50);
    for i in 0..50_i32 {
        let target = YearMonth::new(2020 + (i % 15), 6).unwrap();
        let t0 = Instant::now();
        state.set_month(&mut ui.context(), target)?;
        let _ = step_frame(&mut ui, view)?;
        year_samples.push(t0.elapsed());
    }
    report("year_switch", 50, year_samples);

    // 2. Single-mode day click.
    let mut click_samples = Vec::with_capacity(50);
    for i in 0..50_usize {
        let (x, y) = day_coords[(i * 7) % day_coords.len()];
        let sample = mouse_sample(x, y);
        let t0 = Instant::now();
        ui.dispatch_pointer(view, Move(sample))?;
        ui.dispatch_pointer(view, Down(sample, Primary))?;
        ui.dispatch_pointer(view, Up(sample, Primary))?;
        let _ = step_frame(&mut ui, view)?;
        click_samples.push(t0.elapsed());
    }
    report("single_day_click", 50, click_samples);

    // 3. Single-mode pointer hover across cells (no range preview active).
    let mut single_hover_samples = Vec::with_capacity(100);
    for i in 0..100_usize {
        let (x, y) = day_coords[(i * 3) % day_coords.len()];
        let t0 = Instant::now();
        ui.dispatch_pointer(view, Move(mouse_sample(x, y)))?;
        let _ = step_frame(&mut ui, view)?;
        single_hover_samples.push(t0.elapsed());
    }
    report("single_pointer_hover", 100, single_hover_samples);

    // 4. Range-mode active hover preview (start chosen, end = None, sweeping across months).
    ui.context().set(mode_sig, CalendarSelectionMode::Range)?;
    state.select_date(
        &mut ui.context(),
        CalendarDate::from_ymd(2026, 3, 10).unwrap(),
        CalendarSelectionMode::Range,
    )?;
    accept(&mut ui, view)?;

    let mut range_hover_samples = Vec::with_capacity(100);
    for i in 0..100_usize {
        let (x, y) = day_coords[(i * 3) % day_coords.len()];
        let t0 = Instant::now();
        ui.dispatch_pointer(view, Move(mouse_sample(x, y)))?;
        let _ = step_frame(&mut ui, view)?;
        range_hover_samples.push(t0.elapsed());
    }
    report("range_active_hover_preview", 100, range_hover_samples);

    // 5. Light <-> Dark theme switch across the full 12-month view.
    let mut theme_samples = Vec::with_capacity(30);
    for i in 0..30_usize {
        let mode = if i % 2 == 0 { "dark" } else { "light" };
        let t0 = Instant::now();
        runtime.set_mode(&mut ui.context(), mode)?;
        let _ = step_frame(&mut ui, view)?;
        theme_samples.push(t0.elapsed());
    }
    report("theme_mode_toggle", 30, theme_samples);

    Ok(())
}
