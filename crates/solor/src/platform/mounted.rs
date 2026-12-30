use super::{
    EventResponse, Presentation, WindowBackground, WindowEvent, WindowHandler, timing::Measurement,
};
use crate::{
    Instant, Render, Ui, ViewFrame, ViewId, layout::Size, pointer::PointerFrame,
    raster::RasterScale,
};
use anyhow::Result;

/// Converts a recorded window frame into the platform's submission format.
pub trait ViewRenderer {
    /// Output accepted by the window host.
    type Target: Presentation;
    /// Render in paint order. Reset any damage history if the preceding frame was not submitted.
    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<<Self::Target as Presentation>::Frame<'_>>;

    /// Can this exact color raster or alpha mask be drawn without rasterizing it again?
    #[cfg(feature = "svg-raster")]
    fn has_svg_raster(&self, _raster: &crate::raster::svg::SvgRaster, _mask: bool) -> bool {
        false
    }

    /// Releases transient offscreen caches after a visible window has been idle.
    fn trim_idle(&mut self) {}

    /// Releases retained rendering caches while the window is hidden or minimized.
    fn trim_hidden(&mut self) {}
}

/// A mounted view whose input geometry advances when its rendered frame is submitted.
pub struct UiWindow<R> {
    ui: Ui,
    view: ViewId,
    renderer: R,
    prepared: Option<FrameToken>,
    rendered: u64,
    accepted: u64,
    animate: bool,
    #[cfg(feature = "svg-raster")]
    zoom: Option<Box<crate::raster::svg::Zoom>>,
    text_selection: Option<(u64, crate::text::TextSelectionBounds)>,
}

/// Input state for one rendered frame. Drop the token if the host discards the output.
#[must_use = "accept the token when the matching output becomes visible"]
pub struct FrameToken {
    view: ViewId,
    sequence: u64,
    pointer: PointerFrame,
    animate: bool,
    text_selection: Option<(u64, crate::text::TextSelectionBounds)>,
}

impl FrameToken {
    /// Matches this output to its [frame timing](super::FrameTiming::sequence) within the window.
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}

struct RecordedFrame {
    frame: ViewFrame,
    token: FrameToken,
    size: Size,
    reset: bool,
    measurement: Option<Measurement>,
}

impl RecordedFrame {
    fn render<'a, R: ViewRenderer>(
        self,
        renderer: &'a mut R,
        scale: RasterScale,
        ui: &Ui,
    ) -> Result<(<R::Target as Presentation>::Frame<'a>, FrameToken)> {
        let start = self.measurement.as_ref().map(|_| Instant::now());
        let output = renderer.render(self.frame, self.size, scale, self.reset)?;
        if let Some((measurement, start)) = self.measurement.zip(start) {
            measurement.finish(self.token.sequence, start, &ui.tasks.frame_timings);
        }
        Ok((output, self.token))
    }
}

impl<R: ViewRenderer> UiWindow<R> {
    /// Mounts a root on a renderer owned by this window. The host delivers
    /// [`WindowEvent::KeyboardFocus`] when the window acquires or loses the keyboard.
    pub fn with_renderer(mut ui: Ui, root: impl Render, renderer: R) -> Result<Self> {
        let view = ui.mount_view(root, crate::px(16.), false)?;
        ui.set_semantics_enabled(view, false)?;
        Ok(Self {
            ui,
            view,
            renderer,
            prepared: None,
            rendered: 0,
            accepted: 0,
            animate: false,
            #[cfg(feature = "svg-raster")]
            zoom: None,
            text_selection: None,
        })
    }

    /// Dispatches a pointer sample using the same monotonic timeline as
    /// [`WindowEvent::FrameReady`]. Supply timestamps for the entire gesture.
    pub fn pointer_at(
        &mut self,
        input: crate::pointer::PointerInput,
        time: std::time::Duration,
    ) -> Result<EventResponse> {
        let response = self.pointer_event(input, Some(time))?;
        // Release can precede the frame callback even if the last drag frame
        // did not request animation. Advance from the sample on that callback.
        if matches!(input, crate::pointer::PointerInput::Up(..)) {
            self.animate |= self.ui.instances[&self.view].pointer.has_active_fling();
        }
        Ok(response)
    }

    fn pointer_event(
        &mut self,
        input: crate::pointer::PointerInput,
        time: Option<std::time::Duration>,
    ) -> Result<EventResponse> {
        let (window_control, consumed) = self.ui.route_pointer(self.view, input, time)?;
        Ok(EventResponse {
            window_control,
            consumed,
            redraw: self
                .next_redraw()
                .is_some_and(|deadline| deadline <= Instant::now()),
        })
    }

    /// Renders an output for a host that can have multiple frames in flight.
    /// Pair each output with its token until presentation on the UI thread.
    pub fn prepare_frame(
        &mut self,
        size: Size,
        scale: RasterScale,
    ) -> Result<(<R::Target as Presentation>::Frame<'_>, FrameToken)> {
        self.record(size)?
            .render(&mut self.renderer, scale, &self.ui)
    }

    /// Publishes the matching input geometry. Returns false for an older frame.
    pub fn accept_frame(&mut self, token: FrameToken) -> Result<bool> {
        anyhow::ensure!(token.view == self.view, "frame belongs to another window");
        if token.sequence <= self.accepted {
            return Ok(false);
        }
        self.ui.accept_pointer_frame(token.pointer)?;
        self.accepted = token.sequence;
        self.animate = token.animate;
        self.text_selection = token.text_selection;
        Ok(true)
    }

    fn record(&mut self, size: Size) -> Result<RecordedFrame> {
        let timed = !self.ui.tasks.frame_timings.is_empty();
        let stamp = || timed.then(Instant::now);
        let start = stamp();
        self.ui.flush()?;
        let flushed = stamp();
        let changes = self.ui.layout(self.view, size)?;
        let laid_out = stamp();
        let mut frame = self.ui.record_frame(self.view)?;
        let measurement = match (start, flushed, laid_out) {
            (Some(start), Some(flushed), Some(laid_out)) => Some(Measurement::record(
                start, flushed, laid_out, changes, &mut frame,
            )),
            _ => None,
        };
        let selection_session = self
            .text_input_session()
            .or_else(|| self.readonly_text_selection_session());
        self.prepared = None;
        let reset = self.rendered != self.accepted;
        self.rendered += 1;
        frame.sequence = std::num::NonZeroU64::new(self.rendered);
        let token = FrameToken {
            view: self.view,
            sequence: self.rendered,
            pointer: frame.pointer_frame().clone(),
            animate: frame.requests_animation_frame(),
            text_selection: selection_session.zip(frame.text_selection_bounds()),
        };
        Ok(RecordedFrame {
            frame,
            token,
            size,
            reset,
            measurement,
        })
    }

    #[cfg(feature = "svg-raster")]
    fn refine_zoom(
        &mut self,
        mut recorded: RecordedFrame,
        scale: RasterScale,
    ) -> Result<RecordedFrame> {
        let instance = self.ui.instance(self.view)?;
        if std::mem::take(&mut instance.repaints.borrow_mut().painted_zoom_preview)
            || self.zoom.is_some()
        {
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            if !crate::web_worker::svg_available() {
                self.zoom = None;
                return Ok(recorded);
            }
            let zoom = self.zoom.get_or_insert_with(Default::default);
            zoom.prepare(
                &mut recorded.frame,
                scale.buffer_size(recorded.size)?,
                scale,
                self.ui.tasks.host.as_ref(),
                &self.renderer,
            );
            if zoom.idle() {
                self.zoom = None;
            }
        }
        Ok(recorded)
    }

    /// Opens the application state for host-driven signal updates and tasks.
    pub fn context(&mut self) -> crate::Context<'_> {
        self.ui.context()
    }

    /// Looks up a hit-testable anchor in the last submitted input geometry.
    /// Fully clipped anchors and transforms other than translation and positive
    /// axis-aligned scaling have no rectangular placement.
    pub fn anchor_bounds(&self, anchor: crate::AnchorHandle) -> Option<super::AnchorBounds> {
        let instance = self.ui.instance(self.view).ok()?;
        let node = *instance.anchor_targets.get(&anchor)?;
        instance.pointer.frame.as_ref()?.anchor_bounds(node)
    }

    /// Accesses the renderer for read-only presentation status checks.
    pub fn renderer(&self) -> &R {
        &self.renderer
    }

    /// Accesses the renderer to manage host presentation resources.
    pub fn renderer_mut(&mut self) -> &mut R {
        &mut self.renderer
    }

    /// Returns the mounted UI's configured system clipboard.
    pub fn clipboard(&self) -> crate::clipboard::Clipboard {
        self.ui.clipboard()
    }

    /// Checks whether the presented hit target is the focused editor.
    pub fn focused_text_input_hit(&self, position: crate::layout::Origin) -> bool {
        self.ui.focused_text_input_hit(self.view, position)
    }

    /// Returns the matching editor's software keyboard action.
    pub fn text_input_action(&self, session: u64) -> Option<crate::text::TextInputAction> {
        self.ui
            .text_input_action(self.view, session)
            .expect("mounted window view")
    }

    /// Runs the action if the editor still holds the original focus session.
    pub fn dispatch_text_input_action(
        &mut self,
        session: u64,
        action: crate::text::TextInputAction,
    ) -> Result<bool> {
        self.ui
            .dispatch_text_input_action(self.view, session, action)
    }

    /// Returns the matching editor's bounds from the last submitted frame.
    pub fn text_input_bounds(&self, session: u64) -> Option<super::SurfaceRect> {
        if self.text_input_session() != Some(session) {
            return None;
        }
        self.ui.focused_text_input_bounds(self.view)
    }

    /// Returns visible bounds and clipped edges of the presented editor.
    pub fn text_input_scroll_bounds(&self, session: u64) -> Option<super::TextInputScrollBounds> {
        if self.text_input_session() != Some(session) {
            return None;
        }
        self.ui.focused_text_input_scroll_bounds(self.view)
    }

    /// Scrolls the focused editor or a layout viewport clipping it.
    pub fn scroll_text_input(
        &mut self,
        session: u64,
        delta: crate::pointer::ScrollDelta,
    ) -> Result<bool> {
        if self.text_input_session() != Some(session)
            || !delta.x.get().is_finite()
            || !delta.y.get().is_finite()
            || delta == Default::default()
        {
            return Ok(false);
        }
        self.ui.scroll_focused_text_input(self.view, delta)
    }

    /// Returns the matching editor's selection geometry from its last submitted frame.
    pub fn text_input_selection_bounds(
        &self,
        session: u64,
    ) -> Option<crate::text::TextSelectionBounds> {
        let (presented_session, bounds) = self.text_selection?;
        (presented_session == session && self.text_input_session() == Some(session))
            .then_some(bounds)
    }

    /// Finds a UTF-8 caret offset at a point in the matching presented editor.
    pub fn text_input_offset(
        &self,
        session: u64,
        position: crate::layout::Origin,
    ) -> Option<usize> {
        if self.text_input_session() != Some(session) {
            return None;
        }
        self.ui.focused_text_input_offset(self.view, position)
    }

    /// Queries the focused editor for a matching host input session.
    pub fn text_input_state(
        &mut self,
        session: u64,
    ) -> Result<Option<&crate::text::TextInputState>> {
        if self.text_input_session() != Some(session) {
            return Ok(None);
        }
        self.ui.focused_text_input(self.view)
    }

    /// Applies a host edit only while its original editor still has focus.
    pub fn edit_text_input(
        &mut self,
        session: u64,
        edit: impl FnOnce(&mut crate::text::TextInputState) -> Result<bool>,
    ) -> Result<bool> {
        self.ui.edit_text_input(self.view, session, edit)
    }

    /// Returns the active read-only text selection session token when a selectable `Label`
    /// or `selection_scope` holds focus. Mutually exclusive with `text_input_session`.
    pub fn readonly_text_selection_session(&self) -> Option<u64> {
        self.ui
            .readonly_text_selection_session(self.view)
            .expect("mounted window view")
    }

    /// Checks whether `position` hits selectable text belonging to the focused read-only session.
    pub fn focused_readonly_text_hit(&self, position: crate::layout::Origin) -> bool {
        self.ui.focused_readonly_text_hit(self.view, position)
    }

    /// Summarizes the focused read-only selection for platform handles and floating menus.
    pub fn readonly_text_selection_state(
        &self,
        session: u64,
    ) -> Option<crate::text::ReadOnlySelectionState> {
        self.ui.readonly_text_selection_state(self.view, session)
    }

    /// Returns the matching read-only selection's endpoint bounds from the last submitted frame.
    pub fn readonly_text_selection_bounds(
        &self,
        session: u64,
    ) -> Option<crate::text::TextSelectionBounds> {
        let (presented_session, bounds) = self.text_selection?;
        (presented_session == session && self.readonly_text_selection_session() == Some(session))
            .then_some(bounds)
    }

    /// Returns the matching read-only text or scope bounds from the last submitted frame.
    pub fn readonly_text_bounds(&self, session: u64) -> Option<super::SurfaceRect> {
        if self.readonly_text_selection_session() != Some(session) {
            return None;
        }
        self.ui.focused_readonly_text_bounds(self.view)
    }

    /// Returns visible clipped bounds and vertical scroll flags for the focused read-only selection.
    pub fn readonly_text_scroll_bounds(
        &self,
        session: u64,
    ) -> Option<super::TextInputScrollBounds> {
        if self.readonly_text_selection_session() != Some(session) {
            return None;
        }
        self.ui.focused_readonly_text_scroll_bounds(self.view)
    }

    /// Scrolls an ancestor layout viewport clipping the focused read-only selection.
    pub fn scroll_readonly_text(
        &mut self,
        session: u64,
        delta: crate::pointer::ScrollDelta,
    ) -> Result<bool> {
        if self.readonly_text_selection_session() != Some(session)
            || !delta.x.get().is_finite()
            || !delta.y.get().is_finite()
            || delta == Default::default()
        {
            return Ok(false);
        }
        self.ui.scroll_focused_readonly_text(self.view, delta)
    }

    /// Applies a platform touch gesture (long-press word select or anchor/head handle drag)
    /// to the focused read-only text or selection scope.
    pub fn readonly_text_select_at(
        &mut self,
        session: u64,
        position: crate::layout::Origin,
        op: crate::text::ReadOnlySelectionOp,
    ) -> Result<bool> {
        self.ui
            .readonly_text_select_at(self.view, session, position, op)
    }

    /// Returns the selected text for the focused read-only label or selection scope.
    pub fn readonly_text_selected_text(&self, session: u64) -> Option<String> {
        self.ui.readonly_text_selected_text(self.view, session)
    }

    /// Selects all text in the focused read-only label or selection scope.
    pub fn readonly_text_select_all(&mut self, session: u64) -> Result<bool> {
        self.ui.readonly_text_select_all(self.view, session)
    }

    /// Clears the selection in the focused read-only label or selection scope.
    pub fn readonly_text_clear_selection(&mut self, session: u64) -> Result<bool> {
        self.ui.readonly_text_clear_selection(self.view, session)
    }

    /// Dispatches keyboard input in an embedded host. Tab can leave the view at
    /// either end of its focus order. Returns whether Solor consumed the event,
    /// allowing the host to retain its default action for unconsumed keys.
    pub fn dispatch_embedded_key(&mut self, event: &crate::keyboard::KeyEvent) -> Result<bool> {
        self.ui.dispatch_embedded_key(self.view, event)
    }

    /// Dispatches scroll input and reports whether the view consumed any of
    /// the delta. The host can apply its default action when no delta was consumed.
    pub fn dispatch_embedded_scroll(
        &mut self,
        sample: crate::pointer::PointerSample,
        delta: crate::pointer::ScrollDelta,
    ) -> Result<bool> {
        self.ui.dispatch_embedded_scroll(self.view, sample, delta)
    }

    /// Dispatches a pinch zoom gesture and reports whether the view consumed it.
    /// Embedded hosts such as the browser can suppress default page zoom when consumed.
    pub fn dispatch_embedded_pinch(
        &mut self,
        sample: crate::pointer::PointerSample,
        scale: f32,
        phase: crate::pointer::PinchPhase,
    ) -> Result<bool> {
        self.ui
            .dispatch_embedded_pinch(self.view, sample, scale, phase)
    }

    /// Finds a recipient for a host that supplies files without local paths.
    pub fn file_handle_drop_target(
        &self,
        position: crate::layout::Origin,
    ) -> Option<crate::NodeId> {
        self.ui.file_handle_drop_target(self.view, position)
    }

    /// Delivers file handles to a recipient found by [Self::file_handle_drop_target].
    pub fn drop_file_handles(
        &mut self,
        target: crate::NodeId,
        files: &[solor_io::FileHandle],
    ) -> Result<bool> {
        self.ui.drop_file_handles(self.view, target, files)
    }
}
impl<R: ViewRenderer + From<WindowBackground>> UiWindow<R> {
    /// Mounts the root with an opaque background.
    pub fn mount(ui: Ui, root: impl Render) -> Result<Self> {
        Self::mount_with_background(ui, root, WindowBackground::Opaque)
    }
    /// Mounts the root with the platform's requested background mode.
    pub fn mount_with_background(
        ui: Ui,
        root: impl Render,
        background: WindowBackground,
    ) -> Result<Self> {
        Self::with_renderer(ui, root, R::from(background))
    }
}

impl<R: ViewRenderer> WindowHandler<R::Target> for UiWindow<R> {
    fn text_shaper(&self) -> Option<crate::TextShaper> {
        Some(self.ui.text_shaper())
    }

    fn set_clipboard(&mut self, clipboard: std::rc::Rc<dyn crate::clipboard::PlatformClipboard>) {
        self.ui.set_clipboard(clipboard);
    }

    fn window_control_at(&self, position: crate::layout::Origin) -> Option<crate::WindowControl> {
        self.ui.window_control_at(self.view, position)
    }

    fn file_drop_target(&self, position: crate::layout::Origin) -> Option<crate::NodeId> {
        self.ui.file_drop_target(self.view, position)
    }

    fn drop_files(&mut self, target: crate::NodeId, paths: &[std::path::PathBuf]) -> Result<bool> {
        self.ui.drop_files(self.view, target, paths)
    }

    fn handles_back(&self) -> Result<bool> {
        self.ui.handles_back(self.view)
    }

    fn dispatch_back(&mut self, event: crate::BackEvent) -> Result<bool> {
        self.ui.dispatch_back(self.view, event)
    }

    fn text_input_session(&self) -> Option<u64> {
        self.ui
            .text_input_session(self.view)
            .expect("mounted window view")
    }

    fn text_input_purpose(&self) -> crate::text::TextInputPurpose {
        self.ui
            .text_input_purpose(self.view)
            .expect("mounted window view")
            .unwrap_or_default()
    }

    fn text_input_multiline(&self) -> bool {
        self.ui
            .text_input_multiline(self.view)
            .expect("mounted window view")
    }

    fn text_input_mode(&self) -> crate::text::TextInputMode {
        self.ui
            .text_input_mode(self.view)
            .expect("mounted window view")
            .unwrap_or_default()
    }

    fn text_input_ime_enabled(&self) -> bool {
        self.ui
            .text_input_ime_enabled(self.view)
            .expect("mounted window view")
    }

    fn poll_tasks(&mut self, waker: &std::task::Waker) -> Result<()> {
        #[cfg(feature = "svg-raster")]
        if let Some(zoom) = &mut self.zoom {
            zoom.poll(waker);
        }
        self.ui.poll_tasks(waker)
    }

    fn caret_bounds(&self) -> Option<crate::text::CaretBounds> {
        self.text_input_selection_bounds(self.text_selection?.0)?
            .head
    }

    fn input_method_state(&mut self) -> Option<&crate::text::TextInputState> {
        if self.text_input_mode() == crate::text::TextInputMode::Password
            || !self.text_input_ime_enabled()
        {
            return None;
        }
        self.ui
            .focused_text_input(self.view)
            .expect("mounted window view")
            .filter(|input| !input.is_masked())
    }

    fn set_window_resizable(&mut self, resizable: bool) -> Result<()> {
        self.ui.set_window_resizable(self.view, resizable)
    }

    fn set_semantics_enabled(&mut self, enabled: bool) -> Result<()> {
        self.ui.set_semantics_enabled(self.view, enabled)
    }

    fn semantic_tree(&mut self) -> Result<Option<crate::SemanticTree>> {
        self.ui.flush()?;
        Ok(Some(self.ui.snapshot_semantic_tree(self.view)?))
    }

    fn take_semantic_updates(&mut self) -> Result<Option<crate::SemanticUpdate>> {
        self.ui.flush()?;
        self.ui.take_semantic_updates(self.view)
    }

    fn dispatch_semantic_action(
        &mut self,
        target: crate::SemanticNodeId,
        action: crate::SemanticAction,
    ) -> Result<bool> {
        self.ui.flush()?;
        let handled = self
            .ui
            .dispatch_semantic_action(self.view, target, action)?;
        if handled {
            self.ui.flush()?;
        }
        Ok(handled)
    }

    fn event(&mut self, event: WindowEvent) -> Result<EventResponse> {
        let mut response = EventResponse::default();
        match event {
            WindowEvent::FileDropHover { target, hovered } => {
                self.ui.file_drop_hover(self.view, target, hovered)?;
            }
            WindowEvent::TextInput(edit) => {
                response.consumed = self.ui.dispatch_text_input(self.view, edit)?;
            }
            WindowEvent::Pointer(input) => return self.pointer_event(input, None),
            WindowEvent::KeyboardFocus(active) => {
                self.ui.set_window_keyboard_focus(self.view, active)?;
            }
            WindowEvent::Key(event) => {
                response.consumed = self.ui.route_key(self.view, &event, true)?
                    == crate::keyboard::KeyDispatch::Consumed;
            }
            WindowEvent::FrameReady(time) => {
                if let Some(instance) = self.ui.instances.get_mut(&self.view) {
                    instance.pointer.mark_drag_frame(time);
                }
                if std::mem::take(&mut self.animate) {
                    self.ui.dispatch_frame(self.view, time)?;
                    response.redraw = true;
                }
            }
            _ => {}
        }
        response.redraw |= self
            .next_redraw()
            .is_some_and(|deadline| deadline <= Instant::now());
        Ok(response)
    }

    fn pointer_cursor(&self, pointer: crate::pointer::PointerId) -> crate::style::Cursor {
        self.ui.pointer_cursor(self.view, pointer)
    }

    fn next_redraw(&self) -> Option<Instant> {
        #[cfg(feature = "svg-raster")]
        if self.zoom.as_ref().is_some_and(|zoom| zoom.ready()) {
            return Some(Instant::now());
        }
        self.ui.next_redraw(self.view)
    }

    fn frame(
        &mut self,
        size: Size,
        scale: RasterScale,
    ) -> Result<<R::Target as Presentation>::Frame<'_>> {
        let recorded = self.record(size)?;
        #[cfg(feature = "svg-raster")]
        let recorded = self.refine_zoom(recorded, scale)?;
        let (output, token) = recorded.render(&mut self.renderer, scale, &self.ui)?;
        self.prepared = Some(token);
        Ok(output)
    }

    fn frame_submitted(&mut self) -> Result<()> {
        if let Some(token) = self.prepared.take() {
            self.accept_frame(token)?;
        }
        Ok(())
    }

    fn trim_idle(&mut self) {
        #[cfg(feature = "svg-raster")]
        if let Some(zoom) = &mut self.zoom {
            zoom.trim_idle();
        }
        self.ui.trim_idle_caches();
        self.renderer.trim_idle();
    }

    fn trim_hidden(&mut self) {
        #[cfg(feature = "svg-raster")]
        {
            self.zoom = None;
        }
        self.ui.trim_hidden_caches();
        self.renderer.trim_hidden();
    }
}
