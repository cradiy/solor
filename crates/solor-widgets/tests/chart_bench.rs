//! End-to-end `--release` UI benchmarks for chart widgets (`flush` + `layout` + `record_frame`
//! + `accept_pointer_frame` + input/stream dispatch).
//!
//! Run manually with:
//! `cargo test --release -p solor-widgets --test chart_bench --offline -- --ignored --nocapture`
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    Instant, Styled, Ui, ViewId, component, div,
    layout::{Origin, Size},
    pointer::{Modifiers, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px,
    semantics::SemanticNodeId,
};
use solor_widgets::{
    AreaChart, AreaStackMode, BarChart, BarLayout, BarOrientation, BarSeries, ChartAxisConfig,
    ChartGridConfig, ChartPoint, ChartReferenceLine, ChartSeries, ChartStream, ChartViewportState,
    CurveMode, DonutChart, LineChart, PieSlice, ScatterChart, ScatterMarkerShape, ScatterPoint,
    ScatterSeries, Sparkline, SparklineKind, WidgetThemeRuntime, appearance::UnstyledTheme,
    provide_widget_theme,
};

fn mouse_move(x: f32, y: f32) -> PointerInput {
    PointerInput::Move(PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    })
}

fn wheel_scroll(x: f32, y: f32, dy: f32) -> PointerInput {
    PointerInput::Scroll(
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        },
        ScrollDelta {
            x: px(0.0),
            y: px(dy),
        },
    )
}

fn submit(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (_draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(())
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

fn report_samples(name: &str, mut samples_ns: Vec<u128>) {
    samples_ns.sort_unstable();
    let n = samples_ns.len();
    let median_us = if n == 0 {
        0.0
    } else {
        samples_ns[n / 2] as f64 / 1_000.0
    };
    let mean_us = if n == 0 {
        0.0
    } else {
        (samples_ns.iter().sum::<u128>() as f64 / n as f64) / 1_000.0
    };
    let p95_us = if n == 0 {
        0.0
    } else {
        samples_ns[(n * 95 / 100).min(n - 1)] as f64 / 1_000.0
    };
    println!(
        "BENCH {name:<36} | n={n:>3} | median={median_us:>9.1} us | mean={mean_us:>9.1} us | p95={p95_us:>9.1} us"
    );
}

fn bench_stream_push_and_frame_50k() -> Result<()> {
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let stream_holder: Rc<RefCell<Option<ChartStream>>> = Rc::new(RefCell::new(None));
    let stream_cb = Rc::clone(&stream_holder);

    let view = ui.mount(component(move |cx| {
        let initial: Vec<ChartPoint> = (0..50_000)
            .map(|i| {
                let x = i as f64;
                ChartPoint::new(x, 50.0 + (x * 0.01).sin() * 20.0)
            })
            .collect();
        let stream = ChartStream::with_points(cx, 50_000, initial);
        *stream_cb.borrow_mut() = Some(stream);
        provide_widget_theme(
            theme,
            div().w_full().h_full().child(
                LineChart::new([ChartSeries::new("Stream", stream)])
                    .curve(CurveMode::Smooth)
                    .height(px(320.0)),
            ),
        )
    }))?;
    submit(&mut ui, view, 800.0, 360.0)?;
    let stream = stream_holder.borrow().unwrap();

    let mut next_x = 50_000_usize;
    for _ in 0..8 {
        let batch: Vec<ChartPoint> = (0..50)
            .map(|k| {
                let x = (next_x + k) as f64;
                ChartPoint::new(x, 50.0 + (x * 0.01).sin() * 20.0)
            })
            .collect();
        next_x += 50;
        stream.extend(&mut ui.context(), batch)?;
        submit(&mut ui, view, 800.0, 360.0)?;
    }

    let mut samples = Vec::with_capacity(80);
    for _ in 0..80 {
        let batch: Vec<ChartPoint> = (0..50)
            .map(|k| {
                let x = (next_x + k) as f64;
                ChartPoint::new(x, 50.0 + (x * 0.01).sin() * 20.0)
            })
            .collect();
        next_x += 50;
        let t0 = Instant::now();
        stream.extend(&mut ui.context(), batch)?;
        submit(&mut ui, view, 800.0, 360.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    report_samples("stream_push_and_frame_50k", samples);
    Ok(())
}

fn bench_line_hover_sweep_50k() -> Result<()> {
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let pts: Vec<ChartPoint> = (0..50_000)
        .map(|i| ChartPoint::new(i as f64, 100.0 + (i as f64 * 0.02).sin() * 40.0))
        .collect();
    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            theme,
            div().w_full().h_full().child(
                LineChart::new([ChartSeries::new("Signal", pts.clone())])
                    .reference_line(ChartReferenceLine::y(100.0))
                    .grid(ChartGridConfig::new().horizontal(true).vertical(true))
                    .accessible_label("Line50k")
                    .height(px(320.0)),
            ),
        )
    }))?;
    submit(&mut ui, view, 800.0, 360.0)?;
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Line50k")?;
    let plot_x0 = rx + 60.0;
    let plot_w = (rw - 80.0).max(40.0);
    let plot_y = ry + rh * 0.5;

    for i in 0..10 {
        let x = plot_x0 + (i as f32 / 10.0) * plot_w;
        ui.dispatch_pointer(view, mouse_move(x, plot_y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
    }

    let mut samples = Vec::with_capacity(100);
    for i in 0..100 {
        let x = plot_x0 + (i as f32 / 100.0) * plot_w;
        let t0 = Instant::now();
        ui.dispatch_pointer(view, mouse_move(x, plot_y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    report_samples("line_hover_sweep_50k", samples);
    Ok(())
}

fn bench_stacked_area_hover_and_zoom_10k_x3() -> Result<()> {
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let mk = |phase: f64| -> Vec<ChartPoint> {
        (0..10_000)
            .map(|i| {
                let x = i as f64;
                ChartPoint::new(x, 40.0 + (x * 0.015 + phase).sin() * 18.0)
            })
            .collect()
    };
    let s1 = mk(0.0);
    let s2 = mk(1.1);
    let s3 = mk(2.3);
    let view = ui.mount(component(move |cx| {
        let vp = ChartViewportState::new(cx);
        provide_widget_theme(
            theme,
            div().w_full().h_full().child(
                AreaChart::new([
                    ChartSeries::new("Compute", s1.clone()),
                    ChartSeries::new("Storage", s2.clone()),
                    ChartSeries::new("Network", s3.clone()),
                ])
                .stack_mode(AreaStackMode::Stacked)
                .curve(CurveMode::Smooth)
                .viewport(vp)
                .zoomable(true)
                .accessible_label("Area30k")
                .height(px(320.0)),
            ),
        )
    }))?;
    submit(&mut ui, view, 800.0, 360.0)?;
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Area30k")?;
    let plot_x0 = rx + 60.0;
    let plot_w = (rw - 80.0).max(40.0);
    let plot_y = ry + rh * 0.5;

    for i in 0..8 {
        ui.dispatch_pointer(view, mouse_move(plot_x0 + i as f32 * 25.0, plot_y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
    }

    let mut samples = Vec::with_capacity(80);
    for i in 0..60 {
        let x = plot_x0 + (i as f32 / 60.0) * plot_w;
        let t0 = Instant::now();
        ui.dispatch_pointer(view, mouse_move(x, plot_y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    for i in 0..20 {
        let dy = if i < 10 { -90.0 } else { 90.0 };
        let t0 = Instant::now();
        ui.dispatch_pointer(view, wheel_scroll(plot_x0 + plot_w * 0.5, plot_y, dy))?;
        submit(&mut ui, view, 800.0, 360.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    report_samples("stacked_area_hover_zoom_10kx3", samples);
    Ok(())
}

fn bench_scatter_bubble_hover_2k() -> Result<()> {
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let pts_a: Vec<ScatterPoint> = (0..1_000)
        .map(|i| {
            let x = (i as f64 * 1.37) % 500.0;
            let y = ((i as f64 * 2.91) % 300.0) + (x * 0.05).sin() * 20.0;
            ScatterPoint::new(x, y).with_size(20.0 + (i % 100) as f64)
        })
        .collect();
    let pts_b: Vec<ScatterPoint> = (0..1_000)
        .map(|i| {
            let x = (i as f64 * 2.13) % 500.0;
            let y = (i as f64 * 1.73) % 300.0;
            ScatterPoint::new(x, y).with_size(15.0 + (i % 80) as f64)
        })
        .collect();
    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            theme,
            div().w_full().h_full().child(
                ScatterChart::new([
                    ScatterSeries::new("Edge", pts_a.clone()).shape(ScatterMarkerShape::Circle),
                    ScatterSeries::new("Core", pts_b.clone()).shape(ScatterMarkerShape::Diamond),
                ])
                .bubble_radius_range(px(4.0), px(14.0))
                .accessible_label("Scatter2k")
                .height(px(320.0)),
            ),
        )
    }))?;
    submit(&mut ui, view, 800.0, 360.0)?;
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Scatter2k")?;
    let plot_x0 = rx + 60.0;
    let plot_w = (rw - 80.0).max(40.0);
    let plot_y = ry + rh * 0.5;

    for i in 0..8 {
        ui.dispatch_pointer(view, mouse_move(plot_x0 + i as f32 * 40.0, plot_y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
    }

    let mut samples = Vec::with_capacity(100);
    for i in 0..100 {
        let x = plot_x0 + (i as f32 / 100.0) * plot_w;
        let y = ry + 60.0 + ((i % 7) as f32) * 28.0;
        let t0 = Instant::now();
        ui.dispatch_pointer(view, mouse_move(x, y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    report_samples("scatter_bubble_hover_2k", samples);
    Ok(())
}

fn bench_bar_hover_500_cats() -> Result<()> {
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let cats: Vec<String> = (0..500).map(|i| format!("C{i}")).collect();
    let v1: Vec<f64> = (0..500).map(|i| 40.0 + (i % 75) as f64).collect();
    let v2: Vec<f64> = (0..500).map(|i| 15.0 + (i % 45) as f64).collect();

    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            theme,
            div().w_full().h_full().child(
                BarChart::new(
                    cats.clone(),
                    [
                        BarSeries::new("Sales", v1.clone()),
                        BarSeries::new("Margin", v2.clone()),
                    ],
                )
                .orientation(BarOrientation::Vertical)
                .layout(BarLayout::Grouped)
                .x_axis(ChartAxisConfig::new().tick_count(6))
                .accessible_label("Bars500")
                .height(px(320.0)),
            ),
        )
    }))?;
    submit(&mut ui, view, 800.0, 360.0)?;
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Bars500")?;
    let plot_x0 = rx + 60.0;
    let plot_w = (rw - 80.0).max(40.0);
    let plot_y = ry + rh * 0.5;

    for i in 0..8 {
        ui.dispatch_pointer(view, mouse_move(plot_x0 + i as f32 * 40.0, plot_y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
    }

    let mut samples = Vec::with_capacity(100);
    for i in 0..100 {
        let x = plot_x0 + (i as f32 / 100.0) * plot_w;
        let t0 = Instant::now();
        ui.dispatch_pointer(view, mouse_move(x, plot_y))?;
        submit(&mut ui, view, 800.0, 360.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    report_samples("bar_hover_500_cats", samples);
    Ok(())
}

fn bench_donut_hover_12_slices() -> Result<()> {
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let slices: Vec<PieSlice> = (0..12)
        .map(|i| PieSlice::new(format!("Seg {i}"), 20.0 + (i * 7 % 19) as f64))
        .collect();
    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            theme,
            div().w_full().h_full().child(
                DonutChart::new(slices.clone())
                    .corner_radius(px(4.0))
                    .accessible_label("Donut12")
                    .height(px(320.0)),
            ),
        )
    }))?;
    submit(&mut ui, view, 500.0, 360.0)?;
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Donut12")?;
    let cx = rx + rw * 0.5;
    let cy = ry + 36.0 + (rh - 36.0) * 0.5;
    let r = ((rw.min(rh - 36.0)) * 0.38).max(32.0);

    for i in 0..10 {
        let a = (i as f32 / 10.0) * std::f32::consts::TAU;
        ui.dispatch_pointer(view, mouse_move(cx + r * a.cos(), cy + r * a.sin()))?;
        submit(&mut ui, view, 500.0, 360.0)?;
    }

    let mut samples = Vec::with_capacity(100);
    for i in 0..100 {
        let a = (i as f32 / 100.0) * std::f32::consts::TAU;
        let t0 = Instant::now();
        ui.dispatch_pointer(view, mouse_move(cx + r * a.cos(), cy + r * a.sin()))?;
        submit(&mut ui, view, 500.0, 360.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    report_samples("donut_hover_12_slices", samples);
    Ok(())
}

fn bench_sparkline_stream_hover_10k() -> Result<()> {
    let mut ui = Ui::new();
    let theme = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let view = ui.mount(component(move |cx| {
        let stream = ChartStream::with_points(
            cx,
            10_000,
            (0..10_000).map(|i| ChartPoint::new(i as f64, 30.0 + (i as f64 * 0.03).sin() * 12.0)),
        );
        provide_widget_theme(
            theme,
            div().w_full().h_full().p(px(12.0)).child(
                Sparkline::new(stream)
                    .kind(SparklineKind::Area)
                    .curve(CurveMode::Smooth)
                    .interactive(true)
                    .accessible_label("Spark10k")
                    .width(px(240.0))
                    .height(px(48.0)),
            ),
        )
    }))?;
    submit(&mut ui, view, 320.0, 120.0)?;
    let (rx, ry, rw, rh) = find_labeled_rect(&ui, view, "Spark10k")?;

    for i in 0..8 {
        ui.dispatch_pointer(view, mouse_move(rx + i as f32 * 20.0, ry + rh * 0.5))?;
        submit(&mut ui, view, 320.0, 120.0)?;
    }

    let mut samples = Vec::with_capacity(100);
    for i in 0..100 {
        let x = rx + (i as f32 / 100.0) * rw;
        let t0 = Instant::now();
        ui.dispatch_pointer(view, mouse_move(x, ry + rh * 0.5))?;
        submit(&mut ui, view, 320.0, 120.0)?;
        samples.push(t0.elapsed().as_nanos());
    }
    report_samples("sparkline_stream_hover_10k", samples);
    Ok(())
}

#[test]
#[ignore]
fn bench_all_charts() -> Result<()> {
    println!("--- Solor Charts End-to-End Release Benchmark ---");
    bench_stream_push_and_frame_50k()?;
    bench_line_hover_sweep_50k()?;
    bench_stacked_area_hover_and_zoom_10k_x3()?;
    bench_scatter_bubble_hover_2k()?;
    bench_bar_hover_500_cats()?;
    bench_donut_hover_12_slices()?;
    bench_sparkline_stream_hover_10k()?;
    Ok(())
}
