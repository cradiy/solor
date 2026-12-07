//! Interactive TreeView Studio showcasing custom trailing actions, context menu events,
//! tri-state cascade checkboxes, inline rename (F2), drag-and-drop reparenting,
//! Ctrl+J/K/L/H bindings, and 200+ node virtualization.
use std::collections::BTreeSet;

use anyhow::Result;
use solor::{
    IntoElement, Rgba, SharedString, Styled, component, div,
    keyboard::{Key, Modifier},
    px,
    style::{Background, Display, Property},
    text,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, ControlSize, ResolveContext, ScrollArea, ThemeRuntime, ThemeStore, Token,
    TreeCheckMode, TreeNode, TreeRowContext, TreeSelectionMode, TreeView, TreeViewAction,
    WidgetStyled, apply_tree_drop, default_theme, provide_theme,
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
                .badge("2")
                .children([TreeNode::new("components", "components")
                    .badge("4")
                    .children([
                        TreeNode::new("mod", "mod.rs"),
                        TreeNode::new("tree", "tree_view.rs").icon(BuiltinIcon::Check),
                        TreeNode::new("combo", "combobox.rs"),
                        TreeNode::new("palette", "command_palette.rs"),
                    ])]),
        ]),
        TreeNode::new("target", "target (ignored)")
            .disabled(true)
            .children([TreeNode::new("debug", "debug")]),
        TreeNode::new("cargo", "Cargo.toml").badge("root"),
    ]
}

fn rename_node_label(nodes: &mut [TreeNode], target_id: &SharedString, new_label: &SharedString) {
    for node in nodes {
        if &node.id == target_id {
            node.label = new_label.clone();
            return;
        }
        rename_node_label(&mut node.children, target_id, new_label);
    }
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
        WindowOptions::new("Solor TreeView Studio").size(px(980.0), px(780.0)),
        ui,
        component(|cx| {
            let store = ThemeStore::new(default_theme(), "light").expect("default theme");
            let runtime = ThemeRuntime::new(cx, store, "neutral").expect("theme runtime");

            let studio = cx.signal(StudioState::default());
            let disabled_prop = Property::from_signal(studio, |s| s.disabled);

            let explorer_nodes = cx.signal(workspace_nodes());
            let active_file = cx.signal(Some(SharedString::from("tree")));
            let checked_ids = cx.signal(BTreeSet::from([
                SharedString::from("lib"),
                SharedString::from("tree"),
            ]));
            let multi_ids = cx.signal(BTreeSet::from([
                SharedString::from("mod"),
                SharedString::from("tree"),
            ]));
            let last_event = cx.signal(SharedString::from(
                "Arrows or Ctrl+J/K/L/H to move, F2 to rename, drag rows to reorder, right-click for menu event",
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
                                    text("Explorer with drag-and-drop, inline rename (F2), tri-state checks, trailing slots, and context menu events")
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
                        "Selection, context menu, check, rename, and drop events",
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
                                "Interactive Explorer",
                                "Drag-drop, F2 rename, right-click, hover Pin",
                                surface_bg,
                                border_col,
                                muted_col,
                            )
                            .child(
                                with_vim_bindings(
                                    TreeView::new(explorer_nodes)
                                        .w(px(300.0))
                                        .default_expanded(["crates", "widgets", "components"])
                                        .selected(active_file)
                                        .renamable(true)
                                        .draggable(true)
                                        .disabled(disabled_prop.clone())
                                        .render_trailing(move |ctx: &TreeRowContext, cx| {
                                            let row_id = ctx.id.clone();
                                            let show = cx
                                                .derived({
                                                    let state = ctx.state;
                                                    move |r| {
                                                        let s = r.read(state)?;
                                                        Ok(!s.disabled && s.is_hovered)
                                                    }
                                                })
                                                .expect("trailing visibility");
                                            div()
                                                .display(Property::from_signal(show, |&v| {
                                                    if v { Display::Flex } else { Display::None }
                                                }))
                                                .child(
                                                    Button::new("Pin")
                                                        .variant("text")
                                                        .size(ControlSize::Sm)
                                                        .h(px(20.0))
                                                        .min_h(px(20.0))
                                                        .px(px(6.0))
                                                        .py(px(0.0))
                                                        .rounded(px(4.0))
                                                        .text_size(px(11.5))
                                                        .on_press(move |cx| {
                                                            cx.set(
                                                                last_event,
                                                                SharedString::from(format!(
                                                                    "Pinned {row_id}"
                                                                )),
                                                            )
                                                        }),
                                                )
                                                .into_element()
                                        })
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
                                        })
                                        .on_rename(move |id, new_label, cx| {
                                            cx.update_in_place(explorer_nodes, |list| {
                                                rename_node_label(list, &id, &new_label);
                                            })?;
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!(
                                                    "Renamed {id} -> {new_label}"
                                                )),
                                            )
                                        })
                                        .on_drop(move |ev, cx| {
                                            cx.update_in_place(explorer_nodes, |list| {
                                                apply_tree_drop(list, &ev);
                                            })?;
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!(
                                                    "Dropped {:?} {:?} {}",
                                                    ev.source_ids, ev.position, ev.target_id
                                                )),
                                            )
                                        })
                                        .on_context_menu(move |ev, cx| {
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!(
                                                    "Context menu on {} at ({:.0}, {:.0})",
                                                    ev.id,
                                                    ev.position.x.get(),
                                                    ev.position.y.get()
                                                )),
                                            )
                                        }),
                                ),
                            ),
                        )
                        .child(
                            card(
                                "Checkable Cascade Tree",
                                "Tri-state checkboxes + Ctrl+Space toggle",
                                surface_bg,
                                border_col,
                                muted_col,
                            )
                            .child(
                                with_vim_bindings(
                                    TreeView::new(workspace_nodes())
                                        .default_expand_all(true)
                                        .checkable(TreeCheckMode::Cascade)
                                        .checked_ids(checked_ids)
                                        .key_binding(
                                            Key::Space.with(Modifier::Ctrl),
                                            TreeViewAction::ToggleCheck,
                                        )
                                        .disabled(disabled_prop.clone())
                                        .on_check_change(move |ids, cx| {
                                            cx.set(
                                                last_event,
                                                SharedString::from(format!(
                                                    "Checked count: {}",
                                                    ids.len()
                                                )),
                                            )
                                        }),
                                ),
                            ),
                        )
                        .child(
                            card(
                                "Compact Multi-Select",
                                "Ctrl/Cmd+Click, Shift+Click, Ctrl/Cmd+A",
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
