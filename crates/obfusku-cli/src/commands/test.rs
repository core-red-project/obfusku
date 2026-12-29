//! `test`: runs a Project's test files (`ADR-030`).
//!
//! **Each test file is its own `obfusku run` process.** A test can call
//! `⌁↯`, loop forever or fill the output pipe; isolating it in a child means
//! one bad test cannot take the others down, and "passes" has one meaning:
//! the program finished without an uncaught exception.

use super::report::usage_error;
use obfusku_cli::project::{load_manifest, matching_files, require_project_entry_point};
use obfusku_cli::report::render::{TestOutcome, tests_json};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output, Stdio};
use std::time::{Duration, Instant};

/// A runaway test must not hang CI; a minute is generous for a program
/// that is only expected to finish.
const DEFAULT_TEST_TIMEOUT_SECS: u64 = 60;
/// Where tests live when the manifest has no `[test] include`.
const DEFAULT_TEST_PATTERN: &str = "tests/**/*.obk";

/// `test [--json] [project]`. With `is_json`, stdout carries only the final
/// object.
pub(super) fn run(args: &[String], is_json: bool) -> ExitCode {
    let target = args
        .get(2)
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    let root = match require_project_entry_point(&target) {
        Ok(entry) => entry.project_root,
        Err(d) => return usage_error(d),
    };
    let manifest = load_manifest(&root).ok();
    let mut patterns = manifest.as_ref().map_or_default(|m| m.test_include.clone());
    if patterns.is_empty() {
        patterns.push(DEFAULT_TEST_PATTERN.to_string());
    }
    let timeout = Duration::from_secs(
        manifest
            .as_ref()
            .and_then(|m| m.test_timeout_secs)
            .unwrap_or(DEFAULT_TEST_TIMEOUT_SECS),
    );
    let files = matching_files(&root, &patterns);
    if files.is_empty() {
        eprintln!("error: no test files match {}", patterns.join(", "));
        return ExitCode::from(2);
    }
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("error: cannot locate the obfusku executable");
        return ExitCode::from(2);
    };

    let mut outcomes = Vec::with_capacity(files.len());
    for file in &files {
        // `/`-separated on every OS, so output is comparable across them.
        let rel = file
            .strip_prefix(&root)
            .unwrap_or(file)
            .display()
            .to_string()
            .replace('\\', "/");
        let started = Instant::now();
        let finished = run_with_timeout(&exe, file, &root, timeout);
        let ms = started.elapsed().as_millis();
        let is_timed_out = matches!(finished, Ok(None));
        let (is_ok, message) = match finished {
            Ok(Some(o)) if o.status.success() => (true, String::new()),
            Ok(Some(o)) => (false, String::from_utf8_lossy(&o.stderr).into_owned()),
            Ok(None) => (false, format!("timed out after {} s", timeout.as_secs())),
            Err(e) => (false, format!("could not start: {e}")),
        };
        let outcome = TestOutcome {
            file: rel,
            is_ok,
            ms,
            is_timed_out,
            message,
        };
        // Reported as each finishes, so a long run shows progress.
        if !is_json {
            print_outcome(&outcome);
        }
        outcomes.push(outcome);
    }
    let passed = outcomes.iter().filter(|o| o.is_ok).count();
    let failed = outcomes.len() - passed;
    if is_json {
        println!("{}", tests_json(&outcomes));
    } else {
        println!("{passed} passed, {failed} failed");
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// One file's lines in the human report.
fn print_outcome(outcome: &TestOutcome) {
    let status = if outcome.is_ok { "ok  " } else { "FAIL" };
    println!("{status}  {} ({} ms)", outcome.file, outcome.ms);
    for line in outcome.message.lines() {
        println!("      {line}");
    }
}

/// Runs `exe run file` in `root`; `Ok(None)` when the child outlived
/// `timeout` and was killed. Output is drained on threads so a chatty child
/// cannot block on a full pipe and then be mistaken for a hang.
fn run_with_timeout(
    exe: &Path,
    file: &Path,
    root: &Path,
    timeout: Duration,
) -> std::io::Result<Option<Output>> {
    let mut child = Command::new(exe)
        .arg("run")
        .arg(file)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let drain = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = r.read_to_end(&mut buf);
            buf
        })
    };
    let out = child.stdout.take().map(|r| drain(Box::new(r)));
    let err = child.stderr.take().map(|r| drain(Box::new(r)));
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let join = |h: Option<std::thread::JoinHandle<Vec<u8>>>| {
        h.and_then(|h| h.join().ok()).unwrap_or_default()
    };
    let (stdout, stderr) = (join(out), join(err));
    Ok(status.map(|status| Output {
        status,
        stdout,
        stderr,
    }))
}
