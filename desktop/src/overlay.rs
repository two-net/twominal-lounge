//! The cursors and lines on top of the real screen or window that the user shares (CUR-8).
//!
//! They are on a page of the web app, in a window of its own that nobody can see but the user:
//! the system leaves it out of every picture of the screen. Clicks and keys go through it to the
//! app underneath, unless the user has switched on drawing (CUR-4).
//!
//! This looks again and again where the shared window is, as [`crate::key`] does for keys. No
//! system tells about every change.

#[cfg_attr(target_os = "macos", path = "overlay/macos.rs")]
#[cfg_attr(windows, path = "overlay/windows.rs")]
mod system;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use tauri::ipc::Channel;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::awake::stay_awake;
#[cfg(target_os = "macos")]
pub use system::is_there;

/// How often to look where the shared window is, and where the user points. Most screens do not
/// show more pictures than this.
const LOOK_INTERVAL: Duration = Duration::from_millis(16);

/// A screen or a window that the user shares, by the number that the system has for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// On Windows, this is its place in the list of all screens.
    Screen(u32),
    Window(isize),
}

impl Source {
    /// Reads the name of a shared track in WebView2, such as `window:1312:0` or `screen:0:0`. On
    /// macOS, [`crate::capture`] gives out names like these too.
    fn read(name: &str) -> Option<Self> {
        let mut parts = name.split(':');
        let (kind, number) = (parts.next()?, parts.next()?);
        match kind {
            "screen" => number.parse().ok().map(Self::Screen),
            "window" => number.parse().ok().map(Self::Window),
            _ => None,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn name(self) -> String {
        match self {
            Self::Screen(number) => format!("screen:{number}"),
            Self::Window(number) => format!("window:{number}"),
        }
    }
}

/// Where the user points on what they share, as parts of its width and height from the top left.
type Spot = (f64, f64);

/// The overlay of the share that goes on now, if there is one.
#[derive(Default)]
pub struct Overlay(Mutex<Option<Open>>);

struct Open {
    window: WebviewWindow,
    source: Source,
    /// The window goes along with the source until this is gone.
    stop: Option<Sender<()>>,
}

impl Overlay {
    fn set(&self, open: Option<Open>) {
        let last = {
            let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *current, open)
        };
        if let Some(Open { window, stop, .. }) = last {
            drop(stop);
            // These only fail if the app is closing, or the window is gone already.
            #[cfg(target_os = "macos")]
            {
                let closed = window.clone();
                let _ = window.run_on_main_thread(move || system::close(&closed));
            }
            let _ = window.destroy();
        }
    }

    /// Takes the overlay off the screen at once.
    pub fn close(&self) {
        self.set(None);
    }
}

/// Loads the page for the marks, but does not show it yet. See `web/src/overlay.svelte.ts`. The
/// name is the one of the shared track.
#[tauri::command]
pub async fn open_overlay(
    app: AppHandle,
    overlay: State<'_, Overlay>,
    name: String,
) -> Result<(), String> {
    /// The last window can take a moment to go, and its name with it.
    static COUNT: AtomicU32 = AtomicU32::new(0);

    let source = Source::read(&name).ok_or("the system does not tell what is shared")?;
    let label = format!("overlay-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let window = WebviewWindowBuilder::new(&app, label, WebviewUrl::App("overlay.html".into()))
        .title("Cursors and lines")
        .visible(false)
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        // It never takes the keys away from the app underneath, not even while the user draws.
        .focusable(false)
        .accept_first_mouse(true)
        // Before it shows for the first time, or it could be in a picture for a moment.
        .content_protected(true)
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .build()
        .and_then(|window| {
            #[cfg(target_os = "macos")]
            system::prepare(&window)?;
            system::set_drawing(&window, false)?;
            Ok(window)
        })
        .map_err(|error| error.to_string())?;
    overlay.set(Some(Open {
        window,
        source,
        stop: None,
    }));
    Ok(())
}

/// Shows the overlay that calls this, and keeps it on top of what is shared. Tells from now on
/// where the user points, or that they do not point at the share any more.
#[tauri::command]
pub fn follow_share(
    window: WebviewWindow,
    overlay: State<Overlay>,
    on_point: Channel<Option<Spot>>,
) {
    let mut current = overlay.0.lock().unwrap_or_else(PoisonError::into_inner);
    // It may be over by now.
    let Some(open) = current
        .as_mut()
        .filter(|open| open.window.label() == window.label())
    else {
        return;
    };
    let source = open.source;
    let (stop, stopped) = mpsc::channel();
    open.stop = Some(stop);
    thread::spawn(move || follow(&window, source, &stopped, &on_point));
}

fn follow(
    window: &WebviewWindow,
    source: Source,
    stopped: &Receiver<()>,
    on_point: &Channel<Option<Spot>>,
) {
    let _awake = stay_awake("Cursors and lines follow the shared window");
    let mut last = None;
    while stopped.recv_timeout(LOOK_INTERVAL) == Err(RecvTimeoutError::Timeout) {
        // Only the main thread can move windows. This waits for it, so that there is never more
        // than one move on its way.
        let (tell, told) = mpsc::channel();
        let moved = window.clone();
        let look = move || {
            let _ = tell.send(system::follow(&moved, source));
        };
        if window.run_on_main_thread(look).is_err() {
            return;
        }
        // There is no answer if the app is closing.
        let Ok(spot) = told.recv() else { return };
        if spot != last {
            last = spot;
            if on_point.send(spot).is_err() {
                return;
            }
        }
    }
}

/// Lets the user draw on the overlay, or lets clicks through to the app underneath again (CUR-4).
#[tauri::command]
pub fn set_drawing(overlay: State<Overlay>, is_on: bool) -> Result<(), String> {
    let current = overlay.0.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(open) = &*current else { return Ok(()) };
    system::set_drawing(&open.window, is_on).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn close_overlay(overlay: State<Overlay>) {
    overlay.close();
}

/// The parts of the width and height at which a spot is, if it is inside. All are in the same
/// unit, and the area begins at its top left.
fn part_of(area: [f64; 4], (x, y): Spot) -> Option<Spot> {
    let [left, top, width, height] = area;
    let part = ((x - left) / width, (y - top) / height);
    let is_inside = |part: f64| (0.0..=1.0).contains(&part);
    (is_inside(part.0) && is_inside(part.1)).then_some(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_track_tells_what_is_shared() {
        for (name, source) in [
            ("screen:0:0", Some(Source::Screen(0))),
            ("screen:1", Some(Source::Screen(1))),
            ("window:1312:0", Some(Source::Window(1312))),
            ("window:67186:1", Some(Source::Window(67186))),
            ("web-contents-media-stream://5:1", None),
            ("window:", None),
            ("window:Notes", None),
            ("screen:-1:0", None),
            ("Screen ", None),
            ("", None),
        ] {
            assert_eq!(Source::read(name), source, "{name}");
        }
    }

    #[test]
    fn a_spot_only_counts_inside_the_area() {
        let area = [-100.0, 50.0, 200.0, 100.0];
        assert_eq!(part_of(area, (-100.0, 50.0)), Some((0.0, 0.0)));
        assert_eq!(part_of(area, (0.0, 125.0)), Some((0.5, 0.75)));
        assert_eq!(part_of(area, (100.0, 150.0)), Some((1.0, 1.0)));
        for outside in [(-101.0, 60.0), (0.0, 49.0), (101.0, 60.0), (0.0, 151.0)] {
            assert_eq!(part_of(area, outside), None, "{outside:?}");
        }
        // Nothing is on a window that has no size.
        assert_eq!(part_of([0.0; 4], (0.0, 0.0)), None);
    }
}
