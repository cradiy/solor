use crate::{BuildOptions, Project, Run, WebRenderer, cargo_target_args, server, toolchain};
use anyhow::{Context, Result, bail, ensure};
use cargo_metadata::{DependencyKind, Message, Package, Target};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::{self, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(crate) const TARGET: &str = "wasm32-unknown-unknown";

const BINDINGS: &str = "solor_app";
const BUILD_MARKER: &str = ".solor-web-build";
const BUILD_MARKER_CONTENTS: &[u8] = b"Solor Web site\n";

pub(crate) fn run(
    options: &Run,
    package: &Package,
    target: &Target,
    target_dir: &Path,
) -> Result<()> {
    let runs = target_dir.join("solor/web");
    fs::create_dir_all(&runs).with_context(|| format!("creating {}", runs.display()))?;
    let output = tempfile::Builder::new().prefix("run-").tempdir_in(runs)?;
    bundle(&options.build, package, target, output.path())?;
    server::serve(
        output.path(),
        options.port.unwrap_or(server::DEFAULT_PORT),
        !options.no_open,
    )
}

pub(crate) fn export(
    options: &BuildOptions,
    package: &Package,
    target: &Target,
    output: &Path,
) -> Result<()> {
    let parent = output
        .parent()
        .filter(|_| output.file_name().is_some())
        .with_context(|| format!("invalid Web output directory {}", output.display()))?;
    ensure_export_destination(output)?;
    fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".solor-build-")
        .tempdir_in(parent)?;
    let site = staging.path().join("site");
    fs::create_dir(&site)?;
    bundle(options, package, target, &site)?;
    fs::write(site.join(BUILD_MARKER), BUILD_MARKER_CONTENTS)?;

    let previous = staging.path().join("previous");
    let replace = ensure_export_destination(output)?;
    if replace {
        fs::rename(output, &previous)
            .with_context(|| format!("moving previous Web site at {}", output.display()))?;
    }
    if let Err(error) = fs::rename(&site, output) {
        if replace && let Err(restore) = fs::rename(&previous, output) {
            let previous = staging.keep().join("previous");
            bail!(
                "could not publish {} ({error}) or restore the previous site ({restore}); it is available at {}",
                output.display(),
                previous.display()
            );
        }
        return Err(error).with_context(|| format!("publishing Web site at {}", output.display()));
    }
    Ok(())
}

fn ensure_export_destination(output: &Path) -> Result<bool> {
    let metadata = match fs::symlink_metadata(output) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("checking {}", output.display()));
        }
    };
    ensure!(
        metadata.is_dir() && (fs::read_dir(output)?.next().is_none() || is_export(output)),
        "Web output directory {} must be empty or contain a previous Solor build",
        output.display()
    );
    Ok(true)
}

fn is_export(output: &Path) -> bool {
    let marker = output.join(BUILD_MARKER);
    fs::symlink_metadata(&marker).is_ok_and(|metadata| {
        metadata.is_file() && metadata.len() == BUILD_MARKER_CONTENTS.len() as u64
    }) && fs::read(marker).as_deref().ok() == Some(BUILD_MARKER_CONTENTS)
}

fn bundle(options: &BuildOptions, package: &Package, target: &Target, output: &Path) -> Result<()> {
    let dependencies = dependencies(&options.project, package, target)?;
    let binary = toolchain::WebTools::inspect(
        &dependencies.bindgen_version,
        options.wasm_bindgen.as_deref(),
    )
    .require()?;
    let wasm = build(options, package, target, &dependencies)?;
    let status = Command::new(binary)
        .args(["--target", "web", "--out-name", BINDINGS, "--out-dir"])
        .arg(output)
        .arg(&wasm)
        .status()
        .context("running wasm-bindgen")?;
    ensure!(status.success(), "wasm-bindgen exited with {status}");
    ensure!(
        output.join(format!("{BINDINGS}.js")).is_file()
            && output.join(format!("{BINDINGS}_bg.wasm")).is_file(),
        "wasm-bindgen produced incomplete Web output"
    );
    fs::write(
        output.join("index.html"),
        page(package.name.as_str(), options.renderer),
    )?;
    Ok(())
}

fn page(package: &str, renderer: Option<WebRenderer>) -> String {
    let renderer = match renderer {
        Some(WebRenderer::Cpu) => r#" data-solor-renderer="cpu""#,
        Some(WebRenderer::Gpu) => r#" data-solor-renderer="gpu""#,
        None => "",
    };
    format!(
        r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{package}</title>
<style>
  body {{ margin: 0; }}
  canvas {{ display: block; width: 100vw; height: 100vh; touch-action: none; }}
</style>
<canvas id="solor-canvas" aria-label="{package}"{renderer}></canvas>
<script type="module">
  import init from "./{BINDINGS}.js";
  try {{
    await init();
  }} catch (error) {{
    console.error(error);
    document.body.textContent = `Solor startup failed: ${{error}}`;
  }}
</script>
</html>
"#
    )
}

pub(crate) struct WebDependencies {
    pub(crate) bindgen_version: String,
    cpu_renderer: bool,
}

pub(crate) fn dependencies(
    project: &Project,
    package: &Package,
    target: &Target,
) -> Result<WebDependencies> {
    let metadata = project
        .metadata(Some(TARGET))
        .manifest_path(&package.manifest_path)
        .exec()
        .context("resolving Web dependencies")?;
    let resolve = metadata
        .resolve
        .as_ref()
        .context("Cargo did not report a dependency graph")?;
    let nodes: std::collections::HashMap<_, _> =
        resolve.nodes.iter().map(|node| (&node.id, node)).collect();
    let mut stack = vec![&package.id];
    let mut visited = HashSet::new();
    while let Some(id) = stack.pop() {
        if visited.insert(id)
            && let Some(node) = nodes.get(id)
        {
            stack.extend(node.deps.iter().filter_map(|dependency| {
                dependency
                    .dep_kinds
                    .iter()
                    .any(|kind| {
                        kind.kind == DependencyKind::Normal
                            || (id == &package.id
                                && target.is_example()
                                && kind.kind == DependencyKind::Development)
                    })
                    .then_some(&dependency.pkg)
            }));
        }
    }
    let versions: BTreeSet<_> = metadata
        .packages
        .iter()
        .filter(|package| package.name.as_str() == "wasm-bindgen" && visited.contains(&package.id))
        .map(|package| package.version.to_string())
        .collect();
    ensure!(
        versions.len() == 1,
        "{} must resolve one wasm-bindgen version for Web, found {versions:?}",
        package.name
    );
    Ok(WebDependencies {
        bindgen_version: versions.into_iter().next().expect("one version"),
        cpu_renderer: metadata.packages.iter().any(|package| {
            package.name.as_str() == "solor-render-cpu" && visited.contains(&package.id)
        }),
    })
}

fn build(
    options: &BuildOptions,
    package: &Package,
    target: &Target,
    dependencies: &WebDependencies,
) -> Result<PathBuf> {
    let mut cargo = options.cargo("build", package);
    if dependencies.cpu_renderer && !options.release && options.profile.is_none() {
        cargo.args([
            "--config",
            "profile.dev.package.solor-render-cpu.opt-level=3",
        ]);
    }
    cargo
        .args([
            "--target",
            TARGET,
            "--message-format=json-render-diagnostics",
        ])
        .args(cargo_target_args(target));
    let mut child = cargo
        .stdout(Stdio::piped())
        .spawn()
        .context("building Solor Web application")?;
    let output = child.stdout.take().expect("piped Cargo stdout");
    let mut artifacts = BTreeSet::new();
    let messages =
        Message::parse_stream(BufReader::new(output)).try_for_each(|message| -> io::Result<()> {
            match message? {
                Message::CompilerArtifact(artifact)
                    if artifact.package_id == package.id
                        && artifact.target.name == target.name
                        && artifact.target.kind == target.kind =>
                {
                    artifacts.extend(
                        artifact
                            .filenames
                            .into_iter()
                            .filter(|file| file.extension() == Some("wasm"))
                            .map(|file| file.into_std_path_buf()),
                    );
                }
                Message::CompilerMessage(message) => {
                    if let Some(rendered) = message.message.rendered {
                        eprint!("{rendered}");
                    }
                }
                Message::TextLine(line) => eprintln!("{line}"),
                _ => {}
            }
            Ok(())
        });
    let status = child.wait()?;
    messages?;
    ensure!(status.success(), "Cargo Web build failed with {status}");
    ensure!(
        artifacts.len() == 1,
        "Cargo did not report one WebAssembly file for {}",
        target.name
    );
    Ok(artifacts.into_iter().next().expect("one artifact"))
}

#[cfg(test)]
#[path = "../tests/unit/web.rs"]
mod tests;
