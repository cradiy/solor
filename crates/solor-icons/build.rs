//! Generate one independent constant per SVG so callers can use a subset of a collection.
#[cfg(any(
    feature = "lucide",
    feature = "tabler",
    feature = "fluent",
    feature = "material-symbols"
))]
#[path = "build/packed.rs"]
mod packed;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "lucide")]
    packed::generate("lucide")?;
    #[cfg(feature = "tabler")]
    packed::generate("tabler")?;
    #[cfg(feature = "fluent")]
    packed::generate("fluent")?;
    #[cfg(feature = "material-symbols")]
    packed::generate("material-symbols")?;

    Ok(())
}
