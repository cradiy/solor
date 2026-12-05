use super::{cached_gradles, compile_sdk, find_ndk};
use crate::android::Abi;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[test]
fn finds_newer_gradle_in_wrapper_cache() {
    fn install(cache: &Path, distribution: &str) -> PathBuf {
        let (name, _) = distribution.rsplit_once('-').unwrap();
        let bin = cache.join(distribution).join("hash").join(name).join("bin");
        fs::create_dir_all(&bin).unwrap();
        let launcher = bin.join(if cfg!(windows) {
            "gradle.bat"
        } else {
            "gradle"
        });
        fs::write(&launcher, "").unwrap();
        launcher
    }

    let cache = tempfile::tempdir().unwrap();
    install(cache.path(), "gradle-9.4.0-bin");
    fs::create_dir(cache.path().join("gradle-9.4.1-bin")).unwrap();
    assert!(cached_gradles(cache.path()).is_empty());

    let newest = install(cache.path(), "gradle-10.0.0-bin");
    let expected = install(cache.path(), "gradle-9.5.0-all");
    assert_eq!(cached_gradles(cache.path()), [expected, newest]);
}

#[test]
fn compile_sdk_obeys_target_requested_version_and_host_compatibility() {
    let sdk = tempfile::tempdir().unwrap();
    for version in ["29", "31", "33", "35", "36.1", "37", "38"] {
        let platform = sdk
            .path()
            .join("platforms")
            .join(format!("android-{version}"));
        fs::create_dir_all(&platform).unwrap();
        fs::write(platform.join("android.jar"), "").unwrap();
    }
    assert_eq!(
        compile_sdk(sdk.path(), 36, None).unwrap().to_string(),
        "36.1"
    );
    assert_eq!(compile_sdk(sdk.path(), 28, None).unwrap().to_string(), "33");
    assert_eq!(
        compile_sdk(sdk.path(), 35, Some("37".parse().unwrap()))
            .unwrap()
            .to_string(),
        "37"
    );
    assert!(compile_sdk(sdk.path(), 36, Some("36".parse().unwrap())).is_err());
    fs::remove_file(sdk.path().join("platforms/android-36.1/android.jar")).unwrap();
    assert_eq!(compile_sdk(sdk.path(), 36, None).unwrap().to_string(), "37");
    fs::remove_file(sdk.path().join("platforms/android-37/android.jar")).unwrap();
    assert!(compile_sdk(sdk.path(), 36, None).is_err());
}

#[test]
fn selects_latest_ndk_with_linkers_for_every_requested_abi() {
    let root = tempfile::tempdir().unwrap();
    let host = "test-host";
    for (version, abi_count) in [("29.0.0", 1), ("30.0.0", 2), ("31.0.0", 1), ("32.0.0", 0)] {
        let ndk = root.path().join(version);
        let prebuilt = ndk.join("toolchains/llvm/prebuilt").join(host);
        let bin = prebuilt.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(
            ndk.join("source.properties"),
            format!("Pkg.Revision = {version}\n"),
        )
        .unwrap();
        for abi in [Abi::X86_64, Abi::Arm64].into_iter().take(abi_count) {
            fs::create_dir_all(prebuilt.join("sysroot/usr/lib").join(abi.target())).unwrap();
        }
        let tools = [
            "clang",
            "ld.lld",
            "llvm-nm",
            "llvm-strip",
            "x86_64-linux-android24-clang",
            "aarch64-linux-android24-clang",
        ];
        for tool in tools.into_iter().take(4 + abi_count) {
            let suffix = if cfg!(windows) { ".exe" } else { "" };
            fs::write(bin.join(format!("{tool}{suffix}")), "").unwrap();
        }
    }
    let (ndk, _) = find_ndk(root.path(), host, &[Abi::Arm64, Abi::X86_64], 24).unwrap();
    assert_eq!(ndk, root.path().join("30.0.0"));
    let (ndk, _) = find_ndk(root.path(), host, &[Abi::X86_64], 24).unwrap();
    assert_eq!(ndk, root.path().join("31.0.0"));
    assert!(find_ndk(root.path(), host, &[Abi::X86_64], 26).is_none());
}
