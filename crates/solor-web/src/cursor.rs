use super::{BrowserResult, State, input::MOUSE};
use solor::{ResizeEdge, platform::WindowHandler, style::Cursor};
use web_sys::CssStyleDeclaration;

pub(super) struct MouseCursor {
    style: CssStyleDeclaration,
    applied: Option<CursorOverride>,
    pub inside: bool,
}

struct CursorOverride {
    keyword: &'static str,
    original_value: String,
    priority: String,
}

impl MouseCursor {
    pub fn new(style: CssStyleDeclaration) -> Self {
        Self {
            style,
            applied: None,
            inside: false,
        }
    }

    pub fn apply(&mut self, cursor: Option<Cursor>) -> BrowserResult<()> {
        let keyword = cursor.map(css_cursor);
        if keyword == self.applied.as_ref().map(|cursor| cursor.keyword) {
            return Ok(());
        }

        let inline = self.style.get_property_value("cursor")?;
        let priority = self.style.get_property_priority("cursor");
        let owned = self
            .applied
            .as_ref()
            .filter(|applied| inline == applied.keyword && priority == applied.priority);
        if let Some(keyword) = keyword {
            self.style
                .set_property_with_priority("cursor", keyword, &priority)?;
            self.applied = Some(CursorOverride {
                keyword,
                original_value: owned.map_or(inline, |applied| applied.original_value.clone()),
                priority,
            });
        } else {
            if let Some(applied) = owned {
                self.style.set_property_with_priority(
                    "cursor",
                    &applied.original_value,
                    &applied.priority,
                )?;
            }
            self.applied = None;
        }
        Ok(())
    }
}

impl State {
    pub(super) fn sync_cursor(&mut self) -> BrowserResult<()> {
        self.cursor.apply(
            self.cursor
                .inside
                .then(|| self.mounted.pointer_cursor(MOUSE)),
        )
    }
}

fn css_cursor(cursor: Cursor) -> &'static str {
    match cursor {
        Cursor::Auto => "auto",
        Cursor::Default => "default",
        Cursor::Pointer => "pointer",
        Cursor::ContextMenu => "context-menu",
        Cursor::Help => "help",
        Cursor::Cell => "cell",
        Cursor::Text => "text",
        Cursor::VerticalText => "vertical-text",
        Cursor::Crosshair => "crosshair",
        Cursor::Move => "move",
        Cursor::Grab => "grab",
        Cursor::Grabbing => "grabbing",
        Cursor::Alias => "alias",
        Cursor::Copy => "copy",
        Cursor::NoDrop => "no-drop",
        Cursor::NotAllowed => "not-allowed",
        Cursor::Wait => "wait",
        Cursor::Progress => "progress",
        Cursor::ColResize => "col-resize",
        Cursor::RowResize => "row-resize",
        Cursor::EwResize => "ew-resize",
        Cursor::NsResize => "ns-resize",
        Cursor::NeswResize => "nesw-resize",
        Cursor::NwseResize => "nwse-resize",
        Cursor::Resize(edge) => match edge {
            ResizeEdge::Top => "n-resize",
            ResizeEdge::TopRight => "ne-resize",
            ResizeEdge::Right => "e-resize",
            ResizeEdge::BottomRight => "se-resize",
            ResizeEdge::Bottom => "s-resize",
            ResizeEdge::BottomLeft => "sw-resize",
            ResizeEdge::Left => "w-resize",
            ResizeEdge::TopLeft => "nw-resize",
        },
        Cursor::AllScroll => "all-scroll",
        Cursor::ZoomIn => "zoom-in",
        Cursor::ZoomOut => "zoom-out",
        Cursor::None => "none",
    }
}
