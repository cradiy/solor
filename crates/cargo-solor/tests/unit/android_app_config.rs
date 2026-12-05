use super::{AppConfig, DEFAULT_ACTIVITY, FeatureManifest};
use cargo_metadata::{MetadataCommand, Package};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

fn package(root: &Path, metadata: &str) -> Package {
    fs::write(root.join("Cargo.toml"), format!(
        "[package]\nname = \"native-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n{metadata}"
    )).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
    MetadataCommand::new()
        .manifest_path(root.join("Cargo.toml"))
        .no_deps()
        .other_options(vec!["--offline".into()])
        .exec()
        .unwrap()
        .packages
        .pop()
        .unwrap()
}

#[test]
fn packages_the_selected_apps_manifest_overlay() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let package = package(
        root,
        r#"
[package.metadata.solor.android]
activity = "com.example.app.MainActivity$Nested"
icon = "@mipmap/ic_launcher"
permissions = [
    "android.permission.INTERNET",
    "android.permission.INTERNET",
    { name = "android.permission.READ_EXTERNAL_STORAGE", max-sdk = 28 },
]
"#,
    );
    fs::create_dir_all(root.join("android/kotlin")).unwrap();
    fs::create_dir_all(root.join("android/res")).unwrap();
    let config = AppConfig::read(&package).unwrap();
    let project = root.join("target/gradle");
    let mut command = Command::new("gradle");
    config
        .configure(&project, &FeatureManifest::default(), &mut command)
        .unwrap();
    let args = command.get_args().collect::<Vec<_>>();
    assert!(
        args.iter()
            .any(|arg| *arg == "-PsolorActivity=com.example.app.MainActivity$Nested")
    );
    for property in ["solorAppKotlin", "solorAppResources", "solorAppManifest"] {
        assert!(
            args.iter()
                .any(|arg| arg.to_string_lossy().starts_with(&format!("-P{property}=")))
        );
    }
    let xml = fs::read_to_string(project.join("solor-app/AndroidManifest.xml")).unwrap();
    assert_eq!(xml.matches("android.permission.INTERNET").count(), 1);
    assert!(xml.contains(
        "android:name=\"android.permission.READ_EXTERNAL_STORAGE\" android:maxSdkVersion=\"28\""
    ));
    assert!(xml.contains("android:icon=\"@mipmap/ic_launcher\""));
}

#[test]
fn a_removed_configuration_does_not_reuse_the_previous_icon_or_manifest() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let icon = b"\x89PNG\r\n\x1a\n";
    fs::write(root.join("icon.png"), icon).unwrap();
    let config = AppConfig::read(&package(
        root,
        r#"
[package.metadata.solor.android]
icon = "icon.png"
"#,
    ))
    .unwrap();
    let project = root.join("target/gradle");
    config
        .configure(
            &project,
            &FeatureManifest::default(),
            &mut Command::new("gradle"),
        )
        .unwrap();
    assert_eq!(
        fs::read(project.join("solor-app/res/mipmap-nodpi/solor_app_icon.png")).unwrap(),
        icon
    );

    let config = AppConfig::read(&package(root, "")).unwrap();
    assert_eq!(config.activity(), DEFAULT_ACTIVITY);
    let mut command = Command::new("gradle");
    config
        .configure(&project, &FeatureManifest::default(), &mut command)
        .unwrap();
    let expected = format!("-PsolorActivity={DEFAULT_ACTIVITY}");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [std::ffi::OsStr::new(&expected)]
    );
}

#[test]
fn only_enabled_host_features_contribute_to_the_manifest() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let host = package(
        root,
        r#"
[package.metadata.solor.android.feature-receivers]
system-controls = ["dev.solor.android.MediaNotificationReceiver"]
other = ["dev.solor.android.OtherReceiver"]

[package.metadata.solor.android.feature-permissions]
background-playback = ["android.permission.FOREGROUND_SERVICE", "android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK"]

[package.metadata.solor.android.feature-services.background-playback]
"dev.solor.android.MediaPlaybackService" = "mediaPlayback"

[package.metadata.solor.android.feature-providers.sharing]
"dev.solor.android.ShareFileProvider" = "solor.share"
"#,
    );
    let app = AppConfig::read(&package(
        root,
        r#"
[package.metadata.solor.android]
icon = "@mipmap/ic_launcher"
permissions = ["android.permission.INTERNET"]
"#,
    ))
    .unwrap();
    let project = root.join("target/gradle");
    let enabled = BTreeSet::from([
        "system-controls".into(),
        "background-playback".into(),
        "sharing".into(),
    ]);
    let features = FeatureManifest::read(&host, &enabled).unwrap();
    app.configure(&project, &features, &mut Command::new("gradle"))
        .unwrap();
    let overlay = project.join("solor-app/AndroidManifest.xml");
    let xml = fs::read_to_string(&overlay).unwrap();
    assert!(xml.contains("<application android:icon=\"@mipmap/ic_launcher\">"));
    assert!(xml.contains("android.permission.INTERNET"));
    assert!(xml.contains(
        "android:name=\"dev.solor.android.MediaNotificationReceiver\" android:exported=\"false\""
    ));
    assert!(!xml.contains("OtherReceiver"));
    assert!(xml.contains(
        "android:name=\"dev.solor.android.MediaPlaybackService\" android:exported=\"false\" android:foregroundServiceType=\"mediaPlayback\""
    ));
    assert!(xml.contains("android.permission.FOREGROUND_SERVICE\""));
    assert!(xml.contains("android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK\""));
    assert!(xml.contains(concat!(
        "android:name=\"dev.solor.android.ShareFileProvider\" ",
        "android:authorities=\"${applicationId}.solor.share\" ",
        "android:exported=\"false\" android:grantUriPermissions=\"true\""
    )));

    let features =
        FeatureManifest::read(&host, &BTreeSet::from(["system-controls".into()])).unwrap();
    app.configure(&project, &features, &mut Command::new("gradle"))
        .unwrap();
    let xml = fs::read_to_string(overlay).unwrap();
    assert!(xml.contains("MediaNotificationReceiver"));
    assert!(!xml.contains("MediaPlaybackService"));
    assert!(!xml.contains("<provider"));
    assert!(!xml.contains("android.permission.FOREGROUND_SERVICE"));
    assert!(xml.contains("android.permission.INTERNET"));
}

#[test]
fn an_app_owned_project_is_opted_in_without_managed_resources() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let package_metadata = r#"
[package.metadata.solor.android.gradle]
project = "native"
debug-apk = ":client:exportDebug"
min-sdk = 24
"#;
    let config = AppConfig::read(&package(root, package_metadata)).unwrap();
    let gradle = config.gradle.unwrap();
    assert_eq!(gradle.project, root.join("native"));
    assert_eq!(gradle.min_sdk, Some(24));
    assert_eq!(gradle.debug_apk.as_deref(), Some(":client:exportDebug"));
    assert!(
        AppConfig::read(&package(
            root,
            &format!(
                "[package.metadata.solor.android]\nicon = \"@mipmap/my_icon\"\n{package_metadata}"
            )
        ))
        .is_err()
    );
}
