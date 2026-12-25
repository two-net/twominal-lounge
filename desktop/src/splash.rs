//! The splash screen (SPL-1). It shows that the app is on its way, and what it is doing, until the
//! main window is ready. [`crate::launch`] decides when that is.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout};

use crate::pages::Page;
use crate::theme;

/// The window, as Tauri calls it.
pub const SPLASH: &str = "splash";

/// How long it stays at least (SPL-3). Anything shorter would only be a flash.
const LEAST_TIME: Duration = Duration::from_secs(1);

const WIDTH: f64 = 360.0;
const HEIGHT: f64 = 300.0;

/// What the app is doing (SPL-2).
#[derive(Debug, Clone, Copy, Default)]
pub enum Step {
    #[default]
    LookingForUpdate,
    Updating,
    Connecting,
}

impl Step {
    fn text(self) -> &'static str {
        match self {
            Self::LookingForUpdate => "Looking for an update…",
            Self::Updating => "Updating…",
            Self::Connecting => "Connecting…",
        }
    }
}

#[derive(Default)]
pub struct Splash {
    step: Mutex<Step>,
    /// Since when the user can see it.
    shown_at: watch::Sender<Option<Instant>>,
}

/// Opens the window. It shows as soon as its page is there, see [`show`].
pub fn open(app: &AppHandle) -> tauri::Result<()> {
    let page = WebviewUrl::CustomProtocol(Page::Splash.address());
    let window = WebviewWindowBuilder::new(app, SPLASH, page)
        .title("Twominal Lounge")
        .inner_size(WIDTH, HEIGHT)
        .center()
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .theme(theme::last(app).of_window())
        .visible(false)
        .build()?;
    theme::paint(&window)
}

/// Shows the window, now that its page has loaded.
pub fn show(app: &AppHandle) {
    let splash = app.state::<Splash>();
    let step = *splash.step.lock().unwrap_or_else(PoisonError::into_inner);
    // The page was not there yet when the step began.
    tell(app, step);
    if let Some(window) = app.get_webview_window(SPLASH)
        && window.show().is_ok()
    {
        splash.shown_at.send_replace(Some(Instant::now()));
    }
}

/// Changes what the user reads.
pub fn say(app: &AppHandle, step: Step) {
    let splash = app.state::<Splash>();
    *splash.step.lock().unwrap_or_else(PoisonError::into_inner) = step;
    tell(app, step);
}

fn tell(app: &AppHandle, step: Step) {
    if let Some(window) = app.get_webview_window(SPLASH) {
        // Launching goes on without it. None of the texts has anything to escape.
        let _ = window.eval(format!("say('{}')", step.text()));
    }
}

/// Waits until the user has seen it for long enough.
pub async fn stay(app: &AppHandle) {
    let mut shown_at = app.state::<Splash>().shown_at.subscribe();
    // If it could not open, there is nothing to wait for.
    if app.get_webview_window(SPLASH).is_none() {
        return;
    }
    let shown = timeout(LEAST_TIME, shown_at.wait_for(Option::is_some)).await;
    let shown_at = shown.ok().and_then(|shown| shown.ok().and_then(|at| *at));
    if let Some(shown_at) = shown_at {
        sleep_until(shown_at + LEAST_TIME).await;
    }
}

pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(SPLASH) {
        // This only fails if the app is closing.
        let _ = window.destroy();
    }
}
