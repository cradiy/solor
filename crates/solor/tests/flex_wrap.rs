//! Multi-line wrapping layout for rows, columns, cross-axis gaps, reverse wrapping,
//! and flexible trailing items.
use anyhow::Result;
use solor::{Styled, Ui, component, div, layout::Size, px};

#[test]
fn row_flex_wrap_breaks_lines_applies_gaps_and_expands_auto_height() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().w(px(200.0)).child(
            div()
                .flex_row()
                .flex_wrap()
                .w(px(200.0))
                .gap_x(px(8.0))
                .gap_y(px(6.0))
                .child(div().w(px(90.0)).h(px(20.0)))
                .child(div().w(px(90.0)).h(px(24.0)))
                .child(div().w(px(90.0)).h(px(18.0))),
        )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(300.0),
            height: px(200.0),
        },
    )?;

    let container = ui.children(view, ui.root(view)?)?.next().unwrap();
    let container_geom = ui.geometry(view, container).unwrap();
    // Row 1 height = max(20, 24) = 24; Row 2 height = 18; cross gap = 6 => total height = 48.
    assert_eq!(container_geom.metrics.size.width, px(200.0));
    assert_eq!(container_geom.metrics.size.height, px(48.0));

    let children: Vec<_> = ui
        .children(view, container)?
        .map(|id| ui.geometry(view, id).unwrap())
        .collect();
    assert_eq!(children[0].origin.x, px(0.0));
    assert_eq!(children[0].origin.y, px(0.0));
    assert_eq!(children[1].origin.x, px(98.0));
    assert_eq!(children[1].origin.y, px(0.0));
    assert_eq!(children[2].origin.x, px(0.0));
    assert_eq!(children[2].origin.y, px(30.0));
    Ok(())
}

#[test]
fn row_flex_wrap_grows_trailing_flex_1_or_wraps_when_below_min_width() -> Result<()> {
    let mut ui = Ui::new();
    let width = ui.context().signal(px(180.0));
    let view = ui.mount(component(move |_| {
        div().child(
            div()
                .flex_row()
                .flex_wrap()
                .w(width)
                .gap(px(10.0))
                .child(div().w(px(100.0)).h(px(24.0)))
                .child(div().flex_1().min_w(px(60.0)).h(px(24.0))),
        )
    }))?;

    // Width 180: 100 + 10 + 60 = 170 <= 180 => stays on row 0 and grows to 70px.
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(300.0),
            height: px(200.0),
        },
    )?;
    let container = ui.children(view, ui.root(view)?)?.next().unwrap();
    let items: Vec<_> = ui
        .children(view, container)?
        .map(|id| ui.geometry(view, id).unwrap())
        .collect();
    assert_eq!(items[0].origin.y, px(0.0));
    assert_eq!(items[1].origin.y, px(0.0));
    assert_eq!(items[1].origin.x, px(110.0));
    assert_eq!(items[1].metrics.size.width, px(70.0));

    // Width 160: 100 + 10 + 60 = 170 > 160 => wraps to row 1 and grows to full 160px.
    ui.context().set(width, px(160.0))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(300.0),
            height: px(200.0),
        },
    )?;
    let items: Vec<_> = ui
        .children(view, container)?
        .map(|id| ui.geometry(view, id).unwrap())
        .collect();
    assert_eq!(items[0].origin.y, px(0.0));
    assert_eq!(items[1].origin.x, px(0.0));
    assert_eq!(items[1].origin.y, px(34.0));
    assert_eq!(items[1].metrics.size.width, px(160.0));
    Ok(())
}

#[test]
fn row_flex_wrap_reverse_stacks_lines_bottom_to_top() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().child(
            div()
                .flex_row()
                .flex_wrap_reverse()
                .w(px(120.0))
                .h(px(100.0))
                .gap_x(px(10.0))
                .gap_y(px(8.0))
                .child(div().w(px(80.0)).h(px(20.0)))
                .child(div().w(px(80.0)).h(px(30.0))),
        )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(200.0),
            height: px(200.0),
        },
    )?;

    let container = ui.children(view, ui.root(view)?)?.next().unwrap();
    let items: Vec<_> = ui
        .children(view, container)?
        .map(|id| ui.geometry(view, id).unwrap())
        .collect();
    // Line 0 (20px) anchors at bottom: 100 - 20 = 80.
    // Line 1 (30px) anchors above line 0 + 8px cross gap: 100 - (20 + 8 + 30) = 42.
    assert_eq!(items[0].origin.y, px(80.0));
    assert_eq!(items[1].origin.y, px(42.0));
    Ok(())
}

#[test]
fn column_flex_wrap_breaks_overflowing_items_into_columns() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().child(
            div()
                .flex_col()
                .flex_wrap()
                .h(px(60.0))
                .gap_y(px(8.0))
                .gap_x(px(12.0))
                .child(div().w(px(40.0)).h(px(25.0)))
                .child(div().w(px(50.0)).h(px(25.0)))
                .child(div().w(px(30.0)).h(px(25.0))),
        )
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(300.0),
            height: px(200.0),
        },
    )?;

    let container = ui.children(view, ui.root(view)?)?.next().unwrap();
    let container_geom = ui.geometry(view, container).unwrap();
    // Column 0 width = max(40, 50) = 50; Column 1 width = 30; column gap = 12 => total width = 92.
    assert_eq!(container_geom.metrics.size.width, px(92.0));
    assert_eq!(container_geom.metrics.size.height, px(60.0));

    let items: Vec<_> = ui
        .children(view, container)?
        .map(|id| ui.geometry(view, id).unwrap())
        .collect();
    assert_eq!(items[0].origin.x, px(0.0));
    assert_eq!(items[0].origin.y, px(0.0));
    assert_eq!(items[1].origin.x, px(0.0));
    assert_eq!(items[1].origin.y, px(33.0));
    // 25 + 8 + 25 + 8 + 25 = 91 > 60 => 3rd item wraps to column 1 at x = 50 + 12 = 62.
    assert_eq!(items[2].origin.x, px(62.0));
    assert_eq!(items[2].origin.y, px(0.0));
    Ok(())
}
