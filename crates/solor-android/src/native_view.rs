use super::{AndroidWindow, WindowLife, services};
use anyhow::{Context as _, Result, ensure};
use jni::{
    JNIEnv,
    objects::{GlobalRef, JObject, JValue},
};
use solor::{
    AnchorHandle, Context, Pixels,
    layout::Size,
    platform::{AnchorBounds, WindowSubscription},
    raster::RasterScale,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) type Slots = RefCell<HashMap<AnchorHandle, Slot>>;

pub(super) struct Slot {
    view: GlobalRef,
    placement: Option<[i32; 8]>,
}

/// A native child owned by the component that created it.
#[derive(Clone, Copy)]
pub struct NativeView(AnchorHandle);

impl NativeView {
    /// Attach this to one element with `div().track_anchor(view.anchor())`.
    pub fn anchor(self) -> AnchorHandle {
        self.0
    }

    /// Accesses the child on the Android UI thread while the component is mounted.
    pub fn with_view<T>(
        self,
        action: impl for<'local> FnOnce(&mut JNIEnv<'local>, &JObject<'local>) -> Result<T>,
    ) -> Result<T> {
        let window = services::current_window()?;
        let view = window
            .native_views
            .borrow()
            .get(&self.0)
            .context("native view is no longer mounted")?
            .view
            .clone();
        window
            .wake
            .with_view("accessing Android child view", |env, _| {
                action(env, view.as_obj())
            })
    }
}

/// Creates an unattached Android View using the Activity as its context.
/// The child is placed above the Solor surface and receives native input. Its anchor
/// supplies rectangular bounds and clipping. Solor effects and sibling stacking do
/// not cross the surface boundary.
pub fn native_view(
    cx: &mut Context<'_>,
    create: impl for<'local> FnOnce(&mut JNIEnv<'local>, &JObject<'local>) -> Result<JObject<'local>>,
) -> Result<NativeView> {
    let window = services::current_window()?;
    let view = services::with_activity(|env, activity| {
        let child = create(env, activity)?;
        ensure!(
            !child.is_null() && env.is_instance_of(&child, "android/view/View")?,
            "expected an Android View"
        );
        ensure!(
            env.call_method(&child, "getParent", "()Landroid/view/ViewParent;", &[])?
                .l()?
                .is_null(),
            "Android View already has a parent"
        );
        env.new_global_ref(child).map_err(Into::into)
    })?;
    let anchor = AnchorHandle::new();
    window.native_views.borrow_mut().insert(
        anchor,
        Slot {
            view,
            placement: None,
        },
    );
    let weak = Rc::downgrade(&window);
    WindowSubscription::new(move || {
        if let Some(window) = weak.upgrade().filter(|w| w.open.get())
            && let Some(mut slot) = window.native_views.borrow_mut().remove(&anchor)
        {
            slot.place(&window, None);
        }
    })
    .bind_to(cx);
    Ok(NativeView(anchor))
}

pub(super) fn sync(window: &WindowLife, ui: &AndroidWindow, viewport: Size, scale: RasterScale) {
    for (&anchor, slot) in window.native_views.borrow_mut().iter_mut() {
        let placement = ui
            .anchor_bounds(anchor)
            .and_then(|b| placement(b, viewport, scale));
        slot.place(window, placement);
    }
}

fn placement(anchor: AnchorBounds, viewport: Size, scale: RasterScale) -> Option<[i32; 8]> {
    let device = |v: Pixels| (f64::from(v) * scale.0).round() as i32;
    let bounds = anchor.bounds;
    let clip = anchor.visible;
    let left = device(clip.origin.x).max(0);
    let top = device(clip.origin.y).max(0);
    let right = device((clip.origin.x + clip.size.width).min(viewport.width));
    let bottom = device((clip.origin.y + clip.size.height).min(viewport.height));
    (right > left && bottom > top).then(|| {
        [
            left,
            top,
            right - left,
            bottom - top,
            device(bounds.origin.x) - left,
            device(bounds.origin.y) - top,
            device(bounds.size.width),
            device(bounds.size.height),
        ]
    })
}

impl Slot {
    fn place(&mut self, window: &WindowLife, next: Option<[i32; 8]>) {
        if self.placement == next {
            return;
        }
        let result = window
            .wake
            .with_view("placing Android child view", |env, host| {
                let rect = if let Some(values) = next {
                    let data = env.new_int_array(8)?;
                    env.set_int_array_region(&data, 0, &values)?;
                    JObject::from(data)
                } else {
                    JObject::null()
                };
                env.call_method(
                    host,
                    "placeNativeView",
                    "(Landroid/view/View;[I)V",
                    &[JValue::Object(self.view.as_obj()), JValue::Object(&rect)],
                )?;
                Ok(())
            });
        match result {
            Ok(()) => self.placement = next,
            Err(error) => log::warn!("Android child placement failed: {error:#}"),
        }
    }
}
