# Widgets and design systems

## Separate generic widgets from design packs

Use `solor-widgets` for ready-made UI controls and theme runtime primitives. `solor-widgets` stays design-system-agnostic and ships a Neutral default (`DesignPack::neutral()`). Add `solor-material3` when an application wants the Material 3 Expressive design pack (`DesignPack::material3(SchemeOptions)`), dynamic HCT color roles, typed Material 3 variant helpers, or Material-exclusive widgets.

Both packs share one widget API. Switching packs or modes updates mounted widgets in place without rebuilding the component tree.

```rust
use solor::{SharedString, Styled, component, div, platform::WindowInsets, px};
use solor_material3::{Material3DesignPackExt, SchemeOptions};
use solor_widgets::{
    Button, Checkbox, DesignPack, Switch, ThemeRuntime, provide_theme, provide_window_insets,
};

fn settings_root() -> impl solor::Render {
    component(|cx| {
        let pack = DesignPack::material3(SchemeOptions::default());
        let theme = ThemeRuntime::from_design(cx, pack, "light").expect("material3 theme");
        let insets = cx.signal(WindowInsets::default());
        let notifications = cx.signal(true);
        let dark_mode = cx.signal(false);

        provide_theme(
            theme,
            provide_window_insets(
                insets,
                div()
                    .flex_col()
                    .p(px(16.0))
                    .gap(px(12.0))
                    .child(Checkbox::new(notifications).label("Notifications"))
                    .child(Switch::new(dark_mode).label("Dark mode").on_change(
                        move |dark, cx| {
                            theme.set_mode(cx, if dark { "dark" } else { "light" })?;
                            Ok(())
                        },
                    ))
                    .child(Button::new(SharedString::from("Apply")).variant("primary")),
            ),
        )
    })
}
```

Use `theme.apply_design(cx, next_pack)?` to switch between `DesignPack::neutral()` and `DesignPack::material3(...)` or to re-seed Material 3 from `WindowHandle::accent_color()`. Mirror `WindowHandle::color_scheme()` and `WindowHandle::prefers_reduced_motion()` into `theme.set_mode(...)` and `theme.set_reduced_motion(...)`. [Design systems gallery](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/design.rs) · [Theme runtime](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/theme/runtime.rs)

## Two-way signal bindings and widget families

Interactive controls accept a `Signal<T>` and update it directly on user input. Attach `.on_change(...)` only when additional side effects are needed; pass a read-only `Property<T>` / fixed value when state must remain externally gated.

| Family | Key `solor-widgets` controls and options |
| --- | --- |
| Actions and inputs | `Button`, `ButtonGroup`, `SplitButton`, `TextInput`, `TextArea`, `NumberInput`, `SearchBar`, `TagsInput`, `Combobox`, `Select`, `ColorPicker` |
| Selection and ranges | `Checkbox`, `Switch`, `RadioGroup`, `Slider` (supports `.wavy(bool)` and `.wavy_animated(...)`), `Segmented`, `Tabs` |
| Dates and schedules | `Calendar`, `DatePicker`, `YearCalendar` driven by retained `CalendarState` (single-date or `CalendarSelectionMode::Range`, `jiff` civil dates, `"default"` / `"plain"` / `"compact"` calendar variants) |
| Surfaces and feedback | `Card`, `ListItem`, `Progress` (`ProgressShape::Line`, `Ring`, `Wavy`, `WavyRing`, `.animated(...)`), `Badge`, `Tag`, `Alert`, `Skeleton`, `EmptyState`, `Divider`, `ScrollArea` |
| Navigation and bars | `AppBar`, `NavigationBar`, `NavigationRail`, `FloatingToolbar`, `Breadcrumb`, `Pagination`, `TabStrip`, `TitleBar` |
| Overlays | `Dialog`, `AlertDialog`, `BottomSheet`, `Drawer`, `DropdownMenu`, `ContextMenu`, `Popover`, `CommandPalette`, `ToastHost`, `Tooltip` |

Use `WidgetStyled::part(...)`, `.variant(...)`, `.size(ControlSize::Sm | Md | Lg)`, `ThemeScope` (`provide_scope`) and `.dynamic_style(Signal<StylePatch>)` to customize recipes without forking widgets. [Widget exports](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/lib.rs)

## Material 3 Expressive (`solor-material3`)

- **Dynamic HCT schemes**: Configure `SchemeOptions { seed, variant, contrast, spec }` with `SchemeVariant` (`TonalSpot`, `Expressive`, `Vibrant`, `Neutral`, `Monochrome`, `Fidelity`, `Content`, `Rainbow`, `FruitSalad`) and `ColorSpec` (`Spec2021`, `Spec2025`). Material color roles are exposed under the `m3_` token prefix (`m3_primary`, `m3_surface_container_high`, `m3_on_surface_variant`, etc.) and mapped to Neutral semantic aliases so shared widgets adapt automatically.
- **Foundation tokens**: `ShapeScale`, `Elevation`, `TypeRole`, `MotionScheme` (`Standard` / `Expressive`), `SpringToken`, `DurationToken`, and `EasingToken`.
- **Typed extensions**: Import `M3ButtonExt` (`.m3_filled()`, `.m3_tonal()`, `.m3_elevated()`, `.m3_outlined()`, `.m3_text()`, `.m3_fab()`, `.m3_icon()`), `M3CardExt` (`.m3_elevated()`, `.m3_filled()`, `.m3_outlined()`), `M3InputExt` (`.m3_filled()`, `.m3_outlined()` on `TextInput`, `TextArea`, `Combobox`, and `Select`), and `M3TagExt` (`.m3_assist()`, `.m3_filter()`, `.m3_input()`, `.m3_suggestion()`, `.m3_elevated()`).
- **Exclusive widgets**: `LoadingIndicator` (morphing polygon indicator, `.animated(...)`) and `FabMenu` / `FabMenuItem` (expandable floating action menu). Both degrade cleanly to Neutral semantic tokens if the runtime switches back to `DesignPack::neutral()`.

[Material 3 entry point](https://github.com/cradiy/solor/blob/main/crates/solor-material3/src/lib.rs) · [Material 3 tests](https://github.com/cradiy/solor/blob/main/crates/solor-material3/tests/material3.rs)

## Mobile safe areas, sheets and drawers

Provide a live `Signal<WindowInsets>` from `WindowHandle::insets()` / `observe_insets()` near the root with `provide_window_insets`:

- `Dialog`, `AlertDialog`, `BottomSheet`, `Drawer`, and `ToastHost` automatically consume ambient `WindowInsets` (or an explicit `.insets(...)` override) to clear status bars, navigation bars, display cutouts and software keyboards (IME).
- `AppBar` and `NavigationBar` accept opt-in `.safe_area(true)` (default `false` so embedded previews stay compact) to pad edge-to-edge top/bottom chrome automatically.
- `BottomSheet` supports `.expandable(true)` for half-height to full-screen snap states, coordinated touch drag and inner scroll handoff, and velocity/distance swipe-to-dismiss.
- `Drawer` supports `.dismiss_on_swipe(bool)` (default `true`) on all four edges (`DrawerSide::Left | Right | Top | Bottom`), vertical scroll handoff and edge-to-edge docked inset padding.
- Open overlays dismiss in LIFO order on `Escape` and on the Android Back button/gesture before the Activity exits.

[Overlay and inset tests](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/tests/bottom_sheet.rs) · [Drawer tests](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/tests/drawer.rs)
