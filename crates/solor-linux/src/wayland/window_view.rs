use anyhow::Result;
use solor::{
    Instant,
    platform::{EventResponse, WindowEvent, WindowHandler},
    pointer::PointerId,
    raster::Rgba8,
    style::Cursor,
    text::{CaretBounds, SurroundingText, TextInputMode, TextInputPurpose},
};
use std::{rc::Rc, task::Waker};
pub(super) enum WindowView {
    Shm(Box<dyn WindowHandler<Rgba8>>, Option<u64>),
    #[cfg(feature = "gpu")]
    Gpu(Box<solor::platform::UiWindow<super::gpu::Presenter>>, u32),
}
macro_rules! delegate {
    ($($(#[$meta:meta])* fn $method:ident([$($receiver:tt)*] $this:ident $(,$arg:ident:$ty:ty)*) -> $ret:ty;)+) => {$(
        $(#[$meta])*
        pub(super) fn $method($($receiver)* $this $(,$arg:$ty)*) -> $ret {
            match $this {
                Self::Shm(v,_)=>v.$method($($arg),*),
                #[cfg(feature="gpu")]
                Self::Gpu(v,_)=>v.$method($($arg),*),
            }
        }
    )+};
}
impl WindowView {
    pub(super) fn buffer_size(
        &self,
        scale_120: u32,
        logical: solor::layout::Size,
    ) -> std::io::Result<Option<solor::raster::DeviceSize>> {
        match self {
            Self::Shm(_, budget) => super::budgeted_buffer_size(scale_120, logical, *budget),
            #[cfg(feature = "gpu")]
            Self::Gpu(_, max) => {
                let size =
                    solor::raster::RasterScale(f64::from(scale_120) / 120.).buffer_size(logical)?;
                Ok((size.width.max(size.height) <= *max).then_some(size))
            }
        }
    }

    /// A lock must cover the configured output even if its preferred pixel density exceeds the budget.
    pub(super) fn lock_buffer_size(
        &self,
        preferred: u32,
        logical: solor::layout::Size,
    ) -> std::io::Result<(u32, Option<solor::raster::DeviceSize>)> {
        if let Some(size) = self.buffer_size(preferred, logical)? {
            return Ok((preferred, Some(size)));
        }
        let (mut low, mut high) = (0, preferred);
        let mut best = None;
        while high - low > 1 {
            let scale = low + (high - low) / 2;
            if let Some(size) = self.buffer_size(scale, logical)? {
                low = scale;
                best = Some(size);
            } else {
                high = scale;
            }
        }
        Ok((low, best))
    }

    delegate! {
        fn surrounding_text([&mut] self,max:usize)->Option<SurroundingText<'_>>;
        fn drop_files([&mut] self,target:solor::NodeId,paths:&[std::path::PathBuf])->Result<bool>;
        fn event([&mut] self,event:WindowEvent)->Result<EventResponse>;
        fn poll_tasks([&mut] self,waker:&Waker)->Result<()>;
        fn set_clipboard([&mut] self,clipboard:Rc<dyn solor::clipboard::PlatformClipboard>)->();
        fn set_window_resizable([&mut] self,resizable:bool)->Result<()>;
        fn frame_submitted([&mut] self)->Result<()>;
        fn trim_idle([&mut] self)->();
        fn trim_hidden([&mut] self)->();
        fn set_semantics_enabled([&mut] self, enabled: bool) -> Result<()>;
        fn semantic_tree([&mut] self) -> Result<Option<solor::SemanticTree>>;
        fn take_semantic_updates([&mut] self) -> Result<Option<solor::SemanticUpdate>>;
        fn dispatch_semantic_action([&mut] self, target: solor::SemanticNodeId, action: solor::SemanticAction) -> Result<bool>;
    }
    delegate! {
        fn text_shaper([&] self)->Option<solor::TextShaper>;
        fn file_drop_target([&] self,position:solor::layout::Origin)->Option<solor::NodeId>;
        fn pointer_cursor([&] self,id:PointerId)->Cursor;
        fn text_input_session([&] self)->Option<u64>;
        fn text_input_purpose([&] self)->TextInputPurpose;
        fn text_input_mode([&] self)->TextInputMode;
        fn text_input_ime_enabled([&] self)->bool;

        fn caret_bounds([&] self)->Option<CaretBounds>;
        fn next_redraw([&] self)->Option<Instant>;
    }
}

#[cfg(test)]
mod tests {
    use super::WindowView;
    use anyhow::Result;
    use solor::{
        SemanticAction, SemanticNodeId, SemanticTree, SemanticUpdate,
        layout::Size,
        platform::{EventResponse, WindowEvent, WindowHandler},
        raster::{DeviceSize, RasterFrame, RasterScale, Rgba8},
    };
    use std::collections::HashMap;

    #[derive(Default)]
    struct MockSemanticHandler {
        enabled: bool,
        generation: u64,
        dispatched: Option<(SemanticNodeId, SemanticAction)>,
    }

    impl WindowHandler<Rgba8> for MockSemanticHandler {
        fn set_semantics_enabled(&mut self, enabled: bool) -> Result<()> {
            self.enabled = enabled;
            Ok(())
        }

        fn semantic_tree(&mut self) -> Result<Option<SemanticTree>> {
            self.enabled = true;
            self.generation += 1;
            let root = SemanticNodeId::Element(solor::tree::Tree::new(()).root());
            Ok(Some(SemanticTree {
                generation: self.generation,
                root,
                nodes: HashMap::new(),
                focused: None,
            }))
        }

        fn take_semantic_updates(&mut self) -> Result<Option<SemanticUpdate>> {
            if !self.enabled {
                return Ok(None);
            }
            self.generation += 1;
            let root = SemanticNodeId::Element(solor::tree::Tree::new(()).root());
            Ok(Some(SemanticUpdate {
                generation: self.generation,
                root,
                updated: Vec::new(),
                removed: Vec::new(),
                focused: None,
            }))
        }

        fn dispatch_semantic_action(
            &mut self,
            target: SemanticNodeId,
            action: SemanticAction,
        ) -> Result<bool> {
            self.dispatched = Some((target, action));
            Ok(true)
        }

        fn event(&mut self, _event: WindowEvent) -> Result<EventResponse> {
            Ok(EventResponse::default())
        }

        fn frame(&mut self, _size: Size, _scale: RasterScale) -> Result<RasterFrame<'_>> {
            Ok(RasterFrame {
                size: DeviceSize {
                    width: 1,
                    height: 1,
                },
                rgba: &[0, 0, 0, 0],
                damage: Default::default(),
                request_callback: false,
            })
        }
    }

    #[test]
    fn window_view_delegates_semantic_host_methods() -> Result<()> {
        let mut view = WindowView::Shm(Box::new(MockSemanticHandler::default()), None);
        assert!(view.take_semantic_updates()?.is_none());
        let tree = view.semantic_tree()?.expect("baseline tree");
        assert_eq!(tree.generation, 1);
        let update = view.take_semantic_updates()?.expect("update after enable");
        assert_eq!(update.generation, 2);
        assert!(view.dispatch_semantic_action(tree.root, SemanticAction::Focus)?);
        view.set_semantics_enabled(false)?;
        assert!(view.take_semantic_updates()?.is_none());
        Ok(())
    }
}
