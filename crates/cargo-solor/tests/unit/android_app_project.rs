use super::launcher;

#[test]
fn uses_the_built_apks_package_and_launcher() {
    let output = concat!(
        "package: name='dev.example.client.debug' versionCode='5'\n",
        "sdkVersion:'26'\n",
        "launchable-activity: name='dev.example.MainActivity' label='Example' icon=''\n",
    );
    let detected = launcher(output, None).unwrap();
    assert_eq!(detected.application_id, "dev.example.client.debug");
    assert_eq!(detected.activity, "dev.example.MainActivity");
    let explicit = launcher(output, Some("dev.example.EntryAlias")).unwrap();
    assert_eq!(explicit.application_id, detected.application_id);
    assert_eq!(explicit.activity, "dev.example.EntryAlias");
    assert!(launcher("package: name='dev.example.client.debug'\n", None).is_err());
    assert!(launcher("launchable-activity: name='dev.example.EntryAlias'\n", None).is_err());
}

#[cfg(unix)]
#[test]
fn a_successful_task_without_an_export_cannot_reuse_a_previous_package() {
    use super::export;
    use std::{fs, process::Command};

    let project = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let previous = output.path().join("app-debug.apk");
    fs::write(&previous, b"previous artifact").unwrap();
    let mut gradle = Command::new("/bin/sh");
    gradle
        .current_dir(project.path())
        .args(["-c", "exit 0", "gradle"]);
    let error = export(gradle, output.path(), "app-debug.apk").unwrap_err();
    assert!(error.to_string().contains("did not export a package"));
    assert_eq!(fs::read(previous).unwrap(), b"previous artifact");
}
