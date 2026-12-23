//! The desktop app: the web app in a window of its own, and the few things that a browser
//! cannot do (ARC-5). It gets the web app from the service, so both are always the same.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod key;
mod link;
mod notification;

use tauri::webview::{PermissionKind, PermissionResponse};

fn main() {
    tauri::Builder::default()
        .manage(key::Watcher::default())
        .invoke_handler(tauri::generate_handler![
            key::check_key,
            key::watch_key,
            link::open_link,
            notification::notify,
        ])
        // The system asks the user, and that is enough. A second question in the window could
        // wait behind another app, where nobody sees it.
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Microphone | PermissionKind::Camera => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .run(tauri::generate_context!())
        .expect("the desktop app cannot start");
}
