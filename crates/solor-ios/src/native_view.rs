//! Native `UIView` child embedding anchored to Solor layout nodes on iOS / iPadOS.
use solor::{layout::Size, platform::AnchorBounds};

/// Clipped container frame and child offset in logical UIKit points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NativeViewPlacement {
    /// Visible container origin X in host view coordinates.
    pub(crate) clip_x: f64,
    /// Visible container origin Y in host view coordinates.
    pub(crate) clip_y: f64,
    /// Visible container width.
    pub(crate) clip_w: f64,
    /// Visible container height.
    pub(crate) clip_h: f64,
    /// Child origin X relative to the clipping container.
    pub(crate) child_x: f64,
    /// Child origin Y relative to the clipping container.
    pub(crate) child_y: f64,
    /// Child full layout width.
    pub(crate) child_w: f64,
    /// Child full layout height.
    pub(crate) child_h: f64,
}

/// Computes logical-point container clipping and child offset for a mounted native `UIView`.
/// Returns `None` when the anchor is clipped completely outside the viewport or has empty extent.
pub(crate) fn compute_placement(
    anchor: AnchorBounds,
    viewport: Size,
) -> Option<NativeViewPlacement> {
    let vp_w = f64::from(viewport.width.get());
    let vp_h = f64::from(viewport.height.get());
    if !vp_w.is_finite() || !vp_h.is_finite() || vp_w <= 0.0 || vp_h <= 0.0 {
        return None;
    }

    let bounds = anchor.bounds;
    let visible = anchor.visible;
    let values = [
        f64::from(bounds.origin.x.get()),
        f64::from(bounds.origin.y.get()),
        f64::from(bounds.size.width.get()),
        f64::from(bounds.size.height.get()),
        f64::from(visible.origin.x.get()),
        f64::from(visible.origin.y.get()),
        f64::from(visible.size.width.get()),
        f64::from(visible.size.height.get()),
    ];
    if !values.iter().all(|v| v.is_finite()) {
        return None;
    }
    let [bx, by, bw, bh, vx, vy, vw, vh] = values;
    if bw <= 0.0 || bh <= 0.0 || vw <= 0.0 || vh <= 0.0 {
        return None;
    }

    let left = vx.max(0.0);
    let top = vy.max(0.0);
    let right = (vx + vw).min(vp_w);
    let bottom = (vy + vh).min(vp_h);
    let clip_w = right - left;
    let clip_h = bottom - top;
    if clip_w <= 0.0 || clip_h <= 0.0 {
        return None;
    }

    Some(NativeViewPlacement {
        clip_x: left,
        clip_y: top,
        clip_w,
        clip_h,
        child_x: bx - left,
        child_y: by - top,
        child_w: bw,
        child_h: bh,
    })
}

#[cfg(target_os = "ios")]
pub use native::{NativeView, native_view};
#[cfg(target_os = "ios")]
pub(crate) use native::{attach_host_view, clear_all, sync};

#[cfg(target_os = "ios")]
mod native {
    use super::{NativeViewPlacement, compute_placement};
    use anyhow::{Context as _, Result, ensure};
    use objc2::{MainThreadMarker, rc::Retained};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_ui_kit::{UIColor, UIView};
    use solor::{
        AnchorHandle, Context,
        layout::Size,
        platform::{AnchorBounds, WindowSubscription},
    };
    use std::{cell::RefCell, collections::HashMap};

    struct Slot {
        container: Retained<UIView>,
        child: Retained<UIView>,
        placement: Option<NativeViewPlacement>,
    }

    #[derive(Default)]
    struct Registry {
        host: Option<Retained<UIView>>,
        slots: HashMap<AnchorHandle, Slot>,
    }

    thread_local! {
        static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
    }

    /// A native `UIView` child owned by the Solor component that created it.
    #[derive(Clone, Copy)]
    pub struct NativeView(AnchorHandle);

    impl NativeView {
        /// Attach this handle to one element with `div().track_anchor(view.anchor())`.
        pub fn anchor(self) -> AnchorHandle {
            self.0
        }

        /// Accesses the embedded `UIView` on the iOS main thread while the component is mounted.
        pub fn with_view<T>(
            self,
            action: impl FnOnce(&UIView, MainThreadMarker) -> Result<T>,
        ) -> Result<T> {
            let mtm = MainThreadMarker::new()
                .context("NativeView::with_view must be called on the iOS main thread")?;
            let child = REGISTRY.with(|reg| {
                reg.borrow()
                    .slots
                    .get(&self.0)
                    .map(|slot| slot.child.clone())
            });
            let child = child.context("native view is no longer mounted")?;
            action(&child, mtm)
        }
    }

    /// Registers the active root `SolorView` that hosts embedded native child views.
    pub(crate) fn attach_host_view(host: &UIView) {
        REGISTRY.with(|reg| {
            let mut reg = reg.borrow_mut();
            reg.host = Some(Retained::from(host));
            for slot in reg.slots.values() {
                if slot.container.superview().is_none() {
                    host.addSubview(&slot.container);
                }
            }
        });
    }

    /// Detaches and releases all embedded native child views when the window closes.
    pub(crate) fn clear_all() {
        REGISTRY.with(|reg| {
            let mut reg = reg.borrow_mut();
            for (_, slot) in reg.slots.drain() {
                slot.child.removeFromSuperview();
                slot.container.removeFromSuperview();
            }
            reg.host = None;
        });
    }

    /// Creates an embedded native `UIView` placed above the Solor surface.
    ///
    /// Its anchor supplies rectangular bounds and clipping via `div().track_anchor(view.anchor())`.
    /// The child receives native UIKit input directly and is automatically removed from its
    /// superview when the owning Solor component unmounts.
    pub fn native_view(
        cx: &mut Context<'_>,
        create: impl FnOnce(MainThreadMarker) -> Result<Retained<UIView>>,
    ) -> Result<NativeView> {
        let mtm =
            MainThreadMarker::new().context("native_view must be called on the iOS main thread")?;
        let child = create(mtm)?;
        ensure!(
            child.superview().is_none(),
            "UIView already has a superview"
        );

        let zero_rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(0.0, 0.0));
        let container = UIView::initWithFrame(mtm.alloc(), zero_rect);
        container.setClipsToBounds(true);
        container.setBackgroundColor(Some(&UIColor::clearColor()));
        container.setHidden(true);
        container.addSubview(&child);

        let anchor = AnchorHandle::new();
        REGISTRY.with(|reg| {
            let mut reg = reg.borrow_mut();
            if let Some(host) = reg.host.as_deref() {
                host.addSubview(&container);
            }
            reg.slots.insert(
                anchor,
                Slot {
                    container,
                    child,
                    placement: None,
                },
            );
        });

        WindowSubscription::new(move || {
            REGISTRY.with(|reg| {
                if let Some(slot) = reg.borrow_mut().slots.remove(&anchor) {
                    slot.child.removeFromSuperview();
                    slot.container.removeFromSuperview();
                }
            });
        })
        .bind_to(cx);

        Ok(NativeView(anchor))
    }

    /// Synchronizes all mounted native child view frames and clip containers with the latest layout.
    pub(crate) fn sync(
        anchor_bounds: impl Fn(AnchorHandle) -> Option<AnchorBounds>,
        viewport: Size,
    ) {
        REGISTRY.with(|reg| {
            let mut reg = reg.borrow_mut();
            let host = reg.host.clone();
            for (&anchor, slot) in &mut reg.slots {
                if let Some(host) = host.as_deref()
                    && slot.container.superview().is_none()
                {
                    host.addSubview(&slot.container);
                }
                let next = anchor_bounds(anchor).and_then(|b| compute_placement(b, viewport));
                if slot.placement == next {
                    continue;
                }
                match next {
                    Some(p) => {
                        slot.container.setFrame(CGRect::new(
                            CGPoint::new(p.clip_x, p.clip_y),
                            CGSize::new(p.clip_w, p.clip_h),
                        ));
                        slot.child.setFrame(CGRect::new(
                            CGPoint::new(p.child_x, p.child_y),
                            CGSize::new(p.child_w, p.child_h),
                        ));
                        slot.container.setHidden(false);
                    }
                    None => {
                        slot.container.setHidden(true);
                    }
                }
                slot.placement = next;
            }
        });
    }
}

#[cfg(test)]
#[path = "../tests/unit/native_view.rs"]
mod tests;
