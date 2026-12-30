use super::{AppConfig, DEFAULT_ACTIVITY, FeatureManifest};
use cargo_metadata::{MetadataCommand, Package};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::Command,
};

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
application-id = "com.example.native_app"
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
    assert_eq!(
        config.application_id.as_deref(),
        Some("com.example.native_app")
    );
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
fn generates_share_filters_only_for_declared_mime_types() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = AppConfig::read(&package(
        root,
        r#"
[package.metadata.solor.android]
activity = "com.example.app.MainActivity"
share-mime-types = ["TEXT/PLAIN", "text/plain", "image/*", "application/vnd.example+json"]
"#,
    ))
    .unwrap();
    assert!(config.validate_features(&BTreeSet::new()).is_err());
    config
        .validate_features(&BTreeSet::from(["sharing".into()]))
        .unwrap();

    let project = root.join("target/gradle");
    let mut command = Command::new("gradle");
    config
        .configure(&project, &FeatureManifest::default(), &mut command)
        .unwrap();
    assert!(
        command
            .get_args()
            .any(|arg| arg == "-PsolorActivity=com.example.app.MainActivity")
    );
    let xml = fs::read_to_string(project.join("solor-app/AndroidManifest.xml")).unwrap();
    assert!(xml.contains("<activity android:name=\"${solorActivity}\">"));
    assert!(xml.contains("android.intent.action.SEND\""));
    assert!(xml.contains("android.intent.action.SEND_MULTIPLE\""));
    assert!(xml.contains("android.intent.category.DEFAULT"));
    assert_eq!(xml.matches("android:mimeType=\"text/plain\"").count(), 1);
    assert!(xml.contains("android:mimeType=\"image/*\""));
    assert!(xml.contains("android:mimeType=\"application/vnd.example+json\""));

    let config = AppConfig::read(&package(root, "")).unwrap();
    assert!(
        !config
            .manifest_overlay(None, &BTreeMap::new(), &FeatureManifest::default())
            .unwrap()
            .contains("intent-filter")
    );
}

#[test]
fn rejects_invalid_incoming_share_declarations() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for mime in [
        "text",
        "*/plain",
        "text/plain; charset=utf-8",
        "image/",
        "text/<plain>",
    ] {
        let package = package(
            root,
            &format!("[package.metadata.solor.android]\nshare-mime-types = [{mime:?}]\n"),
        );
        assert!(AppConfig::read(&package).is_err(), "accepted {mime:?}");
    }
    let package = package(
        root,
        r#"
[package.metadata.solor.android]
share-mime-types = ["*/*"]
[package.metadata.solor.android.gradle]
project = "android"
"#,
    );
    assert!(
        AppConfig::read(&package)
            .err()
            .unwrap()
            .to_string()
            .contains("AndroidManifest.xml")
    );
}

#[test]
fn generates_independent_intent_filters_for_share_and_deep_link_routes() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = AppConfig::read(&package(
        root,
        r#"
[package.metadata.solor.android]
share-mime-types = ["text/plain"]

[[package.metadata.solor.android.deep-links]]
schemes = ["Solor-Gallery"]
host = "Open"
port = 8042
path = '/album/&"preview"'

[[package.metadata.solor.android.deep-links]]
schemes = ["HTTPS", "http", "https"]
host = "*.Example.org"
path-prefix = "/gallery/"
auto-verify = true
"#,
    ))
    .unwrap();
    let xml = config
        .manifest_overlay(None, &BTreeMap::new(), &FeatureManifest::default())
        .unwrap();
    let filters = xml.split("<intent-filter").skip(1).collect::<Vec<_>>();
    assert_eq!(filters.len(), 3);
    assert!(filters[0].contains("android.intent.action.SEND"));
    assert!(filters[0].contains("android:mimeType=\"text/plain\""));
    assert!(!filters[0].contains("android.intent.action.VIEW"));
    for filter in &filters[1..] {
        assert!(filter.contains("android.intent.action.VIEW"));
        assert!(filter.contains("android.intent.category.DEFAULT"));
        assert!(filter.contains("android.intent.category.BROWSABLE"));
        assert!(!filter.contains("android:mimeType"));
    }
    assert!(filters[1].contains("android:scheme=\"solor-gallery\""));
    assert!(filters[1].contains("android:host=\"open\" android:port=\"8042\" android:path=\"/album/&amp;&quot;preview&quot;\""));
    assert!(!filters[1].contains("android:autoVerify"));
    assert!(!filters[1].contains("example.org"));
    assert!(filters[2].contains("android:autoVerify=\"true\""));
    assert!(filters[2].contains("android:scheme=\"http\""));
    assert_eq!(filters[2].matches("android:scheme=\"https\"").count(), 1);
    assert!(filters[2].contains("android:host=\"*.example.org\" android:pathPrefix=\"/gallery/\""));
    assert!(!filters[2].contains("solor-gallery"));
}

#[test]
fn rejects_deep_links_that_android_cannot_match_as_declared() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for fields in [
        "schemes = []",
        "schemes = [\"has a space\"]",
        "schemes = [\"solor\"]\npath-prefix = \"/open/\"",
        "schemes = [\"https\"]",
        "schemes = [\"https\"]\nhost = \"example.org:4040\"",
        "schemes = [\"https\"]\nhost = \"example.org\"\npath = \"foo\"",
        "schemes = [\"https\"]\nhost = \"example.org\"\npath = \"/foo\"\npath-prefix = \"/bar/\"",
        "schemes = [\"http\", \"https\", \"solor\"]\nhost = \"example.org\"\nauto-verify = true",
    ] {
        let package = package(
            root,
            &format!("[[package.metadata.solor.android.deep-links]]\n{fields}\n"),
        );
        assert!(AppConfig::read(&package).is_err(), "accepted {fields:?}");
    }
    let package = package(
        root,
        r#"
[[package.metadata.solor.android.deep-links]]
schemes = ["solor"]
[package.metadata.solor.android.gradle]
project = "android"
"#,
    );
    assert!(
        AppConfig::read(&package)
            .err()
            .unwrap()
            .to_string()
            .contains("AndroidManifest.xml")
    );
}

#[test]
fn managed_builds_require_a_configured_application_id_and_allow_an_override() {
    use crate::AndroidAppOptions;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let mut options = AndroidAppOptions {
        application_id: Some("com.example.preview".into()),
        version_code: None,
        app_name: None,
        min_sdk: None,
        target_sdk: None,
        compile_sdk: None,
    };
    let missing = AppConfig::read(&package(root, "")).unwrap();
    let error = super::super::validate_app(&options, &missing).unwrap_err();
    assert!(error.to_string().contains("[package.metadata.solor]"));

    let configured = AppConfig::read(&package(
        root,
        "[package.metadata.solor]\napplication-id = \"com.example.app\"\n",
    ))
    .unwrap();
    assert_eq!(
        super::super::validate_app(&options, &configured).unwrap(),
        Some("com.example.preview")
    );
    options.application_id = Some("com.7invalid".into());
    assert!(super::super::validate_app(&options, &configured).is_err());
    options.application_id = None;
    assert_eq!(
        super::super::validate_app(&options, &configured).unwrap(),
        Some("com.example.app")
    );
    let overridden = AppConfig::read(&package(
        root,
        r#"
[package.metadata.solor]
application-id = "com.example.app"

[package.metadata.solor.android]
application-id = "com.example.published"
"#,
    ))
    .unwrap();
    assert_eq!(
        super::super::validate_app(&options, &overridden).unwrap(),
        Some("com.example.published")
    );
    options.application_id = Some("com.example.preview".into());
    assert_eq!(
        super::super::validate_app(&options, &overridden).unwrap(),
        Some("com.example.preview")
    );
    assert!(
        AppConfig::read(&package(
            root,
            "[package.metadata.solor.android]\napplication-id = \"com..app\"\n",
        ))
        .is_err()
    );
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
fn feature_permissions_keep_sdk_limits_and_allow_an_explicit_scan_policy() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let host = package(
        root,
        r#"
[package.metadata.solor.android.feature-permissions]
bluetooth-le = [
    "android.permission.BLUETOOTH_SCAN",
    { name = "android.permission.BLUETOOTH", max-sdk = 30 },
]
audio-routing = ["android.permission.BLUETOOTH_SCAN"]
"#,
    );
    let features = FeatureManifest::read(
        &host,
        &BTreeSet::from(["bluetooth-le".into(), "audio-routing".into()]),
    )
    .unwrap();
    let default_app = AppConfig::read(&package(root, "")).unwrap();
    let xml = default_app
        .manifest_overlay(None, &BTreeMap::new(), &features)
        .unwrap();
    assert_eq!(xml.matches("android.permission.BLUETOOTH_SCAN").count(), 1);
    assert!(xml.contains("android.permission.BLUETOOTH\" android:maxSdkVersion=\"30\""));
    assert!(!xml.contains("neverForLocation"));

    let app = AppConfig::read(&package(
        root,
        r#"
[package.metadata.solor.android]
permissions = [{ name = "android.permission.BLUETOOTH_SCAN", never-for-location = true }]
"#,
    ))
    .unwrap();
    let xml = app
        .manifest_overlay(None, &BTreeMap::new(), &features)
        .unwrap();
    assert!(xml.contains(
        "android.permission.BLUETOOTH_SCAN\" android:usesPermissionFlags=\"neverForLocation\""
    ));
}

#[test]
fn usb_host_declaration_is_optional_and_feature_owned() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let host = package(
        root,
        r#"
[package.metadata.solor.android.feature-hardware.usb-host]
"android.hardware.usb.host" = false
"#,
    );
    let app = AppConfig::read(&package(root, "")).unwrap();
    let enabled = FeatureManifest::read(&host, &BTreeSet::from(["usb-host".into()])).unwrap();
    let disabled = FeatureManifest::read(&host, &BTreeSet::new()).unwrap();
    let xml = app
        .manifest_overlay(None, &BTreeMap::new(), &enabled)
        .unwrap();
    assert!(xml.contains(
        "<uses-feature android:name=\"android.hardware.usb.host\" android:required=\"false\" />"
    ));
    assert!(
        !app.manifest_overlay(None, &BTreeMap::new(), &disabled)
            .unwrap()
            .contains("android.hardware.usb.host")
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
    for property in [
        "icon = \"@mipmap/my_icon\"",
        "application-id = \"com.example.app\"",
        "alternate-icons = { dark = \"@mipmap/my_dark\" }",
    ] {
        assert!(
            AppConfig::read(&package(
                root,
                &format!("[package.metadata.solor.android]\n{property}\n{package_metadata}")
            ))
            .is_err()
        );
    }
}

#[test]
fn generates_adaptive_icon_resources_and_enforces_min_sdk_fallback() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let png = b"\x89PNG\r\n\x1a\n";
    let vector = b"<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"/>";
    fs::write(root.join("fg.png"), png).unwrap();
    fs::write(root.join("mono.xml"), vector).unwrap();
    fs::write(root.join("legacy.png"), png).unwrap();

    let config = AppConfig::read(&package(
        root,
        r##"
[package.metadata.solor.android.icon]
foreground = "fg.png"
background = "#18181B"
monochrome = "mono.xml"
"##,
    ))
    .unwrap();
    assert!(config.validate_min_sdk(26).is_ok());
    assert!(config.validate_min_sdk(24).is_err());

    let project = root.join("target/gradle");
    let mut command = Command::new("gradle");
    config
        .configure(&project, &FeatureManifest::default(), &mut command)
        .unwrap();
    let res = project.join("solor-app/res");
    assert_eq!(
        fs::read(res.join("drawable-nodpi/solor_app_icon_foreground.png")).unwrap(),
        png
    );
    assert_eq!(
        fs::read(res.join("drawable/solor_app_icon_monochrome.xml")).unwrap(),
        vector
    );
    let colors = fs::read_to_string(res.join("values/solor_app_icons.xml")).unwrap();
    assert!(colors.contains("<color name=\"solor_app_icon_background\">#18181B</color>"));
    let adaptive = fs::read_to_string(res.join("mipmap-anydpi-v26/solor_app_icon.xml")).unwrap();
    assert!(
        adaptive.contains("<background android:drawable=\"@color/solor_app_icon_background\" />")
    );
    assert!(
        adaptive
            .contains("<foreground android:drawable=\"@drawable/solor_app_icon_foreground\" />")
    );
    assert!(
        adaptive
            .contains("<monochrome android:drawable=\"@drawable/solor_app_icon_monochrome\" />")
    );
    let manifest = fs::read_to_string(project.join("solor-app/AndroidManifest.xml")).unwrap();
    assert!(manifest.contains("android:icon=\"@mipmap/solor_app_icon\""));
    assert!(
        !command
            .get_args()
            .any(|arg| arg == "-PsolorAlternateIcons=true")
    );

    // With legacy fallback, API < 26 is accepted and mipmap-nodpi fallback is generated.
    let with_legacy = AppConfig::read(&package(
        root,
        r##"
[package.metadata.solor.android.icon]
foreground = "fg.png"
background = "@color/brand_bg"
legacy = "legacy.png"
"##,
    ))
    .unwrap();
    assert!(with_legacy.validate_min_sdk(24).is_ok());
    with_legacy
        .configure(
            &project,
            &FeatureManifest::default(),
            &mut Command::new("gradle"),
        )
        .unwrap();
    assert_eq!(
        fs::read(res.join("mipmap-nodpi/solor_app_icon.png")).unwrap(),
        png
    );
    assert!(!res.join("values/solor_app_icons.xml").exists());
    assert!(!res.join("drawable/solor_app_icon_monochrome.xml").exists());
}

#[test]
fn generates_launcher_aliases_for_alternate_icons_and_prunes_stale_resources() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let png = b"\x89PNG\r\n\x1a\n";
    fs::write(root.join("default.png"), png).unwrap();
    fs::write(root.join("dark_fg.png"), png).unwrap();
    fs::write(root.join("classic.png"), png).unwrap();

    let config = AppConfig::read(&package(
        root,
        r##"
[package.metadata.solor.android]
icon = "default.png"

[package.metadata.solor.android.alternate-icons]
classic = "classic.png"
brand = "@mipmap/ic_brand"

[package.metadata.solor.android.alternate-icons.dark]
foreground = "dark_fg.png"
background = "#09090B"
"##,
    ))
    .unwrap();

    let project = root.join("target/gradle");
    let mut command = Command::new("gradle");
    config
        .configure(&project, &FeatureManifest::default(), &mut command)
        .unwrap();
    assert!(
        command
            .get_args()
            .any(|arg| arg == "-PsolorAlternateIcons=true")
    );
    let manifest = fs::read_to_string(project.join("solor-app/AndroidManifest.xml")).unwrap();
    assert!(manifest.contains(
        "android:name=\"${applicationId}.SolorIconDefault\" android:targetActivity=\"${solorActivity}\" android:exported=\"true\" android:enabled=\"true\" android:icon=\"@mipmap/solor_app_icon\""
    ));
    assert!(manifest.contains(
        "<meta-data android:name=\"dev.solor.android.APP_ICON\" android:value=\"default\" />"
    ));
    assert!(manifest.contains(
        "android:name=\"${applicationId}.SolorIcon_dark\" android:targetActivity=\"${solorActivity}\" android:exported=\"true\" android:enabled=\"false\" android:icon=\"@mipmap/solor_app_icon_dark\""
    ));
    assert!(manifest.contains(
        "<meta-data android:name=\"dev.solor.android.APP_ICON\" android:value=\"icon:dark\" />"
    ));
    assert!(manifest.contains(
        "android:name=\"${applicationId}.SolorIcon_brand\" android:targetActivity=\"${solorActivity}\" android:exported=\"true\" android:enabled=\"false\" android:icon=\"@mipmap/ic_brand\""
    ));
    assert!(manifest.contains(
        "android:name=\"${applicationId}.SolorIcon_classic\" android:targetActivity=\"${solorActivity}\" android:exported=\"true\" android:enabled=\"false\" android:icon=\"@mipmap/solor_app_icon_classic\""
    ));

    let res = project.join("solor-app/res");
    assert!(
        res.join("mipmap-anydpi-v26/solor_app_icon_dark.xml")
            .is_file()
    );
    assert!(
        res.join("mipmap-nodpi/solor_app_icon_classic.png")
            .is_file()
    );

    // Removing an alternate icon prunes its generated files.
    let reduced = AppConfig::read(&package(
        root,
        r#"
[package.metadata.solor.android]
icon = "default.png"
alternate-icons = { brand = "@mipmap/ic_brand" }
"#,
    ))
    .unwrap();
    reduced
        .configure(
            &project,
            &FeatureManifest::default(),
            &mut Command::new("gradle"),
        )
        .unwrap();
    assert!(
        !res.join("mipmap-anydpi-v26/solor_app_icon_dark.xml")
            .exists()
    );
    assert!(!res.join("mipmap-nodpi/solor_app_icon_classic.png").exists());
    assert!(res.join("mipmap-nodpi/solor_app_icon.png").is_file());
}

#[test]
fn rejects_invalid_adaptive_and_alternate_icon_declarations() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let png = b"\x89PNG\r\n\x1a\n";
    fs::write(root.join("icon.png"), png).unwrap();
    fs::write(root.join("bad.xml"), "not xml").unwrap();
    fs::write(root.join("bad.txt"), "plain").unwrap();

    for metadata in [
        // Missing background
        "[package.metadata.solor.android.icon]\nforeground = \"icon.png\"\n",
        // Invalid hex color
        "[package.metadata.solor.android.icon]\nforeground = \"icon.png\"\nbackground = \"#12345\"\n",
        // Unknown adaptive key
        "[package.metadata.solor.android.icon]\nforeground = \"icon.png\"\nbackground = \"#FFF\"\nround = \"icon.png\"\n",
        // Invalid XML drawable
        "[package.metadata.solor.android.icon]\nforeground = \"bad.xml\"\nbackground = \"#FFF\"\n",
        // Unsupported layer file type
        "[package.metadata.solor.android.icon]\nforeground = \"bad.txt\"\nbackground = \"#FFF\"\n",
        // Reserved alternate name "default"
        "[package.metadata.solor.android.alternate-icons]\ndefault = \"icon.png\"\n",
        // Invalid alternate icon name (hyphen / uppercase)
        "[package.metadata.solor.android.alternate-icons]\ndark-mode = \"icon.png\"\n",
        "[package.metadata.solor.android.alternate-icons]\nDark = \"icon.png\"\n",
    ] {
        assert!(
            AppConfig::read(&package(root, metadata)).is_err(),
            "expected error for:\n{metadata}"
        );
    }
}
