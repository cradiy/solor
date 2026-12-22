//! Close the window and use the tray icon or its menu to open it again.
use solor::{ImageAsset, Styled, Ui, component, div, px, text};
use solor_platform::{
    AppMenuAction, AppMenuItem, Application, TrayEvent, TrayOptions, WindowHandle, WindowOptions,
    current_platform,
};
use std::{cell::RefCell, rc::Rc};

fn icon(size: u32, paused: bool) -> anyhow::Result<ImageAsset> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let x = (2.0 * x as f32 + 1.0) / size as f32 - 1.0;
            let y = (2.0 * y as f32 + 1.0) / size as f32 - 1.0;
            let alpha = ((1.0 - x.hypot(y)) * size as f32 * 0.5).clamp(0.0, 1.0);
            let mark = if paused {
                (x.abs() - 0.2).abs() < 0.09 && y.abs() < 0.39
            } else {
                x >= -0.23 && x + y.abs() * 1.6 <= 0.48
            };
            let rgb = if mark {
                [255, 255, 255]
            } else if paused {
                [174, 85, 20]
            } else {
                [22, 115, 98]
            };
            pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], (alpha * 255.0) as u8]);
        }
    }
    ImageAsset::from_rgba8(size, size, pixels)
}

fn options(paused: bool) -> anyhow::Result<TrayOptions> {
    Ok(TrayOptions::new(icon(16, paused)?)
        .icon_variant(icon(32, paused)?)
        .tooltip(if paused {
            "Solor · Paused"
        } else {
            "Solor · Running"
        })
        .menu([
            AppMenuItem::action("show", "Show window"),
            AppMenuItem::Action(AppMenuAction::new("pause", "Paused").checkbox(paused)),
            AppMenuItem::separator(),
            AppMenuItem::action("quit", "Quit"),
        ]))
}

fn open(app: &Application) -> anyhow::Result<WindowHandle> {
    app.open_window(
        WindowOptions::new("Solor · Tray").size(px(400.0), px(120.0)),
        Ui::new(),
        component(|_| {
            div()
                .p(px(20.0))
                .child(text("Close this window, then reopen it from the tray."))
        }),
    )
}

fn main() -> anyhow::Result<()> {
    current_platform()?.run(|app| {
        let window = Rc::new(RefCell::new(None::<WindowHandle>));
        let current = window.clone();
        let mut paused = false;
        app.create_tray(options(paused)?, move |app, tray, event| {
            let action = match &event {
                TrayEvent::Activate => "show",
                TrayEvent::MenuAction(id) => id,
                _ => return,
            };
            match action {
                "show" => {
                    if let Some(handle) = current.borrow().as_ref().filter(|w| w.is_open()) {
                        handle.activate();
                        return;
                    }
                    match open(app) {
                        Ok(handle) => *current.borrow_mut() = Some(handle),
                        Err(error) => log::error!("open tray window: {error:#}"),
                    }
                }
                "pause" => match options(!paused).and_then(|options| tray.update(options)) {
                    Ok(()) => paused = !paused,
                    Err(error) => log::error!("update tray: {error:#}"),
                },
                "quit" => {
                    tray.remove();
                    if let Some(handle) = current.take() {
                        handle.close();
                    }
                }
                _ => {}
            }
        })?;
        *window.borrow_mut() = Some(open(&app)?);
        Ok(())
    })
}
