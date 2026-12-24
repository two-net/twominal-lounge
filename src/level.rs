//! Levels. They are worked out from the total EXP and never stored (DAT-3).

use serde::Serialize;

use crate::config::Training;

/// How far someone has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub level: u32,
    pub total_exp: u64,
    /// EXP since they have reached this level.
    pub exp: u64,
    /// How much of that the next level takes. There is none after the highest one.
    pub needed: Option<u64>,
}

/// How much EXP the levels take.
#[derive(Debug, Clone, Copy)]
pub struct Levels {
    step: u64,
    highest: u32,
}

impl Levels {
    pub fn new(config: &Training) -> Self {
        Self {
            step: config.level_step.into(),
            highest: config.max_level,
        }
    }

    /// The level of a user, and what they have towards the next one. Going from level n to
    /// that takes n times the step (TRN-5).
    pub fn progress(&self, total_exp: u64) -> Progress {
        let mut level = 1;
        let mut exp = total_exp;
        let needed = loop {
            let needed = u64::from(level) * self.step;
            if level == self.highest {
                break None;
            }
            if exp < needed {
                break Some(needed);
            }
            exp -= needed;
            level += 1;
        };
        Progress {
            level,
            total_exp,
            exp,
            needed,
        }
    }

    /// What it takes to reach the highest level, where EXP stops counting (TRN-5).
    pub fn most_exp(&self) -> u64 {
        let highest = u64::from(self.highest);
        highest * (highest - 1) / 2 * self.step
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The starting values of the config file.
    pub const LEVELS: Levels = Levels {
        step: 100,
        highest: 50,
    };

    #[test]
    fn each_level_takes_more_exp_than_the_last() {
        for (total_exp, level) in [
            (0, 1),
            (99, 1),
            (100, 2),
            (299, 2),
            (300, 3),
            (999, 4),
            (1_000, 5),
            (4_499, 9),
            (4_500, 10),
        ] {
            assert_eq!(LEVELS.progress(total_exp).level, level, "{total_exp}");
        }
    }

    #[test]
    fn there_is_a_highest_level() {
        assert_eq!(LEVELS.most_exp(), 122_500);
        assert_eq!(LEVELS.progress(122_499).level, 49);
        for total_exp in [122_500, u64::MAX] {
            let progress = LEVELS.progress(total_exp);
            assert_eq!((progress.level, progress.needed), (50, None));
        }

        let one = Levels {
            highest: 1,
            ..LEVELS
        };
        assert_eq!(one.most_exp(), 0);
        assert_eq!(one.progress(1_000).level, 1);
    }

    #[test]
    fn exp_counts_towards_the_next_level() {
        for (total_exp, exp, needed) in [
            (0, 0, 100),
            (90, 90, 100),
            (100, 0, 200),
            (290, 190, 200),
            (4_510, 10, 1_000),
        ] {
            let progress = LEVELS.progress(total_exp);
            assert_eq!(progress.total_exp, total_exp);
            assert_eq!((progress.exp, progress.needed), (exp, Some(needed)));
        }
    }
}
