use super::*;
use serde_json::json;

#[test]
fn parses_simctl_runtimes_and_filters_unavailable_or_non_ios() {
    let raw = br#"{
      "runtimes": [
        {
          "name": "iOS 18.2",
          "identifier": "com.apple.CoreSimulator.SimRuntime.iOS-18-2",
          "version": "18.2",
          "platform": "iOS",
          "isAvailable": true
        },
        {
          "name": "iOS 17.0",
          "identifier": "com.apple.CoreSimulator.SimRuntime.iOS-17-0",
          "version": "17.0",
          "platform": "iOS",
          "isAvailable": false
        },
        {
          "name": "watchOS 11.2",
          "identifier": "com.apple.CoreSimulator.SimRuntime.watchOS-11-2",
          "version": "11.2",
          "platform": "watchOS",
          "isAvailable": true
        }
      ]
    }"#;
    let runtimes = parse_runtimes(raw).expect("parse runtimes");
    assert_eq!(runtimes.len(), 1);
    assert_eq!(runtimes[0].name, "iOS 18.2");
    assert_eq!(runtimes[0].version, "18.2");
}

#[test]
fn parses_and_selects_simulators_preferring_booted_and_supporting_queries() {
    let raw = br#"{
      "devices": {
        "com.apple.CoreSimulator.SimRuntime.iOS-18-2": [
          {
            "udid": "1111-IPHONE",
            "name": "iPhone 16 Pro",
            "state": "Shutdown",
            "isAvailable": true
          },
          {
            "udid": "2222-IPAD",
            "name": "iPad Air 11-inch",
            "state": "Booted",
            "isAvailable": true
          },
          {
            "udid": "3333-DEAD",
            "name": "iPhone 15",
            "state": "Shutdown",
            "isAvailable": false
          }
        ],
        "com.apple.CoreSimulator.SimRuntime.tvOS-18-2": [
          {
            "udid": "9999-TV",
            "name": "Apple TV 4K",
            "state": "Booted",
            "isAvailable": true
          }
        ]
      }
    }"#;
    let devices = parse_simulators(raw).expect("parse simulators");
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].udid, "2222-IPAD");
    assert_eq!(devices[0].runtime, "iOS 18.2");

    // Default selection prefers the already-booted simulator.
    assert_eq!(select_simulator(&devices, None).unwrap().udid, "2222-IPAD");
    // Exact UDID lookup.
    assert_eq!(
        select_simulator(&devices, Some("1111-iphone"))
            .unwrap()
            .udid,
        "1111-IPHONE"
    );
    // Case-insensitive name lookup.
    assert_eq!(
        select_simulator(&devices, Some("iphone 16 pro"))
            .unwrap()
            .udid,
        "1111-IPHONE"
    );
    // Unique substring lookup.
    assert_eq!(
        select_simulator(&devices, Some("iPad")).unwrap().udid,
        "2222-IPAD"
    );
    // Missing simulator returns descriptive error.
    assert!(select_simulator(&devices, Some("iPhone 99")).is_err());
}

#[test]
fn resolves_ios_metadata_defaults_and_overrides() {
    let empty = json!({});
    let defaults = resolve_app_config_from_metadata(&empty, "my_app", "demo_bin", "0.2.0", None)
        .expect("default config");
    assert_eq!(defaults.bundle_id, "dev.solor.my-app.demo-bin");
    assert_eq!(defaults.app_name, "demo_bin");
    assert_eq!(defaults.deployment_target, "16.0");
    assert_eq!(defaults.device_families, vec![1, 2]);

    let custom = json!({
        "solor": {
            "ios": {
                "bundle-id": "com.example.glass",
                "app-name": "Liquid & Glass",
                "deployment-target": "17.0",
                "device-family": ["ipad", "iphone"],
                "background-modes": ["audio", "remote-notification", "audio"],
                "url-schemes": ["SolorApp", "solorapp", "my-scheme+1"]
            }
        }
    });
    let resolved = resolve_app_config_from_metadata(&custom, "my_app", "demo_bin", "1.0.0", None)
        .expect("custom config");
    assert_eq!(resolved.bundle_id, "com.example.glass");
    assert_eq!(resolved.app_name, "Liquid & Glass");
    assert_eq!(resolved.deployment_target, "17.0");
    assert_eq!(resolved.device_families, vec![2, 1]);
    assert_eq!(
        resolved.background_modes,
        vec!["audio", "remote-notification"]
    );
    assert_eq!(resolved.url_schemes, vec!["solorapp", "my-scheme+1"]);

    // Reject invalid background modes or URL schemes.
    let bad_mode = json!({ "solor": { "ios": { "background-modes": ["Audio Play"] } } });
    assert!(resolve_app_config_from_metadata(&bad_mode, "my_app", "demo", "1.0.0", None).is_err());
    let bad_scheme = json!({ "solor": { "ios": { "url-schemes": ["123invalid"] } } });
    assert!(
        resolve_app_config_from_metadata(&bad_scheme, "my_app", "demo", "1.0.0", None).is_err()
    );

    // CLI override wins over Cargo.toml metadata.
    let overridden = resolve_app_config_from_metadata(
        &custom,
        "my_app",
        "demo_bin",
        "1.0.0",
        Some("com.override.app"),
    )
    .expect("override");
    assert_eq!(overridden.bundle_id, "com.override.app");

    // Reject malformed bundle IDs.
    assert!(
        resolve_app_config_from_metadata(&empty, "my_app", "demo", "1.0.0", Some("notabundleid"))
            .is_err()
    );
}

#[test]
fn renders_info_plist_and_writes_app_bundle() {
    let config = IosAppConfig {
        bundle_id: "com.example.solor".into(),
        app_name: "Solor <Demo> & Co".into(),
        executable: "demo".into(),
        version: "0.1.0".into(),
        deployment_target: "16.0".into(),
        device_families: vec![1, 2],
        orientations: vec!["UIInterfaceOrientationPortrait".into()],
        background_modes: vec!["audio".into()],
        url_schemes: vec!["solor".into()],
    };
    let plist = render_info_plist(&config);
    assert!(plist.contains("<string>Solor &lt;Demo&gt; &amp; Co</string>"));
    assert!(plist.contains("<string>com.example.solor</string>"));
    assert!(plist.contains("<key>UIApplicationSceneManifest</key>"));
    assert!(plist.contains("<string>SolorSceneDelegate</string>"));
    assert!(plist.contains("<key>UILaunchScreen</key>"));
    assert!(plist.contains("<key>UIBackgroundModes</key>"));
    assert!(plist.contains("<string>audio</string>"));
    assert!(plist.contains("<key>CFBundleURLTypes</key>"));
    assert!(plist.contains("<key>CFBundleURLSchemes</key>"));
    assert!(plist.contains("<string>solor</string>"));
    assert!(plist.contains("<integer>1</integer>"));
    assert!(plist.contains("<integer>2</integer>"));

    let temp = tempfile::tempdir().expect("tempdir");
    let fake_bin = temp.path().join("demo");
    fs::write(&fake_bin, b"#!/bin/sh\n").expect("write fake bin");
    let bundle = temp.path().join("SolorDemo.app");
    write_app_bundle(&bundle, &fake_bin, &config).expect("write app bundle");

    assert!(bundle.join("Info.plist").is_file());
    assert_eq!(fs::read(bundle.join("PkgInfo")).unwrap(), b"APPL????");
    assert!(bundle.join("demo").is_file());

    #[cfg(target_os = "macos")]
    {
        let ipa = temp.path().join("SolorDemo.ipa");
        package_ipa(&bundle, &ipa).expect("package .ipa via ditto");
        assert!(ipa.is_file());
        assert!(fs::metadata(&ipa).unwrap().len() > 0);
    }
}

#[test]
fn parses_and_selects_physical_devices_from_devicectl_json() {
    let raw = br#"{
      "result": {
        "devices": [
          {
            "identifier": "CORE-SIM-1",
            "properties": {
              "hardware": {
                "reality": "simulated",
                "platform": "iOS",
                "udid": "SIM-UDID-1",
                "marketingName": "iPhone 16"
              }
            }
          },
          {
            "identifier": "CORE-PHYS-1",
            "properties": {
              "device": { "name": "Alice iPhone" },
              "hardware": {
                "reality": "physical",
                "platform": "iOS",
                "udid": "00008140-AAA",
                "marketingName": "iPhone 16 Pro"
              },
              "connection": { "tunnelState": "connected" }
            }
          },
          {
            "identifier": "CORE-PHYS-2",
            "deviceProperties": { "name": "Work iPad" },
            "hardwareProperties": {
              "reality": "physical",
              "platform": "iOS",
              "udid": "00008140-BBB",
              "marketingName": "iPad Pro"
            },
            "connectionProperties": { "pairingState": "paired" }
          },
          {
            "identifier": "CORE-WATCH-1",
            "properties": {
              "hardware": {
                "reality": "physical",
                "platform": "watchOS",
                "udid": "WATCH-1"
              }
            }
          }
        ]
      }
    }"#;

    let devices = parse_physical_devices(raw).expect("parse physical devices");
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].name, "Alice iPhone");
    assert_eq!(devices[0].udid, "00008140-AAA");
    assert_eq!(devices[0].state, "connected");
    assert_eq!(devices[1].name, "Work iPad");
    assert_eq!(devices[1].udid, "00008140-BBB");

    assert_eq!(
        select_physical_device(&devices, "00008140-bbb")
            .unwrap()
            .name,
        "Work iPad"
    );
    assert_eq!(
        select_physical_device(&devices, "CORE-PHYS-1")
            .unwrap()
            .name,
        "Alice iPhone"
    );
    assert_eq!(
        select_physical_device(&devices, "Alice").unwrap().udid,
        "00008140-AAA"
    );
    assert!(select_physical_device(&devices, "missing").is_err());
}

#[test]
fn validates_ios_build_destination_and_signing_requirements() {
    assert_eq!(
        effective_destination(Format::App, None, false),
        Destination::Simulator
    );
    assert_eq!(
        effective_destination(Format::App, None, true),
        Destination::Device
    );
    assert_eq!(
        effective_destination(Format::Ipa, None, false),
        Destination::Device
    );

    let temp = tempfile::tempdir().expect("tempdir");
    let profile = temp.path().join("dev.mobileprovision");
    fs::write(&profile, b"fake profile").expect("write profile");

    let base_project = crate::Project {
        package: None,
        bin: None,
        example: None,
        manifest_path: None,
        features: Vec::new(),
        offline: false,
        locked: false,
    };
    let base_opts = crate::BuildOptions {
        project: base_project,
        release: false,
        profile: None,
        renderer: None,
        wasm_bindgen: None,
        split_pages: false,
    };

    // Simulator `.ipa` is rejected.
    let sim_ipa = crate::IosBuild {
        options: base_opts.clone(),
        format: Format::Ipa,
        destination: Some(Destination::Simulator),
        bundle_id: None,
        sign_identity: Some("Apple Development".into()),
        provisioning_profile: Some(profile.clone()),
        entitlements: None,
        out_dir: None,
    };
    assert!(validate_build_options(&sim_ipa).is_err());

    // Unsigned `.ipa` is rejected.
    let unsigned_ipa = crate::IosBuild {
        options: base_opts.clone(),
        format: Format::Ipa,
        destination: Some(Destination::Device),
        bundle_id: None,
        sign_identity: None,
        provisioning_profile: Some(profile.clone()),
        entitlements: None,
        out_dir: None,
    };
    assert!(validate_build_options(&unsigned_ipa).is_err());

    // Signed `.ipa` with existing profile is valid.
    let valid_ipa = crate::IosBuild {
        options: base_opts,
        format: Format::Ipa,
        destination: None,
        bundle_id: None,
        sign_identity: Some("Apple Development".into()),
        provisioning_profile: Some(profile),
        entitlements: None,
        out_dir: None,
    };
    validate_build_options(&valid_ipa).expect("valid signed .ipa config");
}

#[test]
fn synthesizes_entitlements_from_explicit_wildcard_and_dist_profiles() {
    let wildcard_profile = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>AppIDName</key>
  <string>XC Wildcard</string>
  <key>ApplicationIdentifierPrefix</key>
  <array>
    <string>TEAM99ABCD</string>
  </array>
  <key>CreationDate</key>
  <date>2026-01-01T00:00:00Z</date>
  <key>DeveloperCertificates</key>
  <array>
    <data>MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A</data>
  </array>
  <key>Entitlements</key>
  <dict>
    <key>application-identifier</key>
    <string>TEAM99ABCD.*</string>
    <key>com.apple.developer.team-id</key>
    <string>TEAM99ABCD</string>
    <key>get-task-allow</key>
    <true/>
    <key>keychain-access-groups</key>
    <array>
      <string>TEAM99ABCD.*</string>
    </array>
    <key>com.apple.developer.icloud-services</key>
    <array>
      <string>*</string>
    </array>
    <key>com.apple.developer.associated-domains</key>
    <string>*</string>
  </dict>
  <key>TeamIdentifier</key>
  <array>
    <string>TEAM99ABCD</string>
  </array>
</dict>
</plist>"#;

    let xml =
        signing::resolve_signing_entitlements("com.example.notes", Some(wildcard_profile), None)
            .expect("resolve wildcard profile")
            .expect("entitlements generated");
    let parsed = signing::parse_plist_xml(&xml).expect("parse generated xcent");
    let dict = parsed.as_dict().expect("root dict");
    let lookup = |key: &str| dict.iter().find(|(k, _)| k == key).map(|(_, v)| v);

    assert_eq!(
        lookup("application-identifier").and_then(signing::PlistValue::as_str),
        Some("TEAM99ABCD.com.example.notes")
    );
    assert_eq!(
        lookup("com.apple.developer.team-id").and_then(signing::PlistValue::as_str),
        Some("TEAM99ABCD")
    );
    assert_eq!(
        lookup("get-task-allow").and_then(signing::PlistValue::as_bool),
        Some(true)
    );
    let groups = lookup("keychain-access-groups")
        .and_then(signing::PlistValue::as_array)
        .expect("keychain-access-groups");
    assert_eq!(
        groups,
        &[signing::PlistValue::String(
            "TEAM99ABCD.com.example.notes".into()
        )]
    );
    // Wildcard profile-only allowlist keys must not leak into Mach-O entitlements.
    assert!(lookup("com.apple.developer.icloud-services").is_none());
    assert!(lookup("com.apple.developer.associated-domains").is_none());

    // Valid subdomain wildcard associated domains in user entitlements must be preserved.
    let valid_applinks = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>com.apple.developer.associated-domains</key>
  <array>
    <string>applinks:*.example.com</string>
    <string>applinks:*.sub.example.com?mode=developer</string>
    <string>webcredentials:example.com</string>
  </array>
</dict>
</plist>"#;
    let merged = signing::resolve_signing_entitlements(
        "com.example.notes",
        Some(wildcard_profile),
        Some(valid_applinks),
    )
    .expect("valid subdomain wildcard associated domains must succeed")
    .expect("entitlements generated");
    let merged_parsed = signing::parse_plist_xml(&merged).expect("parse merged xcent");
    let merged_dict = merged_parsed.as_dict().unwrap();
    let domains = merged_dict
        .iter()
        .find(|(k, _)| k == "com.apple.developer.associated-domains")
        .and_then(|(_, v)| v.as_array())
        .expect("associated-domains preserved");
    assert_eq!(domains.len(), 3);

    // Invalid associated-domain wildcards (bare *, applinks:*, *.com, mid-label *) must still fail.
    for bad in [
        "*",
        "applinks:*",
        "applinks:*.com",
        "applinks:sub.*.example.com",
        "*:example.com",
    ] {
        let bad_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>com.apple.developer.associated-domains</key>
  <array><string>{bad}</string></array>
</dict>
</plist>"#
        );
        assert!(
            signing::resolve_signing_entitlements(
                "com.example.notes",
                Some(wildcard_profile),
                Some(&bad_xml),
            )
            .is_err(),
            "invalid associated domain `{bad}` must be rejected"
        );
    }

    // Distribution profile with explicit App ID and `beta-reports-active`.
    let dist_profile = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>ApplicationIdentifierPrefix</key>
  <array><string>DIST88XYZW</string></array>
  <key>Entitlements</key>
  <dict>
    <key>application-identifier</key>
    <string>DIST88XYZW.com.example.notes</string>
    <key>com.apple.developer.team-id</key>
    <string>DIST88XYZW</string>
    <key>get-task-allow</key>
    <false/>
    <key>beta-reports-active</key>
    <true/>
  </dict>
</dict>
</plist>"#;
    let dist_xml =
        signing::resolve_signing_entitlements("com.example.notes", Some(dist_profile), None)
            .expect("resolve dist profile")
            .expect("dist entitlements");
    let dist_parsed = signing::parse_plist_xml(&dist_xml).expect("parse dist xcent");
    let dist_dict = dist_parsed.as_dict().unwrap();
    let dist_get = |key: &str| dist_dict.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    assert_eq!(
        dist_get("get-task-allow").and_then(signing::PlistValue::as_bool),
        Some(false)
    );
    assert_eq!(
        dist_get("beta-reports-active").and_then(signing::PlistValue::as_bool),
        Some(true)
    );

    // Mismatched bundle-id against explicit profile fails with actionable message.
    let mismatch =
        signing::resolve_signing_entitlements("dev.solor.default-app", Some(dist_profile), None)
            .expect_err("bundle-id mismatch must fail");
    assert!(
        mismatch.to_string().contains("com.example.notes"),
        "unexpected error: {mismatch:#}"
    );
}

#[test]
fn merges_custom_entitlements_and_expands_xcode_prefix_variables() {
    let profile = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>ApplicationIdentifierPrefix</key>
  <array><string>TEAM99ABCD</string></array>
  <key>TeamIdentifier</key>
  <array><string>TEAM99ABCD</string></array>
  <key>Entitlements</key>
  <dict>
    <key>application-identifier</key>
    <string>TEAM99ABCD.com.example.*</string>
    <key>com.apple.developer.team-id</key>
    <string>TEAM99ABCD</string>
    <key>get-task-allow</key>
    <true/>
    <key>keychain-access-groups</key>
    <array><string>TEAM99ABCD.*</string></array>
  </dict>
</dict>
</plist>"#;

    let custom_ent = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>aps-environment</key>
  <string>development</string>
  <key>com.apple.security.application-groups</key>
  <array>
    <string>group.$(CFBundleIdentifier)</string>
  </array>
  <key>keychain-access-groups</key>
  <array>
    <string>$(AppIdentifierPrefix)$(CFBundleIdentifier)</string>
    <string>$(TeamIdentifierPrefix)shared.keychain</string>
  </array>
</dict>
</plist>"#;

    let merged_xml = signing::resolve_signing_entitlements(
        "com.example.reader",
        Some(profile),
        Some(custom_ent),
    )
    .expect("merge custom entitlements")
    .expect("merged xml");
    let parsed = signing::parse_plist_xml(&merged_xml).expect("parse merged");
    let dict = parsed.as_dict().unwrap();
    let lookup = |key: &str| dict.iter().find(|(k, _)| k == key).map(|(_, v)| v);

    assert_eq!(
        lookup("application-identifier").and_then(signing::PlistValue::as_str),
        Some("TEAM99ABCD.com.example.reader")
    );
    assert_eq!(
        lookup("com.apple.developer.team-id").and_then(signing::PlistValue::as_str),
        Some("TEAM99ABCD")
    );
    assert_eq!(
        lookup("aps-environment").and_then(signing::PlistValue::as_str),
        Some("development")
    );
    assert_eq!(
        lookup("com.apple.security.application-groups").and_then(signing::PlistValue::as_array),
        Some(
            [signing::PlistValue::String(
                "group.com.example.reader".into()
            )]
            .as_slice()
        )
    );
    assert_eq!(
        lookup("keychain-access-groups").and_then(signing::PlistValue::as_array),
        Some(
            [
                signing::PlistValue::String("TEAM99ABCD.com.example.reader".into()),
                signing::PlistValue::String("TEAM99ABCD.shared.keychain".into()),
            ]
            .as_slice()
        )
    );

    // Wildcard `*` left in custom app entitlements is rejected per TN2319.
    let bad_wildcard = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>com.apple.security.application-groups</key>
  <array><string>group.com.example.*</string></array>
</dict></plist>"#;
    assert!(
        signing::resolve_signing_entitlements(
            "com.example.reader",
            Some(profile),
            Some(bad_wildcard),
        )
        .is_err()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn codesigns_arm64_ios_bundle_with_cms_profile_and_verifies_macho_entitlements() {
    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "iphoneos", "--show-sdk-path"])
        .output()
        .expect("run xcrun --sdk iphoneos");
    assert!(sdk_out.status.success(), "iphoneos SDK unavailable");
    let sdk_path = String::from_utf8_lossy(&sdk_out.stdout).trim().to_owned();

    let temp = tempfile::tempdir().expect("tempdir");
    let c_src = temp.path().join("main.c");
    fs::write(&c_src, "int main(void) { return 0; }\n").expect("write main.c");
    let mach_bin = temp.path().join("signtest");
    let clang_status = Command::new("clang")
        .args([
            "-arch",
            "arm64",
            "-isysroot",
            &sdk_path,
            "-miphoneos-version-min=16.0",
        ])
        .arg(&c_src)
        .arg("-o")
        .arg(&mach_bin)
        .status()
        .expect("compile arm64 ios binary");
    assert!(clang_status.success(), "clang arm64 compile failed");

    // Wrap a real provisioning profile plist inside a DER CMS SignedData container.
    let profile_plist = temp.path().join("profile.plist");
    fs::write(
        &profile_plist,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>ApplicationIdentifierPrefix</key>
  <array><string>TEAM99ABCD</string></array>
  <key>CreationDate</key>
  <date>2026-01-01T00:00:00Z</date>
  <key>TeamIdentifier</key>
  <array><string>TEAM99ABCD</string></array>
  <key>Entitlements</key>
  <dict>
    <key>application-identifier</key>
    <string>TEAM99ABCD.*</string>
    <key>com.apple.developer.team-id</key>
    <string>TEAM99ABCD</string>
    <key>get-task-allow</key>
    <true/>
    <key>keychain-access-groups</key>
    <array><string>TEAM99ABCD.*</string></array>
  </dict>
</dict>
</plist>"#,
    )
    .expect("write profile plist");

    let key_pem = temp.path().join("signer.key");
    let cert_pem = temp.path().join("signer.crt");
    let cms_profile = temp.path().join("dev.mobileprovision");
    assert!(
        Command::new("/usr/bin/openssl")
            .args(["req", "-x509", "-newkey", "rsa:2048", "-keyout"])
            .arg(&key_pem)
            .arg("-out")
            .arg(&cert_pem)
            .args([
                "-days",
                "1",
                "-nodes",
                "-subj",
                "/CN=SolorTestProfileSigner"
            ])
            .output()
            .expect("openssl req")
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/openssl")
            .args(["cms", "-sign", "-signer"])
            .arg(&cert_pem)
            .arg("-inkey")
            .arg(&key_pem)
            .arg("-in")
            .arg(&profile_plist)
            .arg("-out")
            .arg(&cms_profile)
            .args(["-outform", "DER", "-nodetach", "-binary"])
            .output()
            .expect("openssl cms -sign")
            .status
            .success()
    );

    let config = IosAppConfig {
        bundle_id: "com.example.signtest".into(),
        app_name: "SignTest".into(),
        executable: "signtest".into(),
        version: "0.1.0".into(),
        deployment_target: "16.0".into(),
        device_families: vec![1, 2],
        orientations: vec!["UIInterfaceOrientationPortrait".into()],
        background_modes: Vec::new(),
        url_schemes: Vec::new(),
    };
    let bundle_dir = temp.path().join("SignTest.app");
    write_app_bundle(&bundle_dir, &mach_bin, &config).expect("write app bundle");
    embed_provisioning_profile(&bundle_dir, &cms_profile).expect("embed profile");

    // 1. Sign without `--entitlements`: profile entitlements must be synthesized and embedded.
    codesign_app_bundle(
        &bundle_dir,
        &config.bundle_id,
        "-",
        Some(&cms_profile),
        None,
    )
    .expect("codesign bundle from profile");

    let verify = Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&bundle_dir)
        .output()
        .expect("codesign --verify");
    assert!(
        verify.status.success(),
        "codesign verify failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );

    let dump = Command::new("codesign")
        .args(["-d", "--entitlements", "-", "--xml"])
        .arg(&bundle_dir)
        .output()
        .expect("codesign -d --entitlements -");
    assert!(dump.status.success());
    let dumped_xml = String::from_utf8(dump.stdout).expect("utf8 entitlements dump");
    let dumped = signing::parse_plist_xml(&dumped_xml).expect("parse dumped entitlements");
    let dict = dumped.as_dict().expect("dumped dict");
    let lookup = |key: &str| dict.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    assert_eq!(
        lookup("application-identifier").and_then(signing::PlistValue::as_str),
        Some("TEAM99ABCD.com.example.signtest")
    );
    assert_eq!(
        lookup("com.apple.developer.team-id").and_then(signing::PlistValue::as_str),
        Some("TEAM99ABCD")
    );
    assert_eq!(
        lookup("get-task-allow").and_then(signing::PlistValue::as_bool),
        Some(true)
    );

    // 2. Re-sign with an app-specific `--entitlements` file and confirm both profile identity
    //    and custom capabilities are present in the Mach-O signature.
    let custom_ent_path = temp.path().join("App.entitlements");
    fs::write(
        &custom_ent_path,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>aps-environment</key>
  <string>development</string>
  <key>com.apple.security.application-groups</key>
  <array><string>group.$(CFBundleIdentifier)</string></array>
</dict></plist>"#,
    )
    .expect("write custom entitlements");
    codesign_app_bundle(
        &bundle_dir,
        &config.bundle_id,
        "-",
        Some(&cms_profile),
        Some(&custom_ent_path),
    )
    .expect("codesign bundle with custom entitlements");

    let dump2 = Command::new("codesign")
        .args(["-d", "--entitlements", "-", "--xml"])
        .arg(&bundle_dir)
        .output()
        .expect("codesign -d custom");
    assert!(dump2.status.success());
    let dumped2 =
        signing::parse_plist_xml(&String::from_utf8(dump2.stdout).unwrap()).expect("parse dump2");
    let dict2 = dumped2.as_dict().unwrap();
    let lookup2 = |key: &str| dict2.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    assert_eq!(
        lookup2("application-identifier").and_then(signing::PlistValue::as_str),
        Some("TEAM99ABCD.com.example.signtest")
    );
    assert_eq!(
        lookup2("aps-environment").and_then(signing::PlistValue::as_str),
        Some("development")
    );
    assert_eq!(
        lookup2("com.apple.security.application-groups").and_then(signing::PlistValue::as_array),
        Some(
            [signing::PlistValue::String(
                "group.com.example.signtest".into()
            )]
            .as_slice()
        )
    );
}
