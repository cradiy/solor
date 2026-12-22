use super::*;
use ksni::Tray;
use solor::platform::{AppMenuAction, AppMenuSubmenu, channel};
use std::{cell::RefCell, task::Waker};

#[test]
fn tray_pixmaps_preserve_translucent_colors_in_argb_order() -> Result<()> {
    let icon = ImageAsset::from_rgba8(2, 1, vec![255, 64, 0, 128, 30, 50, 70, 255])?;
    assert_eq!(pixmap(&icon)?.data, [128, 255, 64, 0, 255, 30, 50, 70]);
    Ok(())
}

#[test]
fn nested_tray_actions_respect_their_parents_and_keep_application_ids() -> Result<()> {
    let (events, mut inbox) =
        channel::channel(4, Waker::noop().clone(), |seen: &RefCell<Vec<_>>, event| {
            seen.borrow_mut().push(event);
        });
    let branch = |id: &str, enabled| {
        AppMenuItem::Submenu(
            AppMenuSubmenu::new(
                "Playback",
                vec![AppMenuItem::Action(
                    AppMenuAction::new(id, "Pause").checkbox(true),
                )],
            )
            .enabled(enabled),
        )
    };
    let mut item = Item {
        id: "player".into(),
        events: Some(events),
        content: Content::new(
            TrayOptions::new(ImageAsset::from_rgba8(1, 1, vec![255; 4])?).menu([
                branch("disabled.pause", false),
                branch("player.pause", true),
            ]),
        )?,
    };
    let seen = RefCell::new(Vec::new());
    for branch in item.menu() {
        let ksni::MenuItem::SubMenu(branch) = branch else {
            panic!("expected submenu")
        };
        let ksni::MenuItem::Checkmark(action) = &branch.submenu[0] else {
            panic!("expected checkbox")
        };
        (action.activate)(&mut item);
    }
    inbox(&seen);
    assert_eq!(
        *seen.borrow(),
        [TrayEvent::MenuAction("player.pause".into())]
    );
    Ok(())
}
