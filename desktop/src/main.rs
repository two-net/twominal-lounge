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
mod theme;
mod update;

use tauri::webview::{PageLoadEvent, PermissionKind, PermissionResponse};
use tauri::{AppHandle, Manager, WindowEvent};

/// The window with the web app, as Tauri calls it.
const MAIN: &str = "main";

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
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
            theme::set_theme,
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
            if window.label() != MAIN {
                return;
            }
            match event {
                WindowEvent::Destroyed => end_share(window.app_handle()),
                WindowEvent::ThemeChanged(_) => {
                    if let Some(window) = window.get_webview_window(MAIN) {
                        // The page is in front of it, so this can only show at the next reload.
                        let _ = theme::paint(&window);
                    }
                }
                #[cfg(windows)]
                WindowEvent::Resized(_) => {
                    if let Some(window) = window.get_webview_window(MAIN) {
                        // Without this, the app only takes more power than it has to.
                        let _ = follow_minimizing(&window);
                    }
                }
                _ => {}
            }
        })
        // The system asks the user, and that is enough. A second question in the window could
        // wait behind another app, where nobody sees it.
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Microphone | PermissionKind::Camera => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .setup(|app| {
            // Before the window, because this is asked for as soon as its page loads.
            #[cfg(target_os = "macos")]
            app.manage(capture::Capture::default());
            tauri::async_runtime::spawn(launch(app.handle().clone()));
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the desktop app cannot start");
}

/// Opens the lounge, once the app is the latest version.
async fn launch(app: AppHandle) {
    // While working on the app, it must not be replaced. If this fails, the version that is here
    // still works.
    if !cfg!(debug_assertions) {
        let _ = update::install(&app).await;
    }
    if let Err(error) = open(&app) {
        // Without a window, nobody would know that the app is running.
        eprintln!("the desktop app cannot start: {error}");
        app.exit(1);
    }
}

fn open(app: &AppHandle) -> tauri::Result<()> {
    theme::open_main(app)?;
    #[cfg(target_os = "macos")]
    capture::set_up(app)?;
    Ok(())
}

/// Tells the page whether the window is minimized, so that it stops drawing the map (ANI-7). On
/// Windows, a page cannot find that out by itself. Its voice, chat and notifications go on.
#[cfg(windows)]
fn follow_minimizing(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    let is_visible = !window.is_minimized()?;
    window.with_webview(move |webview| {
        // SAFETY: This runs on the main thread, which the controller belongs to.
        let _ = unsafe { webview.controller().SetIsVisible(is_visible) };
    })
}

fn end_share(app: &AppHandle) {
    app.state::<overlay::Overlay>().close();
    #[cfg(target_os = "macos")]
    app.state::<capture::Capture>().stop(app);
}
