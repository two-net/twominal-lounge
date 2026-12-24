//! Fights between users, which are only for fun (PVP-7). Nothing about them is ever stored
//! (DAT-2). The attack works in the same way on the dummies of [`crate::training`].
//!
//! These are the rules, and what one user in a fight remembers. [`crate::visits`] knows who is
//! where, and decides who can hit whom (SEC-2).
//!
//! Nothing here runs by itself. What has happened since the last hit is worked out from the
//! time, so nobody has to be told when health is full again or when protection ends. The web app
//! does the same in `web/src/fighting.ts`.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::config::Config;

/// Health below this share of the full health is none at all. Calculating with fractions leaves
/// such rests, and nobody should need another hit for them.
const NO_HEALTH: f64 = 1e-9;

/// The rules, which are the same for everyone.
#[derive(Debug, Clone, Copy)]
pub struct Fighting {
    /// Health taken by one hit from a level 1 user.
    pub damage: f64,
    /// How far an attack reaches.
    pub reach_tiles: f64,
    /// Shortest time between two attacks.
    pub cooldown: Duration,
    /// Health of a level 1 user.
    pub health: f64,
    /// Time without being hit before health refills.
    pub heal: Duration,
    /// Time spent knocked out.
    pub knockout: Duration,
    /// Protection after arriving or getting up.
    pub protect: Duration,
    /// Extra health and damage for each level above 1, where 1 is as much as at level 1.
    pub strength_per_level: f64,
}

impl Fighting {
    pub fn new(config: &Config) -> Self {
        Self {
            damage: config.combat.damage,
            reach_tiles: config.combat.reach_tiles,
            cooldown: Duration::from_millis(config.combat.cooldown_ms.into()),
            health: config.pvp.health,
            heal: Duration::from_secs_f64(config.pvp.heal_seconds),
            knockout: Duration::from_secs_f64(config.pvp.knockout_seconds),
            protect: Duration::from_secs_f64(config.pvp.protect_seconds),
            strength_per_level: config.training.strength_percent / 100.0,
        }
    }

    /// How much more health and damage a level has than level 1 (PVP-3).
    fn strength(&self, level: u32) -> f64 {
        1.0 + f64::from(level.saturating_sub(1)) * self.strength_per_level
    }

    /// The most health that a user can have.
    fn full_health(&self, level: u32) -> f64 {
        self.health * self.strength(level)
    }

    /// Health taken by one hit from a user.
    pub fn damage(&self, level: u32) -> f64 {
        self.damage * self.strength(level)
    }
}

/// How someone is doing in fights, as everyone in the lounge is told. This is only true at the
/// moment when it is sent, and the apps count down from there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Condition {
    /// From 0 to 1, which is full. At 0, they are knocked out.
    pub health: f64,
    /// Until health is full again if nobody hits them, or until they get up.
    pub recovers_in_ms: u64,
    /// Until the protection ends that they have from arriving or getting up. For someone who is
    /// knocked out, this goes on after they get up. Where they are and their status can protect
    /// them too, and the apps know both.
    pub protected_ms: u64,
}

/// What one user in the lounge remembers of their fights.
#[derive(Debug)]
pub struct Fighter {
    full_health: f64,
    /// What was left after the last hit. This is 0 for someone who was knocked out.
    health: f64,
    /// When health is full again after that. Whoever is knocked out gets up then.
    recovers_at: Instant,
    /// Nobody can hit them before this, unless they attack first.
    protected_until: Instant,
}

impl Fighter {
    /// Someone who has just arrived.
    pub fn new(rules: &Fighting, level: u32, now: Instant) -> Self {
        let full_health = rules.full_health(level);
        Self {
            full_health,
            health: full_health,
            recovers_at: now,
            protected_until: now + rules.protect,
        }
    }

    fn health(&self, now: Instant) -> f64 {
        match now < self.recovers_at {
            true => self.health,
            false => self.full_health,
        }
    }

    pub fn is_knocked_out(&self, now: Instant) -> bool {
        self.health(now) == 0.0
    }

    /// Whether a hit would do nothing, because they are knocked out or have just arrived or got
    /// up.
    pub fn is_safe(&self, now: Instant) -> bool {
        self.is_knocked_out(now) || now < self.protected_until
    }

    /// Ends the protection of someone who attacks.
    pub fn expose(&mut self, now: Instant) {
        self.protected_until = self.protected_until.min(now);
    }

    /// Makes them as strong as a new level, with full health (TRN-7). Whoever is knocked out
    /// still gets up as late as before.
    pub fn level_up(&mut self, rules: &Fighting, level: u32, now: Instant) {
        let is_knocked_out = self.is_knocked_out(now);
        self.full_health = rules.full_health(level);
        if !is_knocked_out {
            self.health = self.full_health;
            self.recovers_at = now;
        }
    }

    /// Takes away health. Whoever has none left is knocked out (PVP-6).
    pub fn hit(&mut self, rules: &Fighting, damage: f64, now: Instant) {
        self.health = health_after(self.health(now), damage, self.full_health);
        self.recovers_at = now + rules.heal;
        if self.health == 0.0 {
            self.recovers_at = now + rules.knockout;
            self.protected_until = self.recovers_at + rules.protect;
        }
    }

    pub fn condition(&self, now: Instant) -> Condition {
        Condition {
            health: self.health(now) / self.full_health,
            recovers_in_ms: milliseconds(self.recovers_at, now),
            protected_ms: milliseconds(self.protected_until, now),
        }
    }
}

/// How much health is left after a hit.
pub fn health_after(health: f64, damage: f64, full_health: f64) -> f64 {
    let left = health - damage;
    match left <= full_health * NO_HEALTH {
        true => 0.0,
        false => left,
    }
}

/// How long it takes until a time, or 0 if it is over.
pub fn milliseconds(until: Instant, now: Instant) -> u64 {
    let left = until.saturating_duration_since(now).as_millis();
    left.try_into().unwrap_or(u64::MAX)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const MILLISECOND: Duration = Duration::from_millis(1);

    /// The starting values of the config file.
    pub const RULES: Fighting = Fighting {
        damage: 10.0,
        reach_tiles: 1.5,
        cooldown: Duration::from_millis(500),
        health: 100.0,
        heal: Duration::from_secs(10),
        knockout: Duration::from_secs(3),
        protect: Duration::from_secs(5),
        strength_per_level: 0.02,
    };

    /// How many hits it takes to knock someone out.
    fn hits(attacker: u32, target: u32) -> usize {
        let now = Instant::now();
        let mut target = Fighter::new(&RULES, target, now);
        let mut count = 0;
        while !target.is_knocked_out(now) {
            target.hit(&RULES, RULES.damage(attacker), now);
            count += 1;
        }
        count
    }

    #[test]
    fn the_rules_come_from_the_config_file() {
        let config = "database.user = 'lounge'\ndatabase.password = 'secret'\n";
        let rules = Fighting::new(&Config::parse(config).unwrap());
        assert_eq!(format!("{rules:?}"), format!("{RULES:?}"));
    }

    #[test]
    fn higher_levels_are_stronger() {
        let now = Instant::now();
        for (level, health, damage, hits_on_first, hits_from_first) in [
            (1, 100.0, 10.0, 10, 10),
            (10, 118.0, 11.8, 9, 12),
            (25, 148.0, 14.8, 7, 15),
            (50, 198.0, 19.8, 6, 20),
        ] {
            let full_health = Fighter::new(&RULES, level, now).full_health;
            assert!((full_health - health).abs() < 1e-9, "{level}");
            assert!((RULES.damage(level) - damage).abs() < 1e-9, "{level}");
            assert_eq!(hits(level, 1), hits_on_first, "{level}");
            assert_eq!(hits(1, level), hits_from_first, "{level}");
        }
    }

    #[test]
    fn users_of_the_same_level_always_need_the_same_number_of_hits() {
        for level in 1..=50 {
            assert_eq!(hits(level, level), 10, "{level}");
        }
    }

    #[test]
    fn health_is_full_again_some_time_after_the_last_hit() {
        let start = Instant::now();
        let mut fighter = Fighter::new(&RULES, 1, start);
        fighter.hit(&RULES, 10.0, start);
        // The time starts again with every hit.
        let last_hit = start + 9 * SECOND;
        fighter.hit(&RULES, 10.0, last_hit);
        let condition = fighter.condition(last_hit + 4 * SECOND);
        assert_eq!((condition.health, condition.recovers_in_ms), (0.8, 6000));

        let healed = last_hit + RULES.heal;
        assert_eq!(fighter.condition(healed - MILLISECOND).health, 0.8);
        let condition = fighter.condition(healed);
        assert_eq!((condition.health, condition.recovers_in_ms), (1.0, 0));
        // The next hit starts from full health too.
        fighter.hit(&RULES, 10.0, healed);
        assert_eq!(fighter.condition(healed).health, 0.9);
    }

    #[test]
    fn someone_who_is_knocked_out_gets_up_with_full_health_and_protection() {
        let now = Instant::now();
        let mut fighter = Fighter::new(&RULES, 1, now);
        fighter.expose(now);
        fighter.hit(&RULES, 1000.0, now);
        let knocked_out = Condition {
            health: 0.0,
            recovers_in_ms: 3000,
            protected_ms: 8000,
        };
        assert_eq!(fighter.condition(now), knocked_out);

        let up = now + RULES.knockout;
        assert!(fighter.is_knocked_out(up - MILLISECOND));
        assert!(!fighter.is_knocked_out(up));
        let protected = Condition {
            health: 1.0,
            recovers_in_ms: 0,
            protected_ms: 5000,
        };
        assert_eq!(fighter.condition(up), protected);
        assert!(fighter.is_safe(up + RULES.protect - MILLISECOND));
        assert!(!fighter.is_safe(up + RULES.protect));
    }

    #[test]
    fn a_new_level_refills_health_to_the_new_maximum() {
        let now = Instant::now();
        let mut fighter = Fighter::new(&RULES, 1, now);
        fighter.hit(&RULES, 90.0, now);
        fighter.level_up(&RULES, 2, now);
        assert!((fighter.health(now) - 102.0).abs() < 1e-9);
        let condition = fighter.condition(now);
        assert_eq!((condition.health, condition.recovers_in_ms), (1.0, 0));

        // Nobody gets up early.
        fighter.hit(&RULES, 1000.0, now);
        let knocked_out = fighter.condition(now);
        fighter.level_up(&RULES, 3, now);
        assert_eq!(fighter.condition(now), knocked_out);
        let up = now + RULES.knockout;
        assert!((fighter.health(up) - 104.0).abs() < 1e-9);
    }

    #[test]
    fn protection_ends_after_a_while_or_with_an_attack() {
        let now = Instant::now();
        let mut fighter = Fighter::new(&RULES, 1, now);
        assert!(fighter.is_safe(now + RULES.protect - MILLISECOND));
        assert!(!fighter.is_safe(now + RULES.protect));

        fighter.expose(now + SECOND);
        assert!(!fighter.is_safe(now + SECOND));
        assert_eq!(fighter.condition(now + SECOND).protected_ms, 0);
        // An attack never brings it back.
        fighter.expose(now + 2 * SECOND);
        assert!(!fighter.is_safe(now + SECOND));
    }
}
