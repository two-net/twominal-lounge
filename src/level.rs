//! Levels. They are worked out from the total EXP and never stored (DAT-3).

use crate::config::Training;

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

    /// The level of a user. Going from level n to the next one takes n times the
    /// step (TRN-5).
    pub fn level(&self, total_exp: u64) -> u32 {
        let mut level = 1;
        let mut left = total_exp;
        while level < self.highest && left >= u64::from(level) * self.step {
            left -= u64::from(level) * self.step;
            level += 1;
        }
        level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVELS: Levels = Levels {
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
            assert_eq!(LEVELS.level(total_exp), level, "{total_exp}");
        }
    }

    #[test]
    fn there_is_a_highest_level() {
        assert_eq!(LEVELS.level(122_499), 49);
        assert_eq!(LEVELS.level(122_500), 50);
        assert_eq!(LEVELS.level(u64::MAX), 50);
    }
}
