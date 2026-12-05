use solor::{ResizeEdge, style::Cursor};

pub(super) struct PointerIcon(i32);

impl Default for PointerIcon {
    fn default() -> Self {
        Self(native_icon(Cursor::Default))
    }
}

impl PointerIcon {
    pub(super) fn sync<E>(
        &mut self,
        cursor: Cursor,
        apply: impl FnOnce(i32) -> Result<(), E>,
    ) -> Result<(), E> {
        let icon = native_icon(cursor);
        if self.0 != icon {
            apply(icon)?;
            self.0 = icon;
        }
        Ok(())
    }
}

// Android PointerIcon.TYPE_* values. Unpaired directions use the corresponding double arrow.
fn native_icon(cursor: Cursor) -> i32 {
    match cursor {
        Cursor::Auto | Cursor::Default => 1000,
        Cursor::ContextMenu => 1001,
        Cursor::Pointer => 1002,
        Cursor::Help => 1003,
        Cursor::Wait | Cursor::Progress => 1004,
        Cursor::Cell => 1006,
        Cursor::Crosshair => 1007,
        Cursor::Text => 1008,
        Cursor::VerticalText => 1009,
        Cursor::Alias => 1010,
        Cursor::Copy => 1011,
        Cursor::NoDrop | Cursor::NotAllowed => 1012,
        Cursor::Move | Cursor::AllScroll => 1013,
        Cursor::ColResize
        | Cursor::EwResize
        | Cursor::Resize(ResizeEdge::Left | ResizeEdge::Right) => 1014,
        Cursor::RowResize
        | Cursor::NsResize
        | Cursor::Resize(ResizeEdge::Top | ResizeEdge::Bottom) => 1015,
        Cursor::NeswResize | Cursor::Resize(ResizeEdge::TopRight | ResizeEdge::BottomLeft) => 1016,
        Cursor::NwseResize | Cursor::Resize(ResizeEdge::TopLeft | ResizeEdge::BottomRight) => 1017,
        Cursor::ZoomIn => 1018,
        Cursor::ZoomOut => 1019,
        Cursor::Grab => 1020,
        Cursor::Grabbing => 1021,
        Cursor::None => 0,
    }
}
