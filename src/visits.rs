//! Who is in the lounge, and where. An account has one visit at a time (ACC-7).
//! While the lounge is full, new arrivals wait in line (MAP-10).
//!
//! The service decides positions, not the apps (SEC-2): [`Visit::walk`] lets nobody
//! through a wall or onto a taken seat, and nobody walk faster than others.
//!
//! This is kept in memory only, because the database holds nothing of the kind
//! (DAT-1) and only one copy of the service runs (ARC-4).

use std::collections::{HashMap, VecDeque};
use std::mem;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, broadcast, watch};

use crate::map::{AreaKind, Facing, Map, Tile};
use crate::models::Appearance;

/// News that a busy connection can catch up on, which is 4 seconds of 200 people
/// walking. One that misses more starts over with [`Visits::watch`].
const NEWS_BACKLOG: usize = 4096;

/// How long an avatar takes to turn on the spot. Without this, a changed app could
/// flood everyone else with turns.
const TURN_TIME: Duration = Duration::from_millis(100);

/// How long it takes until someone can play another emote, for the same reason.
/// The apps know this too, see `web/src/walking.ts`.
const EMOTE_GAP: Duration = Duration::from_millis(500);

/// How much too early a step or an emote may be. Networks hold messages up at times
/// and then deliver several at once, and that is not cheating.
const LEEWAY: Duration = Duration::from_millis(500);

/// Someone in the lounge, as everyone there sees them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Person {
    /// Unique, and it never changes.
    pub username: String,
    #[serde(flatten)]
    pub appearance: Appearance,
    pub level: u32,
    pub status: Status,
    #[serde(flatten)]
    pub spot: Spot,
}

/// Where someone is, or will be at the end of the step that they are taking.
/// Whoever is on a seat is sitting (MAP-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    #[serde(flatten)]
    pub tile: Tile,
    pub facing: Facing,
}

/// A reaction without words (ANI-2). The avatar plays it once, so nobody keeps it.
/// `web/src/emotes.ts` says what each one looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emote {
    Wave,
    Clap,
    Laugh,
    Dance,
    Cheer,
    Cry,
}

/// Tells others whether someone is free (STA-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Available,
    InMeeting,
}

impl Status {
    fn in_area(area: AreaKind) -> Self {
        match area {
            AreaKind::MeetingRoom => Self::InMeeting,
            AreaKind::LoungeFloor | AreaKind::TrainingRoom => Self::Available,
        }
    }
}

/// What everyone in the lounge is told about the others, and about themselves.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// Someone has entered, or appears in a new way.
    Person(Person),
    /// Someone has begun a step, or has turned.
    Moved {
        username: String,
        spot: Spot,
    },
    Emoted {
        username: String,
        emote: Emote,
    },
    Left {
        username: String,
    },
}

pub struct Visits {
    map: Map,
    /// Most people in the lounge at once.
    capacity: usize,
    current: Mutex<Current>,
    /// Only used while `current` is locked, so that the news are in order.
    news: broadcast::Sender<News>,
}

/// Everyone who has a visit. An account is in one of the two at most, and there is
/// only a line while the lounge is full. [`Visits::let_in`] sees to that.
#[derive(Default)]
struct Current {
    /// Those in the lounge, by user ID.
    people: HashMap<u64, Place>,
    /// Those who wait until someone leaves. The first one is next.
    line: VecDeque<Arrival>,
}

/// Someone on the way into the lounge.
struct Arrival {
    user_id: u64,
    username: String,
    appearance: Appearance,
    level: u32,
    /// Tells the visit about its place in line.
    place_in_line: watch::Sender<Option<usize>>,
    /// Tells the visit that it has ended.
    end: Arc<Notify>,
}

/// What an account has while it is in the lounge.
struct Place {
    person: Person,
    /// When the last step or turn is over.
    ready_at: Instant,
    /// When the next emote may begin. This is separate, so that nobody has to wait
    /// for an emote before they can walk.
    emote_ready_at: Instant,
    /// Tells the visit that it has ended.
    end: Arc<Notify>,
}

impl Visits {
    pub fn new(map: Map, capacity: usize) -> Self {
        Self {
            map,
            capacity,
            current: Mutex::default(),
            news: broadcast::Sender::new(NEWS_BACKLOG),
        }
    }

    /// Starts a visit, which begins in line if the lounge is full. If the account has
    /// one already, that one ends at this moment, even if its device takes a while to
    /// notice, and the new one takes over its place in the lounge or in line.
    pub fn enter(
        &self,
        user_id: u64,
        username: String,
        appearance: Appearance,
        level: u32,
    ) -> Visit<'_> {
        let end = Arc::new(Notify::new());
        let (sender, place_in_line) = watch::channel(None);
        let arrival = Arrival {
            user_id,
            username,
            appearance,
            level,
            place_in_line: sender,
            end: end.clone(),
        };
        let mut current = self.current.lock().unwrap();
        let Current { people, line } = &mut *current;
        if people.contains_key(&user_id) {
            self.admit(people, arrival);
        } else if let Some(waiting) = line.iter_mut().find(|other| other.user_id == user_id) {
            let last = mem::replace(waiting, arrival);
            last.end.notify_one();
        } else {
            line.push_back(arrival);
        }
        self.let_in(&mut current);
        Visit {
            visits: self,
            user_id,
            place_in_line,
            end,
        }
    }

    /// Lets in as many from the line as there is room for, and tells the others their
    /// place. Call this after every change to who is in the lounge or in line.
    fn let_in(&self, current: &mut Current) {
        let Current { people, line } = current;
        while people.len() < self.capacity
            && let Some(first) = line.pop_front()
        {
            first.place_in_line.send_replace(None);
            self.admit(people, first);
        }
        for (arrival, place) in line.iter().zip(1..) {
            // Only those who have moved hear about it.
            arrival.place_in_line.send_if_modified(|last| {
                let has_moved = *last != Some(place);
                *last = Some(place);
                has_moved
            });
        }
    }

    /// Puts someone at the entrance (MAP-4), and tells everyone. If the account is in
    /// the lounge already, that visit ends.
    fn admit(&self, people: &mut HashMap<u64, Place>, arrival: Arrival) {
        let tile = self.map.entrance(arrival.user_id);
        let person = Person {
            username: arrival.username,
            appearance: arrival.appearance,
            level: arrival.level,
            status: Status::in_area(self.map.area(tile)),
            spot: Spot {
                tile,
                facing: Facing::Down,
            },
        };
        let now = Instant::now();
        let place = Place {
            person: person.clone(),
            ready_at: now,
            emote_ready_at: now,
            end: arrival.end,
        };
        if let Some(last) = people.insert(arrival.user_id, place) {
            // This also reaches a visit that is not waiting for it right now.
            last.end.notify_one();
        }
        self.announce(News::Person(person));
    }

    /// Shows everyone the new appearance of a user, if they are in the lounge. If they
    /// are in line, they will enter with it.
    pub fn change(&self, user_id: u64, appearance: Appearance) {
        let mut current = self.current.lock().unwrap();
        let Current { people, line } = &mut *current;
        if let Some(place) = people.get_mut(&user_id) {
            place.person.appearance = appearance;
            self.announce(News::Person(place.person.clone()));
        } else if let Some(waiting) = line.iter_mut().find(|other| other.user_id == user_id) {
            waiting.appearance = appearance;
        }
    }

    /// Everyone who is in the lounge now, and the news from this moment on.
    pub fn watch(&self) -> (Vec<Person>, broadcast::Receiver<News>) {
        let current = self.current.lock().unwrap();
        let people = current.people.values().map(|place| place.person.clone());
        (people.collect(), self.news.subscribe())
    }

    fn announce(&self, news: News) {
        // An error only means that nobody is watching.
        let _ = self.news.send(news);
    }
}

/// The time that a user spends in the lounge on one device, and in line before that.
/// Drop it when the device leaves.
pub struct Visit<'a> {
    visits: &'a Visits,
    user_id: u64,
    place_in_line: watch::Receiver<Option<usize>>,
    end: Arc<Notify>,
}

impl Visit<'_> {
    /// The place of the user in line, where 1 is next, and every change to it. There
    /// is none once they are in the lounge.
    pub fn place_in_line(&self) -> watch::Receiver<Option<usize>> {
        self.place_in_line.clone()
    }

    /// Takes the user one step further, or turns them, and tells everyone. A step
    /// onto a seat sits them down. If they cannot get to this spot now, this returns
    /// the one where they still are.
    pub fn walk(&self, to: Spot, now: Instant) -> Result<(), Spot> {
        let map = &self.visits.map;
        let mut current = self.visits.current.lock().unwrap();
        let seat = map.seat(to.tile);
        // On the floor, avatars never block anyone (MAP-3).
        let is_taken = seat.is_some()
            && current.people.iter().any(|(&user_id, place)| {
                user_id != self.user_id && place.person.spot.tile == to.tile
            });
        let Some(place) = self.place(&mut current) else {
            return Ok(());
        };
        let person = &mut place.person;
        let from = person.spot;
        if to == from {
            return Ok(());
        }
        // Everyone on a seat looks the way it does.
        if is_taken || seat.is_some_and(|facing| facing != to.facing) {
            return Err(from);
        }

        let time = match to.tile == from.tile {
            true => TURN_TIME,
            false => map.step_time(from.tile, to.tile).ok_or(from)?,
        };
        place.ready_at = after(place.ready_at, time, now).ok_or(from)?;

        person.spot = to;
        self.visits.announce(News::Moved {
            username: person.username.clone(),
            spot: to,
        });
        let status = Status::in_area(map.area(to.tile));
        if status != person.status {
            person.status = status;
            self.visits.announce(News::Person(person.clone()));
        }
        Ok(())
    }

    /// Shows everyone an emote of the user. Too many at once are ignored.
    pub fn emote(&self, emote: Emote, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let Some(place) = self.place(&mut current) else {
            return;
        };
        let Some(ready_at) = after(place.emote_ready_at, EMOTE_GAP, now) else {
            return;
        };
        place.emote_ready_at = ready_at;
        let username = place.person.username.clone();
        self.visits.announce(News::Emoted { username, emote });
    }

    /// The place of the user in the lounge, unless they are in line, or it belongs to
    /// another device by now.
    fn place<'a>(&self, current: &'a mut Current) -> Option<&'a mut Place> {
        let place = current.people.get_mut(&self.user_id);
        place.filter(|place| Arc::ptr_eq(&place.end, &self.end))
    }

    /// Returns once the account has entered from another device.
    pub async fn ended(&self) {
        self.end.notified().await;
    }
}

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        let mut current = self.visits.current.lock().unwrap();
        if self.place(&mut current).is_some()
            && let Some(Place { person, .. }) = current.people.remove(&self.user_id)
        {
            let username = person.username;
            self.visits.announce(News::Left { username });
        }
        let line = &mut current.line;
        line.retain(|arrival| !Arc::ptr_eq(&arrival.end, &self.end));
        self.visits.let_in(&mut current);
    }
}

/// When something is over that takes `time` and begins as soon as the last one is
/// over. There is no answer if it comes too early.
fn after(ready_at: Instant, time: Duration, now: Instant) -> Option<Instant> {
    let start = ready_at.max(now);
    (start <= now + LEEWAY).then(|| start + time)
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;
    use crate::map;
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

    const MILLISECOND: Duration = Duration::from_millis(1);

    /// A lounge with room for everyone.
    fn visits() -> Visits {
        visits_for(100)
    }

    fn visits_for(capacity: usize) -> Visits {
        Visits::new(map::tests::small(), capacity)
    }

    fn enter<'a>(visits: &'a Visits, user_id: u64, username: &str) -> Visit<'a> {
        visits.enter(user_id, username.to_owned(), APPEARANCE, 1)
    }

    fn spot(x: i32, y: i32, facing: Facing) -> Spot {
        let tile = Tile { x, y };
        Spot { tile, facing }
    }

    /// Someone who has just entered.
    fn person(username: &str) -> Person {
        Person {
            username: username.to_owned(),
            appearance: APPEARANCE,
            level: 1,
            status: Status::Available,
            spot: spot(1, 1, Facing::Down),
        }
    }

    fn moved(username: &str, spot: Spot) -> News {
        let username = username.to_owned();
        News::Moved { username, spot }
    }

    fn has_ended(visit: &Visit) -> bool {
        visit.ended().now_or_never().is_some()
    }

    #[test]
    fn a_visit_ends_when_the_same_account_enters_again() {
        let visits = visits();
        let first = enter(&visits, 1, "one");
        let other = enter(&visits, 2, "two");
        assert!(!has_ended(&first));

        let second = enter(&visits, 1, "one");
        assert!(has_ended(&first));
        assert!(!has_ended(&second));

        let third = enter(&visits, 1, "one");
        assert!(has_ended(&second));
        assert!(!has_ended(&third));
        assert!(!has_ended(&other));
    }

    #[test]
    fn a_device_that_leaves_late_does_not_take_the_new_visit_with_it() {
        let visits = visits();
        let first = enter(&visits, 1, "one");
        let second = enter(&visits, 1, "one");
        let (_, mut news) = visits.watch();
        // Until it has left, it cannot move the new visit either.
        let step = spot(2, 1, Facing::Right);
        assert_eq!(first.walk(step, Instant::now()), Ok(()));
        drop(first);
        assert!(!has_ended(&second));
        // Nobody else may think that the user has left.
        assert!(news.try_recv().is_err());
        assert_eq!(visits.watch().0, [person("one")]);

        // The service still knows about the second visit, so it can end it.
        let third = enter(&visits, 1, "one");
        assert!(has_ended(&second));
        drop(second);
        drop(third);
        assert!(visits.watch().0.is_empty());
    }

    #[test]
    fn everyone_learns_who_enters_changes_and_leaves() {
        let visits = visits();
        let _first = enter(&visits, 1, "one");
        let (people, mut news) = visits.watch();
        assert_eq!(people, [person("one")]);

        let second = enter(&visits, 2, "two");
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

    /// The place of a visit in line, if it is still there.
    fn place(visit: &Visit) -> Option<usize> {
        *visit.place_in_line().borrow()
    }

    /// The names of everyone in the lounge, in order.
    fn names(visits: &Visits) -> Vec<String> {
        let people = visits.watch().0.into_iter();
        let mut names: Vec<_> = people.map(|person| person.username).collect();
        names.sort();
        names
    }

    #[test]
    fn a_full_lounge_lets_people_in_one_after_the_other() {
        let visits = visits_for(2);
        let first = enter(&visits, 1, "one");
        let second = enter(&visits, 2, "two");
        let (_, mut news) = visits.watch();
        let third = enter(&visits, 3, "three");
        let fourth = enter(&visits, 4, "four");
        let fifth = enter(&visits, 5, "five");
        let everyone = [&first, &second, &third, &fourth, &fifth];
        assert_eq!(everyone.map(place), [None, None, Some(1), Some(2), Some(3)]);
        // Nobody in the lounge sees those in line.
        assert!(news.try_recv().is_err());
        assert_eq!(names(&visits), ["one", "two"]);

        drop(first);
        assert_eq!(
            [&third, &fourth, &fifth].map(place),
            [None, Some(1), Some(2)]
        );
        let username = "one".to_owned();
        assert_eq!(news.try_recv().unwrap(), News::Left { username });
        // The entrance is the only tile where people arrive on this map.
        assert_eq!(news.try_recv().unwrap(), News::Person(person("three")));
        assert!(news.try_recv().is_err());
        assert_eq!(names(&visits), ["three", "two"]);

        drop(second);
        drop(third);
        assert_eq!([&fourth, &fifth].map(place), [None, None]);
        assert_eq!(names(&visits), ["five", "four"]);
    }

    #[test]
    fn leaving_the_line_moves_up_only_those_behind() {
        let visits = visits_for(1);
        let _inside = enter(&visits, 1, "one");
        let (_, mut news) = visits.watch();
        let next = enter(&visits, 2, "two");
        let leaver = enter(&visits, 3, "three");
        let last = enter(&visits, 4, "four");
        let mut changes = [&next, &last].map(Visit::place_in_line);
        for place in &mut changes {
            place.mark_unchanged();
        }

        drop(leaver);
        let have_changed = changes.each_ref().map(|place| place.has_changed().unwrap());
        assert_eq!(have_changed, [false, true]);
        assert_eq!([&next, &last].map(place), [Some(1), Some(2)]);
        // This is no news for the lounge.
        assert!(news.try_recv().is_err());
        assert_eq!(names(&visits), ["one"]);
    }

    #[test]
    fn another_device_takes_over_the_place_in_line() {
        let visits = visits_for(1);
        let inside = enter(&visits, 1, "one");
        let first = enter(&visits, 2, "two");
        let behind = enter(&visits, 3, "three");

        let second = enter(&visits, 2, "two");
        assert!(has_ended(&first));
        assert!(!has_ended(&second));
        assert_eq!([&second, &behind].map(place), [Some(1), Some(2)]);
        // The first device does not take the place with it when it leaves.
        drop(first);
        assert_eq!([&second, &behind].map(place), [Some(1), Some(2)]);

        drop(inside);
        assert_eq!([&second, &behind].map(place), [None, Some(1)]);
        assert!(!has_ended(&second));
        assert_eq!(names(&visits), ["two"]);
    }

    #[test]
    fn another_device_takes_over_the_visit_in_a_full_lounge() {
        let visits = visits_for(1);
        let first = enter(&visits, 1, "one");
        let waiting = enter(&visits, 2, "two");

        let second = enter(&visits, 1, "one");
        assert!(has_ended(&first));
        assert_eq!([&second, &waiting].map(place), [None, Some(1)]);
        // Nothing is free when the first device leaves.
        drop(first);
        assert_eq!(place(&waiting), Some(1));
        assert_eq!(names(&visits), ["one"]);

        drop(second);
        assert_eq!(place(&waiting), None);
        assert_eq!(names(&visits), ["two"]);
    }

    #[test]
    fn someone_in_line_can_only_wait() {
        let visits = visits_for(1);
        let inside = enter(&visits, 1, "one");
        let (_, mut news) = visits.watch();
        let waiting = enter(&visits, 2, "two");
        let now = Instant::now();
        assert_eq!(waiting.walk(spot(2, 1, Facing::Right), now), Ok(()));
        waiting.emote(Emote::Wave, now);
        let appearance = Appearance {
            pet: Some(PetKind::Fox),
            ..APPEARANCE
        };
        visits.change(2, appearance);
        assert!(news.try_recv().is_err());

        // They enter as they chose to appear in the meantime.
        drop(inside);
        let changed = Person {
            appearance,
            ..person("two")
        };
        assert_eq!(visits.watch().0, [changed]);
    }

    #[test]
    fn everyone_learns_who_walks_and_who_turns() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let (_, mut news) = visits.watch();
        let now = Instant::now();

        for step in [spot(2, 1, Facing::Right), spot(2, 1, Facing::Up)] {
            assert_eq!(visit.walk(step, now), Ok(()));
            assert_eq!(news.try_recv().unwrap(), moved("one", step));
            assert_eq!(visits.watch().0[0].spot, step);
        }
        // There is nothing to tell about someone who stays as they are.
        assert_eq!(visit.walk(spot(2, 1, Facing::Up), now), Ok(()));
        assert!(news.try_recv().is_err());
    }

    #[test]
    fn a_blocked_step_changes_nothing() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let (_, mut news) = visits.watch();
        let now = Instant::now();
        // A wall, a table, a tile that is too far away, and none at all
        for (x, y) in [(1, 0), (1, 2), (3, 1), (-1, -1)] {
            let start = person("one").spot;
            assert_eq!(visit.walk(spot(x, y, Facing::Up), now), Err(start));
        }
        assert!(news.try_recv().is_err());
        assert_eq!(visits.watch().0, [person("one")]);
    }

    /// Walks back and forth until a step is refused, and returns how many were not.
    fn steps_at_once(visit: &Visit, now: Instant) -> usize {
        let step = |_: &usize| {
            let to = match visit.visits.watch().0[0].spot.tile.x {
                1 => spot(2, 1, Facing::Right),
                _ => spot(1, 1, Facing::Left),
            };
            visit.walk(to, now).is_ok()
        };
        (0..100).take_while(step).count()
    }

    #[test]
    fn nobody_walks_faster_than_others() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let start = Instant::now();
        // Someone at the normal pace is never refused.
        let mut now = start;
        for _ in 0..50 {
            for step in [spot(2, 1, Facing::Right), spot(1, 1, Facing::Left)] {
                assert_eq!(visit.walk(step, now), Ok(()));
                now += map::STEP_TIME;
            }
        }

        // The leeway is there once, and not again right after.
        assert_eq!(steps_at_once(&visit, now), 3);
        assert_eq!(steps_at_once(&visit, now), 0);
        assert_eq!(steps_at_once(&visit, now + 99 * MILLISECOND), 0);
        assert_eq!(steps_at_once(&visit, now + 100 * MILLISECOND), 1);
        // Waiting for longer does not save up any more.
        assert_eq!(steps_at_once(&visit, now + 1000 * map::STEP_TIME), 3);
    }

    #[test]
    fn nobody_floods_others_with_turns() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let now = Instant::now();
        let turns = [spot(1, 1, Facing::Up), spot(1, 1, Facing::Down)];
        let turns = turns.into_iter().cycle().take(100);
        let count = turns.take_while(|&to| visit.walk(to, now).is_ok()).count();
        assert_eq!(count, 6);
    }

    /// Walks from the entrance to the tile beside the first chair, and returns the
    /// time when the user is there.
    fn walk_to_the_chairs(visit: &Visit) -> Instant {
        let mut now = Instant::now();
        for y in 1..=3 {
            visit.walk(spot(2, y, Facing::Down), now).unwrap();
            now += map::STEP_TIME;
        }
        now
    }

    #[test]
    fn people_sit_on_seats_and_stand_up_again() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let now = walk_to_the_chairs(&visit);
        let (_, mut news) = visits.watch();
        let beside = spot(2, 3, Facing::Down);

        // Nobody sits the wrong way round.
        assert_eq!(visit.walk(spot(1, 3, Facing::Left), now), Err(beside));
        assert!(news.try_recv().is_err());

        let seat = spot(1, 3, Facing::Right);
        assert_eq!(visit.walk(seat, now), Ok(()));
        assert_eq!(news.try_recv().unwrap(), moved("one", seat));
        // Those who come later see it too.
        assert_eq!(visits.watch().0[0].spot, seat);

        let now = now + map::STEP_TIME;
        for blocked in [spot(1, 3, Facing::Up), spot(1, 4, Facing::Right)] {
            assert_eq!(visit.walk(blocked, now), Err(seat));
        }
        assert_eq!(visit.walk(beside, now), Ok(()));
        assert_eq!(news.try_recv().unwrap(), moved("one", beside));
    }

    #[test]
    fn a_seat_is_for_one_person() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = walk_to_the_chairs(&first).max(walk_to_the_chairs(&second));
        let beside = spot(2, 3, Facing::Down);
        let seat = spot(1, 3, Facing::Right);
        assert_eq!(first.walk(seat, now), Ok(()));
        assert_eq!(second.walk(seat, now), Err(beside));
        // Whoever has it does not lose it by sitting down again.
        assert_eq!(first.walk(seat, now), Ok(()));

        // It is free once the first one stands up, or leaves.
        assert_eq!(first.walk(beside, now), Ok(()));
        assert_eq!(second.walk(seat, now), Ok(()));
        assert_eq!(first.walk(seat, now), Err(beside));
        drop(second);
        assert_eq!(first.walk(seat, now), Ok(()));
    }

    #[test]
    fn everyone_learns_about_emotes() {
        let visits = visits();
        let first = enter(&visits, 1, "one");
        let second = enter(&visits, 1, "one");
        let (_, mut news) = visits.watch();
        let now = Instant::now();
        // The visit on this device is over.
        first.emote(Emote::Wave, now);
        assert!(news.try_recv().is_err());

        second.emote(Emote::Dance, now);
        let username = "one".to_owned();
        let emote = Emote::Dance;
        assert_eq!(news.try_recv().unwrap(), News::Emoted { username, emote });
    }

    #[test]
    fn nobody_floods_others_with_emotes() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let (_, mut news) = visits.watch();
        let mut emotes_at_once = |now| {
            (0..100).for_each(|_| visit.emote(Emote::Clap, now));
            std::iter::from_fn(|| news.try_recv().ok()).count()
        };
        let now = Instant::now();
        assert_eq!(emotes_at_once(now), 2);
        assert_eq!(emotes_at_once(now + EMOTE_GAP - MILLISECOND), 0);
        assert_eq!(emotes_at_once(now + EMOTE_GAP), 1);

        // Nobody has to wait for an emote before they can walk.
        assert_eq!(steps_at_once(&visit, now), 3);
    }

    #[test]
    fn people_in_a_meeting_room_are_in_a_meeting() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let mut now = Instant::now();
        let mut walk = |x, facing| {
            now += map::STEP_TIME;
            visit.walk(spot(x, 1, facing), now).unwrap();
        };
        walk(2, Facing::Right);
        // The doorway does not count.
        walk(3, Facing::Right);
        assert_eq!(visits.watch().0[0].status, Status::Available);

        let (_, mut news) = visits.watch();
        walk(4, Facing::Right);
        let inside = Person {
            status: Status::InMeeting,
            spot: spot(4, 1, Facing::Right),
            ..person("one")
        };
        assert_eq!(news.try_recv().unwrap(), moved("one", inside.spot));
        assert_eq!(news.try_recv().unwrap(), News::Person(inside.clone()));
        assert_eq!(visits.watch().0, [inside]);

        walk(3, Facing::Left);
        assert_eq!(visits.watch().0[0].status, Status::Available);
    }

    #[test]
    fn nobody_can_hold_a_doorway() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = Instant::now();
        for visit in [&first, &second] {
            for x in [2, 3] {
                assert_eq!(visit.walk(spot(x, 1, Facing::Right), now), Ok(()));
            }
        }
        let people = visits.watch().0;
        assert_eq!(people[0].spot, people[1].spot);
        assert_eq!(second.walk(spot(4, 1, Facing::Right), now), Ok(()));
    }
}
