# Web Page Splitting

The experimental [Web distribution command](running.md#split-pages) can
emit marked page factories as separately loaded WebAssembly modules.
Desktop and standard Web builds run the same factories from the linked
application.

## Building the modules

The `#[solor::lazy_page]` macro emits an internal Wasm export for the page.
Solor links the application with relocation information, then compares the
linked symbol references with the function references in wasm-bindgen's
output. Startup code and ordinary exports stay in the primary module.
Code reached only from a single deferred page goes into that page's
module. Code reached by several deferred pages goes into a shared module
that loads before those pages.

The primary module initializes static data, globals, memory, and the
original tables. The page and shared modules import those resources.
They install their function bodies in a separate dispatch table while
preserving the original table's indices for Rust function pointers.
Solor validates each emitted module before publishing the bundle.
Static data remains in the primary module in this experiment.

## Loading a page

A mounted `LazyPage` waits for the browser to load the page and its shared
dependencies. The same browser document shares a pending load and reuses
the loaded module. When loading fails, the page shows retry controls and
keeps its original factory arguments for the next attempt.

After loading, Solor calls the page entry synchronously. The entry takes
the factory's arguments from the application and returns the constructed
`AnyElement`. Both remain in the same Rust heap throughout the call.
The page's task belongs to its mounted loading component. Removing that
component drops its task while the download can finish for reuse.

The Gallery's Markets page exercises the loading and retry states. The
splitter tests also verify that a function used by two deferred pages
has one implementation in the shared module.
