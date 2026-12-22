//! Who is in the lounge. An account has one visit at a time (ACC-7).
//!
//! This is kept in memory only, because the database holds nothing of the kind
//! (DAT-1) and only one copy of the service runs (ARC-4).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

#[derive(Default)]
pub struct Visits {
    /// What tells each visit that it has ended, by user ID.
    current: Mutex<HashMap<u64, Arc<Notify>>>,
}

impl Visits {
    /// Starts a visit. If the account has one already, that one ends at this
    /// moment, even if its device takes a while to notice.
    pub fn enter(&self, user_id: u64) -> Visit<'_> {
        let end = Arc::new(Notify::new());
        let last = self.current.lock().unwrap().insert(user_id, end.clone());
        if let Some(last) = last {
            // This also reaches a visit that is not waiting for it right now.
            last.notify_one();
        }
        Visit {
            visits: self,
            user_id,
            end,
        }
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
        if let Some(end) = current.get(&self.user_id)
            && Arc::ptr_eq(end, &self.end)
        {
            current.remove(&self.user_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    fn has_ended(visit: &Visit) -> bool {
        visit.ended().now_or_never().is_some()
    }

    #[test]
    fn a_visit_ends_when_the_same_account_enters_again() {
        let visits = Visits::default();
        let first = visits.enter(1);
        let other = visits.enter(2);
        assert!(!has_ended(&first));

        let second = visits.enter(1);
        assert!(has_ended(&first));
        assert!(!has_ended(&second));

        let third = visits.enter(1);
        assert!(has_ended(&second));
        assert!(!has_ended(&third));
        assert!(!has_ended(&other));
    }

    #[test]
    fn a_device_that_leaves_late_does_not_take_the_new_visit_with_it() {
        let visits = Visits::default();
        let first = visits.enter(1);
        let second = visits.enter(1);
        drop(first);
        assert!(!has_ended(&second));

        // The service still knows about the second visit, so it can end it.
        let third = visits.enter(1);
        assert!(has_ended(&second));
        drop(second);
        drop(third);
        assert!(visits.current.lock().unwrap().is_empty());
    }
}
