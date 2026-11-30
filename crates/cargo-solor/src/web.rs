use crate::{Project, Run, WebRenderer, cargo_target_args, server, toolchain};
use anyhow::{Context, Result, ensure};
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

pub(crate) fn run(
    options: &Run,
    package: &Package,
    target: &Target,
    target_dir: &Path,
) -> Result<()> {
    let dependencies = dependencies(&options.project, package, target)?;
    let binary = toolchain::WebTools::inspect(
        &dependencies.bindgen_version,
        options.wasm_bindgen.as_deref(),
    )
    .require()?;
    let wasm = build(options, package, target, &dependencies)?;
    let runs = target_dir.join("solor/web");
    fs::create_dir_all(&runs).with_context(|| format!("creating {}", runs.display()))?;
    let output = tempfile::Builder::new().prefix("run-").tempdir_in(runs)?;
    let status = Command::new(binary)
        .args(["--target", "web", "--out-name", BINDINGS, "--out-dir"])
        .arg(output.path())
        .arg(&wasm)
        .status()
        .context("running wasm-bindgen")?;
    ensure!(status.success(), "wasm-bindgen exited with {status}");
    ensure!(
        output.path().join(format!("{BINDINGS}.js")).is_file()
            && output.path().join(format!("{BINDINGS}_bg.wasm")).is_file(),
        "wasm-bindgen produced incomplete Web output"
    );
    fs::write(
        output.path().join("index.html"),
        page(package.name.as_str(), options.renderer),
    )?;
    server::serve(
        output.path(),
        options.port.unwrap_or(server::DEFAULT_PORT),
        !options.no_open,
    )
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
    options: &Run,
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
