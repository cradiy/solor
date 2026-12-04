use super::{
    shell_quote,
    tools::{output, probe_deadline},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    num::NonZeroU32,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(super) fn device_time(adb: &Path, serial: &str) -> Result<String> {
    let time = output(
        Command::new(adb).args(["-s", serial, "shell", "date", "+%s.%N"]),
        probe_deadline(),
    )
    .context("reading the Android device clock")?;
    ensure!(
        time.split_once('.').is_some_and(|(seconds, fraction)| {
            seconds.parse::<u64>().is_ok()
                && !fraction.is_empty()
                && fraction.len() <= 9
                && fraction.bytes().all(|byte| byte.is_ascii_digit())
        }),
        "invalid Android device timestamp: {time:?}"
    );
    Ok(time)
}

pub(super) fn follow(
    adb: &Path,
    serial: &str,
    application_id: &str,
    start: &Result<String>,
) -> Result<()> {
    let Some(pid) = wait_for_process(adb, serial, application_id, probe_deadline())
        .with_context(|| format!("querying the main process of {application_id} on {serial}"))?
    else {
        report_crashes(adb, serial, application_id, start);
        bail!(
            "Android reported a successful launch, but the main process of {application_id} was not found on {serial}"
        );
    };
    eprintln!("Following Android logs for {application_id} (PID {pid}). Press Ctrl+C to stop.");
    let status = Command::new(adb)
        .args(["-s", serial, "logcat", &format!("--pid={pid}")])
        .stdin(Stdio::null())
        .status()
        .context("starting Android logcat")?;
    ensure!(status.success(), "Android logcat exited with {status}");
    Ok(())
}

fn wait_for_process(
    adb: &Path,
    serial: &str,
    application_id: &str,
    deadline: Instant,
) -> Result<Option<NonZeroU32>> {
    // Only pidof's no-match exit status becomes an empty successful response.
    // ADB transport errors and other shell failures keep their original status.
    let command = format!(
        "pidof -s {} || {{ status=$?; [ \"$status\" -eq 1 ] || exit \"$status\"; }}",
        shell_quote(application_id)
    );
    let mut waiting = false;
    while Instant::now() < deadline {
        let reply = output(
            Command::new(adb).args(["-s", serial, "shell", &command]),
            deadline,
        )?;
        if !reply.is_empty() {
            let pid = reply.parse().with_context(|| {
                format!("invalid Android process ID for {application_id}: {reply:?}")
            })?;
            return Ok(Some(pid));
        }
        if !waiting {
            eprintln!("Waiting for the Android process of {application_id} on {serial}…");
            waiting = true;
        }
        thread::sleep(
            Duration::from_millis(150).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
    Ok(None)
}

pub(super) fn report_crashes(
    adb: &Path,
    serial: &str,
    application_id: &str,
    start: &Result<String>,
) {
    let time = match start {
        Ok(time) => time,
        Err(error) => {
            eprintln!("Could not read startup crash logs: {error:#}");
            return;
        }
    };
    match output(
        Command::new(adb).args([
            "-s",
            serial,
            "logcat",
            "-b",
            "crash",
            "-d",
            "-T",
            time,
            "-v",
            "brief",
            "-s",
            "AndroidRuntime",
            "DEBUG",
        ]),
        probe_deadline(),
    ) {
        Ok(buffer) => {
            let crashes = app_crashes(&buffer, application_id);
            if crashes.is_empty() {
                eprintln!("No crash records for {application_id} were found since launch.");
            } else {
                eprintln!("Android crash records for {application_id}:\n{crashes}");
            }
        }
        Err(error) => eprintln!("Could not read startup crash logs: {error:#}"),
    }
}

fn app_crashes(buffer: &str, application_id: &str) -> String {
    let sources: HashSet<_> = buffer
        .lines()
        .filter_map(brief_record)
        .filter_map(|(tag, pid, message)| {
            let process = match tag {
                "AndroidRuntime" => message.strip_prefix("Process: ")?.split_once(", PID: ")?.0,
                "DEBUG" => message.split_once(">>> ")?.1.split_once(" <<<")?.0,
                _ => return None,
            };
            let package = process
                .split_once(':')
                .map_or(process, |(package, _)| package);
            (package == application_id).then_some((tag, pid))
        })
        .collect();

    let mut report = String::new();
    for line in buffer.lines() {
        if brief_record(line).is_some_and(|(tag, pid, _)| sources.contains(&(tag, pid))) {
            report.push_str(line);
            report.push('\n');
        }
    }
    report
}

fn brief_record(line: &str) -> Option<(&str, NonZeroU32, &str)> {
    let (header, message) = line.split_once("):")?;
    let (prefix, pid) = header.rsplit_once('(')?;
    let (_, tag) = prefix.split_once('/')?;
    Some((tag.trim(), pid.trim().parse().ok()?, message.trim_start()))
}

#[cfg(all(test, unix))]
#[path = "../../tests/unit/android_logs.rs"]
mod tests;
