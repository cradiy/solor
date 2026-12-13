---
name: solor
description: Build and debug Rust applications with Solor. Use for components, signals, virtual lists, rendering and media, or to run, diagnose and package a Solor app with its CLI.
---

# Build a Solor UI

Inspect the application's existing Solor dependencies before choosing features or APIs. Use the resolved source or local checkout to verify signatures and availability. Follow the [dependency setup](references/capabilities.md#choose-the-dependency-source) for a new application.

| Task | Read |
| --- | --- |
| Choose crates, features, codecs, assets or renderers | [Crates and features](references/capabilities.md) |
| Run, diagnose or package a Cargo target | [Solor CLI commands](references/platforms.md#run-and-package-a-cargo-target) |
| Open windows or use platform capabilities | [Platform integration](references/platforms.md) |
| Build a reusable control, add keyboard or text input, or draw custom content | [Components and interaction](references/components.md) |
| Use ready-made widgets, peer themes (`solor-neutral`, `solor-material3`, `solor-liquid-glass`), or mobile overlays | [Widgets and themes](references/widgets.md) |
| Bind state, subscribe to changes, or publish results from background work | [Signal ownership and updates](references/state.md) |
| Edit, reorder or page a virtual list | [List identity and paging](references/lists.md) |
| Open, edit or export files, load images, or play media | [Application recipes](references/recipes.md) |

## Use the Solor CLI

Use `cargo solor` from the Solor checkout and the installed `solor` command from an application workspace. Inspect `run --help` on the available command when checking flags.

- To launch an app, select `solor run desktop`, `solor run web` or `solor run android --log` for the requested target. In automation, specify the platform and disambiguate Cargo targets with `-p`, `--bin` or `--example`.
- To diagnose missing tools, use `solor doctor web` or `solor doctor android`. For a missing or mismatched wasm-bindgen CLI, report the installation command printed by the doctor.
- To produce distributable files, use `solor build web --out-dir dist` or `solor build android`. See the [CLI reference](references/platforms.md#run-and-package-a-cargo-target) for installation, target selection and platform flags.

## Compose the UI

Use `solor` for UI declarations and state and `solor-platform` for app startup. A window takes a `Render` root. Use `component(|cx| ...)` for a closure or implement `Render` for a named component. Helpers that build children can return `impl IntoElement`. Import `Styled` for layout and style setters and give dimensions units such as `px(12.0)`. Use `solor::Instant` rather than `std::time::Instant` for monotonic timestamps so timing logic works on Web (`wasm32-unknown-unknown`) as well as desktop and Android.

```rust
use solor::{Styled, Ui, component, div, px, text};
use solor_platform::{WindowOptions, run_window};

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    let settings = component(|cx| {
        let open = cx.signal(false);
        div()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .child(text("Audio settings"))
                    .on_click(move |cx| cx.update(open, |value| *value = !*value)),
            )
            .child_when(open, || text("Output follows the system device."))
    });
    run_window(WindowOptions::new("Settings"), Ui::new(), settings)
}
```

A component factory runs once per attachment. In this example, the click changes the mounted component's signal. `child_when` attaches or removes the details at the next flush. Use `.when(...)` for a condition already known when building a declaration. Keep state that must outlive a conditional child in its parent. Pass signal handles to live consumers such as a bound label, style property or paint closure. Call `cx.set(signal, next)?` directly without a manual `if *cx.read(signal)? != next` guard — `set` already checks `PartialEq` and skips queuing subscribers when the value is unchanged (only pre-check with `cx.read` when gating side effects, calling `update_in_place`, or avoiding an expensive value construction).

To verify a control, mount it and dispatch the relevant input before calling `ui.flush()`. Check the affected state or children. Layout and frame recording verify geometry and drawing. Verify system input, presentation and platform services on the target host. [Composition tests](https://github.com/cradiy/solor/blob/main/crates/solor/tests/composition.rs)
