use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

fn write_executable(path: &Path, body: &str) -> Result<()> {
    fs::write(path, format!("#!/bin/sh\n{body}"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[test]
fn waits_for_a_late_pid_and_keeps_adb_failures() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let adb = dir.path().join("adb");
    write_executable(
        &adb,
        r#"
cd "${0%/*}" || exit 2
[ "$1 $2 $3" = "-s emulator-test shell" ] || exit 2
if [ -f disconnected ]; then
    printf 'adb: device offline\n' >&2
    exit 1
fi
PATH="$PWD:$PATH" /bin/sh -c "$4"
"#,
    )?;
    write_executable(
        &dir.path().join("pidof"),
        r#"
[ "$1 $2" = "-s dev.example.app" ] || exit 2
if [ -f requested ]; then
    printf '4321\n'
else
    : > requested
    exit 1
fi
"#,
    )?;
    let until = || Instant::now() + Duration::from_secs(3);
    assert_eq!(
        wait_for_process(&adb, "emulator-test", "dev.example.app", until())?,
        NonZeroU32::new(4321)
    );

    fs::write(dir.path().join("disconnected"), "")?;
    let error = wait_for_process(&adb, "emulator-test", "dev.example.app", until())
        .expect_err("a transport failure must be reported immediately");
    assert!(error.to_string().contains("device offline"), "{error:#}");
    Ok(())
}

#[test]
fn crash_excerpt_includes_java_and_native_stacks_for_the_app_only() {
    let buffer = "\
--------- beginning of crash\n\
E/AndroidRuntime(  100): FATAL EXCEPTION: main\n\
E/AndroidRuntime(  100): Process: dev.example.app, PID: 100\n\
E/AndroidRuntime(  101): Process: dev.example.application, PID: 101\n\
E/AndroidRuntime(  100): java.lang.IllegalStateException: startup failed\n\
F/DEBUG   (  200): *** ***\n\
F/DEBUG   (  200): pid: 103, tid: 104, name: render  >>> dev.example.app:render <<<\n\
F/DEBUG   (  201): pid: 105, tid: 105, name: unrelated  >>> dev.other.app <<<\n\
F/DEBUG   (  200):       #00 pc 00000000  libsolor_app.so";
    let report = app_crashes(buffer, "dev.example.app");
    assert_eq!(
        report,
        "\
E/AndroidRuntime(  100): FATAL EXCEPTION: main\n\
E/AndroidRuntime(  100): Process: dev.example.app, PID: 100\n\
E/AndroidRuntime(  100): java.lang.IllegalStateException: startup failed\n\
F/DEBUG   (  200): *** ***\n\
F/DEBUG   (  200): pid: 103, tid: 104, name: render  >>> dev.example.app:render <<<\n\
F/DEBUG   (  200):       #00 pc 00000000  libsolor_app.so\n"
    );
    assert!(app_crashes(buffer, "dev.example.app.beta").is_empty());
}
