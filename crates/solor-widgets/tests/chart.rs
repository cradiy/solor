//! Unit and UI integration tests for [`LineChart`], [`AreaChart`], [`BarChart`],
//! coordinate scales, LTTB downsampling, streaming buffers, and horizontal zoom/pan.
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    Draw, Fill, Ink, Rgba, ScrollHandle, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px, rgb,
    semantics::{Role, SemanticNodeId},
};
use solor_widgets::{
    AreaChart, AreaStackMode, BandScale, BarChart, BarLayout, BarOrientation, BarSeries,
    ChartAxisConfig, ChartHit, ChartLegendPosition, ChartPoint, ChartReferenceLine, ChartSeries,
    ChartStream, ChartViewportState, CurveMode, LineChart, LinearScale, NumericDomain, PointScale,
    ScrollArea, WidgetThemeRuntime, build_polyline_points, format_tick_value, lttb_downsample,
    nice_ticks, provide_widget_theme, split_finite_runs, visible_slice_indices,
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
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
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
