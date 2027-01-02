use super::{
    KEY_PASSWORD, Launcher, STORE_PASSWORD, Tools,
    app_config::{AppConfig, FeatureManifest},
    app_project, manifest,
    signing::Signing,
    toolchain,
    tools::executable,
};
use crate::{AndroidAppOptions, BuildOptions, Choice, Project};
use anyhow::{Context, Result, ensure};
use cargo_metadata::{DependencyKind, Message, Metadata, Package, PackageId};
use std::{
    collections::{BTreeSet, HashSet},
    env,
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use usage_rs::{ValueEnum, spec::ValueEnum as _};

pub(super) const DEFAULT_MIN_SDK: u32 = 26;
pub(super) const DEFAULT_TARGET_SDK: u32 = 36;

pub(super) fn sdk_levels(app: &AndroidAppOptions) -> (u32, u32) {
    (
        app.min_sdk.unwrap_or(DEFAULT_MIN_SDK),
        app.target_sdk.unwrap_or(DEFAULT_TARGET_SDK),
    )
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, ValueEnum)]
pub(crate) enum Abi {
    #[usage(name = "arm64-v8a")]
    Arm64,
    #[usage(name = "x86_64")]
    X86_64,
}

impl Abi {
    pub(crate) fn default_for_host() -> Self {
        if cfg!(target_arch = "aarch64") {
            Self::Arm64
        } else {
            Self::X86_64
        }
    }

    pub(super) fn from_device(list: &str) -> Result<Self> {
        list.split(',')
            .find_map(|abi| Self::from_choice(abi.trim()))
            .with_context(|| format!("no supported Android ABI in {list:?}"))
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64-v8a",
            Self::X86_64 => "x86_64",
        }
    }

    pub(super) fn target(self) -> &'static str {
        match self {
            Self::Arm64 => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq, ValueEnum)]
pub(crate) enum Format {
    Apk,
    Aab,
}

impl Format {
    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Apk => "apk",
            Self::Aab => "aab",
        }
    }
}

pub(super) struct Packaging<'a> {
    pub(super) abis: &'a [Abi],
    pub(super) format: Format,
    pub(super) app: &'a AndroidAppOptions,
    pub(super) application_id: Option<&'a str>,
    pub(super) signing: Option<&'a Signing>,
}

pub(super) struct Artifact {
    pub(super) path: PathBuf,
    application_id: Option<String>,
    activity: Option<String>,
    pub(super) file_name: String,
    pub(super) unsigned: bool,
    _lock: File,
}

impl Artifact {
    pub(super) fn launcher(&self, tools: &Tools) -> Result<Launcher> {
        if let Some(application_id) = &self.application_id {
            return Ok(Launcher {
                application_id: application_id.clone(),
                activity: self.activity.clone().context("missing launcher Activity")?,
            });
        }
        app_project::apk_launcher(tools.sdk()?, &self.path, self.activity.as_deref())
    }
}

pub(super) fn build(
    tools: &Tools,
    options: &BuildOptions,
    choice: Choice<'_>,
    packaging: Packaging<'_>,
    metadata: &Metadata,
    app_config: &AppConfig,
) -> Result<Artifact> {
    let owned = if let Some(project) = &app_config.gradle {
        Some(project.command(packaging.format, options.release)?)
    } else {
        None
    };
    let hosts = packaging
        .abis
        .iter()
        .copied()
        .map(|abi| resolve_host(&options.project, choice.package, abi))
        .collect::<Result<Vec<_>>>()?;
    let (host_package, _) = hosts.first().context("select an Android ABI")?;
    for (candidate, _) in &hosts {
        ensure!(
            candidate.id == host_package.id,
            "the selected Android ABIs must resolve the same solor-android host"
        );
    }
    let host = host_package
        .manifest_path
        .as_std_path()
        .parent()
        .context("solor-android has no package directory")?
        .join("android");
    let sdk = tools.sdk()?;
    let (managed_min_sdk, target_sdk) = sdk_levels(packaging.app);
    let min_sdk = packaging
        .app
        .min_sdk
        .or_else(|| {
            app_config
                .gradle
                .as_ref()
                .and_then(|project| project.min_sdk)
        })
        .unwrap_or(managed_min_sdk);
    let (ndk, llvm) = toolchain::ndk(sdk, packaging.abis, min_sdk)?;
    let managed = if owned.is_none() {
        let compile_sdk = toolchain::compile_sdk(sdk, target_sdk, packaging.app.compile_sdk)?;
        let java = toolchain::jdk()?;
        let gradle = toolchain::gradle(&java)?;
        let signer = packaging
            .signing
            .map(|_| super::signing::tool(packaging.format, sdk, &java))
            .transpose()?;
        Some((compile_sdk, java, gradle, signer))
    } else {
        None
    };
    let target_dir = metadata.target_directory.as_std_path();
    let kind = if choice.target.is_example() {
        "example"
    } else {
        "bin"
    };
    let app = target_dir
        .join("solor/android")
        .join(choice.package.name.as_str())
        .join(kind)
        .join(&choice.target.name);
    fs::create_dir_all(&app)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(app.join("build.lock"))?;
    lock.lock()?;

    let abi_names = packaging
        .abis
        .iter()
        .map(|abi| abi.name())
        .collect::<Vec<_>>();
    let architectures = abi_names.join("-");
    let variant = if options.release { "release" } else { "debug" };
    let root = app.join(&architectures);
    let libraries = root.join("jni").join(variant);
    let workspace = metadata.workspace_root.as_std_path();
    let mut feature_manifest = None;
    let mut video = None;
    for (&abi, (_, unused)) in packaging.abis.iter().zip(&hosts) {
        let abi_root = app.join(abi.name());
        let rust = abi_root.join("rust");
        manifest::prepare(metadata, choice.package, choice.target, unused, &rust)?;
        let linker =
            toolchain::linker(&llvm, abi, min_sdk).context("NDK clang launcher is missing")?;
        let (library, features) = compile(
            options,
            choice,
            NativeTarget {
                abi,
                root: &abi_root,
                workspace,
                linker: &linker,
                sdk,
                host: &host_package.id,
            },
        )?;
        app_config.validate_features(&features)?;
        let abi_manifest = FeatureManifest::read(host_package, &features)?;
        let configured = feature_manifest.get_or_insert_with(|| abi_manifest.clone());
        ensure!(
            *configured == abi_manifest,
            "the selected Android ABIs must enable the same manifest features"
        );
        let abi_video = features.contains("video");
        ensure!(
            *video.get_or_insert(abi_video) == abi_video,
            "the selected Android ABIs must agree on video support"
        );
        if options.project.locked {
            manifest::check_locked(&workspace.join("Cargo.lock"), &rust.join("Cargo.lock"))?;
        }
        let native = libraries.join(abi.name());
        fs::create_dir_all(&native)?;
        stage_library(&llvm, &library, &native.join("libsolor_app.so"))?;
    }
    let video = video.unwrap_or_default();

    if let Some(mut command) = owned {
        command.arg("--no-daemon");
        if options.project.offline {
            command.arg("--offline");
        }
        command
            .env("ANDROID_HOME", sdk)
            .env_remove("ANDROID_SDK_ROOT");
        property(&mut command, "solorHost", &host);
        property(&mut command, "solorLibraries", &libraries);
        property(&mut command, "solorNdk", &ndk);
        command.args([
            format!("-PsolorAbis={}", abi_names.join(",")),
            format!("-PsolorMinSdk={min_sdk}"),
            format!("-PsolorVideo={video}"),
        ]);
        let output = root.join("app-artifacts");
        fs::create_dir_all(&output)?;
        let file_name = format!(
            "{}-{architectures}-{variant}.{}",
            choice.target.name,
            packaging.format.extension()
        );
        let path = app_project::export(command, &output, &file_name)?;
        return Ok(Artifact {
            path,
            application_id: None,
            activity: app_config.activity.clone(),
            file_name,
            unsigned: false,
            _lock: lock,
        });
    }

    let (compile_sdk, java, gradle, signer) = managed.context("missing managed Android tools")?;
    let project = root.join("gradle");
    fs::create_dir_all(&project)?;
    for name in ["settings.gradle.kts", "build.gradle.kts"] {
        manifest::write_changed(&project.join(name), &fs::read(host.join(name))?)?;
    }
    let application_id = packaging
        .application_id
        .context("missing application ID for the managed Android build")?;
    let task = match (packaging.format, options.release) {
        (Format::Apk, false) => "assembleDebug",
        (Format::Apk, true) => "assembleRelease",
        (Format::Aab, _) => "bundleRelease",
    };
    let mut command = Command::new(gradle);
    command.current_dir(&project).arg(task).arg("--no-daemon");
    if options.project.offline {
        command.arg("--offline");
    }
    if video {
        command.arg("-Pandroid.useAndroidX=true");
    }
    command
        .env("JAVA_HOME", &java)
        .env("ANDROID_HOME", sdk)
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove(STORE_PASSWORD)
        .env_remove(KEY_PASSWORD);
    property(&mut command, "solorHost", &host);
    property(&mut command, "solorLibraries", &libraries);
    property(&mut command, "solorNdk", &ndk);
    app_config.validate_min_sdk(min_sdk)?;
    app_config.configure(
        &project,
        &feature_manifest.unwrap_or_default(),
        &mut command,
    )?;
    let app_name = packaging
        .app
        .app_name
        .as_deref()
        .unwrap_or(&choice.target.name);
    let version_code = packaging.app.version_code.unwrap_or(1);
    command.args([
        format!("-PsolorAbis={}", abi_names.join(",")),
        format!("-PsolorVideo={video}"),
        format!("-PsolorSdkMajor={}", compile_sdk.major),
        format!("-PsolorSdkMinor={}", compile_sdk.minor),
        format!("-PsolorMinSdk={min_sdk}"),
        format!("-PsolorTargetSdk={target_sdk}"),
        format!("-PsolorApplicationId={application_id}"),
        format!("-PsolorVersionName={}", choice.package.version),
        format!("-PsolorVersionCode={version_code}"),
        format!("-PsolorAppName={app_name}"),
    ]);
    let status = command.status().context("running Android Gradle build")?;
    ensure!(status.success(), "Android Gradle build failed ({status})");
    let outputs = project.join("build/outputs");
    let unsigned = match (packaging.format, options.release) {
        (Format::Apk, false) => outputs.join("apk/debug/SolorAndroid-debug.apk"),
        (Format::Apk, true) => outputs.join("apk/release/SolorAndroid-release-unsigned.apk"),
        (Format::Aab, _) => outputs.join("bundle/release/SolorAndroid-release.aab"),
    };
    ensure!(
        unsigned.is_file(),
        "Gradle did not produce {}",
        unsigned.display()
    );
    let suffix = if options.release && packaging.signing.is_none() {
        "-unsigned"
    } else {
        ""
    };
    let file_name = format!(
        "{}-{architectures}-{variant}{suffix}.{}",
        choice.target.name,
        packaging.format.extension()
    );
    let path = if let (Some(signing), Some(signer)) = (packaging.signing, signer) {
        let signed = root.join("signed").join(&file_name);
        signing.sign(&signer, packaging.format, &java, &unsigned, &signed)?;
        signed
    } else {
        unsigned
    };
    Ok(Artifact {
        path,
        application_id: Some(application_id.to_owned()),
        activity: Some(app_config.activity().into()),
        file_name,
        unsigned: options.release && packaging.signing.is_none(),
        _lock: lock,
    })
}

struct NativeTarget<'a> {
    abi: Abi,
    root: &'a Path,
    workspace: &'a Path,
    linker: &'a Path,
    sdk: &'a Path,
    host: &'a PackageId,
}

fn compile(
    options: &BuildOptions,
    choice: Choice<'_>,
    target: NativeTarget<'_>,
) -> Result<(PathBuf, BTreeSet<String>)> {
    let NativeTarget {
        abi,
        root,
        workspace,
        linker,
        sdk,
        host,
    } = target;
    let target_dir = root.join("cargo");
    let abi_dir = target_dir.join(abi.target());
    let cargo_key = abi.target().replace('-', "_").to_ascii_uppercase();
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(workspace)
        .args(["build", "--manifest-path"])
        .arg(root.join("rust/Cargo.toml"))
        .args([
            "--target",
            abi.target(),
            "--example",
            choice.target.name.as_str(),
            "--message-format=json-render-diagnostics",
        ])
        .arg("--target-dir")
        .arg(&target_dir)
        .env(format!("CARGO_TARGET_{cargo_key}_LINKER"), linker)
        .env(format!("CC_{}", abi.target().replace('-', "_")), linker)
        .env("ANDROID_HOME", sdk)
        .env_remove(STORE_PASSWORD)
        .env_remove(KEY_PASSWORD);
    if options.project.offline {
        command.arg("--offline");
    }
    if let Some(profile) = &options.profile {
        command.args(["--profile", profile]);
    } else if options.release {
        command.arg("--release");
    }
    for feature in &options.project.features {
        command.args([
            "--features",
            feature
                .strip_prefix(&format!("{}/", choice.package.name))
                .unwrap_or(feature),
        ]);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .spawn()
        .context("building Android shared library")?;
    let reader = BufReader::new(child.stdout.take().context("missing Cargo output")?);
    let mut libraries = BTreeSet::new();
    let mut host_features = None;
    for message in Message::parse_stream(reader) {
        match message? {
            Message::CompilerArtifact(artifact)
                if artifact.target.name == choice.target.name && artifact.target.is_example() =>
            {
                libraries.extend(
                    artifact
                        .filenames
                        .into_iter()
                        .filter(|path| path.extension() == Some("so")),
                );
            }
            Message::CompilerArtifact(artifact)
                if artifact.package_id == *host
                    && artifact.target.is_lib()
                    && artifact
                        .filenames
                        .iter()
                        .any(|path| path.as_std_path().starts_with(&abi_dir)) =>
            {
                host_features = Some(artifact.features.into_iter().collect());
            }
            Message::CompilerMessage(message) => {
                if let Some(rendered) = message.message.rendered {
                    eprint!("{rendered}");
                }
            }
            _ => {}
        }
    }
    let status = child.wait()?;
    ensure!(status.success(), "Android Rust build failed ({status})");
    ensure!(
        libraries.len() == 1,
        "expected one Android shared library from Cargo"
    );
    let library = libraries
        .into_iter()
        .next()
        .context("missing Android shared library")?
        .into_std_path_buf();
    let bin = linker.parent().context("missing NDK binary directory")?;
    let nm = executable(bin, "llvm-nm").context("NDK llvm-nm is missing")?;
    let symbols = Command::new(nm)
        .args(["--dynamic", "--defined-only"])
        .arg(&library)
        .output()?;
    ensure!(
        symbols.status.success(),
        "reading exported Android symbols failed"
    );
    ensure!(
        String::from_utf8_lossy(&symbols.stdout)
            .lines()
            .any(|line| line.split_whitespace().last() == Some("JNI_OnLoad")),
        "the Android entry is missing; add #[solor_platform::main] to this target's main function"
    );
    Ok((
        library,
        host_features.context("Cargo omitted the compiled Android host")?,
    ))
}

fn resolve_host(
    project: &Project,
    package: &Package,
    abi: Abi,
) -> Result<(Package, HashSet<String>)> {
    let metadata = project
        .metadata(Some(abi.target()))
        .env_remove(STORE_PASSWORD)
        .env_remove(KEY_PASSWORD)
        .exec()
        .context("resolving the selected application's Android dependencies")?;
    let graph = metadata
        .resolve
        .as_ref()
        .context("Cargo omitted the Android dependency graph")?;
    let mut pending = vec![&package.id];
    let mut visited: HashSet<&PackageId> = HashSet::new();
    let mut hosts = Vec::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        if let Some(package) = metadata
            .packages
            .iter()
            .find(|package| &package.id == id && package.name.as_str() == "solor-android")
        {
            hosts.push(package);
        }
        if let Some(node) = graph.nodes.iter().find(|node| &node.id == id) {
            pending.extend(node.deps.iter().filter_map(|dep| {
                (id == &package.id
                    || dep
                        .dep_kinds
                        .iter()
                        .any(|kind| kind.kind != DependencyKind::Development))
                .then_some(&dep.pkg)
            }));
        }
    }
    ensure!(
        hosts.len() == 1,
        "the target must resolve exactly one solor-android host through solor-platform"
    );
    let unused = metadata
        .workspace_packages()
        .into_iter()
        .filter(|pkg| !visited.contains(&pkg.id))
        .map(|pkg| pkg.name.to_string())
        .collect();
    Ok((
        hosts.pop().cloned().context("missing Android host")?,
        unused,
    ))
}

pub(super) fn property(command: &mut Command, key: &str, path: &Path) {
    let mut argument = std::ffi::OsString::from(format!("-P{key}="));
    argument.push(path);
    command.arg(argument);
}

fn stage_library(toolchain: &Path, source: &Path, destination: &Path) -> Result<()> {
    let metadata = source.metadata()?;
    let modified = metadata.modified()?;
    if !destination.metadata().is_ok_and(|old| {
        old.len() < metadata.len() && old.modified().is_ok_and(|time| time == modified)
    }) {
        let strip = executable(toolchain, "llvm-strip").context("NDK llvm-strip is missing")?;
        let parent = destination
            .parent()
            .context("missing native library staging directory")?;
        let staged = tempfile::NamedTempFile::new_in(parent)?;
        let status = Command::new(strip)
            .args(["--strip-debug", "-o"])
            .arg(staged.path())
            .arg(source)
            .status()
            .context("stripping APK debug sections")?;
        ensure!(
            status.success(),
            "stripping Android shared library failed ({status})"
        );
        staged.as_file().set_modified(modified)?;
        staged.persist(destination)?;
    }
    Ok(())
}
