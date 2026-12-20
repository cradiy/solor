# Games and 3D

## Choose the integration point

| Task | Direct dependencies |
| --- | --- |
| Animate a UI property, draw a plot, or run a simple frame callback | `solor` and the selected host. See [paint and frame scheduling](components.md#layout-paint-and-frame-scheduling). |
| Embed a simulation with actions, collision or sprites | Add `solor-game`. Enable its `gamepad` feature for controller discovery and bindings. |
| CPU-side cameras, bounds, picking, mesh data or poses | `solor-3d` with `default-features = false`. Supply assets and file parsers in the application or an extension. |
| Depth-tested 3D inside a native GPU window | Enable `solor-platform/gpu` and `solor-3d/gpu` (the latter is on by default in a direct dependency). Select `Renderer::Gpu` when opening the window. The 3D GPU module is gated out on wasm32. |
| Application-owned wgpu render graph | Start with `solor_platform::GpuWindowExt`. Add `solor-render-gpu` for direct renderer use or `GpuTextureSurface`. Use matching wgpu types from the selected revision. |

Pin all Solor dependencies [together](capabilities.md#choose-the-dependency-source). The simulation and 3D renderer can be used independently.

## Embed a simulation

Use a bounded viewport. Keep per-step world data in the game. Emit discrete events with `cx.emit` and update HUD signals in `.on_event(...)`. Use `game(world)` for an owned simulation or `game(signal)` to let UI controls access the same world. Each running viewport advances its world, so choose a single driver for shared state.

```rust
use solor::{IntoElement, Styled, layout::{Origin, Size}, px, rgb};
use solor_game::{DrawContext, Game, UpdateContext, bindings, game};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action { Move }

struct Marker {
    previous: f32,
    x: f32,
}

impl Game for Marker {
    type Action = Action;
    type Event = ();

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        self.previous = self.x;
        let dx = cx.input.vector(Action::Move)[0] * 180.0 * cx.delta_seconds();
        self.x = (self.x + dx).clamp(0.0, (cx.size.width.get() - 12.0).max(0.0));
    }

    fn draw(&self, cx: &mut DrawContext) -> anyhow::Result<()> {
        let x = self.previous + (self.x - self.previous) * cx.interpolation();
        cx.fill_rect(
            Origin { x: px(x), y: px(8.0) },
            Size { width: px(12.0), height: px(12.0) },
            rgb(0x3478dc),
        )
    }
}

fn marker() -> impl IntoElement {
    game(Marker { previous: 0.0, x: 0.0 })
        .w_full()
        .h(px(32.0))
        .auto_focus()
        .bind_vector(bindings::ARROWS, Action::Move)
        .tick_rate(120)
}
```

- `tick_rate` controls fixed updates per simulation second. The default is 60. Interpolate physics poses for drawing and reset both poses after teleports. For an orbit viewer use `GameClock::variable(max_delta)` to step once per nonzero interval.
- If a 120 Hz simulation draws at roughly 60 FPS in a window, check [window frame pacing and presentation](platforms.md#diagnose-window-frame-rates) before changing the simulation step.
- Use `pressed` and `released` for edges, `held` for continuous actions and `vector` for motion. `bindings::PHYSICAL_WASD` follows key positions on hosts with physical keys. `bindings::WASD` follows logical characters. Focus the viewport before testing keys. Use `.running(signal)` to gate updates.
- With `gamepad` enabled, bind a stick with `.bind_stick(GamepadStick::Left, Action::Move)`. Inspect `cx.input.gamepads()` for per-device input. For touch use `.drag_stick(...)` or `.bind_touches(...)`. Keep platform-specific pointer locks at the window boundary. On Wayland distinguish requested lock from `is_pointer_locked()` and observe changes when driving relative motion.

[Game and input bindings](https://github.com/cradiy/solor/blob/main/crates/solor-game/src/lib.rs) · [Gamepads](https://github.com/cradiy/solor/blob/main/crates/solor-game/src/input/gamepad.rs) · [Camera, tiles and gestures](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/archipelago/main.rs) · [Wayland window extensions](https://github.com/cradiy/solor/blob/main/crates/solor-linux/src/wayland/application.rs)

## Draw a native 3D scene

In `run_window_with` use `WindowOptions::new("Scene").renderer(Renderer::Gpu)`. Import `solor_platform::GpuWindowExt` and check `window.gpu_context()`. Build resources when the device is ready. The following helper takes the context supplied by that window and returns an ordinary element.

```rust
use solor::{IntoElement, Styled, div, px};
use solor_3d::{Camera, Geometry, InstanceList, Viewport};
use solor_platform::WindowGpuContext;

fn preview(gpu: &WindowGpuContext) -> anyhow::Result<impl IntoElement> {
    let viewport = Viewport::new(&gpu.device, &gpu.queue);
    let mesh = Geometry::cuboid([1.0, 1.0, 1.0])?.upload(&viewport)?;
    let scene = InstanceList::new(vec![mesh.instance()]);
    let camera = Camera::look_at([2.0, 1.5, 3.0], [0.0, 0.0, 0.0]);
    Ok(div().w_full().h(px(240.0)).paint(move |cx| {
        viewport.frame(camera).paint(cx, &scene)
    }))
}
```

Reuse the viewport, mesh, materials and instance data across frames. Rebuild device-owned resources when `observe_gpu_context` reports a replacement. Retain the subscription for the view's lifetime. Use `Camera::ray` with viewport-local coordinates and the same size used for projection.

| Output | Ownership and constraints |
| --- | --- |
| `Frame::paint` | Draw into the Solor element at one render pixel per logical pixel. |
| `Frame::render` | Choose an explicit device-pixel size and get a GPU image for a compatible target. |
| `Frame::draw` | Encode into the caller's matching render pass. The caller controls attachments, viewport, scissor, clearing and submission. |
| `GpuWindowExt::on_gpu_render` | Integrate a window-level stage. Keep the returned subscription and request another draw for continuous rendering. Use `capture_gpu_frame` when actual CPU pixels are needed. |
| `GpuTextureSurface::new` | Publish a display-ready premultiplied, filterable, single-sample 2D texture with `TEXTURE_BINDING` from the shared device. Submit producer work first and publish a new immutable surface for changed content. |

[Beacon window](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/beacon/main.rs) · [Beacon scene](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/beacon/scene.rs) · [Frame operations](https://github.com/cradiy/solor/blob/main/crates/solor-3d/src/gpu/frame.rs) · [GPU lifecycle](https://github.com/cradiy/solor/blob/main/crates/solor-render-gpu/src/hooks.rs) · [Texture contract](https://github.com/cradiy/solor/blob/main/crates/solor-render-gpu/src/texture.rs)

From the Solor checkout, check `cargo check -p solor-gallery --example archipelago` or `cargo check -p solor-gallery -F gpu --example beacon`. A compile check does not exercise a device, controller or presentation loop.
