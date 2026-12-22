//! Who is in the lounge. An account has one visit at a time (ACC-7).
//!
//! This is kept in memory only, because the database holds nothing of the kind
//! (DAT-1) and only one copy of the service runs (ARC-4).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::sync::{Notify, broadcast};

use crate::models::Appearance;

/// News that a busy connection can catch up on. One that misses more starts over
/// with [`Visits::watch`].
const NEWS_BACKLOG: usize = 256;

/// Someone in the lounge, as everyone there sees them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Person {
    /// Unique, and it never changes.
    pub username: String,
    #[serde(flatten)]
    pub appearance: Appearance,
}

/// What everyone in the lounge is told about the others, and about themselves.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// Someone has entered, or appears in a new way.
    Person(Person),
    Left {
        username: String,
    },
}

pub struct Visits {
    /// By user ID.
    current: Mutex<HashMap<u64, Place>>,
    /// Only used while `current` is locked, so that the news are in order.
    news: broadcast::Sender<News>,
}

/// What an account has while it is in the lounge.
struct Place {
    person: Person,
    /// Tells the visit that it has ended.
    end: Arc<Notify>,
}

impl Default for Visits {
    fn default() -> Self {
        Self {
            current: Mutex::default(),
            news: broadcast::Sender::new(NEWS_BACKLOG),
        }
    }
}

impl Visits {
    /// Starts a visit, and tells everyone. If the account has one already, that
    /// one ends at this moment, even if its device takes a while to notice.
    pub fn enter(&self, user_id: u64, person: Person) -> Visit<'_> {
        let end = Arc::new(Notify::new());
        let place = Place {
            person: person.clone(),
            end: end.clone(),
        };
        let mut current = self.current.lock().unwrap();
        if let Some(last) = current.insert(user_id, place) {
            // This also reaches a visit that is not waiting for it right now.
            last.end.notify_one();
        }
        self.announce(News::Person(person));
        Visit {
            visits: self,
            user_id,
            end,
        }
    }

    /// Shows everyone the new appearance of a user, if they are in the lounge.
    pub fn change(&self, user_id: u64, appearance: Appearance) {
        let mut current = self.current.lock().unwrap();
        if let Some(place) = current.get_mut(&user_id) {
            place.person.appearance = appearance;
            self.announce(News::Person(place.person.clone()));
        }
    }

    /// Everyone who is in the lounge now, and the news from this moment on.
    pub fn watch(&self) -> (Vec<Person>, broadcast::Receiver<News>) {
        let current = self.current.lock().unwrap();
        let people = current.values().map(|place| place.person.clone());
        (people.collect(), self.news.subscribe())
    }

    fn announce(&self, news: News) {
        // An error only means that nobody is watching.
        let _ = self.news.send(news);
    }
}

/// The time that a user spends in the lounge on one device. Drop it when the
/// device leaves.
pub struct Visit<'a> {
    visits: &'a Visits,
    user_id: u64,
    end: Arc<Notify>,
}

impl Visit<'_> {
    /// Returns once the account has entered from another device.
    pub async fn ended(&self) {
        self.end.notified().await;
    }
}

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        let mut current = self.visits.current.lock().unwrap();
        // The place can belong to another device by now.
        if let Some(place) = current.get(&self.user_id)
            && Arc::ptr_eq(&place.end, &self.end)
            && let Some(Place { person, .. }) = current.remove(&self.user_id)
        {
            let username = person.username;
            self.visits.announce(News::Left { username });
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;
    use crate::models::{Hair, HairColor, Look, Outfit, OutfitColor, PetKind, Skin};

    const APPEARANCE: Appearance = Appearance {
        look: Look {
            skin: Skin::Tan,
            hair: Hair::Bob,
            hair_color: HairColor::Pink,
            outfit: Outfit::Hoodie,
            outfit_color: OutfitColor::Blue,
        },
        pet: None,
    };

    fn person(username: &str) -> Person {
        Person {
            username: username.to_owned(),
            appearance: APPEARANCE,
        }
    }

    fn has_ended(visit: &Visit) -> bool {
        visit.ended().now_or_never().is_some()
    }

    #[test]
    fn a_visit_ends_when_the_same_account_enters_again() {
        let visits = Visits::default();
        let first = visits.enter(1, person("one"));
        let other = visits.enter(2, person("two"));
        assert!(!has_ended(&first));

        let second = visits.enter(1, person("one"));
        assert!(has_ended(&first));
        assert!(!has_ended(&second));

        let third = visits.enter(1, person("one"));
        assert!(has_ended(&second));
        assert!(!has_ended(&third));
        assert!(!has_ended(&other));
    }

    #[test]
    fn a_device_that_leaves_late_does_not_take_the_new_visit_with_it() {
        let visits = Visits::default();
        let first = visits.enter(1, person("one"));
        let second = visits.enter(1, person("one"));
        let (_, mut news) = visits.watch();
        drop(first);
        assert!(!has_ended(&second));
        // Nobody else may think that the user has left.
        assert!(news.try_recv().is_err());
        assert_eq!(visits.watch().0, [person("one")]);

        // The service still knows about the second visit, so it can end it.
        let third = visits.enter(1, person("one"));
        assert!(has_ended(&second));
        drop(second);
        drop(third);
        assert!(visits.current.lock().unwrap().is_empty());
    }

    #[test]
    fn everyone_learns_who_enters_changes_and_leaves() {
        let visits = Visits::default();
        let _first = visits.enter(1, person("one"));
        let (people, mut news) = visits.watch();
        assert_eq!(people, [person("one")]);

        let second = visits.enter(2, person("two"));
        assert_eq!(news.try_recv().unwrap(), News::Person(person("two")));

        let appearance = Appearance {
            pet: Some(PetKind::Fox),
            ..APPEARANCE
        };
        let changed = Person {
            appearance,
            ..person("two")
        };
        visits.change(2, appearance);
        assert_eq!(news.try_recv().unwrap(), News::Person(changed.clone()));
        // Those who come later see it too.
        assert!(visits.watch().0.contains(&changed));

        drop(second);
        let username = "two".to_owned();
        assert_eq!(news.try_recv().unwrap(), News::Left { username });
        assert_eq!(visits.watch().0, [person("one")]);

        // Someone who is not in the lounge does not appear there by changing.
        visits.change(2, appearance);
        assert!(news.try_recv().is_err());
        assert_eq!(visits.watch().0, [person("one")]);
    }
}
