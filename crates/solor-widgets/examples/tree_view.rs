//! Interactive TreeView Studio showcasing hierarchical file trees with indent guides,
//! multi-selection, custom Ctrl+J/K/L/H bindings, virtualized 200-node scrolling, and theme modes.
use std::collections::BTreeSet;

use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div,
    keyboard::{Key, Modifier},
    px,
    style::{Background, Property},
    text,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, ControlSize, ResolveContext, ScrollArea, ThemeRuntime, ThemeStore, Token,
    TreeNode, TreeSelectionMode, TreeView, TreeViewAction, default_theme, provide_theme,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    disabled: bool,
}

fn token_color(
    runtime: ThemeRuntime,
    token: &'static str,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    let val = Token::<Rgba>::new(token).into();
    cx.derived(move |r| {
        let state = r.read(runtime.state_signal())?;
        let ctx = ResolveContext::new(state.store.theme(), state.store.mode(), &state.style_set)?;
        Ok(ctx.resolve(&val)?)
    })
    .expect("token color signal")
}

fn card(
    title: &'static str,
    subtitle: &'static str,
    surface_bg: solor::Signal<Rgba>,
    border_col: solor::Signal<Rgba>,
    muted_col: solor::Signal<Rgba>,
) -> solor::Div {
    div()
        .flex()
        .flex_col()
        .items_stretch()
        .p(px(18.0))
        .gap(px(12.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_solid()
        .border_color(Property::from_signal(border_col, |&c| c))
        .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
        .child(
            div()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(2.0))
                .child(text(title).text_size(px(15.0)).font_weight(600))
                .child(
                    text(subtitle)
                        .text_size(px(12.5))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                ),
        )
}

fn with_vim_bindings(tree: TreeView) -> TreeView {
    tree.key_binding(Key::J.with(Modifier::Ctrl), TreeViewAction::Next)
        .key_binding(Key::K.with(Modifier::Ctrl), TreeViewAction::Previous)
        .key_binding(Key::L.with(Modifier::Ctrl), TreeViewAction::ExpandOrNext)
        .key_binding(
            Key::H.with(Modifier::Ctrl),
            TreeViewAction::CollapseOrParent,
        )
}

fn workspace_nodes() -> Vec<TreeNode> {
    vec![
        TreeNode::new("crates", "crates").badge("2").children([
            TreeNode::new("solor", "solor").children([
                TreeNode::new("lib", "lib.rs").icon(BuiltinIcon::Check),
                TreeNode::new("semantics", "semantics.rs"),
                TreeNode::new("uniform", "uniform_list.rs"),
            ]),
            TreeNode::new("widgets", "solor-widgets")
                .badge("4")
                .children([
                    TreeNode::new("mod", "components/mod.rs"),
                    TreeNode::new("tree", "components/tree_view.rs").icon(BuiltinIcon::Check),
                    TreeNode::new("combo", "components/combobox.rs"),
                    TreeNode::new("palette", "components/command_palette.rs"),
                ]),
        ]),
        TreeNode::new("target", "target (ignored)")
            .disabled(true)
            .children([TreeNode::new("debug", "debug")]),
        TreeNode::new("cargo", "Cargo.toml").badge("root"),
    ]
}

fn large_nodes() -> Vec<TreeNode> {
    (0..10)
        .map(|group| {
            let children = (0..20)
                .map(|item| {
                    TreeNode::new(
                        format!("g{group}-i{item}"),
                        format!("module_{group}_{item:02}.rs"),
                    )
                })
                .collect::<Vec<_>>();
            TreeNode::new(format!("g{group}"), format!("Package {group:02}"))
                .badge("20")
                .children(children)
        })
        .collect()
}

fn main() -> Result<()> {
    let ui = solor::Ui::new();
    run_window(
        WindowOptions::new("Solor TreeView Studio").size(px(940.0), px(740.0)),
        ui,
        component(|cx| {
            let store = ThemeStore::new(default_theme(), "light").expect("default theme");
            let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

            let studio = cx.signal(StudioState::default());
            let disabled_prop = Property::from_signal(studio, |s| s.disabled);

            let active_file = cx.signal(Some(SharedString::from("tree")));
            let multi_ids = cx.signal(BTreeSet::from([
                SharedString::from("mod"),
                SharedString::from("tree"),
            ]));
            let last_event = cx.signal(SharedString::from(
                "Navigate with Arrows or Ctrl+J/K/L/H, Space to select, Enter to open",
            ));

            let canvas_bg = token_color(runtime, "canvas", cx);
            let surface_bg = token_color(runtime, "surface", cx);
            let border_col = token_color(runtime, "edge_subtle", cx);
            let fg_col = token_color(runtime, "foreground", cx);
            let muted_col = token_color(runtime, "foreground_muted", cx);

            let theme_btn = Button::new(Property::from_signal(studio, |s| {
                if s.dark {
                    SharedString::from("Light Mode")
                } else {
                    SharedString::from("Dark Mode")
                }
            }))
            .size(ControlSize::Sm)
            .on_press(move |cx| {
                let dark = cx.update_in_place(studio, |s| {
                    s.dark = !s.dark;
                    s.dark
                })?;
                runtime.set_mode(cx, if dark { "dark" } else { "light" })?;
                Ok(())
            });

            let disable_btn = Button::new(Property::from_signal(studio, |s| {
                if s.disabled {
                    SharedString::from("Enable Trees")
                } else {
                    SharedString::from("Disable Trees")
                }
            }))
            .size(ControlSize::Sm)
            .on_press(move |cx| cx.update_in_place(studio, |s| s.disabled = !s.disabled));

            let page = div()
                .p(px(28.0))
                .gap(px(20.0))
                .flex()
                .flex_col()
                .items_stretch()
                .text_color(Property::from_signal(fg_col, |&c| c))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    text("TreeView Studio")
                                        .text_size(px(22.0))
                                        .font_weight(600),
                                )
                                .child(
                                    text("Virtualized hierarchical tree with indent guides, single/multi selection, and Ctrl+J/K/L/H navigation")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_col, |&c| c)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(theme_btn)
                                .child(disable_btn),
                        ),
                )
                .child(
                    card(
                        "Activity",
                        "Selection, expand/collapse, and activation feedback",
                        surface_bg,
                        border_col,
                        muted_col,
                    )
                    .child(text(Property::from_signal(last_event, |s| s.clone())).text_size(px(13.5))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(16.0))
                        .child(
                            card(
                                "Workspace Explorer (Single)",
                                "Indent guides, disabled subtrees, Ctrl+J/K/L/H",
                                surface_bg,
                                border_col,
                                muted_col,
                            )
                            .child(
                                with_vim_bindings(
                                    TreeView::new(workspace_nodes())
                                        .default_expanded(["crates", "widgets"])
                                        .selected(active_file)
                                        .disabled(disabled_prop.clone())
                                        .on_select(move |id, cx| {
                                            cx.set(active_file, Some(id.clone()))?;
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!("Selected: {id}")),
                                            )
                                        })
                                        .on_activate(move |id, cx| {
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!("Opened: {id}")),
                                            )
                                        }),
                                ),
                            ),
                        )
                        .child(
                            card(
                                "Compact Multi-Select",
                                "Ctrl/Cmd+Click, Shift+Click, Space, Secondary+A",
                                surface_bg,
                                border_col,
                                muted_col,
                            )
                            .child(
                                with_vim_bindings(
                                    TreeView::new(workspace_nodes())
                                        .variant("compact")
                                        .selection_mode(TreeSelectionMode::Multiple)
                                        .default_expand_all(true)
                                        .selected_ids(multi_ids)
                                        .disabled(disabled_prop.clone())
                                        .on_selection_change(move |ids, cx| {
                                            let labels: Vec<&str> =
                                                ids.iter().map(SharedString::as_str).collect();
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!(
                                                    "Multi ({}): {}",
                                                    labels.len(),
                                                    labels.join(", ")
                                                )),
                                            )
                                        }),
                                ),
                            ),
                        )
                        .child(
                            card(
                                "Virtualized 200+ Nodes",
                                "Plain variant inside uniform_list viewport",
                                surface_bg,
                                border_col,
                                muted_col,
                            )
                            .child(
                                with_vim_bindings(
                                    TreeView::new(large_nodes())
                                        .variant("plain")
                                        .default_expanded(["g0"])
                                        .disabled(disabled_prop)
                                        .on_activate(move |id, cx| {
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!("Activated: {id}")),
                                            )
                                        }),
                                ),
                            ),
                        ),
                );

            provide_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    .child(ScrollArea::new(page)),
            )
        }),
    )
}
