//! Builds the web app in `web/`, which `src/web.rs` puts into the program. This
//! needs Node and pnpm, but only here: the finished program needs neither.

use std::env;
use std::path::Path;
use std::process::Command;

/// Everything the web app is built from.
const SOURCES: [&str; 7] = [
    "index.html",
    "overlay.html",
    "package.json",
    "pnpm-lock.yaml",
    "src",
    "tsconfig.json",
    "vite.config.ts",
];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    for source in SOURCES {
        println!("cargo::rerun-if-changed=web/{source}");
    }

    let out = Path::new(&env::var_os("OUT_DIR").unwrap()).join("web");
    pnpm(&["install", "--frozen-lockfile"]);
    pnpm(&[
        "exec",
        "vite",
        "build",
        "--emptyOutDir",
        "--outDir",
        out.to_str().expect("the build folder's path is not UTF-8"),
    ]);
}

fn pnpm(args: &[&str]) {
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
        .current_dir("web")
        // Keeps pnpm from asking questions that nobody would see.
        .env("CI", "true")
        .status()
        .unwrap_or_else(|error| {
            panic!("cannot run pnpm, and building the web app needs Node and pnpm: {error}")
        });
    assert!(status.success(), "`pnpm {}` failed", args.join(" "));
}
