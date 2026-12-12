//! Integration tests for virtualized data [`Table`] sorting, column resizing, selection,
//! tri-state checking, custom renderers, and accessibility semantics.
use std::collections::BTreeSet;

use anyhow::Result;
use solor::{
    IntoElement, NodeId, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, uses_command_modifier},
    layout::Size,
    pointer::{
        PointerButton::{Primary, Secondary},
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Checked, Role, SemanticAction, SemanticNodeId},
    style::Cursor,
};
use solor_widgets::{
    ControlSize, Table, TableAction, TableAlign, TableCheckboxState, TableColumn,
    TableContextMenuEvent, TableHeaderState, TableRow, TableRowState, TableSelectionMode,
    TableSort, TableSortDirection, TableSpec, Tag, ThemeRuntime, ThemeStore, UnstyledTheme,
    WidgetTheme, default_theme, provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32, modifiers: Modifiers) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers,
    }
}

fn key_down_with(key: Key, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers,
    }
}

fn key_down(key: Key) -> KeyEvent {
    key_down_with(key, Modifiers::default())
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

fn find_nodes_by_role(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<NodeId>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![tree.root];
    while let Some(id) = stack.pop() {
        let Some(sem) = tree.nodes.get(&id) else {
            continue;
        };
        if sem.role == role
            && let SemanticNodeId::Element(node) = id
        {
            out.push(node);
        }
        for &child in sem.children.iter().rev() {
            stack.push(child);
        }
    }
    Ok(out)
}

fn sample_columns() -> Vec<TableColumn> {
    vec![
        TableColumn::new("name", "Name")
            .width(px(180.0))
            .min_width(px(90.0))
            .max_width(px(320.0))
            .sortable(true),
        TableColumn::new("status", "Status")
            .width(px(120.0))
            .sortable(true),
        TableColumn::new("count", "Count")
            .width(px(100.0))
            .align(TableAlign::Right)
            .sortable(true),
    ]
}

#[test]
fn table_appearance_styles_and_custom_hooks_resolve() -> Result<()> {
    for variant in ["default", "plain", "compact", "comfortable"] {
        for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
            let spec = TableSpec {
                variant: Some(variant),
                size,
            };
            let style = UnstyledTheme.table_style(spec, false, false);
            assert!(style.header_height.get() >= 20.0);
            assert!(style.row_height.get() >= 20.0);
            let hc = UnstyledTheme.table_header_cell_style(spec, TableHeaderState::default());
            assert!(hc.font_size.get() > 0.0);
            let row = UnstyledTheme.table_row_style(spec, TableRowState::default());
            assert_eq!(row.opacity, 1.0);
            let cb = UnstyledTheme.table_checkbox_style(spec, TableCheckboxState::default());
            assert!(cb.size.get() > 0.0);

            let _table = Table::new(sample_columns(), [TableRow::new("r1", ["API", "OK", "12"])])
                .variant(variant)
                .size(size)
                .w(px(600.0))
                .style_with(|s| s.header_height = px(32.0))
                .header_cell_style_with(|s, _| s.padding_x = px(10.0))
                .row_style_with(|s, _| s.opacity = 0.95)
                .checkbox_style_with(|s, _| s.size = px(15.0))
                .decorate(|d, _| Ok(d));
        }
    }
    Ok(())
}

#[test]
fn table_virtualizes_large_dataset_and_exposes_table_semantics() -> Result<()> {
    let rows: Vec<TableRow> = (0..1000)
        .map(|i| {
            TableRow::new(
                format!("row-{i}"),
                [format!("Service {i}"), "Healthy".into(), format!("{i}")],
            )
        })
        .collect();

    let mut ui = Ui::new();
    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(600.0)).h(px(260.0)).child(
                Table::new(sample_columns(), rows.clone())
                    .accessible_label("Services")
                    .w(px(600.0))
                    .h(px(260.0)),
            ),
        )
    }))?;

    accept(&mut ui, view, 600.0, 260.0)?;
    let tree = ui.semantic_tree(view)?;
    let tables = find_nodes_by_role(&ui, view, Role::Table)?;
    assert_eq!(tables.len(), 1);
    assert_eq!(
        tree.get(SemanticNodeId::Element(tables[0]))
            .and_then(|n| n.label.as_deref()),
        Some("Services")
    );

    let headers = find_nodes_by_role(&ui, view, Role::ColumnHeader)?;
    assert_eq!(headers.len(), 3);

    // 1 header Role::Row + mounted visible body Role::Row window << 1000 total rows.
    let all_rows = find_nodes_by_role(&ui, view, Role::Row)?;
    assert!(all_rows.len() > 2 && all_rows.len() < 40);
    let body_rows: Vec<NodeId> = all_rows
        .into_iter()
        .filter(|&id| {
            tree.get(SemanticNodeId::Element(id))
                .and_then(|n| n.row_index)
                .is_some()
        })
        .collect();
    assert!(!body_rows.is_empty());
    assert_eq!(
        tree.get(SemanticNodeId::Element(body_rows[0]))
            .and_then(|n| n.row_index),
        Some(0)
    );

    let cells = find_nodes_by_role(&ui, view, Role::Cell)?;
    assert_eq!(cells.len(), body_rows.len() * 3);
    Ok(())
}

#[test]
fn table_sorting_cycles_and_supports_manual_sorting() -> Result<()> {
    let mut ui = Ui::new();
    let sorts = ui.context().signal(Vec::<Option<TableSort>>::new());
    let manual_sorts = ui.context().signal(Vec::<Option<TableSort>>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        let rows = vec![
            TableRow::new("r1", ["Beta", "Ready", "10"]),
            TableRow::new("r2", ["Alpha", "Ready", "2"]),
            TableRow::new("r3", ["Gamma", "Paused", "30"]),
        ];

        provide_theme(
            runtime,
            div()
                .w(px(600.0))
                .h(px(420.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    Table::new(sample_columns(), rows.clone())
                        .h(px(190.0))
                        .on_sort_change(move |sort, cx| {
                            cx.update_in_place(sorts, |list| list.push(sort))
                        }),
                )
                .child(
                    Table::new(sample_columns(), rows)
                        .h(px(190.0))
                        .manual_sorting(true)
                        .on_sort_change(move |sort, cx| {
                            cx.update_in_place(manual_sorts, |list| list.push(sort))
                        }),
                ),
        )
    }))?;

    accept(&mut ui, view, 600.0, 420.0)?;
    let headers = find_nodes_by_role(&ui, view, Role::ColumnHeader)?;
    assert_eq!(headers.len(), 6);

    // Click "Count" header (index 2) on first table -> Asc ("2", "10", "30"), Desc ("30", "10", "2"), then None.
    let tree = ui.semantic_tree(view)?;
    let count_rect = tree
        .get(SemanticNodeId::Element(headers[2]))
        .and_then(|n| n.bounds)
        .expect("count header bounds");
    let cx = count_rect.origin.x.get() + count_rect.size.width.get() * 0.4;
    let cy = count_rect.origin.y.get() + count_rect.size.height.get() * 0.5;

    for _ in 0..3 {
        ui.dispatch_pointer(
            view,
            Down(mouse_sample(1, cx, cy, Modifiers::default()), Primary),
        )?;
        ui.dispatch_pointer(
            view,
            Up(mouse_sample(1, cx, cy, Modifiers::default()), Primary),
        )?;
        accept(&mut ui, view, 600.0, 420.0)?;
        if ui.context().read(sorts)?.len() == 1 {
            // Verify Asc puts row with "2" first!
            let cells = find_nodes_by_role(&ui, view, Role::Cell)?;
            assert_eq!(
                ui.semantic_tree(view)?
                    .get(SemanticNodeId::Element(cells[0]))
                    .and_then(|n| n.label.as_deref()),
                Some("Alpha")
            );
        } else if ui.context().read(sorts)?.len() == 2 {
            // Verify Desc puts row with "30" first!
            let cells = find_nodes_by_role(&ui, view, Role::Cell)?;
            assert_eq!(
                ui.semantic_tree(view)?
                    .get(SemanticNodeId::Element(cells[0]))
                    .and_then(|n| n.label.as_deref()),
                Some("Gamma")
            );
        }
    }

    assert_eq!(
        *ui.context().read(sorts)?,
        vec![
            Some(TableSort {
                column_id: SharedString::from("count"),
                direction: TableSortDirection::Ascending,
            }),
            Some(TableSort {
                column_id: SharedString::from("count"),
                direction: TableSortDirection::Descending,
            }),
            None,
        ]
    );

    // Manual sorting on second table emits sort change without reordering rows ("Beta" stays first).
    let manual_hdr = ui
        .semantic_tree(view)?
        .get(SemanticNodeId::Element(headers[5]))
        .and_then(|n| n.bounds)
        .expect("manual header bounds");
    let mx = manual_hdr.origin.x.get() + manual_hdr.size.width.get() * 0.4;
    let my = manual_hdr.origin.y.get() + manual_hdr.size.height.get() * 0.5;
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, mx, my, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(1, mx, my, Modifiers::default()), Primary),
    )?;
    accept(&mut ui, view, 600.0, 420.0)?;
    assert_eq!(
        *ui.context().read(manual_sorts)?,
        vec![Some(TableSort::asc("count"))]
    );
    Ok(())
}

#[test]
fn table_column_resize_drag_clamps_width_keeps_col_resize_cursor_and_does_not_sort() -> Result<()> {
    let mut ui = Ui::new();
    let resized = ui.context().signal(Vec::<(SharedString, f32)>::new());
    let sorted = ui.context().signal(0u32);

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(640.0)).h(px(240.0)).child(
                Table::new(
                    sample_columns(),
                    [TableRow::new("r1", ["Alpha", "OK", "10"])],
                )
                .resizable_columns(true)
                .on_sort_change(move |_, cx| cx.update_in_place(sorted, |n| *n += 1))
                .on_column_resize(move |col, w, cx| {
                    cx.update_in_place(resized, |list| list.push((col, w.get())))
                }),
            ),
        )
    }))?;

    accept(&mut ui, view, 640.0, 240.0)?;
    let headers = find_nodes_by_role(&ui, view, Role::ColumnHeader)?;
    let h0_rect = ui
        .semantic_tree(view)?
        .get(SemanticNodeId::Element(headers[0]))
        .and_then(|n| n.bounds)
        .expect("header 0 bounds");

    // Trailing 6px grip sits at the right edge of header 0 (180px wide).
    let gx = h0_rect.origin.x.get() + h0_rect.size.width.get() - 2.0;
    let gy = h0_rect.origin.y.get() + h0_rect.size.height.get() * 0.5;

    ui.dispatch_pointer(view, Move(mouse_sample(1, gx, gy, Modifiers::default())))?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::ColResize);

    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, gx, gy, Modifiers::default()), Primary),
    )?;
    // Drag +60px -> 240px while hovering over header 1 / table body; cursor remains ColResize.
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(1, gx + 60.0, gy + 40.0, Modifiers::default())),
    )?;
    accept(&mut ui, view, 640.0, 240.0)?;
    assert_eq!(ui.pointer_cursor(view, PointerId(1)), Cursor::ColResize);

    // Drag +500px -> clamped at max_width 320px.
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(1, gx + 500.0, gy, Modifiers::default())),
    )?;
    ui.dispatch_pointer(
        view,
        Up(
            mouse_sample(1, gx + 500.0, gy, Modifiers::default()),
            Primary,
        ),
    )?;
    accept(&mut ui, view, 640.0, 240.0)?;

    let events = ui.context().read(resized)?.clone();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0], (SharedString::from("name"), 240.0));
    assert_eq!(events[1], (SharedString::from("name"), 320.0));
    assert_eq!(*ui.context().read(sorted)?, 0);

    let updated_w = ui
        .semantic_tree(view)?
        .get(SemanticNodeId::Element(headers[0]))
        .and_then(|n| n.bounds)
        .expect("updated header 0 bounds")
        .size
        .width
        .get();
    assert!((updated_w - 320.0).abs() < 0.5);
    Ok(())
}

#[test]
fn table_selection_keyboard_navigation_activation_and_context_menu() -> Result<()> {
    let mut ui = Ui::new();
    let selected_lists = ui.context().signal(Vec::<Vec<SharedString>>::new());
    let activated = ui.context().signal(Vec::<SharedString>::new());
    let menu_events = ui.context().signal(Vec::<TableContextMenuEvent>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        let rows = vec![
            TableRow::new("r1", ["One", "OK", "1"]),
            TableRow::new("r2", ["Two", "OK", "2"]).disabled(true),
            TableRow::new("r3", ["Three", "OK", "3"]),
            TableRow::new("r4", ["Four", "OK", "4"]),
        ];

        provide_theme(
            runtime,
            div().w(px(560.0)).h(px(260.0)).child(
                Table::new(sample_columns(), rows)
                    .selection_mode(TableSelectionMode::Multiple)
                    .key_binding(Key::F4, TableAction::Activate)
                    .on_selection_change(move |ids, cx| {
                        cx.update_in_place(selected_lists, |list| list.push(ids))
                    })
                    .on_activate(move |id, cx| cx.update_in_place(activated, |list| list.push(id)))
                    .on_context_menu(move |ev, cx| {
                        cx.update_in_place(menu_events, |list| list.push(ev))
                    }),
            ),
        )
    }))?;

    accept(&mut ui, view, 560.0, 260.0)?;
    let tree = ui.semantic_tree(view)?;
    let body_rows: Vec<NodeId> = find_nodes_by_role(&ui, view, Role::Row)?
        .into_iter()
        .filter(|&id| {
            tree.get(SemanticNodeId::Element(id))
                .and_then(|n| n.row_index)
                .is_some()
        })
        .collect();
    assert_eq!(body_rows.len(), 4);

    // Click r1 then Shift+Click r4 -> selects [r1, r3, r4] skipping disabled r2.
    assert!(ui.dispatch_semantic_action(view, body_rows[0], SemanticAction::Click)?);
    accept(&mut ui, view, 560.0, 260.0)?;

    let r4_rect = ui
        .semantic_tree(view)?
        .get(SemanticNodeId::Element(body_rows[3]))
        .and_then(|n| n.bounds)
        .expect("r4 bounds");
    let r4x = r4_rect.origin.x.get() + 20.0;
    let r4y = r4_rect.origin.y.get() + r4_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(
        view,
        Down(
            mouse_sample(
                1,
                r4x,
                r4y,
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
            ),
            Primary,
        ),
    )?;
    ui.dispatch_pointer(
        view,
        Up(
            mouse_sample(
                1,
                r4x,
                r4y,
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
            ),
            Primary,
        ),
    )?;
    accept(&mut ui, view, 560.0, 260.0)?;
    assert_eq!(
        ui.context().read(selected_lists)?.last(),
        Some(&vec![
            SharedString::from("r1"),
            SharedString::from("r3"),
            SharedString::from("r4"),
        ])
    );

    // Secondary click r3 -> fires on_context_menu.
    let r3_rect = ui
        .semantic_tree(view)?
        .get(SemanticNodeId::Element(body_rows[2]))
        .and_then(|n| n.bounds)
        .expect("r3 bounds");
    let r3x = r3_rect.origin.x.get() + 20.0;
    let r3y = r3_rect.origin.y.get() + r3_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, r3x, r3y, Modifiers::default()), Secondary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(1, r3x, r3y, Modifiers::default()), Secondary),
    )?;
    assert_eq!(ui.context().read(menu_events)?.len(), 1);
    assert_eq!(ui.context().read(menu_events)?[0].row_id, "r3");
    assert_eq!(ui.context().read(menu_events)?[0].row_index, 2);

    // Double-click r3 -> fires on_activate; Home + F4 -> activates r1 via custom key_binding.
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, r3x, r3y, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(1, r3x, r3y, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(1, r3x, r3y, Modifiers::default()), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(1, r3x, r3y, Modifiers::default()), Primary),
    )?;

    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Home)))?);
    assert!(ui.dispatch_key(view, &key_down(Key::F4))?);
    assert_eq!(
        *ui.context().read(activated)?,
        vec![SharedString::from("r3"), SharedString::from("r1")]
    );

    // Ctrl/Cmd+A selects all enabled rows cleanly.
    let cmd_mod = uses_command_modifier();
    assert!(ui.dispatch_key(
        view,
        &key_down_with(
            Key::A,
            Modifiers {
                control: !cmd_mod,
                meta: cmd_mod,
                ..Default::default()
            }
        )
    )?);
    assert_eq!(
        ui.context().read(selected_lists)?.last(),
        Some(&vec![
            SharedString::from("r1"),
            SharedString::from("r3"),
            SharedString::from("r4"),
        ])
    );
    Ok(())
}

#[test]
fn table_checkable_mode_and_tristate_header_select_all() -> Result<()> {
    let mut ui = Ui::new();
    let checked = ui.context().signal(BTreeSet::<SharedString>::new());
    let selected = ui.context().signal(Vec::<SharedString>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        let rows = vec![
            TableRow::new("a", ["Alpha", "OK", "1"]),
            TableRow::new("b", ["Beta", "Locked", "2"]).disabled(true),
            TableRow::new("c", ["Gamma", "OK", "3"]),
        ];

        provide_theme(
            runtime,
            div().w(px(560.0)).h(px(240.0)).child(
                Table::new(sample_columns(), rows)
                    .checkable(true)
                    .checked_ids(checked)
                    .on_check_change(move |next, cx| cx.set(checked, next))
                    .on_selection_change(move |next, cx| cx.set(selected, next)),
            ),
        )
    }))?;

    accept(&mut ui, view, 560.0, 240.0)?;
    let checkboxes = find_nodes_by_role(&ui, view, Role::CheckBox)?;
    // 1 header Select-All checkbox + 3 row checkboxes.
    assert_eq!(checkboxes.len(), 4);

    // Clicking row "a" checkbox checks "a", turns header Mixed, and does NOT change row selection.
    assert!(ui.click(view, checkboxes[1])?);
    accept(&mut ui, view, 560.0, 240.0)?;
    assert_eq!(
        *ui.context().read(checked)?,
        BTreeSet::from([SharedString::from("a")])
    );
    assert!(ui.context().read(selected)?.is_empty());
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(checkboxes[0]))
            .and_then(|n| n.checked),
        Some(Checked::Mixed)
    );

    // Clicking header checkbox when Mixed selects all enabled rows ("a", "c"), skipping disabled "b".
    assert!(ui.click(view, checkboxes[0])?);
    accept(&mut ui, view, 560.0, 240.0)?;
    assert_eq!(
        *ui.context().read(checked)?,
        BTreeSet::from([SharedString::from("a"), SharedString::from("c")])
    );
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(checkboxes[0]))
            .and_then(|n| n.checked),
        Some(Checked::Checked)
    );

    // Clicking header checkbox again clears all checked rows.
    assert!(ui.click(view, checkboxes[0])?);
    accept(&mut ui, view, 560.0, 240.0)?;
    assert!(ui.context().read(checked)?.is_empty());
    assert_eq!(
        ui.semantic_tree(view)?
            .get(SemanticNodeId::Element(checkboxes[0]))
            .and_then(|n| n.checked),
        Some(Checked::Unchecked)
    );
    Ok(())
}

#[test]
fn table_custom_renderers_reactive_rows_empty_state_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let rows_sig = ui.context().signal(Vec::<TableRow>::new());
    let disabled_sig = ui.context().signal(false);
    let selected = ui.context().signal(Vec::<SharedString>::new());

    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");

        provide_theme(
            runtime,
            div().w(px(560.0)).h(px(260.0)).child(
                Table::new(sample_columns(), rows_sig)
                    .disabled(disabled_sig)
                    .render_empty(|_| Tag::new("Nothing here yet").variant("neutral"))
                    .render_header(|hdr, _| Tag::new(hdr.label.clone()).variant("outline"))
                    .render_cell(|cell, _| {
                        if cell.column_id == "status" {
                            Tag::new(cell.text.clone())
                                .variant("success")
                                .into_element()
                        } else {
                            div().child(cell.text.clone()).into_element()
                        }
                    })
                    .on_selection_change(move |ids, cx| cx.set(selected, ids)),
            ),
        )
    }))?;

    accept(&mut ui, view, 560.0, 260.0)?;
    // Empty placeholder is rendered when rows_sig is empty.
    assert!(
        ui.semantic_tree(view)?
            .nodes
            .values()
            .any(|n| n.role == Role::Group && n.label.as_deref() == Some("Nothing here yet"))
    );

    // Populate rows_sig reactively -> body rows mount with custom status Tag cells.
    ui.context()
        .set(rows_sig, vec![TableRow::new("x1", ["Node", "Active", "5"])])?;
    accept(&mut ui, view, 560.0, 260.0)?;
    assert!(
        ui.semantic_tree(view)?
            .nodes
            .values()
            .any(|n| n.role == Role::Group && n.label.as_deref() == Some("Active"))
    );

    // Disabled table blocks selection clicks.
    ui.context().set(disabled_sig, true)?;
    accept(&mut ui, view, 560.0, 260.0)?;
    let tree = ui.semantic_tree(view)?;
    let body_row = find_nodes_by_role(&ui, view, Role::Row)?
        .into_iter()
        .find(|&id| {
            tree.get(SemanticNodeId::Element(id))
                .and_then(|n| n.row_index)
                .is_some()
        })
        .expect("body row");
    assert!(!ui.dispatch_semantic_action(view, body_row, SemanticAction::Click)?);
    assert!(ui.context().read(selected)?.is_empty());
    Ok(())
}
