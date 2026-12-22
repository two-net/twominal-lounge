//! Checks what gets into the log, and what stays out.

use std::env;
use std::process::Command;

use jiff::Timestamp;
use twominal_lounge::log;

const SECRET: &str = "hunter2";

/// Runs itself a second time as a program with a fault, because a log can only
/// be started once.
#[test]
fn a_fault_and_the_entries_of_libraries_do_not_reveal_values() {
    if env::var_os("HAS_FAULT").is_some() {
        log::start();
        tracing::error!(target: "toasty::query", "{SECRET}");
        tracing::error!(target: "axum::serve::listener", "accept error");
        panic!("{SECRET}");
    }

    let test = "a_fault_and_the_entries_of_libraries_do_not_reveal_values";
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "--nocapture", test])
        .env("HAS_FAULT", "yes")
        .env("RUST_LOG", "trace")
        .output()
        .unwrap();

    let log = String::from_utf8(output.stderr).unwrap();
    let entries: Vec<_> = log
        .lines()
        .map(|line| line.split_once(' ').unwrap())
        .collect();
    for (time, _) in &entries {
        assert!(time.parse::<Timestamp>().is_ok(), "{log}");
    }
    assert_eq!(entries.len(), 2, "{log}");
    assert_eq!(entries[0].1.trim(), "ERROR accept error");
    let fault = "ERROR The program has a fault at tests/log.rs:";
    assert!(entries[1].1.trim().starts_with(fault), "{log}");
}
