//! The service's log: starts, migrations, errors and what admins do (REL-6,
//! MOD-5). Each entry is one line on standard error that starts with the time.
//!
//! The log must never contain a password, a recovery code, a sign-in token or
//! message text, which also goes for what is in reports:
//!
//! - Write database errors with [`crate::database::reason`], never directly.
//! - Never write anything that a user typed, apart from usernames.
//!
//! One line is not an entry of ours: when the database closes a connection,
//! Toasty's driver prints `connection error: …` itself, without a time or any
//! value. The entry from [`crate::health`] tells more.

use std::io;
use std::panic;

use tracing::Level;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt;
use tracing_subscriber::prelude::*;

/// Starts the log. Call it once, before anything else.
pub fn start() {
    // Fixed here, because the service takes no settings from environment
    // variables (CFG-2). Libraries stay out, since their entries can hold SQL.
    // The exception reports that nobody can connect, for example because too
    // many files are open.
    let entries = Targets::new()
        .with_target("twominal_lounge", Level::INFO)
        .with_target("axum::serve", Level::ERROR);
    let lines = fmt::layer()
        .with_writer(io::stderr)
        .with_ansi(false)
        .with_target(false);
    tracing_subscriber::registry()
        .with(lines.with_filter(entries))
        .init();

    // The message of a panic can quote the value that caused it, so only the
    // place is safe to write down.
    panic::set_hook(Box::new(|panic| match panic.location() {
        Some(place) => tracing::error!("The program has a fault at {place}"),
        None => tracing::error!("The program has a fault"),
    }));
}
