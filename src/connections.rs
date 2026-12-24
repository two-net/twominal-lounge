//! Who is connected, and so can hear and see each other (VOC-1). [`crate::visits`] asks for
//! this whenever someone moves or changes, and [`crate::relay`] sends sound, video and
//! shares to nobody else.

use std::collections::{HashSet, VecDeque};

use crate::map::Tile;

/// Two people who are connected, by user ID. The lower one comes first, so there is no
/// way to say that only one of them hears the other (VOC-2).
pub type Pair = (u64, u64);

/// What it depends on who someone is connected to.
#[derive(Debug, Clone)]
pub struct Someone<'a> {
    pub user_id: u64,
    pub tile: Tile,
    /// The number of the area on the map, or none for the lounge floor.
    pub area: Option<usize>,
    pub is_in_meeting_room: bool,
    pub do_not_disturb: bool,
    /// Those who this user has blocked. It is enough if one of the two has blocked the other.
    pub blocks: &'a HashSet<u64>,
}

#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// Distance at which connections outside of meeting rooms end.
    pub range_tiles: f64,
    /// Most people in a meeting room. Elsewhere, a user plus everyone they are connected
    /// to.
    pub max_people: usize,
}

impl Rules {
    /// Connects everyone who may be connected, the nearest ones first (VOC-4). `last` is
    /// who was connected until now.
    ///
    /// Someone can be without a connection to a person nearby, because that person has
    /// others who are nearer. It is the same from both sides.
    pub fn connect(&self, people: &[Someone], last: &HashSet<Pair>) -> HashSet<Pair> {
        // The service does this for every step that anyone takes, so it has to be quick in a
        // crowd too. This is why people have an index in here, and pairs are only sorted by
        // what matters.
        let mut people: Vec<_> = people.iter().collect();
        people.sort_unstable_by_key(|someone| someone.user_id);
        let mut last_partners = vec![Vec::new(); people.len()];
        for &(low, high) in last {
            if let Ok(index) = people.binary_search_by_key(&low, |someone| someone.user_id) {
                last_partners[index].push(high);
            }
        }

        let mut possible = Vec::new();
        for (index, one) in people.iter().enumerate() {
            for (other_index, other) in people.iter().enumerate().skip(index + 1) {
                if let Some(distance) = self.distance(one, other) {
                    let is_new = !last_partners[index].contains(&other.user_id);
                    possible.push(((distance, is_new), index, other_index));
                }
            }
        }
        // At the same distance, those who are talking already stay together. All others keep
        // the order of their IDs, so that nothing changes without a reason.
        possible.sort_by_key(|&(key, ..)| key);

        let mut counts = vec![0; people.len()];
        let mut connected = HashSet::new();
        for (_, one, other) in possible {
            // Both count themselves too.
            if counts[one] + 1 < self.max_people && counts[other] + 1 < self.max_people {
                counts[one] += 1;
                counts[other] += 1;
                connected.insert((people[one].user_id, people[other].user_id));
            }
        }
        connected
    }

    /// The square of the distance between two people, if nothing keeps them apart.
    fn distance(&self, one: &Someone, other: &Someone) -> Option<i64> {
        if one.area != other.area {
            return None;
        }
        let x = i64::from(one.tile.x) - i64::from(other.tile.x);
        let y = i64::from(one.tile.y) - i64::from(other.tile.y);
        let distance = x * x + y * y;
        let is_near = (distance as f64) < self.range_tiles * self.range_tiles;
        let can_talk = is_near && !one.do_not_disturb && !other.do_not_disturb;
        // Everyone in a meeting room hears everyone else there.
        let is_connected = one.is_in_meeting_room || can_talk;
        let is_blocked =
            || one.blocks.contains(&other.user_id) || other.blocks.contains(&one.user_id);
        (is_connected && !is_blocked()).then_some(distance)
    }
}

/// The places for the voices that a user hears, and for the video and the shares of the same
/// people. An
/// app has a fixed number of them, and keeps each person in the same one for as long as the
/// connection lasts.
#[derive(Debug)]
pub struct Slots {
    /// Whose voice is in each slot, by user ID.
    voices: Vec<Option<u64>>,
    /// The slots without a voice. The first one has been free for the longest, so nothing
    /// of the last voice is on its way any more when it is used again.
    free: VecDeque<usize>,
}

impl Slots {
    pub fn new(count: usize) -> Self {
        Self {
            voices: vec![None; count],
            free: (0..count).collect(),
        }
    }

    pub fn voices(&self) -> &[Option<u64>] {
        &self.voices
    }

    /// Makes room for exactly these voices, and returns whether that changed anything.
    pub fn fill(&mut self, voices: &HashSet<u64>) -> bool {
        let mut has_changed = false;
        for (slot, voice) in self.voices.iter_mut().enumerate() {
            if voice.is_some_and(|user_id| !voices.contains(&user_id)) {
                *voice = None;
                self.free.push_back(slot);
                has_changed = true;
            }
        }
        let is_new = |user_id: &&u64| !self.voices.contains(&Some(**user_id));
        let mut new: Vec<_> = voices.iter().filter(is_new).copied().collect();
        new.sort_unstable();
        for user_id in new {
            // There are as many slots as connections, so one is always free.
            let Some(slot) = self.free.pop_front() else {
                break;
            };
            self.voices[slot] = Some(user_id);
            has_changed = true;
        }
        has_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        range_tiles: 6.0,
        max_people: 10,
    };

    static NOBODY: std::sync::LazyLock<HashSet<u64>> = std::sync::LazyLock::new(HashSet::new);

    /// Someone on the lounge floor.
    fn someone(user_id: u64, x: i32, y: i32) -> Someone<'static> {
        Someone {
            user_id,
            tile: Tile { x, y },
            area: None,
            is_in_meeting_room: false,
            do_not_disturb: false,
            blocks: &NOBODY,
        }
    }

    /// The same, in one of the rooms.
    fn in_area(area: usize, is_in_meeting_room: bool, someone: Someone<'_>) -> Someone<'_> {
        Someone {
            area: Some(area),
            is_in_meeting_room,
            ..someone
        }
    }

    fn are_connected(one: &Someone, other: &Someone) -> bool {
        let people = [one.clone(), other.clone()];
        let connected = RULES.connect(&people, &HashSet::new());
        assert!(connected.len() <= 1);
        !connected.is_empty()
    }

    #[test]
    fn a_connection_ends_at_the_range() {
        for (x, y, expected) in [
            (0, 0, true),
            (5, 0, true),
            (0, -5, true),
            // 5.83 and 6.08 tiles
            (5, 3, true),
            (6, 1, false),
            (6, 0, false),
            (-6, 0, false),
            (40, 30, false),
        ] {
            let (one, other) = (someone(1, 10, 10), someone(2, 10 + x, 10 + y));
            assert_eq!(are_connected(&one, &other), expected, "{x}, {y}");
            assert_eq!(are_connected(&other, &one), expected, "{x}, {y}");
        }
    }

    #[test]
    fn people_in_different_areas_are_never_connected() {
        let floor = someone(1, 1, 1);
        let meeting = in_area(0, true, someone(2, 1, 2));
        let other_meeting = in_area(1, true, someone(3, 2, 1));
        let training = in_area(2, false, someone(4, 2, 2));
        let everyone = [floor, meeting, other_meeting, training];
        assert!(RULES.connect(&everyone, &HashSet::new()).is_empty());
    }

    #[test]
    fn distance_matters_in_the_training_room_but_not_in_a_meeting_room() {
        let (near, far) = (someone(2, 5, 1), someone(3, 15, 1));
        for (is_in_meeting_room, expected) in [(true, true), (false, false)] {
            let place = |someone| in_area(0, is_in_meeting_room, someone);
            let one = place(someone(1, 1, 1));
            assert!(are_connected(&one, &place(near.clone())));
            assert_eq!(are_connected(&one, &place(far.clone())), expected);
        }
    }

    #[test]
    fn do_not_disturb_only_counts_outside_of_meeting_rooms() {
        let quiet = |someone| Someone {
            do_not_disturb: true,
            ..someone
        };
        let (one, other) = (someone(1, 1, 1), someone(2, 2, 1));
        assert!(!are_connected(&quiet(one.clone()), &other));
        assert!(!are_connected(&one, &quiet(other.clone())));
        let training = |someone| in_area(0, false, someone);
        assert!(!are_connected(
            &training(quiet(one.clone())),
            &training(other.clone())
        ));
        let meeting = |someone| in_area(0, true, someone);
        assert!(are_connected(&meeting(quiet(one)), &meeting(quiet(other))));
    }

    #[test]
    fn a_block_works_both_ways_and_everywhere() {
        let blocks = HashSet::from([2]);
        for is_in_meeting_room in [true, false] {
            let place = |someone| in_area(0, is_in_meeting_room, someone);
            let one = Someone {
                blocks: &blocks,
                ..place(someone(1, 1, 1))
            };
            let blocked = place(someone(2, 1, 1));
            assert!(!are_connected(&one, &blocked));
            assert!(!are_connected(&blocked, &one));
            assert!(are_connected(&one, &place(someone(3, 1, 1))));
        }
    }

    #[test]
    fn the_nearest_people_are_connected_first() {
        let rules = Rules {
            max_people: 3,
            ..RULES
        };
        // They stand in a line, and each can be connected to two others.
        let people = [1, 2, 4, 7].map(|x| someone(x, x as i32, 1));
        let connected = rules.connect(&people, &HashSet::new());
        // Everyone near the last one is connected to two others already.
        assert_eq!(connected, HashSet::from([(1, 2), (2, 4), (1, 4)]));

        // Someone who comes nearer takes the place of someone else.
        let mut people = people.to_vec();
        people.push(someone(9, 2, 1));
        let connected = rules.connect(&people, &connected);
        assert!(connected.contains(&(2, 9)) && connected.contains(&(1, 2)));
        assert!(!connected.contains(&(2, 4)));
    }

    #[test]
    fn those_who_talk_stay_together_when_others_are_as_near() {
        let rules = Rules {
            max_people: 2,
            ..RULES
        };
        let people = [someone(1, 1, 1), someone(2, 2, 1), someone(3, 0, 1)];
        for pair in [(1, 2), (1, 3)] {
            let last = HashSet::from([pair]);
            assert_eq!(rules.connect(&people, &last), last);
        }
    }

    /// People at places that look random, but are the same each time.
    fn crowd(count: u64, width: u64) -> Vec<Someone<'static>> {
        let place = |user_id: u64| {
            let number = user_id.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20;
            let (x, y) = (number % width, number / width % width);
            someone(user_id, x as i32, y as i32)
        };
        (1..=count).map(place).collect()
    }

    #[test]
    fn nobody_in_a_crowd_misses_someone_near_for_someone_far() {
        let people = crowd(200, 12);
        let connected = RULES.connect(&people, &HashSet::new());
        let partners = |one: &Someone| -> Vec<&Someone> {
            let is_partner = |other: &&Someone| {
                let (one, other) = (one.user_id, other.user_id);
                connected.contains(&(one.min(other), one.max(other)))
            };
            people.iter().filter(is_partner).collect()
        };
        let mut full = 0;
        for one in &people {
            let farthest = |of: &Someone| {
                let distances = partners(of).into_iter().map(|p| RULES.distance(of, p));
                distances.max().flatten()
            };
            let is_full = |of: &Someone| partners(of).len() == RULES.max_people - 1;
            assert!(partners(one).len() < RULES.max_people);
            full += usize::from(is_full(one));
            for other in &people {
                let is_self = one.user_id == other.user_id;
                let Some(distance) = RULES.distance(one, other).filter(|_| !is_self) else {
                    continue;
                };
                // Whoever is not connected has no room, with nobody who is farther away.
                let has_nearer = |of| is_full(of) && farthest(of) <= Some(distance);
                let is_partner = partners(one).iter().any(|p| p.user_id == other.user_id);
                assert!(is_partner || has_nearer(one) || has_nearer(other));
            }
        }
        // Or this would not show anything.
        assert!(full > 100, "{full}");
    }

    #[test]
    fn a_voice_keeps_its_slot() {
        let mut slots = Slots::new(3);
        assert!(!slots.fill(&HashSet::new()));
        assert!(slots.fill(&HashSet::from([7, 5])));
        assert_eq!(slots.voices(), [Some(5), Some(7), None]);
        assert!(!slots.fill(&HashSet::from([5, 7])));

        // The slot that was never used comes first, and then the one that is free for the
        // longest.
        assert!(slots.fill(&HashSet::from([7])));
        assert!(slots.fill(&HashSet::from([7, 8])));
        assert_eq!(slots.voices(), [None, Some(7), Some(8)]);
        assert!(slots.fill(&HashSet::from([8, 9])));
        assert_eq!(slots.voices(), [Some(9), None, Some(8)]);
    }

    /// Every step of anyone needs this, so 200 people who walk need it 1,000 times a
    /// second. Run it with `--release --ignored --nocapture`.
    #[test]
    #[ignore = "this measures and does not check anything"]
    fn how_long_a_full_lounge_takes() {
        for (what, width) in [("spread out", 40), ("in one crowd", 5)] {
            let people = crowd(200, width);
            let mut last = HashSet::new();
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                last = std::hint::black_box(RULES.connect(&people, &last));
            }
            println!("{what}: {:?}", start.elapsed() / 1000);
        }
    }
}
