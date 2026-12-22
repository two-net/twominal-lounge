//! Limits on how often something may happen (SEC-5).
//!
//! They are kept in memory only, because the database holds nothing of the kind
//! (DAT-1) and only one copy of the service runs (ARC-4). A restart forgets them.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Lets something happen at most `most` times within `window`, for each key.
pub struct Limit<K> {
    most: usize,
    window: Duration,
    /// When it happened, oldest first.
    times: Mutex<HashMap<K, VecDeque<Instant>>>,
}

impl<K: Eq + Hash> Limit<K> {
    pub fn new(most: usize, window: Duration) -> Self {
        Self {
            most,
            window,
            times: Mutex::default(),
        }
    }

    /// Takes a place for something that happens `now`. Returns false if there
    /// is none left.
    ///
    /// Take the place before doing the work, or many attempts at the same
    /// moment would all get through.
    #[must_use]
    pub fn take(&self, key: K, now: Instant) -> bool {
        let mut all = self.times.lock().unwrap();
        all.retain(|_, times| {
            while let Some(&oldest) = times.front()
                && now.saturating_duration_since(oldest) >= self.window
            {
                times.pop_front();
            }
            !times.is_empty()
        });

        let times = all.entry(key).or_default();
        let has_place = times.len() < self.most;
        if has_place {
            times.push_back(now);
        }
        has_place
    }

    /// Gives back the place that was taken at `taken`, because the attempt
    /// turned out not to count.
    pub fn give_back(&self, key: &K, taken: Instant) {
        if let Some(times) = self.times.lock().unwrap().get_mut(key)
            && let Some(index) = times.iter().position(|&time| time == taken)
        {
            times.remove(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);
    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_place_is_free_again_once_the_window_has_passed() {
        let limit = Limit::new(2, MINUTE);
        let start = Instant::now();
        assert!(limit.take("a", start));
        assert!(limit.take("a", start + 10 * SECOND));
        assert!(!limit.take("a", start + 59 * SECOND));
        // Being refused does not count, so waiting always helps.
        assert!(limit.take("a", start + MINUTE));
        assert!(!limit.take("a", start + MINUTE + 9 * SECOND));
        assert!(limit.take("a", start + MINUTE + 10 * SECOND));
    }

    #[test]
    fn each_key_has_its_own_places() {
        let limit = Limit::new(1, MINUTE);
        let now = Instant::now();
        assert!(limit.take("a", now));
        assert!(limit.take("b", now));
        assert!(!limit.take("a", now));
    }

    #[test]
    fn a_place_can_be_given_back() {
        let limit = Limit::new(2, MINUTE);
        let start = Instant::now();
        let later = start + 30 * SECOND;
        assert!(limit.take("a", start));
        assert!(limit.take("a", later));
        limit.give_back(&"a", start);
        assert!(limit.take("a", later));
        // Only the given place is free: both that are left are from `later`.
        assert!(!limit.take("a", start + MINUTE));
    }

    #[test]
    fn what_has_passed_is_forgotten() {
        let limit = Limit::new(1, MINUTE);
        let start = Instant::now();
        for key in 0..100 {
            assert!(limit.take(key, start));
        }
        assert!(limit.take(100, start + MINUTE));
        assert_eq!(limit.times.lock().unwrap().len(), 1);
    }
}
