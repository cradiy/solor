//! Generate one independent constant per SVG so callers can use a subset of a collection.
use std::{env, fmt::Write as _, fs, io, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    if !cfg!(feature = "lucide") {
        return Ok(());
    }
    println!("cargo:rerun-if-changed=assets/lucide");
    let mut files = fs::read_dir("assets/lucide")?
        .map(|entry| entry.map(|file| file.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.sort_unstable();

    let mut source = String::new();
    for path in files {
        if path.extension().is_none_or(|ext| ext != "svg") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("invalid icon name")?;
        let ident = name.replace('-', "_").to_ascii_uppercase();
        writeln!(
            source,
            r#"/// Lucide `{name}`.
pub const {ident}: crate::EmbeddedSvg = crate::EmbeddedSvg::new(
    "lucide/{name}",
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/lucide/{name}.svg")),
);"#
        )?;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    fs::write(out.join("lucide.rs"), source)?;
    Ok(())
}
