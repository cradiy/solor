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

pub(super) struct Worker {
    pub(super) feature: &'static str,
    pub(super) global: &'static str,
    pub(super) script: &'static str,
    name: &'static str,
    entry: &'static str,
}

pub(super) const WORKERS: &[Worker] = &[
    Worker {
        feature: "network",
        global: "__solorImageWorkerUrl",
        script: "solor_image_worker.js",
        name: "solor_image_decoder",
        entry: r#"
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn decode(bytes: &[u8]) -> Result<JsValue, JsValue> {
    solor::__decode_image_worker(bytes).map(Into::into)
}
"#,
    },
    Worker {
        feature: "svg-raster",
        global: "__solorSvgWorkerUrl",
        script: "solor_svg_worker.js",
        name: "solor_svg_decoder",
        entry: r#"
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn rasterize(bytes: &[u8], crop: &[u64], mask: bool) -> Result<Vec<u8>, JsValue> {
    solor::__rasterize_svg_worker(bytes, crop, mask).map_err(|e| JsValue::from_str(&e.to_string()))
}
"#,
    },
];

pub(super) struct DecoderPackages {
    pub(super) solor: PackageId,
    pub(super) bindgen: PackageId,
}

#[derive(Default)]
pub(super) struct DecoderLibraries {
    solor: Option<PathBuf>,
    workers: Vec<&'static Worker>,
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
        let destination = if artifact.package_id == packages.solor {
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
                if artifact.package_id == packages.solor {
                    self.workers = WORKERS
                        .iter()
                        .filter(|worker| artifact.features.iter().any(|f| f == worker.feature))
                        .collect();
                }
                *destination = Some(file.as_std_path().to_path_buf());
            }
        }
    }

    pub(super) fn emit(self, bundle: &Path, wasm_bindgen: &Path) -> Result<Vec<&'static Worker>> {
        for worker in &self.workers {
            self.link(worker, bundle, wasm_bindgen)?;
        }
        Ok(self.workers)
    }

    fn link(&self, worker: &Worker, bundle: &Path, wasm_bindgen: &Path) -> Result<()> {
        let solor = self.solor.as_ref().context("missing Solor Web library")?;
        let bindgen = self
            .bindgen
            .as_ref()
            .context("Cargo did not report the wasm-bindgen Web library")?;
        let name = worker.name;
        let staging = tempfile::tempdir().context("preparing the image decoder build")?;
        let entry = staging.path().join("decoder.rs");
        let wasm = staging.path().join(format!("{name}.wasm"));
        fs::write(&entry, worker.entry)?;

        // Link the same codec features and dependency versions as the application.
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let mut link = Command::new(rustc);
        link.env("CARGO_PKG_NAME", name)
            .env("CARGO_PKG_VERSION", "0.0.0")
            .env("CARGO_MANIFEST_DIR", staging.path())
            .args([
                "--crate-name",
                name,
                "--edition=2024",
                "--target",
                TARGET,
                "--crate-type",
                "cdylib",
                "-O",
                "--extern",
            ])
            .arg(qualified("solor", solor))
            .arg("--extern")
            .arg(qualified("wasm_bindgen", bindgen));
        let paths = staging.path().join("search-paths");
        let mut search = String::new();
        for directory in &self.dependency_directories {
            let directory_utf8 = directory.to_str().context("invalid Cargo artifact path")?;
            if directory_utf8.contains(['\r', '\n']) {
                link.arg("-L").arg(qualified("dependency", directory));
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
            .args(["--target", "web", "--out-name", name, "--out-dir"])
            .arg(bundle)
            .arg(&wasm)
            .status()
            .context("generating image decoder Web bindings")?;
        ensure!(
            status.success(),
            "image decoder wasm-bindgen failed with {status}"
        );
        ensure!(
            bundle.join(format!("{name}.js")).is_file()
                && bundle.join(format!("{name}_bg.wasm")).is_file(),
            "wasm-bindgen produced incomplete image decoder output"
        );
        fs::write(
            bundle.join(worker.script),
            include_str!("image_worker.js").replace("__DECODER__", name),
        )?;
        Ok(())
    }
}

fn qualified(prefix: &str, path: &Path) -> std::ffi::OsString {
    let mut argument = std::ffi::OsString::from(format!("{prefix}="));
    argument.push(path);
    argument
}
