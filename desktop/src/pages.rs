//! The pages that are part of this app and not of the web app. They are there even if the service
//! cannot be reached.

use tauri::http::header::CONTENT_TYPE;
use tauri::http::{Request, Response, StatusCode};
use tauri::{UriSchemeContext, Url, Wry};

use crate::motion::{self, ReducedMotion};
use crate::theme::{self, Theme};

/// What their addresses begin with. Tauri lets these pages use the commands of the app, as it does
/// with the web app.
pub const SCHEME: &str = "lounge";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// See [`crate::splash`].
    Splash,
    /// The button to try again (SPL-4).
    Unreachable,
}

impl Page {
    fn path(self) -> &'static str {
        match self {
            Self::Splash => "/splash",
            Self::Unreachable => "/unreachable",
        }
    }

    fn content(self) -> &'static str {
        match self {
            Self::Splash => include_str!("../pages/splash.html"),
            Self::Unreachable => include_str!("../pages/unreachable.html"),
        }
    }

    fn at(path: &str) -> Option<Self> {
        let pages = [Self::Splash, Self::Unreachable];
        pages.into_iter().find(|page| page.path() == path)
    }

    pub fn address(self) -> Url {
        // WebView2 only knows the schemes of the web, so Tauri uses a name for this there.
        let start = if cfg!(windows) {
            format!("http://{SCHEME}.localhost")
        } else {
            format!("{SCHEME}://localhost")
        };
        let address = format!("{start}{}", self.path());
        address.parse().expect("the address is always the same")
    }
}

/// Answers a window that opens one of the pages.
pub fn answer(context: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(page) = Page::at(request.uri().path()) else {
        let mut response = Response::new(Vec::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        return response;
    };
    let app = context.app_handle();
    let version = app.package_info().version.to_string();
    let content = fill(
        page.content(),
        theme::last(app),
        motion::last(app),
        &version,
    );
    let mut response = Response::new(content.into_bytes());
    let kind = "text/html".parse().expect("this is always the same");
    response.headers_mut().insert(CONTENT_TYPE, kind);
    response
}

/// Puts everything into a page that it has to know before it shows, or the wrong theme would show
/// for a moment (THM-5).
fn fill(content: &str, theme: Theme, motion: ReducedMotion, version: &str) -> String {
    let (theme, motion) = (theme.name(), motion.name());
    let start = format!("<html data-theme=\"{theme}\" data-reduced-motion=\"{motion}\"");
    content
        .replacen("<html", &start, 1)
        .replace("{version}", version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_an_address() {
        for page in [Page::Splash, Page::Unreachable] {
            assert_eq!(Page::at(page.address().path()), Some(page));
        }
        for path in ["", "/", "/splash.html", "/../splash"] {
            assert_eq!(Page::at(path), None, "{path}");
        }
    }

    #[test]
    fn a_page_knows_the_theme_the_motion_and_the_version() {
        for page in [Page::Splash, Page::Unreachable] {
            let content = fill(page.content(), Theme::Dark, ReducedMotion::On, "1.2.3");
            let start = r#"<html data-theme="dark" data-reduced-motion="on" lang="en">"#;
            assert!(content.contains(start), "{content}");
            assert!(!content.contains("{version}"), "{content}");
        }
        let splash = fill(
            Page::Splash.content(),
            Theme::System,
            ReducedMotion::Off,
            "1.2.3",
        );
        assert!(splash.contains("Version 1.2.3"), "{splash}");
        // Its name is the one of the app (SVC-5).
        assert!(splash.contains("<h1>Twominal Lounge</h1>"), "{splash}");
    }
}
