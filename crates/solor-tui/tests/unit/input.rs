use super::*;
use event::{Event, KeyCode, KeyEvent, KeyModifiers};
use solor::{component, text::TextInputState};
use solor_widgets::TextInput;
use std::{cell::RefCell, collections::VecDeque};

struct Ready(VecDeque<KeyCode>);
impl Stream for Ready {
    type Item = io::Result<Event>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(
            self.0
                .pop_front()
                .map(|key| Ok(Event::Key(KeyEvent::new(key, KeyModifiers::NONE)))),
        )
    }
}

#[test]
fn consecutive_input_reaches_the_editor_once_before_submit() -> Result<()> {
    let edits = Rc::new(RefCell::new(Vec::new()));
    let changed = Rc::clone(&edits);
    let submitted = Rc::clone(&edits);
    let mut view = Tui::default().graphics(GraphicsProtocol::None).mount(
        Ui::new(),
        component(move |cx| {
            let state = cx.signal(TextInputState::default());
            TextInput::new(state)
                .auto_focus(true)
                .on_change(move |text, _| {
                    changed.borrow_mut().push(text.to_owned());
                    Ok(())
                })
                .on_submit(move |text, _| {
                    submitted.borrow_mut().push(format!("submit {text}"));
                    Ok(())
                })
        }),
    )?;
    let mut keys: VecDeque<_> = "你好，世界".chars().map(KeyCode::Char).collect();
    keys.push_back(KeyCode::Enter);
    view.run_events(
        &mut Vec::new(),
        Ready(keys),
        WindowSize {
            columns: 40,
            rows: 3,
            width: 0,
            height: 0,
        },
    )?;
    assert_eq!(&*edits.borrow(), &["你好，世界", "submit 你好，世界"]);
    Ok(())
}
