use super::TARGET;
use anyhow::{Context, Result, ensure};
use cargo_metadata::{Artifact, PackageId, TargetKind};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const NAME: &str = "solor_image_decoder";
const SCRIPT: &str = "solor_image_worker.js";
const ENTRY: &str = r#"
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn decode(bytes: &[u8]) -> Result<JsValue, JsValue> {
    solor::__decode_image_worker(bytes).map(Into::into)
}
"#;

pub(super) struct DecoderPackages {
    pub(super) solor: PackageId,
    pub(super) bindgen: PackageId,
}

#[derive(Default)]
pub(super) struct DecoderLibraries {
    solor: Option<PathBuf>,
    bindgen: Option<PathBuf>,
    dependency_directories: BTreeSet<PathBuf>,
}

impl DecoderLibraries {
    pub(super) fn observe(&mut self, packages: &DecoderPackages, artifact: &Artifact) {
        for file in &artifact.filenames {
            if (file.extension() == Some("rlib")
                || artifact.target.kind.contains(&TargetKind::ProcMacro))
                && let Some(directory) = file.parent()
            {
                self.dependency_directories
                    .insert(directory.as_std_path().to_path_buf());
            }
        }
        let destination = if artifact.package_id == packages.solor
            && artifact.features.iter().any(|feature| feature == "network")
        {
            &mut self.solor
        } else if artifact.package_id == packages.bindgen {
            &mut self.bindgen
        } else {
            return;
        };
        for file in &artifact.filenames {
            if file.extension() == Some("rlib")
                && file.components().any(|part| part.as_str() == TARGET)
            {
                *destination = Some(file.as_std_path().to_path_buf());
            }
        }
    }

    pub(super) fn emit(self, bundle: &Path, wasm_bindgen: &Path) -> Result<Option<&'static str>> {
        let Some(solor) = self.solor else {
            return Ok(None);
        };
        let bindgen = self
            .bindgen
            .context("Cargo did not report the wasm-bindgen Web library")?;
        let staging = tempfile::tempdir().context("preparing the image decoder build")?;
        let entry = staging.path().join("decoder.rs");
        let wasm = staging.path().join(format!("{NAME}.wasm"));
        fs::write(&entry, ENTRY)?;

        // Link the same codec features and dependency versions as the application.
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let mut link = Command::new(rustc);
        link.env("CARGO_PKG_NAME", NAME)
            .env("CARGO_PKG_VERSION", "0.0.0")
            .env("CARGO_MANIFEST_DIR", staging.path())
            .args([
                "--crate-name",
                NAME,
                "--edition=2024",
                "--target",
                TARGET,
                "--crate-type",
                "cdylib",
                "-O",
                "--extern",
            ])
            .arg(qualified("solor", &solor))
            .arg("--extern")
            .arg(qualified("wasm_bindgen", &bindgen));
        let paths = staging.path().join("search-paths");
        let mut search = String::new();
        for directory in self.dependency_directories {
            let directory_utf8 = directory.to_str().context("invalid Cargo artifact path")?;
            if directory_utf8.contains(['\r', '\n']) {
                link.arg("-L").arg(qualified("dependency", &directory));
            } else {
                writeln!(search, "-Ldependency={directory_utf8}")?;
            }
        }
        fs::write(&paths, search)?;
        let mut response = std::ffi::OsString::from("@");
        response.push(&paths);
        link.arg(response);
        let status = link
            .arg("-o")
            .arg(&wasm)
            .arg(&entry)
            .status()
            .context("linking the Web image decoder")?;
        ensure!(
            status.success(),
            "image decoder linking failed with {status}"
        );
        let status = Command::new(wasm_bindgen)
            .args(["--target", "web", "--out-name", NAME, "--out-dir"])
            .arg(bundle)
            .arg(&wasm)
            .status()
            .context("generating image decoder Web bindings")?;
        ensure!(
            status.success(),
            "image decoder wasm-bindgen failed with {status}"
        );
        ensure!(
            bundle.join(format!("{NAME}.js")).is_file()
                && bundle.join(format!("{NAME}_bg.wasm")).is_file(),
            "wasm-bindgen produced incomplete image decoder output"
        );
        fs::write(bundle.join(SCRIPT), include_str!("image_worker.js"))?;
        Ok(Some(SCRIPT))
    }
}

fn qualified(prefix: &str, path: &Path) -> std::ffi::OsString {
    let mut argument = std::ffi::OsString::from(format!("{prefix}="));
    argument.push(path);
    argument
}
