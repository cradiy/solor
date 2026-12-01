use super::{Tools, manifest};
use crate::{BuildOptions, Choice, Project};
use anyhow::{Context, Result, bail, ensure};
use cargo_metadata::{Message, Metadata, Package, PackageId};
use clap::ValueEnum;
use std::{
    collections::{BTreeSet, HashSet},
    env,
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const ANDROID_API: u32 = 36;

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum Abi {
    #[value(name = "arm64-v8a")]
    Arm64,
    #[value(name = "x86_64")]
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
            .find_map(|abi| Self::from_str(abi.trim(), false).ok())
            .with_context(|| format!("no supported Android ABI in {list:?}"))
    }

    fn name(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64-v8a",
            Self::X86_64 => "x86_64",
        }
    }

    fn target(self) -> &'static str {
        match self {
            Self::Arm64 => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
        }
    }
}

pub(super) struct Apk {
    pub(super) path: PathBuf,
    pub(super) application_id: String,
    _lock: File,
}

pub(super) fn build(
    tools: &Tools,
    options: &BuildOptions,
    choice: Choice<'_>,
    abi: Abi,
    metadata: &Metadata,
) -> Result<Apk> {
    ensure!(
        !options.release,
        "Android builds currently produce debug APKs; omit --release"
    );
    let sdk = tools.sdk()?;
    let (sdk_major, sdk_minor) = compile_sdk(sdk)?;
    let (ndk, toolchain) = ndk_tools(sdk, abi)?;
    let java = jdk()?;
    let gradle = gradle()?;
    let host = resolve_host(&options.project, choice.package, abi)?;
    let target_dir = metadata.target_directory.as_std_path();
    let kind = if choice.target.is_example() {
        "example"
    } else {
        "bin"
    };
    let root = target_dir
        .join("solor/android")
        .join(choice.package.name.as_str())
        .join(kind)
        .join(&choice.target.name)
        .join(abi.name());
    fs::create_dir_all(&root)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("build.lock"))?;
    lock.lock()?;
    let rust = root.join("rust");
    manifest::prepare(metadata, choice.package, choice.target, &rust)?;
    let workspace = metadata.workspace_root.as_std_path();
    let library = compile(options, choice, abi, &root, workspace, &toolchain, sdk)?;
    if options.project.locked {
        manifest::check_locked(&workspace.join("Cargo.lock"), &rust.join("Cargo.lock"))?;
    }
    let libraries = root.join("jni");
    let native = libraries.join(abi.name());
    fs::create_dir_all(&native)?;
    stage_library(&toolchain, &library, &native.join("libsolor_app.so"))?;
    let project = root.join("gradle");
    fs::create_dir_all(&project)?;
    for name in ["settings.gradle.kts", "build.gradle.kts"] {
        manifest::write_changed(&project.join(name), &fs::read(host.join(name))?)?;
    }
    let application_id = application_id(choice.package, choice.target, kind);
    let mut command = Command::new(gradle);
    command
        .current_dir(&project)
        .arg("assembleDebug")
        .arg("--no-daemon");
    if options.project.offline {
        command.arg("--offline");
    }
    command
        .env("JAVA_HOME", java)
        .env("ANDROID_HOME", sdk)
        .env_remove("ANDROID_SDK_ROOT");
    property(&mut command, "solorHost", &host);
    property(&mut command, "solorLibraries", &libraries);
    property(&mut command, "solorNdk", &ndk);
    command.args([
        format!("-PsolorAbi={}", abi.name()),
        format!("-PsolorSdkMajor={sdk_major}"),
        format!("-PsolorSdkMinor={sdk_minor}"),
        format!("-PsolorApplicationId={application_id}"),
        format!("-PsolorVersionName={}", choice.package.version),
        format!("-PsolorAppName={}", choice.target.name),
    ]);
    let status = command.status().context("running Android Gradle build")?;
    ensure!(status.success(), "Android Gradle build failed ({status})");
    let outputs = project.join("build/outputs/apk/debug");
    let matches = fs::read_dir(&outputs)?.collect::<std::io::Result<Vec<_>>>()?;
    let mut apks = matches
        .into_iter()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "apk"));
    let path = apks.next().context("Gradle did not produce a debug APK")?;
    ensure!(
        apks.next().is_none(),
        "Gradle produced more than one debug APK"
    );
    Ok(Apk {
        path,
        application_id,
        _lock: lock,
    })
}

fn compile(
    options: &BuildOptions,
    choice: Choice<'_>,
    abi: Abi,
    root: &Path,
    workspace: &Path,
    ndk: &Path,
    sdk: &Path,
) -> Result<PathBuf> {
    let linker = executable(ndk, &format!("{}26-clang", abi.target()))
        .context("NDK clang launcher is missing")?;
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
        .arg(root.join("cargo"))
        .env(format!("CARGO_TARGET_{cargo_key}_LINKER"), &linker)
        .env(format!("CC_{}", abi.target().replace('-', "_")), linker)
        .env("ANDROID_HOME", sdk);
    if options.project.offline {
        command.arg("--offline");
    }
    if let Some(profile) = &options.profile {
        command.args(["--profile", profile]);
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
    let nm = executable(ndk, "llvm-nm").context("NDK llvm-nm is missing")?;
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
    Ok(library)
}

fn resolve_host(project: &Project, package: &Package, abi: Abi) -> Result<PathBuf> {
    let metadata = project
        .metadata(Some(abi.target()))
        .exec()
        .context("resolving the selected application's Android dependencies")?;
    let graph = metadata
        .resolve
        .context("Cargo omitted the Android dependency graph")?;
    let mut pending = vec![&package.id];
    let mut visited: HashSet<&PackageId> = HashSet::new();
    let mut hosts = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        if let Some(package) = metadata
            .packages
            .iter()
            .find(|package| &package.id == id && package.name.as_str() == "solor-android")
        {
            hosts.insert(
                package
                    .manifest_path
                    .as_std_path()
                    .parent()
                    .context("solor-android has no package directory")?
                    .join("android"),
            );
        }
        if let Some(node) = graph.nodes.iter().find(|node| &node.id == id) {
            pending.extend(node.deps.iter().map(|dep| &dep.pkg));
        }
    }
    ensure!(
        hosts.len() == 1,
        "the target must resolve exactly one solor-android host through solor-platform"
    );
    hosts.into_iter().next().context("missing Android host")
}

fn application_id(package: &Package, target: &cargo_metadata::Target, kind: &str) -> String {
    let identifier = |name: &str| {
        let value: String = name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() {
                    ch.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        format!("a{value}")
    };
    format!(
        "dev.solor.debug.{}.{kind}.{}",
        identifier(package.name.as_str()),
        identifier(&target.name)
    )
}

fn property(command: &mut Command, key: &str, path: &Path) {
    let mut argument = std::ffi::OsString::from(format!("-P{key}="));
    argument.push(path);
    command.arg(argument);
}

fn compile_sdk(sdk: &Path) -> Result<(u32, u32)> {
    let missing = || "Install Android SDK platform 36 or newer with Android Studio's SDK Manager";
    fs::read_dir(sdk.join("platforms"))
        .with_context(missing)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            if !entry.path().join("android.jar").is_file() {
                return None;
            }
            let name = entry.file_name();
            let version = name.to_str()?.strip_prefix("android-")?;
            let (major, minor) = version.split_once('.').unwrap_or((version, "0"));
            let major = major.parse().ok()?;
            (major >= ANDROID_API).then_some((major, minor.parse().ok()?))
        })
        .min()
        .context(missing())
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

fn ndk_tools(sdk: &Path, abi: Abi) -> Result<(PathBuf, PathBuf)> {
    let ndk = env::var_os("ANDROID_NDK_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            let roots = fs::read_dir(sdk.join("ndk")).ok()?;
            roots
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().is_dir())
                .max_by_key(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .split('.')
                        .map(|part| part.parse::<u32>().unwrap_or_default())
                        .collect::<Vec<_>>()
                })
                .map(|entry| entry.path())
        })
        .context("Install Android NDK (Side by side) and set ANDROID_NDK_HOME if needed")?;
    let linker = format!("{}26-clang", abi.target());
    let host = match env::consts::OS {
        "linux" => "linux",
        "macos" => "darwin",
        "windows" => "windows",
        host => bail!("Android NDK tool discovery is unavailable on {host}"),
    };
    for result in fs::read_dir(ndk.join("toolchains/llvm/prebuilt"))
        .context("finding the NDK LLVM toolchain")?
    {
        let entry = result?;
        if entry.file_name().to_string_lossy().starts_with(host) {
            let bin = entry.path().join("bin");
            if executable(&bin, &linker).is_some() {
                return Ok((ndk, bin));
            }
        }
    }
    bail!("Android NDK does not contain {linker} for {host}")
}

fn jdk() -> Result<PathBuf> {
    if let Some(path) = env::var_os("JAVA_HOME").map(PathBuf::from)
        && executable(&path.join("bin"), "javac").is_some()
    {
        return Ok(path);
    }
    super::tools::on_path("javac")
        .and_then(|path| path.canonicalize().ok())
        .and_then(|path| path.parent()?.parent().map(Path::to_owned))
        .context("Install a JDK (17 or newer) and set JAVA_HOME")
}

fn gradle() -> Result<PathBuf> {
    if let Some(path) = env::var_os("GRADLE_HOME")
        .and_then(|home| executable(&PathBuf::from(home).join("bin"), "gradle"))
        .or_else(|| super::tools::on_path("gradle"))
    {
        return Ok(path);
    }
    let user_home = env::var_os("GRADLE_USER_HOME")
        .map(PathBuf::from)
        .or_else(|| super::tools::home().map(|home| home.join(".gradle")));
    if let Some(user_home) = user_home
        && let Ok(entries) = fs::read_dir(user_home.join("wrapper/dists/gradle-9.4.1-bin"))
    {
        for entry in entries.flatten() {
            if let Some(path) = executable(&entry.path().join("gradle-9.4.1/bin"), "gradle") {
                return Ok(path);
            }
        }
    }
    bail!("Gradle 9.4.1 was not found. Set GRADLE_HOME or add Gradle to PATH")
}

fn executable(dir: &Path, name: &str) -> Option<PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    suffixes
        .iter()
        .map(|suffix| dir.join(format!("{name}{suffix}")))
        .find(|path| path.is_file())
}
