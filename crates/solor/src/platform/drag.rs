//! Native drag sessions and window hooks.
use std::{
    fmt,
    io::{Error, ErrorKind, Result as IoResult},
    path::PathBuf,
    pin::Pin,
    rc::Weak,
};

use super::WindowHandle;
use crate::layout::{Origin, Size};

/// Resolves to whether a drop target accepted a file copy.
pub type FileDrag = Pin<Box<dyn Future<Output = IoResult<bool>>>>;

impl WindowHandle {
    /// Offers local files and directories for copying during a pointer drag.
    /// Call after crossing the drag threshold with the primary button held.
    /// Await the result to distinguish acceptance from cancellation or rejection.
    pub fn drag_files(&self, paths: Vec<PathBuf>) -> FileDrag {
        let Some(window) = self.0.upgrade().filter(|w| w.is_open()) else {
            return Box::pin(std::future::ready(Err(ErrorKind::BrokenPipe.into())));
        };
        if paths.is_empty()
            || paths
                .iter()
                .any(|path| !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0))
        {
            return Box::pin(std::future::ready(Err(Error::new(
                ErrorKind::InvalidInput,
                "file drag requires absolute paths",
            ))));
        }
        window.drag_files(paths)
    }
}

/// Unique identifier for one in-process native drag session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SystemDragId(u64);

impl SystemDragId {
    /// Creates an identifier from a host-allocated monotonic raw ID.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw numeric identifier.
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Visibility policy applied to the originating window while a native drag session runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragSourceWindowPolicy {
    /// Leave the source window visible and interactive during the native drag.
    #[default]
    KeepVisible,
    /// Unmap or hide the source window while the native drag is active, restoring it
    /// if it remains open when the drag ends.
    HideWhileNative,
}

/// Configuration for initiating a native cross-window drag session.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[must_use]
pub struct SystemDragOptions {
    /// Visibility policy applied to the source window while the native drag is active.
    pub source_window: DragSourceWindowPolicy,
    /// Initial logical size of the native drag-icon surface, when an icon view is provided.
    pub icon_size: Option<Size>,
    /// Pointer offset inside the drag-icon surface in logical pixels.
    pub icon_hotspot: Origin,
}

impl SystemDragOptions {
    /// Creates default drag options keeping the source window visible.
    pub const fn new() -> Self {
        Self {
            source_window: DragSourceWindowPolicy::KeepVisible,
            icon_size: None,
            icon_hotspot: Origin {
                x: crate::px(0.0),
                y: crate::px(0.0),
            },
        }
    }

    /// Sets how the source window behaves while the native drag is active.
    pub const fn source_window(mut self, policy: DragSourceWindowPolicy) -> Self {
        self.source_window = policy;
        self
    }

    /// Sets the logical size of the drag-icon surface.
    pub const fn icon_size(mut self, size: Size) -> Self {
        self.icon_size = Some(size);
        self
    }

    /// Sets the pointer hotspot offset inside the drag-icon surface in logical pixels.
    pub const fn icon_hotspot(mut self, hotspot: Origin) -> Self {
        self.icon_hotspot = hotspot;
        self
    }
}

/// Drag event delivered on the UI thread to an in-process target [`WindowHandle`].
#[derive(Clone, Debug, PartialEq)]
pub enum SystemDragEvent {
    /// The native drag entered this window at `position` in logical surface coordinates.
    Enter {
        /// Identifier of the active drag session.
        id: SystemDragId,
        /// Window from which the drag originated.
        source: WindowHandle,
        /// Pointer position relative to this window in logical pixels.
        position: Origin,
    },
    /// The native drag moved inside this window.
    Move {
        /// Identifier of the active drag session.
        id: SystemDragId,
        /// Window from which the drag originated.
        source: WindowHandle,
        /// Pointer position relative to this window in logical pixels.
        position: Origin,
    },
    /// The native drag left this window without dropping.
    Leave {
        /// Identifier of the active drag session.
        id: SystemDragId,
        /// Window from which the drag originated.
        source: WindowHandle,
    },
    /// The user released the pointer to drop onto this window.
    Drop {
        /// Identifier of the active drag session.
        id: SystemDragId,
        /// Window from which the drag originated.
        source: WindowHandle,
        /// Drop position relative to this window in logical pixels.
        position: Origin,
    },
}

/// Acceptance decision returned by a target window's [`WindowHandle::set_system_drag_handler`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemDragResponse {
    /// Whether this target window accepts a drop at the current pointer position.
    pub accept: bool,
}

impl SystemDragResponse {
    /// Indicates that the target window accepts the drag/drop.
    pub const fn accept() -> Self {
        Self { accept: true }
    }

    /// Indicates that the target window rejects the drag/drop.
    pub const fn reject() -> Self {
        Self { accept: false }
    }
}

/// Terminal outcome delivered to the drag initiator's `on_end` callback.
#[derive(Clone, Debug, PartialEq)]
pub enum SystemDragEnd {
    /// An in-process target window accepted the drop.
    Dropped {
        /// Target window that handled the drop.
        target: WindowHandle,
        /// Drop position relative to `target` in logical pixels.
        position: Origin,
    },
    /// The drag was released outside any accepting target window (e.g., over the desktop).
    Unaccepted,
    /// The drag was cancelled before completion (for example via Escape or source teardown).
    Cancelled,
}

/// Platform backend control interface for an active native drag session.
pub trait PlatformDragSession {
    /// Returns this session's unique identifier.
    fn id(&self) -> SystemDragId;
    /// Returns true while the native drag session has not yet ended.
    fn is_active(&self) -> bool;
    /// Updates the drag-icon surface logical size and hotspot offset.
    fn update_icon(&self, size: Size, hotspot: Origin) -> IoResult<()>;
    /// Shows or hides the drag-icon visual without terminating the native drag session.
    fn set_icon_visible(&self, visible: bool) -> IoResult<()>;
    /// Schedules a repaint for the drag-icon view.
    fn request_icon_redraw(&self);
    /// Requests cancellation of the active drag session.
    fn cancel(&self);
}

/// Cloneable UI-thread control handle for an active native cross-window drag session.
#[derive(Clone)]
pub struct SystemDragSession {
    id: SystemDragId,
    inner: Weak<dyn PlatformDragSession>,
}

impl fmt::Debug for SystemDragSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemDragSession")
            .field("id", &self.id)
            .field("active", &self.is_active())
            .finish()
    }
}

impl SystemDragSession {
    /// Wraps a backend drag session implementation.
    pub fn new(id: SystemDragId, session: Weak<dyn PlatformDragSession>) -> Self {
        Self { id, inner: session }
    }

    /// Returns this session's identifier.
    pub fn id(&self) -> SystemDragId {
        self.id
    }

    /// Returns true while the drag session is still active.
    pub fn is_active(&self) -> bool {
        self.inner
            .upgrade()
            .is_some_and(|session| session.is_active())
    }

    /// Updates the drag-icon surface logical dimensions and pointer hotspot offset.
    ///
    /// Returns `InvalidInput` when `size` is non-positive/non-finite or `hotspot` is non-finite,
    /// and `BrokenPipe` when the session has already ended.
    pub fn update_icon(&self, size: Size, hotspot: Origin) -> IoResult<()> {
        if !size.width.get().is_finite()
            || !size.height.get().is_finite()
            || size.width.get() <= 0.0
            || size.height.get() <= 0.0
            || !hotspot.x.get().is_finite()
            || !hotspot.y.get().is_finite()
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "invalid drag icon size or hotspot",
            ));
        }
        let session = self
            .inner
            .upgrade()
            .filter(|session| session.is_active())
            .ok_or_else(|| Error::new(ErrorKind::BrokenPipe, "drag session ended"))?;
        session.update_icon(size, hotspot)
    }

    /// Shows or hides the drag-icon visual without cancelling the drag session.
    ///
    /// Returns `BrokenPipe` if the drag session has already ended.
    pub fn set_icon_visible(&self, visible: bool) -> IoResult<()> {
        let session = self
            .inner
            .upgrade()
            .filter(|session| session.is_active())
            .ok_or_else(|| Error::new(ErrorKind::BrokenPipe, "drag session ended"))?;
        session.set_icon_visible(visible)
    }

    /// Schedules a repaint for the drag-icon surface while the drag is active.
    pub fn request_icon_redraw(&self) {
        if let Some(session) = self.inner.upgrade().filter(|session| session.is_active()) {
            session.request_icon_redraw();
        }
    }

    /// Requests cancellation of the active drag session.
    pub fn cancel(&self) {
        if let Some(session) = self.inner.upgrade().filter(|session| session.is_active()) {
            session.cancel();
        }
    }
}
