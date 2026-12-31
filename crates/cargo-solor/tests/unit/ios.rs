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
