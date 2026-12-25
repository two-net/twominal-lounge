//! Updates of the desktop app (PLT-1). The interface comes from the service and is always the
//! current one, so this is only for what is in this folder.
//!
//! The list with the latest version is part of each release on GitHub, see
//! `.github/workflows/desktop.yml`. An update only counts if it is signed with our key.

#[cfg(target_os = "macos")]
use std::process::Command;
use std::time::Duration;

use tauri::AppHandle;
use tauri_plugin_updater::{Result, Update, UpdaterExt};

/// How long the lounge waits for the answer whether there is an update. Launching may take 5
/// seconds in all (PRF-6).
const CHECK_TIMEOUT: Duration = Duration::from_secs(3);

/// How long the lounge waits for the update itself. After that, the next launch tries again.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// Looks for a version that is later than this one.
pub async fn find(app: &AppHandle) -> Result<Option<Update>> {
    let updater = app.updater_builder().timeout(CHECK_TIMEOUT).build()?;
    updater.check().await
}

/// Installs an update, and starts it. So this only returns if that did not work.
///
/// This has to come before the lounge opens, because it would end the visit.
pub async fn install(app: &AppHandle, mut update: Update) -> Result<()> {
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    // On Windows, the installer closes this app, and starts the new one by itself.
    update.download_and_install(|_, _| {}, || {}).await?;
    restart(app)
}

/// Starts the version that is installed now.
fn restart(app: &AppHandle) -> ! {
    // Tauri would leave it behind all other windows, as if nothing had happened.
    #[cfg(target_os = "macos")]
    if let Ok(program) = std::env::current_exe()
        // It is in `Contents/MacOS` of the app.
        && let Some(bundle) = program.ancestors().nth(3)
        && let Ok(status) = Command::new("/usr/bin/open").arg("-n").arg(bundle).status()
        && status.success()
    {
        std::process::exit(0);
    }
    app.restart()
}
