//! What Windows tells about keys. It says that they are all up while an app that runs as
//! administrator is in front, and while the screen is locked.

use tao::keyboard::KeyCode;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW, VIRTUAL_KEY,
    VK_DECIMAL, VK_NUMPAD0, VK_NUMPAD1, VK_NUMPAD2, VK_NUMPAD3, VK_NUMPAD4, VK_NUMPAD5, VK_NUMPAD6,
    VK_NUMPAD7, VK_NUMPAD8, VK_NUMPAD9,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

pub struct Key {
    /// The number of its position.
    scan_code: u32,
    /// What it is while Num Lock is on, if that makes a difference.
    with_num_lock: Option<VIRTUAL_KEY>,
}

impl Key {
    pub fn find(code: KeyCode) -> Option<Self> {
        let with_num_lock = match code {
            KeyCode::Numpad0 => Some(VK_NUMPAD0),
            KeyCode::Numpad1 => Some(VK_NUMPAD1),
            KeyCode::Numpad2 => Some(VK_NUMPAD2),
            KeyCode::Numpad3 => Some(VK_NUMPAD3),
            KeyCode::Numpad4 => Some(VK_NUMPAD4),
            KeyCode::Numpad5 => Some(VK_NUMPAD5),
            KeyCode::Numpad6 => Some(VK_NUMPAD6),
            KeyCode::Numpad7 => Some(VK_NUMPAD7),
            KeyCode::Numpad8 => Some(VK_NUMPAD8),
            KeyCode::Numpad9 => Some(VK_NUMPAD9),
            KeyCode::NumpadDecimal => Some(VK_DECIMAL),
            _ => None,
        };
        Some(Self {
            scan_code: code.to_scancode()?,
            with_num_lock,
        })
    }

    pub fn is_down(&self) -> bool {
        // Windows goes by what is printed on a key, and that depends on the layout of the
        // app in front.
        // SAFETY: These only read, and answer with 0 if there is nothing.
        let key = unsafe {
            let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
            let layout = GetKeyboardLayout(thread);
            MapVirtualKeyExW(self.scan_code, MAPVK_VSC_TO_VK_EX, Some(layout))
        };
        let keys = [Some(key), self.with_num_lock.map(|key| key.0.into())];
        keys.into_iter().flatten().any(|key| {
            // The highest bit means that it is down now, and makes the number negative.
            // SAFETY: This only reads, and answers with 0 if there is no such key.
            key != 0 && unsafe { GetAsyncKeyState(key as i32) } < 0
        })
    }
}

/// Windows lets every app know.
pub fn is_allowed() -> bool {
    true
}

pub fn ask() -> bool {
    true
}

/// Windows does not slow down this app behind others, so there is nothing to do.
pub struct Awake;

pub fn stay_awake() -> Awake {
    Awake
}
