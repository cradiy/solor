use crate::web::TARGET;
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) struct WebTools {
    target: Result<()>,
    bindgen: Result<PathBuf>,
    version: String,
}

impl WebTools {
    pub(crate) fn inspect(version: &str, binary: Option<&Path>) -> Self {
        let binary = binary.unwrap_or(Path::new("wasm-bindgen"));
        Self {
            target: check_target(),
            bindgen: check_bindgen(binary, version).map(|()| binary.to_owned()),
            version: version.to_owned(),
        }
    }

    pub(crate) fn require(self) -> Result<PathBuf> {
        self.target?;
        self.bindgen
    }

    pub(crate) fn report(&self) -> bool {
        match &self.target {
            Ok(()) => println!("  Ready  Rust target {TARGET}"),
            Err(error) => println!("  Missing  {error:#}"),
        }
        match &self.bindgen {
            Ok(_) => println!("  Ready  wasm-bindgen CLI {}", self.version),
            Err(error) => println!("  Unavailable  {error:#}"),
        }
        self.target.is_ok() && self.bindgen.is_ok()
    }
}

fn check_target() -> Result<()> {
    let output = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--print", "target-libdir", "--target", TARGET])
        .output()
        .context("checking the Rust WebAssembly target")?;
    ensure!(
        output.status.success(),
        "rustc could not resolve {TARGET}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let libdir = String::from_utf8_lossy(&output.stdout);
    let installed = fs::read_dir(libdir.trim()).is_ok_and(|mut files| {
        files.any(|file| {
            file.is_ok_and(|file| {
                let name = file.file_name();
                name.to_str()
                    .is_some_and(|name| name.starts_with("libstd-") && name.ends_with(".rlib"))
            })
        })
    });
    ensure!(
        installed,
        "Rust target {TARGET} is not installed. Install it with\n    rustup target add {TARGET}"
    );
    Ok(())
}

fn check_bindgen(binary: &Path, version: &str) -> Result<()> {
    let install = format!(
        "Install the matching CLI with\n    cargo install --locked wasm-bindgen-cli --version ={version}"
    );
    let output = Command::new(binary)
        .arg("--version")
        .output()
        .map_err(|error| {
            anyhow::anyhow!("wasm-bindgen CLI {version} is required ({error}). {install}")
        })?;
    let actual = String::from_utf8_lossy(&output.stdout);
    ensure!(
        output.status.success(),
        "could not run {} --version. {install}",
        binary.display()
    );
    let mut words = actual.split_whitespace();
    ensure!(
        words.next() == Some("wasm-bindgen") && words.next() == Some(version),
        "expected wasm-bindgen CLI {version}, found {}. {install}",
        actual.trim()
    );
    Ok(())
}
