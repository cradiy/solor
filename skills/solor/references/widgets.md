# Widgets and themes

## Separate unstyled widgets from peer theme crates

Use `solor-widgets` for ready-made UI controls, typed `WidgetTheme` contracts, and `WidgetThemeRuntime`. Widgets fall back to `UnstyledTheme` when there is no `provide_widget_theme` ancestor. Plug in a peer theme crate — `solor-neutral` (`NeutralTheme`), `solor-material3` (`Material3Theme`), or `solor-liquid-glass` (`LiquidGlassTheme`) — or implement `WidgetTheme` directly for a custom design system.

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

Use `theme.set(cx, next_theme)?` or `theme.set_rc(cx, Rc::new(next_theme))?` to switch between `NeutralTheme`, `Material3Theme`, `LiquidGlassTheme`, `UnstyledTheme`, or a custom `WidgetTheme`, to re-tint `LiquidGlassTheme::with_accent(...)`, or to re-seed Material 3 from `WindowHandle::accent_color()`. Mirror `WindowHandle::prefers_reduced_motion()` into `theme.set_reduced_motion(cx, reduced)?` and inspect `theme.state_signal()` (`state.theme.palette()` and `state.theme.mode()`) when styling custom layout containers. [Design systems gallery](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/src/design.rs) · [Appearance & theme runtime](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/appearance/mod.rs)

## Progressive per-instance customization

Choose the smallest customization supported by the concrete widget. Check its builder for available hooks and callback signatures.

1. **Zero-theme / `UnstyledTheme`**: mount any widget without `provide_widget_theme` and style it directly.
2. **Outer box styling (`solor::Styled`)**: call `.w(...)`, `.px(...)`, `.rounded(...)`, `.bg(...)`, `.border(...)`, `.shadow(...)`, etc. directly on widgets to override outer geometry and layout.
3. **Typed style hooks (`.style_with(...)` / `.style_with_cx(...)`)**: mutate the widget's resolved typed style struct (e.g. `ButtonStyle`, `InputStyle`, `SelectPopupStyle`, `TableStyle`) per state or reactively from signals in `ReadContext`.
4. **Element decorator (`.decorate(|el| ...)` / `.decorate(|el, state| ...)`)**: wrap or transform the rendered root `Div` with custom overlays, badges, shaders, or extra handlers.

Use `.variant(...)` and `.size(ControlSize::Sm | Md | Lg)` for semantic presets interpreted by the active `WidgetTheme`. [Widget exports](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/lib.rs)

For a button, pass an icon directly to `.icon(...)`. For a shared slot such as the search or password glyph, use `WidgetIcons` and `provide_icons`. See [embedded icons, slot overrides and terminal glyphs](icons.md#use-icons-in-widgets).

## Bind labels without changing identity

Keep each option value, menu action ID and tab key stable across renames, counts and locale changes. Pass the live label to constructors accepting `Into<Property<SharedString>>`. A fixed label, a `Signal<SharedString>` and a mapped string all work. This example uses `solor` and `solor-widgets`. Initialize the selection in the parent with `cx.signal(SharedString::from("inbox"))`.

```rust
use solor::{SharedString, Signal};
use solor_widgets::{Tab, Tabs};

fn inbox(selected: Signal<SharedString>, unread: Signal<usize>) -> Tabs {
    Tabs::new(
        [
            Tab::new("inbox", unread.map(|n| format!("Inbox ({n})"))),
            Tab::new("sent", "Sent"),
        ],
        selected,
    )
}
```

Use the same pattern for `Button::new`, `Segment::new` and `SelectOption::new`. For a label shared by many controls, [derive it once](state.md#compute-a-value-without-synchronizing-copies). Attach content with `Tab::panel` to keep inactive panels mounted and preserve their local drafts.

[Tab labels and panels](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/components/tabs.rs) · [Selection options](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/components/select.rs)

## Two-way signal bindings and widget families

For controls with two-way bindings such as `Switch` and `Checkbox`, pass a `Signal<bool>` to let the control update it on user input. Attach `.on_change(...)` only when additional side effects are needed; pass a read-only `Property<T>` / fixed value when state must remain externally gated.

| Family | Key `solor-widgets` controls and options |
| --- | --- |
| Actions and inputs | `Button` (supports animated label reveal via `.label_revealed(...)`, `.reveal_keep_icon(...)`, `.reveal_label_on_hover(...)`), `ActionButton` (`ActionButtonPhase`), `SlideToConfirm` (`SlideToConfirmPhase`, `.fill(bool)`, `.track_height(...)`, `.icon(...)`, `.reset_after(...)`), `ButtonGroup`, `SplitButton`, `TextInput`, `TextArea`, `NumberInput`, `SearchBar`, `TagsInput`, `Combobox`, `Select`, `ColorPicker`, `ColorPickerTrigger` |
| Selection and ranges | `Checkbox`, `Switch`, `RadioGroup`, `Slider` (supports `.wavy(bool)` and `.wavy_animated(...)`), `Segmented`, `Tabs` |
| Dates and schedules | `Calendar`, `DatePicker`, `YearCalendar` driven by retained `CalendarState` (single-date or `CalendarSelectionMode::Range`, `jiff` civil dates, `"default"` / `"plain"` / `"compact"` calendar variants), plus `DateReel` (`DateReelMode::DateTime \| Date \| Time`, `DateReelValue`, `DateReelLabels` for customizable/localized labels) |
| Data and structure | `Table`, `TreeView`, `ReorderableList`, `Accordion`, `Disclosure`, `SplitPane`, `ZoomView`, `Avatar` |
| Text and reading | `TextView` (read-only selectable text, styled runs, clickable ranges, `TextSelectionHandle`), `SelectionArea` (cross-node selection scope) |
| Surfaces and feedback | `Card`, `ListItem`, `Counter` (animated drum numeric display with `.prefix(...)`, `.suffix(...)`, `.grouping(...)`, `.grouping_separator(...)`, `.decimal_separator(...)`), `Progress` (`ProgressShape::Line`, `Ring`, `Wavy`, `WavyRing`, `.animated(...)`), `Badge`, `Tag`, `Alert`, `Skeleton`, `EmptyState`, `Divider`, `ScrollArea` |
| Navigation and bars | `AppBar`, `NavigationBar`, `NavigationRail`, `FloatingToolbar`, `Breadcrumb`, `Pagination`, `TabStrip`, `TitleBar` |
| Overlays | `Dialog`, `AlertDialog`, `BottomSheet`, `Drawer`, `DropdownMenu`, `ContextMenu`, `Popover`, `CommandPalette`, `ToastHost`, `Tooltip` |

## Adapt the layout to the available space

Use `.flex_1().min_w(px(0.0))` for a flexible column next to fixed actions. Constrain the height of a scrolling child. Keep form state, selected IDs and navigation state above layout branches so those values survive a switch between a sidebar and a narrow view. For a terminal host, reserve whole rows and [supply a grid symbol for custom icons](tui.md). [Shared widget example](https://github.com/cradiy/solor/blob/main/crates/solor-gallery/examples/field_notes.rs)

## Charts and streaming data

Use `LineChart` or `AreaChart` for ordered samples, `BarChart` for categories, `ScatterChart` for independent coordinates, `PieChart` or `DonutChart` for proportions and `Sparkline` for compact trends. Use static points for a fixed series, a supported signal for replacements or `ChartStream` for bounded appends. Keep the stream in the component that owns the feed.

```rust
use solor::{Context, px};
use solor_widgets::{ChartPoint, ChartSeries, ChartStream, LineChart};

fn latency(cx: &mut Context<'_>) -> (ChartStream, LineChart) {
    let stream = ChartStream::with_points(cx, 2048, [
        ChartPoint::new(0.0, 8.0),
        ChartPoint::new(1.0, 12.0),
    ]);
    let plot = LineChart::new([ChartSeries::new("Latency (ms)", stream)])
        .height(px(180.0));
    (stream, plot)
}
```

Call `stream.extend(cx, batch)?` once per incoming batch or `stream.push(cx, point)?` for a single sample. Keep X ordered for time-series navigation. Share a `ChartViewportState` to coordinate zoom and pan. Use a textual summary or a cell plot for a [native terminal grid](tui.md).

[Chart examples, axes, hover and zoom](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/tests/chart.rs) · [Stream and data contracts](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/src/components/chart/data.rs)

## Material 3 Expressive (`solor-material3`)

- **Dynamic HCT schemes**: Configure `SchemeOptions { seed, variant, contrast, spec }` with `SchemeVariant` (`TonalSpot`, `Expressive`, `Vibrant`, `Neutral`, `Monochrome`, `Fidelity`, `Content`, `Rainbow`, `FruitSalad`) and `ColorSpec` (`Spec2021`, `Spec2025`). Build a theme with `Material3Theme::new(options, ThemeMode::Light | Dark)` or query flat `M3ColorRoles` directly via `resolve_color_roles(&options, dark)`.
- **Foundation tokens**: `ShapeScale`, `Elevation` (`level.dp()`, `level.box_shadows(shadow_color)`), `TypeRole`, `MotionScheme` (`Standard` / `Expressive`), `SpringToken`, `DurationToken`, and `EasingToken`.
- **Typed extensions**: Import `M3ButtonExt` (`.m3_filled()`, `.m3_tonal()`, `.m3_elevated()`, `.m3_outlined()`, `.m3_text()`, `.m3_fab()`, `.m3_icon()`), `M3CardExt` (`.m3_elevated()`, `.m3_filled()`, `.m3_outlined()`), `M3InputExt` (`.m3_filled()`, `.m3_outlined()` on `TextInput`, `TextArea`, `Combobox`, and `Select`), and `M3TagExt` (`.m3_assist()`, `.m3_filter()`, `.m3_input()`, `.m3_suggestion()`, `.m3_elevated()`).
- **Exclusive widgets**: `LoadingIndicator` (morphing polygon indicator, `.animated(...)`) and `FabMenu` / `FabMenuItem` (expandable floating action menu). Both read the ambient `WidgetThemeRuntime` palette and adapt cleanly when switching between `Material3Theme` and `NeutralTheme`.

[Material 3 entry point](https://github.com/cradiy/solor/blob/main/crates/solor-material3/src/lib.rs) · [Material 3 tests](https://github.com/cradiy/solor/blob/main/crates/solor-material3/tests/material3.rs)

## Liquid Glass (`solor-liquid-glass`)

- **Theme construction and palettes**: Construct via `LiquidGlassTheme::light()`, `LiquidGlassTheme::dark()`, `LiquidGlassTheme::new(ThemeMode)`, `.with_accent(rgba)`, or `LiquidGlassTheme::with_palette(mode, palette)`, using `light_palette(accent)` and `dark_palette(accent)` when deriving custom palettes.
- Use `solor_effects::LiquidGlass` for a single in-scene surface. Paint the background first. Check both software and GPU output over the actual content. For desktop pixels behind a transparent window, use [compositor materials](wayland.md#apply-desktop-glass). Dispersion is normalized in the in-scene effect and measured in logical pixels by the compositor API.
- To customize a sliding control through `.style_with(...)`, keep the outer track steady (`TabsStyle::list_backdrop` or `SegmentedStyle::backdrop`) and adjust `indicator_lens_backdrop` for the moving pill. Check label contrast at rest and during motion in both themes. For a palette change, [transition the themed subtree](components.md#animate-a-subtree-change).
- **Surface hierarchy**: Keeps reading surfaces, tables, and default cards calm and high-contrast while applying optical refraction, frost, cursor-following specular rim highlights, and spring motion to floating chrome (`AppBar`, `NavigationBar`, `FloatingToolbar`), overlays (`Dialog`, `Popover`, `DropdownMenu`, `ContextMenu`, `Select`, `Toast`, `Tooltip`), sliding pill indicators (`Tabs`, `Segmented`, `Switch`, `Slider`), and tactile controls (`Button`, `ActionButton`, `SlideToConfirm`, `Badge`, `ButtonGroup`, `Checkbox`, `RadioGroup`, `TextInput`, `Disclosure`, `Accordion`, `DateReel`).
- **Showcase example**: Run `cargo run -p solor-liquid-glass --example showcase` to inspect the full widget showcase.

[Liquid Glass theme](https://github.com/cradiy/solor/blob/main/crates/solor-liquid-glass/src/lib.rs) · [Liquid Glass showcase](https://github.com/cradiy/solor/blob/main/crates/solor-liquid-glass/examples/showcase.rs) · [LiquidGlass effect](https://github.com/cradiy/solor/blob/main/crates/solor-effects/src/liquid_glass.rs)

## Mobile safe areas, sheets and drawers

Provide a live `Signal<WindowInsets>` from `WindowHandle::insets()` / `observe_insets()` near the root with `provide_window_insets`:

- `Dialog`, `AlertDialog`, `BottomSheet`, `Drawer`, and `ToastHost` automatically consume ambient `WindowInsets` (or an explicit `.insets(...)` override) to clear status bars, navigation bars, display cutouts and software keyboards (IME).
- `AppBar` and `NavigationBar` accept opt-in `.safe_area(true)` (default `false` so embedded previews stay compact) to pad edge-to-edge top/bottom chrome automatically.
- `BottomSheet` supports `.expandable(true)` for half-height to full-screen snap states, coordinated touch drag and inner scroll handoff, and velocity/distance swipe-to-dismiss.
- `Drawer` supports `.dismiss_on_swipe(bool)` (default `true`) on all four edges (`DrawerSide::Left | Right | Top | Bottom`), vertical scroll handoff and edge-to-edge docked inset padding.
- Open overlays dismiss in LIFO order on `Escape` and on the Android Back button/gesture before the Activity exits.

[Overlay and inset tests](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/tests/bottom_sheet.rs) · [Drawer tests](https://github.com/cradiy/solor/blob/main/crates/solor-widgets/tests/drawer.rs)
