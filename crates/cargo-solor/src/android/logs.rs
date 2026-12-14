use super::tools::{output, probe_deadline};
use anyhow::{Context, Result, bail, ensure};
use solor_base::Instant;
use std::{
    collections::HashSet,
    num::NonZeroU32,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ActivityProcess {
    name: String,
    uid: u32,
}

pub(super) fn resolve_activity(
    adb: &Path,
    serial: &str,
    component: &str,
    application_id: &str,
) -> Result<ActivityProcess> {
    let resolve = || {
        let info = output(
            Command::new(adb).args([
                "-s",
                serial,
                "shell",
                "cmd",
                "package",
                "resolve-activity",
                "--user",
                "current",
                "-n",
                component,
            ]),
            probe_deadline(),
        )?;
        activity_process(&info, application_id)
    };
    resolve().with_context(|| format!("resolving the Android activity {component} on {serial}"))
}

fn activity_process(info: &str, application_id: &str) -> Result<ActivityProcess> {
    let mut fields = info
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "ActivityInfo:")
        .skip(1);
    let mut package = None;
    let mut process = None;
    for field in fields
        .by_ref()
        .take_while(|line| *line != "ApplicationInfo:")
    {
        if let Some(value) = field.strip_prefix("packageName=") {
            package = Some(value);
        }
        if let Some(value) = field.strip_prefix("processName=") {
            process = Some(value);
        }
    }
    ensure!(
        package == Some(application_id),
        "package manager did not resolve an activity in {application_id}"
    );
    let uid = fields
        .find_map(|field| field.strip_prefix("uid="))
        .and_then(|field| field.split_ascii_whitespace().next())
        .and_then(|uid| uid.parse().ok())
        .context("the resolved Android activity has no valid application UID")?;
    // ActivityInfo prints the effective process only when it differs from the package.
    let name = process.unwrap_or(application_id).to_owned();
    ensure!(
        !name.is_empty(),
        "the resolved Android activity has an empty process name"
    );
    Ok(ActivityProcess { name, uid })
}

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
    process: &ActivityProcess,
    start: &Result<String>,
) -> Result<()> {
    let name = &process.name;
    let Some(pid) = wait_for_process(adb, serial, process, probe_deadline())
        .with_context(|| format!("querying the Android process {name} on {serial}"))?
    else {
        report_crashes(adb, serial, application_id, Some(process), start);
        bail!(
            "Android reported a successful launch, but the process {name} (UID {}) was not found on {serial}",
            process.uid
        );
    };
    eprintln!("Following Android logs for {name} (PID {pid}). Press Ctrl+C to stop.");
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
    process: &ActivityProcess,
    deadline: Instant,
) -> Result<Option<NonZeroU32>> {
    let uid = process.uid.to_string();
    let mut waiting = false;
    while Instant::now() < deadline {
        let processes = output(
            Command::new(adb).args([
                "-s",
                serial,
                "shell",
                "ps",
                "-w",
                "-u",
                &uid,
                "-o",
                "PID,UID,NAME",
            ]),
            deadline,
        )?;
        if let Some(pid) = matching_pid(&processes, process)? {
            return Ok(Some(pid));
        }
        if !waiting {
            eprintln!("Waiting for Android process {} on {serial}…", process.name);
            waiting = true;
        }
        thread::sleep(
            Duration::from_millis(150).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
    Ok(None)
}

fn matching_pid(processes: &str, process: &ActivityProcess) -> Result<Option<NonZeroU32>> {
    let mut lines = processes.lines();
    ensure!(
        lines
            .next()
            .is_some_and(|line| line.split_ascii_whitespace().eq(["PID", "UID", "NAME"])),
        "unexpected Android process listing"
    );
    let mut found = None;
    for line in lines {
        let mut fields = line.split_ascii_whitespace();
        let (Some(pid), Some(uid), Some(name)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if name == process.name && uid.parse::<u32>().ok() == Some(process.uid) {
            let pid = pid
                .parse()
                .with_context(|| format!("invalid Android process ID: {pid:?}"))?;
            ensure!(
                found.replace(pid).is_none(),
                "multiple Android processes named {name} for UID {uid}"
            );
        }
    }
    Ok(found)
}

pub(super) fn report_crashes(
    adb: &Path,
    serial: &str,
    application_id: &str,
    process: Option<&ActivityProcess>,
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
            let crashes = app_crashes(
                &buffer,
                application_id,
                process.map(|process| process.name.as_str()),
            );
            if crashes.is_empty() {
                eprintln!("No crash records for {application_id} were found since launch.");
            } else {
                eprintln!("Android crash records for {application_id}:\n{crashes}");
            }
        }
        Err(error) => eprintln!("Could not read startup crash logs: {error:#}"),
    }
}

fn app_crashes(buffer: &str, application_id: &str, activity_process: Option<&str>) -> String {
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
            (package == application_id || activity_process == Some(process)).then_some((tag, pid))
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
