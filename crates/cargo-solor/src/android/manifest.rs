use anyhow::{Context, Result};
use cargo_metadata::{Metadata, Package, Target};
use std::{collections::HashSet, fs, path::Path};
use toml::{Table, Value};

pub(super) fn prepare(
    metadata: &Metadata,
    package: &Package,
    target: &Target,
    unused: &HashSet<String>,
    output: &Path,
) -> Result<()> {
    let root = metadata.workspace_root.as_std_path();
    let original = package
        .manifest_path
        .as_std_path()
        .parent()
        .context("Cargo package has no directory")?;
    let root_manifest = read(&root.join("Cargo.toml"))?;
    let mut manifest = read(package.manifest_path.as_std_path())?;
    let workspace = root_manifest
        .get("workspace")
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_default();
    let package_fields = table(&mut manifest, "package")?;
    package_fields.remove("workspace");
    package_fields.remove("default-run");
    package_fields.insert("autobins".into(), Value::Boolean(false));
    package_fields.insert("autoexamples".into(), Value::Boolean(false));
    package_fields.insert("autotests".into(), Value::Boolean(false));
    package_fields.insert("autobenches".into(), Value::Boolean(false));
    for (name, field) in package_fields {
        if inherited(field) {
            *field = workspace
                .get("package")
                .and_then(|fields| fields.get(name.as_str()))
                .cloned()
                .with_context(|| format!("missing inherited Cargo package field {name}"))?;
            if matches!(name.as_str(), "readme" | "license-file") {
                path_value(field, root);
            }
        }
    }
    rebase_fields(
        table(&mut manifest, "package")?,
        original,
        &["build", "readme", "license-file"],
    );
    dependencies(&mut manifest, &workspace, original, root)?;
    if let Some(target) = package
        .targets
        .iter()
        .find(|candidate| candidate.is_lib() || candidate.is_proc_macro())
    {
        let lib = manifest
            .entry("lib")
            .or_insert_with(|| Value::Table(Table::new()));
        lib.as_table_mut()
            .context("invalid library section")?
            .insert("path".into(), Value::String(target.src_path.to_string()));
    }
    for name in ["bin", "test", "bench", "example"] {
        manifest.remove(name);
    }
    manifest.insert(
        "example".into(),
        Value::Array(vec![Value::Table(Table::from_iter([
            ("name".into(), Value::String(target.name.clone())),
            ("path".into(), Value::String(target.src_path.to_string())),
            (
                "crate-type".into(),
                Value::Array(vec![Value::String("cdylib".into())]),
            ),
        ]))]),
    );
    let generated_workspace = Table::from_iter(
        ["resolver", "lints"]
            .into_iter()
            .filter_map(|key| workspace.get(key).cloned().map(|value| (key.into(), value))),
    );
    manifest.insert("workspace".into(), Value::Table(generated_workspace));
    for name in ["profile", "patch", "replace"] {
        if let Some(value) = root_manifest.get(name) {
            let mut value = value.clone();
            if name == "profile" {
                // The staged app is its own workspace. Keep overrides for its dependency graph.
                for (_, profile) in value.as_table_mut().context("invalid Cargo profiles")? {
                    if let Some(packages) = profile.get_mut("package").and_then(Value::as_table_mut)
                    {
                        packages.retain(|name, _| !unused.contains(name));
                    }
                }
            } else {
                rebase_patches(&mut value, root);
            }
            manifest.insert(name.into(), value);
        }
    }
    stage_sources(original, output, metadata.target_directory.as_std_path())?;
    write_changed(
        &output.join("Cargo.toml"),
        toml::to_string(&manifest)?.as_bytes(),
    )?;
    let lock = root.join("Cargo.lock");
    if lock.is_file() {
        write_changed(&output.join("Cargo.lock"), &fs::read(lock)?)?;
    }
    Ok(())
}

fn dependencies(
    manifest: &mut Table,
    workspace: &Table,
    original: &Path,
    root: &Path,
) -> Result<()> {
    for key in ["dependencies", "build-dependencies", "dev-dependencies"] {
        let Some(deps) = manifest.get_mut(key).and_then(Value::as_table_mut) else {
            continue;
        };
        for (name, value) in deps {
            let inherited = inherited(value);
            if inherited {
                let base = workspace
                    .get("dependencies")
                    .and_then(|deps| deps.get(name.as_str()))
                    .with_context(|| format!("missing inherited Cargo dependency {name}"))?;
                let mut spec = match base {
                    Value::String(version) => {
                        Table::from_iter([("version".into(), Value::String(version.clone()))])
                    }
                    _ => base
                        .as_table()
                        .context("invalid workspace dependency")?
                        .clone(),
                };
                for (key, field) in value.as_table().context("invalid inherited dependency")? {
                    match key.as_str() {
                        "workspace" => {}
                        "features" => {
                            let features = spec
                                .entry(key.clone())
                                .or_insert_with(|| Value::Array(Vec::new()));
                            features
                                .as_array_mut()
                                .context("invalid workspace dependency features")?
                                .extend(
                                    field
                                        .as_array()
                                        .context("invalid Cargo features")?
                                        .iter()
                                        .cloned(),
                                );
                        }
                        _ => {
                            spec.insert(key.clone(), field.clone());
                        }
                    }
                }
                *value = Value::Table(spec);
            }
            if let Some(spec) = value.as_table_mut() {
                rebase_fields(spec, if inherited { root } else { original }, &["path"]);
            }
        }
    }
    if let Some(targets) = manifest.get_mut("target").and_then(Value::as_table_mut) {
        for target in targets
            .iter_mut()
            .filter_map(|(_, value)| value.as_table_mut())
        {
            dependencies(target, workspace, original, root)?;
        }
    }
    Ok(())
}

fn inherited(value: &Value) -> bool {
    value.get("workspace").and_then(Value::as_bool) == Some(true)
}

fn rebase_patches(value: &mut Value, root: &Path) {
    if let Some(fields) = value.as_table_mut() {
        rebase_fields(fields, root, &["path"]);
        for (_, value) in fields.iter_mut() {
            rebase_patches(value, root);
        }
    }
}

fn rebase_fields(fields: &mut Table, root: &Path, names: &[&str]) {
    for name in names {
        if let Some(field) = fields.get_mut(*name) {
            path_value(field, root);
        }
    }
}

fn path_value(field: &mut Value, root: &Path) {
    if let Some(path) = field.as_str() {
        *field = Value::String(root.join(path).to_string_lossy().into_owned());
    }
}

fn table<'a>(manifest: &'a mut Table, key: &str) -> Result<&'a mut Table> {
    manifest
        .get_mut(key)
        .and_then(Value::as_table_mut)
        .with_context(|| format!("missing Cargo [{key}]"))
}

fn read(path: &Path) -> Result<Table> {
    fs::read_to_string(path)?
        .parse()
        .with_context(|| format!("reading {}", path.display()))
}

pub(super) fn write_changed(path: &Path, bytes: &[u8]) -> Result<()> {
    if fs::read(path).as_deref().ok() != Some(bytes) {
        fs::write(path, bytes)?;
    }
    Ok(())
}

fn stage_sources(original: &Path, output: &Path, cargo_target: &Path) -> Result<()> {
    fs::create_dir_all(output)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        for entry in fs::read_dir(output)? {
            let entry = entry?;
            if entry.file_type()?.is_symlink() && !original.join(entry.file_name()).exists() {
                fs::remove_file(entry.path())?;
            }
        }
        for entry in fs::read_dir(original)? {
            let entry = entry?;
            let source = entry.path();
            if matches!(
                entry.file_name().to_str(),
                Some("Cargo.toml" | "Cargo.lock" | ".git" | "target")
            ) || cargo_target.starts_with(&source)
                || output.starts_with(&source)
            {
                continue;
            }
            let path = output.join(entry.file_name());
            if fs::symlink_metadata(&path).is_err() {
                symlink(source, path)?;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (original, cargo_target);
    }
    Ok(())
}

pub(super) fn check_locked(source: &Path, generated: &Path) -> Result<()> {
    fn external_entries(path: &Path) -> Result<Vec<Value>> {
        let mut lock = read(path)?;
        let Some(Value::Array(packages)) = lock.remove("package") else {
            return Ok(Vec::new());
        };
        Ok(packages
            .into_iter()
            .filter(|package| package.get("source").is_some())
            .map(|mut package| {
                if let Some(fields) = package.as_table_mut() {
                    fields.remove("dependencies");
                }
                package
            })
            .collect())
    }
    let original = external_entries(source)?;
    for package in external_entries(generated)? {
        anyhow::ensure!(
            original.contains(&package),
            "staging Android changed the locked dependency {}",
            package
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("unknown package")
        );
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "../../tests/unit/android_manifest.rs"]
mod tests;
