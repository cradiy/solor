---
name: solor
description: Build, debug, or package Rust apps using Solor. Use for shared GUI and TUI views, signals and virtual lists, navigation and gestures, Android and iOS/iPadOS input, state restoration and native views, widgets, SVG icons, notifications, system tray, Wayland surfaces and extensions, media, charts, game views, 3D rendering, or the Solor CLI.
---

# Build applications with Solor

Start in the **application** workspace. Inspect its Cargo targets, Solor source, revision and features. Read the matching crate at that revision when a signature or platform matters. The reference links point to upstream main for navigation. For a new Git dependency, [resolve and pin one full commit](references/capabilities.md#choose-the-dependency-source) across the Solor crates.

## Pick the host first

| Application | Entry point and dependencies |
| --- | --- |
| Desktop window, Android app, iOS/iPadOS app or Web canvas | `solor` + `solor-platform`. Use `#[solor_platform::main]` and `run_window`. Choose `run_window_with` for a window handle. |
| Terminal only | `solor` + `solor-tui`. Start with `run_tui` or configure `Tui`. |
| Same view in a desktop window and terminal | Enable `tui` on `solor-platform`. Build one `Render` root and choose the host at startup. Keep editor state, commands and data in the shared view. |
| Existing terminal loop or custom cell backend | Use `Tui::mount`, forward events and drive redraws. See [terminal ownership](references/tui.md#host-an-existing-event-loop). |
| Headless state and layout checks | Use `Ui::mount`, deliver input, then `ui.flush()?`. Add layout and frame recording only when testing geometry or drawing. |

## Build a retained view

This desktop example needs `anyhow`, `solor` and `solor-platform`. The same `settings()` can be passed to `solor_tui::run_tui(Ui::new(), settings())` in a terminal binary.

```rust
use solor::{Render, Styled, Ui, component, div, px, text};
use solor_platform::{WindowOptions, run_window};

fn settings() -> impl Render {
    component(|cx| {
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
    })
}

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    run_window(WindowOptions::new("Settings"), Ui::new(), settings())
}
```

A component factory runs once per attachment. A read during construction gives a snapshot. Pass a signal to the consuming property, bind a derived value, or read it inside paint for live updates. `.when(...)` chooses at construction, while `.child_when(...)` mounts and removes a child on changes. Own drafts and requests above any subtree that can disappear.

| What changes? | Choose |
| --- | --- |
| Fixed content or a construction option | Plain value |
| One field or a coherent snapshot | `Signal<T>`. Use `set` for replacement, `update` for small edits, `update_in_place` for large or non-cloneable state. |
| A projection or combination of other signals | `signal.map(...)` for a property, `signal.derived(cx, ...)?` for a shared projection, `cx.derived(...)?` for several inputs. Reserve `subscribe` for side effects. |
| Independent row edits and changes to order | `SignalVec<T>`. Retain the row handle across moves. Use a count or stable keys for a virtual list whose data already lives elsewhere. |

## Follow the task

Read only the relevant references. Use the application's target and feature flags for verification.

| Task | Guide |
| --- | --- |
| Choose crates, Git revision, features, codecs or renderer | [Dependency and capability map](references/capabilities.md) |
| Bind model state, observe changes, handle async work and cancellation | [Signal ownership and updates](references/state.md) |
| Preserve row identity, edit, reorder, page or scroll a list | [Lists and SignalVec](references/lists.md) |
| Open a detail page, preserve the previous view or handle predictive Back | [Page navigation and gestures](references/navigation.md) |
| Coordinate nested scrollers or pass a fling to another viewport | [Scroll handoff](references/lists.md#route-scroll-remainders) |
| Focus an Android editor, avoid keyboard overlap or follow system font and animation settings | [Android input and preferences](references/android.md) |
| Restore state after Android recreates an Activity or embed a native control | [Saved state](references/android.md#restore-activity-state) · [Native Views](references/android.md#embed-an-android-view) |
| Build, sign, or run an iOS/iPadOS app, handle gestures, media, VoiceOver, scene state, or embed a `UIView` | [iOS and iPadOS guide](references/ios.md) |
| Diagnose Android list stutter, idle redraws or missing glyphs | [Android scrolling and fonts](references/platforms.md#check-android-scrolling-and-fonts) |
| Build a custom component, bind actions, edit text or schedule paint | [Components and input](references/components.md) |
| Use controls, charts, themes, responsive layouts and overlays | [Widgets and themes](references/widgets.md) |
| Embed UI icons from Lucide, Tabler, Fluent UI, Material Symbols or local SVGs | [`solor-icons` and widget overrides](references/icons.md) |
| Share GUI and TUI code, choose Kitty output, handle terminal keys, cursor or cell coordinates | [Terminal applications](references/tui.md) |
| Integrate simulation, gamepads, 3D scenes or custom GPU passes | [Games and 3D](references/games.md) |
| Send system notifications, handle Android replies or keep a desktop tray item alive | [Notifications and tray](references/system-services.md) |
| Blur the desktop behind a panel, use Afar glass or attach an application Wayland protocol | [Wayland surfaces](references/wayland.md) |
| Animate a theme or custom subtree change and prewarm a GPU effect | [Snapshot transitions](references/components.md#animate-a-subtree-change) |
| Enter, exit or observe fullscreen at runtime | [Fullscreen windows and browser gestures](references/platforms.md#switch-fullscreen-at-runtime) |
| Diagnose low window FPS compared with headless rendering | [Frame pacing and presentation](references/platforms.md#diagnose-window-frame-rates) |
| Pick, share or save files, load images, play audio or video | [Application recipes](references/recipes.md) |
| Launch, diagnose or package a target with `solor`, open windows or integrate system services | [CLI and platform integration](references/platforms.md) |
| Configure `[package.metadata.solor*]` properties (app ID, Web/Android icons, permissions, deep links, Gradle) or check `solor` CLI flags | [CLI and Cargo metadata reference](references/cli-metadata.md) |
| Investigate focus, layout, stale state or unexpected redraws | [Inspector and verification](references/components.md#choose-the-verification-boundary) |

In an external project use the installed `solor` CLI. In the Solor checkout use `cargo solor`. Specify the platform, package, `--bin` or `--example` and required `-F` features. Check browser, device, IME, terminal and GPU behavior on the intended host when those are part of the task.
