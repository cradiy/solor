# Terminal applications

## Choose a host and an output path

For a terminal-only package, depend on `anyhow`, `solor` and `solor-tui`. Use `solor_tui::{Tui, GraphicsProtocol}`. Add `solor-widgets` for shared controls. For a desktop app with both entry points, use `solor-platform/tui`. The platform crate re-exports `Tui`, `run_tui`, `GraphicsProtocol` and the rest under `solor_platform::tui` on Linux, macOS and Windows. Gate these imports when also building for Web or Android.

The following desktop example selects the host at runtime. Replace every `<SOLOR_REV>` with [the same resolved commit](capabilities.md#choose-the-dependency-source). `usage-rs` handles the example's command-line switch.

```toml
[dependencies]
anyhow = "1"
usage-rs = "8"
solor = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
solor-platform = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["tui"] }
solor-widgets = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
```

```rust
use solor::{Render, SharedString, Styled, Ui, component, div, text, text::TextInputState};
use solor_platform::{Tui, WindowOptions, run_window};
use solor_widgets::{Button, TextInput};

fn notes() -> impl Render {
    component(|cx| {
        let draft = cx.signal(TextInputState::new(""));
        let saved = cx.signal(SharedString::from("No saved note"));
        let save = move |cx: &mut solor::Context<'_>| -> anyhow::Result<()> {
            let value = cx.read(draft)?.text().trim().to_owned();
            cx.set(saved, value.into())
        };
        div()
            .flex_col()
            .items_stretch()
            .child(TextInput::new(draft).auto_focus(true).on_submit(move |_, cx| save(cx)))
            .child(Button::new("Save").on_press(save))
            .child(text(saved))
    })
}

#[derive(usage_rs::Cli)]
#[usage(bin = "notes", unknown_flags = "error")]
struct Options {
    /// Use the current terminal.
    #[usage(long)]
    tui: bool,
}

fn main() -> anyhow::Result<()> {
    if Options::parse().tui {
        Tui::default().run(Ui::new(), notes())
    } else {
        run_window(WindowOptions::new("Notes"), Ui::new(), notes())
    }
}
```

Use `cargo run` for the window or `cargo run -- --tui` in an interactive terminal. To share logic across simultaneous hosts, give each `Ui` its own signals and exchange application data or messages. A signal belongs to one `Ui`.

| Desired output | How to select it | What to design for |
| --- | --- | --- |
| Native character grid | `.graphics(GraphicsProtocol::None)` | Terminal glyphs, text styles, cell backgrounds and borders. Provide a textual alternative for meaningful artwork. |
| Native UI with Kitty images | `.graphics(GraphicsProtocol::Kitty)` | Text and controls remain cells. The host places supported image draws through Kitty. |
| Pixel-rendered view | `.graphics(GraphicsProtocol::Kitty).canvas_mode()` | The CPU renderer rasterizes the view. Use for pixel layout, vector art and effects supported by that renderer. The terminal must display Kitty images. |

Let the application choose graphics support. `Tui::default()` uses an environment heuristic. `.detect_graphics(|| ...)` replaces it once at mount. `.canvas_mode()` alone keeps the grid when the selected protocol is `None`. Multiplexer passthrough and protocol selection are independent. For direct control of an application-owned output stream see [Kitty commands](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/kitty/command.rs).

From a Solor checkout, compare the [same view](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/field_notes.rs) on Linux, macOS or Windows. Omit everything after `--example field_notes` to open the window.

```sh
cargo run -p solor-gallery -F tui --example field_notes -- --tui --graphics none
cargo run -p solor-gallery -F tui --example field_notes -- --tui --graphics kitty
cargo run -p solor-gallery -F tui --example field_notes -- --tui --graphics kitty --canvas
```

## Keep one view usable in both hosts

- Use flexible widths and bounded scroll areas. `cx.text_cell_size()` returns `Some(size)` for a character grid. Use that size when a row must fit one line. In terminal-only code, `cols(n)` and `rows(n)` express layout dimensions. Use `.min_w(px(0.0))` on a shrinking editor next to fixed actions.
- Prefer `TextInput` with `Signal<TextInputState>` for editing. Share the command between `.on_submit` and `Button::on_press`.
- Built-in widget icons already select grid glyphs. For a custom [embedded icon](icons.md#use-icons-in-widgets), use `IconSource::svg(solor_icons::lucide::DOWNLOAD).cell_glyph("↓")` with the `lucide` feature. Give icon-only buttons an accessible label. A custom vector path or chart needs a grid representation or canvas output.
- Keep important state legible in monochrome. Use a mark or short label alongside color. For a custom terminal editor use `cell_canvas`, `CellStyle` and `pointer_cell`. A paint read inside the callback tracks the signal. The canvas only contributes to cell output.
- Share one `CellMetrics` configuration with `.cell_metrics(metrics)` and the editor. Convert UTF-8 bytes with `column_at` and screen columns with `byte_at`. Use `clip_mapped` plus `map_range` for selections across tabs and wide glyphs. Cache `metrics.index(line)` across repeated queries on an unchanged long line. Keep `CellViewport` in editor state, call `reveal_span` for the caret, and use `to_screen` or `to_document` to map positions.

[Cell coordinates](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/cells.rs) · [Canvas](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/cell_canvas.rs) · [Rendering and input examples](https://github.com/cradiy/solor/blob/main/crates/solor-tui/tests/presentation.rs)

## Configure the managed loop

`Tui::run` owns raw mode, screen setup, event polling and restoration. Use `run_with` for a `WindowHandle`. Both require interactive stdin and stdout.

- Ctrl+C copies a selection or quits when empty. Use `.without_quit_key()` for modal input or `.quit_key(code, modifiers)` to choose another shortcut. `.on_input(...)` can consume a key, pointer event or paste before ordinary dispatch. Paste arrives as a text commit.
- Choose `KeyboardMode::Enhanced` for Escape disambiguation on supporting terminals. `ReportEvents` also requests press, repeat and release. Use it when the terminal delivers releases. `EscapePrefix` treats Alt plus printable input as Escape followed by that character, sacrificing the matching Alt shortcuts. Keep `Standard` when Alt combinations matter on legacy hosts.
- Configure `mouse_capture`, `bracketed_paste` and `focus_reporting` at startup. Import `TuiWindowExt` to release mouse capture at runtime with `window.set_mouse_capture(false)?` or to hand the terminal to a synchronous child via `window.suspend_tui(...)`.
- Use `.inline(n)` for a live region below shell history. Call `inline_output(capacity)?` on the mutable builder before `run` and send lines with `try_send`, handling a full queue. `.cursor_reports(false)` selects bottom placement without a cursor query.

[Session API](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/lib.rs) · [Keyboard policies](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/input.rs)

## Host an existing event loop

Use `Tui::mount` or `mount_with` for a caller-owned loop. The caller manages the terminal modes, screen buffer, input polling, quit shortcuts and cleanup.

1. Draw once before pointer input. Use `draw_sized` with the actual `WindowSize` for pixels, `draw` for a column/row grid, or `draw_in` for a fixed `TerminalArea`. Use `view.events(batch)?` for queued terminal input. `view.window_event(...)` delivers a Solor event directly and bypasses `on_input`.
2. Supply the loop's waker to `poll_tasks`. Wait for input, wakeups or the earliest of `next_redraw()` and `next_animation_frame()`. At a due animation tick deliver `WindowEvent::FrameReady` with elapsed time since one fixed origin. Present when due. Stop when `is_open()` becomes false.
3. For a modal editor use `view.set_cursor(out, Cursor::at(x, y).block())?`, `.bar()` or `.underline()` with zero-based coordinates. `Cursor::default()` restores automatic caret tracking. `invalidate()` requests a full restore after external output. Call `finish(out)` before restoring the caller's terminal modes.
4. For a custom backend, use `draw_cells` instead of ANSI output. Consume the borrowed `CellFrame::changes()` spans before borrowing the view again. Wide glyphs have continuation cells. Handle `caret` and pending clipboard writes in the host. On failed presentation call `invalidate()`. Cell frames omit Kitty images.

## Clipboard ownership

The terminal defaults to OSC 52 writes and cached reads. For a local desktop clipboard enable `solor-platform/system-clipboard` and call `solor_platform::attach_system_clipboard(&mut ui)` before mounting. On Wayland this needs a display and compositor data-control support and can provide both regular and primary selections. On macOS it supplies the regular clipboard. For a remote terminal or an application-specific provider, choose the source explicitly. Inject independent `PlatformClipboard` implementations with `Ui::set_clipboard` and `Ui::set_primary_selection`. The host fills only missing providers.

[System clipboard setup](https://github.com/cradiy/solor/blob/main/crates/solor-platform/src/lib.rs)

[Custom host examples](https://github.com/cradiy/solor/blob/main/crates/solor-tui/tests/host.rs) · [Cell frames](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/frame.rs) · [Clipboard bridge](https://github.com/cradiy/solor/blob/main/crates/solor-tui/src/clipboard.rs)
