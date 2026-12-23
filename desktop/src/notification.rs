//! Notifications of the system, because the window has none of its own (PLT-1). The web app
//! decides when to show one, and what it says.

use std::thread;

use notify_rust::{Notification, NotificationResponse};
use tauri::ipc::Channel;
use tauri::{Manager, WebviewWindow};

/// Shows a notification. If the user clicks it, this brings the window to the front, and then
/// tells the web app.
#[tauri::command]
pub fn notify(
    window: WebviewWindow,
    title: &str,
    body: &str,
    is_silent: bool,
    on_click: Channel<()>,
) {
    let mut notification = Notification::new();
    notification.summary(title).body(body);
    // Without a name, there is no sound.
    if !is_silent {
        notification.sound_name("Default");
    }
    let identifier = &window.config().identifier;
    // This only fails if it is set already, or if there is no bundle.
    #[cfg(target_os = "macos")]
    let _ = notify_rust::set_application(identifier);
    // Windows only knows the app once it is installed.
    #[cfg(windows)]
    if !tauri::is_dev() {
        notification.app_id(identifier);
    }

    // It can take hours until the user does something about it.
    thread::spawn(move || {
        let Ok(shown) = notification.show() else {
            return;
        };
        let _ = shown.wait_for_response(|response: &NotificationResponse| {
            if *response == NotificationResponse::Default {
                // It may be minimized. If any of this fails, the user can do it.
                let _ = window.unminimize();
                let _ = window.set_focus();
                let _ = on_click.send(());
            }
        });
    });
}
