//! CPU pixel tests for read-only text selection highlights and caret suppression.
use anyhow::Result;
use solor::{
    Styled, TextSelectionHandle, Ui, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::{Origin, Size},
    platform::{ViewRenderer, WindowBackground},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    raster::RasterScale,
    rgb, text,
};
use solor_render_cpu::CpuRenderer;

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

fn mouse(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn command_modifiers() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Default::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Default::default()
        }
    }
}

#[test]
fn readonly_selection_paints_highlight_without_drawing_insertion_caret() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let handle = TextSelectionHandle::new();
    let handle_for_view = handle.clone();
    let highlight = rgb(0x22cc55);

    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .p(px(16.))
            .bg(rgb(0xffffff))
            .text_color(rgb(0x111111))
            .child(
                text("Selectable passage")
                    .text_size(px(18.))
                    .line_height(px(26.))
                    .selectable(true)
                    .selection_color(highlight)
                    .selection_handle(&handle_for_view),
            )
    }))?;
    ui.set_window_keyboard_focus(view, true)?;

    let size = Size {
        width: px(280.),
        height: px(80.),
    };
    let mut renderer = CpuRenderer::from(WindowBackground::Opaque);

    let render = |ui: &mut Ui, renderer: &mut CpuRenderer| -> Result<Vec<u8>> {
        ui.flush()?;
        ui.layout(view, size)?;
        let frame = ui.record_frame(view)?;
        ui.accept_pointer_frame(frame.pointer_frame().clone())?;
        let rendered = renderer.render(frame, size, RasterScale::ONE, false)?;
        Ok(rendered.rgba.to_vec())
    };
    let count_highlight = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] == 0x22 && px[1] == 0xcc && px[2] == 0x55)
            .count()
    };

    let unfocused = render(&mut ui, &mut renderer)?;
    assert_eq!(count_highlight(&unfocused), 0);

    // Click inside text to focus with a collapsed selection -> must NOT paint an insertion caret.
    let rect = handle.range_geometry(0..5).expect("bounds")[0].bounds;
    let cx = (rect.origin.x + rect.size.width / 2.0).get();
    let cy = (rect.origin.y + rect.size.height / 2.0).get();
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(cx, cy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(cx, cy), PointerButton::Primary),
    )?;
    let focused_collapsed = render(&mut ui, &mut renderer)?;
    assert_eq!(
        focused_collapsed, unfocused,
        "focused read-only text with collapsed selection must not draw a caret"
    );

    // Select all -> bright green selection highlight pixels appear behind the text.
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('a'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    let selected = render(&mut ui, &mut renderer)?;
    assert!(
        count_highlight(&selected) > 200,
        "expected selection highlight fill pixels, got {}",
        count_highlight(&selected)
    );

    // Click outside -> highlight clears back to original unfocused pixels.
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(2.0, 2.0), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(2.0, 2.0), PointerButton::Primary),
    )?;
    let cleared = render(&mut ui, &mut renderer)?;
    assert_eq!(cleared, unfocused);

    Ok(())
}
