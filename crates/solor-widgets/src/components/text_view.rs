//! Read-only selectable [`TextView`] widget built on Solor text selection primitives.
use std::ops::Range;

use anyhow::Result;
use solor::{
    AnyElement, Context, IntoElement, Render, StyleRefinement, Styled, TextContent,
    TextSelectionHandle, div, rgba, text, text::StyledText,
};

use crate::appearance::WidgetThemeRuntime;

const DEFAULT_SELECTION_COLOR: solor::Rgba = rgba(0x4488ff55);

type RangeClickCallback = Box<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;

/// Read-only text view with selection, system clipboard copy, clickable ranges, and
/// [`TextSelectionHandle`] geometry queries.
///
/// Selection is enabled by default. Layout, typography, surface styling, and explicit
/// selection highlight color use [`solor::Styled`]. When no explicit `.selection_color(...)`
/// is set, [`TextView`] resolves `palette.selection` from the active [`WidgetThemeRuntime`]
/// (or a neutral highlight when rendered without a theme provider).
pub struct TextView {
    content: TextContent,
    selectable: bool,
    style: StyleRefinement,
    theme: Option<WidgetThemeRuntime>,
    selection_handle: Option<TextSelectionHandle>,
    range_click: Option<(Vec<Range<usize>>, RangeClickCallback)>,
}

impl TextView {
    /// Creates a read-only selectable text view from plain, reactive, or styled text.
    pub fn new(content: impl Into<TextContent>) -> Self {
        Self {
            content: content.into(),
            selectable: true,
            style: StyleRefinement::default(),
            theme: None,
            selection_handle: None,
            range_click: None,
        }
    }

    /// Creates a read-only selectable text view from [`StyledText`] with inline style runs.
    pub fn styled(text: StyledText) -> Self {
        Self::new(TextContent::Styled(text))
    }

    /// Enables or disables read-only text selection (enabled by default).
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Attaches a persistent [`TextSelectionHandle`] exposing selection snapshots and
    /// displayed range geometry without changing focus or selection.
    pub fn selection_handle(mut self, handle: &TextSelectionHandle) -> Self {
        self.selection_handle = Some(handle.clone());
        self
    }

    /// Registers clickable UTF-8 byte ranges within the displayed text.
    ///
    /// Hovering a range shows a pointing cursor; clicking without dragging invokes `handler`
    /// with the clicked range index.
    pub fn on_range_click(
        mut self,
        ranges: impl Into<Vec<Range<usize>>>,
        handler: impl Fn(usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.range_click = Some((ranges.into(), Box::new(handler)));
        self
    }

    /// Binds this text view to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Styled for TextView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Render for TextView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let has_explicit_selection_color = self
            .style
            .text
            .attributes
            .as_ref()
            .and_then(|a| a.selection_color.as_ref())
            .is_some();

        let mut surface = div().white_space(solor::style::WhiteSpace::PreWrap);
        if !has_explicit_selection_color {
            if let Some(runtime) = self
                .theme
                .or_else(|| cx.use_context::<WidgetThemeRuntime>().copied())
            {
                let state = runtime.state_signal();
                let color = cx
                    .derived(move |r| Ok(r.read(state)?.theme.palette().selection))
                    .expect("text view selection color");
                surface = surface.selection_color(color);
            } else {
                surface = surface.selection_color(DEFAULT_SELECTION_COLOR);
            }
        }
        surface.style().refine(&self.style);

        let mut label = text(self.content).selectable(self.selectable);
        if let Some(handle) = self.selection_handle {
            label = label.selection_handle(&handle);
        }
        if let Some((ranges, callback)) = self.range_click {
            label = label.on_range_click(ranges, callback);
        }
        surface.child(label)
    }
}

/// Container that coordinates cross-node read-only text selection across descendant
/// [`TextView`]s and selectable [`solor::Label`]s in document order.
///
/// Interactive controls inside the area (such as buttons, checkboxes, and text inputs)
/// keep their normal focus and click behavior, while non-selectable labels (such as
/// decorative bullets or icons) are skipped during cross-block drag and copy.
pub struct SelectionArea {
    style: StyleRefinement,
    theme: Option<WidgetThemeRuntime>,
    children: Vec<AnyElement>,
}

impl Default for SelectionArea {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectionArea {
    /// Creates an empty cross-node selection area.
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            theme: None,
            children: Vec::new(),
        }
    }

    /// Appends one child element inside the selection area.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_element());
        self
    }

    /// Appends multiple child elements inside the selection area.
    pub fn children<I>(mut self, children: impl IntoIterator<Item = I>) -> Self
    where
        I: IntoElement,
    {
        self.children
            .extend(children.into_iter().map(IntoElement::into_element));
        self
    }

    /// Binds this selection area to an explicit [`WidgetThemeRuntime`].
    pub fn theme(mut self, theme: WidgetThemeRuntime) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Styled for SelectionArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Render for SelectionArea {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let has_explicit_selection_color = self
            .style
            .text
            .attributes
            .as_ref()
            .and_then(|a| a.selection_color.as_ref())
            .is_some();

        let mut surface = div().selection_scope(true);
        if !has_explicit_selection_color {
            if let Some(runtime) = self
                .theme
                .or_else(|| cx.use_context::<WidgetThemeRuntime>().copied())
            {
                let state = runtime.state_signal();
                let color = cx
                    .derived(move |r| Ok(r.read(state)?.theme.palette().selection))
                    .expect("selection area selection color");
                surface = surface.selection_color(color);
            } else {
                surface = surface.selection_color(DEFAULT_SELECTION_COLOR);
            }
        }
        surface.style().refine(&self.style);
        for child in self.children {
            surface = surface.child(child);
        }
        surface
    }
}
