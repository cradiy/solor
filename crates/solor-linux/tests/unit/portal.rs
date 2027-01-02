use super::*;
use std::io::ErrorKind;

#[test]
fn launchers_fall_back_on_missing_or_failing_binary() {
    let launchers = [
        LauncherSpec {
            program: "solor-definitely-nonexistent-launcher-bin",
            args: &[],
            max_wait: Duration::from_millis(200),
        },
        LauncherSpec {
            program: "sh",
            args: &["-c", "exit 2"],
            max_wait: Duration::from_millis(200),
        },
        LauncherSpec {
            program: "sh",
            args: &["-c", "test \"$1\" = \"/tmp/sample.txt\"", "--"],
            max_wait: Duration::from_millis(200),
        },
    ];
    run_launchers(&launchers, OsStr::new("/tmp/sample.txt")).expect("third launcher succeeds");
}

#[test]
fn launcher_detaches_without_blocking_when_handler_stays_running() {
    let launchers = [LauncherSpec {
        program: "sh",
        args: &["-c", "sleep 2", "--"],
        max_wait: Duration::from_millis(80),
    }];
    let started = Instant::now();
    run_launchers(&launchers, OsStr::new("/tmp/sample.txt"))
        .expect("long-running launcher detaches");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "launcher should detach promptly rather than waiting for the launched app to exit"
    );
}

#[test]
fn launchers_report_combined_error_when_all_fail() {
    let launchers = [
        LauncherSpec {
            program: "solor-definitely-nonexistent-launcher-bin",
            args: &[],
            max_wait: Duration::from_millis(100),
        },
        LauncherSpec {
            program: "sh",
            args: &["-c", "exit 3"],
            max_wait: Duration::from_millis(100),
        },
    ];
    let err = run_launchers(&launchers, OsStr::new("/tmp/sample.txt"))
        .expect_err("all launchers failing should return an error");
    let msg = err.to_string();
    assert!(
        msg.contains("solor-definitely-nonexistent-launcher-bin"),
        "{msg}"
    );
    assert!(msg.contains("sh"), "{msg}");
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    loop {
        match future.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(out) => return out,
            std::task::Poll::Pending => thread::sleep(Duration::from_millis(5)),
        }
    }
}

#[test]
fn open_file_with_system_rejects_missing_path_immediately() {
    let missing = PathBuf::from("/tmp/solor-nonexistent-path-for-open-test-9f8e7d6c");
    let err = block_on(open_file_with_system(&missing))
        .expect_err("missing path must fail before launching external handlers");
    let io_err = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<std::io::Error>())
        .expect("io error in chain");
    assert_eq!(io_err.kind(), ErrorKind::NotFound);
}
