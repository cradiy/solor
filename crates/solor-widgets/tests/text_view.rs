//! Integration tests for [`solor_widgets::TextView`].
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    SharedString, Styled, Ui,
    clipboard::{ClipboardRead, PlatformClipboard},
    component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px, rgb,
    text::{StyledText, TextRuns},
};
use solor_widgets::{
    SelectionArea, TextSelectionHandle, TextView, UnstyledTheme, WidgetThemeRuntime,
    provide_widget_theme,
};

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

#[derive(Default)]
struct MockClipboard(RefCell<String>);

impl PlatformClipboard for MockClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        self.0.replace(text);
        Ok(())
    }

    fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
        let text = self.0.borrow().clone();
        Ok(Box::pin(std::future::ready(Ok(Some(text)))))
    }
}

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

fn step_frame(ui: &mut Ui, view: solor::ViewId, size: Size) -> Result<solor::ViewFrame> {
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.pointer_frame().clone())?;
    Ok(frame)
}

#[test]
fn text_view_supports_selection_copy_styled_text_and_range_clicks() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(MockClipboard::default());
    ui.set_clipboard(clipboard.clone());

    let handle = TextSelectionHandle::new();
    let handle_for_view = handle.clone();
    let clicked = Rc::new(RefCell::new(Vec::<usize>::new()));
    let clicked_cb = Rc::clone(&clicked);

    let mut styled = StyledText::new(
        SharedString::from_static("Explore Solor docs today"),
        TextRuns::default(),
    )?;
    styled.format(8..18, |f| f.font_weight(600))?;

    let view = ui.mount(component(move |cx| {
        let theme = WidgetThemeRuntime::new(cx, UnstyledTheme);
        let clicked_cb = Rc::clone(&clicked_cb);
        let handle_for_view = handle_for_view.clone();
        let styled = styled.clone();
        provide_widget_theme(
            theme,
            div().w_full().h_full().p(px(16.)).bg(rgb(0xffffff)).child(
                TextView::styled(styled)
                    .w_full()
                    .text_size(px(16.))
                    .line_height(px(24.))
                    .selection_handle(&handle_for_view)
                    .on_range_click(vec![8..18, 19..24], move |index, _| {
                        clicked_cb.borrow_mut().push(index);
                        Ok(())
                    }),
            ),
        )
    }))?;
    ui.set_window_keyboard_focus(view, true)?;

    let size = Size {
        width: px(360.),
        height: px(120.),
    };
    step_frame(&mut ui, view, size)?;

    // Drag across "Explore" with frames presented between Down, Move, and Up.
    let explore_rect = handle.range_geometry(0..7).expect("explore geometry")[0].bounds;
    let ex_start = explore_rect.origin.x.get() + 1.0;
    let ex_end = (explore_rect.origin.x + explore_rect.size.width).get() - 1.0;
    let ey = (explore_rect.origin.y + explore_rect.size.height / 2.0).get();
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(ex_start, ey), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(ex_end, ey)))?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(ex_end, ey), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;
    let dragged = handle.selection().expect("selection after drag");
    assert!(
        dragged.selected_text().starts_with("Explor"),
        "expected cross-frame drag over Explore, got {:?}",
        dragged.selected_text()
    );

    // Click inside "Solor docs" -> fires range click without selecting.
    let link_rect = handle.range_geometry(8..18).expect("link geometry")[0].bounds;
    let lx = (link_rect.origin.x + link_rect.size.width / 2.0).get();
    let ly = (link_rect.origin.y + link_rect.size.height / 2.0).get();
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse(lx, ly), PointerButton::Primary),
    )?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(lx, ly), PointerButton::Primary),
    )?;
    assert_eq!(*clicked.borrow(), vec![0]);

    // Ctrl/Cmd+A + Ctrl/Cmd+C copies full displayed text.
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('a'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    assert_eq!(clipboard.0.borrow().as_str(), "Explore Solor docs today");

    Ok(())
}

#[test]
fn text_view_selectable_false_disables_selection_while_keeping_range_geometry() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let handle = TextSelectionHandle::new();
    let handle_for_view = handle.clone();

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().p(px(12.)).child(
            TextView::new("Static non-selectable caption")
                .selectable(false)
                .text_size(px(14.))
                .line_height(px(20.))
                .selection_handle(&handle_for_view),
        )
    }))?;

    let size = Size {
        width: px(300.),
        height: px(80.),
    };
    step_frame(&mut ui, view, size)?;

    assert!(handle.selection().is_none());
    let frags = handle
        .range_geometry(0..6)
        .expect("range geometry available");
    assert_eq!(frags.len(), 1);
    assert!(frags[0].visible_bounds.is_some());
    Ok(())
}

#[test]
fn selection_area_coordinates_multiple_text_views() -> Result<()> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let clipboard = Rc::new(MockClipboard::default());
    ui.set_clipboard(clipboard.clone());

    let h1 = TextSelectionHandle::new();
    let h2 = TextSelectionHandle::new();
    let (h1_v, h2_v) = (h1.clone(), h2.clone());

    let view = ui.mount(component(move |cx| {
        let theme = WidgetThemeRuntime::new(cx, UnstyledTheme);
        let (h1_v, h2_v) = (h1_v.clone(), h2_v.clone());
        provide_widget_theme(
            theme,
            div().w_full().h_full().p(px(16.)).bg(rgb(0xffffff)).child(
                SelectionArea::new()
                    .w_full()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        TextView::new("Section heading")
                            .w_full()
                            .text_size(px(18.))
                            .line_height(px(24.))
                            .selection_handle(&h1_v),
                    )
                    .child(
                        TextView::new("Following body copy")
                            .w_full()
                            .text_size(px(15.))
                            .line_height(px(22.))
                            .selection_handle(&h2_v),
                    ),
            ),
        )
    }))?;
    ui.set_window_keyboard_focus(view, true)?;

    let size = Size {
        width: px(360.),
        height: px(160.),
    };
    step_frame(&mut ui, view, size)?;

    let r1 = h1.range_geometry(8..15).expect("heading")[0].bounds;
    let r2 = h2.range_geometry(0..9).expect("Following")[0].bounds;

    ui.dispatch_pointer(
        view,
        PointerInput::Down(
            mouse(
                r1.origin.x.get() + 1.0,
                (r1.origin.y + r1.size.height / 2.0).get(),
            ),
            PointerButton::Primary,
        ),
    )?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Move(mouse(
            (r2.origin.x + r2.size.width).get() - 1.0,
            (r2.origin.y + r2.size.height / 2.0).get(),
        )),
    )?;
    step_frame(&mut ui, view, size)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(
            mouse(
                (r2.origin.x + r2.size.width).get() - 1.0,
                (r2.origin.y + r2.size.height / 2.0).get(),
            ),
            PointerButton::Primary,
        ),
    )?;
    step_frame(&mut ui, view, size)?;

    ui.dispatch_key(
        view,
        &KeyEvent {
            key: Key::Character('c'),
            state: KeyState::Down,
            repeat: false,
            modifiers: command_modifiers(),
        },
    )?;
    let copied = clipboard.0.borrow().clone();
    assert!(
        copied.starts_with("heading\nFollowin"),
        "expected cross-TextView copy via SelectionArea, got {copied:?}"
    );
    Ok(())
}
