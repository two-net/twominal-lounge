//! The desktop app: the web app in a window of its own, and the few things that a browser
//! cannot do (ARC-5). It gets the web app from the service, so both are always the same.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod awake;
#[cfg(target_os = "macos")]
mod capture;
mod key;
mod link;
mod notification;
mod overlay;

use tauri::webview::{PageLoadEvent, PermissionKind, PermissionResponse};
use tauri::{AppHandle, Manager, WindowEvent};

/// The window with the web app, as Tauri calls it.
const MAIN: &str = "main";

fn main() {
    let builder = tauri::Builder::default()
        .manage(key::Watcher::default())
        .manage(overlay::Overlay::default())
        .invoke_handler(tauri::generate_handler![
            key::check_key,
            key::watch_key,
            link::open_link,
            notification::notify,
            overlay::close_overlay,
            overlay::follow_share,
            overlay::open_overlay,
            overlay::set_drawing,
            #[cfg(target_os = "macos")]
            capture::choose_source,
            #[cfg(target_os = "macos")]
            capture::next_picture,
            #[cfg(target_os = "macos")]
            capture::stop_capture,
        ])
        // The share was part of the page that is gone now, and so is everything about it.
        .on_page_load(|webview, load| {
            if webview.label() == MAIN && load.event() == PageLoadEvent::Started {
                end_share(webview.app_handle());
            }
        })
        .on_window_event(|window, event| {
            if window.label() == MAIN && matches!(event, WindowEvent::Destroyed) {
                end_share(window.app_handle());
            }
        })
        // The system asks the user, and that is enough. A second question in the window could
        // wait behind another app, where nobody sees it.
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Microphone | PermissionKind::Camera => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        });
    #[cfg(target_os = "macos")]
    let builder = capture::set_up(builder);
    builder
        .run(tauri::generate_context!())
        .expect("the desktop app cannot start");
}

fn end_share(app: &AppHandle) {
    app.state::<overlay::Overlay>().close();
    #[cfg(target_os = "macos")]
    app.state::<capture::Capture>().stop(app);
}
