//! Wrapping multi-tag chip editor ([`TagsInput`]) with validation, delimiter splitting,
//! keyboard chip navigation, and optional autocomplete suggestions.
pub mod state;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    task::{Context as TaskContext, Poll, Waker},
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnchorHandle, AnchorOptions, AnyElement, Context, Fill, FocusHandle,
    IntoElement, Length, ListScrollHandle, Overlay, OverlayPlacement, ParentElement, Pixels,
    Pressable, ReadContext, Render, Rgba, ScrollAlignment, SemanticHandle, SharedString, Signal,
    Styled, Transition, TransitionProperty, component, div,
    keyboard::{Key, KeyDownContext, KeyEvent, NamedKey},
    percent, px, rgb,
    semantics::{Role, SemanticActionKind},
    style::{
        Background, BorderStyle, BoxShadow, Cursor, Display, PointerEvents, Property, WhiteSpace,
    },
    text,
    text::{CaretMove, TextInputAction, TextInputPurpose, TextInputState, TextSelection},
    variable_list,
};

use state::TagEntry;
pub use state::{TagsInputError, TagsInputOptions, TagsInputState};

use super::{
    ThemedScrollbar,
    input::history::{EditKind, HistorySnapshot, InputHistory},
    picker::{
        FilteredPicker, PickerCandidate, PickerRow, PickerRowKey, filter_and_group,
        step_picker_enabled,
    },
    shared::{
        EntranceMotion, PatchValidationCache, build_resolve_context, build_state_selector,
        focus_ring, key_context, placement_entrance_transform, read_dynamic_style,
        resolve_material_mode, resolve_with_layers, resolved_background, resolved_border_fill,
        resolved_color, resolved_opacity, resolved_px, resolved_shadows, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type TagsChangeCallback = Rc<dyn Fn(&[SharedString], &mut Context<'_>) -> Result<()>>;
type TagEventCallback = Rc<dyn Fn(&SharedString, &mut Context<'_>) -> Result<()>>;
type TagErrorCallback = Rc<dyn Fn(&TagsInputError, &mut Context<'_>) -> Result<()>>;
type DraftChangeCallback = Rc<dyn Fn(&str, &mut Context<'_>) -> Result<()>>;
type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

const DEFAULT_ROW_ESTIMATE_PX: f32 = 34.0;
const DESCRIPTION_EXTRA_HEIGHT_PX: f32 = 16.0;
const POPUP_VERTICAL_PADDING_PX: f32 = 10.0;

const TAGS_INPUT_PARTS: &[&str] = &[
    "tag",
    "tag_label",
    "tag_remove",
    "input",
    "placeholder",
    "caret",
    "selection",
    "clear_button",
    "popup",
    "group",
    "option",
    "option_description",
    "empty",
];

/// Sub-part selectors exposed by [`TagsInput`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TagsInputPart {
    /// Individual committed tag chip container.
    Tag,
    /// Text label inside each tag chip.
    TagLabel,
    /// Trailing dismiss button inside each tag chip.
    TagRemove,
    /// Inline draft text input element.
    Input,
    /// Placeholder text rendered when the draft buffer is empty.
    Placeholder,
    /// Focused text insertion caret (`text_color` controls color, `w` controls width).
    Caret,
    /// Draft text selection highlight (`bg` controls fill color).
    Selection,
    /// Trailing clear-all button rendered when [`TagsInput::clearable`] is enabled.
    ClearButton,
    /// Floating anchored autocomplete suggestions popup.
    Popup,
    /// Section group heading inside the suggestions popup.
    Group,
    /// Individual selectable suggestion row inside the popup.
    Option,
    /// Secondary description text inside a suggestion row.
    OptionDescription,
    /// Empty or loading message displayed inside the suggestions popup.
    Empty,
}

impl Part for TagsInputPart {
    fn name(&self) -> &str {
        match self {
            Self::Tag => "tag",
            Self::TagLabel => "tag_label",
            Self::TagRemove => "tag_remove",
            Self::Input => "input",
            Self::Placeholder => "placeholder",
            Self::Caret => "caret",
            Self::Selection => "selection",
            Self::ClearButton => "clear_button",
            Self::Popup => "popup",
            Self::Group => "group",
            Self::Option => "option",
            Self::OptionDescription => "option_description",
            Self::Empty => "empty",
        }
    }
}

/// One autocomplete suggestion shown inside an optional [`TagsInput`] popup.
#[derive(Clone, Debug)]
pub struct TagSuggestion {
    /// Canonical tag value committed when this suggestion is chosen.
    pub value: SharedString,
    /// Primary display label shown in the popup row.
    pub label: SharedString,
    /// Optional secondary description line shown below [`Self::label`].
    pub description: Option<SharedString>,
    /// Extra whitespace-separated terms matched during local filtering.
    pub keywords: SharedString,
    /// Optional section heading grouping related suggestions together.
    pub group: Option<SharedString>,
    /// Optional leading icon rendered inside the suggestion row.
    pub icon: Option<IconSource>,
    /// Disables selection and keyboard highlighting for this suggestion.
    pub disabled: bool,
}

impl TagSuggestion {
    /// Creates an enabled suggestion committing `value` with display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            keywords: SharedString::from_static(""),
            group: None,
            icon: None,
            disabled: false,
        }
    }

    /// Creates a suggestion whose committed value and display label are both `label`.
    pub fn label_only(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self::new(label.clone(), label)
    }

    /// Sets an optional secondary description displayed below [`Self::label`].
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets extra search keywords matched during local filtering.
    pub fn keywords(mut self, keywords: impl Into<SharedString>) -> Self {
        self.keywords = keywords.into();
        self
    }

    /// Assigns this suggestion to a named visual group section.
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Sets a leading icon displayed next to [`Self::label`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this individual suggestion as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl From<&str> for TagSuggestion {
    fn from(value: &str) -> Self {
        Self::label_only(value.to_owned())
    }
}

impl From<String> for TagSuggestion {
    fn from(value: String) -> Self {
        Self::label_only(value)
    }
}

impl From<SharedString> for TagSuggestion {
    fn from(value: SharedString) -> Self {
        Self::label_only(value)
    }
}

#[derive(Clone)]
enum TagSuggestionsSource {
    Fixed(Rc<[TagSuggestion]>),
    Signal(Signal<Vec<TagSuggestion>>),
    Property(Property<Vec<TagSuggestion>>),
}

impl TagSuggestionsSource {
    fn read_rc(&self, r: &ReadContext<'_>) -> Result<Rc<[TagSuggestion]>> {
        match self {
            Self::Fixed(items) => Ok(Rc::clone(items)),
            Self::Signal(sig) => Ok(Rc::from(r.read(*sig)?.as_slice())),
            Self::Property(prop) => Ok(Rc::from(r.read_prop(prop)?.as_slice())),
        }
    }
}

/// Opaque suggestions source produced by [`IntoTagSuggestions`].
#[doc(hidden)]
#[derive(Clone)]
pub struct TagSuggestions(TagSuggestionsSource);

/// Converts collections, signals, or properties of [`TagSuggestion`] or strings into a
/// [`TagsInput`] suggestions source.
pub trait IntoTagSuggestions {
    #[doc(hidden)]
    fn into_tag_suggestions(self) -> TagSuggestions;
}

impl IntoTagSuggestions for Vec<TagSuggestion> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(self)))
    }
}

impl IntoTagSuggestions for Rc<[TagSuggestion]> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Fixed(self))
    }
}

impl IntoTagSuggestions for Signal<Vec<TagSuggestion>> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Signal(self))
    }
}

impl IntoTagSuggestions for Property<Vec<TagSuggestion>> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        TagSuggestions(TagSuggestionsSource::Property(self))
    }
}

impl IntoTagSuggestions for Vec<SharedString> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        let items: Vec<TagSuggestion> = self.into_iter().map(TagSuggestion::from).collect();
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(items)))
    }
}

impl IntoTagSuggestions for Vec<&'static str> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        let items: Vec<TagSuggestion> = self
            .into_iter()
            .map(|s| TagSuggestion::label_only(SharedString::from_static(s)))
            .collect();
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(items)))
    }
}

impl IntoTagSuggestions for Vec<String> {
    fn into_tag_suggestions(self) -> TagSuggestions {
        let items: Vec<TagSuggestion> = self.into_iter().map(TagSuggestion::from).collect();
        TagSuggestions(TagSuggestionsSource::Fixed(Rc::from(items)))
    }
}

#[derive(Clone)]
struct TagsInputStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    full_width: bool,
    transition_duration: Duration,
}

type ResolvedTagParts =
    std::result::Result<(Vec<crate::style::ComputedStyle>, bool, MaterialMode), StyleError>;

struct PopupOverlaySpec {
    model: SuggestionsModel,
    popup: PopupController,
    has_rows: Signal<bool>,
    active_idx: Signal<Option<usize>>,
    row_keys: Signal<Vec<PickerRowKey>>,
    list_height: Signal<Length>,
    anchor: AnchorHandle,
    group_sem: SemanticHandle,
    listbox_sem: SemanticHandle,
}

impl TagsInputStyleConfig {
    fn resolve_parts(
        &self,
        r: &ReadContext<'_>,
        states: &crate::style::StateSelector,
        effective_variant: Option<&str>,
        parts: &[Option<&str>],
    ) -> Result<ResolvedTagParts> {
        let theme_state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let result = (|| -> std::result::Result<(Vec<_>, bool, MaterialMode), StyleError> {
            let recipe = theme_state.styles.recipe("tags_input")?;
            if recipe
                .parts
                .iter()
                .any(|part| !TAGS_INPUT_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "tags_input.parts",
                    "unsupported tags_input part",
                ));
            }
            let context =
                build_resolve_context(theme_state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                theme_state.revision,
                &self.instance_patch,
                &context,
                TAGS_INPUT_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, TAGS_INPUT_PARTS)?;
            }
            let mut out = Vec::with_capacity(parts.len());
            for part in parts {
                out.push(resolve_with_layers(
                    recipe,
                    effective_variant,
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    states,
                    *part,
                )?);
            }
            Ok((out, !theme_state.reduced_motion, material_mode))
        })();

        Ok(result)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct TagsInputVisual {
    width: Length,
    min_width: Length,
    min_height: Length,
    padding_top: Pixels,
    padding_right: Pixels,
    padding_bottom: Pixels,
    padding_left: Pixels,
    gap: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    input_min_width: Pixels,
    input_font_size: Pixels,
    input_font_weight: u16,
    input_fg: Rgba,
    placeholder_fg: Rgba,
    caret_fg: Rgba,
    caret_width: Pixels,
    selection_bg: Rgba,
    clear_size: Pixels,
    clear_radius: Pixels,
    clear_bg: Fill,
    clear_fg: Rgba,
    chip_height: Pixels,
    popup_padding_x: AbsoluteLength,
    popup_padding_y: Pixels,
    popup_radius: AbsoluteLength,
    popup_border_width: AbsoluteLength,
    popup_border_style: BorderStyle,
    popup_border_color: Rgba,
    popup_bg: Fill,
    popup_shadows: Rc<[BoxShadow]>,
    group_min_height: Pixels,
    group_padding_top: AbsoluteLength,
    group_padding_bottom: AbsoluteLength,
    group_padding_left: AbsoluteLength,
    group_padding_right: AbsoluteLength,
    group_font_size: AbsoluteLength,
    group_font_weight: u16,
    group_fg: Rgba,
    empty_px: AbsoluteLength,
    empty_py: AbsoluteLength,
    empty_font_size: AbsoluteLength,
    empty_fg: Rgba,
    option_min_height: Pixels,
    animations_enabled: bool,
}

impl TagsInputVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: px(320.0).into(),
            min_width: px(160.0).into(),
            min_height: px(36.0).into(),
            padding_top: px(4.0),
            padding_right: px(8.0),
            padding_bottom: px(4.0),
            padding_left: px(8.0),
            gap: px(6.0),
            radius: px(8.0).into(),
            bg: Fill::Solid(rgb(0xffffff)),
            fg: rgb(0x202126),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            opacity: 1.0,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
            input_min_width: px(88.0),
            input_font_size: px(13.5),
            input_font_weight: 400,
            input_fg: rgb(0x202126),
            placeholder_fg: rgb(0x626c7b),
            caret_fg: rgb(0x1677ff),
            caret_width: px(1.5),
            selection_bg: Rgba::new(22, 119, 255, 56),
            clear_size: px(20.0),
            clear_radius: px(4.0),
            clear_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            clear_fg: rgb(0x626c7b),
            chip_height: px(24.0),
            popup_padding_x: px(4.0).into(),
            popup_padding_y: px(4.0),
            popup_radius: px(8.0).into(),
            popup_border_width: px(1.0).into(),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: rgb(0xe7e9ee),
            popup_bg: Fill::Solid(rgb(0xffffff)),
            popup_shadows: Rc::from([]),
            group_min_height: px(24.0),
            group_padding_top: px(6.0).into(),
            group_padding_bottom: px(3.0).into(),
            group_padding_left: px(10.0).into(),
            group_padding_right: px(10.0).into(),
            group_font_size: px(11.5).into(),
            group_font_weight: 600,
            group_fg: rgb(0x626c7b),
            empty_px: px(12.0).into(),
            empty_py: px(14.0).into(),
            empty_font_size: px(13.0).into(),
            empty_fg: rgb(0x626c7b),
            option_min_height: px(32.0),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ChipVisual {
    height: Pixels,
    padding_left: Pixels,
    padding_right: Pixels,
    gap: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    opacity: f32,
    label_fg: Rgba,
    label_size: Pixels,
    label_weight: u16,
    remove_size: Pixels,
    remove_radius: Pixels,
    remove_bg: Fill,
    remove_fg: Rgba,
}

impl ChipVisual {
    fn error_fallback(pill: bool) -> Self {
        Self {
            height: px(24.0),
            padding_left: px(8.0),
            padding_right: px(4.0),
            gap: px(4.0),
            radius: px(if pill { 999.0 } else { 6.0 }).into(),
            bg: Fill::Solid(rgb(0xf0f2f5)),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(rgb(0xd9dde5)),
            opacity: 1.0,
            label_fg: rgb(0x202126),
            label_size: px(12.5),
            label_weight: 500,
            remove_size: px(16.0),
            remove_radius: px(4.0),
            remove_bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            remove_fg: rgb(0x626c7b),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SuggestionOptionVisual {
    min_height: AbsoluteLength,
    padding_x: AbsoluteLength,
    padding_y: AbsoluteLength,
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    opacity: f32,
    fg: Rgba,
    font_size: AbsoluteLength,
    font_weight: u16,
    desc_fg: Rgba,
    desc_font_size: AbsoluteLength,
    icon_size: Length,
    icon_fg: Rgba,
    cursor: Cursor,
}

impl SuggestionOptionVisual {
    fn error_fallback(disabled: bool, highlighted: bool) -> Self {
        let bg = if highlighted && !disabled {
            rgb(0xe9ecf1)
        } else {
            Rgba::new(0, 0, 0, 0)
        };
        let fg = if disabled {
            rgb(0x929292)
        } else {
            rgb(0x202126)
        };
        Self {
            min_height: px(32.0).into(),
            padding_x: px(10.0).into(),
            padding_y: px(6.0).into(),
            gap: px(8.0).into(),
            radius: px(6.0).into(),
            bg: Fill::Solid(bg),
            opacity: if disabled { 0.55 } else { 1.0 },
            fg,
            font_size: px(13.5).into(),
            font_weight: 400,
            desc_fg: rgb(0x626c7b),
            desc_font_size: px(12.0).into(),
            icon_size: Length::from(px(15.0)),
            icon_fg: fg,
            cursor: if disabled {
                Cursor::NotAllowed
            } else {
                Cursor::Pointer
            },
        }
    }
}

fn tags_input_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .min_h(px(28.0))
                .px(px(7.0))
                .py(px(3.0))
                .gap(px(4.0))
                .part(PartName("tag".into()), |s| {
                    s.h(px(20.0))
                        .pl(px(6.0))
                        .pr(px(3.0))
                        .gap(px(3.0))
                        .text_size(px(11.5))
                })
                .part(PartName("tag_label".into()), |s| s.text_size(px(11.5)))
                .part(PartName("tag_remove".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("input".into()), |s| s.text_size(px(12.5)))
                .part(PartName("clear_button".into()), |s| {
                    s.w(px(18.0)).h(px(18.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .min_h(px(44.0))
                .px(px(10.0))
                .py(px(6.0))
                .gap(px(8.0))
                .part(PartName("tag".into()), |s| {
                    s.h(px(28.0))
                        .pl(px(10.0))
                        .pr(px(5.0))
                        .gap(px(5.0))
                        .text_size(px(13.5))
                })
                .part(PartName("tag_label".into()), |s| s.text_size(px(13.5)))
                .part(PartName("tag_remove".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("input".into()), |s| s.text_size(px(14.5)))
                .part(PartName("clear_button".into()), |s| {
                    s.w(px(22.0)).h(px(22.0))
                }),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_tags_input_visual(
    r: &ReadContext<'_>,
    cfg: &TagsInputStyleConfig,
    disabled_prop: &Property<bool>,
    invalid_sig: Signal<bool>,
    hovered: Signal<bool>,
    focused: Signal<bool>,
    focus_visible: Signal<bool>,
    clear_hovered: Signal<bool>,
    clear_pressed: Signal<bool>,
) -> Result<TagsInputVisual> {
    let disabled = r.read_prop(disabled_prop)?;
    let is_invalid = *r.read(invalid_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_focused = !disabled && *r.read(focused)?;
    let is_focus_visible = !disabled && *r.read(focus_visible)?;
    let is_clear_hovered = !disabled && *r.read(clear_hovered)?;
    let is_clear_pressed = !disabled && *r.read(clear_pressed)?;

    let effective_variant = if is_invalid {
        Some("invalid")
    } else {
        cfg.variant.as_deref()
    };

    let states = build_state_selector(
        disabled,
        is_hovered,
        false,
        is_focus_visible,
        is_focused,
        false,
    );
    let clear_states = build_state_selector(
        disabled,
        is_clear_hovered,
        is_clear_pressed,
        false,
        false,
        false,
    );

    let resolved = cfg.resolve_parts(
        r,
        &states,
        effective_variant,
        &[
            None,
            Some("input"),
            Some("placeholder"),
            Some("caret"),
            Some("selection"),
            Some("tag"),
            Some("popup"),
            Some("group"),
            Some("option"),
            Some("empty"),
        ],
    )?;

    let Ok((parts, animations_enabled, _)) = resolved else {
        return Ok(TagsInputVisual::error_fallback());
    };
    let clear_resolved =
        cfg.resolve_parts(r, &clear_states, effective_variant, &[Some("clear_button")])?;
    let Ok((clear_parts, _, _)) = clear_resolved else {
        return Ok(TagsInputVisual::error_fallback());
    };

    let root = &parts[0];
    let input = &parts[1];
    let placeholder = &parts[2];
    let caret = &parts[3];
    let selection = &parts[4];
    let tag = &parts[5];
    let popup = &parts[6];
    let group = &parts[7];
    let option = &parts[8];
    let empty = &parts[9];
    let clear_btn = &clear_parts[0];

    let width = if cfg.full_width {
        percent(100.0)
    } else {
        match root.width {
            Resolved::Value(w) => Length::from(w),
            Resolved::Clear => Length::Auto,
            Resolved::Unset => Length::from(px(320.0)),
        }
    };
    let min_width = match root.min_width {
        Resolved::Value(w) => Length::from(w),
        Resolved::Clear => Length::Auto,
        Resolved::Unset => Length::from(px(160.0)),
    };
    let min_height = match root.min_height {
        Resolved::Value(h) => Length::from(h),
        Resolved::Clear => Length::Auto,
        Resolved::Unset => Length::from(px(36.0)),
    };

    let fg = resolved_color(&root.foreground, rgb(0x202126));
    let (outline_style, outline_width, outline_offset, outline_color) =
        focus_ring(is_focus_visible, disabled, &root.focus_ring_color);

    Ok(TagsInputVisual {
        width,
        min_width,
        min_height,
        padding_top: resolved_px(&root.padding_top, 4.0),
        padding_right: resolved_px(&root.padding_right, 8.0),
        padding_bottom: resolved_px(&root.padding_bottom, 4.0),
        padding_left: resolved_px(&root.padding_left, 8.0),
        gap: resolved_px(&root.gap, 6.0),
        radius: resolved_px(&root.radius, 8.0).into(),
        bg: resolved_background(root, rgb(0xffffff)),
        fg,
        border_width: resolved_px(&root.border_width, 1.0),
        border_style: root.border_style.unwrap_or(BorderStyle::Solid),
        border_fill: resolved_border_fill(root, rgb(0xd9d9d9)),
        opacity: resolved_opacity(&root.opacity, 1.0),
        outline_style,
        outline_width,
        outline_offset,
        outline_color,
        input_min_width: resolved_px(&input.min_width, 88.0),
        input_font_size: resolved_px(&input.font_size, 13.5),
        input_font_weight: input.font_weight.unwrap_or(400),
        input_fg: resolved_color(&input.foreground, fg),
        placeholder_fg: resolved_color(&placeholder.foreground, rgb(0x626c7b)),
        caret_fg: resolved_color(&caret.foreground, rgb(0x1677ff)),
        caret_width: resolved_px(&caret.width, 1.5).max(px(0.5)),
        selection_bg: resolved_color(&selection.background, Rgba::new(22, 119, 255, 56)),
        clear_size: resolved_px(&clear_btn.width, 20.0),
        clear_radius: resolved_px(&clear_btn.radius, 4.0),
        clear_bg: resolved_background(clear_btn, Rgba::new(0, 0, 0, 0)),
        clear_fg: resolved_color(&clear_btn.foreground, rgb(0x626c7b)),
        chip_height: resolved_px(&tag.height, 24.0),
        popup_padding_x: resolved_px(&popup.padding_left, 4.0).into(),
        popup_padding_y: resolved_px(&popup.padding_top, 4.0),
        popup_radius: resolved_px(&popup.radius, 8.0).into(),
        popup_border_width: resolved_px(&popup.border_width, 1.0).into(),
        popup_border_style: popup.border_style.unwrap_or(BorderStyle::Solid),
        popup_border_color: resolved_color(&popup.border_color, rgb(0xe7e9ee)),
        popup_bg: resolved_background(popup, rgb(0xffffff)),
        popup_shadows: resolved_shadows(&popup.shadows),
        group_min_height: resolved_px(&group.min_height, 24.0),
        group_padding_top: resolved_px(&group.padding_top, 6.0).into(),
        group_padding_bottom: resolved_px(&group.padding_bottom, 3.0).into(),
        group_padding_left: resolved_px(&group.padding_left, 10.0).into(),
        group_padding_right: resolved_px(&group.padding_right, 10.0).into(),
        group_font_size: resolved_px(&group.font_size, 11.5).into(),
        group_font_weight: group.font_weight.unwrap_or(600),
        group_fg: resolved_color(&group.foreground, rgb(0x626c7b)),
        empty_px: resolved_px(&empty.padding_left, 12.0).into(),
        empty_py: resolved_px(&empty.padding_top, 14.0).into(),
        empty_font_size: resolved_px(&empty.font_size, 13.0).into(),
        empty_fg: resolved_color(&empty.foreground, rgb(0x626c7b)),
        option_min_height: resolved_px(&option.min_height, 32.0),
        animations_enabled,
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_chip_visual(
    r: &ReadContext<'_>,
    cfg: &TagsInputStyleConfig,
    disabled_sig: Signal<bool>,
    hovered: Signal<bool>,
    selected: Signal<bool>,
    remove_hovered: Signal<bool>,
    remove_pressed: Signal<bool>,
    pill: bool,
) -> Result<ChipVisual> {
    let disabled = *r.read(disabled_sig)?;
    let is_hovered = !disabled && *r.read(hovered)?;
    let is_selected = *r.read(selected)?;
    let is_remove_hovered = !disabled && *r.read(remove_hovered)?;
    let is_remove_pressed = !disabled && *r.read(remove_pressed)?;

    let chip_states = build_state_selector(disabled, is_hovered, false, false, is_selected, false);
    let remove_states = build_state_selector(
        disabled,
        is_remove_hovered,
        is_remove_pressed,
        false,
        is_selected,
        false,
    );

    let effective_variant = cfg.variant.as_deref();
    let chip_resolved = cfg.resolve_parts(
        r,
        &chip_states,
        effective_variant,
        &[Some("tag"), Some("tag_label")],
    )?;
    let Ok((chip_parts, _, _)) = chip_resolved else {
        return Ok(ChipVisual::error_fallback(pill));
    };
    let remove_resolved =
        cfg.resolve_parts(r, &remove_states, effective_variant, &[Some("tag_remove")])?;
    let Ok((remove_parts, _, _)) = remove_resolved else {
        return Ok(ChipVisual::error_fallback(pill));
    };

    let tag = &chip_parts[0];
    let label = &chip_parts[1];
    let remove = &remove_parts[0];

    let tag_fg = resolved_color(&tag.foreground, rgb(0x202126));
    let radius = if pill {
        px(999.0).into()
    } else {
        resolved_px(&tag.radius, 6.0).into()
    };

    Ok(ChipVisual {
        height: resolved_px(&tag.height, 24.0),
        padding_left: resolved_px(&tag.padding_left, 8.0),
        padding_right: resolved_px(&tag.padding_right, 4.0),
        gap: resolved_px(&tag.gap, 4.0),
        radius,
        bg: resolved_background(tag, rgb(0xf0f2f5)),
        border_width: resolved_px(&tag.border_width, 1.0),
        border_style: tag.border_style.unwrap_or(BorderStyle::Solid),
        border_fill: resolved_border_fill(tag, rgb(0xd9dde5)),
        opacity: resolved_opacity(&tag.opacity, 1.0),
        label_fg: resolved_color(&label.foreground, tag_fg),
        label_size: resolved_px(&label.font_size, resolved_px(&tag.font_size, 12.5).get()),
        label_weight: label.font_weight.or(tag.font_weight).unwrap_or(500),
        remove_size: resolved_px(&remove.width, 16.0),
        remove_radius: resolved_px(&remove.radius, 4.0),
        remove_bg: resolved_background(remove, Rgba::new(0, 0, 0, 0)),
        remove_fg: resolved_color(&remove.foreground, tag_fg),
    })
}

fn compute_suggestion_option_visual(
    r: &ReadContext<'_>,
    cfg: &TagsInputStyleConfig,
    disabled: bool,
    highlighted: Signal<bool>,
) -> Result<SuggestionOptionVisual> {
    let is_highlighted = !disabled && *r.read(highlighted)?;
    let states = build_state_selector(disabled, is_highlighted, false, false, false, false);
    let resolved = cfg.resolve_parts(
        r,
        &states,
        cfg.variant.as_deref(),
        &[Some("option"), Some("option_description")],
    )?;

    let Ok((parts, _, _)) = resolved else {
        return Ok(SuggestionOptionVisual::error_fallback(
            disabled,
            is_highlighted,
        ));
    };

    let option = &parts[0];
    let desc = &parts[1];
    let fg = resolved_color(&option.foreground, rgb(0x202126));

    Ok(SuggestionOptionVisual {
        min_height: resolved_px(&option.min_height, 32.0).into(),
        padding_x: resolved_px(&option.padding_left, 10.0).into(),
        padding_y: resolved_px(&option.padding_top, 6.0).into(),
        gap: resolved_px(&option.gap, 8.0).into(),
        radius: resolved_px(&option.radius, 6.0).into(),
        bg: resolved_background(option, Rgba::new(0, 0, 0, 0)),
        opacity: resolved_opacity(&option.opacity, 1.0),
        fg,
        font_size: resolved_px(&option.font_size, 13.5).into(),
        font_weight: option.font_weight.unwrap_or(400),
        desc_fg: resolved_color(&desc.foreground, rgb(0x626c7b)),
        desc_font_size: resolved_px(&desc.font_size, 12.0).into(),
        icon_size: Length::from(px(15.0)),
        icon_fg: fg,
        cursor: if disabled {
            Cursor::NotAllowed
        } else {
            Cursor::Pointer
        },
    })
}

fn sanitize_single_line(raw: &str) -> String {
    raw.chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

fn clamp_insertion(
    current: &str,
    selection: TextSelection,
    inserted: &str,
    max_length: Option<usize>,
) -> String {
    let Some(limit) = max_length else {
        return inserted.to_owned();
    };
    let range = selection.range();
    let current_chars = current.chars().count();
    let replaced_chars = current[range].chars().count();
    let remaining = limit.saturating_sub(current_chars.saturating_sub(replaced_chars));
    inserted.chars().take(remaining).collect()
}

fn set_draft_text(cx: &mut Context<'_>, draft: Signal<TextInputState>, text: &str) -> Result<()> {
    cx.update_in_place(draft, |s| {
        s.cancel_preedit();
        s.select_all();
        s.commit(text);
    })
}

fn splice_draft_text(current: &str, selection: TextSelection, inserted: &str) -> String {
    let range = selection.range();
    let mut combined = String::with_capacity(current.len() - range.len() + inserted.len());
    combined.push_str(&current[..range.start]);
    combined.push_str(inserted);
    combined.push_str(&current[range.end..]);
    combined
}

#[derive(Clone)]
struct VersionedSuggestions {
    generation: u64,
    items: Rc<[TagSuggestion]>,
}

impl PartialEq for VersionedSuggestions {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation
    }
}

#[derive(Clone)]
struct SuggestionsModel {
    source: TagSuggestionsSource,
    allow_custom: bool,
    filtering: bool,
    hide_selected: bool,
    open_on_focus: bool,
    loading: Property<bool>,
    loading_label: Property<SharedString>,
    empty_label: Property<SharedString>,
    max_popup_height: Pixels,
    placement: OverlayPlacement,
    match_trigger_width: bool,
}

#[derive(Clone)]
struct TagsCallbacks {
    on_change: Option<TagsChangeCallback>,
    on_add: Option<TagEventCallback>,
    on_remove: Option<TagEventCallback>,
    on_error: Option<TagErrorCallback>,
    on_draft_change: Option<DraftChangeCallback>,
}

impl TagsCallbacks {
    fn emit_change(&self, state: &TagsInputState, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_change {
            let tags = state.tags(cx)?;
            cb(&tags, cx)?;
        }
        Ok(())
    }

    fn emit_add(&self, tag: &SharedString, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_add {
            cb(tag, cx)?;
        }
        Ok(())
    }

    fn emit_remove(&self, tag: &SharedString, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_remove {
            cb(tag, cx)?;
        }
        Ok(())
    }

    fn emit_error(&self, err: &TagsInputError, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_error {
            cb(err, cx)?;
        }
        Ok(())
    }

    fn emit_draft_change(&self, draft: &str, cx: &mut Context<'_>) -> Result<()> {
        if let Some(cb) = &self.on_draft_change {
            cb(draft, cx)?;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct PopupController {
    open_sig: Signal<bool>,
    active_value: Signal<Option<SharedString>>,
    scroll: ListScrollHandle,
    suggestions_sig: Signal<VersionedSuggestions>,
    filtered_sig: Signal<FilteredPicker>,
    allow_custom: bool,
    loading: Property<bool>,
}

impl PopupController {
    fn is_open(&self, cx: &Context<'_>) -> Result<bool> {
        Ok(*cx.read(self.open_sig)?)
    }

    fn set_open(&self, next: bool, cx: &mut Context<'_>) -> Result<()> {
        if *cx.read(self.open_sig)? != next {
            cx.set(self.open_sig, next)?;
        }
        if !next {
            cx.set(self.active_value, None)?;
        }
        Ok(())
    }

    fn active_item_index(&self, cx: &Context<'_>) -> Result<Option<usize>> {
        let Some(ref target) = *cx.read(self.active_value)? else {
            return Ok(None);
        };
        let suggestions = cx.read(self.suggestions_sig)?;
        let filtered = cx.read(self.filtered_sig)?;
        Ok(filtered
            .enabled
            .iter()
            .find(|&&(idx, _)| {
                suggestions
                    .items
                    .get(idx)
                    .is_some_and(|item| &item.value == target)
            })
            .map(|&(idx, _)| idx))
    }

    fn step_highlight(&self, delta: isize, cx: &mut Context<'_>) -> Result<()> {
        let cur = self.active_item_index(cx)?;
        let filtered = cx.read(self.filtered_sig)?;
        let suggestions = cx.read(self.suggestions_sig)?;
        let Some((opt_idx, row_idx)) = step_picker_enabled(&filtered.enabled, cur, delta) else {
            return Ok(());
        };
        if let Some(item) = suggestions.items.get(opt_idx) {
            cx.set(self.active_value, Some(item.value.clone()))?;
            self.scroll.scroll_to(row_idx, ScrollAlignment::Nearest);
        }
        Ok(())
    }
}

#[derive(Clone)]
struct KeyHandlerConfig {
    state: TagsInputState,
    disabled_prop: Property<bool>,
    read_only_prop: Property<bool>,
    edit_blocked: Signal<bool>,
    max_draft_length: Option<usize>,
    history: Rc<RefCell<InputHistory>>,
    callbacks: TagsCallbacks,
    popup: Option<PopupController>,
}

fn submit_draft_with_callbacks(
    cx: &mut Context<'_>,
    state: &TagsInputState,
    callbacks: &TagsCallbacks,
    popup: Option<&PopupController>,
) -> Result<bool> {
    match state.submit_draft(cx)? {
        Ok(added) => {
            callbacks.emit_draft_change("", cx)?;
            callbacks.emit_add(&added, cx)?;
            callbacks.emit_change(state, cx)?;
            if let Some(popup) = popup {
                cx.set(popup.active_value, None)?;
                if state.is_limit_reached(cx)? {
                    popup.set_open(false, cx)?;
                }
            }
            Ok(true)
        }
        Err(err) => {
            callbacks.emit_error(&err, cx)?;
            Ok(false)
        }
    }
}

fn commit_suggestion_item(
    cx: &mut Context<'_>,
    state: &TagsInputState,
    callbacks: &TagsCallbacks,
    popup: &PopupController,
    value: &SharedString,
    refocus: Option<FocusHandle>,
) -> Result<()> {
    let had_draft = !state.draft(cx)?.is_empty();
    match state.add(cx, value.as_str())? {
        Ok(added) => {
            state.clear_draft(cx)?;
            if had_draft {
                callbacks.emit_draft_change("", cx)?;
            }
            callbacks.emit_add(&added, cx)?;
            callbacks.emit_change(state, cx)?;
            cx.set(popup.active_value, None)?;
            if state.is_limit_reached(cx)? {
                popup.set_open(false, cx)?;
            }
        }
        Err(err) => {
            state.set_error(cx, Some(err.clone()))?;
            callbacks.emit_error(&err, cx)?;
        }
    }
    if let Some(handle) = refocus {
        cx.focus(handle)?;
    }
    Ok(())
}

fn commit_combined_segments(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    combined: &str,
    snapshot: HistorySnapshot,
) -> Result<()> {
    let (added, err, failed_segments) =
        cfg.state.commit_segments_collecting_failed(cx, combined)?;
    if !added.is_empty() || err.is_some() {
        let next_draft = failed_segments.join(", ");
        if next_draft != snapshot.text {
            cfg.history
                .borrow_mut()
                .record_before_edit(snapshot, EditKind::Other, false);
            set_draft_text(cx, cfg.state.draft_signal(), &next_draft)?;
            cfg.callbacks.emit_draft_change(&next_draft, cx)?;
        }
        for tag in &added {
            cfg.callbacks.emit_add(tag, cx)?;
        }
        if !added.is_empty() {
            cfg.callbacks.emit_change(&cfg.state, cx)?;
        }
        if let Some(err) = &err {
            cfg.callbacks.emit_error(err, cx)?;
        }
        if let Some(popup) = &cfg.popup {
            cx.set(popup.active_value, None)?;
            if cfg.state.is_limit_reached(cx)? {
                popup.set_open(false, cx)?;
            }
        }
    }
    Ok(())
}

fn apply_committed_draft_edit(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    snapshot: HistorySnapshot,
    kind: EditKind,
    coalesce: bool,
) -> Result<()> {
    let draft_sig = cfg.state.draft_signal();
    let after = cx.read(draft_sig)?.text().to_owned();
    if after != snapshot.text {
        cfg.history
            .borrow_mut()
            .record_before_edit(snapshot, kind, coalesce);
        cfg.state.cancel_selection(cx)?;
        cfg.callbacks.emit_draft_change(&after, cx)?;
        if let Some(popup) = &cfg.popup
            && !popup.is_open(cx)?
        {
            popup.set_open(true, cx)?;
        }
    }
    Ok(())
}

fn insert_draft_text(
    cx: &mut Context<'_>,
    cfg: &KeyHandlerConfig,
    raw: &str,
    coalesce: bool,
) -> Result<()> {
    let text = sanitize_single_line(raw);
    if text.is_empty() {
        return Ok(());
    }
    let draft_sig = cfg.state.draft_signal();
    let snapshot = {
        let s = cx.read(draft_sig)?;
        HistorySnapshot {
            text: s.text().to_owned(),
            selection: s.selection(),
        }
    };
    let bounded = clamp_insertion(
        &snapshot.text,
        snapshot.selection,
        &text,
        cfg.max_draft_length,
    );
    if bounded.is_empty() && snapshot.selection.range().is_empty() {
        return Ok(());
    }
    cx.update_in_place(draft_sig, |s| s.commit(&bounded))?;
    apply_committed_draft_edit(cx, cfg, snapshot, EditKind::Insert, coalesce)
}

fn handle_paste(cx: &mut KeyDownContext<'_>, cfg: &KeyHandlerConfig) -> Result<()> {
    let read = cx.clipboard().read_text();
    let mut pinned = Box::pin(read);
    let waker = Waker::noop();
    let mut task_cx = TaskContext::from_waker(waker);
    let draft_sig = cfg.state.draft_signal();
    match pinned.as_mut().poll(&mut task_cx) {
        Poll::Ready(Ok(Some(text))) => {
            if !text.is_empty() && cx.read(draft_sig)?.preedit().is_none() {
                let delimiters = cfg.state.options(cx)?.delimiters;
                let has_split = text
                    .chars()
                    .any(|c| c == '\n' || c == '\r' || delimiters.contains(&c));
                if has_split {
                    let snapshot = {
                        let s = cx.read(draft_sig)?;
                        HistorySnapshot {
                            text: s.text().to_owned(),
                            selection: s.selection(),
                        }
                    };
                    let combined = splice_draft_text(&snapshot.text, snapshot.selection, &text);
                    commit_combined_segments(cx, cfg, &combined, snapshot)?;
                } else {
                    insert_draft_text(cx, cfg, &text, false)?;
                }
            }
            return Ok(());
        }
        Poll::Ready(Ok(None)) => return Ok(()),
        Poll::Ready(Err(err)) => {
            log::warn!("Clipboard paste failed: {err}");
            return Ok(());
        }
        Poll::Pending => {}
    }

    let focus = cx.focus_session();
    let max_draft_length = cfg.max_draft_length;
    let history = Rc::clone(&cfg.history);
    let edit_blocked = cfg.edit_blocked;
    let state = cfg.state.clone();
    let callbacks = cfg.callbacks.clone();
    cx.spawn(move |async_cx| async move {
        match pinned.await {
            Ok(Some(text)) if focus.is_current() && !text.is_empty() => {
                let editable = async_cx.read(draft_sig, |s| s.preedit().is_none())?;
                let is_blocked = async_cx.read(edit_blocked, |b| *b)?;
                if editable && !is_blocked {
                    let sanitized = sanitize_single_line(&text);
                    let mut changed_text: Option<HistorySnapshot> = None;
                    async_cx.update_in_place(draft_sig, |s| {
                        let snapshot = HistorySnapshot {
                            text: s.text().to_owned(),
                            selection: s.selection(),
                        };
                        let bounded = clamp_insertion(
                            &snapshot.text,
                            snapshot.selection,
                            &sanitized,
                            max_draft_length,
                        );
                        if !bounded.is_empty() || !snapshot.selection.range().is_empty() {
                            s.commit(&bounded);
                            if s.text() != snapshot.text {
                                changed_text = Some(snapshot);
                            }
                        }
                    })?;
                    if let Some(snapshot) = changed_text {
                        history
                            .borrow_mut()
                            .record_before_edit(snapshot, EditKind::Insert, false);
                        let _ = async_cx.set(state.selected_id_signal(), None);
                        let _ = async_cx.set(state.error_signal(), None);
                        let _ = callbacks;
                    }
                }
            }
            Err(err) => log::warn!("Async clipboard paste failed: {err}"),
            _ => {}
        }
        Ok(())
    });
    Ok(())
}

fn handle_key_down(
    event: &KeyEvent,
    cx: &mut KeyDownContext<'_>,
    cfg: &KeyHandlerConfig,
) -> Result<()> {
    if cfg.disabled_prop.read_in(cx)? {
        return Ok(());
    }
    let draft_sig = cfg.state.draft_signal();
    if cx.read(draft_sig)?.preedit().is_some() {
        return Ok(());
    }

    let read_only = cfg.read_only_prop.read_in(cx)?;
    let mods = event.modifiers;
    let secondary_shortcut = mods.is_secondary_shortcut();
    let word_jump = mods.is_word_modifier();
    let line_jump = mods.is_line_modifier();

    if secondary_shortcut
        && !matches!(
            event.key,
            Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::Backspace
                | Key::Delete
        )
    {
        let normalized_key = match &event.key {
            Key::Character(ch) => Key::Character(ch.to_ascii_lowercase()),
            other => other.clone(),
        };
        match normalized_key {
            Key::Character('a') if !mods.shift => {
                cx.update_in_place(draft_sig, TextInputState::select_all)?;
            }
            Key::Character(ch @ ('c' | 'x')) if !mods.shift => {
                let selected = cx.read(draft_sig)?.selected_text().to_owned();
                if !selected.is_empty() {
                    let write = cx.clipboard().write_text_async(selected);
                    cx.spawn(move |_| write);
                    if ch == 'x' && !read_only {
                        let snapshot = {
                            let s = cx.read(draft_sig)?;
                            HistorySnapshot {
                                text: s.text().to_owned(),
                                selection: s.selection(),
                            }
                        };
                        cx.update_in_place(draft_sig, |s| s.commit(""))?;
                        apply_committed_draft_edit(cx, cfg, snapshot, EditKind::Delete, false)?;
                    }
                }
            }
            Key::Character('v') if !mods.shift => {
                if !read_only {
                    handle_paste(cx, cfg)?;
                }
            }
            Key::Character('z') => {
                if !read_only {
                    let current = {
                        let s = cx.read(draft_sig)?;
                        HistorySnapshot {
                            text: s.text().to_owned(),
                            selection: s.selection(),
                        }
                    };
                    let restored = if mods.shift {
                        cfg.history.borrow_mut().redo(current.clone())
                    } else {
                        cfg.history.borrow_mut().undo(current.clone())
                    };
                    if let Some(target) = restored {
                        let changed = target.text != current.text;
                        let target_text = target.text.clone();
                        cx.update_in_place(draft_sig, |s| {
                            let len = s.text().len();
                            let _ = s.select(TextSelection {
                                anchor: 0,
                                head: len,
                            });
                            s.commit(&target.text);
                            let _ = s.select(target.selection);
                        })?;
                        if changed {
                            cfg.state.cancel_selection(cx)?;
                            cfg.callbacks.emit_draft_change(&target_text, cx)?;
                        }
                    }
                }
            }
            Key::Character('y') if !mods.shift => {
                if !read_only {
                    let current = {
                        let s = cx.read(draft_sig)?;
                        HistorySnapshot {
                            text: s.text().to_owned(),
                            selection: s.selection(),
                        }
                    };
                    if let Some(target) = cfg.history.borrow_mut().redo(current.clone()) {
                        let changed = target.text != current.text;
                        let target_text = target.text.clone();
                        cx.update_in_place(draft_sig, |s| {
                            let len = s.text().len();
                            let _ = s.select(TextSelection {
                                anchor: 0,
                                head: len,
                            });
                            s.commit(&target.text);
                            let _ = s.select(target.selection);
                        })?;
                        if changed {
                            cfg.state.cancel_selection(cx)?;
                            cfg.callbacks.emit_draft_change(&target_text, cx)?;
                        }
                    }
                }
            }
            Key::Named(NamedKey::Home) => {
                cx.update_in_place(draft_sig, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::Start);
                    } else {
                        s.move_caret(CaretMove::Start);
                    }
                })?;
            }
            Key::Named(NamedKey::End) => {
                cx.update_in_place(draft_sig, |s| {
                    if mods.shift {
                        s.extend_selection(CaretMove::End);
                    } else {
                        s.move_caret(CaretMove::End);
                    }
                })?;
            }
            _ => return Ok(()),
        }
        cx.prevent_default();
        return Ok(());
    }

    match &event.key {
        Key::Character(ch) if !mods.control && !mods.meta && !mods.alt && !ch.is_control() => {
            if !read_only {
                let delimiters = cfg.state.options(cx)?.delimiters;
                if delimiters.contains(ch) {
                    let draft_text = cx.read(draft_sig)?.text().to_owned();
                    if !draft_text.trim().is_empty() {
                        submit_draft_with_callbacks(
                            cx,
                            &cfg.state,
                            &cfg.callbacks,
                            cfg.popup.as_ref(),
                        )?;
                    } else if !draft_text.is_empty() {
                        cfg.state.clear_draft(cx)?;
                        cfg.callbacks.emit_draft_change("", cx)?;
                    }
                } else {
                    let mut buf = [0; 4];
                    insert_draft_text(cx, cfg, ch.encode_utf8(&mut buf), true)?;
                }
            }
        }
        Key::Text(value)
            if !mods.control && !mods.meta && !mods.alt && !value.chars().any(char::is_control) =>
        {
            if !read_only {
                let delimiters = cfg.state.options(cx)?.delimiters;
                if value.chars().any(|c| delimiters.contains(&c)) {
                    let snapshot = {
                        let s = cx.read(draft_sig)?;
                        HistorySnapshot {
                            text: s.text().to_owned(),
                            selection: s.selection(),
                        }
                    };
                    let combined = splice_draft_text(&snapshot.text, snapshot.selection, value);
                    commit_combined_segments(cx, cfg, &combined, snapshot)?;
                } else {
                    insert_draft_text(cx, cfg, value, true)?;
                }
            }
        }
        Key::Named(NamedKey::Enter) if !mods.control && !mods.meta && !mods.alt => {
            if read_only {
                return Ok(());
            }
            if let Some(popup) = &cfg.popup {
                let is_open = popup.is_open(cx)?;
                let loading_now = popup.loading.read_in(cx)?;
                if is_open && !loading_now {
                    if let Some(idx) = popup.active_item_index(cx)? {
                        let val = cx
                            .read(popup.suggestions_sig)?
                            .items
                            .get(idx)
                            .map(|item| item.value.clone());
                        if let Some(val) = val {
                            commit_suggestion_item(
                                cx,
                                &cfg.state,
                                &cfg.callbacks,
                                popup,
                                &val,
                                None,
                            )?;
                            cx.prevent_default();
                            return Ok(());
                        }
                    } else if !popup.allow_custom {
                        let draft_trimmed = cx.read(draft_sig)?.text().trim().to_owned();
                        if !draft_trimmed.is_empty() {
                            let matched_val = {
                                let suggestions = cx.read(popup.suggestions_sig)?;
                                let filtered = cx.read(popup.filtered_sig)?;
                                filtered.enabled.iter().find_map(|&(idx, _)| {
                                    suggestions.items.get(idx).and_then(|item| {
                                        if item.label.eq_ignore_ascii_case(&draft_trimmed)
                                            || item.value.eq_ignore_ascii_case(&draft_trimmed)
                                        {
                                            Some(item.value.clone())
                                        } else {
                                            None
                                        }
                                    })
                                })
                            };
                            if let Some(val) = matched_val {
                                commit_suggestion_item(
                                    cx,
                                    &cfg.state,
                                    &cfg.callbacks,
                                    popup,
                                    &val,
                                    None,
                                )?;
                            } else {
                                let err = TagsInputError::Invalid(SharedString::from_static(
                                    "Select a suggested tag",
                                ));
                                cfg.state.set_error(cx, Some(err.clone()))?;
                                cfg.callbacks.emit_error(&err, cx)?;
                            }
                            cx.prevent_default();
                            return Ok(());
                        }
                    }
                } else if !popup.allow_custom {
                    if !is_open {
                        popup.set_open(true, cx)?;
                    }
                    cx.prevent_default();
                    return Ok(());
                }
            }
            submit_draft_with_callbacks(cx, &cfg.state, &cfg.callbacks, cfg.popup.as_ref())?;
        }
        Key::Named(NamedKey::Escape) => {
            if let Some(popup) = &cfg.popup
                && popup.is_open(cx)?
            {
                popup.set_open(false, cx)?;
                cx.prevent_default();
                return Ok(());
            }
            if cfg.state.selected_index(cx)?.is_some() || cfg.state.error(cx)?.is_some() {
                cfg.state.cancel_selection(cx)?;
            } else {
                return Ok(());
            }
        }
        Key::Named(NamedKey::Tab) if !mods.control && !mods.alt && !mods.meta => {
            if let Some(popup) = &cfg.popup
                && popup.is_open(cx)?
            {
                popup.set_open(false, cx)?;
            }
            return Ok(());
        }
        Key::Named(NamedKey::ArrowDown) if !mods.control && !mods.meta && !mods.alt => {
            let Some(popup) = &cfg.popup else {
                return Ok(());
            };
            if !popup.is_open(cx)? {
                popup.set_open(true, cx)?;
            } else {
                popup.step_highlight(1, cx)?;
            }
        }
        Key::Named(NamedKey::ArrowUp) if !mods.control && !mods.meta && !mods.alt => {
            let Some(popup) = &cfg.popup else {
                return Ok(());
            };
            if !popup.is_open(cx)? {
                popup.set_open(true, cx)?;
            } else {
                popup.step_highlight(-1, cx)?;
            }
        }
        &Key::ArrowLeft | &Key::ArrowRight
            if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) =>
        {
            let draft_empty = cx.read(draft_sig)?.text().is_empty();
            if draft_empty && !mods.shift && !mods.control && !mods.meta && !mods.alt {
                cfg.state
                    .navigate_selection(cx, event.key == Key::ArrowRight)?;
            } else {
                let movement = match event.key {
                    Key::ArrowLeft if line_jump => CaretMove::Start,
                    Key::ArrowRight if line_jump => CaretMove::End,
                    Key::ArrowLeft if word_jump => CaretMove::PreviousWord,
                    Key::ArrowRight if word_jump => CaretMove::NextWord,
                    Key::ArrowLeft => CaretMove::Previous,
                    _ => CaretMove::Next,
                };
                cx.update_in_place(draft_sig, |s| {
                    if mods.shift {
                        s.extend_selection(movement);
                    } else {
                        s.move_caret(movement);
                    }
                })?;
            }
        }
        &Key::Home | &Key::End if !mods.control && !mods.meta && !mods.alt => {
            let movement = match event.key {
                Key::Home => CaretMove::Start,
                _ => CaretMove::End,
            };
            cx.update_in_place(draft_sig, |s| {
                if mods.shift {
                    s.extend_selection(movement);
                } else {
                    s.move_caret(movement);
                }
            })?;
        }
        &Key::Backspace if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                let draft_empty = cx.read(draft_sig)?.text().is_empty();
                if draft_empty && !line_jump && !word_jump && !mods.shift {
                    if let Some(removed) = cfg.state.backspace_empty(cx)? {
                        cfg.callbacks.emit_remove(&removed, cx)?;
                        cfg.callbacks.emit_change(&cfg.state, cx)?;
                    }
                } else {
                    let snapshot = {
                        let s = cx.read(draft_sig)?;
                        HistorySnapshot {
                            text: s.text().to_owned(),
                            selection: s.selection(),
                        }
                    };
                    cx.update_in_place(draft_sig, |s| {
                        if s.selection().range().is_empty() {
                            if line_jump {
                                s.extend_selection(CaretMove::Start);
                            } else if word_jump {
                                s.extend_selection(CaretMove::PreviousWord);
                            }
                        }
                        s.backspace();
                    })?;
                    apply_committed_draft_edit(
                        cx,
                        cfg,
                        snapshot,
                        EditKind::Delete,
                        !word_jump && !line_jump,
                    )?;
                }
            }
        }
        &Key::Delete if line_jump || word_jump || (!mods.control && !mods.meta && !mods.alt) => {
            if !read_only {
                let draft_empty = cx.read(draft_sig)?.text().is_empty();
                if draft_empty && cfg.state.selected_index(cx)?.is_some() {
                    if let Some(removed) = cfg.state.delete_selected(cx)? {
                        cfg.callbacks.emit_remove(&removed, cx)?;
                        cfg.callbacks.emit_change(&cfg.state, cx)?;
                    }
                } else {
                    let snapshot = {
                        let s = cx.read(draft_sig)?;
                        HistorySnapshot {
                            text: s.text().to_owned(),
                            selection: s.selection(),
                        }
                    };
                    cx.update_in_place(draft_sig, |s| {
                        if s.selection().range().is_empty() {
                            if line_jump {
                                s.extend_selection(CaretMove::End);
                            } else if word_jump {
                                s.extend_selection(CaretMove::NextWord);
                            }
                        }
                        s.delete_forward();
                    })?;
                    apply_committed_draft_edit(
                        cx,
                        cfg,
                        snapshot,
                        EditKind::Delete,
                        !word_jump && !line_jump,
                    )?;
                }
            }
        }
        _ => return Ok(()),
    }

    cx.prevent_default();
    Ok(())
}

/// Wrapping multi-tag chip input widget (`"tags_input"` recipe) bound to a [`TagsInputState`].
pub struct TagsInput {
    state: TagsInputState,
    placeholder: Property<SharedString>,
    accessible_label: Property<SharedString>,
    disabled: Property<bool>,
    read_only: Property<bool>,
    invalid: Property<bool>,
    max_draft_length: Option<usize>,
    clearable: bool,
    pill_tags: bool,
    auto_focus: bool,
    focus_handle: Option<FocusHandle>,
    prefix_icon: Option<IconSource>,
    suggestions: Option<SuggestionsModel>,
    on_change: Option<TagsChangeCallback>,
    on_add: Option<TagEventCallback>,
    on_remove: Option<TagEventCallback>,
    on_error: Option<TagErrorCallback>,
    on_draft_change: Option<DraftChangeCallback>,
    on_focus: Option<VoidCallback>,
    on_blur: Option<VoidCallback>,
    full_width: bool,
    variant: Option<String>,
    size: Option<ControlSize>,
    icons: WidgetIcons,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    transition_duration: Duration,
}

impl TagsInput {
    /// Creates a [`TagsInput`] bound to retained reactive `state`.
    pub fn new(state: TagsInputState) -> Self {
        Self {
            state,
            placeholder: Property::from(SharedString::from_static("Add a tag...")),
            accessible_label: Property::from(SharedString::from_static("Tags")),
            disabled: Property::from(false),
            read_only: Property::from(false),
            invalid: Property::from(false),
            max_draft_length: None,
            clearable: false,
            pill_tags: false,
            auto_focus: false,
            focus_handle: None,
            prefix_icon: None,
            suggestions: None,
            on_change: None,
            on_add: None,
            on_remove: None,
            on_error: None,
            on_draft_change: None,
            on_focus: None,
            on_blur: None,
            full_width: false,
            variant: None,
            size: None,
            icons: WidgetIcons::default(),
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
            style: StylePatch::default(),
            dynamic_style: None,
            transition_duration: Duration::from_millis(140),
        }
    }

    /// Sets placeholder text displayed when the draft buffer is empty.
    pub fn placeholder(mut self, text: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Sets the semantic accessible label announced for the group and draft editor.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Controls whether interaction, editing, focus, and chip removal are disabled.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Prevents adding or removing tags while keeping focus and copying available.
    pub fn read_only(mut self, read_only: impl Into<Property<bool>>) -> Self {
        self.read_only = read_only.into();
        self
    }

    /// Forces the `"invalid"` visual variant in addition to [`TagsInputState::error_signal`].
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Limits accepted draft input length in Unicode scalar characters.
    pub fn max_draft_length(mut self, limit: usize) -> Self {
        self.max_draft_length = Some(limit);
        self
    }

    /// Shows a trailing clear-all button when tags or draft text are non-empty and editable.
    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    /// Uses fully rounded pill corners on tag chips when `true`.
    pub fn pill_tags(mut self, pill: bool) -> Self {
        self.pill_tags = pill;
        self
    }

    /// Requests initial focus when mounted.
    pub fn auto_focus(mut self, auto_focus: bool) -> Self {
        self.auto_focus = auto_focus;
        self
    }

    /// Reuses an application-managed [`FocusHandle`] for the inline draft editor.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Displays an optional leading icon inside the left edge of the frame.
    pub fn prefix_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.prefix_icon = Some(icon.into());
        self
    }

    /// Enables an anchored autocomplete suggestions popup populated from `suggestions`.
    pub fn suggestions(mut self, suggestions: impl IntoTagSuggestions) -> Self {
        let model = self.suggestions.get_or_insert_with(|| SuggestionsModel {
            source: TagSuggestionsSource::Fixed(Rc::from([])),
            allow_custom: true,
            filtering: true,
            hide_selected: true,
            open_on_focus: true,
            loading: Property::from(false),
            loading_label: Property::from(SharedString::from_static("Loading...")),
            empty_label: Property::from(SharedString::from_static("No matching tags")),
            max_popup_height: px(240.0),
            placement: OverlayPlacement::Below,
            match_trigger_width: true,
        });
        model.source = suggestions.into_tag_suggestions().0;
        self
    }

    fn suggestions_mut(&mut self) -> &mut SuggestionsModel {
        self.suggestions.get_or_insert_with(|| SuggestionsModel {
            source: TagSuggestionsSource::Fixed(Rc::from([])),
            allow_custom: true,
            filtering: true,
            hide_selected: true,
            open_on_focus: true,
            loading: Property::from(false),
            loading_label: Property::from(SharedString::from_static("Loading...")),
            empty_label: Property::from(SharedString::from_static("No matching tags")),
            max_popup_height: px(240.0),
            placement: OverlayPlacement::Below,
            match_trigger_width: true,
        })
    }

    /// Controls whether pressing `Enter` can create custom tags outside configured [`Self::suggestions`] (default `true`).
    pub fn allow_custom(mut self, allow: bool) -> Self {
        self.suggestions_mut().allow_custom = allow;
        self
    }

    /// Enables or disables built-in local filtering of [`Self::suggestions`] by draft text (default `true`).
    pub fn filtering(mut self, filtering: bool) -> Self {
        self.suggestions_mut().filtering = filtering;
        self
    }

    /// Hides suggestions that already exist in committed tags unless duplicates are allowed (default `true`).
    pub fn hide_selected_suggestions(mut self, hide: bool) -> Self {
        self.suggestions_mut().hide_selected = hide;
        self
    }

    /// Controls whether focusing the input opens the suggestions popup automatically (default `true`).
    pub fn open_on_focus(mut self, open: bool) -> Self {
        self.suggestions_mut().open_on_focus = open;
        self
    }

    /// Displays the loading message and suspends suggestion selection while `loading` is `true`.
    pub fn loading(mut self, loading: impl Into<Property<bool>>) -> Self {
        self.suggestions_mut().loading = loading.into();
        self
    }

    /// Sets the status message displayed inside the suggestions popup while [`Self::loading`] is `true`.
    pub fn loading_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.suggestions_mut().loading_label = label.into();
        self
    }

    /// Sets the message displayed inside the suggestions popup when no suggestions match.
    pub fn empty_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.suggestions_mut().empty_label = label.into();
        self
    }

    /// Sets the maximum height of the suggestions popup container.
    pub fn max_popup_height(mut self, height: Pixels) -> Self {
        self.suggestions_mut().max_popup_height = height.max(px(80.0));
        self
    }

    /// Preferred placement side for the suggestions popup.
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.suggestions_mut().placement = placement;
        self
    }

    /// Matches the suggestions popup width to the `TagsInput` trigger width (default `true`).
    pub fn match_trigger_width(mut self, match_width: bool) -> Self {
        self.suggestions_mut().match_trigger_width = match_width;
        self
    }

    /// Registers a callback invoked after any user mutation adds, removes, or clears tags.
    pub fn on_change(
        mut self,
        handler: impl Fn(&[SharedString], &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked for each tag added by user interaction.
    pub fn on_add(
        mut self,
        handler: impl Fn(&SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_add = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked whenever a tag is removed by user interaction.
    pub fn on_remove(
        mut self,
        handler: impl Fn(&SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_remove = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when user submission fails validation.
    pub fn on_error(
        mut self,
        handler: impl Fn(&TagsInputError, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_error = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when keyboard or clear edits mutate the draft text.
    pub fn on_draft_change(
        mut self,
        handler: impl Fn(&str, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_draft_change = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when focus enters the widget.
    pub fn on_focus(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_focus = Some(Rc::new(handler));
        self
    }

    /// Registers a callback invoked when focus leaves the entire widget.
    pub fn on_blur(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_blur = Some(Rc::new(handler));
        self
    }

    /// Expands the container width to `100%` of its parent.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Selects a named recipe variant (`"outline"`, `"filled"`, `"subtle"`, or `"invalid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Merges widget-level [`WidgetIcons`] overrides.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = self.icons.merge(&icons);
        self
    }

    /// Overrides the icon used for chip remove and clear-all buttons.
    pub fn clear_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.clear = Some(icon.into());
        self
    }

    /// Sets transition duration for border/background/outline changes (`Duration::ZERO` disables motion).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this widget to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this widget's scopes, style patch, and optional variant against `context`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "tags_input",
            TAGS_INPUT_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for TagsInput {
    type Part = TagsInputPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for TagsInput {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = resolve_icons(cx, &self.icons);

        let hovered = cx.signal(false);
        let focused = cx.signal(false);
        let focus_visible = cx.signal(false);
        let clear_hovered = cx.signal(false);
        let clear_pressed = cx.signal(false);
        let history = Rc::new(RefCell::new(InputHistory::default()));
        let focus_handle = self.focus_handle.unwrap_or_default();

        let state = self.state;
        let draft_sig = state.draft_signal();
        let entries_sig = state.entries_signal();
        let selected_id_sig = state.selected_id_signal();
        let error_sig = state.error_signal();
        let options_sig = state.options_signal();

        let _ = cx.update_in_place(draft_sig, |s| s.set_masked(false));

        let disabled_prop = self.disabled.clone();
        let disabled_sig = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("tags_input disabled signal");
        let read_only_prop = self.read_only.clone();
        let read_only_sig = cx
            .derived({
                let read_only_prop = read_only_prop.clone();
                move |r| Ok(r.read_prop(&read_only_prop)?)
            })
            .expect("tags_input read_only signal");

        let invalid_prop = self.invalid.clone();
        let effective_invalid = cx
            .derived({
                let invalid_prop = invalid_prop.clone();
                move |r| Ok(r.read_prop(&invalid_prop)? || r.read(error_sig)?.is_some())
            })
            .expect("tags_input invalid signal");

        let style_cfg = Rc::new(TagsInputStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(tags_input_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
            full_width: self.full_width,
            transition_duration: self.transition_duration,
        });

        let visual = cx
            .derived({
                let cfg = Rc::clone(&style_cfg);
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    compute_tags_input_visual(
                        r,
                        &cfg,
                        &disabled_prop,
                        effective_invalid,
                        hovered,
                        focused,
                        focus_visible,
                        clear_hovered,
                        clear_pressed,
                    )
                }
            })
            .expect("tags_input visual signal");

        let initial_visual = cx.read(visual).expect("tags_input visual").clone();
        let timing = if initial_visual.animations_enabled {
            Transition::new(self.transition_duration).ease_out()
        } else {
            Transition::new(Duration::ZERO)
        };

        let edit_blocked = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                let read_only_prop = read_only_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)? || r.read_prop(&read_only_prop)?)
            })
            .expect("tags_input edit_blocked");
        let ime_enabled = cx
            .derived(move |r| Ok(!*r.read(edit_blocked)?))
            .expect("tags_input ime_enabled");

        let show_placeholder = cx
            .derived(move |r| {
                let draft = r.read(draft_sig)?;
                if !draft.text().is_empty() || draft.preedit().is_some() {
                    return Ok(false);
                }
                let limit = r.read(options_sig)?.max_tags;
                let count = r.read(entries_sig)?.len();
                Ok(!limit.is_some_and(|max| count >= max))
            })
            .expect("tags_input placeholder visibility");

        let show_clear = cx
            .derived(move |r| {
                if !self.clearable || *r.read(disabled_sig)? || *r.read(read_only_sig)? {
                    return Ok(false);
                }
                Ok(!r.read(entries_sig)?.is_empty() || !r.read(draft_sig)?.text().is_empty())
            })
            .expect("tags_input clear visibility");

        let callbacks = TagsCallbacks {
            on_change: self.on_change,
            on_add: self.on_add,
            on_remove: self.on_remove,
            on_error: self.on_error,
            on_draft_change: self.on_draft_change,
        };

        let mut popup_overlay_spec: Option<PopupOverlaySpec> = None;
        let popup_ctrl = if let Some(suggestions_model) = self.suggestions {
            let anchor = AnchorHandle::new();
            let group_sem = SemanticHandle::new();
            let listbox_sem = SemanticHandle::new();
            let open_sig = cx.signal(false);
            let active_value = cx.signal(None::<SharedString>);
            let scroll = ListScrollHandle::new();
            let gen_counter = Rc::new(Cell::new(0u64));
            let last_key = Rc::new(RefCell::new((String::new(), 0usize, 0usize, false)));

            let source = suggestions_model.source.clone();
            let hide_selected = suggestions_model.hide_selected;
            let suggestions_sig = cx
                .derived(move |r| {
                    let all = source.read_rc(r)?;
                    let options = r.read(options_sig)?;
                    let entries = r.read(entries_sig)?;
                    let items: Rc<[TagSuggestion]> = if hide_selected && !options.allow_duplicates {
                        let filtered: Vec<TagSuggestion> = all
                            .iter()
                            .filter(|s| {
                                !entries.iter().any(|e| {
                                    if options.case_sensitive {
                                        e.text == s.value || e.text == s.label
                                    } else {
                                        e.text.eq_ignore_ascii_case(&s.value)
                                            || e.text.eq_ignore_ascii_case(&s.label)
                                    }
                                })
                            })
                            .cloned()
                            .collect();
                        Rc::from(filtered)
                    } else {
                        all
                    };
                    let generation = gen_counter.get().wrapping_add(1);
                    gen_counter.set(generation);
                    Ok(VersionedSuggestions { generation, items })
                })
                .expect("tags_input eligible suggestions");

            let filtering = suggestions_model.filtering;
            let loading_prop = suggestions_model.loading.clone();
            let filtered_sig = cx
                .derived(move |r| {
                    let snap = r.read(suggestions_sig)?;
                    let query = r.read(draft_sig)?.text();
                    let loading = r.read_prop(&loading_prop)?;
                    Ok(filter_and_group(
                        snap.items.iter().map(|opt| PickerCandidate {
                            label: opt.label.as_ref(),
                            description: opt.description.as_deref(),
                            keywords: opt.keywords.as_ref(),
                            group: opt.group.as_ref(),
                            disabled: opt.disabled,
                        }),
                        query,
                        filtering,
                        loading,
                    ))
                })
                .expect("tags_input filtered suggestions");

            let list_gen = Rc::new(Cell::new(1u64));
            let row_keys = cx
                .derived({
                    let list_gen = Rc::clone(&list_gen);
                    let last_key = Rc::clone(&last_key);
                    move |r| {
                        let snap = r.read(suggestions_sig)?;
                        let filtered = r.read(filtered_sig)?;
                        let query = r.read(draft_sig)?.text().to_owned();
                        let cur_key = (
                            query,
                            filtered.rows.len(),
                            snap.items.len(),
                            snap.generation != 0,
                        );
                        let mut prev = last_key.borrow_mut();
                        if *prev != cur_key {
                            list_gen.set(list_gen.get().wrapping_add(1));
                            *prev = cur_key;
                        }
                        let generation = list_gen.get();
                        Ok(filtered
                            .rows
                            .iter()
                            .map(|row| match row {
                                PickerRow::Group(name) => PickerRowKey::Group {
                                    generation,
                                    name: name.clone(),
                                },
                                PickerRow::Item(index) => PickerRowKey::Item {
                                    generation,
                                    index: *index,
                                },
                            })
                            .collect::<Vec<_>>())
                    }
                })
                .expect("tags_input popup row keys");

            let has_rows = cx
                .derived(move |r| Ok(!r.read(row_keys)?.is_empty()))
                .expect("tags_input has_rows");
            let active_idx = cx
                .derived(move |r| {
                    let Some(ref target) = *r.read(active_value)? else {
                        return Ok(None);
                    };
                    let snap = r.read(suggestions_sig)?;
                    let filtered = r.read(filtered_sig)?;
                    Ok(filtered
                        .enabled
                        .iter()
                        .find(|&&(idx, _)| {
                            snap.items
                                .get(idx)
                                .is_some_and(|item| &item.value == target)
                        })
                        .map(|&(idx, _)| idx))
                })
                .expect("tags_input active_idx");
            let max_popup_height = suggestions_model.max_popup_height;
            let list_height = cx
                .derived(move |r| {
                    let snap = r.read(suggestions_sig)?;
                    let filtered = r.read(filtered_sig)?;
                    let tv = r.read(visual)?;
                    let row_h = tv.option_min_height.get().max(24.0);
                    let group_h = tv.group_min_height.get().max(20.0);
                    let total: f32 = filtered
                        .rows
                        .iter()
                        .map(|row| match row {
                            PickerRow::Group(_) => group_h,
                            PickerRow::Item(idx) => {
                                if snap
                                    .items
                                    .get(*idx)
                                    .is_some_and(|item| item.description.is_some())
                                {
                                    row_h + DESCRIPTION_EXTRA_HEIGHT_PX
                                } else {
                                    row_h
                                }
                            }
                        })
                        .sum();
                    let max_list_h =
                        (max_popup_height.get() - POPUP_VERTICAL_PADDING_PX).max(row_h);
                    Ok(Length::from(px(total.clamp(1.0, max_list_h))))
                })
                .expect("tags_input popup list height");

            let ctrl = PopupController {
                open_sig,
                active_value,
                scroll,
                suggestions_sig,
                filtered_sig,
                allow_custom: suggestions_model.allow_custom,
                loading: suggestions_model.loading.clone(),
            };
            popup_overlay_spec = Some(PopupOverlaySpec {
                model: suggestions_model,
                popup: ctrl.clone(),
                has_rows,
                active_idx,
                row_keys,
                list_height,
                anchor,
                group_sem,
                listbox_sem,
            });
            Some(ctrl)
        } else {
            None
        };

        let key_cfg = KeyHandlerConfig {
            state: state.clone(),
            disabled_prop: disabled_prop.clone(),
            read_only_prop: read_only_prop.clone(),
            edit_blocked,
            max_draft_length: self.max_draft_length,
            history: Rc::clone(&history),
            callbacks: callbacks.clone(),
            popup: popup_ctrl.clone(),
        };

        let pill_tags = self.pill_tags;
        let remove_icon_source = resolved_icons.resolve(BuiltinIcon::Clear);
        let clear_icon_source = remove_icon_source.clone();

        let prefix_el: Option<AnyElement> = self.prefix_icon.map(|source| {
            let fg = cx
                .derived(move |r| Ok(r.read(visual)?.clear_fg))
                .expect("tags_input prefix icon color");
            div()
                .flex_shrink(0.0)
                .flex()
                .items_center()
                .justify_center()
                .child(source.render(
                    &IconContext {
                        size: Property::from(Length::from(px(15.0))),
                        color: fg,
                    },
                    cx,
                ))
                .into_element()
        });

        let accessible_label = self.accessible_label;
        let placeholder = self.placeholder;

        let mut editable = div()
            .relative()
            .flex()
            .flex_row()
            .w_full()
            .h_full()
            .items_center()
            .overflow_hidden()
            .cursor(
                disabled_prop
                    .clone()
                    .map(|d| if d { Cursor::NotAllowed } else { Cursor::Text }),
            )
            .role(Role::TextInput)
            .label(accessible_label.clone())
            .read_only(read_only_prop.clone())
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.clone().map(|d| !d))
            .track_focus(focus_handle)
            .text_input_with_purpose(draft_sig, TextInputPurpose::Text)
            .text_input_ime(ime_enabled)
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| cx.set(focus_visible, false))
            .on_pointer_down({
                let state = state.clone();
                let disabled_prop = disabled_prop.clone();
                let popup_ctrl = popup_ctrl.clone();
                let open_on_focus = popup_overlay_spec
                    .as_ref()
                    .is_some_and(|spec| spec.model.open_on_focus);
                move |_, cx| {
                    if !disabled_prop.read_in(cx)? {
                        state.select_id(cx, None)?;
                        if open_on_focus && let Some(popup) = &popup_ctrl {
                            popup.set_open(true, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_text_input_action(TextInputAction::Done, {
                let state = state.clone();
                let callbacks = callbacks.clone();
                let popup_ctrl = popup_ctrl.clone();
                let disabled_prop = disabled_prop.clone();
                let read_only_prop = read_only_prop.clone();
                move |cx| {
                    if !disabled_prop.read_in(cx)? && !read_only_prop.read_in(cx)? {
                        submit_draft_with_callbacks(cx, &state, &callbacks, popup_ctrl.as_ref())?;
                    }
                    Ok(())
                }
            })
            .on_key_down(move |event, cx| handle_key_down(event, cx, &key_cfg))
            .child(
                text(draft_sig)
                    .w_full()
                    .white_space(WhiteSpace::Pre)
                    .text_color(Property::from_signal(visual, |v| v.input_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.input_font_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.input_font_weight))
                    .selection_color(Property::from_signal(visual, |v| v.selection_bg))
                    .caret_color(Property::from_signal(visual, |v| v.caret_fg))
                    .caret_width(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.caret_width)
                    })),
            )
            .child_when(show_placeholder, move || {
                div()
                    .absolute()
                    .inset(px(0.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .overflow_hidden()
                    .pointer_events(PointerEvents::None)
                    .child(
                        text(placeholder.clone())
                            .whitespace_nowrap()
                            .text_color(Property::from_signal(visual, |v| v.placeholder_fg))
                            .text_size(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.input_font_size)
                            }))
                            .font_weight(Property::from_signal(visual, |v| v.input_font_weight)),
                    )
            });

        if self.auto_focus {
            editable = editable.auto_focus();
        }

        let editor_box = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w(Property::from_signal(visual, |v| {
                Length::from(v.input_min_width)
            }))
            .max_w(percent(100.0))
            .h(Property::from_signal(visual, |v| {
                Length::from(v.chip_height)
            }))
            .child(editable);

        let wrap_area = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .flex_1()
            .min_w(px(0.0))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.gap)
            }))
            .keyed_children(entries_sig, {
                let style_cfg = Rc::clone(&style_cfg);
                let state = state.clone();
                let callbacks = callbacks.clone();
                let remove_icon_source = remove_icon_source.clone();
                let disabled_prop = disabled_prop.clone();
                move |entry: TagEntry| {
                    let style_cfg = Rc::clone(&style_cfg);
                    let state = state.clone();
                    let callbacks = callbacks.clone();
                    let remove_icon_source = remove_icon_source.clone();
                    let disabled_prop = disabled_prop.clone();
                    component(move |cx| {
                        let chip_hovered = cx.signal(false);
                        let remove_hovered = cx.signal(false);
                        let remove_pressed = cx.signal(false);
                        let is_selected = cx
                            .derived(move |r| Ok(*r.read(selected_id_sig)? == Some(entry.id)))
                            .expect("chip selected");
                        let chip_visual = cx
                            .derived({
                                let style_cfg = Rc::clone(&style_cfg);
                                move |r| {
                                    compute_chip_visual(
                                        r,
                                        &style_cfg,
                                        disabled_sig,
                                        chip_hovered,
                                        is_selected,
                                        remove_hovered,
                                        remove_pressed,
                                        pill_tags,
                                    )
                                }
                            })
                            .expect("chip visual");

                        let remove_fg = cx
                            .derived(move |r| Ok(r.read(chip_visual)?.remove_fg))
                            .expect("chip remove fg");
                        let remove_icon_size = cx
                            .derived(move |r| {
                                let s = (r.read(chip_visual)?.remove_size.get() * 0.65).max(8.0);
                                Ok(Length::from(px(s)))
                            })
                            .expect("chip remove icon size");
                        let remove_glyph = remove_icon_source.render(
                            &IconContext {
                                size: Property::from_signal(remove_icon_size, |l| *l),
                                color: remove_fg,
                            },
                            cx,
                        );

                        let body_press = Pressable::new({
                            let state = state.clone();
                            move |cx| {
                                if *cx.read(disabled_sig)? {
                                    return Ok(());
                                }
                                state.select_id(cx, Some(entry.id))?;
                                cx.focus(focus_handle)?;
                                Ok(())
                            }
                        })
                        .activate_on_enter(false)
                        .activate_on_space(false);

                        let body = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .min_w(px(0.0))
                            .flex_shrink(1.0)
                            .h_full()
                            .pl(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.padding_left)
                            }))
                            .cursor(disabled_prop.clone().map(|d| {
                                if d {
                                    Cursor::NotAllowed
                                } else {
                                    Cursor::Pointer
                                }
                            }))
                            .pressable(body_press)
                            .child(
                                text(entry.text.clone())
                                    .truncate()
                                    .text_color(Property::from_signal(chip_visual, |v| v.label_fg))
                                    .text_size(Property::from_signal(chip_visual, |v| {
                                        AbsoluteLength::from(v.label_size)
                                    }))
                                    .font_weight(Property::from_signal(chip_visual, |v| {
                                        v.label_weight
                                    })),
                            );

                        let can_remove_sig = cx
                            .derived(move |r| Ok(!*r.read(read_only_sig)?))
                            .expect("chip can remove");
                        let remove_press = Pressable::new({
                            let state = state.clone();
                            let callbacks = callbacks.clone();
                            move |cx| {
                                if *cx.read(disabled_sig)? || *cx.read(read_only_sig)? {
                                    return Ok(());
                                }
                                if let Some(removed) = state.remove_by_id(cx, entry.id)? {
                                    callbacks.emit_remove(&removed, cx)?;
                                    callbacks.emit_change(&state, cx)?;
                                }
                                cx.focus(focus_handle)?;
                                Ok(())
                            }
                        })
                        .activate_on_enter(false)
                        .activate_on_space(false)
                        .pressed_signal(remove_pressed);

                        let remove_btn = div()
                            .display(Property::from_signal(can_remove_sig, |&show| {
                                if show { Display::Flex } else { Display::None }
                            }))
                            .flex_shrink(0.0)
                            .items_center()
                            .justify_center()
                            .w(Property::from_signal(chip_visual, |v| {
                                Length::from(v.remove_size)
                            }))
                            .h(Property::from_signal(chip_visual, |v| {
                                Length::from(v.remove_size)
                            }))
                            .rounded(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.remove_radius)
                            }))
                            .bg(Property::from_signal(chip_visual, |v| {
                                Background::Fixed(v.remove_bg.clone())
                            }))
                            .cursor(disabled_prop.clone().map(|d| {
                                if d {
                                    Cursor::NotAllowed
                                } else {
                                    Cursor::Pointer
                                }
                            }))
                            .role(Role::Button)
                            .label(SharedString::from(format!("Remove {}", entry.text)))
                            .disabled(disabled_prop.clone())
                            .tab_stop(false)
                            .on_hover(move |entered, cx| cx.set(remove_hovered, entered))
                            .pressable(remove_press)
                            .child(remove_glyph);

                        div()
                            .max_w(percent(100.0))
                            .min_w(px(0.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_shrink(0.0)
                            .h(Property::from_signal(chip_visual, |v| {
                                Length::from(v.height)
                            }))
                            .pr(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.padding_right)
                            }))
                            .gap(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.gap)
                            }))
                            .rounded(Property::from_signal(chip_visual, |v| v.radius))
                            .bg(Property::from_signal(chip_visual, |v| {
                                Background::Fixed(v.bg.clone())
                            }))
                            .border(Property::from_signal(chip_visual, |v| {
                                AbsoluteLength::from(v.border_width)
                            }))
                            .border_style(Property::from_signal(chip_visual, |v| v.border_style))
                            .border_fill(Property::from_signal(chip_visual, |v| {
                                v.border_fill.clone()
                            }))
                            .opacity(Property::from_signal(chip_visual, |v| v.opacity))
                            .role(Role::Group)
                            .label(entry.text.clone())
                            .selected(is_selected)
                            .on_hover(move |entered, cx| cx.set(chip_hovered, entered))
                            .child(body)
                            .child(remove_btn)
                    })
                }
            })
            .child(editor_box);

        let clear_btn_section = if self.clearable {
            let clear_fg = cx
                .derived(move |r| Ok(r.read(visual)?.clear_fg))
                .expect("tags_input clear fg");
            let clear_icon_size = cx
                .derived(move |r| {
                    let s = (r.read(visual)?.clear_size.get() * 0.65).max(8.0);
                    Ok(Length::from(px(s)))
                })
                .expect("tags_input clear icon size");
            let clear_glyph = clear_icon_source.render(
                &IconContext {
                    size: Property::from_signal(clear_icon_size, |l| *l),
                    color: clear_fg,
                },
                cx,
            );
            let clear_press = Pressable::new({
                let state = state.clone();
                let callbacks = callbacks.clone();
                let popup_ctrl = popup_ctrl.clone();
                move |cx| {
                    if *cx.read(disabled_sig)? || *cx.read(read_only_sig)? {
                        return Ok(());
                    }
                    let had_draft = !state.draft(cx)?.is_empty();
                    let had_tags = state.clear_tags(cx)?;
                    state.clear_draft(cx)?;
                    if had_draft {
                        callbacks.emit_draft_change("", cx)?;
                    }
                    if had_tags {
                        callbacks.emit_change(&state, cx)?;
                    }
                    if let Some(popup) = &popup_ctrl {
                        cx.set(popup.active_value, None)?;
                    }
                    cx.focus(focus_handle)?;
                    Ok(())
                }
            })
            .activate_on_enter(false)
            .activate_on_space(false)
            .pressed_signal(clear_pressed);

            Some(
                div()
                    .display(Property::from_signal(show_clear, |&show| {
                        if show { Display::Flex } else { Display::None }
                    }))
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .w(Property::from_signal(visual, |v| {
                        Length::from(v.clear_size)
                    }))
                    .h(Property::from_signal(visual, |v| {
                        Length::from(v.clear_size)
                    }))
                    .rounded(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.clear_radius)
                    }))
                    .bg(Property::from_signal(visual, |v| {
                        Background::Fixed(v.clear_bg.clone())
                    }))
                    .cursor(disabled_prop.clone().map(|d| {
                        if d {
                            Cursor::NotAllowed
                        } else {
                            Cursor::Pointer
                        }
                    }))
                    .role(Role::Button)
                    .label(SharedString::from_static("Clear tags"))
                    .disabled(disabled_prop.clone())
                    .tab_stop(false)
                    .on_hover(move |entered, cx| cx.set(clear_hovered, entered))
                    .pressable(clear_press)
                    .child(clear_glyph),
            )
        } else {
            None
        };

        let on_focus_cb = self.on_focus;
        let on_blur_cb = self.on_blur;
        let mut frame = div()
            .flex()
            .flex_row()
            .items_center()
            .when(!self.full_width, |d| d.flex_shrink(0.0))
            .w(Property::from_signal(visual, |v| v.width))
            .min_w(Property::from_signal(visual, |v| v.min_width))
            .min_h(Property::from_signal(visual, |v| v.min_height))
            .pt(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_top)
            }))
            .pr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_right)
            }))
            .pb(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_bottom)
            }))
            .pl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_left)
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.gap)
            }))
            .rounded(Property::from_signal(visual, |v| v.radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .role(Role::Group)
            .label(accessible_label)
            .disabled(disabled_prop.clone())
            .key_context(key_context::TAGS_INPUT)
            .focusable()
            .tab_stop(false)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down({
                let state = state.clone();
                let disabled_prop = disabled_prop.clone();
                let popup_ctrl = popup_ctrl.clone();
                let open_on_focus = popup_overlay_spec
                    .as_ref()
                    .is_some_and(|spec| spec.model.open_on_focus);
                move |_, cx| {
                    if !disabled_prop.read_in(cx)? {
                        state.select_id(cx, None)?;
                        cx.focus(focus_handle)?;
                        if open_on_focus && let Some(popup) = &popup_ctrl {
                            popup.set_open(true, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_focus_within({
                let state = state.clone();
                let callbacks = callbacks.clone();
                let popup_ctrl = popup_ctrl.clone();
                let open_on_focus = popup_overlay_spec
                    .as_ref()
                    .is_some_and(|spec| spec.model.open_on_focus);
                let disabled_prop = disabled_prop.clone();
                let read_only_prop = read_only_prop.clone();
                move |within, cx| {
                    cx.set(focused, within)?;
                    let disabled = disabled_prop.read_in(cx)?;
                    let read_only = read_only_prop.read_in(cx)?;
                    if within {
                        if !disabled
                            && !read_only
                            && open_on_focus
                            && let Some(popup) = &popup_ctrl
                        {
                            popup.set_open(true, cx)?;
                        }
                        if let Some(cb) = &on_focus_cb {
                            cb(cx)?;
                        }
                    } else {
                        state.select_id(cx, None)?;
                        if let Some(popup) = &popup_ctrl {
                            popup.set_open(false, cx)?;
                        }
                        if !disabled && !read_only && state.options(cx)?.add_on_blur {
                            let preedit = cx.read(draft_sig)?.preedit().is_some();
                            let draft_non_empty = !cx.read(draft_sig)?.text().trim().is_empty();
                            if !preedit && draft_non_empty {
                                submit_draft_with_callbacks(
                                    cx,
                                    &state,
                                    &callbacks,
                                    popup_ctrl.as_ref(),
                                )?;
                            }
                        }
                        if let Some(cb) = &on_blur_cb {
                            cb(cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .when_some(prefix_el, |d, el| d.child(el))
            .child(wrap_area)
            .when_some(clear_btn_section, |d, btn| d.child(btn));

        if let Some(PopupOverlaySpec {
            model: suggestions_model,
            popup,
            has_rows,
            active_idx,
            row_keys,
            list_height,
            anchor,
            group_sem,
            listbox_sem,
        }) = popup_overlay_spec
        {
            let popup_overlay =
                Overlay::new(Property::from_signal(popup.open_sig, |&open| open), {
                    let style_cfg = Rc::clone(&style_cfg);
                    let state = state.clone();
                    let callbacks = callbacks.clone();
                    let popup_ctrl = popup.clone();
                    let loading_prop = suggestions_model.loading;
                    let loading_label = suggestions_model.loading_label;
                    let empty_label = suggestions_model.empty_label;
                    let max_popup_height = suggestions_model.max_popup_height;
                    let overlay_placement = suggestions_model.placement;
                    move || {
                        let style_cfg = Rc::clone(&style_cfg);
                        let state = state.clone();
                        let callbacks = callbacks.clone();
                        let popup_ctrl = popup_ctrl.clone();
                        let loading_prop = loading_prop.clone();
                        let loading_label = loading_label.clone();
                        let empty_label = empty_label.clone();
                        component(move |cx| {
                            let tv = cx.read(visual).expect("tags_input visual").clone();
                            let entrance = EntranceMotion::new(
                                cx,
                                tv.animations_enabled,
                                style_cfg.transition_duration,
                            );
                            let list_view = variable_list(row_keys, px(DEFAULT_ROW_ESTIMATE_PX), {
                                let style_cfg = Rc::clone(&style_cfg);
                                let state = state.clone();
                                let callbacks = callbacks.clone();
                                let popup_ctrl = popup_ctrl.clone();
                                move |key| {
                                    let style_cfg = Rc::clone(&style_cfg);
                                    let state = state.clone();
                                    let callbacks = callbacks.clone();
                                    let popup_ctrl = popup_ctrl.clone();
                                    component(move |cx| match &key {
                                        PickerRowKey::Group { name, .. } => div()
                                            .w_full()
                                            .min_h(Property::from_signal(visual, |v| {
                                                Length::from(v.group_min_height)
                                            }))
                                            .pt(Property::from_signal(visual, |v| {
                                                v.group_padding_top
                                            }))
                                            .pb(Property::from_signal(visual, |v| {
                                                v.group_padding_bottom
                                            }))
                                            .pl(Property::from_signal(visual, |v| {
                                                v.group_padding_left
                                            }))
                                            .pr(Property::from_signal(visual, |v| {
                                                v.group_padding_right
                                            }))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .role(Role::Heading)
                                            .label(name.clone())
                                            .child(
                                                text(name.clone())
                                                    .text_size(Property::from_signal(visual, |v| {
                                                        v.group_font_size
                                                    }))
                                                    .font_weight(Property::from_signal(
                                                        visual,
                                                        |v| v.group_font_weight,
                                                    ))
                                                    .text_color(Property::from_signal(
                                                        visual,
                                                        |v| v.group_fg,
                                                    ))
                                                    .truncate(),
                                            ),
                                        PickerRowKey::Item { index, .. } => {
                                            let index = *index;
                                            let opt_opt = cx
                                                .read(popup_ctrl.suggestions_sig)
                                                .ok()
                                                .and_then(|snap| snap.items.get(index).cloned());
                                            let Some(opt) = opt_opt else {
                                                return div().h(px(1.0));
                                            };

                                            let opt_value = opt.value.clone();
                                            let opt_disabled = opt.disabled;
                                            let is_highlighted = cx
                                                .derived(move |r| {
                                                    Ok(*r.read(active_idx)? == Some(index))
                                                })
                                                .expect("suggestion highlighted");
                                            let opt_visual = cx
                                                .derived({
                                                    let style_cfg = Rc::clone(&style_cfg);
                                                    move |r| {
                                                        compute_suggestion_option_visual(
                                                            r,
                                                            &style_cfg,
                                                            opt_disabled,
                                                            is_highlighted,
                                                        )
                                                    }
                                                })
                                                .expect("suggestion option visual");
                                            let icon_fg = cx
                                                .derived(move |r| Ok(r.read(opt_visual)?.icon_fg))
                                                .expect("suggestion icon fg");

                                            let mut label_col = div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .flex()
                                                .flex_col()
                                                .items_stretch()
                                                .gap(px(2.0))
                                                .child(
                                                    text(opt.label.clone())
                                                        .text_size(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.font_size,
                                                        ))
                                                        .font_weight(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.font_weight,
                                                        ))
                                                        .text_color(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.fg,
                                                        ))
                                                        .truncate(),
                                                );
                                            if let Some(desc) = &opt.description {
                                                label_col = label_col.child(
                                                    text(desc.clone())
                                                        .text_size(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.desc_font_size,
                                                        ))
                                                        .text_color(Property::from_signal(
                                                            opt_visual,
                                                            |v| v.desc_fg,
                                                        ))
                                                        .truncate(),
                                                );
                                            }

                                            let mut row = div()
                                                .w_full()
                                                .min_h(Property::from_signal(opt_visual, |v| {
                                                    v.min_height
                                                }))
                                                .px(Property::from_signal(opt_visual, |v| {
                                                    v.padding_x
                                                }))
                                                .py(Property::from_signal(opt_visual, |v| {
                                                    v.padding_y
                                                }))
                                                .gap(Property::from_signal(opt_visual, |v| v.gap))
                                                .rounded(Property::from_signal(opt_visual, |v| {
                                                    v.radius
                                                }))
                                                .bg(Property::from_signal(opt_visual, |v| {
                                                    Background::Fixed(v.bg.clone())
                                                }))
                                                .opacity(Property::from_signal(opt_visual, |v| {
                                                    v.opacity
                                                }))
                                                .cursor(Property::from_signal(opt_visual, |v| {
                                                    v.cursor
                                                }))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .role(Role::ListBoxOption)
                                                .label(opt.label.clone())
                                                .disabled(opt_disabled);

                                            if let Some(icon) = &opt.icon {
                                                row = row.child(icon.render(
                                                    &IconContext {
                                                        size: Property::from_signal(
                                                            opt_visual,
                                                            |v| v.icon_size,
                                                        ),
                                                        color: icon_fg,
                                                    },
                                                    cx,
                                                ));
                                            }

                                            row = row.child(label_col);

                                            if !opt_disabled {
                                                let hover_val = opt_value.clone();
                                                let active_value = popup_ctrl.active_value;
                                                let commit_val = opt_value.clone();
                                                let sem_val = opt_value;
                                                row = row
                                                    .on_hover(move |entered, cx| {
                                                        if entered {
                                                            cx.set(
                                                                active_value,
                                                                Some(hover_val.clone()),
                                                            )?;
                                                        }
                                                        Ok(())
                                                    })
                                                    .on_click({
                                                        let state = state.clone();
                                                        let callbacks = callbacks.clone();
                                                        let popup_ctrl = popup_ctrl.clone();
                                                        move |cx| {
                                                            commit_suggestion_item(
                                                                cx,
                                                                &state,
                                                                &callbacks,
                                                                &popup_ctrl,
                                                                &commit_val,
                                                                Some(focus_handle),
                                                            )
                                                        }
                                                    })
                                                    .on_semantic_action({
                                                        let state = state.clone();
                                                        let callbacks = callbacks.clone();
                                                        let popup_ctrl = popup_ctrl.clone();
                                                        move |action, cx| {
                                                            if action.kind()
                                                                == SemanticActionKind::Click
                                                            {
                                                                commit_suggestion_item(
                                                                    cx,
                                                                    &state,
                                                                    &callbacks,
                                                                    &popup_ctrl,
                                                                    &sem_val,
                                                                    Some(focus_handle),
                                                                )?;
                                                                return Ok(true);
                                                            }
                                                            Ok(false)
                                                        }
                                                    });
                                            }

                                            row
                                        }
                                    })
                                }
                            })
                            .scroll_handle(&popup_ctrl.scroll)
                            .w_full()
                            .h(Property::from_signal(list_height, |&h| h))
                            .role(Role::ListBox)
                            .semantic_handle(listbox_sem)
                            .labelled_by(group_sem);

                            let status_text = {
                                let loading_prop = loading_prop.clone();
                                let loading_label = loading_label.clone();
                                let empty_label = empty_label.clone();
                                cx.derived(move |r| {
                                    Ok(if r.read_prop(&loading_prop)? {
                                        r.read_prop(&loading_label)?
                                    } else {
                                        r.read_prop(&empty_label)?
                                    })
                                })
                                .expect("tags_input popup status text")
                            };

                            let list_section = div()
                                .relative()
                                .w_full()
                                .display(Property::from_signal(has_rows, |&show| {
                                    if show { Display::Flex } else { Display::None }
                                }))
                                .flex_col()
                                .items_stretch()
                                .child(list_view)
                                .child(
                                    ThemedScrollbar::for_list(&popup_ctrl.scroll)
                                        .variant("thin")
                                        .theme(style_cfg.runtime)
                                        .overlay_vertical(px(2.0), px(2.0), px(2.0)),
                                );

                            let empty_section = div()
                                .w_full()
                                .px(Property::from_signal(visual, |v| v.empty_px))
                                .py(Property::from_signal(visual, |v| v.empty_py))
                                .display(Property::from_signal(has_rows, |&show| {
                                    if show { Display::None } else { Display::Flex }
                                }))
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .child(
                                    text(Property::from_signal(status_text, |s| s.clone()))
                                        .text_size(Property::from_signal(visual, |v| {
                                            v.empty_font_size
                                        }))
                                        .text_color(Property::from_signal(visual, |v| v.empty_fg)),
                                );

                            div()
                                .w_full()
                                .min_w(px(140.0))
                                .max_h(max_popup_height)
                                .px(Property::from_signal(visual, |v| v.popup_padding_x))
                                .py(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.popup_padding_y)
                                }))
                                .rounded(Property::from_signal(visual, |v| v.popup_radius))
                                .bg(Property::from_signal(visual, |v| {
                                    Background::Fixed(v.popup_bg.clone())
                                }))
                                .border(Property::from_signal(visual, |v| v.popup_border_width))
                                .border_style(Property::from_signal(visual, |v| {
                                    v.popup_border_style
                                }))
                                .border_color(Property::from_signal(visual, |v| {
                                    v.popup_border_color
                                }))
                                .shadow(Property::from_signal(visual, |v| v.popup_shadows.clone()))
                                .opacity(Property::from_signal(entrance.progress(), |&p| p))
                                .transform(Property::from_signal(entrance.progress(), move |&p| {
                                    placement_entrance_transform(overlay_placement, p, 6.0)
                                }))
                                .on_frame_when(entrance.active(), {
                                    let entrance = entrance.clone();
                                    move |now, cx| entrance.step(now, cx)
                                })
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .items_stretch()
                                .child(list_section)
                                .child(empty_section)
                        })
                    }
                })
                .anchored(
                    anchor,
                    AnchorOptions::new()
                        .placement(suggestions_model.placement)
                        .gap(px(4.0))
                        .flip(true)
                        .clamp(true)
                        .match_anchor_width(suggestions_model.match_trigger_width),
                )
                .dismiss_on_escape(true)
                .dismiss_on_outside_pointer(true)
                .consume_outside_pointer(false)
                .ignore_declarer_on_outside_pointer(true)
                .on_dismiss({
                    let popup = popup.clone();
                    move |cx| popup.set_open(false, cx)
                });

            frame = frame
                .track_anchor(anchor)
                .track_semantics(group_sem)
                .expanded(Property::from_signal(popup.open_sig, |&open| open))
                .controls(listbox_sem)
                .overlay(popup_overlay);
        }

        frame
    }
}
