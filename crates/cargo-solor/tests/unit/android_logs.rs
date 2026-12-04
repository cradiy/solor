use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

fn write_executable(path: &Path, body: &str) -> Result<()> {
    fs::write(path, format!("#!/bin/sh\n{body}"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[test]
fn follows_the_resolved_process_and_uid_when_the_pid_appears() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let adb = dir.path().join("adb");
    write_executable(
        &adb,
        r#"
cd "${0%/*}" || exit 2
[ "$1 $2 $3" = "-s emulator-test shell" ] || exit 2
shift 3
case "$*" in
    "cmd package resolve-activity --user current -n 'dev.example.app/.Entry'")
        printf 'ActivityInfo:\n  name=dev.example.app.Entry\n  packageName=dev.example.app\n'
        printf '  processName=dev.example.app:startup\n'
        printf '  taskAffinity=dev.example.app targetActivity=dev.example.app.Main persistableMode=PERSIST_ROOT_ONLY\n'
        printf '  ApplicationInfo:\n    processName=dev.example.app\n    uid=10123 flags=0x0\n'
        ;;
    "ps -w -u 10123 -o PID,UID,NAME")
        if [ -f disconnected ]; then
            printf 'adb: device offline\n' >&2
            exit 1
        fi
        printf '  PID    UID NAME\n  201 110123 dev.example.app:startup\n  202 10123 dev.example.app\n'
        printf '  203  10123 dev.example.app:startup2\n'
        if [ -f requested ]; then
            printf ' 4321  10123 dev.example.app:startup\n'
        else
            : > requested
        fi
        ;;
    *) exit 2 ;;
esac
"#,
    )?;
    let process = resolve_activity(
        &adb,
        "emulator-test",
        "'dev.example.app/.Entry'",
        "dev.example.app",
    )?;
    assert_eq!(process.name, "dev.example.app:startup");
    let until = || Instant::now() + Duration::from_secs(3);
    assert_eq!(
        wait_for_process(&adb, "emulator-test", &process, until())?,
        NonZeroU32::new(4321)
    );

    fs::write(dir.path().join("disconnected"), "")?;
    let error = wait_for_process(&adb, "emulator-test", &process, until())
        .expect_err("a transport failure must be reported immediately");
    assert!(error.to_string().contains("device offline"), "{error:#}");
    Ok(())
}

#[test]
fn a_default_activity_process_ignores_the_nested_application_process() -> Result<()> {
    let info = "priority=0 match=0x0\nActivityInfo:\n  name=dev.example.app.Main\n  packageName=dev.example.app\n  ApplicationInfo:\n    processName=com.example.shared\n    uid=110123 flags=0x0";
    let process = activity_process(info, "dev.example.app")?;
    assert_eq!(
        process,
        ActivityProcess {
            name: "dev.example.app".to_owned(),
            uid: 110_123,
        }
    );
    assert!(activity_process(info, "dev.example.other").is_err());
    assert!(activity_process("No activity found", "dev.example.app").is_err());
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
    let report = app_crashes(buffer, "dev.example.app", None);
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
    assert!(app_crashes(buffer, "dev.example.app.beta", None).is_empty());
}

#[test]
fn crash_excerpt_finds_the_resolved_global_process_name() {
    let buffer = "E/AndroidRuntime(  100): Process: com.example.shared, PID: 100\nE/AndroidRuntime(  100): java.lang.Error: startup failed\nE/AndroidRuntime(  101): Process: com.example.shared.next, PID: 101";
    let report = app_crashes(buffer, "dev.example.app", Some("com.example.shared"));
    assert!(report.contains("java.lang.Error: startup failed"));
    assert!(!report.contains("shared.next"));
}
