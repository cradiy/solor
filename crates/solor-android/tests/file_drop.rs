//! Native drag transitions over the Solor drop target.

#[path = "../src/file_drop/hover.rs"]
mod hover;

use hover::Hover;
use solor::{Ui, component, div};

#[test]
fn moving_between_targets_and_cancelling_balances_hover() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let first_view = ui.mount(component(|_| div()))?;
    let second_view = ui.mount(component(|_| div()))?;
    let first = ui.root(first_view)?;
    let second = ui.root(second_view)?;
    let mut hover = Hover::default();

    let events: Vec<_> = [Some(first), Some(first), Some(second), None, None]
        .into_iter()
        .filter_map(|target| hover.update(target))
        .flatten()
        .filter_map(|(node, hovered)| node.map(|node| (node, hovered)))
        .collect();
    assert_eq!(
        events,
        [
            (first, true),
            (first, false),
            (second, true),
            (second, false)
        ]
    );
    assert_eq!(hover.target, None);
    Ok(())
}
