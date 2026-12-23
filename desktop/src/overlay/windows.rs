//! Where Windows shows windows. Everything is in the pixels of the screens, whatever their scale
//! is, and from the top left of the main one.

use std::ffi::c_void;
use std::mem::size_of;

use tauri::WebviewWindow;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GW_HWNDPREV, GWL_EXSTYLE, GetAncestor, GetCursorPos, GetWindow, GetWindowLongW,
    GetWindowRect, HWND_TOP, HWND_TOPMOST, IsIconic, IsWindowVisible, SW_HIDE, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WS_EX_TOPMOST,
    WindowFromPoint,
};
use windows::core::PCWSTR;

use super::{Source, Spot, part_of};

/// Decides whether clicks are for the overlay, or for what is under it.
pub fn set_drawing(overlay: &WebviewWindow, is_on: bool) -> tauri::Result<()> {
    overlay.set_ignore_cursor_events(!is_on)
}

/// Puts the overlay exactly on what is shared, or hides it while that does not show. Returns
/// where the user points.
pub fn follow(overlay: &WebviewWindow, source: Source) -> Option<Spot> {
    let overlay = overlay.hwnd().ok()?;
    let area = match source {
        Source::Screen(index) => screen(index),
        Source::Window(shared) => window(handle(shared)),
    };
    let Some(area) = area.filter(|area| area.right > area.left && area.bottom > area.top) else {
        // SAFETY: Windows checks whether the window is there, here and below.
        let _ = unsafe { ShowWindow(overlay, SW_HIDE) };
        return None;
    };
    put(overlay, area, source);

    let mut mouse = POINT::default();
    // SAFETY: This only writes the point.
    unsafe { GetCursorPos(&mut mouse) }.ok()?;
    if let Source::Window(shared) = source {
        // Another window can be in front of the shared one there. Clicks go through the overlay
        // most of the time, and then Windows does not count it.
        // SAFETY: These only read, and answer with nothing if there is no window.
        let top = unsafe { GetAncestor(WindowFromPoint(mouse), GA_ROOT) };
        if top != handle(shared) && top != overlay {
            return None;
        }
    }
    let [left, top, right, bottom] = [area.left, area.top, area.right, area.bottom].map(f64::from);
    let area = [left, top, right - left, bottom - top];
    part_of(area, (mouse.x.into(), mouse.y.into()))
}

fn handle(number: isize) -> HWND {
    HWND(number as *mut c_void)
}

/// Moves the overlay there, and directly in front of the shared window, or in front of
/// everything on a shared screen.
fn put(overlay: HWND, area: RECT, source: Source) {
    // SAFETY: These only read, and answer with nothing if there is no window.
    let is_topmost =
        |window| unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
    let (behind, is_in_order) = match source {
        Source::Screen(_) => (HWND_TOPMOST, is_topmost(overlay)),
        Source::Window(shared) => {
            let shared = handle(shared);
            // SAFETY: As above.
            match unsafe { GetWindow(shared, GW_HWNDPREV) } {
                Ok(front) if front == overlay => (front, true),
                // The overlay would stay in front of everything else if it went behind one that
                // always is.
                Ok(front) if is_topmost(shared) || !is_topmost(front) => (front, false),
                _ => (HWND_TOP, false),
            }
        }
    };
    let mut last = RECT::default();
    // SAFETY: This only reads the first window, and writes the area.
    let is_there = unsafe { GetWindowRect(overlay, &mut last) }.is_ok() && last == area;
    // SAFETY: As above.
    if is_there && is_in_order && unsafe { IsWindowVisible(overlay) }.as_bool() {
        return;
    }
    let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
    if is_in_order {
        flags |= SWP_NOZORDER;
    }
    // SAFETY: Windows checks the windows. If this fails, the next look tries again.
    let _ = unsafe {
        SetWindowPos(
            overlay,
            Some(behind),
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            flags,
        )
    };
}

/// The part of a window that shares show, which is without its shadow. There is none while it is
/// minimized, or on another desktop.
fn window(window: HWND) -> Option<RECT> {
    // SAFETY: These only read.
    let shows = unsafe { IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() };
    let is_cloaked = attribute::<u32>(window, DWMWA_CLOAKED).is_some_and(|reason| reason != 0);
    if !shows || is_cloaked {
        return None;
    }
    attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS)
}

fn attribute<T: Default>(window: HWND, name: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    // SAFETY: This writes the value, and the size says how much room there is.
    let read = unsafe {
        DwmGetWindowAttribute(window, name, (&raw mut value).cast(), size_of::<T>() as u32)
    };
    read.ok().map(|()| value)
}

/// The area of a screen, by its place in the list. The browser part of this app counts them in the
/// same way.
fn screen(index: u32) -> Option<RECT> {
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: Both say how large they are, and the first one has a name that ends with a zero.
    let position = unsafe {
        EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0)
            .ok()
            .ok()?;
        let name = PCWSTR(device.DeviceName.as_ptr());
        EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode)
            .ok()
            .ok()?;
        // Screens always have this one of the two.
        mode.Anonymous1.Anonymous2.dmPosition
    };
    Some(RECT {
        left: position.x,
        top: position.y,
        right: position.x + mode.dmPelsWidth as i32,
        bottom: position.y + mode.dmPelsHeight as i32,
    })
}
