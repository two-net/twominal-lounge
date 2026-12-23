//! What macOS tells about keys. The user has to allow this under Input Monitoring.

use objc2_core_graphics::{
    CGEventSource, CGEventSourceStateID, CGPreflightListenEventAccess, CGRequestListenEventAccess,
};
use tao::keyboard::KeyCode;

/// The number of a key, which goes by its position.
pub struct Key(u16);

impl Key {
    pub fn find(code: KeyCode) -> Option<Self> {
        let number = match code {
            // The table has other keys in their place.
            KeyCode::AudioVolumeDown | KeyCode::AudioVolumeUp => return None,
            // It does not have these. They are on keyboards from Europe, Japan and Brazil, and
            // on those made for Windows.
            KeyCode::IntlBackslash => 0x0a,
            KeyCode::IntlRo => 0x5e,
            KeyCode::NumpadComma => 0x5f,
            KeyCode::ContextMenu => 0x6e,
            code => code.to_scancode()?.try_into().ok()?,
        };
        Some(Self(number))
    }

    pub fn is_down(&self) -> bool {
        CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, self.0)
    }
}

pub fn is_allowed() -> bool {
    CGPreflightListenEventAccess()
}

/// Asks the user, but only the first time. After that, they have to go to the settings.
pub fn ask() -> bool {
    CGRequestListenEventAccess()
}
