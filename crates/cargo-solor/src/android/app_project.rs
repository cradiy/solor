use super::{
    Launcher,
    build::{Format, property},
    tools::{self, executable},
};
use anyhow::{Context, Result, ensure};
use std::{
    env,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) struct GradleProject {
    pub(super) project: PathBuf,
    pub(super) min_sdk: Option<u32>,
    pub(super) debug_apk: Option<String>,
    pub(super) release_apk: Option<String>,
    pub(super) release_aab: Option<String>,
}

impl GradleProject {
    pub(super) fn new(package: &Path) -> Self {
        Self {
            project: package.join("android"),
            min_sdk: None,
            debug_apk: None,
            release_apk: None,
            release_aab: None,
        }
    }

    pub(super) fn command(&self, format: Format, release: bool) -> Result<Command> {
        let (key, task) = match (format, release) {
            (Format::Apk, false) => ("debug-apk", &self.debug_apk),
            (Format::Apk, true) => ("release-apk", &self.release_apk),
            (Format::Aab, _) => ("release-aab", &self.release_aab),
        };
        let task = task.as_deref().with_context(|| format!(
            "set package.metadata.solor.android.gradle.{key} to the Gradle task that exports the Android artifact"
        ))?;
        ensure!(
            !task.starts_with('-') && !task.chars().any(char::is_whitespace),
            "Android Gradle {key} must be a task path"
        );

        let project = self.project.canonicalize().with_context(|| {
            format!(
                "opening app-owned Android Gradle project {}",
                self.project.display()
            )
        })?;
        ensure!(
            [
                "settings.gradle",
                "settings.gradle.kts",
                "build.gradle",
                "build.gradle.kts"
            ]
            .iter()
            .any(|name| project.join(name).is_file()),
            "no Gradle project found at {}",
            project.display()
        );
        let gradle = executable(&project, "gradlew")
            .or_else(|| {
                env::var_os("GRADLE_HOME")
                    .and_then(|home| executable(&PathBuf::from(home).join("bin"), "gradle"))
            })
            .or_else(|| tools::on_path("gradle"))
            .context("add a Gradle Wrapper to the Android project or set GRADLE_HOME")?;
        let mut command = Command::new(gradle);
        command.current_dir(project).arg(task);
        Ok(command)
    }
}

pub(super) fn export(mut command: Command, root: &Path, file_name: &str) -> Result<PathBuf> {
    let data_dir = command
        .get_current_dir()
        .context("missing app-owned Gradle directory")?
        .join(".gradle");
    fs::create_dir_all(&data_dir)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data_dir.join("solor-build.lock"))?;
    lock.lock()?;

    let staging = tempfile::tempdir_in(root)?;
    let staged = staging.path().join(file_name);
    property(&mut command, "solorArtifact", &staged);
    let status = command
        .status()
        .context("running app-owned Android Gradle build")?;
    ensure!(
        status.success(),
        "app-owned Android Gradle build failed ({status})"
    );
    let metadata = staged
        .symlink_metadata()
        .with_context(|| format!("Gradle did not export a package at {}", staged.display()))?;
    ensure!(
        metadata.is_file(),
        "the Gradle task must export a regular Android package"
    );
    let mut header = [0; 4];
    File::open(&staged)
        .and_then(|mut file| file.read_exact(&mut header))
        .with_context(|| format!("Gradle did not export a package at {}", staged.display()))?;
    ensure!(
        &header == b"PK\x03\x04",
        "the Gradle task exported an invalid Android archive"
    );
    let destination = root.join(file_name);
    fs::rename(&staged, &destination)?;
    Ok(destination)
}

pub(super) fn apk_launcher(sdk: &Path, apk: &Path, activity: Option<&str>) -> Result<Launcher> {
    let aapt = tools::build_tool(sdk, "aapt2")?;
    let output = tools::output(
        Command::new(aapt).args(["dump", "badging"]).arg(apk),
        tools::probe_deadline(),
    )
    .context("reading the exported APK's launcher")?;
    launcher(&output, activity)
}

fn launcher(badging: &str, activity: Option<&str>) -> Result<Launcher> {
    let entry = |prefix: &str| {
        badging
            .lines()
            .find_map(|line| line.trim_start().strip_prefix(prefix)?.split_once('\''))
            .map(|(name, _)| name)
            .filter(|name| !name.is_empty())
    };
    let application_id =
        entry("package: name='").context("the exported APK has no application ID")?;
    let activity = activity.or_else(|| entry("launchable-activity: name='"))
        .context("the exported APK has no launcher Activity; set package.metadata.solor.android.activity for an explicit entry point")?;
    Ok(Launcher {
        application_id: application_id.to_owned(),
        activity: activity.to_owned(),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/android_app_project.rs"]
mod tests;
