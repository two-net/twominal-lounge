//! The dummies in the training room, and the EXP that people get for beating them. This is the
//! only way to get any (TRN-4).
//!
//! These are the rules, what one dummy remembers, and how much EXP everyone has.
//! [`crate::visits`] knows who is where, and decides who can hit which dummy (SEC-2).
//!
//! As in [`crate::combat`], nothing about a dummy runs by itself, and the time tells whether it
//! is back. The web app does the same in `web/src/training.ts`.

use std::collections::{BTreeSet, HashMap};
use std::mem;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use toasty::Db;
use tokio::time::{MissedTickBehavior, interval};

use crate::combat::{health_after, milliseconds};
use crate::config;
use crate::database::reason;
use crate::level::Levels;
use crate::map::Tile;
use crate::models::User;
use crate::visits::Visits;

/// How often new EXP is saved. A crash loses what has come since the last time, and that can be
/// 10 seconds at most (REL-3). Saving takes a moment too, so this is well below that.
const SAVE_INTERVAL: Duration = Duration::from_secs(5);

/// The rules, which are the same for everyone.
#[derive(Debug, Clone, Copy)]
pub struct Training {
    /// Health of a dummy.
    pub dummy_health: f64,
    /// Time before a beaten dummy comes back.
    pub respawn: Duration,
    /// EXP for beating a dummy.
    pub exp_per_dummy: u64,
    pub levels: Levels,
}

impl Training {
    pub fn new(config: &config::Training) -> Self {
        Self {
            dummy_health: config.dummy_health,
            respawn: Duration::from_secs_f64(config.respawn_seconds),
            exp_per_dummy: config.exp_per_dummy.into(),
            levels: Levels::new(config),
        }
    }
}

/// How a dummy is doing, as everyone in the lounge is told. This is only true at the moment when
/// it is sent, and the apps count down from there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DummyState {
    /// Where it stands, which tells it apart from the others.
    #[serde(flatten)]
    pub tile: Tile,
    /// From 0 to 1, which is full. At 0, it is beaten.
    pub health: f64,
    /// Until it comes back, if it is beaten.
    pub returns_in_ms: u64,
}

/// A practice target, which does not hit back (TRN-1).
#[derive(Debug)]
pub struct Dummy {
    tile: Tile,
    full_health: f64,
    /// What was left after the last hit. This is 0 for one that was beaten.
    health: f64,
    /// When it comes back, if it was beaten.
    returns_at: Option<Instant>,
    /// Everyone who has hit it since it came back, by user ID.
    hit_by: BTreeSet<u64>,
}

impl Dummy {
    pub fn new(rules: &Training, tile: Tile) -> Self {
        Self {
            tile,
            full_health: rules.dummy_health,
            health: rules.dummy_health,
            returns_at: None,
            hit_by: BTreeSet::new(),
        }
    }

    pub fn tile(&self) -> Tile {
        self.tile
    }

    fn health(&self, now: Instant) -> f64 {
        match self.returns_at.is_some_and(|returns_at| now >= returns_at) {
            true => self.full_health,
            false => self.health,
        }
    }

    pub fn is_beaten(&self, now: Instant) -> bool {
        self.health(now) == 0.0
    }

    /// Whether there is nothing to tell about it.
    pub fn is_unhurt(&self, now: Instant) -> bool {
        self.health(now) == self.full_health
    }

    /// Takes away health. If that beats the dummy, this returns everyone who has hit it, and all
    /// of them get EXP (TRN-3). Otherwise, that is nobody yet.
    pub fn hit(
        &mut self,
        rules: &Training,
        user_id: u64,
        damage: f64,
        now: Instant,
    ) -> BTreeSet<u64> {
        self.health = health_after(self.health(now), damage, self.full_health);
        self.returns_at = None;
        self.hit_by.insert(user_id);
        if self.health > 0.0 {
            return BTreeSet::new();
        }
        self.returns_at = Some(now + rules.respawn);
        mem::take(&mut self.hit_by)
    }

    pub fn state(&self, now: Instant) -> DummyState {
        let returns_in_ms = self.returns_at.map(|at| milliseconds(at, now));
        DummyState {
            tile: self.tile,
            health: self.health(now) / self.full_health,
            returns_in_ms: returns_in_ms.unwrap_or(0),
        }
    }
}

/// How much EXP someone has.
#[derive(Debug, Clone, Copy)]
struct Total {
    exp: u64,
    /// How much of it is in the database for sure.
    saved: u64,
}

/// The total EXP of everyone who has been in the lounge since the service started, by user ID.
///
/// Nobody is ever removed. Their EXP may still have to be saved, and someone who returns could
/// have read it from the database just before that. This only takes a few bytes for each user.
#[derive(Debug, Default)]
pub struct Ledger(HashMap<u64, Total>);

impl Ledger {
    /// Notes how much EXP the database has for someone who enters, and returns how much they
    /// really have. EXP is never lost (TRN-4), so that is always the higher number.
    pub fn open(&mut self, user_id: u64, stored: u64) -> u64 {
        let total = self.0.entry(user_id).or_insert(Total {
            exp: stored,
            saved: stored,
        });
        total.exp = total.exp.max(stored);
        total.saved = total.saved.max(stored);
        total.exp
    }

    /// Gives someone more EXP, but not above `most`, where it stops counting (TRN-5). Returns how
    /// much they have now. There is no answer for someone who has never entered.
    pub fn add(&mut self, user_id: u64, exp: u64, most: u64) -> Option<u64> {
        let total = self.0.get_mut(&user_id)?;
        // Whoever has more than that already, from before the setting was changed, keeps it.
        total.exp = total.exp.max(most.min(total.exp + exp));
        Some(total.exp)
    }

    /// Everyone whose latest EXP is not in the database yet, and how much they have.
    pub fn unsaved(&self) -> Vec<(u64, u64)> {
        let unsaved = self.0.iter().filter(|(_, total)| total.saved < total.exp);
        unsaved.map(|(&id, total)| (id, total.exp)).collect()
    }

    /// Notes that the database has this much EXP for someone. They can have more by now.
    pub fn note_saved(&mut self, user_id: u64, exp: u64) {
        if let Some(total) = self.0.get_mut(&user_id) {
            total.saved = total.saved.max(exp);
        }
    }
}

/// Saves new EXP again and again, for as long as the service runs.
pub async fn run(mut db: Db, visits: Arc<Visits>) -> ! {
    let mut saves = interval(SAVE_INTERVAL);
    saves.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut has_failed = false;
    loop {
        saves.tick().await;
        let result = save(&mut db, &visits).await;
        // Once is enough for the log.
        match &result {
            Err(error) if !has_failed => {
                let reason = reason(error);
                tracing::error!("Cannot save EXP, and keeps trying: {reason}");
            }
            Ok(()) if has_failed => tracing::info!("EXP is saved again"),
            _ => {}
        }
        has_failed = result.is_err();
    }
}

/// Saves all EXP that is not in the database yet. After an error, the rest is still in the ledger
/// for the next time.
async fn save(db: &mut Db, visits: &Visits) -> toasty::Result<()> {
    for (user_id, total_exp) in visits.unsaved_exp() {
        // The total and not what is new, so that saving it twice changes nothing.
        User::filter_by_id(user_id)
            .filter(User::fields().total_exp().lt(total_exp))
            .update()
            .total_exp(total_exp)
            .exec(db)
            .await?;
        visits.note_saved_exp(user_id, total_exp);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::combat::tests::RULES as FIGHTING;
    use crate::config::Config;

    const MILLISECOND: Duration = Duration::from_millis(1);

    /// The starting values of the config file.
    pub const RULES: Training = Training {
        dummy_health: 50.0,
        respawn: Duration::from_secs(3),
        exp_per_dummy: 10,
        levels: crate::level::tests::LEVELS,
    };

    const TILE: Tile = Tile { x: 4, y: 2 };

    /// Everyone who gets EXP for a hit with the damage of a level.
    fn hit(dummy: &mut Dummy, user_id: u64, level: u32, now: Instant) -> Vec<u64> {
        let earners = dummy.hit(&RULES, user_id, FIGHTING.damage(level), now);
        earners.into_iter().collect()
    }

    #[test]
    fn the_rules_come_from_the_config_file() {
        let config = "database.user = 'lounge'\ndatabase.password = 'secret'\n";
        let rules = Training::new(&Config::parse(config).unwrap().training);
        assert_eq!(format!("{rules:?}"), format!("{RULES:?}"));
    }

    #[test]
    fn higher_levels_beat_a_dummy_with_fewer_hits() {
        let now = Instant::now();
        for (level, expected) in [(1, 5), (13, 5), (14, 4), (34, 4), (35, 3), (50, 3)] {
            let mut dummy = Dummy::new(&RULES, TILE);
            let mut count = 1;
            while hit(&mut dummy, 1, level, now).is_empty() {
                assert!(!dummy.is_beaten(now), "{level}");
                count += 1;
            }
            assert!(dummy.is_beaten(now), "{level}");
            assert_eq!(count, expected, "{level}");
        }
    }

    #[test]
    fn a_beaten_dummy_comes_back_with_full_health() {
        let now = Instant::now();
        let mut dummy = Dummy::new(&RULES, TILE);
        assert!(dummy.is_unhurt(now));
        hit(&mut dummy, 1, 1, now);
        let hurt = DummyState {
            tile: TILE,
            health: 0.8,
            returns_in_ms: 0,
        };
        // It does not get better by itself.
        assert_eq!(dummy.state(now + 100 * RULES.respawn), hurt);

        dummy.hit(&RULES, 1, 1000.0, now);
        let beaten = DummyState {
            tile: TILE,
            health: 0.0,
            returns_in_ms: 3000,
        };
        assert_eq!(dummy.state(now), beaten);
        let back = now + RULES.respawn;
        assert!(dummy.is_beaten(back - MILLISECOND));
        assert!(dummy.is_unhurt(back));
        // The next hit starts from full health.
        hit(&mut dummy, 1, 1, back);
        assert_eq!(dummy.state(back), hurt);
    }

    #[test]
    fn everyone_who_has_hit_a_dummy_gets_exp_once() {
        let now = Instant::now();
        let mut dummy = Dummy::new(&RULES, TILE);
        for user_id in [2, 1, 2, 2] {
            assert!(hit(&mut dummy, user_id, 1, now).is_empty());
        }
        assert_eq!(hit(&mut dummy, 1, 1, now), [1, 2]);

        // It starts over when it comes back.
        let back = now + RULES.respawn;
        for _ in 0..4 {
            assert!(hit(&mut dummy, 3, 1, back).is_empty());
        }
        assert_eq!(hit(&mut dummy, 3, 1, back), [3]);
    }

    #[test]
    fn exp_stops_counting_but_is_never_lost() {
        let mut ledger = Ledger::default();
        assert_eq!(ledger.add(1, 10, 100), None);
        assert_eq!(ledger.open(1, 85), 85);
        assert_eq!(ledger.add(1, 10, 100), Some(95));
        assert_eq!(ledger.add(1, 10, 100), Some(100));
        assert_eq!(ledger.add(1, 10, 100), Some(100));
        // The highest level was a higher one before.
        assert_eq!(ledger.open(2, 500), 500);
        assert_eq!(ledger.add(2, 10, 100), Some(500));
        assert_eq!(ledger.unsaved(), [(1, 100)]);
    }

    #[test]
    fn someone_who_returns_has_their_latest_exp() {
        let mut ledger = Ledger::default();
        ledger.open(1, 100);
        ledger.add(1, 10, 1000);
        // The database does not have it yet.
        assert_eq!(ledger.open(1, 100), 110);
        assert_eq!(ledger.unsaved(), [(1, 110)]);
        // It was read just before this.
        ledger.note_saved(1, 110);
        assert_eq!(ledger.open(1, 100), 110);
        assert!(ledger.unsaved().is_empty());
        // Someone has changed it there.
        assert_eq!(ledger.open(1, 200), 200);
        assert!(ledger.unsaved().is_empty());
    }

    #[test]
    fn exp_that_comes_while_saving_is_saved_the_next_time() {
        let mut ledger = Ledger::default();
        ledger.open(1, 0);
        ledger.add(1, 10, 1000);
        assert_eq!(ledger.unsaved(), [(1, 10)]);
        ledger.add(1, 10, 1000);
        ledger.note_saved(1, 10);
        assert_eq!(ledger.unsaved(), [(1, 20)]);
        ledger.note_saved(1, 20);
        assert!(ledger.unsaved().is_empty());
    }
}
