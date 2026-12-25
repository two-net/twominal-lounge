//! Runs the checks in `tests/browser` against the service, with a real browser (ACS-1, ACS-2).
//! This needs Node and pnpm, as building the web app does. The first run downloads the browser.

mod service;
mod support;

use std::process::Command;

use futures_util::future::join_all;
use service::Service;
use tokio::task::spawn_blocking;

/// How many checks run at once. Each one has a lounge for itself.
const LOUNGES: usize = 4;

/// The same name as in `tests/browser/lounge.ts`.
const ADMIN: &str = "the_admin";

/// A lounge with an admin, who has to sign up before they are in the list.
async fn lounge(number: usize) -> Service {
    let service = Service::start(&format!("accessibility_{number}"), "").await;
    service.new_user(ADMIN).await;
    let settings = format!("admins = ['{ADMIN}']");
    service.restart_with(&settings).await
}

fn pnpm(args: &[&str], variables: &[(&str, String)]) {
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

#[tokio::test]
async fn everything_outside_the_map_is_accessible() {
    let lounges = join_all((0..LOUNGES).map(lounge)).await;
    let full = Service::start("accessibility_line", "lounge.capacity = 1").await;
    let address = |service: &Service| format!("http://{}", service.address);
    let addresses: Vec<_> = lounges.iter().map(address).collect();
    let variables = [
        ("LOUNGES", addresses.join(" ")),
        ("FULL_LOUNGE", address(&full)),
    ];
    // Not on this thread, because the service needs it to answer.
    let checks = spawn_blocking(move || {
        pnpm(&["install", "--frozen-lockfile"], &[]);
        pnpm(&["exec", "playwright", "install", "chromium"], &[]);
        pnpm(&["exec", "playwright", "test"], &variables);
    });
    checks.await.unwrap();
}
