//! The theme of the window around the web app (THM-3): its title bar, and what shows in it until
//! the page is there. The web app decides which one, see `web/src/theme.svelte.ts`.
//!
//! The app remembers the choice too. The web app can only tell it once the window is there, so the
//! wrong theme would show for a moment at every launch (THM-5).

use serde::Deserialize;
use tauri::window::Color;
use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::{MAIN, memory};

/// What the choice is remembered under.
const NAME: &str = "theme";

/// What the user has chosen. The service has the same ones in `src/models.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Dark,
    Light,
}

impl Theme {
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Anything that is not a theme counts as the default (THM-1).
    fn read(name: &str) -> Self {
        let themes = [Self::Dark, Self::Light];
        let theme = themes.into_iter().find(|theme| theme.name() == name.trim());
        theme.unwrap_or(Self::System)
    }

    /// What Tauri calls it. Without one, a window follows the system (THM-2).
    pub fn of_window(self) -> Option<tauri::Theme> {
        match self {
            Self::System => None,
            Self::Dark => Some(tauri::Theme::Dark),
            Self::Light => Some(tauri::Theme::Light),
        }
    }
}

/// What the web view shows for an empty page.
fn background(theme: tauri::Theme) -> Color {
    match theme {
        tauri::Theme::Dark if cfg!(target_os = "macos") => Color(0x1e, 0x1e, 0x1e, 0xff),
        tauri::Theme::Dark => Color(0x12, 0x12, 0x12, 0xff),
        _ => Color(0xff, 0xff, 0xff, 0xff),
    }
}

/// The last choice on this device (THM-4). It is there before the web app and the service are.
pub fn last(app: &AppHandle) -> Theme {
    let name = memory::recall(app, NAME);
    name.map_or(Theme::System, |name| Theme::read(&name))
}

/// Opens the main window with a page, but does not show it yet. By then, it has the right colors.
pub fn open_main(app: &AppHandle, page: WebviewUrl) -> tauri::Result<WebviewWindow> {
    let windows = &app.config().app.windows;
    let config = windows.iter().find(|window| window.label == MAIN);
    let mut config = config.expect("tauri.conf.json has the main window").clone();
    config.url = page;
    let window = WebviewWindowBuilder::from_config(app, &config)?
        .theme(last(app).of_window())
        .visible(false)
        .build()?;
    paint(&window)?;
    Ok(window)
}

/// Gives the window the background of its theme. Call this again whenever that changes.
pub fn paint(window: &WebviewWindow) -> tauri::Result<()> {
    window.set_background_color(Some(background(window.theme()?)))
}

/// Changes the window to the theme that the web app has now, and remembers it.
#[tauri::command]
pub fn set_theme(app: AppHandle, window: WebviewWindow, theme: Theme) -> Result<(), String> {
    let change = || {
        window.set_theme(theme.of_window())?;
        paint(&window)?;
        memory::remember(&app, NAME, theme.name())
    };
    change().map_err(|error: tauri::Error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_is_read_as_it_was_written() {
        for theme in [Theme::System, Theme::Dark, Theme::Light] {
            assert_eq!(Theme::read(theme.name()), theme);
        }
        // Someone may have edited the file.
        assert_eq!(Theme::read("dark\n"), Theme::Dark);
        for name in ["", "Dark", "sepia"] {
            assert_eq!(Theme::read(name), Theme::System, "{name}");
        }
    }
}
