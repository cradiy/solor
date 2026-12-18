//! Unit and UI integration tests for [`LineChart`], [`AreaChart`], [`BarChart`],
//! [`PieChart`], [`DonutChart`], [`ScatterChart`], [`Sparkline`], coordinate scales,
//! LTTB downsampling, streaming buffers, and horizontal zoom/pan.
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    Draw, Fill, Ink, IntoElement, Rgba, ScrollHandle, SharedString, Styled, Ui, ViewId, color_stop,
    component, div, gradient_bottom_to_top,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px, rgb,
    semantics::{Role, SemanticNodeId},
    text,
};
use solor_widgets::{
    AreaChart, AreaStackMode, AxisScaleKind, BandScale, BarChart, BarLayout, BarOrientation,
    BarSeries, ChartAxisConfig, ChartHit, ChartLegendPosition, ChartPaintArea, ChartPoint,
    ChartReferenceLine, ChartSeries, ChartSeriesVisibility, ChartStream, ChartViewportState,
    CurveMode, DonutChart, LineChart, LinearScale, NumericDomain, NumericScale, PieChart, PieHit,
    PieSlice, PointScale, ScatterChart, ScatterMarkerShape, ScatterPoint, ScatterSeries,
    ScrollArea, Sparkline, SparklineHit, SparklineKind, WidgetThemeRuntime, axis_ticks,
    build_polyline_points, format_tick_value, log_ticks, lttb_downsample, nice_ticks,
    provide_widget_theme, split_finite_runs, visible_slice_indices,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_down(key: Key, shift: bool) -> KeyEvent {
    KeyEvent {
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
        ..KeyEvent::new(key, KeyState::Down)
    }
}

fn submit(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<Vec<Draw>> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(draws)
}

fn has_series_color_stroke(draws: &[Draw], target: Rgba) -> bool {
    draws.iter().any(|d| match d {
        Draw::Polygon {
            fill: Fill::Solid(c),
            ..
        } => *c == target,
        Draw::Polyline {
            ink: Ink::Solid(c), ..
        } => *c == target,
        Draw::Group { draws, .. } => has_series_color_stroke(draws, target),
        _ => false,
    })
}

fn has_solid_color_fill(draws: &[Draw], target: Rgba) -> bool {
    draws.iter().any(|d| match d {
        Draw::Fill {
            fill: Fill::Solid(c),
            ..
        }
        | Draw::Polygon {
            fill: Fill::Solid(c),
            ..
        } => *c == target,
        Draw::Group { draws, .. } => has_solid_color_fill(draws, target),
        _ => false,
    })
}

fn has_gradient_fill(draws: &[Draw]) -> bool {
    draws.iter().any(|d| match d {
        Draw::Fill {
            fill: Fill::Gradient(_),
            ..
        }
        | Draw::Polygon {
            fill: Fill::Gradient(_),
            ..
        } => true,
        Draw::Group { draws, .. } => has_gradient_fill(draws),
        _ => false,
    })
}

fn has_semantic_text(ui: &Ui, view: ViewId, target: &str) -> Result<bool> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .any(|sem| sem.label.as_deref() == Some(target) || sem.value.as_deref() == Some(target)))
}

fn has_draws(draws: &[Draw]) -> bool {
    !draws.is_empty()
}

fn find_region_center(ui: &Ui, view: ViewId, label: &str) -> Result<(f32, f32)> {
    let tree = ui.semantic_tree(view)?;
    let mut stack = vec![tree.root];
    while let Some(id) = stack.pop() {
        let Some(sem) = tree.nodes.get(&id) else {
            continue;
        };
        if sem.role == Role::Region
            && sem.label.as_deref() == Some(label)
            && let SemanticNodeId::Element(target) = id
        {
            let mut walk = vec![(ui.root(view)?, px(0.0), px(0.0))];
            while let Some((cur, ox, oy)) = walk.pop() {
                if let Some(geom) = ui.geometry(view, cur) {
                    let abs_x = ox + geom.origin.x;
                    let abs_y = oy + geom.origin.y;
                    if cur == target {
                        return Ok((
                            abs_x.get() + geom.metrics.size.width.get() * 0.5,
                            abs_y.get() + geom.metrics.size.height.get() * 0.5,
                        ));
                    }
                    let children: Vec<solor::NodeId> = ui.children(view, cur)?.collect();
                    for child in children.into_iter().rev() {
                        walk.push((child, abs_x, abs_y));
                    }
                }
            }
        }
        for &child in sem.children.iter().rev() {
            stack.push(child);
        }
    }
    anyhow::bail!("missing region {label:?}")
}

#[test]
fn scales_and_nice_ticks_handle_negative_zero_and_large_domains() {
    let dom = NumericDomain::from_values([f64::NAN, -12.0, 48.0, f64::INFINITY]).unwrap();
    assert_eq!(
        dom,
        NumericDomain {
            min: -12.0,
            max: 48.0
        }
    );
    assert_eq!(dom.include_zero(), dom);

    let flat = NumericDomain::from_values([25.0, 25.0])
        .unwrap()
        .normalize();
    assert!(flat.span() > 0.0);
    assert!(flat.min <= 25.0 && flat.max >= 25.0);

    let ticks = nice_ticks(-12.0, 48.0, 5);
    assert!(ticks.len() >= 4 && ticks.len() <= 10);
    assert!(ticks.windows(2).all(|w| w[0] < w[1]));
    assert!(ticks[0] <= -12.0 && *ticks.last().unwrap() >= 48.0);

    assert_eq!(format_tick_value(-0.0, 1.0), SharedString::from("0"));
    assert_eq!(
        format_tick_value(25_000.0, 5_000.0),
        SharedString::from("25K")
    );
    assert_eq!(
        format_tick_value(2_500_000.0, 500_000.0),
        SharedString::from("2.5M")
    );
    assert_eq!(format_tick_value(f64::NAN, 1.0), SharedString::from("—"));

    let linear = LinearScale::new(
        NumericDomain {
            min: 0.0,
            max: 100.0,
        },
        200.0,
        0.0,
    );
    assert!((linear.value_to_px(0.0) - 200.0).abs() < 1e-4);
    assert!((linear.value_to_px(50.0) - 100.0).abs() < 1e-4);
    assert!((linear.px_to_value(100.0) - 50.0).abs() < 1e-4);

    let band = BandScale::new(4, 0.0, 400.0);
    assert!(band.band_width() > 0.0);
    assert_eq!(band.index_at_px(band.center(2)), Some(2));

    let point = PointScale::new(5, 0.0, 400.0);
    assert!(point.point_px(0) < point.point_px(4));
    assert_eq!(point.index_at_px(point.point_px(3)), Some(3));
}

#[test]
fn lttb_downsamples_fifty_thousand_points_while_preserving_peaks_and_gaps() {
    let mut pts: Vec<ChartPoint> = (0..50_000)
        .map(|i| {
            let y = if i == 12_345 {
                250.0
            } else if i == 33_333 {
                -180.0
            } else {
                (i as f64 * 0.02).sin() * 10.0
            };
            ChartPoint::new(i as f64, y)
        })
        .collect();
    // Insert a mid-series NaN gap to split into 2 runs.
    pts[25_000] = ChartPoint::gap(25_000.0);

    let runs = split_finite_runs(&pts);
    assert_eq!(runs.len(), 2);

    let sampled = lttb_downsample(&pts, 512);
    assert!(sampled.len() <= 515);
    assert!(sampled.iter().any(|p| !p.y.is_finite()));
    let sampled_runs = split_finite_runs(&sampled);
    assert_eq!(sampled_runs.len(), 2);
    assert_eq!(sampled_runs[0][0], pts[0]);
    assert_eq!(*sampled_runs[1].last().unwrap(), *pts.last().unwrap());

    let max_y = sampled
        .iter()
        .filter(|p| p.is_finite())
        .map(|p| p.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = sampled
        .iter()
        .filter(|p| p.is_finite())
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    assert!(max_y >= 200.0);
    assert!(min_y <= -150.0);

    let smooth = build_polyline_points(
        &[
            Origin {
                x: px(0.0),
                y: px(10.0),
            },
            Origin {
                x: px(10.0),
                y: px(40.0),
            },
            Origin {
                x: px(20.0),
                y: px(15.0),
            },
        ],
        CurveMode::Smooth,
    );
    assert!(smooth.len() > 3);
}

#[test]
fn visible_slice_indices_expands_neighbors_and_falls_back_when_unsorted() {
    let sorted: Vec<ChartPoint> = (0..1_000)
        .map(|i| ChartPoint::new(i as f64, i as f64))
        .collect();
    let range = visible_slice_indices(&sorted, 200.0, 250.0);
    assert_eq!(range, 199..252);

    let unsorted = vec![
        ChartPoint::new(10.0, 1.0),
        ChartPoint::new(2.0, 2.0),
        ChartPoint::new(30.0, 3.0),
    ];
    assert_eq!(visible_slice_indices(&unsorted, 5.0, 15.0), 0..3);
}

#[test]
fn chart_stream_and_viewport_operations() -> Result<()> {
    let mut ui = Ui::new();
    let stream_sig = Rc::new(RefCell::new(None));
    let vp_sig = Rc::new(RefCell::new(None));
    let s_out = Rc::clone(&stream_sig);
    let v_out = Rc::clone(&vp_sig);

    let _view = ui.mount(component(move |cx| {
        let stream = ChartStream::with_points(
            cx,
            4,
            [
                ChartPoint::new(0.0, 10.0),
                ChartPoint::new(1.0, 20.0),
                ChartPoint::new(2.0, 30.0),
            ],
        );
        *s_out.borrow_mut() = Some(stream);
        *v_out.borrow_mut() = Some(ChartViewportState::with_max_zoom(cx, 20.0));
        div()
    }))?;

    let stream = stream_sig.borrow().unwrap();
    let vp = vp_sig.borrow().clone().unwrap();

    let mut cx = ui.context();
    assert_eq!(stream.len(&cx)?, 3);
    stream.extend(
        &mut cx,
        [ChartPoint::new(3.0, 40.0), ChartPoint::new(4.0, 50.0)],
    )?;
    assert_eq!(stream.len(&cx)?, 4);
    assert_eq!(stream.revision(&cx)?, 1);

    let full = NumericDomain {
        min: 0.0,
        max: 100.0,
    };
    let z = vp.zoom_at(&mut cx, 2.0, 0.5, full)?;
    let dom = vp.effective_x_domain(&cx, full)?;
    assert!((dom.span() - 50.0).abs() < 1e-3, "got {z:?}");
    assert!((dom.min - 25.0).abs() < 1e-3);

    vp.pan_by_fraction(&mut cx, 2.0, full)?;
    let panned = vp.effective_x_domain(&cx, full)?;
    assert!((panned.max - 100.0).abs() < 1e-3);

    vp.reset(&mut cx)?;
    assert_eq!(vp.effective_x_domain(&cx, full)?, full);

    stream.clear(&mut cx)?;
    assert!(stream.is_empty(&cx)?);
    Ok(())
}

#[test]
fn line_chart_hover_wheel_zoom_drag_pan_keyboard_and_legend_toggle() -> Result<()> {
    let mut ui = Ui::new();
    let theme =
        WidgetThemeRuntime::new(&mut ui.context(), solor_widgets::appearance::UnstyledTheme);
    let hits: Rc<RefCell<Vec<Option<ChartHit>>>> = Rc::new(RefCell::new(Vec::new()));
    let hits_cb = Rc::clone(&hits);
    let vp_holder: Rc<RefCell<Option<ChartViewportState>>> = Rc::new(RefCell::new(None));
    let vp_out = Rc::clone(&vp_holder);

    let pts_a: Vec<ChartPoint> = (0..100)
        .map(|i| ChartPoint::new(i as f64, (i as f64 * 0.2).sin() * 20.0 + 30.0))
        .collect();
    let pts_b: Vec<ChartPoint> = (0..100).map(|i| ChartPoint::new(i as f64, 15.0)).collect();

    let series_a_color = rgb(0xff3355);
    let series_b_color = rgb(0x2266dd);
    let view = ui.mount(component(move |cx| {
        let vp = ChartViewportState::new(cx);
        *vp_out.borrow_mut() = Some(vp.clone());
        let cb_hits = Rc::clone(&hits_cb);
        provide_widget_theme(
            theme,
            div().w_full().h_full().child(
                LineChart::new([
                    ChartSeries::new("Series A", pts_a.clone())
                        .color(series_a_color)
                        .dashed(px(4.0), px(3.0)),
                    ChartSeries::new("Series B", pts_b.clone()).color(series_b_color),
                ])
                .curve(CurveMode::Smooth)
                .show_dots(true)
                .reference_line(ChartReferenceLine::y(25.0))
                .legend(ChartLegendPosition::Top)
                .viewport(vp)
                .zoomable(true)
                .pannable(true)
                .accessible_label("CPU Telemetry")
                .on_hover(move |hit, _cx| {
                    cb_hits.borrow_mut().push(hit.cloned());
                    Ok(())
                }),
            ),
        )
    }))?;

    let draws_initial = submit(&mut ui, view, 640.0, 320.0)?;
    assert!(has_series_color_stroke(&draws_initial, series_a_color));
    assert!(has_series_color_stroke(&draws_initial, series_b_color));

    // 1. Pointer hover over center of plot
    let (cx_pos, cy_pos) = find_region_center(&ui, view, "CPU Telemetry")?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(mouse_sample(1, cx_pos + 20.0, cy_pos)),
    )?;
    submit(&mut ui, view, 640.0, 320.0)?;
    assert!(
        hits.borrow().iter().any(|h| h.is_some()),
        "expected hover to produce ChartHit"
    );

    // 2. Scroll wheel zoom-in
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_sample(1, cx_pos + 20.0, cy_pos),
            ScrollDelta {
                x: px(0.0),
                y: px(-240.0),
            },
        ),
    )?;
    submit(&mut ui, view, 640.0, 320.0)?;
    let vp = vp_holder.borrow().clone().unwrap();
    let zoom_after_wheel = vp.zoom_level(
        &ui.context(),
        NumericDomain {
            min: 0.0,
            max: 99.0,
        },
    )?;
    assert!(
        zoom_after_wheel > 1.5,
        "expected wheel zoom > 1.5, got {zoom_after_wheel}"
    );

    // 3. Keyboard arrow inspection & '0' reset zoom
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, cx_pos, cy_pos), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, cx_pos, cy_pos), PointerButton::Primary),
    )?;
    submit(&mut ui, view, 640.0, 320.0)?;

    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight), false))?;
    ui.dispatch_key(view, &key_down(Key::Character('0'), false))?;
    submit(&mut ui, view, 640.0, 320.0)?;
    assert!(
        vp.zoom_level(
            &ui.context(),
            NumericDomain {
                min: 0.0,
                max: 99.0,
            }
        )? <= 1.01
    );

    // 4. Click legend pill "Series A" near top-left to hide Series A
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, 36.0, 24.0), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, 36.0, 24.0), PointerButton::Primary),
    )?;
    let draws_hidden = submit(&mut ui, view, 640.0, 320.0)?;
    assert!(!has_series_color_stroke(&draws_hidden, series_a_color));
    assert!(has_series_color_stroke(&draws_hidden, series_b_color));

    Ok(())
}

#[test]
fn area_chart_stacked_renders_and_handles_empty_data() -> Result<()> {
    let mut ui = Ui::new();
    let data_sig = ui.context().signal::<std::sync::Arc<[ChartPoint]>>(
        vec![
            ChartPoint::new(0.0, 12.0),
            ChartPoint::new(1.0, 28.0),
            ChartPoint::new(2.0, 19.0),
        ]
        .into(),
    );

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().child(
            AreaChart::new([
                ChartSeries::new("Base", data_sig),
                ChartSeries::new(
                    "Boost",
                    vec![
                        ChartPoint::new(0.0, 6.0),
                        ChartPoint::new(1.0, 10.0),
                        ChartPoint::new(2.0, 8.0),
                    ],
                ),
            ])
            .stack_mode(AreaStackMode::Stacked)
            .curve(CurveMode::Smooth)
            .empty_label("Nothing plotted"),
        )
    }))?;

    let draws = submit(&mut ui, view, 480.0, 260.0)?;
    assert!(has_draws(&draws));

    // Switch primary series to empty & render safely without panic
    ui.context().set(data_sig, Vec::new().into())?;
    let _draws_empty = submit(&mut ui, view, 480.0, 260.0)?;
    Ok(())
}

#[test]
fn bar_chart_grouped_stacked_horizontal_hover_and_scroll_propagation() -> Result<()> {
    let mut ui = Ui::new();
    let scroll_handle = ScrollHandle::new();
    let hover_count = Rc::new(RefCell::new(0usize));
    let hover_cb = Rc::clone(&hover_count);
    let tracked = scroll_handle.clone();

    let view = ui.mount(component(move |_| {
        let cb = Rc::clone(&hover_cb);
        ScrollArea::new(
            div()
                .w_full()
                .gap(px(16.0))
                .child(
                    BarChart::new(
                        vec!["Mon", "Tue", "Wed", "Thu"],
                        [
                            BarSeries::new("Sales", vec![40.0, 75.0, -15.0, 60.0]),
                            BarSeries::new("Refunds", vec![8.0, 12.0, 5.0, 9.0]),
                        ],
                    )
                    .orientation(BarOrientation::Vertical)
                    .layout(BarLayout::Grouped)
                    .accessible_label("Weekly Bars")
                    .on_hover(move |hit, _cx| {
                        if hit.is_some() {
                            *cb.borrow_mut() += 1;
                        }
                        Ok(())
                    }),
                )
                .child(
                    BarChart::new(
                        vec!["A", "B", "C"],
                        [
                            BarSeries::new("P1", vec![20.0, 35.0, 15.0]),
                            BarSeries::new("P2", vec![10.0, 15.0, 30.0]),
                        ],
                    )
                    .orientation(BarOrientation::Horizontal)
                    .layout(BarLayout::Stacked)
                    .x_axis(ChartAxisConfig::new().tick_count(4)),
                ),
        )
        .scroll_handle(&tracked)
        .w_full()
        .h_full()
    }))?;

    let draws = submit(&mut ui, view, 480.0, 300.0)?;
    assert!(has_draws(&draws));

    let (cx_pos, cy_pos) = find_region_center(&ui, view, "Weekly Bars")?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(1, cx_pos, cy_pos)))?;
    submit(&mut ui, view, 480.0, 300.0)?;
    assert!(*hover_count.borrow() > 0);

    // Non-zoomable BarChart must propagate wheel scroll to enclosing ScrollArea!
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_sample(1, cx_pos, cy_pos),
            ScrollDelta {
                x: px(0.0),
                y: px(120.0),
            },
        ),
    )?;
    submit(&mut ui, view, 480.0, 300.0)?;
    let metrics = scroll_handle
        .metrics()
        .ok_or_else(|| anyhow::anyhow!("missing scroll metrics"))?;
    assert!(
        metrics.offset.y.get() > 0.0,
        "expected enclosing ScrollArea to scroll, got {}",
        metrics.offset.y.get()
    );

    Ok(())
}

fn count_shape_draws(draws: &[Draw]) -> usize {
    draws
        .iter()
        .map(|d| match d {
            Draw::Polygon { .. } | Draw::Fill { .. } => 1,
            Draw::Group { draws, .. } => count_shape_draws(draws),
            _ => 0,
        })
        .sum()
}

fn find_labeled_rect(ui: &Ui, view: ViewId, label: &str) -> Result<(f32, f32, f32, f32)> {
    let tree = ui.semantic_tree(view)?;
    let mut stack = vec![tree.root];
    while let Some(id) = stack.pop() {
        let Some(sem) = tree.nodes.get(&id) else {
            continue;
        };
        if sem.label.as_deref() == Some(label)
            && let SemanticNodeId::Element(target) = id
        {
            let mut walk = vec![(ui.root(view)?, px(0.0), px(0.0))];
            while let Some((cur, ox, oy)) = walk.pop() {
                if let Some(geom) = ui.geometry(view, cur) {
                    let abs_x = ox + geom.origin.x;
                    let abs_y = oy + geom.origin.y;
                    if cur == target {
                        return Ok((
                            abs_x.get(),
                            abs_y.get(),
                            geom.metrics.size.width.get(),
                            geom.metrics.size.height.get(),
                        ));
                    }
                    let children: Vec<solor::NodeId> = ui.children(view, cur)?.collect();
                    for child in children.into_iter().rev() {
                        walk.push((child, abs_x, abs_y));
                    }
                }
            }
        }
        for &child in sem.children.iter().rev() {
            stack.push(child);
        }
    }
    anyhow::bail!("missing labeled node {label:?}")
}

#[test]
fn pie_and_donut_chart_layout_hover_select_keyboard_and_legend_toggle() -> Result<()> {
    let mut ui = Ui::new();
    let theme =
        WidgetThemeRuntime::new(&mut ui.context(), solor_widgets::appearance::UnstyledTheme);
    let alpha_color = rgb(0x2563eb);
    let beta_color = rgb(0x16a34a);
    let hover_hits: Rc<RefCell<Vec<Option<PieHit>>>> = Rc::new(RefCell::new(Vec::new()));
    let select_hits: Rc<RefCell<Vec<PieHit>>> = Rc::new(RefCell::new(Vec::new()));
    let hover_cb = Rc::clone(&hover_hits);
    let select_cb = Rc::clone(&select_hits);

    let view = ui.mount(component(move |_cx| {
        let on_hov = Rc::clone(&hover_cb);
        let on_sel = Rc::clone(&select_cb);
        provide_widget_theme(
            theme,
            div()
                .flex_col()
                .w_full()
                .h_full()
                .p(px(12.0))
                .gap(px(8.0))
                .child(
                    DonutChart::new([
                        PieSlice::new("Alpha", 60.0).color(alpha_color),
                        PieSlice::new("Beta", 40.0).color(beta_color),
                        PieSlice::new("IgnoredZero", 0.0),
                        PieSlice::new("IgnoredNeg", -15.0),
                    ])
                    .center_content(text("100 Total").text_size(px(12.0)))
                    .legend(ChartLegendPosition::Top)
                    .accessible_label("Share Donut")
                    .height(px(240.0))
                    .on_hover(move |hit, _cx| {
                        on_hov.borrow_mut().push(hit.cloned());
                        Ok(())
                    })
                    .on_select(move |hit, _cx| {
                        on_sel.borrow_mut().push(hit.clone());
                        Ok(())
                    }),
                )
                .child(
                    // Single 100% slice donut + completely empty pie chart
                    PieChart::donut([PieSlice::new("Only", 50.0).color(alpha_color)])
                        .height(px(120.0)),
                )
                .child(PieChart::new([PieSlice::new("Empty", 0.0)]).height(px(80.0))),
        )
    }))?;

    let draws = submit(&mut ui, view, 520.0, 520.0)?;
    assert!(has_series_color_stroke(&draws, alpha_color));
    assert!(has_series_color_stroke(&draws, beta_color));

    // Donut plot region (outer 240px box after top padding & legend bar)
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Share Donut")?;
    // First slice starts at -90 deg (12 o'clock) spanning 60% = 216 deg clockwise;
    // right side (~0 deg, +65px from center) lands cleanly in slice 0 ("Alpha") ring!
    let center_x = rx + rw * 0.5;
    let ring_y = ry + 32.0 + (rh - 32.0) * 0.5;
    let probe_x = center_x + 65.0;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(1, probe_x, ring_y)))?;
    submit(&mut ui, view, 520.0, 520.0)?;
    let hovered = hover_hits
        .borrow()
        .iter()
        .flatten()
        .next_back()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("expected PieHit on donut hover"))?;
    assert_eq!(hovered.label, SharedString::from_static("Alpha"));
    assert!((hovered.percentage - 60.0).abs() < 0.2);

    // Click inside Alpha ring -> focus plot and fire on_select
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, probe_x, ring_y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, probe_x, ring_y), PointerButton::Primary),
    )?;
    submit(&mut ui, view, 520.0, 520.0)?;
    assert_eq!(
        select_hits.borrow().last().map(|h| h.label.as_ref()),
        Some("Alpha")
    );

    // ArrowRight steps to Beta, Enter triggers on_select for Beta, Escape clears hover
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight), false))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter), false))?;
    submit(&mut ui, view, 520.0, 520.0)?;
    let selected_beta = select_hits
        .borrow()
        .last()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("expected Enter select"))?;
    assert_eq!(selected_beta.label, SharedString::from_static("Beta"));
    assert!((selected_beta.percentage - 40.0).abs() < 0.2);

    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape), false))?;
    submit(&mut ui, view, 520.0, 520.0)?;
    assert!(matches!(hover_hits.borrow().last(), Some(None)));

    // Toggle first legend item ("Alpha") near top-left of region -> percentages recalculate to Beta = 100%
    ui.dispatch_pointer(
        view,
        PointerInput::Down(
            mouse_sample(1, rx + 26.0, ry + 20.0),
            PointerButton::Primary,
        ),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(
            mouse_sample(1, rx + 26.0, ry + 20.0),
            PointerButton::Primary,
        ),
    )?;
    submit(&mut ui, view, 520.0, 520.0)?;

    // Focus donut again and press ArrowRight -> selects Beta at 100%
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, center_x, ring_y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, center_x, ring_y), PointerButton::Primary),
    )?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight), false))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter), false))?;
    submit(&mut ui, view, 520.0, 520.0)?;
    let recalculated = select_hits
        .borrow()
        .last()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("expected recalculated select"))?;
    assert_eq!(recalculated.label, SharedString::from_static("Beta"));
    assert!(
        (recalculated.percentage - 100.0).abs() < 0.2,
        "expected Beta share to recalculate to 100%, got {}",
        recalculated.percentage
    );

    Ok(())
}

#[test]
fn scatter_chart_shapes_bubbles_hover_zoom_pan_and_scroll_propagation() -> Result<()> {
    let mut ui = Ui::new();
    let theme =
        WidgetThemeRuntime::new(&mut ui.context(), solor_widgets::appearance::UnstyledTheme);
    let s1_color = rgb(0xe11d48);
    let s2_color = rgb(0x0284c7);
    let hits: Rc<RefCell<Vec<Option<ChartHit>>>> = Rc::new(RefCell::new(Vec::new()));
    let vp_holder: Rc<RefCell<Option<ChartViewportState>>> = Rc::new(RefCell::new(None));
    let scroll_handle = ScrollHandle::new();
    let tracked = scroll_handle.clone();

    let hits_cb = Rc::clone(&hits);
    let vp_cb = Rc::clone(&vp_holder);
    let view = ui.mount(component(move |cx| {
        let vp = ChartViewportState::new(cx);
        *vp_cb.borrow_mut() = Some(vp.clone());
        let cb_hover = Rc::clone(&hits_cb);

        provide_widget_theme(
            theme,
            ScrollArea::new(
                div()
                    .w_full()
                    .gap(px(16.0))
                    .p(px(12.0))
                    .child(
                        ScatterChart::new([
                            ScatterSeries::new(
                                "Clusters",
                                vec![
                                    ScatterPoint::new(10.0, 20.0)
                                        .with_size(50.0)
                                        .with_label("Node A"),
                                    ScatterPoint::new(50.0, 50.0)
                                        .with_size(200.0)
                                        .with_label("Node B"),
                                    ScatterPoint::new(90.0, 80.0)
                                        .with_size(400.0)
                                        .with_label("Node C"),
                                    ScatterPoint::new(f64::NAN, 10.0),
                                ],
                            )
                            .color(s1_color)
                            .shape(ScatterMarkerShape::Circle),
                            ScatterSeries::new(
                                "Relays",
                                vec![ScatterPoint::new(25.0, 65.0), ScatterPoint::new(75.0, 35.0)],
                            )
                            .color(s2_color)
                            .shape(ScatterMarkerShape::Diamond),
                            ScatterSeries::new("Squares", vec![ScatterPoint::new(35.0, 45.0)])
                                .shape(ScatterMarkerShape::Square),
                            ScatterSeries::new("Triangles", vec![ScatterPoint::new(65.0, 55.0)])
                                .shape(ScatterMarkerShape::Triangle),
                        ])
                        .bubble_radius_range(px(4.0), px(16.0))
                        .viewport(vp)
                        .zoomable(true)
                        .pannable(true)
                        .accessible_label("Latency Scatter")
                        .height(px(260.0))
                        .on_hover(move |hit, _cx| {
                            cb_hover.borrow_mut().push(hit.cloned());
                            Ok(())
                        }),
                    )
                    .child(
                        ScatterChart::new([ScatterSeries::new(
                            "Static",
                            vec![ScatterPoint::new(1.0, 2.0), ScatterPoint::new(5.0, 8.0)],
                        )])
                        .zoomable(false)
                        .accessible_label("Scrollable Scatter")
                        .height(px(220.0)),
                    )
                    .child(ScatterChart::new([]).height(px(120.0))),
            )
            .scroll_handle(&tracked)
            .w_full()
            .h_full(),
        )
    }))?;

    let draws = submit(&mut ui, view, 620.0, 400.0)?;
    assert!(count_shape_draws(&draws) >= 6);
    assert!(has_series_color_stroke(&draws, s2_color));

    let (sx, sy, sw, sh) = find_labeled_rect(&ui, view, "Latency Scatter")?;
    let plot_cx = sx + 50.0 + (sw - 50.0) * 0.5;
    let plot_cy = sy + (sh - 22.0) * 0.5;

    // 1. Focus and keyboard arrow inspection -> picks nearest ordered point & populates ChartHit
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, plot_cx, plot_cy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, plot_cx, plot_cy), PointerButton::Primary),
    )?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight), false))?;
    submit(&mut ui, view, 620.0, 400.0)?;
    assert!(hits.borrow().iter().any(|h| h.is_some()));

    // 2. Wheel zoom-in
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_sample(1, plot_cx, plot_cy),
            ScrollDelta {
                x: px(0.0),
                y: px(-240.0),
            },
        ),
    )?;
    submit(&mut ui, view, 620.0, 400.0)?;
    let vp = vp_holder.borrow().clone().unwrap();
    let full = NumericDomain {
        min: 5.2,
        max: 94.8,
    };
    let z = vp.zoom_level(&ui.context(), full)?;
    assert!(z > 1.3, "expected scatter wheel zoom > 1.3, got {z}");

    // 3. Drag pan when zoomed shifts domain
    let before_dom = vp.effective_x_domain(&ui.context(), full)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, plot_cx, plot_cy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(mouse_sample(1, plot_cx - 60.0, plot_cy)),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(
            mouse_sample(1, plot_cx - 60.0, plot_cy),
            PointerButton::Primary,
        ),
    )?;
    submit(&mut ui, view, 620.0, 400.0)?;
    let after_dom = vp.effective_x_domain(&ui.context(), full)?;
    assert!(
        (after_dom.min - before_dom.min).abs() > 0.1,
        "expected scatter pan to shift x domain"
    );

    // 4. Non-zoomable ScatterChart propagates wheel scroll to ScrollArea
    let (nsx, nsy, nsw, nsh) = find_labeled_rect(&ui, view, "Scrollable Scatter")?;
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_sample(1, nsx + nsw * 0.5, nsy + nsh * 0.5),
            ScrollDelta {
                x: px(0.0),
                y: px(120.0),
            },
        ),
    )?;
    submit(&mut ui, view, 620.0, 400.0)?;
    let metrics = scroll_handle
        .metrics()
        .ok_or_else(|| anyhow::anyhow!("missing scroll metrics"))?;
    assert!(
        metrics.offset.y.get() > 0.0,
        "expected enclosing ScrollArea to scroll, got {}",
        metrics.offset.y.get()
    );

    Ok(())
}

#[test]
fn sparkline_line_area_bar_stream_and_interactive_hover() -> Result<()> {
    let mut ui = Ui::new();
    let theme =
        WidgetThemeRuntime::new(&mut ui.context(), solor_widgets::appearance::UnstyledTheme);
    let line_color = rgb(0x2563eb);
    let neg_color = rgb(0xdc2626);
    let hover_events: Rc<RefCell<Vec<Option<SparklineHit>>>> = Rc::new(RefCell::new(Vec::new()));
    let stream_holder: Rc<RefCell<Option<ChartStream>>> = Rc::new(RefCell::new(None));

    let hover_cb = Rc::clone(&hover_events);
    let stream_cb = Rc::clone(&stream_holder);

    let view = ui.mount(component(move |cx| {
        let stream = ChartStream::with_points(
            cx,
            256,
            (0..20).map(|i| ChartPoint::new(i as f64, 10.0 + (i as f64 * 0.4).sin() * 5.0)),
        );
        *stream_cb.borrow_mut() = Some(stream);
        let cb = Rc::clone(&hover_cb);

        provide_widget_theme(
            theme,
            div()
                .flex_col()
                .w_full()
                .h_full()
                .gap(px(10.0))
                .p(px(12.0))
                .child(
                    Sparkline::new(stream)
                        .kind(SparklineKind::Line)
                        .curve(CurveMode::Smooth)
                        .color(line_color)
                        .show_end_dot(true)
                        .show_min_max_dots(true)
                        .interactive(true)
                        .accessible_label("Interactive Spark")
                        .width(px(200.0))
                        .height(px(40.0))
                        .on_hover(move |hit, _cx| {
                            cb.borrow_mut().push(hit.copied());
                            Ok(())
                        }),
                )
                .child(
                    Sparkline::new(vec![12.0, 18.0, f64::NAN, 14.0, 22.0])
                        .kind(SparklineKind::Area)
                        .reference_value(16.0)
                        .width(px(180.0))
                        .height(px(36.0)),
                )
                .child(
                    Sparkline::new(vec![5.0, -3.0, 8.0, -6.0, 12.0])
                        .kind(SparklineKind::Bar)
                        .color(line_color)
                        .negative_color(neg_color)
                        .width(px(180.0))
                        .height(px(36.0)),
                )
                .child(
                    Sparkline::new(vec![f64::NAN, f64::NAN])
                        .width(px(120.0))
                        .height(px(28.0)),
                ),
        )
    }))?;

    let draws = submit(&mut ui, view, 360.0, 260.0)?;
    assert!(has_series_color_stroke(&draws, line_color));
    assert!(has_solid_color_fill(&draws, neg_color));

    // Append stream points safely
    let stream = stream_holder.borrow().unwrap();
    stream.push(&mut ui.context(), ChartPoint::new(20.0, 17.5))?;
    submit(&mut ui, view, 360.0, 260.0)?;

    // Hover interactive sparkline, then leave outside bounds
    let (sx, sy, sw, sh) = find_labeled_rect(&ui, view, "Interactive Spark")?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(mouse_sample(1, sx + sw * 0.5, sy + sh * 0.5)),
    )?;
    submit(&mut ui, view, 360.0, 260.0)?;
    let last_hit = hover_events
        .borrow()
        .iter()
        .flatten()
        .next_back()
        .copied()
        .ok_or_else(|| anyhow::anyhow!("expected SparklineHit on hover"))?;
    assert!(last_hit.value.is_finite());

    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(1, 355.0, 255.0)))?;
    submit(&mut ui, view, 360.0, 260.0)?;
    assert!(matches!(hover_events.borrow().last(), Some(None)));

    Ok(())
}

#[test]
fn chart_custom_slots_and_shared_visibility() -> Result<()> {
    let mut ui = Ui::new();
    let theme =
        WidgetThemeRuntime::new(&mut ui.context(), solor_widgets::appearance::UnstyledTheme);
    let alpha_color = rgb(0xd97706);
    let beta_color = rgb(0x059669);
    let vis_holder: Rc<RefCell<Option<ChartSeriesVisibility>>> = Rc::new(RefCell::new(None));
    let tooltip_reads = Rc::new(RefCell::new(0usize));
    let empty_clicks = Rc::new(RefCell::new(0usize));

    let vis_cb = Rc::clone(&vis_holder);
    let tip_reads_cb = Rc::clone(&tooltip_reads);
    let empty_cb = Rc::clone(&empty_clicks);
    let view = ui.mount(component(move |cx| {
        let visibility = ChartSeriesVisibility::new(cx);
        *vis_cb.borrow_mut() = Some(visibility);
        let tip_counter = Rc::clone(&tip_reads_cb);
        let reload_counter = Rc::clone(&empty_cb);

        provide_widget_theme(
            theme,
            div()
                .flex_col()
                .w_full()
                .h_full()
                .gap(px(12.0))
                .p(px(12.0))
                .child(
                    LineChart::new([
                        ChartSeries::new(
                            "Alpha",
                            vec![ChartPoint::new(0.0, 10.0), ChartPoint::new(10.0, 40.0)],
                        )
                        .color(alpha_color),
                        ChartSeries::new(
                            "Beta",
                            vec![ChartPoint::new(0.0, 25.0), ChartPoint::new(10.0, 15.0)],
                        )
                        .color(beta_color),
                    ])
                    .visibility(visibility)
                    .accessible_label("Synced Line")
                    .height(px(180.0))
                    .legend_renderer(move |items, vis, _style, _cx| {
                        let first_name = items[0].name.clone();
                        div()
                            .role(Role::Button)
                            .label("Toggle Alpha")
                            .px(px(8.0))
                            .py(px(4.0))
                            .on_click(move |cx| vis.toggle(cx, 0))
                            .child(text(first_name))
                            .into_element()
                    })
                    .tooltip_renderer(move |hit_sig, _style, cx| {
                        let summary = cx
                            .derived(move |r| {
                                let hit = r.read(hit_sig)?;
                                if hit.is_some() {
                                    *tip_counter.borrow_mut() += 1;
                                }
                                Ok(hit.as_ref().map_or_else(
                                    || SharedString::from_static("idle"),
                                    |h| SharedString::from(format!("CustomTip: {}", h.x_label)),
                                ))
                            })
                            .expect("custom tooltip summary");
                        div()
                            .px(px(8.0))
                            .py(px(4.0))
                            .child(text(summary))
                            .into_element()
                    }),
                )
                .child(
                    BarChart::new(
                        vec!["Q1", "Q2"],
                        [
                            BarSeries::new("Alpha", vec![12.0, 20.0]).color(alpha_color),
                            BarSeries::new("Beta", vec![18.0, 14.0]).color(beta_color),
                        ],
                    )
                    .visibility(visibility)
                    .legend(ChartLegendPosition::None)
                    .accessible_label("Synced Bars")
                    .height(px(160.0)),
                )
                .child(
                    ScatterChart::new([])
                        .accessible_label("Empty Scatter")
                        .height(px(120.0))
                        .empty_content(
                            div()
                                .role(Role::Button)
                                .label("Reload Data")
                                .px(px(10.0))
                                .py(px(6.0))
                                .on_click(move |_| {
                                    *reload_counter.borrow_mut() += 1;
                                    Ok(())
                                })
                                .child(text("Reload Data")),
                        ),
                ),
        )
    }))?;

    let draws = submit(&mut ui, view, 640.0, 560.0)?;
    assert!(has_series_color_stroke(&draws, alpha_color));
    assert!(has_solid_color_fill(&draws, alpha_color));
    assert!(has_solid_color_fill(&draws, beta_color));

    // 1. Hover LineChart to activate custom tooltip renderer
    let (lx, ly, lw, lh) = find_labeled_rect(&ui, view, "Synced Line")?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(mouse_sample(1, lx + lw * 0.5, ly + lh * 0.5)),
    )?;
    submit(&mut ui, view, 640.0, 560.0)?;
    assert!(
        *tooltip_reads.borrow() > 0,
        "expected custom tooltip renderer signal to read active ChartHit"
    );

    // 2. Click custom legend button -> hides Alpha across both synced LineChart & BarChart
    let (tx, ty, tw, th) = find_labeled_rect(&ui, view, "Toggle Alpha")?;
    let (tx, ty) = (tx + tw * 0.5, ty + th * 0.5);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, tx, ty), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, tx, ty), PointerButton::Primary),
    )?;
    let draws_after = submit(&mut ui, view, 640.0, 560.0)?;
    let vis = vis_holder.borrow().unwrap();
    assert!(vis.is_hidden(&ui.context(), 0)?);
    assert!(!has_series_color_stroke(&draws_after, alpha_color));
    assert!(!has_solid_color_fill(&draws_after, alpha_color));
    assert!(has_solid_color_fill(&draws_after, beta_color));

    // 3. Click interactive button inside custom empty_content on empty ScatterChart
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Reload Data")?;
    let (rx, ry) = (rx + rw * 0.5, ry + rh * 0.5);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, rx, ry), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, rx, ry), PointerButton::Primary),
    )?;
    submit(&mut ui, view, 640.0, 560.0)?;
    assert_eq!(*empty_clicks.borrow(), 1);

    Ok(())
}

#[test]
fn chart_gradients_dynamic_colors_and_data_labels() -> Result<()> {
    let mut ui = Ui::new();
    let theme =
        WidgetThemeRuntime::new(&mut ui.context(), solor_widgets::appearance::UnstyledTheme);
    let pos_color = rgb(0x16a34a);
    let neg_color = rgb(0xdc2626);
    let high_scatter = rgb(0x7c3aed);
    let low_scatter = rgb(0x0ea5e9);
    let custom_grad = gradient_bottom_to_top([
        color_stop(Rgba::new(14, 165, 233, 40), 0.0),
        color_stop(Rgba::new(14, 165, 233, 210), 1.0),
    ])
    .expect("area gradient");
    let bar_grad = gradient_bottom_to_top([
        color_stop(Rgba::new(249, 115, 22, 120), 0.0),
        color_stop(Rgba::new(249, 115, 22, 255), 1.0),
    ])
    .expect("bar gradient");
    let pie_grad = gradient_bottom_to_top([
        color_stop(Rgba::new(99, 102, 241, 170), 0.0),
        color_stop(Rgba::new(16, 185, 129, 255), 1.0),
    ])
    .expect("pie gradient");

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            theme,
            div()
                .flex_col()
                .w_full()
                .h_full()
                .gap(px(12.0))
                .p(px(12.0))
                .child(
                    AreaChart::new([ChartSeries::new(
                        "Load",
                        vec![
                            ChartPoint::new(0.0, 10.0),
                            ChartPoint::new(1.0, 28.0),
                            ChartPoint::new(2.0, 20.0),
                        ],
                    )
                    .fill(custom_grad.clone())])
                    .reference_line(ChartReferenceLine::y(22.0).label("Threshold"))
                    .height(px(150.0)),
                )
                .child(
                    BarChart::new(
                        vec!["A", "B", "C"],
                        [
                            BarSeries::new("Delta", vec![15.0, -8.0, 32.0]).color_fn(
                                move |_idx, v| Some(if v >= 0.0 { pos_color } else { neg_color }),
                            ),
                            BarSeries::new("Grad", vec![20.0, 18.0, 26.0]).fill(bar_grad.clone()),
                        ],
                    )
                    .data_label_formatter(|v| SharedString::from(format!("V:{:.0}", v)))
                    .reference_line(ChartReferenceLine::y(25.0).label("Quota"))
                    .height(px(160.0)),
                )
                .child(
                    ScatterChart::new([ScatterSeries::new(
                        "Latency",
                        vec![ScatterPoint::new(10.0, 20.0), ScatterPoint::new(80.0, 60.0)],
                    )
                    .color_fn(move |_idx, pt| {
                        Some(if pt.y >= 50.0 {
                            high_scatter
                        } else {
                            low_scatter
                        })
                    })])
                    .reference_line(ChartReferenceLine::x(50.0).label("Split"))
                    .height(px(150.0)),
                )
                .child(
                    DonutChart::new([
                        PieSlice::new("Core", 60.0).fill(pie_grad.clone()),
                        PieSlice::new("Edge", 40.0),
                    ])
                    .show_data_labels(true)
                    .height(px(150.0)),
                ),
        )
    }))?;

    let draws = submit(&mut ui, view, 680.0, 760.0)?;
    assert!(has_gradient_fill(&draws));
    assert!(has_solid_color_fill(&draws, pos_color));
    assert!(has_solid_color_fill(&draws, neg_color));
    assert!(has_series_color_stroke(&draws, high_scatter));
    assert!(has_series_color_stroke(&draws, low_scatter));
    assert!(has_semantic_text(&ui, view, "Threshold")?);
    assert!(has_semantic_text(&ui, view, "Quota")?);
    assert!(has_semantic_text(&ui, view, "Split")?);
    assert!(has_semantic_text(&ui, view, "V:32")?);
    assert!(has_semantic_text(&ui, view, "V:-8")?);
    assert!(has_semantic_text(&ui, view, "60%")?);
    assert!(has_semantic_text(&ui, view, "40%")?);

    Ok(())
}

#[test]
fn log_scale_mapping_and_ticks() {
    let domain = NumericDomain {
        min: 1.0,
        max: 1000.0,
    };
    let ticks = log_ticks(domain.min, domain.max, 6);
    assert_eq!(ticks, vec![1.0, 10.0, 100.0, 1000.0]);
    assert_eq!(axis_ticks(domain, 6, AxisScaleKind::Log), ticks);

    let scale = NumericScale::new(domain, 300.0, 0.0, AxisScaleKind::Log);
    assert!((scale.value_to_px(1.0) - 300.0).abs() < 0.05);
    assert!((scale.value_to_px(10.0) - 200.0).abs() < 0.05);
    assert!((scale.value_to_px(100.0) - 100.0).abs() < 0.05);
    assert!(scale.value_to_px(1000.0).abs() < 0.05);

    assert!((scale.px_to_value(200.0) - 10.0).abs() < 1e-4);
    assert!((scale.px_to_value(100.0) - 100.0).abs() < 1e-3);
    assert!(scale.value_to_px(0.0).is_finite());
    assert!(scale.value_to_px(-10.0).is_finite());
}

#[test]
fn chart_layers_on_select_dual_y_and_log_axis() -> Result<()> {
    let mut ui = Ui::new();
    let theme =
        WidgetThemeRuntime::new(&mut ui.context(), solor_widgets::appearance::UnstyledTheme);
    let underlay_mark = rgb(0xfef08a);
    let overlay_mark = rgb(0xf472b6);
    let donut_mark = rgb(0x34d399);

    let line_areas: Rc<RefCell<Vec<ChartPaintArea>>> = Rc::new(RefCell::new(Vec::new()));
    let line_underlay_hits = Rc::new(RefCell::new(0_usize));
    let line_overlay_hits = Rc::new(RefCell::new(0_usize));
    let donut_layer_hits = Rc::new(RefCell::new(0_usize));
    let line_selected: Rc<RefCell<Vec<ChartHit>>> = Rc::new(RefCell::new(Vec::new()));
    let bar_selected: Rc<RefCell<Vec<ChartHit>>> = Rc::new(RefCell::new(Vec::new()));
    let scatter_selected: Rc<RefCell<Vec<ChartHit>>> = Rc::new(RefCell::new(Vec::new()));

    let view = ui.mount(component({
        let line_areas = Rc::clone(&line_areas);
        let line_underlay_hits = Rc::clone(&line_underlay_hits);
        let line_overlay_hits = Rc::clone(&line_overlay_hits);
        let donut_layer_hits = Rc::clone(&donut_layer_hits);
        let line_selected = Rc::clone(&line_selected);
        let bar_selected = Rc::clone(&bar_selected);
        let scatter_selected = Rc::clone(&scatter_selected);
        move |_| {
            provide_widget_theme(
                theme,
                div()
                    .flex_col()
                    .w_full()
                    .h_full()
                    .gap(px(12.0))
                    .p(px(12.0))
                    .child(
                        LineChart::new([
                            ChartSeries::new(
                                "Requests",
                                vec![
                                    ChartPoint::new(0.0, 10.0),
                                    ChartPoint::new(1.0, 100.0),
                                    ChartPoint::new(2.0, 1000.0),
                                ],
                            ),
                            ChartSeries::new(
                                "Latency",
                                vec![
                                    ChartPoint::new(0.0, 20.0),
                                    ChartPoint::new(1.0, 50.0),
                                    ChartPoint::new(2.0, 80.0),
                                ],
                            )
                            .secondary_y_axis(),
                        ])
                        .y_axis(ChartAxisConfig::default().log_scale())
                        .secondary_y_axis(
                            ChartAxisConfig::default()
                                .domain(0.0, 100.0)
                                .tick_count(3)
                                .formatter(|v| SharedString::from(format!("{v:.0}ms"))),
                        )
                        .underlay({
                            let areas = Rc::clone(&line_areas);
                            let hits = Rc::clone(&line_underlay_hits);
                            move |cx, area, _style| {
                                *hits.borrow_mut() += 1;
                                areas.borrow_mut().push(*area);
                                cx.fill_rect(
                                    Origin {
                                        x: px(4.0),
                                        y: px(4.0),
                                    },
                                    Size {
                                        width: px(16.0),
                                        height: px(10.0),
                                    },
                                    underlay_mark,
                                )
                            }
                        })
                        .overlay({
                            let hits = Rc::clone(&line_overlay_hits);
                            move |cx, _area, _style| {
                                *hits.borrow_mut() += 1;
                                cx.fill_rect(
                                    Origin {
                                        x: px(24.0),
                                        y: px(4.0),
                                    },
                                    Size {
                                        width: px(12.0),
                                        height: px(10.0),
                                    },
                                    overlay_mark,
                                )
                            }
                        })
                        .on_select({
                            let out = Rc::clone(&line_selected);
                            move |hit, _cx| {
                                out.borrow_mut().push(hit.clone());
                                Ok(())
                            }
                        })
                        .accessible_label("DualY Log Line")
                        .height(px(170.0)),
                    )
                    .child(
                        BarChart::new(
                            vec!["Q1", "Q2"],
                            [
                                BarSeries::new("Rev", vec![100.0, 200.0]),
                                BarSeries::new("Margin", vec![25.0, 75.0]).secondary_y_axis(),
                            ],
                        )
                        .secondary_y_axis(
                            ChartAxisConfig::default()
                                .domain(0.0, 100.0)
                                .tick_count(3)
                                .formatter(|v| SharedString::from(format!("{v:.0}%"))),
                        )
                        .on_select({
                            let out = Rc::clone(&bar_selected);
                            move |hit, _cx| {
                                out.borrow_mut().push(hit.clone());
                                Ok(())
                            }
                        })
                        .accessible_label("DualY Bar")
                        .height(px(160.0)),
                    )
                    .child(
                        ScatterChart::new([ScatterSeries::new(
                            "Pts",
                            vec![ScatterPoint::new(10.0, 20.0), ScatterPoint::new(50.0, 80.0)],
                        )])
                        .on_select({
                            let out = Rc::clone(&scatter_selected);
                            move |hit, _cx| {
                                out.borrow_mut().push(hit.clone());
                                Ok(())
                            }
                        })
                        .accessible_label("Select Scatter")
                        .height(px(150.0)),
                    )
                    .child(
                        DonutChart::new([PieSlice::new("A", 70.0), PieSlice::new("B", 30.0)])
                            .underlay({
                                let hits = Rc::clone(&donut_layer_hits);
                                move |_cx, _area, _style| {
                                    *hits.borrow_mut() += 1;
                                    Ok(())
                                }
                            })
                            .overlay({
                                let hits = Rc::clone(&donut_layer_hits);
                                move |cx, area, _style| {
                                    *hits.borrow_mut() += 1;
                                    cx.fill_circle(
                                        Origin {
                                            x: px(area.size.width.get() * 0.5),
                                            y: px(area.size.height.get() * 0.5),
                                        },
                                        px(5.0),
                                        donut_mark,
                                    )
                                }
                            })
                            .height(px(150.0)),
                    ),
            )
        }
    }))?;

    let draws = submit(&mut ui, view, 680.0, 740.0)?;
    assert!(*line_underlay_hits.borrow() >= 1);
    assert!(*line_overlay_hits.borrow() >= 1);
    assert!(*donut_layer_hits.borrow() >= 2);
    assert!(has_solid_color_fill(&draws, underlay_mark));
    assert!(has_solid_color_fill(&draws, overlay_mark));
    assert!(has_solid_color_fill(&draws, donut_mark));
    assert!(has_semantic_text(&ui, view, "50ms")?);
    assert!(has_semantic_text(&ui, view, "100ms")?);
    assert!(has_semantic_text(&ui, view, "50%")?);
    assert!(has_semantic_text(&ui, view, "100%")?);

    let area = *line_areas.borrow().last().expect("line paint area");
    assert_eq!(area.y_scale_kind, AxisScaleKind::Log);
    assert!(area.y_domain.is_some());
    assert!(area.secondary_y_domain.is_some());

    // LineChart pointer select + keyboard ArrowRight/Enter
    let (lx, ly) = find_region_center(&ui, view, "DualY Log Line")?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, lx, ly), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, lx, ly), PointerButton::Primary),
    )?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight), false))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter), false))?;
    submit(&mut ui, view, 680.0, 740.0)?;
    assert!(line_selected.borrow().len() >= 2);
    assert_eq!(line_selected.borrow()[0].entries.len(), 2);

    // BarChart pointer select
    let (bx, by) = find_region_center(&ui, view, "DualY Bar")?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, bx, by), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, bx, by), PointerButton::Primary),
    )?;
    submit(&mut ui, view, 680.0, 740.0)?;
    assert_eq!(bar_selected.borrow().len(), 1);
    assert_eq!(bar_selected.borrow()[0].entries.len(), 2);

    // ScatterChart focus + ArrowRight + Enter select
    let (sx, sy) = find_region_center(&ui, view, "Select Scatter")?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(1, sx, sy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, sx, sy), PointerButton::Primary),
    )?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowRight), false))?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Enter), false))?;
    submit(&mut ui, view, 680.0, 740.0)?;
    assert!(!scatter_selected.borrow().is_empty());

    Ok(())
}
