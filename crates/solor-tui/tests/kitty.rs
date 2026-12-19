//! Decode the terminal wire stream and compare its rendered content with Solor.
use anyhow::Result;
use lune_kitty_graphics::{Decoder, Delete, DeleteTarget, ImageChange, ImageStore, Placement};
use solor::{
    Render, Styled, Ui, component, div,
    layout::{Origin, Size},
    platform::{WindowEvent, WindowHandler},
    px,
    raster::RasterScale,
    rgb, text,
};
use solor_render_cpu::CpuWindow;
use solor_tui::{
    GraphicsProtocol, Tui, WindowSize,
    event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
};

fn receive(store: &mut ImageStore, output: &[u8]) -> Vec<Placement> {
    let mut decoder = Decoder::default();
    let mut placed = Vec::new();
    for part in std::str::from_utf8(output).unwrap().split("\x1b_").skip(1) {
        decoder.start();
        decoder.push(part.split_once("\x1b\\").unwrap().0.as_bytes());
        let cmd = decoder.finish().unwrap().unwrap();
        if let Some(Ok(Delete {
            target:
                DeleteTarget::Image {
                    id,
                    placement_id: 0,
                },
            free_data: true,
        })) = cmd.decode_delete()
        {
            store.remove_id(id);
            continue;
        }
        let reply = store.receive(cmd, |change| {
            if let ImageChange::Place { placement, .. } = change {
                placed.push(placement);
            }
            Ok(())
        });
        if let Some(reply) = reply {
            assert_eq!(reply.message, b"OK");
        }
    }
    placed
}

#[test]
fn moving_and_removing_a_second_placement_preserves_the_first() -> Result<()> {
    use solor::{ImageAsset, image};
    use solor_tui::{cols, rows};
    let icon = ImageAsset::from_rgba8(1, 1, vec![32, 64, 128, 255])?;
    let mut ui = Ui::new();
    let x = ui.context().signal(cols(2));
    let mut view = Tui::default().graphics(GraphicsProtocol::Kitty).mount(
        ui,
        component(move |_| {
            let sprite = || image(icon.clone()).absolute().w(cols(2)).h(rows(1));
            div()
                .w_full()
                .h_full()
                .child(sprite())
                .child(sprite().left(x))
        }),
    )?;
    let mut store = ImageStore::new(1024, 2);
    let mut out = Vec::new();
    view.draw(&mut out, 10, 2)?;
    let initial = receive(&mut store, &out);
    assert_eq!(initial.len(), 2);
    assert_eq!(initial[0].image, initial[1].image);
    assert_ne!(initial[0].id, initial[1].id);
    view.context().set(x, cols(4))?;
    out.clear();
    view.draw(&mut out, 10, 2)?;
    let moved = receive(&mut store, &out);
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].id, initial[1].id);
    assert_eq!(moved[0].image, initial[1].image);
    assert_eq!(std::str::from_utf8(&out)?.matches("\x1b_G").count(), 1);

    view.context().set(x, cols(12))?;
    out.clear();
    view.draw(&mut out, 10, 2)?;
    let mut decoder = Decoder::default();
    decoder.start();
    let (_, apc) = std::str::from_utf8(&out)?.split_once("\x1b_").unwrap();
    decoder.push(apc.split_once("\x1b\\").unwrap().0.as_bytes());
    let command = decoder.finish().unwrap().unwrap();
    let delete = command.decode_delete().unwrap().unwrap();
    assert_eq!(
        delete.target,
        DeleteTarget::Image {
            id: initial[1].image.id(),
            placement_id: initial[1].id
        }
    );
    assert!(!delete.free_data);
    Ok(())
}

fn scene() -> impl Render {
    component(|_| {
        div().w_full().h_full().bg(rgb(0x122331)).child(
            div()
                .w(px(160.))
                .h(px(64.))
                .rounded(px(12.))
                .bg(rgb(0x82bbac))
                .child(text("Field notes"))
                .paint(|cx| {
                    cx.fill_circle(
                        Origin {
                            x: px(130.),
                            y: px(32.),
                        },
                        px(10.),
                        rgb(0xd77d51),
                    )
                }),
        )
    })
}

#[test]
fn complete_view_matches_cpu_at_terminal_pixel_density() -> Result<()> {
    let mut view = Tui::default()
        .canvas_mode()
        .graphics(GraphicsProtocol::Kitty)
        .mount(Ui::new(), scene())?;
    let mut output = Vec::new();
    view.draw_sized(
        &mut output,
        &WindowSize {
            columns: 20,
            rows: 8,
            width: 300,
            height: 192,
        },
    )?;
    let mut store = ImageStore::new(1024 * 1024, 4);
    let placed = receive(&mut store, &output);
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].cells, [20, 8]);
    let image = store.get(placed[0].image.id()).unwrap();
    assert_eq!(image.dimensions(), (300, 192));
    let mut gui = CpuWindow::mount(Ui::new(), scene())?;
    gui.event(WindowEvent::KeyboardFocus(true))?;
    let frame = gui.frame(
        Size {
            width: px(200.),
            height: px(128.),
        },
        RasterScale(1.5),
    )?;
    assert!(image.pixels(&mut Vec::new()).unwrap() == frame.rgba);
    Ok(())
}

#[test]
fn pointer_hit_replaces_only_the_damaged_tile() -> Result<()> {
    let mut view = Tui::default()
        .canvas_mode()
        .graphics(GraphicsProtocol::Kitty)
        .mount(
            Ui::new(),
            component(|cx| {
                let color = cx.signal(rgb(0x114477));
                div().w_full().h_full().child(
                    div()
                        .ml(px(50.))
                        .w(px(10.))
                        .h(px(32.))
                        .bg(color)
                        .on_click(move |cx| cx.set(color, rgb(0x44aa55))),
                )
            }),
        )?;
    let size = || WindowSize {
        columns: 60,
        rows: 20,
        width: 900,
        height: 480,
    };
    let mut output = Vec::new();
    view.draw_sized(&mut output, &size())?;
    let mut store = ImageStore::new(4 * 1024 * 1024, 8);
    let placed = receive(&mut store, &output);
    assert_eq!(placed.len(), 6);
    output.clear();
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        view.event(Event::Mouse(MouseEvent {
            kind,
            column: 5,
            row: 0,
            modifiers: KeyModifiers::NONE,
        }))?;
    }
    view.draw_sized(&mut output, &size())?;
    let changed = receive(&mut store, &output);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].image.id(), placed[0].image.id());
    let image = store.get(changed[0].image.id()).unwrap();
    assert_eq!(
        &image.pixels(&mut Vec::new()).unwrap()[80 * 4..81 * 4],
        &[0x44, 0xaa, 0x55, 255]
    );
    output.clear();
    view.draw_sized(&mut output, &size())?;
    assert!(output.is_empty());
    view.finish(&mut output)?;
    receive(&mut store, &output);
    assert!(store.is_empty());
    Ok(())
}

#[test]
fn animation_composes_pixels_from_a_chunked_frame() -> Result<()> {
    use solor_tui::kitty::{Action, Command};
    let mut out = Vec::new();
    let image = |action| Command::new(action).set('i', 7);
    image(Action::Display)
        .set('s', 32)
        .set('v', 32)
        .write_to(&mut out, &[0, 0, 255, 255].repeat(1024))?;
    image(Action::Frame)
        .set('s', 32)
        .set('v', 32)
        .write_to(&mut out, &[255, 0, 0, 255].repeat(1024))?;
    image(Action::Compose)
        .set('r', 1)
        .set('c', 2)
        .set('w', 1)
        .set('h', 1)
        .write_to(&mut out, &[])?;
    image(Action::Animate).set('c', 2).write_to(&mut out, &[])?;
    let mut store = ImageStore::new(1024 * 1024, 4);
    receive(&mut store, &out);
    let mut scratch = Vec::new();
    let pixels = store.get(7).unwrap().pixels(&mut scratch).unwrap();
    assert_eq!(&pixels[..8], &[0, 0, 255, 255, 255, 0, 0, 255]);
    Ok(())
}

#[test]
fn virtual_placement_preserves_high_image_bits_and_cropped_columns() -> Result<()> {
    use lune_kitty_graphics::{PLACEHOLDER, Placeholder, PlacementPosition};
    use solor_tui::kitty::{Action, Command, write_placeholders};
    let mut out = Vec::new();
    let id = 0xf1123456u32;
    Command::new(Action::Display)
        .set('i', id)
        .set('U', 1)
        .set('p', 42)
        .set('c', 8)
        .set('r', 6)
        .set('s', 1)
        .set('v', 1)
        .write_to(&mut out, &[255; 4])?;
    let mut store = ImageStore::new(1024, 4);
    let placed = receive(&mut store, &out);
    assert_eq!(placed[0].position, PlacementPosition::Virtual);
    out.clear();
    write_placeholders(&mut out, id, 42, 5, 6..8)?;
    let text = std::str::from_utf8(&out)?;
    let (colors, glyphs) = text.split_once('m').unwrap();
    assert_eq!(colors, "\x1b[38;2;18;52;86;58;2;0;0;42");
    let cells: Vec<_> = glyphs
        .split(PLACEHOLDER)
        .skip(1)
        .map(|marks| Placeholder::decode(marks.chars(), 0x123456, 42, None).unwrap())
        .collect();
    assert_eq!(cells.len(), 2);
    for (column, cell) in (6..8).zip(cells) {
        assert_eq!(cell.image_id, placed[0].image.id());
        assert_eq!(cell.placement_id, placed[0].id);
        assert_eq!((cell.row, cell.column), (5, column));
    }
    Ok(())
}

#[test]
fn probe_virtual_placement_support_before_uploading() -> Result<()> {
    use solor_tui::kitty::{Action, Command, Reply};
    let mut out = Vec::new();
    Command::new(Action::Query)
        .set('i', 31)
        .set('e', Action::Display)
        .set('U', 1)
        .write_to(&mut out, &[])?;
    let mut decoder = Decoder::default();
    decoder.start();
    decoder.push(&out[2..out.len() - 2]);
    let mut store = ImageStore::new(1024, 4);
    let response = store
        .receive(decoder.finish().unwrap().unwrap(), |_| Ok(()))
        .unwrap();
    let features = response.features.unwrap();
    assert_eq!(features.action(), b'T');
    assert_eq!(
        features.controls(),
        &[(b'U', lune_kitty_graphics::Value::Unsigned(1))]
    );
    let reply = Reply::parse(b"\x1b_GU=1,e=T,i=31;OK\x1b\\").unwrap();
    assert_eq!(reply.get('i'), Some("31"));
    assert_eq!(reply.get('U'), Some("1"));
    Ok(())
}

#[test]
fn multiplexers_preserve_chunked_graphics_commands() -> Result<()> {
    use solor_tui::{
        Passthrough,
        kitty::{Action, Command},
    };
    let command = Command::new(Action::Transmit)
        .set('i', 7)
        .set('s', 32)
        .set('v', 32)
        .set('f', 32);
    let pixels = [123; 4096];
    let mut direct = Vec::new();
    command.write_to(&mut direct, &pixels)?;
    for mode in [Passthrough::Tmux, Passthrough::Screen] {
        let mut wire = Vec::new();
        command
            .clone()
            .passthrough(mode)
            .write_to(&mut wire, &pixels)?;
        let mut decoded = Vec::new();
        let mut rest = std::str::from_utf8(&wire)?;
        while !rest.is_empty() {
            rest = rest.strip_prefix("\x1bP").unwrap();
            if mode == Passthrough::Tmux {
                rest = rest.strip_prefix("tmux;").unwrap();
            }
            loop {
                if let Some(tail) = rest.strip_prefix("\x1b\\") {
                    rest = tail;
                    break;
                }
                if mode == Passthrough::Tmux && rest.starts_with('\x1b') {
                    rest = rest.strip_prefix('\x1b').unwrap();
                    assert!(rest.starts_with('\x1b'));
                }
                decoded.push(rest.as_bytes()[0]);
                rest = &rest[1..];
            }
        }
        assert_eq!(decoded, direct);
    }
    Ok(())
}
