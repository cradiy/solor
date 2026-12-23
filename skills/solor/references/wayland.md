# Wayland surfaces and compositor effects

Choose the owner of the pixels first.

| Desired result | API |
| --- | --- |
| Refract content already painted inside the same Solor view | [LiquidGlassTheme or a standalone effect](widgets.md#liquid-glass-solor-liquid-glass) |
| Blur the desktop behind a transparent surface using a rectangular mask | `set_background_blur_region(&rects)` |
| Apply separate materials to a panel's capsules, a dock or a popup | `set_backdrop_regions(&regions)` with compositor capability negotiation |
| Add a protocol Solor does not manage to an existing surface | [Attach a Wayland extension](#attach-a-wayland-extension) |

## Apply desktop glass

Use `solor` and `solor-platform`. Desktop effects are rendered by the compositor and require no Solor GPU feature. Choose `WindowOptions::transparent()` or `LayerShellOptions::transparent()` and leave the relevant pixels translucent. An opaque root fill hides the desktop effect.

- For ordinary windows and `Application::open_popup`, use the UI-thread `WindowHandle`.
- For panels, `Application::open_layer_surface_with` passes a `WindowHandle` to the root builder and returns a thread-safe `layer_shell::LayerSurfaceHandle`. Both can set regions. Use the UI handle for capability subscriptions and custom protocol objects.
- The Linux custom-role `popup::PopupHandle` also accepts regions. Put Linux-specific imports and calls behind `#[cfg(target_os = "linux")]`.

This example takes two already measured capsule rectangles. Derive them from the current layout in **surface-local logical pixels**. Recompute when geometry changes, including position changes within a resized panel. Pass all visible regions in one call.

```rust
use solor::px;
use solor_platform::{
    BackdropFallback, BackdropMaterial, BackdropRegion, SurfaceRect, WindowHandle,
};

fn panel_glass(
    window: &WindowHandle,
    left: SurfaceRect,
    right: SurfaceRect,
) -> std::io::Result<()> {
    let glass = BackdropMaterial {
        blur_radius: px(16.0),
        frost: 0.7,
        edge_frost: 0.1,
        bevel_width: px(8.0),
        refraction: px(-3.0),
        dispersion: px(0.5),
        sheen: 0.2,
        ..Default::default()
    };
    let primary = BackdropRegion::new(left, glass).rounded(px(18.0));
    let mut secondary = BackdropRegion::new(
        right,
        BackdropMaterial {
            frost: 0.35,
            ..glass
        },
    )
    .rounded(px(18.0));
    secondary.fallback = BackdropFallback::None;
    window.set_backdrop_regions(&[primary, secondary])
}
```

Each setter replaces the entire prior request, including a request made with the other blur setter. Pass `&[]` to clear. Input is independent. For gaps between panel controls, supply just the interactive rectangles to `LayerSurfaceHandle::set_input_region(Some(&rects))`. An empty slice inside `Some` passes all pointer and touch input through, while `None` restores full-surface input.

### Capabilities and fallback

1. Submit the desired regions even if the initial `backdrop_capabilities()` is empty. Solor tracks protocol announcements and withdrawals. Read the current capabilities first when adapting the UI, then retain the subscription from `window.observe_backdrop_capabilities(...)` or call `.bind_to(cx)` on it.
2. With Afar optics, check individual flags such as `refraction`, `dispersion`, `color_adjust`, `specular` and `per_corner_radius`. Missing parameters are ignored. `standard_blur` describes the separate standard protocol. A successful setter accepts the request without guaranteeing any particular visual result.
3. Without optical support, `ext-background-effect-v1` can blur a rounded mask for regions using the default `BackdropFallback::Blur`. The example leaves the secondary area unchanged on that path. Without either protocol, ensure the app's own tint and text still have sufficient contrast.

The Wayland backend accepts up to 32 optical regions per surface. Check `max_regions` when advertised. Skip empty rectangles and keep dimensions at least 1/256 logical pixel for Wayland fixed point. Invalid requests return an error and preserve the previous request. Use `.rounded(...)` with one radius or `solor::style::Corners` and set `corner_exponent` to 2 for circular corners or higher for superellipses. Keep frost weights in `0..=1`, use a positive bevel power, and choose signed refraction independently of the nonnegative bevel width.

[Material fields and units](https://github.com/cradiy/solor/blob/main/crates/solor/src/platform/backdrop.rs) · [Validation](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/surface_control/backdrop.rs) · [Protocol selection](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/background_effect.rs) · [Afar XML](https://github.com/cradiy/solor/blob/main/crates/solor-linux/protocols/afar-backdrop-v1.xml)

## Attach a Wayland extension

For an additional protocol, use `WaylandWindowExt` on the existing window. This Linux-only example adds a game content hint. In addition to [pinned solor-platform](capabilities.md#choose-the-dependency-source) and `anyhow`, declare compatible client crates in the application manifest. Verify versions against the selected [Linux backend](https://github.com/cradiy/solor/blob/main/crates/solor-linux/Cargo.toml).

```toml
[target.'cfg(target_os = "linux")'.dependencies]
wayland-client = "0.31"
wayland-protocols = { version = "0.32", features = ["client", "staging"] }
```

```rust
use solor_platform::{WaylandExtension, WaylandWindowExt, WindowHandle};
use wayland_client::delegate_noop;
use wayland_protocols::wp::content_type::v1::client::{
    wp_content_type_manager_v1::WpContentTypeManagerV1,
    wp_content_type_v1::{Type, WpContentTypeV1},
};

struct Hint(WpContentTypeV1);
delegate_noop!(Hint: ignore WpContentTypeManagerV1);
delegate_noop!(Hint: ignore WpContentTypeV1);

impl Drop for Hint {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

fn game_hint(window: &WindowHandle) -> anyhow::Result<WaylandExtension<Hint>> {
    let hint = window.attach_wayland_extension(|wl| {
        let manager: WpContentTypeManagerV1 = wl.globals.bind(wl.queue, 1..=1, ())?;
        let object = manager.get_surface_content_type(wl.surface, wl.queue, ());
        manager.destroy();
        Ok(Hint(object))
    })?;
    hint.update(|state| state.0.set_content_type(Type::Game))?;
    window.request_wayland_commit();
    Ok(hint)
}
```

- Store the returned `WaylandExtension<Hint>` with the owning window. Dropping it detaches the extension. Destroy owned protocol objects in the state's `Drop`. Handle a missing global at the call site if the hint is optional.
- Bind through the supplied globals and queue. The borrowed `wl.surface` carries the pixels, including on movable layers. Implement `wayland_client::Dispatch` on your state for eventful interfaces. Solor dispatches on the UI thread. Inside an event handler, mutate the provided state directly. Reentering `update` can fail while it is borrowed.
- Solor owns socket reads, surface roles, buffers and commits. Avoid duplicating single-owner objects such as the built-in backdrop. For double-buffered protocol changes call `request_wayland_commit()` after updating. Requests in one loop turn coalesce without requiring a redraw.

[Extension state and dispatch](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/extension.rs) · [Window extension trait](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/application.rs) · [Layer surface controls](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/layer_shell/handle.rs)
