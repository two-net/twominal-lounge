//! What the app remembers on this device, each in a small file of its own. The web app remembers
//! the same, but it is not there yet when the app opens (THM-4).

use std::fs;
use std::path::PathBuf;

use tauri::{AppHandle, Manager};

fn file(app: &AppHandle, name: &str) -> tauri::Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join(name))
}

/// What the app has remembered under a name. Someone may have edited the file, so it can be
/// anything.
pub fn recall(app: &AppHandle, name: &str) -> Option<String> {
    fs::read_to_string(file(app, name).ok()?).ok()
}

/// Remembers something under a name, instead of what was there before.
pub fn remember(app: &AppHandle, name: &str, value: &str) -> tauri::Result<()> {
    // The web app tells the same at every launch.
    if recall(app, name).as_deref() == Some(value) {
        return Ok(());
    }
    let file = file(app, name)?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(file, value)?;
    Ok(())
}
