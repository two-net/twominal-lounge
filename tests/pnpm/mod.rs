//! Runs the tools in `tests/browser`, which need Node and pnpm.

use std::process::Command;

/// Runs pnpm, and stops the test if that fails.
pub fn pnpm(args: &[&str], variables: &[(&str, String)]) {
    // On Windows, pnpm is a script, which only the command prompt can start.
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "pnpm"]);
        command
    } else {
        Command::new("pnpm")
    };
    let status = command
        .args(args)
        .current_dir("tests/browser")
        // Keeps pnpm from asking questions that nobody would see.
        .env("CI", "true")
        .envs(variables.iter().map(|(name, value)| (name, value)))
        .status()
        .expect("this test needs Node and pnpm");
    assert!(status.success(), "`pnpm {}` failed", args.join(" "));
}
