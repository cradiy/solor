//! Android CLI launch and selection through controlled SDK executables.
#![cfg(unix)]

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Output},
};

struct Sdk(tempfile::TempDir);

impl Sdk {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn tool(&self, name: &str, body: &str) {
        let path = self.0.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_solor"));
        command
            .env_clear()
            .env("HOME", self.0.path())
            .env("ANDROID_HOME", self.0.path())
            .env("PATH", self.0.path())
            .current_dir(self.0.path());
        command
    }
}

#[test]
fn android_build_rejects_incomplete_distribution_options_before_tool_discovery() {
    let sdk = Sdk::new();
    for (args, expected) in [
        (
            &["--format", "aab"][..],
            "Android App Bundles require --release",
        ),
        (
            &["--keystore", "upload.p12", "--key-alias", "upload"][..],
            "--release",
        ),
        (
            &["--release", "--keystore", "upload.p12"][..],
            "--key-alias",
        ),
    ] {
        let mut command = vec!["build", "android"];
        command.extend_from_slice(args);
        let output = sdk.run(&command);
        assert!(!output.status.success());
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}

#[test]
fn android_cli_starts_and_reuses_the_requested_avd() {
    let sdk = Sdk::new();
    sdk.tool(
        ".android/bin/android-cli",
        r#"
shift 3
case "$*" in
    "list --long")
        printf 'AVD ID   AVD Name    API Level    Status    Serial\n'
        printf 'Other    Other VM    android-37   Online    emulator-5554\n'
        if [ -f started ]; then
            printf 'Pixel    Pixel 10    android-37   Online    emulator-5556\n'
        else
            printf 'Pixel    Pixel 10    android-37   Offline\n'
        fi
        ;;
    "start --headless Pixel")
        [ ! -e started ]
        : > started
        ;;
    *) exit 1 ;;
esac
"#,
    );
    sdk.tool(
        "platform-tools/adb",
        r#"
case "$*" in
    "devices -l")
        printf 'List of devices attached\nemulator-5554 device model:Other\n'
        if [ -f started ]; then printf 'emulator-5556 device model:Test_Phone\n'; fi
        ;;
    "-s emulator-5554 emu avd name") printf 'Other\r\nOK\r\n' ;;
    "-s emulator-5556 emu avd name") printf 'Pixel\r\nOK\r\n' ;;
    "-s emulator-5556 shell getprop sys.boot_completed")
        if [ -f polled ]; then
            printf '1\n'
        else
            : > polled
            printf '0\n'
        fi
        ;;
    "-s emulator-5556 shell getprop ro.product.cpu.abilist") printf 'x86_64,arm64-v8a\n' ;;
    *) exit 1 ;;
esac
"#,
    );
    for expected in ["Starting Pixel", "Reusing Pixel (emulator-5556)"] {
        let output = sdk.run(&["android", "start", "Pixel", "--headless"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(stderr.contains(expected), "{stderr}");
        assert_eq!(output.stdout, b"Pixel | emulator-5556 | x86_64,arm64-v8a\n");
    }
}

#[test]
fn emulator_fallback_reports_adb_failures_and_selects_only_a_unique_avd() {
    let sdk = Sdk::new();
    sdk.tool(
        "platform-tools/adb",
        r#"
case "$*" in
    version) printf 'Android Debug Bridge version 1.0.41\n' ;;
    "devices -l")
        printf 'List of devices attached\nserial-1 unauthorized usb:1\nserial-2 no permissions usb:2\n'
        ;;
    *) exit 1 ;;
esac
"#,
    );
    sdk.tool("emulator/emulator", r#"if [ "$*" = '-list-avds' ]; then printf 'Pixel\nTablet\n'; else : > launched; exit 1; fi"#);
    let doctor = sdk.run(&["doctor", "android"]);
    assert!(!doctor.status.success());
    assert!(String::from_utf8_lossy(&doctor.stdout).contains("AVDs  Pixel, Tablet"));
    let devices = sdk.run(&["android", "devices"]);
    assert!(devices.status.success());
    let stdout = String::from_utf8_lossy(&devices.stdout);
    assert!(stdout.contains("unauthorized (allow debugging on the device)"));
    assert!(stdout.contains("no permissions (check USB access)"));
    assert!(stdout.contains("Tablet | stopped"));
    let ambiguous = sdk.run(&["android", "start"]);
    assert!(!ambiguous.status.success());
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("multiple AVDs configured"));
    assert!(!sdk.0.path().join("launched").exists());
    let failed = sdk.run(&["android", "start", "Pixel"]);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("before Pixel connected"));
    assert!(sdk.0.path().join("launched").exists());
}

#[test]
fn doctor_checks_the_requested_build_targets_without_requiring_device_tools() {
    let host = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "x86_64" | "aarch64") => "darwin-x86_64",
        _ => return,
    };
    let sdk = Sdk::new();
    sdk.tool("jdk/bin/java", "exit 0");
    sdk.tool("jdk/bin/javac", "printf 'javac 21.0.4\\n'");
    sdk.tool("gradle", "printf 'Gradle 9.5.0\\n'");
    sdk.tool("rustc", "printf 'rust-libs/%s\\n' \"$4\"");
    sdk.tool("platforms/android-36/android.jar", "");
    let ndk = "ndk/30.0.0";
    let llvm = format!("{ndk}/toolchains/llvm/prebuilt/{host}");
    for tool in ["clang", "ld.lld", "llvm-nm", "llvm-strip"] {
        sdk.tool(&format!("{llvm}/bin/{tool}"), "");
    }
    fs::write(
        sdk.0.path().join(ndk).join("source.properties"),
        "Pkg.Revision = 30.0.0",
    )
    .unwrap();
    for target in ["x86_64-linux-android", "aarch64-linux-android"] {
        sdk.tool(&format!("{llvm}/bin/{target}26-clang"), "");
        fs::create_dir_all(
            sdk.0
                .path()
                .join(format!("{llvm}/sysroot/usr/lib/{target}")),
        )
        .unwrap();
    }
    sdk.tool("rust-libs/x86_64-linux-android/libstd-test.rlib", "");
    let doctor = || {
        sdk.command()
            .env("JAVA_HOME", sdk.0.path().join("jdk"))
            .args(["doctor", "android", "--abi", "x86_64,arm64-v8a"])
            .output()
            .unwrap()
    };
    let missing = doctor();
    assert!(!missing.status.success());
    let stdout = String::from_utf8_lossy(&missing.stdout);
    assert!(
        stdout.contains("Ready  Rust target x86_64-linux-android"),
        "{stdout}"
    );
    assert!(
        stdout.contains("rustup target add aarch64-linux-android"),
        "{stdout}"
    );

    sdk.tool("rust-libs/aarch64-linux-android/libstd-test.rlib", "");
    let ready = doctor();
    let stdout = String::from_utf8_lossy(&ready.stdout);
    assert!(ready.status.success(), "{stdout}");
    assert!(
        stdout.contains("Ready  NDK for x86_64, arm64-v8a"),
        "{stdout}"
    );
    assert!(stdout.contains("Unavailable  adb"), "{stdout}");

    sdk.tool(
        "gradle",
        "printf 'Gradle cache is read-only\\n' >&2; exit 1",
    );
    let failed_probe = doctor();
    assert!(!failed_probe.status.success());
    let stdout = String::from_utf8_lossy(&failed_probe.stdout);
    assert!(stdout.contains("Gradle cache is read-only"), "{stdout}");
}

#[test]
fn legacy_launch_respects_the_configured_avd_home() {
    let sdk = Sdk::new();
    sdk.tool(".android/bin/android-cli", r#": > used_modern; exit 1"#);
    sdk.tool(
        "emulator/emulator",
        r#"
case "$*" in
    -list-avds) printf 'Local_AVD\n' ;;
    "-avd Local_AVD -no-window")
        : > booting
        while [ ! -f booted ]; do /bin/sleep 0.05; done
        ;;
    *) exit 1 ;;
esac
"#,
    );
    sdk.tool(
        "platform-tools/adb",
        r#"
case "$*" in
    "devices -l")
        printf 'List of devices attached\n'
        if [ -f booting ]; then printf 'emulator-5560 device\n'; fi
        ;;
    "-s emulator-5560 emu avd name") printf 'Local_AVD\nOK\n' ;;
    "-s emulator-5560 shell getprop sys.boot_completed") printf '1\n' ;;
    "-s emulator-5560 shell getprop ro.product.cpu.abilist")
        : > booted
        printf 'arm64-v8a\n'
        ;;
    *) exit 1 ;;
esac
"#,
    );
    let output = sdk
        .command()
        .env("ANDROID_AVD_HOME", sdk.0.path().join("avds"))
        .args(["android", "start", "--headless"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"Local_AVD | emulator-5560 | arm64-v8a\n");
    assert!(!sdk.0.path().join("used_modern").exists());
}
