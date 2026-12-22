//! The doors of the meeting rooms. Anyone inside can lock theirs, and then people
//! outside can only knock until someone lets them in (MAP-9).
//!
//! This is only what a door remembers. [`crate::visits`] knows who is where, and
//! decides who may do what (SEC-2).

use serde::Serialize;

/// A door as everyone in the lounge sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Door {
    /// The name of the meeting room on the map.
    pub room: String,
    pub is_locked: bool,
    /// Those who wait in the doorway of a locked room, in the order in which they have
    /// knocked.
    pub knocks: Vec<Knock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Knock {
    pub username: String,
    /// Whether someone inside has let them in. That is for one time, because the knock
    /// is over when they leave the doorway.
    pub is_let_in: bool,
}

/// The changes return whether anything is different now, and so worth telling others.
impl Door {
    pub fn new(room: &str) -> Self {
        Self {
            room: room.to_owned(),
            is_locked: false,
            knocks: Vec::new(),
        }
    }

    /// Whether the lock lets someone through.
    pub fn lets_in(&self, username: &str) -> bool {
        let mut knocks = self.knocks.iter();
        !self.is_locked || knocks.any(|knock| knock.is_let_in && knock.username == username)
    }

    /// Locks or unlocks the door. Nobody has to knock on an open one, so that ends all
    /// knocks.
    pub fn set_lock(&mut self, is_locked: bool) -> bool {
        let has_changed = self.is_locked != is_locked;
        self.is_locked = is_locked;
        if !is_locked {
            self.knocks.clear();
        }
        has_changed
    }

    pub fn knock(&mut self, username: &str) -> bool {
        let has_knocked = self.knocks.iter().any(|knock| knock.username == username);
        if !self.is_locked || has_knocked {
            return false;
        }
        self.knocks.push(Knock {
            username: username.to_owned(),
            is_let_in: false,
        });
        true
    }

    /// Lets in someone who has knocked.
    pub fn let_in(&mut self, username: &str) -> bool {
        let mut waiting = self.knocks.iter_mut().filter(|knock| !knock.is_let_in);
        let knock = waiting.find(|knock| knock.username == username);
        knock.map(|knock| knock.is_let_in = true).is_some()
    }

    /// Ends the knock of someone who is not in the doorway any more.
    pub fn forget(&mut self, username: &str) -> bool {
        let count = self.knocks.len();
        self.knocks.retain(|knock| knock.username != username);
        self.knocks.len() != count
    }
}
