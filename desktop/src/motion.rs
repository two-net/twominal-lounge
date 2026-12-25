//! Whether less moves on the splash screen (ANI-5). The web app decides that, see
//! `web/src/motion.svelte.ts`, and this remembers it for the next launch.

use serde::Deserialize;
use tauri::AppHandle;

use crate::memory;

/// What the choice is remembered under.
const NAME: &str = "reduced_motion";

/// What the user has chosen. The service has the same ones in `src/models.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReducedMotion {
    /// As the device says.
    System,
    On,
    Off,
}

impl ReducedMotion {
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::On => "on",
            Self::Off => "off",
        }
    }

    /// Anything that is not a choice counts as the default.
    fn read(name: &str) -> Self {
        let choices = [Self::On, Self::Off];
        let choice = choices.into_iter().find(|one| one.name() == name.trim());
        choice.unwrap_or(Self::System)
    }
}

/// The last choice on this device.
pub fn last(app: &AppHandle) -> ReducedMotion {
    let name = memory::recall(app, NAME);
    name.map_or(ReducedMotion::System, |name| ReducedMotion::read(&name))
}

/// Remembers what the web app has now.
#[tauri::command]
pub fn set_reduced_motion(app: AppHandle, choice: ReducedMotion) -> Result<(), String> {
    memory::remember(&app, NAME, choice.name()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_read_as_it_was_written() {
        for choice in [ReducedMotion::System, ReducedMotion::On, ReducedMotion::Off] {
            assert_eq!(ReducedMotion::read(choice.name()), choice);
        }
        assert_eq!(ReducedMotion::read("on\n"), ReducedMotion::On);
        for name in ["", "On", "true"] {
            assert_eq!(ReducedMotion::read(name), ReducedMotion::System, "{name}");
        }
    }
}
