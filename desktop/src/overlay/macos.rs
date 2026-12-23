//! Where macOS shows windows. Everything is in points, from the top left of the main screen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSPanel, NSView, NSWindow, NSWindowAnimationBehavior,
    NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowSharingType, NSWindowStyleMask,
};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect,
    CGSize,
};
use objc2_core_graphics::{
    CGDisplayBounds, CGMainDisplayID, CGRectMakeWithDictionaryRepresentation, CGRectUnion,
    CGWindowListCopyWindowInfo, CGWindowListCreateDescriptionFromArray, CGWindowListOption,
    kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};
use tauri::{Manager, WebviewWindow};

use super::{Source, Spot, part_of};
use crate::capture::Capture;

/// In front of everything on a shared screen, also the menu bar and open menus.
const ABOVE_ALL: isize = 1000;

/// Sizes that are nearer to each other than this are the same. The system rounds them.
const TOLERANCE: f64 = 1.5;

/// A window as the system lists it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Listed {
    number: isize,
    /// The process that it belongs to.
    owner: isize,
    /// Windows with a higher one are always in front.
    level: isize,
    area: CGRect,
}

/// Where the overlay belongs.
#[derive(Debug, PartialEq)]
struct Place {
    area: CGRect,
    level: isize,
    /// The shared window and those that belong to it, from the back to the front. There are none
    /// for a screen.
    windows: Vec<isize>,
    /// Whether the overlay is directly in front of them already.
    is_in_order: bool,
}

thread_local! {
    /// What shows each overlay, by the label of its window. Only the main thread has any.
    static PANELS: RefCell<HashMap<String, Retained<NSPanel>>> = RefCell::default();
}

/// Moves the page of the overlay from the window of Tauri, which never shows, to a panel. The
/// system only lets a panel like this one in front of another app that fills the screen. It also
/// does not bring the lounge to the front when the user draws.
pub fn prepare(overlay: &WebviewWindow) -> tauri::Result<()> {
    let label = overlay.label().to_owned();
    overlay.with_webview(move |webview| {
        let Some(marker) = MainThreadMarker::new() else {
            return;
        };
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(marker),
            CGRect::ZERO,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: It is released when it leaves `PANELS`, so closing it must not do that too.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setHidesOnDeactivate(false);
        // Nobody sees it in the share, or they would see each mark twice.
        panel.setSharingType(NSWindowSharingType::None);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        // Panels grow into their place, and the marks would be next to it for a moment.
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        // Also on other desktops, and in front of apps that fill the screen.
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // SAFETY: This is a web view, and those are views.
        let page = unsafe { webview.inner().cast::<NSView>().as_ref() };
        panel.setContentView(page);
        PANELS.with_borrow_mut(|panels| panels.insert(label, panel));
    })
}

/// Takes the overlay off the screen.
pub fn close(overlay: &WebviewWindow) {
    let panel = PANELS.with_borrow_mut(|panels| panels.remove(overlay.label()));
    if let Some(panel) = panel {
        panel.close();
    }
}

/// Decides whether clicks are for the overlay, or for what is under it.
pub fn set_drawing(overlay: &WebviewWindow, is_on: bool) -> tauri::Result<()> {
    let window = overlay.clone();
    overlay.run_on_main_thread(move || {
        if let Some(panel) = panel(&window) {
            panel.setIgnoresMouseEvents(!is_on);
        }
    })
}

/// Puts the overlay exactly on what is shared, or hides it while that does not show. Returns
/// where the user points.
pub fn follow(overlay: &WebviewWindow, source: Source) -> Option<Spot> {
    let marker = MainThreadMarker::new()?;
    let window = panel(overlay)?;
    // The user can change to something else in the menu bar.
    let shown = overlay.state::<Capture>().shown();
    let (source, size) = shown.unwrap_or((source, None));
    let number = window.windowNumber();
    let place = match source {
        Source::Screen(display) => Some(Place {
            area: CGDisplayBounds(display),
            level: ABOVE_ALL,
            windows: Vec::new(),
            is_in_order: window.isVisible(),
        }),
        Source::Window(shared) => {
            let above = CGWindowListOption::OptionOnScreenAboveWindow;
            let list = list(above | CGWindowListOption::OptionIncludingWindow, shared);
            place(&list, shared, number, size)
        }
    };
    let Some(place) = place.filter(|place| place.area.size.width >= 1.0) else {
        window.orderOut(None);
        return None;
    };

    // Only AppKit counts from the bottom.
    let Place { area, .. } = place;
    let bottom = CGDisplayBounds(CGMainDisplayID()).size.height;
    let y = bottom - area.origin.y - area.size.height;
    let frame = CGRect::new(CGPoint::new(area.origin.x, y), area.size);
    if window.frame() != frame {
        window.setFrame_display(frame, true);
    }
    if window.level() != place.level {
        window.setLevel(place.level);
    }
    match place.windows.last() {
        _ if place.is_in_order => {}
        Some(&front) => window.orderWindow_relativeTo(NSWindowOrderingMode::Above, front),
        None => window.orderFrontRegardless(),
    }

    let mouse = NSEvent::mouseLocation();
    // Another window can be in front of the shared one there.
    let is_covered = !place.windows.is_empty() && {
        let top = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(mouse, 0, marker);
        top != number && !place.windows.contains(&top)
    };
    let CGRect { origin, size } = area;
    let area = [origin.x, origin.y, size.width, size.height];
    part_of(area, (mouse.x, bottom - mouse.y)).filter(|_| !is_covered)
}

/// Whether a screen or a window still exists, even if it does not show now. A window also does if
/// it is minimized or on another desktop. The system cannot tell those from the ones that an app
/// has closed, but keeps for later.
pub fn is_there(source: Source) -> bool {
    match source {
        Source::Screen(display) => CGDisplayBounds(display).size.width > 0.0,
        Source::Window(number) => {
            let mut numbers = [ptr::without_provenance(number as usize)];
            // SAFETY: There is one number. It is not an object, so nothing has to look after it.
            let info = unsafe {
                CFArray::new(None, numbers.as_mut_ptr(), 1, ptr::null())
                    .and_then(|numbers| CGWindowListCreateDescriptionFromArray(Some(&numbers)))
            };
            info.is_some_and(|info| info.count() > 0)
        }
    }
}

fn panel(overlay: &WebviewWindow) -> Option<Retained<NSPanel>> {
    PANELS.with_borrow(|panels| panels.get(overlay.label()).cloned())
}

/// Finds where the overlay belongs. The list has the shared window at the end, and before it all
/// windows in front of it, with the nearest one last. The size is the one of the shared picture.
fn place(list: &[Listed], shared: isize, overlay: isize, size: Option<CGSize>) -> Option<Place> {
    let (shared, above) = list
        .split_last()
        .filter(|(last, _)| last.number == shared)?;
    // Sheets and the like are directly in front, and always from the same app.
    let own = above.iter().rev().filter(|window| window.number != overlay);
    let own: Vec<_> = own
        .take_while(|window| window.owner == shared.owner)
        .collect();
    let areas: Vec<_> = own.iter().map(|window| window.area).collect();
    let area = whole(shared.area, &areas, size.unwrap_or(shared.area.size));
    let belongs = own.iter().take_while(|window| contains(area, window.area));
    let windows: Vec<_> = [shared.number]
        .into_iter()
        .chain(belongs.map(|window| window.number))
        .collect();
    let front = list
        .iter()
        .position(|window| Some(&window.number) == windows.last())?;
    Some(Place {
        area,
        level: shared.level,
        is_in_order: front > 0 && list[front - 1].number == overlay,
        windows,
    })
}

/// The area that the picture of a window shows. Others that belong to the window are in it too,
/// and make it larger if they stick out. The system only tells how large it is then, and this
/// finds out which ones they are.
fn whole(window: CGRect, others: &[CGRect], size: CGSize) -> CGRect {
    let fits = |area: &CGRect| {
        (area.size.width - size.width).abs() < TOLERANCE
            && (area.size.height - size.height).abs() < TOLERANCE
    };
    let mut all = window;
    let together = others.iter().map(|&other| {
        all = CGRectUnion(all, other);
        all
    });
    let together: Vec<_> = together.collect();
    let single = others.iter().map(|&other| CGRectUnion(window, other));
    let found = [window]
        .into_iter()
        .chain(single)
        .chain(together)
        .find(fits);
    // While the window changes its size, the last picture still has the old one.
    found.unwrap_or(window)
}

fn contains(area: CGRect, other: CGRect) -> bool {
    let both = CGRectUnion(area, other).size;
    both.width - area.size.width < TOLERANCE && both.height - area.size.height < TOLERANCE
}

/// Lists windows from the front to the back, as far as they show.
fn list(option: CGWindowListOption, relative_to: isize) -> Vec<Listed> {
    let Some(info) = CGWindowListCopyWindowInfo(option, relative_to as u32) else {
        return Vec::new();
    };
    // SAFETY: This is what the list has in it.
    let info: CFRetained<CFArray<CFDictionary<CFString, CFType>>> =
        unsafe { CFRetained::cast_unchecked(info) };
    info.iter().filter_map(|window| read(&window)).collect()
}

fn read(window: &CFDictionary<CFString, CFType>) -> Option<Listed> {
    // SAFETY: These are only names.
    let [number, owner, level, bounds, shows] = unsafe {
        [
            kCGWindowNumber,
            kCGWindowOwnerPID,
            kCGWindowLayer,
            kCGWindowBounds,
            kCGWindowIsOnscreen,
        ]
    };
    let shows = window.get(shows)?.downcast::<CFBoolean>().ok()?;
    if !shows.as_bool() {
        return None;
    }
    let integer = |name| window.get(name)?.downcast::<CFNumber>().ok()?.as_isize();
    let bounds = window.get(bounds)?.downcast::<CFDictionary>().ok()?;
    let mut area = CGRect::default();
    // SAFETY: The function only writes the area.
    let is_read = unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut area) };
    is_read.then_some(Listed {
        number: integer(number)?,
        owner: integer(owner)?,
        level: integer(level)?,
        area,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHARED: isize = 1;
    const OVERLAY: isize = 9;

    fn area(x: f64, y: f64, width: f64, height: f64) -> CGRect {
        CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
    }

    fn window(number: isize, owner: isize, area: CGRect) -> Listed {
        Listed {
            number,
            owner,
            level: 0,
            area,
        }
    }

    #[test]
    fn the_overlay_goes_directly_in_front_of_the_shared_window() {
        let shared = window(SHARED, 5, area(500.0, 150.0, 760.0, 420.0));
        let other = window(2, 6, area(0.0, 0.0, 900.0, 900.0));
        let overlay = window(OVERLAY, 7, shared.area);
        for (list, is_in_order) in [
            (vec![shared], false),
            (vec![other, shared], false),
            (vec![overlay, other, shared], false),
            (vec![other, overlay, shared], true),
        ] {
            let expected = Place {
                area: shared.area,
                level: 0,
                windows: vec![SHARED],
                is_in_order,
            };
            assert_eq!(
                place(&list, SHARED, OVERLAY, None),
                Some(expected),
                "{list:?}"
            );
        }
        // The window does not show now, so the list ends with something else.
        assert_eq!(place(&[other], SHARED, OVERLAY, None), None);
        assert_eq!(place(&[], SHARED, OVERLAY, None), None);
    }

    #[test]
    fn a_sheet_belongs_to_the_shared_window() {
        let shared = window(SHARED, 5, area(500.0, 150.0, 760.0, 420.0));
        let inside = window(2, 5, area(600.0, 180.0, 300.0, 200.0));
        let sticks_out = window(3, 5, area(400.0, 250.0, 200.0, 100.0));
        let other = window(4, 6, area(0.0, 0.0, 900.0, 900.0));
        let overlay = window(OVERLAY, 7, shared.area);
        let find = |list: &[Listed], width| {
            let size = CGSize::new(width, 420.0);
            let place = place(list, SHARED, OVERLAY, Some(size)).unwrap();
            (place.area, place.windows, place.is_in_order)
        };

        let list = [other, overlay, inside, shared];
        assert_eq!(find(&list, 760.0), (shared.area, vec![1, 2], true));
        let list = [other, inside, overlay, shared];
        assert_eq!(find(&list, 760.0), (shared.area, vec![1, 2], false));

        // The picture is wider now, and begins further to the left.
        let wider = area(400.0, 150.0, 860.0, 420.0);
        let list = [other, overlay, sticks_out, shared];
        assert_eq!(find(&list, 860.4), (wider, vec![1, 3], true));
        let list = [overlay, sticks_out, inside, shared];
        assert_eq!(find(&list, 860.0), (wider, vec![1, 2, 3], true));
        // It is another window of the same app if the picture is not wider.
        assert_eq!(find(&list, 760.0), (shared.area, vec![1, 2], false));
    }
}
