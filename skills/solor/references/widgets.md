# Widgets and themes

## Separate unstyled widgets from peer theme crates

Use `solor-widgets` for ready-made UI controls, typed `WidgetTheme` contracts, and `WidgetThemeRuntime`. `solor-widgets` ships no built-in theme tables: without a `provide_widget_theme` ancestor, widgets render with a minimal zero-allocation `UnstyledTheme` fallback. Plug in a peer theme crate — `solor-neutral` (`NeutralTheme`) or `solor-material3` (`Material3Theme`) — or implement `WidgetTheme` directly for a custom design system.

All themes share one widget API. Switching themes or modes via `WidgetThemeRuntime` updates mounted widgets in place without rebuilding the component tree.

```rust
use solor::{SharedString, Styled, component, div, platform::WindowInsets, px};
use solor_material3::{Material3Theme, SchemeOptions};
use solor_widgets::{
    Button, Checkbox, Switch, ThemeMode, WidgetThemeRuntime, provide_widget_theme,
    provide_window_insets,
};

fn settings_root() -> impl solor::Render {
    component(|cx| {
        let options = SchemeOptions::default();
        let theme = WidgetThemeRuntime::new(cx, Material3Theme::new(options, ThemeMode::Light));
        let insets = cx.signal(WindowInsets::default());
        let notifications = cx.signal(true);
        let dark_mode = cx.signal(false);

        provide_widget_theme(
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
                            let mode = if dark {
                                ThemeMode::Dark
                            } else {
                                ThemeMode::Light
                            };
                            theme.set(cx, Material3Theme::new(options, mode))
                        },
                    ))
                    .child(Button::new(SharedString::from("Apply")).variant("primary")),
            ),
        )
    })
}
```

Use `theme.set(cx, next_theme)?` or `theme.set_rc(cx, Rc::new(next_theme))?` to switch between `NeutralTheme`, `Material3Theme`, `UnstyledTheme`, or a custom `WidgetTheme`, or to re-seed Material 3 from `WindowHandle::accent_color()`. Mirror `WindowHandle::prefers_reduced_motion()` into `theme.set_reduced_motion(cx, reduced)?` and inspect `theme.state_signal()` (`state.theme.palette()` and `state.theme.mode()`) when styling custom layout containers. [Design systems gallery](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/design.rs) · [Appearance & theme runtime](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/appearance/mod.rs)

## Progressive per-instance customization

Every widget supports four progressive customization layers without forking the widget:

1. **Zero-theme / `UnstyledTheme`**: mount any widget without `provide_widget_theme` and style it directly.
2. **Outer box styling (`solor::Styled`)**: call `.w(...)`, `.px(...)`, `.rounded(...)`, `.bg(...)`, `.border(...)`, `.shadow(...)`, etc. directly on widgets to override outer geometry and layout.
3. **Typed style hooks (`.style_with(...)` / `.style_with_cx(...)`)**: mutate the widget's resolved typed style struct (e.g. `ButtonStyle`, `InputStyle`, `SelectPopupStyle`, `TableStyle`) per state or reactively from signals in `ReadContext`.
4. **Element decorator (`.decorate(|el| ...)` / `.decorate(|el, state| ...)`)**: wrap or transform the rendered root `Div` with custom overlays, badges, shaders, or extra handlers.

Use `.variant(...)` and `.size(ControlSize::Sm | Md | Lg)` for semantic presets interpreted by the active `WidgetTheme`. [Widget exports](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/lib.rs)

## Two-way signal bindings and widget families

Interactive controls accept a `Signal<T>` and update it directly on user input. Attach `.on_change(...)` only when additional side effects are needed; pass a read-only `Property<T>` / fixed value when state must remain externally gated.

| Family | Key `solor-widgets` controls and options |
| --- | --- |
| Actions and inputs | `Button`, `ButtonGroup`, `SplitButton`, `TextInput`, `TextArea`, `NumberInput`, `SearchBar`, `TagsInput`, `Combobox`, `Select`, `ColorPicker`, `ColorPickerTrigger` |
| Selection and ranges | `Checkbox`, `Switch`, `RadioGroup`, `Slider` (supports `.wavy(bool)` and `.wavy_animated(...)`), `Segmented`, `Tabs` |
| Dates and schedules | `Calendar`, `DatePicker`, `YearCalendar` driven by retained `CalendarState` (single-date or `CalendarSelectionMode::Range`, `jiff` civil dates, `"default"` / `"plain"` / `"compact"` calendar variants) |
| Data and structure | `Table`, `TreeView`, `ReorderableList`, `Accordion`, `Disclosure`, `SplitPane`, `ZoomView`, `Avatar` |
| Text and reading | `TextView` (read-only selectable text, styled runs, clickable ranges, `TextSelectionHandle`), `SelectionArea` (cross-node selection scope) |
| Surfaces and feedback | `Card`, `ListItem`, `Progress` (`ProgressShape::Line`, `Ring`, `Wavy`, `WavyRing`, `.animated(...)`), `Badge`, `Tag`, `Alert`, `Skeleton`, `EmptyState`, `Divider`, `ScrollArea` |
| Navigation and bars | `AppBar`, `NavigationBar`, `NavigationRail`, `FloatingToolbar`, `Breadcrumb`, `Pagination`, `TabStrip`, `TitleBar` |
| Overlays | `Dialog`, `AlertDialog`, `BottomSheet`, `Drawer`, `DropdownMenu`, `ContextMenu`, `Popover`, `CommandPalette`, `ToastHost`, `Tooltip` |

## Material 3 Expressive (`solor-material3`)

- **Dynamic HCT schemes**: Configure `SchemeOptions { seed, variant, contrast, spec }` with `SchemeVariant` (`TonalSpot`, `Expressive`, `Vibrant`, `Neutral`, `Monochrome`, `Fidelity`, `Content`, `Rainbow`, `FruitSalad`) and `ColorSpec` (`Spec2021`, `Spec2025`). Build a theme with `Material3Theme::new(options, ThemeMode::Light | Dark)` or query flat `M3ColorRoles` directly via `resolve_color_roles(&options, dark)`.
- **Foundation tokens**: `ShapeScale`, `Elevation` (`level.dp()`, `level.box_shadows(shadow_color)`), `TypeRole`, `MotionScheme` (`Standard` / `Expressive`), `SpringToken`, `DurationToken`, and `EasingToken`.
- **Typed extensions**: Import `M3ButtonExt` (`.m3_filled()`, `.m3_tonal()`, `.m3_elevated()`, `.m3_outlined()`, `.m3_text()`, `.m3_fab()`, `.m3_icon()`), `M3CardExt` (`.m3_elevated()`, `.m3_filled()`, `.m3_outlined()`), `M3InputExt` (`.m3_filled()`, `.m3_outlined()` on `TextInput`, `TextArea`, `Combobox`, and `Select`), and `M3TagExt` (`.m3_assist()`, `.m3_filter()`, `.m3_input()`, `.m3_suggestion()`, `.m3_elevated()`).
- **Exclusive widgets**: `LoadingIndicator` (morphing polygon indicator, `.animated(...)`) and `FabMenu` / `FabMenuItem` (expandable floating action menu). Both read the ambient `WidgetThemeRuntime` palette and adapt cleanly when switching between `Material3Theme` and `NeutralTheme`.

[Material 3 entry point](https://github.com/cradiy/solor/blob/main/crates/solor-material3/src/lib.rs) · [Material 3 tests](https://github.com/cradiy/solor/blob/main/crates/solor-material3/tests/material3.rs)

## Mobile safe areas, sheets and drawers

Provide a live `Signal<WindowInsets>` from `WindowHandle::insets()` / `observe_insets()` near the root with `provide_window_insets`:

- `Dialog`, `AlertDialog`, `BottomSheet`, `Drawer`, and `ToastHost` automatically consume ambient `WindowInsets` (or an explicit `.insets(...)` override) to clear status bars, navigation bars, display cutouts and software keyboards (IME).
- `AppBar` and `NavigationBar` accept opt-in `.safe_area(true)` (default `false` so embedded previews stay compact) to pad edge-to-edge top/bottom chrome automatically.
- `BottomSheet` supports `.expandable(true)` for half-height to full-screen snap states, coordinated touch drag and inner scroll handoff, and velocity/distance swipe-to-dismiss.
- `Drawer` supports `.dismiss_on_swipe(bool)` (default `true`) on all four edges (`DrawerSide::Left | Right | Top | Bottom`), vertical scroll handoff and edge-to-edge docked inset padding.
- Open overlays dismiss in LIFO order on `Escape` and on the Android Back button/gesture before the Activity exits.

[Overlay and inset tests](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/tests/bottom_sheet.rs) · [Drawer tests](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/tests/drawer.rs)
