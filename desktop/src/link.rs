//! Links in messages (CHT-3). The window only ever shows the lounge, so they open in the
//! user's browser.

use tauri::Url;

/// Opens the address of a web page. Anyone can send a link, so nothing else is ever opened,
/// such as a file or another app.
#[tauri::command]
pub fn open_link(url: &str) {
    if let Some(url) = web_page(url) {
        // The user sees that nothing happens, and can try again.
        let _ = tauri_plugin_opener::open_url(url, None::<&str>);
    }
}

fn web_page(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_can_be_opened() {
        for url in ["https://example.com/a?b=c#d", "HTTP://example.com"] {
            assert!(web_page(url).is_some(), "{url}");
        }
        for url in [
            "",
            "example.com",
            "/Applications/Calculator.app",
            "file:///Applications/Calculator.app",
            "javascript:alert(1)",
            "mailto:someone@example.com",
            "ms-settings:privacy",
            " -a Calculator",
        ] {
            assert!(web_page(url).is_none(), "{url}");
        }
    }
}
