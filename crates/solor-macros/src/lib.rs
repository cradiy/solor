//! Source annotations for Solor applications.

use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::{Error, FnArg, Ident, ItemFn, Pat, Result, parse_macro_input};

/// Marks a page factory for WebAssembly splitting.
///
/// Apply to a synchronous free function returning an `IntoElement` value.
/// The generated function returns a renderable `solor::LazyPage`.
/// It can also be awaited to obtain an `AnyElement`.
/// Use owned, concrete argument types. The function name is the page key
/// unless an identifier is supplied, as in `#[solor::lazy_page(markets)]`.
/// Build with `solor build web --split-pages` to emit separate page modules.
#[proc_macro_attribute]
pub fn lazy_page(args: TokenStream, input: TokenStream) -> TokenStream {
    let page = parse_macro_input!(input as ItemFn);
    let key = if args.is_empty() {
        page.sig.ident.clone()
    } else {
        parse_macro_input!(args as Ident)
    };
    expand(key, page)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(key: Ident, page: ItemFn) -> Result<Tokens> {
    let key_name = key.to_string();
    if !key_name
        .bytes()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
    {
        return Err(Error::new(key.span(), "expected an ASCII page identifier"));
    }
    let ItemFn {
        attrs,
        vis,
        mut sig,
        block,
    } = page;
    if sig.asyncness.is_some()
        || sig.constness.is_some()
        || sig.unsafety.is_some()
        || sig.abi.is_some()
        || !sig.generics.params.is_empty()
        || sig.generics.where_clause.is_some()
        || sig.variadic.is_some()
    {
        return Err(Error::new_spanned(
            sig,
            "expected a synchronous page factory",
        ));
    }
    let mut arguments = Vec::new();
    let mut inputs = sig.inputs.clone();
    for argument in &mut inputs {
        let FnArg::Typed(argument) = argument else {
            return Err(Error::new_spanned(argument, "expected a free function"));
        };
        match argument.pat.as_mut() {
            Pat::Ident(name) if name.by_ref.is_none() && name.subpat.is_none() => {
                arguments.push(name.ident.clone());
                name.mutability = None;
            }
            pattern => {
                return Err(Error::new_spanned(
                    pattern,
                    "expected a named page argument",
                ));
            }
        }
    }
    let framework = match crate_name("solor") {
        Ok(FoundCrate::Itself) => Ident::new("solor", Span::call_site()),
        Ok(FoundCrate::Name(name)) => Ident::new(&name, Span::call_site()),
        Err(error) => return Err(Error::new(Span::call_site(), error)),
    };
    let name = sig.ident.clone();
    let factory = Ident::new("__solor_page_factory", Span::mixed_site());
    sig.ident = factory.clone();
    let element = quote!(::#framework::IntoElement::into_element(#factory(#(#arguments),*)));
    let body = if cfg!(feature = "web-split") {
        let entry = format_ident!("__solor_page_{key}", span = Span::mixed_site());
        let types = inputs.iter().filter_map(|argument| match argument {
            FnArg::Typed(argument) => Some(&argument.ty),
            FnArg::Receiver(_) => None,
        });
        quote! {
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            {
                use ::#framework::__private::wasm_bindgen;

                #[wasm_bindgen::prelude::wasm_bindgen(wasm_bindgen = wasm_bindgen)]
                pub fn #entry() {
                    ::#framework::__private::complete_page(
                        #key_name,
                        |(#(#arguments,)*): (#(#types,)*)| {
                            #sig #block
                            #element
                        },
                    );
                }

                ::#framework::LazyPage::split(#key_name, (#(#arguments,)*))
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            {
                ::#framework::LazyPage::linked(move || {
                    #sig #block
                    #element
                })
            }
        }
    } else {
        quote! {
            ::#framework::LazyPage::linked(move || {
                #sig #block
                #element
            })
        }
    };
    Ok(quote! {
        #(#attrs)*
        #vis fn #name(#inputs) -> ::#framework::LazyPage {
            #body
        }
    })
}

/// Exports the application's Android library loader and retains the normal entry on other targets.
#[proc_macro_attribute]
pub fn main(args: TokenStream, input: TokenStream) -> TokenStream {
    let entry = parse_macro_input!(input as ItemFn);
    if !args.is_empty() || entry.sig.ident != "main" || !entry.sig.inputs.is_empty() {
        return Error::new_spanned(&entry.sig, "expected a main function without arguments")
            .into_compile_error()
            .into();
    }
    let platform = match crate_name("solor-platform") {
        Ok(FoundCrate::Itself) => Ident::new("solor_platform", Span::call_site()),
        Ok(FoundCrate::Name(name)) => Ident::new(&name, Span::call_site()),
        Err(error) => {
            return Error::new(Span::call_site(), error)
                .into_compile_error()
                .into();
        }
    };
    quote! {
        #entry

        #[cfg(target_os = "android")]
        #[allow(unsafe_code, clippy::main_recursion)]
        #[doc(hidden)]
        #[unsafe(no_mangle)]
        pub extern "system" fn JNI_OnLoad(
            vm: ::#platform::__android::jni::JavaVM,
            _: *mut ::std::ffi::c_void,
        ) -> ::#platform::__android::jni::sys::jint {
            use ::#platform::__android::jni::sys::{JNI_ERR, JNI_VERSION_1_6};
            match ::#platform::__android::initialize(vm, || ::std::process::Termination::report(main())) {
                Ok(()) => JNI_VERSION_1_6,
                Err(error) => {
                    eprintln!("Solor Android initialization failed: {error:#}");
                    JNI_ERR
                }
            }
        }
    }.into()
}
