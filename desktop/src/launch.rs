//! What happens between the start of the app and the lounge: the splash screen shows while this
//! looks for an update, waits for the service and opens the main window (SPL-3, SPL-4).

use std::time::Duration;

use tauri::async_runtime::spawn;
use tauri::{AppHandle, Manager, State, Url, WebviewUrl, WebviewWindow};
use tokio::sync::watch;
use tokio::time::{Instant, timeout_at};

use crate::pages::Page;
use crate::splash::{self, Step};
use crate::{service, theme, update};

/// How long the service can take before the user gets a button to try again (SPL-4).
const PATIENCE: Duration = Duration::from_secs(10);

/// How long a page always has to get ready. Without this, a service that is only just in time would
/// not count.
const PAGE_PATIENCE: Duration = Duration::from_secs(3);

/// How far the page in the main window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Progress {
    #[default]
    Nothing,
    /// Something shows, but maybe not what the user has been waiting for.
    Loading,
    Ready,
}

#[derive(Default)]
pub struct Launch(watch::Sender<Progress>);

/// Opens the lounge, once the app is the latest version.
pub async fn run(app: AppHandle) {
    if let Err(error) = open(&app).await {
        // Without a window, nobody would know that the app is running.
        eprintln!("the desktop app cannot start: {error}");
        app.exit(1);
    }
}

async fn open(app: &AppHandle) -> tauri::Result<()> {
    let address = service::address(app);
    let mut deadline = Instant::now() + PATIENCE;
    // At the same time as looking for an update, because launching may only take 5 seconds in all
    // (PRF-6).
    let mut service = spawn(service::wait(address.clone(), deadline));
    // While working on the app, it must not be replaced.
    if !cfg!(debug_assertions)
        && let Ok(Some(update)) = update::find(app).await
    {
        splash::say(app, Step::Updating);
        // If this fails, the version that is here still works. But it can have taken long.
        let _ = update::install(app, update).await;
        service.abort();
        deadline = Instant::now() + PATIENCE;
        service = spawn(service::wait(address, deadline));
    }

    splash::say(app, Step::Connecting);
    let window = if service.await.unwrap_or(false) {
        let window = open_main(app, WebviewUrl::default())?;
        let deadline = deadline.max(Instant::now() + PAGE_PATIENCE);
        // A page that takes longer can go on in the window. But if there is none at all, the
        // service is gone again.
        if wait_for_page(app, deadline).await == Progress::Nothing {
            window.navigate(Page::Unreachable.address())?;
            wait_for_page(app, Instant::now() + PAGE_PATIENCE).await;
        }
        window
    } else {
        let page = WebviewUrl::CustomProtocol(Page::Unreachable.address());
        let window = open_main(app, page)?;
        wait_for_page(app, Instant::now() + PAGE_PATIENCE).await;
        window
    };

    splash::stay(app).await;
    // In this order, or the app would have no window for a moment, and end.
    window.show()?;
    splash::close(app);
    Ok(())
}

fn open_main(app: &AppHandle, page: WebviewUrl) -> tauri::Result<WebviewWindow> {
    let window = theme::open_main(app, page)?;
    #[cfg(target_os = "macos")]
    crate::capture::set_up(app)?;
    Ok(window)
}

/// Waits until the page in the main window is ready, but not for longer than this. Returns how far
/// it is then.
async fn wait_for_page(app: &AppHandle, deadline: Instant) -> Progress {
    let mut progress = app.state::<Launch>().0.subscribe();
    let ready = progress.wait_for(|progress| *progress == Progress::Ready);
    let _ = timeout_at(deadline, ready).await;
    *progress.borrow()
}

/// Call this when the main window has begun to show another page.
pub fn note_page(app: &AppHandle) {
    let launch = app.state::<Launch>();
    launch.0.send_if_modified(|progress| {
        let is_first = *progress == Progress::Nothing;
        if is_first {
            *progress = Progress::Loading;
        }
        is_first
    });
}

/// The page in the main window tells with this that it is ready. Only the first time counts.
#[tauri::command]
pub fn finish_launch(launch: State<Launch>) {
    launch.0.send_replace(Progress::Ready);
}

/// Goes to the lounge if the service is there by now, and returns whether it is. The button on
/// `pages/unreachable.html` does this.
#[tauri::command]
pub async fn try_again(app: AppHandle, window: WebviewWindow) -> bool {
    let address: Url = service::address(&app);
    let is_there = service::wait(address.clone(), Instant::now() + PATIENCE).await;
    // A link on the page would not do: the browser would not say who the user is, because it would
    // come from somewhere else (`SameSite` in `src/sign_in.rs`).
    is_there && window.navigate(address).is_ok()
}
