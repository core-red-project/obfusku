//! `profile` and `debug`.

use super::support::{bin, write_temp};
use std::io::Write;
use std::process::Stdio;

const PROGRAM: &str = "λsq(n: ⟁): ⟁ → (\n  r ≔ n ✱ n\n  r\n)\nλsum(n: ⟁): ⟁ → (\n  total ≔˚ 0\n  ∀ i ← ⍳(n) {\n    total ⚙︎ total ✚ sq(i)\n  }\n  total\n)\nresult ≔ sum(3)\n❧\n";

fn debug(commands: &str) -> (String, String) {
    let file = write_temp(PROGRAM);
    let mut child = bin()
        .arg("debug")
        .arg(file.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(commands.as_bytes()).unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (text(out.stdout), text(out.stderr))
}

#[test]
fn a_breakpoint_stops_where_locals_and_callers_can_be_read() {
    let (out, err) = debug("b 2\nc\nl\nbt\no\np total\nd 2\nc\n");
    assert_eq!(out.trim(), "5");
    for expected in [
        "sq, line 2: r ≔ n ✱ n",
        "n = 0\n",
        "sq, called from line 8\nsum, called from line 12\n",
    ] {
        assert!(err.contains(expected), "missing {expected:?} in {err}");
    }
    assert!(err.contains("total = 0"), "{err}");
}

#[test]
fn stepping_over_a_call_stays_in_the_caller_and_end_of_input_finishes() {
    let (out, err) = debug("b 8\nc\nd 8\nn\nn\n");
    assert_eq!(out.trim(), "5");
    assert!(!err.contains("sq, line"), "{err}");
}

#[test]
fn a_profile_counts_entries_and_keeps_the_programs_output_apart() {
    let file = write_temp(&PROGRAM.replace("sum(3)", "sum(300000)"));
    let out = bin().arg("profile").arg(file.path()).output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "8999955000050000"
    );
    let report = String::from_utf8_lossy(&out.stderr);
    assert!(report.contains("1  sum"), "{report}");
    assert!(report.contains("r ≔ n ✱ n"), "{report}");
}
