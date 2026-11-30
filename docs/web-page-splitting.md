# Web Page Splitting

A temporary Gallery copy kept Typography in the startup module and marked
the Markets page factory for [Dioxus wasm-split]. The factory returned an
`AnyElement` that contained the existing Markets page. The application
passed its Typography input signal to the factory. A component scoped to
the selected page awaited the factory and mounted the element in the
existing Solor view.

```rust,ignore
#[wasm_split::wasm_split(markets)]
async fn load_markets(sample: Signal<TextInputState>) -> AnyElement {
    component(move |cx| {
        // Instrument the shared signal and create the existing Markets component.
        log::info!("Typography sample: {}", cx.read(sample).unwrap().text());
        markets::market()
    })
    .into_element()
}
```

The experiment linked with `cargo rustc --release --target
wasm32-unknown-unknown -- -C link-arg=--emit-relocs`. It ran `wasm-bindgen
--target web --no-demangle` and passed the original and bound modules to
`wasm-split-cli split`. It installed the resulting main module at the
bindings' default Wasm URL and adapted the tool's generated JavaScript to
resolve chunks relative to its own URL. The module shares the application's
WebAssembly memory and function table, so Solor receives the page element
and signal handle directly.

In headless Chrome 158, a static server served the experiment from a
subdirectory. Startup requested only the main Wasm. Opening Markets fetched
one page module and rendered the chart on the original canvas. The page
read the Typography sample `Aa` and changed it. Returning to Markets
observed the updated sample without another page module request. When the
server returned HTTP 404 for the page module, the loader logged the error
and left the page waiting.

The release comparison used the same Gallery copy with the annotation
disabled as the baseline. Measurements exclude Wasm names, relocation and
debug sections and count Wasm bytes only. Brotli quality 11 was applied
to each module separately.

| Wasm artifact | Uncompressed bytes | Brotli bytes |
| --- | ---: | ---: |
| Single module | 6,815,278 | 1,460,495 |
| Split startup module | 6,685,242 | 1,447,765 |
| Markets module | 147,744 | 38,969 |

The split reduced compressed startup Wasm by 12,730 bytes. After visiting
Markets, the two downloads totaled 26,239 bytes more than the single module.
The splitter also emitted a 249-byte compressed shared chunk that this
page did not request.

Solor's distribution command currently emits one application Wasm. Integrating
page splitting requires a loader that reports failures to Rust and lets the
application retry. The prototype used Rust 1.100.0, wasm-bindgen 0.2.130, and
Dioxus commit `d1d883956cb9d762e1f14d1429b03e3ccb4234ac` with Walrus 0.27.3.

[Dioxus wasm-split]: https://github.com/DioxusLabs/dioxus/tree/d1d883956cb9d762e1f14d1429b03e3ccb4234ac/packages/wasm-split
