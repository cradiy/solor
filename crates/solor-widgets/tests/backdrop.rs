//! Offscreen CPU rasterization contract tests for [`solor_widgets::SurfaceBackdrop`].
use std::{cell::Cell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    CpuSubtreeFilter, Edges, Fill, FilterRegion, Length, Rgba, SharedString, Styled, Ui, component,
    div,
    keyboard::Modifiers,
    platform::{WindowBackground, WindowEvent, WindowHandler},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    raster::{DeviceSize, RasterScale},
    rgb,
    semantics::Role,
    style::Transform,
};
use solor_render_cpu::CpuWindow;
use solor_widgets::{
    BackdropMotion, Button, Card, Dialog, DropdownMenu, FloatingToolbar, MenuItem, NavigationBar,
    NavigationBarItem, Popover, Segment, Segmented, Select, SelectOption, Slider, SliderRange,
    SurfaceBackdrop, Switch, Tab, Tabs, Toast, ToastHandle, ToastHost, ToolbarItem, Tooltip,
};

const PASS_THROUGH_WGSL: &str =
    "fn compose(uv: vec2f, params: vec4f, size: vec2f) -> vec4f { return sample_backdrop(uv); }";
const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);
const CANVAS_RED: Rgba = rgb(0xdc2828);

fn boost_green_if_red(pixels: &mut [[u8; 4]], _region: FilterRegion, _params: [f32; 4]) {
    for px in pixels {
        if px[0] > 150 && px[3] == 255 {
            px[1] = px[1].saturating_add(90);
        }
    }
}

fn boost_blue_if_green(pixels: &mut [[u8; 4]], _region: FilterRegion, _params: [f32; 4]) {
    for px in pixels {
        if px[1] > 100 && px[3] == 255 {
            px[2] = px[2].saturating_add(110);
        }
    }
}

fn live_red_probe() -> CpuSubtreeFilter {
    CpuSubtreeFilter::new(boost_green_if_red)
}

fn stacked_lens_probe() -> CpuSubtreeFilter {
    CpuSubtreeFilter::new(boost_blue_if_green)
}

fn render_offscreen(
    width: f32,
    height: f32,
    root: impl Fn(&mut solor::Context<'_>) -> solor::Div + 'static,
) -> Result<Vec<[u8; 4]>> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| root(cx)),
        WindowBackground::Opaque,
    )?;
    let frame = window.frame(
        solor::layout::Size {
            width: px(width),
            height: px(height),
        },
        RasterScale::ONE,
    )?;
    assert_eq!(
        frame.size,
        DeviceSize {
            width: width as u32,
            height: height as u32,
        }
    );
    Ok(frame.rgba.as_chunks::<4>().0.to_vec())
}

#[test]
fn button_backdrop_with_scale_preserves_live_backdrop_and_expands() -> Result<()> {
    let px_buf = render_offscreen(160.0, 80.0, |_| {
        div().w_full().h_full().relative().bg(CANVAS_RED).child(
            div()
                .absolute()
                .left(px(40.0))
                .top(px(24.0))
                .child(Button::new("Go").style_with(|s, _| {
                    s.width = Length::from(px(80.0));
                    s.height = Length::from(px(32.0));
                    s.bg = Fill::Solid(TRANSPARENT);
                    s.border_width = px(0.0);
                    s.shadows = Rc::from([]);
                    s.transform = Rc::from([Transform::Scale(1.25, 1.25)]);
                    s.backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                            .with_cpu(live_red_probe())
                            .with_scale(1.25),
                    );
                })),
        )
    })?;

    // Far exterior pixel remains untouched red.
    assert_eq!(px_buf[2 * 160 + 2], [220, 40, 40, 255]);

    // Button interior pixel near left edge sampled live red canvas (not transparent/black group).
    assert_eq!(px_buf[40 * 160 + 44], [220, 130, 40, 255]);

    // Symmetric 1.25x expansion covers outer rim at x=34 (6px left of unscaled x=40).
    assert_eq!(px_buf[40 * 160 + 34], [220, 130, 40, 255]);
    Ok(())
}

#[test]
fn card_toolbar_segmented_switch_and_slider_render_backdrops_in_order() -> Result<()> {
    // 1. Card with and without backdrop.
    let card_with_backdrop = render_offscreen(160.0, 100.0, |_| {
        div().w_full().h_full().relative().bg(CANVAS_RED).child(
            div()
                .absolute()
                .left(px(20.0))
                .top(px(16.0))
                .w(px(120.0))
                .h(px(68.0))
                .child(
                    Card::new()
                        .w_full()
                        .h_full()
                        .style_with(|s, _| {
                            s.bg = Fill::Solid(TRANSPARENT);
                            s.border_width = px(0.0);
                            s.backdrop = Some(
                                SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                    .with_cpu(live_red_probe()),
                            );
                        })
                        .child(div().w(px(12.0)).h(px(12.0)).bg(rgb(0x0000ff))),
                ),
        )
    })?;
    // Interior card pixel sampled live canvas and ran backdrop filter.
    assert_eq!(card_with_backdrop[50 * 160 + 80], [220, 130, 40, 255]);
    // Foreground child painted AFTER backdrop remains crisp solid blue.
    assert_eq!(card_with_backdrop[36 * 160 + 40], [0, 0, 255, 255]);
    // Exterior remains untouched red.
    assert_eq!(card_with_backdrop[2 * 160 + 2], [220, 40, 40, 255]);

    let card_without_backdrop = render_offscreen(160.0, 100.0, |_| {
        div().w_full().h_full().relative().bg(CANVAS_RED).child(
            div()
                .absolute()
                .left(px(20.0))
                .top(px(16.0))
                .w(px(120.0))
                .h(px(68.0))
                .child(Card::new().style_with(|s, _| {
                    s.bg = Fill::Solid(TRANSPARENT);
                    s.border_width = px(0.0);
                    s.backdrop = None;
                })),
        )
    })?;
    assert_eq!(card_without_backdrop[50 * 160 + 80], [220, 40, 40, 255]);

    // 2. FloatingToolbar over live canvas.
    let toolbar_px = render_offscreen(200.0, 80.0, |cx| {
        let selected = cx.signal(0_usize);
        div().w_full().h_full().relative().bg(CANVAS_RED).child(
            div().absolute().left(px(20.0)).top(px(16.0)).child(
                FloatingToolbar::new(
                    selected,
                    [
                        ToolbarItem::new(0_usize, "A"),
                        ToolbarItem::new(1_usize, "B"),
                    ],
                )
                .style_with(|s| {
                    s.bg = Fill::Solid(TRANSPARENT);
                    s.border_width = px(0.0);
                    s.shadows = Rc::from([]);
                    s.backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                            .with_cpu(live_red_probe()),
                    );
                })
                .item_style_with(|item, _| {
                    item.bg = Fill::Solid(TRANSPARENT);
                }),
            ),
        )
    })?;
    // Inside toolbar padding edge (left=20, top=16) hits backdrop without hitting label glyph.
    assert_eq!(toolbar_px[18 * 200 + 22], [220, 130, 40, 255]);
    assert_eq!(toolbar_px[2 * 200 + 2], [220, 40, 40, 255]);

    // 3. Segmented: track backdrop (green +90) followed by indicator lens (blue +110).
    let seg_px = render_offscreen(200.0, 80.0, |cx| {
        let selected = cx.signal(SharedString::from("a"));
        div().w_full().h_full().relative().bg(CANVAS_RED).child(
            div().absolute().left(px(20.0)).top(px(20.0)).child(
                Segmented::new([Segment::new("a", ""), Segment::new("b", "")], selected)
                    .style_with(|s| {
                        s.width = Length::from(px(160.0));
                        s.height = Length::from(px(40.0));
                        s.padding_x = px(4.0);
                        s.padding_y = px(4.0);
                        s.bg = Fill::Solid(TRANSPARENT);
                        s.border_width = px(0.0);
                        s.indicator_bg = Fill::Solid(TRANSPARENT);
                        s.indicator_shadows = Rc::from([]);
                        s.sliding_indicator = true;
                        s.backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                .with_cpu(live_red_probe()),
                        );
                        s.indicator_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                .with_cpu(stacked_lens_probe()),
                        );
                    })
                    .item_style_with(|item, _| {
                        item.bg = TRANSPARENT;
                    }),
            ),
        )
    })?;
    // Selected left half (x=60, y=40): track backdrop + indicator lens both executed.
    assert_eq!(seg_px[40 * 200 + 60], [220, 130, 150, 255]);
    // Unselected right half (x=140, y=40): only track backdrop executed.
    assert_eq!(seg_px[40 * 200 + 140], [220, 130, 40, 255]);

    // 4. Switch: track backdrop then thumb backdrop.
    let switch_px =
        render_offscreen(120.0, 80.0, |cx| {
            let checked = cx.signal(false);
            div().w_full().h_full().relative().bg(CANVAS_RED).child(
                div().absolute().left(px(20.0)).top(px(26.0)).child(
                    Switch::new(checked).style_with(|s, _| {
                        s.track_width = px(56.0);
                        s.track_height = px(28.0);
                        s.track_padding_x = px(2.0);
                        s.track_padding_y = px(2.0);
                        s.track_border_width = px(0.0);
                        s.track_bg = Fill::Solid(TRANSPARENT);
                        s.thumb_bg = Fill::Solid(TRANSPARENT);
                        s.thumb_shadows = Rc::from([]);
                        s.track_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                .with_cpu(live_red_probe()),
                        );
                        s.thumb_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                .with_cpu(stacked_lens_probe()),
                        );
                    }),
                ),
            )
        })?;
    // Thumb on left side (x=34, y=40): track + thumb both applied.
    assert_eq!(switch_px[40 * 120 + 34], [220, 130, 150, 255]);
    // Track right half (x=66, y=40): only track backdrop applied.
    assert_eq!(switch_px[40 * 120 + 66], [220, 130, 40, 255]);

    // 5. Slider: thumb_backdrop applied over live canvas.
    let slider_px = render_offscreen(160.0, 80.0, |cx| {
        let val = cx.signal(50.0_f64);
        div().w_full().h_full().relative().bg(CANVAS_RED).child(
            div().absolute().left(px(20.0)).top(px(24.0)).child(
                Slider::new(val)
                    .range(SliderRange::new(0.0, 100.0, None).unwrap())
                    .style_with(|s, _| {
                        s.width = Length::from(px(120.0));
                        s.height = Length::from(px(32.0));
                        s.track_bg = Fill::Solid(TRANSPARENT);
                        s.fill_bg = Fill::Solid(TRANSPARENT);
                        s.thumb_width = px(24.0);
                        s.thumb_height = px(24.0);
                        s.thumb_bg = Fill::Solid(TRANSPARENT);
                        s.thumb_border_width = px(0.0);
                        s.thumb_shadows = Rc::from([]);
                        s.thumb_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                .with_cpu(live_red_probe()),
                        );
                    }),
            ),
        )
    })?;
    // Center thumb pixel at (80, 40) sampled live red canvas and applied thumb_backdrop.
    assert_eq!(slider_px[40 * 160 + 80], [220, 130, 40, 255]);
    // Pixel away from thumb along track remains untouched red.
    assert_eq!(slider_px[40 * 160 + 30], [220, 40, 40, 255]);

    Ok(())
}

#[test]
fn liquid_glass_springs_animate_and_settle_to_idle() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: solor::layout::Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let mut ui = Ui::new();
    let sw_val = ui.context().signal(false);
    let sl_val = ui.context().signal(25.0_f64);
    let seg_val = ui.context().signal(SharedString::from("a"));

    let view = ui.mount(component(move |_| {
        div()
            .w(px(320.0))
            .h(px(260.0))
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .child(Button::new("Tap").style_with(|s, _| {
                s.backdrop = Some(
                    SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                        .with_cpu(live_red_probe())
                        .with_motion(BackdropMotion::jelly()),
                );
            }))
            .child(Switch::new(sw_val).style_with(|s, _| {
                s.thumb_lens_backdrop = Some(
                    SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                        .with_cpu(stacked_lens_probe())
                        .with_scale(1.55),
                );
            }))
            .child(Slider::new(sl_val).style_with(|s, _| {
                s.inset_thumb = true;
                s.thumb_lens_backdrop = Some(
                    SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                        .with_cpu(stacked_lens_probe())
                        .with_scale(1.65),
                );
            }))
            .child(
                Segmented::new([Segment::new("a", "A"), Segment::new("b", "B")], seg_val)
                    .style_with(|s| {
                        s.sliding_indicator = true;
                        s.indicator_lens_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                .with_cpu(stacked_lens_probe()),
                        );
                    }),
            )
    }))?;

    let size = solor::layout::Size {
        width: px(320.0),
        height: px(260.0),
    };
    let step_and_check = |ui: &mut Ui, view, now: Duration| -> Result<bool> {
        ui.dispatch_frame(view, now)?;
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        let wants = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok(wants)
    };

    ui.flush()?;
    ui.layout(view, size)?;
    let init_frame = ui.record_frame(view)?;
    assert!(
        !init_frame.requests_animation_frame(),
        "settled widgets must request zero frames at rest"
    );
    ui.accept_pointer_frame(init_frame.into_pointer_frame())?;

    // Trigger spring motion across all four widgets simultaneously.
    ui.dispatch_pointer(view, Move(sample(40.0, 28.0)))?;
    ui.dispatch_pointer(view, Down(sample(40.0, 28.0), Primary))?;
    ui.dispatch_pointer(view, Up(sample(40.0, 28.0), Primary))?;
    ui.context().set(sw_val, true)?;
    ui.context().set(sl_val, 80.0)?;
    ui.context().set(seg_val, SharedString::from("b"))?;

    ui.flush()?;
    ui.layout(view, size)?;
    let active_frame = ui.record_frame(view)?;
    assert!(
        active_frame.requests_animation_frame(),
        "springs should wake animation frames immediately on state change"
    );
    ui.accept_pointer_frame(active_frame.into_pointer_frame())?;

    let mut settled = false;
    for i in 1..=150 {
        let now = Duration::from_millis(i * 16);
        if !step_and_check(&mut ui, view, now)? {
            settled = true;
            break;
        }
    }
    assert!(
        settled,
        "all spring-animated widgets must settle to idle within ~2.4s"
    );

    Ok(())
}

#[test]
fn glass_overlays_and_segmented_drag_animate_and_settle_cleanly() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(2),
            kind: PointerKind::Mouse,
            position: solor::layout::Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let mut ui = Ui::new();
    let dialog_open = ui.context().signal(false);
    let pop_open = ui.context().signal(false);
    let seg_val = ui.context().signal(SharedString::from("a"));

    let view = ui.mount(component(move |_| {
        let popover = Popover::new("Open", |_| div().w(px(120.0)).h(px(60.0)))
            .open(pop_open)
            .style_with(|s| {
                s.bg = Fill::Solid(TRANSPARENT);
                s.border_width = px(0.0);
                s.spring_motion = true;
                s.backdrop = Some(
                    SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4]).with_cpu(live_red_probe()),
                );
            });
        let menu = DropdownMenu::new("Menu", vec![MenuItem::action("Item", |_| Ok(()))])
            .style_with(|s| {
                s.bg = Fill::Solid(TRANSPARENT);
                s.border_width = px(0.0);
                s.spring_motion = true;
                s.backdrop = Some(
                    SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4]).with_cpu(live_red_probe()),
                );
            });
        let dialog = Dialog::new(dialog_open)
            .title("Glass")
            .body(|| div().h(px(32.0)))
            .style_with(|s| {
                s.surface_bg = Fill::Solid(TRANSPARENT);
                s.surface_border_width = px(0.0);
                s.spring_motion = true;
                s.surface_backdrop = Some(
                    SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4]).with_cpu(live_red_probe()),
                );
            });
        div()
            .w(px(400.0))
            .h(px(300.0))
            .relative()
            .bg(CANVAS_RED)
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .child(div().flex_row().gap(px(8.0)).child(popover).child(menu))
            .child(
                Segmented::new(
                    [
                        Segment::new("a", "Overview"),
                        Segment::new("b", "Optics"),
                        Segment::new("c", "Motion"),
                    ],
                    seg_val,
                )
                .w(px(240.0))
                .style_with(|s| {
                    s.sliding_indicator = true;
                    s.indicator_lens_backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                            .with_cpu(stacked_lens_probe()),
                    );
                }),
            )
            .child(dialog)
    }))?;

    let size = solor::layout::Size {
        width: px(400.0),
        height: px(300.0),
    };
    let step_frame = |ui: &mut Ui, view, now: Duration| -> Result<bool> {
        ui.dispatch_frame(view, now)?;
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        let wants = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok(wants)
    };

    ui.flush()?;
    ui.layout(view, size)?;
    let init = ui.record_frame(view)?;
    ui.accept_pointer_frame(init.into_pointer_frame())?;

    // Click middle tab ("Optics") normally first to confirm capture preserves taps.
    ui.dispatch_pointer(view, Down(sample(136.0, 74.0), Primary))?;
    ui.dispatch_pointer(view, Up(sample(136.0, 74.0), Primary))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let click_f = ui.record_frame(view)?;
    ui.accept_pointer_frame(click_f.into_pointer_frame())?;
    assert_eq!(ui.context().read(seg_val)?.as_str(), "b");

    // Drag Segmented horizontally from left tab ("Overview") across to right tab ("Motion").
    ui.dispatch_pointer(view, Down(sample(40.0, 74.0), Primary))?;
    ui.dispatch_pointer(view, Move(sample(140.0, 74.0)))?;
    ui.dispatch_pointer(view, Move(sample(220.0, 74.0)))?;
    ui.dispatch_pointer(view, Up(sample(220.0, 74.0), Primary))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let f = ui.record_frame(view)?;
    ui.accept_pointer_frame(f.into_pointer_frame())?;
    assert_eq!(ui.context().read(seg_val)?.as_str(), "c");

    let mut now_ms = 0_u64;
    let mut drag_settled = false;
    for _ in 0..120 {
        now_ms += 16;
        if !step_frame(&mut ui, view, Duration::from_millis(now_ms))? {
            drag_settled = true;
            break;
        }
    }
    assert!(drag_settled, "segmented drag must settle at target tab");

    // Click back across two tabs ("Motion" -> "Overview") and confirm single-pass settle.
    ui.dispatch_pointer(view, Down(sample(40.0, 74.0), Primary))?;
    ui.dispatch_pointer(view, Up(sample(40.0, 74.0), Primary))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let jump_f = ui.record_frame(view)?;
    assert!(jump_f.requests_animation_frame());
    ui.accept_pointer_frame(jump_f.into_pointer_frame())?;
    assert_eq!(ui.context().read(seg_val)?.as_str(), "a");
    let mut seg_settled = false;
    for _ in 0..120 {
        now_ms += 16;
        if !step_frame(&mut ui, view, Duration::from_millis(now_ms))? {
            seg_settled = true;
            break;
        }
    }
    assert!(seg_settled, "segmented multi-tab click must settle cleanly");

    // Open Popover + Dialog and confirm spring animations start active and settle cleanly.
    ui.context().set(pop_open, true)?;
    ui.context().set(dialog_open, true)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let open_frame = ui.record_frame(view)?;
    assert!(open_frame.requests_animation_frame());
    ui.accept_pointer_frame(open_frame.into_pointer_frame())?;

    let mut settled = false;
    for _ in 0..160 {
        now_ms += 16;
        if !step_frame(&mut ui, view, Duration::from_millis(now_ms))? {
            settled = true;
            break;
        }
    }
    assert!(
        settled,
        "glass overlays and segmented lens must settle to idle"
    );
    Ok(())
}

#[test]
fn navigation_bar_dual_glass_tap_drag_and_settle() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(3),
            kind: PointerKind::Mouse,
            position: solor::layout::Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let mut ui = Ui::new();
    let nav_idx = ui.context().signal(0_usize);
    let view = ui.mount(component(move |_| {
        let bar = NavigationBar::new(
            nav_idx,
            [
                NavigationBarItem::new(0_usize, "Showcase"),
                NavigationBarItem::new(1_usize, "Controls"),
                NavigationBarItem::new(2_usize, "Overlays"),
                NavigationBarItem::new(3_usize, "Hierarchy"),
            ],
        )
        .w(px(360.0))
        .style_with(|s| {
            s.height = px(58.0);
            s.padding_x = px(5.0);
            s.padding_y = px(4.0);
            s.gap = px(4.0);
            s.radius = px(999.0);
            s.bg = Fill::Solid(TRANSPARENT);
            s.border_width = px(0.0);
            s.sliding_indicator = true;
            s.indicator_bg = Fill::Solid(solor::Rgba::new(255, 255, 255, 236));
            s.backdrop =
                Some(SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4]).with_cpu(live_red_probe()));
            s.indicator_lens_backdrop = Some(
                SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4]).with_cpu(stacked_lens_probe()),
            );
        });
        div()
            .w(px(400.0))
            .h(px(140.0))
            .bg(CANVAS_RED)
            .p(px(16.0))
            .child(bar)
    }))?;

    let size = solor::layout::Size {
        width: px(400.0),
        height: px(140.0),
    };
    let step_frame = |ui: &mut Ui, view, now: Duration| -> Result<bool> {
        ui.dispatch_frame(view, now)?;
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        let wants = frame.requests_animation_frame();
        ui.accept_pointer_frame(frame.into_pointer_frame())?;
        Ok(wants)
    };

    ui.flush()?;
    ui.layout(view, size)?;
    let init = ui.record_frame(view)?;
    ui.accept_pointer_frame(init.into_pointer_frame())?;

    // Normal tap on item 1 ("Controls").
    ui.dispatch_pointer(view, Down(sample(145.0, 44.0), Primary))?;
    ui.dispatch_pointer(view, Up(sample(145.0, 44.0), Primary))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let tap_f = ui.record_frame(view)?;
    assert!(tap_f.requests_animation_frame());
    ui.accept_pointer_frame(tap_f.into_pointer_frame())?;
    assert_eq!(*ui.context().read(nav_idx)?, 1);

    let mut now_ms = 0_u64;
    let mut tap_settled = false;
    for _ in 0..120 {
        now_ms += 16;
        if !step_frame(&mut ui, view, Duration::from_millis(now_ms))? {
            tap_settled = true;
            break;
        }
    }
    assert!(tap_settled, "navigation bar tap must settle cleanly");

    // Drag across from item 0 ("Showcase") to item 3 ("Hierarchy").
    ui.dispatch_pointer(view, Down(sample(60.0, 44.0), Primary))?;
    ui.dispatch_pointer(view, Move(sample(190.0, 44.0)))?;
    ui.dispatch_pointer(view, Move(sample(330.0, 44.0)))?;
    ui.dispatch_pointer(view, Up(sample(330.0, 44.0), Primary))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let drag_f = ui.record_frame(view)?;
    ui.accept_pointer_frame(drag_f.into_pointer_frame())?;
    assert_eq!(*ui.context().read(nav_idx)?, 3);

    let mut drag_settled = false;
    for _ in 0..120 {
        now_ms += 16;
        if !step_frame(&mut ui, view, Duration::from_millis(now_ms))? {
            drag_settled = true;
            break;
        }
    }
    assert!(drag_settled, "navigation bar drag must settle cleanly");
    Ok(())
}

#[test]
fn slider_glass_lens_drag_advances_monotonically_without_sawtooth_jitter() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(4),
            kind: PointerKind::Mouse,
            position: solor::layout::Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    fn lens_center_x(draws: &[solor::Draw]) -> Option<f32> {
        draws.iter().rev().find_map(|d| match d {
            solor::Draw::BackdropEffect { origin, size, .. } => {
                Some(origin.x.get() + size.width.get() * 0.5)
            }
            _ => None,
        })
    }

    let mut ui = Ui::new();
    let val = ui.context().signal(25.0_f64);
    let view = ui.mount(component(move |_| {
        div()
            .w(px(280.0))
            .h(px(80.0))
            .bg(CANVAS_RED)
            .p(px(20.0))
            .child(
                Slider::new(val)
                    .w(px(240.0))
                    .range(SliderRange::new(0.0, 100.0, Some(1.0)).unwrap())
                    .style_with(|s, _| {
                        s.height = Length::from(px(36.0));
                        s.track_height = px(8.0);
                        s.inset_thumb = true;
                        s.thumb_width = px(34.0);
                        s.thumb_height = px(18.0);
                        s.thumb_lens_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                .with_cpu(stacked_lens_probe())
                                .with_scale(1.65),
                        );
                    }),
            )
    }))?;

    let size = solor::layout::Size {
        width: px(280.0),
        height: px(80.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let init = ui.record_frame(view)?;
    ui.accept_pointer_frame(init.into_pointer_frame())?;

    ui.dispatch_pointer(view, Down(sample(80.0, 38.0), Primary))?;
    let mut now_ms = 0_u64;
    let mut prev_cx = 80.0_f32;
    let mut saw_lens = false;

    for target_x in [105.0_f32, 130.0, 155.0, 180.0, 205.0] {
        let had_lens = saw_lens;
        ui.dispatch_pointer(view, Move(sample(target_x, 38.0)))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let move_frame = ui.record_frame(view)?;
        if let Some(cx) = lens_center_x(move_frame.draws()) {
            saw_lens = true;
            assert!(
                cx >= prev_cx - 0.01,
                "move frame thumb center ({cx}) snapped backward below previous ({prev_cx})"
            );
            if had_lens {
                assert!(
                    cx >= prev_cx + 10.0,
                    "move frame thumb center ({cx}) lagged behind pointer jump from {prev_cx}"
                );
            }
            prev_cx = cx;
        }
        ui.accept_pointer_frame(move_frame.into_pointer_frame())?;

        for _ in 0..2 {
            now_ms += 16;
            ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
            ui.flush()?;
            ui.layout(view, size)?;
            let tick_frame = ui.record_frame(view)?;
            if let Some(cx) = lens_center_x(tick_frame.draws()) {
                saw_lens = true;
                assert!(
                    cx >= prev_cx - 0.01,
                    "tick frame thumb center ({cx}) snapped backward below previous ({prev_cx})"
                );
                prev_cx = cx;
            }
            ui.accept_pointer_frame(tick_frame.into_pointer_frame())?;
        }
    }

    assert!(saw_lens, "expected glass lens BackdropEffect during drag");
    ui.dispatch_pointer(view, Up(sample(205.0, 38.0), Primary))?;

    let mut settled = false;
    for _ in 0..120 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        let wants = f.requests_animation_frame();
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            settled = true;
            break;
        }
    }
    assert!(settled, "slider lens must settle cleanly after release");
    assert!(*ui.context().read(val)? > 70.0);
    Ok(())
}

#[test]
fn glass_button_rubber_band_pull_stretches_and_outside_release_cancels_click() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: solor::layout::Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    fn record_light(params: [f32; 4], x: f32, y: f32, glow: f32) -> [f32; 4] {
        [params[0], x, y, glow]
    }

    fn backdrop_rect(draws: &[solor::Draw]) -> Option<(f32, f32, f32, f32, f32)> {
        draws.iter().find_map(|d| match d {
            solor::Draw::BackdropEffect {
                origin,
                size,
                params,
                ..
            } => Some((
                origin.x.get(),
                origin.y.get(),
                size.width.get(),
                size.height.get(),
                params[3],
            )),
            _ => None,
        })
    }

    let clicks = Rc::new(Cell::new(0_usize));
    let mut ui = Ui::new();
    let view = ui.mount({
        let clicks = Rc::clone(&clicks);
        component(move |_| {
            let clicks = Rc::clone(&clicks);
            div()
                .w(px(280.0))
                .h(px(140.0))
                .bg(CANVAS_RED)
                .p(px(20.0))
                .child(
                    Button::new("Pull")
                        .style_with(|s, _| {
                            s.backdrop = Some(
                                SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                    .with_cpu(live_red_probe())
                                    .with_motion(BackdropMotion::jelly())
                                    .with_light_params(record_light),
                            );
                        })
                        .on_press(move |_| {
                            clicks.set(clicks.get() + 1);
                            Ok(())
                        }),
                )
        })
    })?;

    let size = solor::layout::Size {
        width: px(280.0),
        height: px(140.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let init = ui.record_frame(view)?;
    let (rest_x, _rest_y, rest_w, _rest_h, rest_glow) =
        backdrop_rect(init.draws()).expect("resting button backdrop");
    assert_eq!(rest_glow, 0.0);
    ui.accept_pointer_frame(init.into_pointer_frame())?;

    // Press inside button and drag far outside; verify pull offset + press glow activate.
    ui.dispatch_pointer(view, Down(sample(40.0, 36.0), Primary))?;
    ui.dispatch_pointer(view, Move(sample(210.0, 110.0)))?;
    let mut now_ms = 0_u64;
    let mut pulled_rect = None;
    for _ in 0..8 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        pulled_rect = backdrop_rect(f.draws());
        ui.accept_pointer_frame(f.into_pointer_frame())?;
    }
    let (pull_x, _pull_y, pull_w, _pull_h, pull_glow) = pulled_rect.expect("pulled backdrop");
    assert!(
        pull_x > rest_x + 2.0,
        "rubber-band drag should pull backdrop rightward ({pull_x} vs rest {rest_x})"
    );
    assert!(
        pull_w > rest_w + 1.0,
        "gel pull + press swell should widen button backdrop ({pull_w} vs rest {rest_w})"
    );
    assert!(
        pull_glow > 0.1,
        "held glass button should brighten press light ({pull_glow})"
    );

    // Releasing outside button cancels activation and springs back cleanly to rest.
    ui.dispatch_pointer(view, Up(sample(210.0, 110.0), Primary))?;
    assert_eq!(
        clicks.get(),
        0,
        "releasing dragged glass button outside bounds must not fire click"
    );

    let mut settled = false;
    let mut final_rect = None;
    for _ in 0..160 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        final_rect = backdrop_rect(f.draws());
        let wants = f.requests_animation_frame();
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            settled = true;
            break;
        }
    }
    assert!(settled, "button pull spring must settle after release");
    let (end_x, _, _, _, end_glow) = final_rect.expect("settled backdrop");
    assert!(
        (end_x - rest_x).abs() < 0.1,
        "pull offset should return to rest"
    );
    assert!(end_glow < 0.01, "press light should fade back to zero");

    // Normal press + release inside bounds activates `on_press`.
    ui.dispatch_pointer(view, Down(sample(40.0, 36.0), Primary))?;
    ui.dispatch_pointer(view, Up(sample(40.0, 36.0), Primary))?;
    assert_eq!(clicks.get(), 1);
    Ok(())
}

#[test]
fn glass_button_press_motion_aligns_quick_tap_pulse_uniform_attack_and_held_pull() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Touch,
            position: solor::layout::Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    fn record_light(params: [f32; 4], x: f32, y: f32, glow: f32) -> [f32; 4] {
        [params[0], x, y, glow]
    }

    fn backdrop_pose(draws: &[solor::Draw]) -> Option<(f32, f32, f32, f32, f32)> {
        draws.iter().find_map(|d| match d {
            solor::Draw::BackdropEffect {
                origin,
                size,
                params,
                ..
            } => Some((
                origin.x.get(),
                origin.y.get(),
                size.width.get(),
                size.height.get(),
                params[3],
            )),
            _ => None,
        })
    }

    fn label_alpha(draws: &[solor::Draw]) -> Option<u8> {
        draws.iter().find_map(|d| match d {
            solor::Draw::Text {
                color: solor::Ink::Solid(c),
                ..
            } => Some(c.alpha),
            solor::Draw::Group { draws, .. } => label_alpha(draws),
            _ => None,
        })
    }

    let clicks = Rc::new(Cell::new(0_usize));
    let mut ui = Ui::new();
    let view = ui.mount({
        let clicks = Rc::clone(&clicks);
        component(move |_| {
            let clicks = Rc::clone(&clicks);
            div()
                .w(px(300.0))
                .h(px(160.0))
                .bg(CANVAS_RED)
                .p(px(24.0))
                .child(
                    Button::new("Regular")
                        .style_with(|s, st| {
                            s.label_color =
                                solor::Rgba::new(15, 23, 42, if st.pressed { 143 } else { 255 });
                            s.backdrop = Some(
                                SurfaceBackdrop::new(PASS_THROUGH_WGSL, [0.0; 4])
                                    .with_cpu(live_red_probe())
                                    .with_motion(BackdropMotion::jelly())
                                    .with_light_params(record_light),
                            );
                        })
                        .on_press(move |_| {
                            clicks.set(clicks.get() + 1);
                            Ok(())
                        }),
                )
        })
    })?;

    let size = solor::layout::Size {
        width: px(300.0),
        height: px(160.0),
    };
    ui.flush()?;
    ui.layout(view, size)?;
    let init = ui.record_frame(view)?;
    let (_rx, _ry, rest_w, rest_h, rest_glow) =
        backdrop_pose(init.draws()).expect("resting button backdrop");
    assert_eq!(rest_glow, 0.0);
    assert_eq!(label_alpha(init.draws()), Some(255));
    ui.accept_pointer_frame(init.into_pointer_frame())?;

    let step_frame = |ui: &mut Ui, now_ms: u64| -> Result<(f32, f32, f32, u8, bool)> {
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        let (_, _, w, h, glow) = backdrop_pose(f.draws()).expect("button backdrop");
        let alpha = label_alpha(f.draws()).expect("button label");
        let wants = f.requests_animation_frame();
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        Ok((w / rest_w, h / rest_h, glow, alpha, wants))
    };

    // 1. Instant 16 ms quick tap still commits to a full ~95 ms press bloom & glow impulse.
    let mut now_ms = 16_u64;
    ui.dispatch_pointer(view, Down(sample(64.0, 44.0), Primary))?;
    let _ = step_frame(&mut ui, now_ms)?;
    ui.dispatch_pointer(view, Up(sample(64.0, 44.0), Primary))?;
    assert_eq!(clicks.get(), 1);

    let mut peak_tap_sx = 1.0_f32;
    let mut peak_tap_glow = 0.0_f32;
    for _ in 0..8 {
        now_ms += 16;
        let (sx, _sy, glow, _alpha, _) = step_frame(&mut ui, now_ms)?;
        peak_tap_sx = peak_tap_sx.max(sx);
        peak_tap_glow = peak_tap_glow.max(glow);
    }
    assert!(
        peak_tap_sx >= 1.14,
        "16ms quick tap must still bloom to >= 75% of press swell (got sx={peak_tap_sx:.3})"
    );
    assert!(
        peak_tap_glow >= 0.72,
        "16ms quick tap must reach full shimmer pulse (got glow={peak_tap_glow:.3})"
    );
    for _ in 0..80 {
        now_ms += 16;
        let (_, _, _, _, wants) = step_frame(&mut ui, now_ms)?;
        if !wants {
            break;
        }
    }

    // 2. Center press-and-hold attacks uniformly within ~96 ms without vertical Jell-O ballooning,
    //    and retains full press swell + translucent label even when dragged 40 px outside layout bounds.
    ui.dispatch_pointer(
        view,
        Down(sample(24.0 + rest_w * 0.5, 24.0 + rest_h * 0.5), Primary),
    )?;
    ui.flush()?;
    let mut sx_at_96ms = 1.0_f32;
    let mut sy_at_96ms = 1.0_f32;
    for i in 0..6 {
        now_ms += 16;
        let (sx, sy, _, _, _) = step_frame(&mut ui, now_ms)?;
        if i == 5 {
            sx_at_96ms = sx;
            sy_at_96ms = sy;
        }
    }
    assert!(
        sx_at_96ms >= 1.155,
        "press attack should reach >= 85% of 1.185x swell within ~96ms (got sx={sx_at_96ms:.3})"
    );
    assert!(
        (sx_at_96ms - sy_at_96ms).abs() < 0.015,
        "center press attack must swell uniformly without hover Y ballooning (sx={sx_at_96ms:.3}, sy={sy_at_96ms:.3})"
    );

    // Drag outside layout bounds while still holding: must NOT deflate mid-pull or snap text back to 255.
    ui.dispatch_pointer(view, Move(sample(24.0 + rest_w + 42.0, 44.0)))?;
    let mut out_sx = 1.0_f32;
    let mut out_glow = 0.0_f32;
    let mut out_alpha = 255_u8;
    for _ in 0..6 {
        now_ms += 16;
        let (sx, _sy, glow, alpha, _) = step_frame(&mut ui, now_ms)?;
        out_sx = sx;
        out_glow = glow;
        out_alpha = alpha;
    }
    assert!(
        out_sx >= 1.16,
        "held drag outside layout box must retain press swell (got sx={out_sx:.3})"
    );
    assert!(
        out_glow >= 0.80,
        "held drag outside layout box must retain active shimmer (got glow={out_glow:.3})"
    );
    assert!(
        out_alpha <= 155,
        "held drag outside layout box must retain translucent pressed label (got alpha={out_alpha})"
    );

    // Release outside cancels click; glow decays smoothly below 0.08 within ~240 ms (15 frames) with zero oscillation.
    ui.dispatch_pointer(view, Up(sample(24.0 + rest_w + 42.0, 44.0), Primary))?;
    assert_eq!(clicks.get(), 1);
    let mut prev_glow = out_glow;
    let mut glow_at_240ms = 1.0_f32;
    for i in 0..15 {
        now_ms += 16;
        let (_, _, glow, _, _) = step_frame(&mut ui, now_ms)?;
        assert!(
            glow <= prev_glow + 1e-4,
            "release shimmer must decay monotonically without rebound flash ({glow:.4} > {prev_glow:.4})"
        );
        prev_glow = glow;
        if i == 14 {
            glow_at_240ms = glow;
        }
    }
    assert!(
        glow_at_240ms < 0.08,
        "press shimmer must decay cleanly within ~240ms of release (got glow={glow_at_240ms:.3})"
    );
    Ok(())
}

#[test]
fn glass_dialog_and_popover_keep_alive_during_exit_and_interrupt_cleanly() -> Result<()> {
    fn encode_fade(params: [f32; 4], fade: f32) -> [f32; 4] {
        [params[0], params[1], params[2], fade]
    }

    fn backdrop_size_and_fade(draws: &[solor::Draw]) -> Option<(f32, f32, f32)> {
        draws.iter().rev().find_map(|d| match d {
            solor::Draw::BackdropEffect { size, params, .. } => {
                Some((size.width.get(), size.height.get(), params[3]))
            }
            _ => None,
        })
    }

    let size = solor::layout::Size {
        width: px(360.0),
        height: px(280.0),
    };

    // 1. Glass Dialog keeps alive during exit spring, reverses on interrupt, and unmounts at rest.
    let mut ui = Ui::new();
    let dlg_open = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(CANVAS_RED).child(
            Dialog::new(dlg_open).title("Glass Dialog").style_with(|s| {
                s.spring_motion = true;
                s.surface_backdrop = Some(
                    SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                        .with_cpu(live_red_probe())
                        .with_fade_params(encode_fade),
                );
            }),
        )
    }))?;

    let mut now_ms = 0_u64;
    ui.flush()?;
    ui.layout(view, size)?;
    let f0 = ui.record_frame(view)?;
    ui.accept_pointer_frame(f0.into_pointer_frame())?;
    let mut open_settled_rect = None;
    for _ in 0..80 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        open_settled_rect = backdrop_size_and_fade(f.draws());
        let wants = f.requests_animation_frame();
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            break;
        }
    }
    assert!(
        open_settled_rect.is_some(),
        "open glass dialog should render its BackdropEffect once settled"
    );

    // Begin exit: overlay stays mounted for exit spring frames and supports mid-exit reopen.
    ui.context().set(dlg_open, false)?;
    ui.flush()?;
    ui.layout(view, size)?;
    let closing_first = ui.record_frame(view)?;
    assert!(
        backdrop_size_and_fade(closing_first.draws()).is_some(),
        "glass dialog must remain mounted while exit animation starts"
    );
    ui.accept_pointer_frame(closing_first.into_pointer_frame())?;
    for _ in 0..4 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        ui.accept_pointer_frame(f.into_pointer_frame())?;
    }
    now_ms += 16;
    ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let mid_close = ui.record_frame(view)?;
    let (mid_w, _, mid_fade) =
        backdrop_size_and_fade(mid_close.draws()).expect("mid-exit backdrop");
    let (open_w, _, _) = open_settled_rect.unwrap();
    assert!(
        mid_fade < 0.95 && mid_w < open_w,
        "dialog scale ({mid_w} vs {open_w}) and fade ({mid_fade}) should decrease during exit"
    );
    ui.accept_pointer_frame(mid_close.into_pointer_frame())?;

    // Interrupt close by reopening: stays mounted and fades back to 1.0 cleanly.
    ui.context().set(dlg_open, true)?;
    let mut reopened = false;
    for _ in 0..80 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        let wants = f.requests_animation_frame();
        let rect = backdrop_size_and_fade(f.draws());
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            reopened = rect.is_some_and(|(_, _, a)| a > 0.98);
            break;
        }
    }
    assert!(
        reopened,
        "reopening mid-exit should settle smoothly back to open"
    );

    // Close completely and assert clean unmount.
    ui.context().set(dlg_open, false)?;
    let mut unmounted = false;
    for _ in 0..80 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, size)?;
        let f = ui.record_frame(view)?;
        let wants = f.requests_animation_frame();
        let rect = backdrop_size_and_fade(f.draws());
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if rect.is_none() && !wants {
            unmounted = true;
            break;
        }
    }
    assert!(
        unmounted,
        "glass dialog must unmount cleanly after exit finishes"
    );

    // 2. Glass Popover keeps alive during exit and unmounts cleanly once settled.
    let pop_open = ui.context().signal(true);
    let pop_view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(CANVAS_RED).p(px(20.0)).child(
            Popover::new("Trigger", |_| div().w(px(120.0)).h(px(60.0)))
                .open(pop_open)
                .style_with(|s| {
                    s.spring_motion = true;
                    s.backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                            .with_cpu(live_red_probe())
                            .with_fade_params(encode_fade),
                    );
                }),
        )
    }))?;

    let mut now_ms = 0_u64;
    ui.flush()?;
    ui.layout(pop_view, size)?;
    let p0 = ui.record_frame(pop_view)?;
    ui.accept_pointer_frame(p0.into_pointer_frame())?;
    for _ in 0..80 {
        now_ms += 16;
        ui.dispatch_frame(pop_view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(pop_view, size)?;
        let f = ui.record_frame(pop_view)?;
        let wants = f.requests_animation_frame();
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            break;
        }
    }

    ui.context().set(pop_open, false)?;
    ui.flush()?;
    ui.layout(pop_view, size)?;
    let pop_closing = ui.record_frame(pop_view)?;
    assert!(
        backdrop_size_and_fade(pop_closing.draws()).is_some(),
        "glass popover must remain mounted during exit animation"
    );
    ui.accept_pointer_frame(pop_closing.into_pointer_frame())?;

    let mut pop_unmounted = false;
    for _ in 0..80 {
        now_ms += 16;
        ui.dispatch_frame(pop_view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(pop_view, size)?;
        let f = ui.record_frame(pop_view)?;
        let wants = f.requests_animation_frame();
        let rect = backdrop_size_and_fade(f.draws());
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if rect.is_none() && !wants {
            pop_unmounted = true;
            break;
        }
    }
    assert!(
        pop_unmounted,
        "glass popover must unmount cleanly once exit finishes"
    );

    // 3. Non-glass Dialog continues to unmount immediately without exit delay.
    let plain_open = ui.context().signal(true);
    let plain_view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .child(Dialog::new(plain_open).title("Plain Dialog"))
    }))?;
    ui.flush()?;
    ui.layout(plain_view, size)?;
    assert!(
        ui.semantic_tree(plain_view)?
            .nodes
            .values()
            .any(|n| n.role == Role::Dialog)
    );
    ui.context().set(plain_open, false)?;
    ui.flush()?;
    ui.layout(plain_view, size)?;
    assert!(
        !ui.semantic_tree(plain_view)?
            .nodes
            .values()
            .any(|n| n.role == Role::Dialog),
        "non-glass dialog should unmount immediately when open becomes false"
    );

    // 4. Dialog with surface_backdrop but explicit spring_motion = false also unmounts immediately.
    let linear_open = ui.context().signal(true);
    let linear_view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(CANVAS_RED).child(
            Dialog::new(linear_open)
                .title("Linear Backdrop Dialog")
                .style_with(|s| {
                    s.spring_motion = false;
                    s.surface_backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                            .with_cpu(live_red_probe()),
                    );
                }),
        )
    }))?;
    ui.flush()?;
    ui.layout(linear_view, size)?;
    assert!(
        ui.semantic_tree(linear_view)?
            .nodes
            .values()
            .any(|n| n.role == Role::Dialog)
    );
    ui.context().set(linear_open, false)?;
    ui.flush()?;
    ui.layout(linear_view, size)?;
    assert!(
        !ui.semantic_tree(linear_view)?
            .nodes
            .values()
            .any(|n| n.role == Role::Dialog),
        "dialog with spring_motion=false must unmount immediately even when surface_backdrop is set"
    );
    Ok(())
}

#[test]
fn glass_popover_morph_menu_grow_and_dropdown_stretch_animate_from_trigger_bounds() -> Result<()> {
    fn encode_fade(params: [f32; 4], fade: f32) -> [f32; 4] {
        [params[0], params[1], params[2], fade]
    }

    fn collect_backdrops(draws: &[solor::Draw]) -> Vec<(f32, f32, f32, f32, f32)> {
        draws
            .iter()
            .filter_map(|d| match d {
                solor::Draw::BackdropEffect {
                    origin,
                    size,
                    params,
                    ..
                } => Some((
                    origin.x.get(),
                    origin.y.get(),
                    size.width.get(),
                    size.height.get(),
                    params[3],
                )),
                _ => None,
            })
            .collect()
    }

    fn glass_backdrop() -> SurfaceBackdrop {
        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
            .with_cpu(live_red_probe())
            .with_fade_params(encode_fade)
    }

    let viewport = solor::layout::Size {
        width: px(420.0),
        height: px(360.0),
    };

    // 1. Popover (Morph): starts at trigger box, hands off trigger visibility, shrinks back on close,
    //    and interrupts mid-close without unmounting.
    let mut ui = Ui::new();
    let pop_open = ui.context().signal(false);
    let pop_view = ui.mount(component(move |_| {
        div().w_full().h_full().bg(CANVAS_RED).p(px(24.0)).child(
            Popover::new("Inspect", |_| div().w(px(180.0)).h(px(120.0)))
                .open(pop_open)
                .style_with(|s| {
                    s.spring_motion = true;
                    s.backdrop = Some(glass_backdrop());
                }),
        )
    }))?;

    let mut now_ms = 0_u64;
    ui.flush()?;
    ui.layout(pop_view, viewport)?;
    let closed_frame = ui.record_frame(pop_view)?;
    ui.accept_pointer_frame(closed_frame.into_pointer_frame())?;
    let btn_node = ui
        .semantic_tree(pop_view)?
        .nodes
        .values()
        .find(|n| n.role == Role::Button)
        .and_then(|n| n.bounds)
        .expect("trigger button bounds");
    let trig_rect = (
        btn_node.origin.x.get(),
        btn_node.origin.y.get(),
        btn_node.size.width.get(),
        btn_node.size.height.get(),
    );

    // Open Popover -> frame 0 overlay morph starts right around trigger box, NOT settled below.
    ui.context().set(pop_open, true)?;
    ui.flush()?;
    ui.layout(pop_view, viewport)?;
    let f_open0 = ui.record_frame(pop_view)?;
    let b_open0 = collect_backdrops(f_open0.draws());
    let first_pop = *b_open0
        .last()
        .expect("popover backdrop must be emitted on open frame 0");
    assert!(
        (first_pop.1 - trig_rect.1).abs() < 24.0 && first_pop.3 < 100.0,
        "popover Morph frame 0 should launch near trigger rect {trig_rect:?}, got {first_pop:?}"
    );
    ui.accept_pointer_frame(f_open0.into_pointer_frame())?;

    let mut settled_pop = first_pop;
    for _ in 0..90 {
        now_ms += 16;
        ui.dispatch_frame(pop_view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(pop_view, viewport)?;
        let f = ui.record_frame(pop_view)?;
        let wants = f.requests_animation_frame();
        let backs = collect_backdrops(f.draws());
        if let Some(last) = backs.last().copied() {
            settled_pop = last;
        }
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            break;
        }
    }
    assert!(
        settled_pop.1 >= trig_rect.1 + trig_rect.3 && settled_pop.3 >= 115.0,
        "popover Morph should settle at full panel below trigger {trig_rect:?}, got {settled_pop:?}"
    );

    // Close and interrupt mid-flight after 4 frames -> must stay alive and expand back out.
    ui.context().set(pop_open, false)?;
    ui.flush()?;
    ui.layout(pop_view, viewport)?;
    let f_close0 = ui.record_frame(pop_view)?;
    ui.accept_pointer_frame(f_close0.into_pointer_frame())?;
    let mut mid_close = settled_pop;
    for _ in 0..6 {
        now_ms += 16;
        ui.dispatch_frame(pop_view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(pop_view, viewport)?;
        let f = ui.record_frame(pop_view)?;
        mid_close = *collect_backdrops(f.draws())
            .last()
            .expect("popover keeps alive mid-close");
        ui.accept_pointer_frame(f.into_pointer_frame())?;
    }
    assert!(
        mid_close.1 < settled_pop.1 && mid_close.3 < settled_pop.3,
        "closing popover Morph should move & shrink back toward trigger: mid={mid_close:?}, settled={settled_pop:?}"
    );

    ui.context().set(pop_open, true)?;
    ui.flush()?;
    ui.layout(pop_view, viewport)?;
    let f_reopen = ui.record_frame(pop_view)?;
    ui.accept_pointer_frame(f_reopen.into_pointer_frame())?;
    for _ in 0..90 {
        now_ms += 16;
        ui.dispatch_frame(pop_view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(pop_view, viewport)?;
        let f = ui.record_frame(pop_view)?;
        let wants = f.requests_animation_frame();
        if let Some(last) = collect_backdrops(f.draws()).last().copied() {
            settled_pop = last;
        }
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            break;
        }
    }
    assert!(
        settled_pop.3 >= 115.0,
        "mid-close interrupted popover should settle cleanly back at full panel"
    );

    // Full close -> shrinks back and unmounts cleanly.
    ui.context().set(pop_open, false)?;
    ui.flush()?;
    ui.layout(pop_view, viewport)?;
    let f_close_full = ui.record_frame(pop_view)?;
    ui.accept_pointer_frame(f_close_full.into_pointer_frame())?;
    let mut pop_unmounted = false;
    for _ in 0..90 {
        now_ms += 16;
        ui.dispatch_frame(pop_view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(pop_view, viewport)?;
        let f = ui.record_frame(pop_view)?;
        let wants = f.requests_animation_frame();
        let has_dialog = ui
            .semantic_tree(pop_view)?
            .nodes
            .values()
            .any(|n| n.role == Role::Dialog);
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !has_dialog && !wants {
            pop_unmounted = true;
            break;
        }
    }
    assert!(
        pop_unmounted,
        "popover Morph should unmount cleanly once close settles"
    );

    // 2. DropdownMenu::variant("menu") (Grow) and DropdownMenu default (Stretch).
    for is_grow in [true, false] {
        let menu_open = ui.context().signal(false);
        let menu_view = ui.mount(component(move |_| {
            let mut m = DropdownMenu::new(
                "Menu Trigger",
                vec![
                    MenuItem::action("Action A", |_| Ok(())),
                    MenuItem::action("Action B", |_| Ok(())),
                    MenuItem::action("Action C", |_| Ok(())),
                ],
            )
            .open(menu_open)
            .style_with(|s| {
                s.spring_motion = true;
                s.backdrop = Some(glass_backdrop());
            });
            if is_grow {
                m = m.variant("menu");
            }
            div().w_full().h_full().bg(CANVAS_RED).p(px(24.0)).child(m)
        }))?;

        ui.flush()?;
        ui.layout(menu_view, viewport)?;
        let f_idle = ui.record_frame(menu_view)?;
        ui.accept_pointer_frame(f_idle.into_pointer_frame())?;
        let tbtn = ui
            .semantic_tree(menu_view)?
            .nodes
            .values()
            .find(|n| n.role == Role::Button)
            .and_then(|n| n.bounds)
            .expect("menu trigger bounds");
        let ty = tbtn.origin.y.get();
        let th = tbtn.size.height.get();

        ui.context().set(menu_open, true)?;
        ui.flush()?;
        ui.layout(menu_view, viewport)?;
        let f_m0 = ui.record_frame(menu_view)?;
        let backs_m0 = collect_backdrops(f_m0.draws());
        let first_menu = *backs_m0
            .last()
            .expect("menu backdrop must emit on open frame 0");
        if is_grow {
            assert!(
                (first_menu.1 - ty).abs() < 24.0 && first_menu.3 < 95.0,
                "Grow menu frame 0 should start from trigger y={ty}, got {first_menu:?}"
            );
        } else {
            assert!(
                first_menu.1 < ty + th + 2.0 && first_menu.3 < 95.0,
                "Stretch dropdown frame 0 should emerge from trigger bottom {}, got {first_menu:?}",
                ty + th
            );
        }
        ui.accept_pointer_frame(f_m0.into_pointer_frame())?;

        let mut settled_menu = first_menu;
        for _ in 0..90 {
            now_ms += 16;
            ui.dispatch_frame(menu_view, Duration::from_millis(now_ms))?;
            ui.flush()?;
            ui.layout(menu_view, viewport)?;
            let f = ui.record_frame(menu_view)?;
            let wants = f.requests_animation_frame();
            if let Some(last) = collect_backdrops(f.draws()).last().copied() {
                settled_menu = last;
            }
            ui.accept_pointer_frame(f.into_pointer_frame())?;
            if !wants {
                break;
            }
        }
        assert!(
            settled_menu.1 >= ty + th && settled_menu.3 >= 90.0,
            "menu should settle below trigger (y={ty}, h={th}): {settled_menu:?}"
        );

        ui.context().set(menu_open, false)?;
        ui.flush()?;
        ui.layout(menu_view, viewport)?;
        let f_mc = ui.record_frame(menu_view)?;
        ui.accept_pointer_frame(f_mc.into_pointer_frame())?;
        let mut unmounted_m = false;
        for _ in 0..90 {
            now_ms += 16;
            ui.dispatch_frame(menu_view, Duration::from_millis(now_ms))?;
            ui.flush()?;
            ui.layout(menu_view, viewport)?;
            let f = ui.record_frame(menu_view)?;
            let wants = f.requests_animation_frame();
            let has_menu = ui
                .semantic_tree(menu_view)?
                .nodes
                .values()
                .any(|n| n.role == Role::Menu);
            ui.accept_pointer_frame(f.into_pointer_frame())?;
            if !has_menu && !wants {
                unmounted_m = true;
                break;
            }
        }
        assert!(unmounted_m, "menu exit animation must settle and unmount");
    }

    Ok(())
}

#[test]
fn cpu_backdrop_cache_hits_on_unchanged_source_and_invalidates_on_bg_change() -> Result<()> {
    let filter_calls = Rc::new(Cell::new(0_usize));
    let calls_probe = Rc::clone(&filter_calls);
    let counting_probe = CpuSubtreeFilter::new(move |pixels, region, params| {
        calls_probe.set(calls_probe.get() + 1);
        boost_green_if_red(pixels, region, params);
    });

    let mut ui = Ui::new();
    let canvas_color = ui.context().signal(CANVAS_RED);
    let earlier_sibling = ui.context().signal(rgb(0x112233));
    let fg_dot = ui.context().signal(rgb(0x0000ff));

    let step = ui.context().signal(1_u8);
    let mut window = CpuWindow::mount_with_background(
        ui,
        component(move |_| {
            let counting_probe = counting_probe.clone();
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(solor::style::Property::from_signal(canvas_color, |&c| c))
                .on_frame(move |_, cx| {
                    let s = *cx.read(step)?;
                    if s == 1 {
                        cx.set(earlier_sibling, rgb(0x445566))?;
                        cx.set(fg_dot, rgb(0x00ffaa))?;
                    } else if s == 2 {
                        cx.set(canvas_color, rgb(0xe02828))?;
                    }
                    cx.set(step, s.saturating_add(1))
                })
                .child(
                    div()
                        .w(px(24.0))
                        .h(px(24.0))
                        .bg(solor::style::Property::from_signal(earlier_sibling, |&c| c)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(30.0))
                        .top(px(30.0))
                        .w(px(100.0))
                        .h(px(60.0))
                        .child(
                            Card::new()
                                .w_full()
                                .h_full()
                                .style_with(move |s, _| {
                                    s.bg = Fill::Solid(TRANSPARENT);
                                    s.border_width = px(0.0);
                                    s.backdrop = Some(
                                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                                            .with_cpu(counting_probe.clone()),
                                    );
                                })
                                .child(
                                    div()
                                        .w(px(12.0))
                                        .h(px(12.0))
                                        .bg(solor::style::Property::from_signal(fg_dot, |&c| c)),
                                ),
                        ),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(160.0),
        height: px(120.0),
    };
    let f0 = window.frame(size, RasterScale::ONE)?;
    assert_eq!(filter_calls.get(), 1);
    assert_eq!(
        f0.rgba.as_chunks::<4>().0[70 * 160 + 80],
        [220, 130, 40, 255]
    );
    window.frame_submitted()?;

    // Frame 1 mutates earlier sibling draw (invalidating PrefixSnapshot) AND foreground child inside Card.
    // Source pixels behind Card's backdrop are unchanged -> BackdropEffectCache hits cleanly.
    window.event(WindowEvent::FrameReady(Duration::from_millis(16)))?;
    let f1 = window.frame(size, RasterScale::ONE)?;
    assert_eq!(
        filter_calls.get(),
        1,
        "unchanged backdrop source pixels must hit per-backdrop CPU cache even when prefix invalidates"
    );
    assert_eq!(
        f1.rgba.as_chunks::<4>().0[70 * 160 + 80],
        [220, 130, 40, 255]
    );
    assert_eq!(
        f1.rgba.as_chunks::<4>().0[4 * 160 + 4],
        [0x44, 0x55, 0x66, 255]
    );
    window.frame_submitted()?;

    // Frame 2 mutates canvas behind Card -> source hash changes -> cache misses and re-runs filter.
    window.event(WindowEvent::FrameReady(Duration::from_millis(32)))?;
    let f2 = window.frame(size, RasterScale::ONE)?;
    assert_eq!(filter_calls.get(), 2);
    assert_eq!(
        f2.rgba.as_chunks::<4>().0[70 * 160 + 80],
        [224, 130, 40, 255]
    );
    Ok(())
}

#[test]
fn select_glass_stretch_popup_opens_and_renders_offscreen() -> Result<()> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| {
            let val = cx.signal(SharedString::from("a"));
            let open = cx.signal(true);
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(CANVAS_RED)
                .p(px(16.0))
                .child(
                    Select::new(
                        val,
                        vec![
                            SelectOption::new("a", "Alpha"),
                            SelectOption::new("b", "Beta"),
                        ],
                    )
                    .open(open)
                    .w(Length::from(px(180.0)))
                    .style_with(|st, _| {
                        st.bg = Fill::Solid(TRANSPARENT);
                        st.border_width = px(0.0);
                        st.backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                                .with_cpu(live_red_probe()),
                        );
                    })
                    .popup_style_with(|st| {
                        st.bg = Fill::Solid(TRANSPARENT);
                        st.border_width = px(0.0);
                        st.spring_motion = true;
                        st.backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                                .with_cpu(live_red_probe()),
                        );
                    }),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(240.0),
        height: px(200.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    for step in 1..=20 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    let settled = window.frame(size, RasterScale::ONE)?;
    let pixels = settled.rgba.as_chunks::<4>().0;
    // Trigger center (y=32, x=100) and stretched popup area (y=80, x=100) both receive green boost over CANVAS_RED.
    assert!(
        pixels[32 * 240 + 100][1] > 100,
        "select trigger glass backdrop must boost green over red canvas, got {:?}",
        pixels[32 * 240 + 100]
    );
    assert!(
        pixels[80 * 240 + 100][1] > 100,
        "select popup glass backdrop must boost green over red canvas, got {:?}",
        pixels[80 * 240 + 100]
    );
    Ok(())
}

#[test]
fn tabs_sliding_glass_capsule_switches_active_tab_offscreen() -> Result<()> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| {
            let sel = cx.signal(SharedString::from("first"));
            let switch_pending = cx.signal(true);
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(CANVAS_RED)
                .p(px(16.0))
                .on_frame_when(switch_pending, move |now, cx| {
                    if now >= Duration::from_millis(24) {
                        cx.set(sel, SharedString::from("second"))?;
                        cx.set(switch_pending, false)?;
                    }
                    Ok(())
                })
                .child(
                    Tabs::new(
                        [
                            Tab::new("first", "Overview"),
                            Tab::new("second", "Appearance & Controls"),
                        ],
                        sel,
                    )
                    .style_with(|st| {
                        st.list_padding_x = px(4.0);
                        st.list_padding_y = px(4.0);
                        st.list_radius = px(999.0);
                        st.list_bg = Fill::Solid(TRANSPARENT);
                        st.list_divider = TRANSPARENT;
                        st.list_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                                .with_cpu(live_red_probe()),
                        );
                        st.sliding_indicator = true;
                        st.indicator_radius = px(999.0);
                        st.indicator_bg = Fill::Solid(TRANSPARENT);
                        st.indicator_lens_backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                                .with_cpu(stacked_lens_probe()),
                        );
                    }),
                )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(320.0),
        height: px(120.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    // Frame 1 (16ms) allows initial tab rect measurement to complete cleanly.
    window.event(WindowEvent::FrameReady(Duration::from_millis(16)))?;
    let f1 = window.frame(size, RasterScale::ONE)?;
    assert!(
        f1.rgba.as_chunks::<4>().0[30 * 320 + 40][1] > 100,
        "tabs capsule list_backdrop must boost green over red canvas"
    );
    window.frame_submitted()?;

    // Subsequent ticks trigger switching to "second" and animate the stacked lens across tabs.
    let mut mid_saw_blue_lens = false;
    for step in 2..=35 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        let px_row = &frame.rgba.as_chunks::<4>().0;
        if (20..50).any(|y| (20..260).any(|x| px_row[y * 320 + x][2] > 100)) {
            mid_saw_blue_lens = true;
        }
        window.frame_submitted()?;
    }
    assert!(
        mid_saw_blue_lens,
        "tabs sliding glass capsule should render top lens backdrop while sliding between variable-width tabs"
    );
    Ok(())
}

#[test]
fn popover_morph_across_lower_glass_button_hits_cache_during_open_and_close() -> Result<()> {
    let dialog_btn_calls = Rc::new(Cell::new(0_usize));
    let dialog_btn_probe = CpuSubtreeFilter::new({
        let calls = Rc::clone(&dialog_btn_calls);
        move |pixels, _region, _params| {
            calls.set(calls.get() + 1);
            for px in pixels {
                if px[0] > 150 && px[3] == 255 {
                    px[1] = px[1].saturating_add(90);
                }
            }
        }
    });
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| {
            let pop_open = cx.signal(false);
            let active_driver = cx.signal(true);
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(CANVAS_RED)
                .p(px(16.0))
                .flex_col()
                .gap(px(10.0))
                .on_frame_when(active_driver, move |now, cx| {
                    // Wait 6 frames (> 96ms) while idle, then open popover, then close across lower button.
                    let ms = now.as_millis();
                    if (100..260).contains(&ms) {
                        if !*cx.read(pop_open)? {
                            cx.set(pop_open, true)?;
                        }
                    } else if ms >= 260 && *cx.read(pop_open)? {
                        cx.set(pop_open, false)?;
                        cx.set(active_driver, false)?;
                    }
                    Ok(())
                })
                .child(
                    Popover::new("Glass Popover", |_| {
                        div()
                            .w(px(150.0))
                            .h(px(110.0))
                            .child("Floating popover body")
                    })
                    .open(pop_open)
                    .style_with(|st| {
                        st.bg = Fill::Solid(TRANSPARENT);
                        st.border_width = px(0.0);
                        st.spring_motion = true;
                        st.backdrop = Some(
                            SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                                .with_cpu(live_red_probe()),
                        );
                    }),
                )
                .child(Button::new("Open Dialog").style_with(move |st, _| {
                    st.bg = Fill::Solid(TRANSPARENT);
                    st.border_width = px(0.0);
                    st.backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                            .with_cpu(dialog_btn_probe.clone()),
                    );
                }))
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(260.0),
        height: px(240.0),
    };
    let f0 = window.frame(size, RasterScale::ONE)?;
    assert_eq!(dialog_btn_calls.get(), 1);
    assert!(
        f0.rgba.as_chunks::<4>().0[68 * 260 + 50][1] > 100,
        "initial frame should boost green over Open Dialog glass button"
    );
    window.frame_submitted()?;

    for step in 1..=28 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let f = window.frame(size, RasterScale::ONE)?;
        assert!(
            f.rgba.as_chunks::<4>().0[68 * 260 + 50][1] > 100,
            "step {step} should keep Open Dialog glass appearance intact during popover transition"
        );
        window.frame_submitted()?;
    }
    assert_eq!(
        dialog_btn_calls.get(),
        1,
        "Open Dialog glass button below expanding/closing Popover must keep hitting CPU backdrop cache"
    );
    Ok(())
}

#[test]
fn glass_tooltip_backdrop_covers_padded_border_box() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(11),
            kind: PointerKind::Mouse,
            position: solor::layout::Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let seen_extent = Rc::new(Cell::new((0_u32, 0_u32)));
    let probe_extent = Rc::clone(&seen_extent);
    let probe = CpuSubtreeFilter::new(move |pixels, region, params| {
        probe_extent.set((region.extent.width, region.extent.height));
        boost_green_if_red(pixels, region, params);
    });

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |_| {
            div().w_full().h_full().bg(CANVAS_RED).p(px(24.0)).child(
                Tooltip::new(
                    "Tooltip Hint",
                    div().w(px(120.0)).h(px(28.0)).child("Anchor"),
                )
                .show_delay(Duration::ZERO)
                .style_with(move |st| {
                    st.bg = Fill::Solid(TRANSPARENT);
                    st.border_width = px(0.0);
                    st.padding = Edges::all(px(16.0));
                    st.backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4]).with_cpu(probe.clone()),
                    );
                }),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(280.0),
        height: px(160.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    window.event(WindowEvent::Pointer(Move(sample(60.0, 38.0))))?;
    for step in 1..=12 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }

    let (w, h) = seen_extent.get();
    assert!(
        w > 60 && h >= 42,
        "tooltip backdrop extent ({w}x{h}) must include 16px padding on all four sides"
    );
    Ok(())
}

#[test]
fn glass_toast_backdrop_covers_padded_border_box() -> Result<()> {
    let seen_extent = Rc::new(Cell::new((0_u32, 0_u32)));
    let probe_extent = Rc::clone(&seen_extent);
    let probe = CpuSubtreeFilter::new(move |pixels, region, params| {
        probe_extent.set((region.extent.width, region.extent.height));
        boost_green_if_red(pixels, region, params);
    });

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| {
            let handle = ToastHandle::new(cx);
            let show_handle = handle.clone();
            let fired = cx.signal(false);
            let need_fire = cx.derived(move |r| Ok(!*r.read(fired)?)).expect("fired");
            div()
                .w_full()
                .h_full()
                .relative()
                .bg(CANVAS_RED)
                .on_frame_when(need_fire, move |_, cx| {
                    cx.set(fired, true)?;
                    show_handle.show(Toast::new("Saved"), cx)?;
                    Ok(())
                })
                .child(ToastHost::new(handle).style_with(move |st, _| {
                    st.bg = Fill::Solid(TRANSPARENT);
                    st.border_width = px(0.0);
                    st.width = px(200.0).into();
                    st.padding = Edges::all(px(16.0));
                    st.backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4]).with_cpu(probe.clone()),
                    );
                }))
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(300.0),
        height: px(160.0),
    };
    for step in 0..8 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }

    let (w, h) = seen_extent.get();
    assert!(
        (198..=202).contains(&w) && h >= 44,
        "toast backdrop extent ({w}x{h}) must match 200px padded width and full padded height"
    );
    Ok(())
}

#[test]
fn spring_morphed_popover_menu_select_and_dialog_morph_bg_and_border_with_backdrop() -> Result<()> {
    use solor::Draw;
    use solor_widgets::{Dialog, DropdownMenu, MenuItem, Select, SelectOption};

    let custom_bg = solor::rgba(0x1020_30cc);
    let custom_border = solor::rgba(0x88aa_ccff);
    let backdrop = SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4]);
    let viewport = solor::layout::Size {
        width: px(420.0),
        height: px(320.0),
    };

    let collect_morphed_draws = |frame: &solor::ViewFrame| {
        let mut bd_rects = Vec::new();
        let mut bg_rects = Vec::new();
        let mut border_rects = Vec::new();
        for draw in frame.draws() {
            match draw {
                Draw::BackdropEffect { origin, size, .. } => bd_rects.push((*origin, *size)),
                Draw::Fill {
                    origin,
                    size,
                    fill: Fill::Solid(c),
                    ..
                } if c.red == custom_bg.red
                    && c.green == custom_bg.green
                    && c.blue == custom_bg.blue
                    && c.alpha > 0 =>
                {
                    bg_rects.push((*origin, *size, c.alpha));
                }
                Draw::Border {
                    origin,
                    size,
                    paint,
                    ..
                } if matches!(
                    paint.fills.top,
                    Some(Fill::Solid(c))
                        if c.red == custom_border.red
                            && c.green == custom_border.green
                            && c.blue == custom_border.blue
                            && c.alpha > 0
                ) =>
                {
                    let alpha = match paint.fills.top {
                        Some(Fill::Solid(c)) => c.alpha,
                        _ => 0,
                    };
                    border_rects.push((*origin, *size, alpha));
                }
                _ => {}
            }
        }
        (bd_rects, bg_rects, border_rects)
    };

    let assert_synced_morph = |name: &str, ui: &mut Ui, view: solor::ViewId| -> Result<()> {
        let mut saw_mid_morph = false;
        let mut settled_bgs = Vec::new();
        let mut settled_borders = Vec::new();
        for step in 0..=120 {
            if step > 0 {
                ui.dispatch_frame(view, Duration::from_millis(step * 16))?;
            }
            ui.flush()?;
            ui.layout(view, viewport)?;
            let frame = ui.record_frame(view)?;
            let wants = frame.requests_animation_frame();
            let (bds, bgs, borders) = collect_morphed_draws(&frame);
            // Never split into two boxes: at most one custom bg rect and one custom border rect.
            assert!(
                bgs.len() <= 1,
                "{name} step {step}: expected at most 1 bg fill, found {bgs:?}"
            );
            assert!(
                borders.len() <= 1,
                "{name} step {step}: expected at most 1 border draw, found {borders:?}"
            );
            if let (Some((bd_o, bd_s)), Some((bg_o, bg_s, _)), Some((br_o, br_s, _))) =
                (bds.first(), bgs.first(), borders.first())
            {
                assert!(
                    (bg_o.x.get() - bd_o.x.get()).abs() < 0.5
                        && (bg_o.y.get() - bd_o.y.get()).abs() < 0.5
                        && (bg_s.width.get() - bd_s.width.get()).abs() < 0.5
                        && (bg_s.height.get() - bd_s.height.get()).abs() < 0.5,
                    "{name} step {step}: bg ({bg_o:?}, {bg_s:?}) split from backdrop ({bd_o:?}, {bd_s:?})"
                );
                assert!(
                    (br_o.x.get() - bd_o.x.get()).abs() < 0.5
                        && (br_o.y.get() - bd_o.y.get()).abs() < 0.5
                        && (br_s.width.get() - bd_s.width.get()).abs() < 0.5
                        && (br_s.height.get() - bd_s.height.get()).abs() < 0.5,
                    "{name} step {step}: border ({br_o:?}, {br_s:?}) split from backdrop ({bd_o:?}, {bd_s:?})"
                );
                if step > 0 && wants {
                    saw_mid_morph = true;
                }
            }
            settled_bgs = bgs;
            settled_borders = borders;
            ui.accept_pointer_frame(frame.into_pointer_frame())?;
            if step > 0 && !wants {
                break;
            }
        }
        assert!(
            saw_mid_morph,
            "{name}: expected to observe mid-morph frames"
        );
        // Final settled frame must show full-alpha custom bg and border.
        assert_eq!(settled_bgs.len(), 1, "{name}: missing settled bg");
        assert_eq!(settled_borders.len(), 1, "{name}: missing settled border");
        assert_eq!(
            settled_bgs[0].2, custom_bg.alpha,
            "{name}: settled bg alpha"
        );
        assert_eq!(
            settled_borders[0].2, custom_border.alpha,
            "{name}: settled border alpha"
        );
        Ok(())
    };

    // 1. Popover
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let bd = backdrop.clone();
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().p(px(16.0)).child(
                Popover::new("Trigger", |_| div().w(px(180.0)).h(px(120.0)).child("Body"))
                    .open(open)
                    .style_with(move |st| {
                        st.bg = Fill::Solid(custom_bg);
                        st.border_width = px(1.0);
                        st.border_color = custom_border;
                        st.spring_motion = true;
                        st.backdrop = Some(bd.clone());
                    }),
            )
        }))?;
        assert_synced_morph("Popover", &mut ui, view)?;
    }

    // 2. DropdownMenu
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let bd = backdrop.clone();
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().p(px(16.0)).child(
                DropdownMenu::new(
                    "Menu",
                    vec![
                        MenuItem::action("Item A", |_| Ok(())),
                        MenuItem::action("Item B", |_| Ok(())),
                        MenuItem::action("Item C", |_| Ok(())),
                    ],
                )
                .open(open)
                .style_with(move |st| {
                    st.bg = Fill::Solid(custom_bg);
                    st.border_width = px(1.0);
                    st.border_color = custom_border;
                    st.spring_motion = true;
                    st.backdrop = Some(bd.clone());
                }),
            )
        }))?;
        assert_synced_morph("DropdownMenu", &mut ui, view)?;
    }

    // 3. Select
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let selected = ui.context().signal(Some(solor::SharedString::from("a")));
        let bd = backdrop.clone();
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().p(px(16.0)).child(
                Select::new(
                    selected,
                    vec![
                        SelectOption::new("a", "Alpha"),
                        SelectOption::new("b", "Beta"),
                        SelectOption::new("c", "Gamma"),
                    ],
                )
                .open(open)
                .popup_style_with(move |st| {
                    st.bg = Fill::Solid(custom_bg);
                    st.border_width = px(1.0);
                    st.border_color = custom_border;
                    st.spring_motion = true;
                    st.backdrop = Some(bd.clone());
                }),
            )
        }))?;
        assert_synced_morph("Select", &mut ui, view)?;
    }

    // 4. Dialog
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let bd = backdrop.clone();
        let view = ui.mount(component(move |_| {
            div().w_full().h_full().child(
                Dialog::new(open)
                    .title("Confirm")
                    .body(|| div().w(px(220.0)).h(px(80.0)).child("Dialog body"))
                    .style_with(move |st| {
                        st.surface_bg = Fill::Solid(custom_bg);
                        st.surface_border_width = px(1.0);
                        st.surface_border_color = custom_border;
                        st.spring_motion = true;
                        st.surface_backdrop = Some(bd.clone());
                    }),
            )
        }))?;
        assert_synced_morph("Dialog", &mut ui, view)?;
    }

    Ok(())
}

#[test]
fn glass_button_stationary_hold_settles_to_idle_and_resumes_on_move_and_release() -> Result<()> {
    use solor::pointer::{PointerButton, PointerInput};

    let clicks = Rc::new(Cell::new(0_usize));
    let clicks_cb = Rc::clone(&clicks);
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        let clicks_cb = Rc::clone(&clicks_cb);
        div().w_full().h_full().p(px(24.0)).child(
            Button::new("Hold Me")
                .on_press(move |_| {
                    clicks_cb.set(clicks_cb.get() + 1);
                    Ok(())
                })
                .style_with(|st, _| {
                    st.bg = Fill::Solid(TRANSPARENT);
                    st.border_width = px(0.0);
                    st.backdrop = Some(
                        SurfaceBackdrop::new(PASS_THROUGH_WGSL, [1.0; 4])
                            .with_motion(BackdropMotion::jelly()),
                    );
                }),
        )
    }))?;
    let viewport = solor::layout::Size {
        width: px(240.0),
        height: px(120.0),
    };
    ui.flush()?;
    ui.layout(view, viewport)?;
    let f0 = ui.record_frame(view)?;
    ui.accept_pointer_frame(f0.into_pointer_frame())?;

    let btn_bounds = ui
        .semantic_tree(view)?
        .nodes
        .values()
        .find(|n| n.role == Role::Button)
        .and_then(|n| n.bounds)
        .expect("button bounds");
    let center = solor::layout::Origin {
        x: px(btn_bounds.origin.x.get() + btn_bounds.size.width.get() * 0.5),
        y: px(btn_bounds.origin.y.get() + btn_bounds.size.height.get() * 0.5),
    };
    let sample_at = |pos| PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: pos,
        modifiers: Modifiers::default(),
    };

    // 1. Press and hold stationary: springs settle and stop requesting animation frames.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(sample_at(center), PointerButton::Primary),
    )?;
    let mut now_ms = 0_u64;
    let mut settled_while_held = false;
    let mut held_scale_w = 0.0_f32;
    for _ in 0..90 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let f = ui.record_frame(view)?;
        let wants = f.requests_animation_frame();
        if let Some(size) = f.draws().iter().find_map(|d| match d {
            solor::Draw::BackdropEffect { size, .. } => Some(*size),
            _ => None,
        }) {
            held_scale_w = size.width.get();
        }
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            settled_while_held = true;
            break;
        }
    }
    assert!(
        settled_while_held,
        "stationary held Liquid Glass button must stop requesting frames once springs settle"
    );
    assert!(
        held_scale_w > btn_bounds.size.width.get() + 0.5,
        "stationary held button must retain its pressed swell ({held_scale_w} vs {})",
        btn_bounds.size.width.get()
    );
    assert_eq!(
        clicks.get(),
        0,
        "holding must not fire click before release"
    );

    // 2. Drag while still held: immediately resumes ticking, deforms, and settles again when still.
    let dragged = solor::layout::Origin {
        x: px(center.x.get() + 14.0),
        y: px(center.y.get() + 4.0),
    };
    ui.dispatch_pointer(view, PointerInput::Move(sample_at(dragged)))?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let f_move = ui.record_frame(view)?;
    assert!(
        f_move.requests_animation_frame(),
        "moving pointer while held must wake the pull spring"
    );
    ui.accept_pointer_frame(f_move.into_pointer_frame())?;

    let mut settled_after_drag = false;
    for _ in 0..90 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let f = ui.record_frame(view)?;
        let wants = f.requests_animation_frame();
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            settled_after_drag = true;
            break;
        }
    }
    assert!(
        settled_after_drag,
        "held button must settle back to idle after drag stops"
    );

    // 3. Release inside button bounds: wakes bounce-back, fires click exactly once, and settles.
    ui.dispatch_pointer(
        view,
        PointerInput::Up(sample_at(center), PointerButton::Primary),
    )?;
    ui.flush()?;
    ui.layout(view, viewport)?;
    let f_up = ui.record_frame(view)?;
    assert!(
        f_up.requests_animation_frame(),
        "releasing held button must wake the return spring"
    );
    ui.accept_pointer_frame(f_up.into_pointer_frame())?;
    assert_eq!(clicks.get(), 1, "click must fire exactly once on release");

    let mut settled_after_release = false;
    for _ in 0..120 {
        now_ms += 16;
        ui.dispatch_frame(view, Duration::from_millis(now_ms))?;
        ui.flush()?;
        ui.layout(view, viewport)?;
        let f = ui.record_frame(view)?;
        let wants = f.requests_animation_frame();
        ui.accept_pointer_frame(f.into_pointer_frame())?;
        if !wants {
            settled_after_release = true;
            break;
        }
    }
    assert!(
        settled_after_release,
        "released button must finish bounce-back and return to idle"
    );
    assert_eq!(clicks.get(), 1, "no duplicate clicks after settle");
    Ok(())
}
