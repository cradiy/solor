//! Focused regression tests verifying in-place reactive `Property<SharedString>` updates across
//! widget items, navigation controls, pickers, counters, and switch thumb labels.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, SharedString, Signal, Styled, Ui, ViewId, component, div, layout::Size, px,
    style::Property, text::TextInputState,
};
use solor_widgets::{
    Breadcrumb, BreadcrumbItem, ButtonGroup, ButtonGroupItem, Combobox, ComboboxOption,
    CommandItem, CommandPalette, Counter, FloatingToolbar, NavigationBar, NavigationBarItem,
    NavigationRail, NavigationRailItem, RadioGroup, RadioOption, Switch, SwitchContent, Tab, Tabs,
    TagSuggestion, TagsInput, TagsInputState, ToolbarItem,
};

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

fn collect_texts(draws: &[Draw], out: &mut Vec<String>) {
    for draw in draws {
        match draw {
            Draw::Text { paragraph, .. } => out.push(paragraph.text.to_string()),
            Draw::Group { draws, .. } => collect_texts(draws, out),
            Draw::LayerPair { inputs, .. } => {
                collect_texts(&inputs[0], out);
                collect_texts(&inputs[1], out);
            }
            _ => {}
        }
    }
}

fn localized(
    lang: Signal<&'static str>,
    en: &'static str,
    zh: &'static str,
) -> Property<SharedString> {
    Property::from_signal(lang, move |&l| {
        SharedString::from(if l == "zh" { zh } else { en })
    })
}

#[test]
fn static_list_navigation_and_choice_widgets_update_labels_in_place() -> Result<()> {
    let mut ui = Ui::new();
    let lang = ui.context().signal("en");
    let tab_sel = ui.context().signal(SharedString::from("one"));
    let radio_sel = ui.context().signal(SharedString::from("a"));
    let nav_bar_sel = ui.context().signal(0_usize);
    let nav_rail_sel = ui.context().signal(0_usize);
    let group_sel = ui.context().signal(0_usize);
    let toolbar_sel = ui.context().signal(0_usize);
    let sw = ui.context().signal(true);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(640.0))
            .h(px(640.0))
            .flex_col()
            .gap(px(8.0))
            .child(Tabs::new(
                [
                    Tab::new("one", localized(lang, "TabOne", "页签一")),
                    Tab::new("two", localized(lang, "TabTwo", "页签二")),
                ],
                tab_sel,
            ))
            .child(RadioGroup::new(
                [
                    RadioOption::new("a", localized(lang, "RadioA", "单选甲")),
                    RadioOption::new("b", localized(lang, "RadioB", "单选乙")),
                ],
                radio_sel,
            ))
            .child(NavigationBar::new(
                nav_bar_sel,
                [
                    NavigationBarItem::new(0_usize, localized(lang, "HomeBar", "首页栏")),
                    NavigationBarItem::new(1_usize, localized(lang, "SettingsBar", "设置栏")),
                ],
            ))
            .child(NavigationRail::new(
                nav_rail_sel,
                [
                    NavigationRailItem::new(0_usize, localized(lang, "InboxRail", "收件侧栏")),
                    NavigationRailItem::new(1_usize, localized(lang, "ArchiveRail", "归档侧栏")),
                ],
            ))
            .child(ButtonGroup::new(
                group_sel,
                [
                    ButtonGroupItem::new(0_usize, localized(lang, "LeftGrp", "左组")),
                    ButtonGroupItem::new(1_usize, localized(lang, "RightGrp", "右组")),
                ],
            ))
            .child(FloatingToolbar::new(
                toolbar_sel,
                [
                    ToolbarItem::new(0_usize, localized(lang, "DrawTool", "绘制工具")),
                    ToolbarItem::new(1_usize, localized(lang, "CropTool", "裁剪工具")),
                ],
            ))
            .child(Breadcrumb::new([
                BreadcrumbItem::new("root", localized(lang, "RootCrumb", "根路径")),
                BreadcrumbItem::new("leaf", localized(lang, "LeafCrumb", "当前页")),
            ]))
            .child(
                Switch::new(sw)
                    .checked_content(SwitchContent::text(localized(lang, "ON", "开")))
                    .unchecked_content(SwitchContent::text(localized(lang, "OFF", "关"))),
            )
    }))?;

    accept(&mut ui, view, 640.0, 640.0)?;
    let mut texts_en = Vec::new();
    collect_texts(ui.record_frame(view)?.draws(), &mut texts_en);
    for expected in [
        "TabOne",
        "RadioA",
        "HomeBar",
        "InboxRail",
        "LeftGrp",
        "DrawTool",
        "RootCrumb",
        "LeafCrumb",
        "ON",
    ] {
        assert!(
            texts_en.iter().any(|t| t == expected),
            "expected English label `{expected}` in {texts_en:?}"
        );
    }

    {
        let mut cx = ui.context();
        cx.set(lang, "zh")?;
    }
    accept(&mut ui, view, 640.0, 640.0)?;
    let mut texts_zh = Vec::new();
    collect_texts(ui.record_frame(view)?.draws(), &mut texts_zh);
    for expected in [
        "页签一",
        "单选甲",
        "首页栏",
        "收件侧栏",
        "左组",
        "绘制工具",
        "根路径",
        "当前页",
        "开",
    ] {
        assert!(
            texts_zh.iter().any(|t| t == expected),
            "expected Chinese label `{expected}` in {texts_zh:?}"
        );
    }
    Ok(())
}

#[test]
fn picker_items_and_counter_affixes_update_and_filter_reactively() -> Result<()> {
    let mut ui = Ui::new();
    let lang = ui.context().signal("en");
    let combo_val = ui.context().signal(None::<SharedString>);
    let combo_open = ui.context().signal(true);
    let combo_query = ui.context().signal(TextInputState::new(""));
    let palette_query = ui.context().signal(TextInputState::new(""));
    let tags_state = TagsInputState::new(&mut ui.context());
    let tags_focus = solor::FocusHandle::new();
    let counter_val = ui.context().signal(42_i64);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(640.0))
            .h(px(640.0))
            .flex_col()
            .gap(px(12.0))
            .child(
                Combobox::new(
                    combo_val,
                    vec![
                        ComboboxOption::new("alpha", localized(lang, "AlphaOpt", "阿尔法项"))
                            .description(localized(lang, "AlphaDesc", "阿尔法说明")),
                    ],
                )
                .open(combo_open)
                .query_state(combo_query),
            )
            .child(
                CommandPalette::inline(vec![
                    CommandItem::new("cmd1", localized(lang, "OpenFile", "打开文件"))
                        .description(localized(lang, "OpenDesc", "浏览项目文件")),
                ])
                .query_state(palette_query),
            )
            .child(
                TagsInput::new(tags_state)
                    .focus_handle(tags_focus)
                    .suggestions(vec![
                        TagSuggestion::new("rust", localized(lang, "RustLang", "Rust语言"))
                            .description(localized(lang, "SysLang", "系统编程语言")),
                    ]),
            )
            .child(
                Counter::new(Property::from_signal(counter_val, |&v| v))
                    .prefix(localized(lang, "$", "¥"))
                    .suffix(localized(lang, " USD", " 元")),
            )
    }))?;

    accept(&mut ui, view, 640.0, 640.0)?;
    // Focus TagsInput to open its suggestions popup.
    let tags_node = ui
        .semantic_tree(view)?
        .nodes
        .iter()
        .find_map(|(id, node)| match id {
            solor::semantics::SemanticNodeId::Element(node_id)
                if node.role == solor::semantics::Role::TextInput =>
            {
                Some(*node_id)
            }
            _ => None,
        });
    let _ = tags_focus;
    if let Some(node_id) = tags_node {
        // Focus the last TextInput (TagsInput sits after Combobox and CommandPalette).
        let all_inputs: Vec<_> = ui
            .semantic_tree(view)?
            .nodes
            .iter()
            .filter_map(|(id, node)| match id {
                solor::semantics::SemanticNodeId::Element(nid)
                    if node.role == solor::semantics::Role::TextInput =>
                {
                    Some(*nid)
                }
                _ => None,
            })
            .collect();
        let _ = node_id;
        for nid in all_inputs {
            ui.focus(view, nid)?;
            accept(&mut ui, view, 640.0, 640.0)?;
            let mut probe = Vec::new();
            collect_texts(ui.record_frame(view)?.draws(), &mut probe);
            if probe.iter().any(|t| t == "RustLang") {
                break;
            }
        }
    }
    let mut texts_en = Vec::new();
    collect_texts(ui.record_frame(view)?.draws(), &mut texts_en);
    for expected in [
        "AlphaOpt",
        "AlphaDesc",
        "OpenFile",
        "OpenDesc",
        "RustLang",
        "SysLang",
    ] {
        assert!(
            texts_en.iter().any(|t| t == expected),
            "expected English text `{expected}` in {texts_en:?}"
        );
    }
    assert!(
        texts_en.iter().any(|t| t == "$"),
        "expected initial Counter prefix `$` in {texts_en:?}"
    );

    // Switch language in place and filter CommandPalette against the updated Chinese label.
    {
        let mut cx = ui.context();
        cx.set(lang, "zh")?;
        cx.update_in_place(palette_query, |s| {
            *s = TextInputState::new("打开");
        })?;
    }
    accept(&mut ui, view, 640.0, 640.0)?;
    // Advance one frame so Counter picks up the reactive prefix/suffix update.
    let f0 = ui.record_frame(view)?;
    ui.accept_pointer_frame(f0.into_pointer_frame())?;
    ui.dispatch_frame(view, Duration::from_millis(16))?;
    accept(&mut ui, view, 640.0, 640.0)?;

    let mut texts_zh = Vec::new();
    collect_texts(ui.record_frame(view)?.draws(), &mut texts_zh);
    for expected in [
        "阿尔法项",
        "阿尔法说明",
        "打开文件",
        "浏览项目文件",
        "Rust语言",
        "系统编程语言",
        "¥",
        "元",
    ] {
        assert!(
            texts_zh.iter().any(|t| t == expected),
            "expected Chinese text `{expected}` in {texts_zh:?}"
        );
    }
    Ok(())
}
