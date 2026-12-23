//! The key for push to talk that works while another app is in front (PTT-7).
//!
//! This only ever looks at the keys that the user has chosen, and the other app gets them
//! too. It asks the system again and again whether they are down. If it waited to be told, it
//! could miss that one goes up, for example when the screen is locked, and the microphone
//! would stay open.

#[cfg_attr(target_os = "macos", path = "key/macos.rs")]
#[cfg_attr(windows, path = "key/windows.rs")]
mod system;

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::de::IntoDeserializer;
use serde::de::value::{Error, StrDeserializer};
use serde::{Deserialize, Serialize};
use tao::keyboard::KeyCode;
use tauri::State;
use tauri::ipc::Channel;

use crate::awake::stay_awake;
use system::Key;

/// How often to look. Nobody notices that the microphone opens this much later.
const LOOK_INTERVAL: Duration = Duration::from_millis(10);

/// How long sound carries on after the key is released, or it would cut off words (PTT-5).
/// The web app cannot wait for this itself, because its timers are slow while the window does
/// not show.
const LAST_WORD: Duration = Duration::from_millis(200);

/// Whether the keys that the user wants can be used. See `web/src/elsewhere.svelte.ts`.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Ready,
    /// The system does not tell whether one of them is down.
    Unknown,
    /// The user has to allow it in the settings of the system.
    NotAllowed,
}

/// Whoever holds the other end looks at the keys, until this is gone.
#[derive(Default)]
pub struct Watcher(Mutex<Option<Sender<()>>>);

/// Finds out whether keys can be used together. The system may ask the user to allow it, so
/// this is only for when they have just chosen them.
#[tauri::command]
pub fn check_key(codes: Vec<String>) -> Answer {
    if find(&codes).is_none() {
        Answer::Unknown
    } else if system::is_allowed() || system::ask() {
        Answer::Ready
    } else {
        Answer::NotAllowed
    }
}

/// Tells from now on when the user holds all of these keys, and when they have released them.
/// This replaces the keys from before. If there are none, it only stops.
#[tauri::command]
pub fn watch_key(watcher: State<Watcher>, codes: Vec<String>, on_change: Channel<bool>) -> Answer {
    let mut stop = watcher.0.lock().unwrap_or_else(PoisonError::into_inner);
    *stop = None;
    if codes.is_empty() {
        return Answer::Ready;
    }
    let Some(keys) = find(&codes) else {
        return Answer::Unknown;
    };
    if !system::is_allowed() {
        return Answer::NotAllowed;
    }
    let (sender, stopped) = mpsc::channel();
    *stop = Some(sender);
    thread::spawn(move || watch(&keys, &stopped, &on_change));
    Answer::Ready
}

fn watch(keys: &[Key], stopped: &Receiver<()>, on_change: &Channel<bool>) {
    let _awake = stay_awake("Push to talk works while another app is in front");
    let mut hold = Hold::new();
    while stopped.recv_timeout(LOOK_INTERVAL) == Err(RecvTimeoutError::Timeout) {
        let is_down = keys.iter().all(Key::is_down);
        if let Some(is_held) = hold.update(is_down, Instant::now())
            && on_change.send(is_held).is_err()
        {
            // The window is gone.
            return;
        }
    }
}

/// Finds keys by what browsers call them, for example `KeyV` or `ShiftLeft`.
fn find(codes: &[String]) -> Option<Vec<Key>> {
    codes
        .iter()
        .map(|code| Key::find(key_code(code)?))
        .collect()
}

fn key_code(code: &str) -> Option<KeyCode> {
    let name = match code {
        "MetaLeft" => "SuperLeft",
        "MetaRight" => "SuperRight",
        // Nobody can hold these. They switch something on or off, or go up at once.
        "CapsLock" | "NumLock" | "ScrollLock" | "Fn" | "FnLock" | "Pause" => return None,
        code => code,
    };
    let name: StrDeserializer<Error> = name.into_deserializer();
    KeyCode::deserialize(name).ok()
}

/// Works out when the microphone should be open.
struct Hold {
    /// Whether the keys were down the last time.
    was_down: bool,
    is_held: bool,
    /// Set for a moment after the user has released the keys.
    released_at: Option<Instant>,
}

impl Hold {
    /// Keys that are down already do not count until the user presses them again. They may
    /// have just been chosen.
    fn new() -> Self {
        Self {
            was_down: true,
            is_held: false,
            released_at: None,
        }
    }

    /// Takes in whether the keys are down now, and returns whether they are held if that has
    /// changed.
    fn update(&mut self, is_down: bool, now: Instant) -> Option<bool> {
        let is_pressed = is_down && !self.was_down;
        self.was_down = is_down;
        if is_down {
            self.released_at = None;
            if !is_pressed || self.is_held {
                return None;
            }
            self.is_held = true;
            return Some(true);
        }
        if !self.is_held {
            return None;
        }
        let released_at = *self.released_at.get_or_insert(now);
        if now - released_at < LAST_WORD {
            return None;
        }
        self.is_held = false;
        self.released_at = None;
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a hold says while the keys are down or up at these times, in milliseconds.
    fn changes(looks: &[(u64, bool)]) -> Vec<(u64, bool)> {
        let start = Instant::now();
        let mut hold = Hold::new();
        looks
            .iter()
            .filter_map(|&(at, is_down)| {
                let is_held = hold.update(is_down, start + Duration::from_millis(at))?;
                Some((at, is_held))
            })
            .collect()
    }

    fn can_use(codes: &[&str]) -> bool {
        let codes: Vec<_> = codes.iter().map(|&code| code.to_owned()).collect();
        find(&codes).is_some()
    }

    #[test]
    fn sound_carries_on_for_a_moment_after_the_key_is_released() {
        let looks = [
            (0, false),
            (10, true),
            (500, true),
            (510, false),
            (700, false),
            (710, false),
            (900, false),
        ];
        assert_eq!(changes(&looks), [(10, true), (710, false)]);
    }

    #[test]
    fn pressing_the_key_again_in_that_moment_does_not_interrupt_the_sound() {
        let looks = [
            (0, false),
            (10, true),
            (20, false),
            (210, true),
            (220, false),
            (410, false),
            (420, false),
        ];
        assert_eq!(changes(&looks), [(10, true), (420, false)]);
    }

    #[test]
    fn a_key_that_is_down_at_the_start_only_counts_once_it_is_pressed_again() {
        let looks = [
            (0, true),
            (10, true),
            (20, false),
            (300, false),
            (310, true),
        ];
        assert_eq!(changes(&looks), [(310, true)]);
    }

    #[test]
    fn any_key_or_combination_can_be_used() {
        for letter in 'A'..='Z' {
            assert!(can_use(&[&format!("Key{letter}")]), "{letter}");
        }
        for digit in 0..=9 {
            assert!(can_use(&[&format!("Digit{digit}")]), "{digit}");
            assert!(can_use(&[&format!("Numpad{digit}")]), "{digit}");
        }
        for number in 1..=20 {
            assert!(can_use(&[&format!("F{number}")]), "{number}");
        }
        for code in ["Shift", "Control", "Alt", "Meta"] {
            for side in ["Left", "Right"] {
                assert!(can_use(&[&format!("{code}{side}")]), "{code}{side}");
            }
        }
        #[rustfmt::skip]
        let others = [
            "ArrowDown", "ArrowLeft", "ArrowRight", "ArrowUp", "Backquote", "Backslash",
            "Backspace", "BracketLeft", "BracketRight", "Comma", "ContextMenu", "Delete", "End",
            "Enter", "Equal", "Escape", "Home", "Insert", "IntlBackslash", "IntlRo", "IntlYen",
            "Minus", "NumpadAdd", "NumpadComma", "NumpadDecimal", "NumpadDivide", "NumpadEnter",
            "NumpadEqual", "NumpadMultiply", "NumpadSubtract", "PageDown", "PageUp", "Period",
            "Quote", "Semicolon", "Slash", "Space", "Tab",
        ];
        for code in others {
            assert!(can_use(&[code]), "{code}");
        }
        assert!(can_use(&["ControlLeft", "ShiftLeft", "Space"]));
    }

    #[test]
    fn keys_that_nobody_can_hold_are_refused() {
        for code in [
            "CapsLock",
            "NumLock",
            "Fn",
            "Pause",
            "Unidentified",
            "made up",
            "",
        ] {
            assert!(!can_use(&[code]), "{code}");
        }
        assert!(!can_use(&["ControlLeft", "CapsLock"]));
    }
}
