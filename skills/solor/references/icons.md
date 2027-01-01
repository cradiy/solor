# UI icons

Use `solor_icons::icon` for standalone icons. Built-in glyphs such as `Search`, `Check` and `SidebarLeft` need no collection feature. `solor-widgets` re-exports `icon` and `BuiltinIcon`. For launcher icons and favicons, use [package metadata](cli-metadata.md).

```rust
use solor::{Styled, div, px, rgb};
use solor_icons::{BuiltinIcon, icon, lucide};

let tools = div().flex_row().text_color(rgb(0x9499a6))
    .child(icon(BuiltinIcon::SidebarLeft).size(px(20.)))
    .child(icon(lucide::SEARCH).size(px(20.)).cell_glyph("/"));
```

Icons default to one rem and inherit the foreground. Both `.size(...)` and `.text_color(...)` accept signals. On a terminal grid, built-ins have default symbols and `.cell_glyph(...)` selects a text replacement for either kind of icon. Use `icon(artwork).preserve_colors()` for a multicolor SVG.

## Select a collection

Check that the application's [pinned Solor revision](capabilities.md#choose-the-dependency-source) contains `crates/solor-icons` and the requested features. Keep all Solor crates on the same source and revision. On an older revision, use the existing widget glyphs or local SVGs until the app can upgrade.

This example uses Lucide. Replace every `<SOLOR_REV>` with the same full commit. Omit `solor-widgets` if you only need standalone icons.

```toml
[dependencies]
solor = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
solor-icons = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>", features = ["lucide"] }
solor-widgets = { git = "https://github.com/cradiy/solor.git", rev = "<SOLOR_REV>" }
```

| Feature on `solor-icons` | Example paths under `solor_icons::` |
| --- | --- |
| `lucide` | `lucide::SEARCH`, `lucide::ARROW_LEFT` |
| `tabler` | `tabler::FOLDER` defaults to outline. Use `tabler::filled::FOLDER` for the solid variant. |
| `fluent` | `fluent::regular::SETTINGS` picks the closest optical size to 24 px. Use `fluent::regular::SETTINGS_16` for a specific drawing or `fluent::color::HOME` for artwork with color. |
| `material-symbols` | `material_symbols::rounded::HOME` and `material_symbols::rounded::filled::HOME`. The other styles are `outlined` and `sharp`. |

Enable only the families you use. The default feature set includes no collections. The Rust build script generates independent `EmbeddedSvg` constants from compressed catalogs, so the application can link individual drawings without unpacking a catalog at runtime. Each family exposes its notice as `LICENSE`.

Names use uppercase snake case with a leading underscore for a digit, as in `tabler::_2FA`. To verify a name or variant, run `cargo check --message-format=json` with the app's target and features. Find the `solor-icons` build script's `build-script-executed` record and inspect the generated family file in `out_dir`, such as `fluent.rs`.

## Use icons in widgets

Pass the source directly to widget slots, for example `Button::new("Sidebar").icon(BuiltinIcon::SidebarLeft)` or `Button::new("Find").icon(lucide::SEARCH)`. To switch SVG families in one place, declare aliases in the application and use them throughout the UI. This example shares a search icon between a button and a search field.

```rust
use solor::{Signal, text::TextInputState};
use solor_icons::lucide;
use solor_widgets::{Button, IconSource, SearchBar, WidgetIcons};

solor_icons::icon_set! {
    pub mod icons {
        FIND = lucide::SEARCH,
        CLEAR = lucide::X,
    }
}

pub fn find_button() -> Button {
    Button::new("Find").icon(icons::FIND)
}

pub fn search_bar(query: Signal<TextInputState>) -> SearchBar {
    let slots = WidgetIcons::default()
        .search(IconSource::svg(icons::FIND).cell_glyph("/"))
        .clear(IconSource::svg(icons::CLEAR).cell_glyph("×"));
    SearchBar::new(query).icons(slots)
}
```

- Use `provide_icons(slots, child)` to share overrides across a subtree. A nearer provider or a widget's `.icons(...)` overrides only the slots it sets. Explicit button artwork comes from `.icon(...)`.
- Monochrome SVGs follow the foreground color. Preserve a color drawing with `solor::svg(fluent::color::HOME).preserve_colors()` or `.icon(IconSource::color_svg(fluent::color::HOME))`.
- For an icon-only button, supply `.accessible_label("Find")`. Use `.cell_glyph(...)` on the `IconSource` for a [terminal grid](tui.md).
- For an application file, add `LOGO = solor_icons::svg!("../assets/logo.svg"),` inside the set. The literal is relative to the Rust source file. Local-only sets need no collection features. Use `solor::svg(icons::LOGO).preserve_colors()` to draw it.

## Resolve runtime names

Direct handles work without registration. When configuration or a signal selects a name, register the set on the same `Ui` that mounts the view. Registration retains **every entry in that set**. Keep it limited to the names the application needs at runtime.

```rust
let ui = solor::Ui::new().with_assets(icons::ASSETS);
let find = solor::svg("icons/find");
```

The key is `module/ALIAS` with ASCII case-insensitive matching. Here `icons::FIND.name()` returns `"icons/FIND"`. To keep original names such as `"lucide/search"`, register `solor_icons::IconSet::new(&[&lucide::SEARCH, &lucide::X])` instead. Enabling a feature alone registers no names.

Pass a `Signal<SharedString>` of registered names to `solor::svg` to change the drawing while mounted. For an optional name from a configuration file, resolve `icons::ASSETS.get(name).unwrap_or(icons::FIND)` before drawing. Direct handles and aliases backed by the same static bytes share a live parsed SVG in the same asset registry.

An SVG string is a resource name, even when it ends in `.svg`. For a runtime file, pass a `PathBuf`. To keep an existing asset pack, register `ui.with_assets((icons::ASSETS, app_pack))` once. Sources are searched left to right until a match or error. Return `Ok(None)` to let another source handle the name.

[Built-in glyphs](https://github.com/cradiy/solor/blob/main/crates/solor-icons/src/builtin.rs) · [Collections and macros](https://github.com/cradiy/solor/blob/main/crates/solor-icons/src/lib.rs) · [Widget overrides](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/icon.rs) · [Asset lookup](https://github.com/cradiy/solor/blob/main/crates/solor/src/assets.rs) · [Direct and named SVG example](https://github.com/cradiy/solor/blob/main/crates/solor-icons/tests/icon_set.rs)
