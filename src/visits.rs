//! Who is in the lounge, and where. An account has one visit at a time (ACC-7).
//! While the lounge is full, new arrivals wait in line (MAP-10). Meeting rooms can be
//! full too (VOC-4), or locked (MAP-9).
//!
//! Where people are also decides who can hear and see each other (VOC-1), so this tells
//! [`crate::relay`] whose voice, video and share to pass on to whom. The cursors and lines on a
//! share go through here, see [`crate::marks`].
//!
//! The service decides positions, not the apps (SEC-2): [`Visit::walk`] lets nobody
//! through a wall, onto a taken seat or into a closed room, and nobody walk faster than
//! others. It decides who is hit in a fight too, see [`Visit::attack`], and who gets EXP in the
//! training room.
//!
//! This is kept in memory only, because the database holds nothing of the kind
//! (DAT-1) and only one copy of the service runs (ARC-4). EXP is the exception, and
//! [`crate::training`] saves it.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::mem;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{Notify, broadcast, watch};

use crate::chat::{Delivery, Handed, Said};
use crate::combat::{Condition, Fighter, Fighting};
use crate::connections::{Pair, Rules, Slots, Someone};
use crate::doors::Door;
use crate::level::Progress;
use crate::map::{AreaKind, Facing, Map, Tile};
use crate::marks::{self, Action, Board, Change, Guest};
use crate::models::{Appearance, Ban, PetKind};
use crate::relay::{self, Command};
use crate::training::{Dummy, DummyState, Ledger, Training};

/// News that a busy connection can catch up on, which is 4 seconds of 200 people
/// walking. One that misses more starts over with [`Visits::watch`].
const NEWS_BACKLOG: usize = 4096;

/// Nearby and direct messages that a busy connection can catch up on. One that misses more
/// starts over too.
const MESSAGE_BACKLOG: usize = 64;

/// The same for cursors and lines, which is about 2 seconds of nine others who all move theirs.
/// One that misses more only starts over with these, see [`Visit::marks`].
const MARK_BACKLOG: usize = 512;

/// How long an avatar takes to turn on the spot. Without this, a changed app could
/// flood everyone else with turns.
const TURN_TIME: Duration = Duration::from_millis(100);

/// How long it takes until someone can play another emote, for the same reason.
/// The apps know this too, see `web/src/walking.ts`.
const EMOTE_GAP: Duration = Duration::from_millis(500);

/// How long it takes until someone can play with a pet again, for the same reason. It does not
/// matter whose pet it is.
const PLAY_GAP: Duration = Duration::from_millis(500);

/// How long it takes until someone can lock or unlock a door again, for the same
/// reason.
const LOCK_GAP: Duration = Duration::from_millis(500);

/// How long it takes until someone can turn the camera on again, for the same reason.
/// Turning it off always works.
const CAMERA_GAP: Duration = Duration::from_millis(500);

/// The same for a share.
const SHARE_GAP: Duration = Duration::from_millis(500);

/// How often someone can move their cursor or add to a line, which is four times as often as
/// the apps do. Without this, a changed app could flood everyone on a share.
const MAX_MARKS_PER_SECOND: u32 = 100;

/// How often someone can erase lines, or change what is allowed on their share. These are clicks
/// on buttons, and they are counted on their own, so that cursors never keep them from working.
const MAX_SWITCHES_PER_SECOND: u32 = 5;

/// How long it takes until an app can ask for another connection for voice and video. The
/// service has to do much more for one than the app.
const VOICE_GAP: Duration = Duration::from_secs(1);

/// How much too early any of these may be. Networks hold messages up at times
/// and then deliver several at once, and that is not cheating.
const LEEWAY: Duration = Duration::from_millis(500);

/// The same for attacks. There is less of it, or a changed app could begin every fight with two
/// hits at once.
const ATTACK_LEEWAY: Duration = Duration::from_millis(100);

/// Someone in the lounge, as everyone there sees them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Person {
    /// Unique, and it never changes.
    pub username: String,
    #[serde(flatten)]
    pub appearance: Appearance,
    pub level: u32,
    pub status: Status,
    /// Changes with time, see [`Place::person`].
    #[serde(flatten)]
    pub condition: Condition,
    #[serde(flatten)]
    pub spot: Spot,
}

/// Whoever or whatever was hit by an attack, and how they are doing after it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Hit {
    Person {
        username: String,
        #[serde(flatten)]
        condition: Condition,
    },
    Dummy(DummyState),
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

/// Tells others whether someone is free (STA-1). The web app has the same ones in
/// `web/src/status.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    DoNotDisturb,
    InMeeting,
    Away,
    Available,
}

impl Status {
    /// If more than one applies, the first one wins.
    fn new(presence: Presence, area: AreaKind) -> Self {
        if presence.do_not_disturb {
            Self::DoNotDisturb
        } else if area == AreaKind::MeetingRoom {
            Self::InMeeting
        } else if presence.is_away {
            Self::Away
        } else {
            Self::Available
        }
    }
}

/// What the status of someone depends on, apart from where they are.
#[derive(Debug, Clone, Copy)]
struct Presence {
    do_not_disturb: bool,
    /// Whether they have done nothing for a while. This does not have to show, because
    /// other statuses win over it.
    is_away: bool,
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
    /// Someone plays with a pet (PET-5). Nobody has to know who.
    PetHappy {
        /// Whose pet it is.
        username: String,
    },
    /// Someone attacks (PVP-1, TRN-2).
    Attacked {
        username: String,
        /// Nobody, if they have missed.
        hit: Option<Hit>,
    },
    /// Someone has reached a new level (TRN-7).
    LeveledUp {
        username: String,
        level: u32,
        condition: Condition,
    },
    Left {
        username: String,
    },
    /// Someone has locked or unlocked a meeting room, or something about the knocks
    /// there is new.
    Door(Door),
    /// Someone has written to everyone. All other messages only go to those they are for, see
    /// [`Visit::messages`].
    Said {
        /// The user ID of the author. Do not pass this on to an app whose user has blocked them,
        /// see [`Visit::has_blocked`].
        author: u64,
        said: Said,
    },
    /// A message to everyone is gone (CHT-6, MOD-4).
    Deleted {
        id: u64,
    },
}

/// Someone who a user is connected to, for the app of that user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Connection {
    pub username: String,
    /// Which of the voices that the app receives is theirs, which video and which share. The
    /// first one is 0.
    pub slot: usize,
    /// Whether their camera is on.
    pub has_camera: bool,
    /// Whether they share a screen or a window.
    pub has_share: bool,
}

/// Something new about the cursors and lines on a share that a user is on.
#[derive(Debug, Clone)]
pub struct Marked {
    /// The username of the one who shares it.
    pub sharer: String,
    pub change: Arc<Change>,
}

/// Someone who begins a visit, and what the database has about them.
pub struct Newcomer {
    pub username: String,
    pub appearance: Appearance,
    /// This can be a bit old, see [`crate::training`].
    pub stored_exp: u64,
    pub do_not_disturb: bool,
    /// Those who they have blocked, by user ID.
    pub blocks: HashSet<u64>,
    /// Until when nobody hears them, if an admin has muted them.
    pub muted_until: Option<Timestamp>,
}

/// Where in the service someone is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Whereabouts {
    InLounge,
    InLine,
}

/// Why a visit has ended although the device is still there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The account has entered from another device (ACC-7).
    EnteredElsewhere,
    /// An admin has removed the user, who can come back (MOD-4).
    Removed,
    /// An admin has banned the user (MOD-4).
    Banned(Ban),
}

/// Tells a visit that it has ended. Each visit has one of its own, which also tells it apart from
/// the others of the same account.
#[derive(Default)]
struct End {
    notify: Notify,
    why: OnceLock<Ending>,
}

impl End {
    /// This also reaches a visit that is not waiting for it right now.
    fn tell(&self, why: Ending) {
        // It only ends once, and the first reason is the right one.
        let _ = self.why.set(why);
        self.notify.notify_one();
    }
}

pub struct Visits {
    map: Map,
    /// Most people in the lounge at once.
    capacity: usize,
    /// Who is connected. This also has the most people in a meeting room at once.
    rules: Rules,
    fighting: Fighting,
    training: Training,
    /// How long a finished line on a share stays.
    fade: Duration,
    /// Passes on voices, video and shares. Only used while `current` is locked, so that the commands are
    /// in order.
    relay: UnboundedSender<Command>,
    current: Mutex<Current>,
    /// Only used while `current` is locked, so that the news are in order.
    news: broadcast::Sender<News>,
}

/// Everyone who has a visit, and the doors of the meeting rooms. An account is in the lounge or
/// in line, but never both, and there is only a line while the lounge is full.
/// [`Visits::let_in`] sees to that.
struct Current {
    /// Those in the lounge, by user ID.
    people: HashMap<u64, Place>,
    /// Those who wait until someone leaves. The first one is next.
    line: VecDeque<Arrival>,
    /// One for each meeting room. [`Visits::tidy_up`] keeps empty rooms unlocked.
    doors: Vec<Door>,
    /// Everyone in the lounge who is connected. [`Visits::reconnect`] keeps this correct.
    connections: HashSet<Pair>,
    /// The targets in the training room.
    dummies: Vec<Dummy>,
    /// How much EXP people have. The database gets it a bit later.
    ledger: Ledger,
}

/// Someone on the way into the lounge.
struct Arrival {
    user_id: u64,
    username: String,
    appearance: Appearance,
    /// As it was in the database when the user connected.
    stored_exp: u64,
    presence: Presence,
    /// Those who the user has blocked.
    blocks: HashSet<u64>,
    /// Tells the visit about its place in line.
    place_in_line: watch::Sender<Option<usize>>,
    /// Tells the visit about the EXP of the user.
    progress: watch::Sender<Progress>,
    /// Tells the visit who the user is connected to.
    connected: watch::Sender<Vec<Connection>>,
    /// Until when nobody hears the user, if an admin has muted them. This also tells the visit.
    muted_until: watch::Sender<Option<Timestamp>>,
    /// Hands nearby and direct messages to the visit.
    messages: broadcast::Sender<Handed>,
    /// Hands the cursors and lines on shares to the visit.
    marks: broadcast::Sender<Marked>,
    end: Arc<End>,
}

/// What an account has while it is in the lounge.
struct Place {
    /// All of this is up to date but the condition, so tell others about [`Place::person`].
    person: Person,
    fighter: Fighter,
    presence: Presence,
    /// Those who the user has blocked. Nobody is told, so whatever keeps two people apart has to
    /// look at both of them (MOD-1).
    blocks: HashSet<u64>,
    /// Whose voice the user hears, which are all those they are connected to.
    slots: Slots,
    /// Whether the camera is on. It is off on every arrival (VOC-5).
    has_camera: bool,
    /// The cursors and lines on what they share, if they share a screen or a window. Nobody
    /// does on arrival.
    share: Option<Board>,
    /// Tells the visit about the EXP of the user. Nobody else has to know more than the level.
    progress: watch::Sender<Progress>,
    /// Tells the visit about those the user is connected to.
    connected: watch::Sender<Vec<Connection>>,
    /// Until when nobody hears the user, if an admin has muted them. This also tells the visit.
    muted_until: watch::Sender<Option<Timestamp>>,
    /// Hands nearby and direct messages to the visit.
    messages: broadcast::Sender<Handed>,
    /// Hands the cursors and lines on shares to the visit.
    marks: broadcast::Sender<Marked>,
    /// When the last step or turn is over.
    ready_at: Instant,
    /// When the next emote may begin. This is separate, so that nobody has to wait
    /// for an emote before they can walk.
    emote_ready_at: Instant,
    /// When they may play with a pet again.
    play_ready_at: Instant,
    /// When the next attack may begin. This is separate too, so that people can fight while
    /// they walk.
    attack_ready_at: Instant,
    /// When they may lock or unlock a door again.
    lock_ready_at: Instant,
    /// When they may turn the camera on again.
    camera_ready_at: Instant,
    /// When they may begin another share.
    share_ready_at: Instant,
    /// How often they have moved their cursor or added to a line.
    recent_marks: Recent,
    /// How often they have erased lines, or changed what is allowed on their share.
    recent_switches: Recent,
    /// When their app may ask for another connection for voice.
    voice_ready_at: Instant,
    end: Arc<End>,
}

impl Place {
    /// The user as everyone sees them at this moment.
    fn person(&self, now: Instant) -> Person {
        Person {
            condition: self.fighter.condition(now),
            ..self.person.clone()
        }
    }
}

/// How often someone has done something in the last second.
struct Recent {
    count: u32,
    since: Instant,
}

impl Recent {
    fn new(since: Instant) -> Self {
        Self { count: 0, since }
    }

    /// Counts one more, and returns whether that is too many.
    fn is_over(&mut self, most: u32, now: Instant) -> bool {
        if now.saturating_duration_since(self.since) >= Duration::from_secs(1) {
            *self = Self::new(now);
        }
        self.count = self.count.saturating_add(1);
        self.count > most
    }
}

impl Visits {
    pub fn new(
        map: Map,
        capacity: usize,
        rules: Rules,
        fighting: Fighting,
        training: Training,
        fade: Duration,
        relay: UnboundedSender<Command>,
    ) -> Self {
        let dummies = map.dummies().map(|tile| Dummy::new(&training, tile));
        let current = Current {
            people: HashMap::new(),
            line: VecDeque::new(),
            doors: map.meeting_rooms().map(Door::new).collect(),
            connections: HashSet::new(),
            dummies: dummies.collect(),
            ledger: Ledger::default(),
        };
        Self {
            map,
            capacity,
            rules,
            fighting,
            training,
            fade,
            relay,
            current: Mutex::new(current),
            news: broadcast::Sender::new(NEWS_BACKLOG),
        }
    }

    /// The most people that anyone can be connected to, which is how many voices an app has
    /// to be ready for.
    pub fn slots(&self) -> usize {
        self.rules.max_people.min(self.capacity) - 1
    }

    /// Starts a visit, which begins in line if the lounge is full. If the account has
    /// one already, that one ends at this moment, even if its device takes a while to
    /// notice, and the new one takes over its place in the lounge or in line.
    ///
    /// Whoever begins a visit is not away. Everything about them but the EXP has to be up to date.
    pub fn enter(&self, user_id: u64, newcomer: Newcomer) -> Visit<'_> {
        let Newcomer {
            username,
            appearance,
            stored_exp,
            do_not_disturb,
            blocks,
            muted_until,
        } = newcomer;
        let end = Arc::new(End::default());
        let (sender, place_in_line) = watch::channel(None);
        let progress = self.training.levels.progress(stored_exp);
        let (progress_sender, progress) = watch::channel(progress);
        let (connected_sender, connected) = watch::channel(Vec::new());
        let (muted_sender, muted_until) = watch::channel(muted_until);
        let messages = broadcast::Sender::new(MESSAGE_BACKLOG);
        let marks = broadcast::Sender::new(MARK_BACKLOG);
        let arrival = Arrival {
            user_id,
            username,
            appearance,
            stored_exp,
            presence: Presence {
                do_not_disturb,
                is_away: false,
            },
            blocks,
            place_in_line: sender,
            progress: progress_sender,
            connected: connected_sender,
            muted_until: muted_sender,
            messages: messages.clone(),
            marks: marks.clone(),
            end: end.clone(),
        };
        let mut current = self.current.lock().unwrap();
        if current.people.contains_key(&user_id) {
            self.admit(&mut current, arrival);
        } else if let Some(waiting) = current
            .line
            .iter_mut()
            .find(|other| other.user_id == user_id)
        {
            let last = mem::replace(waiting, arrival);
            last.end.tell(Ending::EnteredElsewhere);
        } else {
            current.line.push_back(arrival);
        }
        self.let_in(&mut current);
        self.reconnect(&mut current);
        Visit {
            visits: self,
            user_id,
            place_in_line,
            progress,
            connected,
            muted_until,
            messages,
            marks,
            end,
        }
    }

    /// Ends the visit of someone at this moment, in the lounge or in line, whatever their device
    /// does. Returns whether there was one.
    pub fn remove(&self, user_id: u64, why: Ending) -> bool {
        let mut current = self.current.lock().unwrap();
        let place = current.people.get(&user_id).map(|place| &place.end);
        let waiting = || current.line.iter().find(|other| other.user_id == user_id);
        let end = place.or_else(|| Some(&waiting()?.end));
        let Some(end) = end.cloned() else {
            return false;
        };
        end.tell(why);
        self.leave(&mut current, user_id, &end);
        true
    }

    /// Takes a visit out of the lounge or the line, unless it belongs to another device by now, and
    /// tells everyone.
    fn leave(&self, current: &mut Current, user_id: u64, end: &Arc<End>) {
        let place = current.people.get(&user_id);
        if place.is_some_and(|place| Arc::ptr_eq(&place.end, end))
            && let Some(Place { person, .. }) = current.people.remove(&user_id)
        {
            let Person { username, spot, .. } = person;
            self.announce(News::Left {
                username: username.clone(),
            });
            self.tidy_up(current, &username, spot.tile);
            self.tell_relay(Command::Leave { user_id });
        }
        let line = &mut current.line;
        line.retain(|arrival| !Arc::ptr_eq(&arrival.end, end));
        self.let_in(current);
        self.reconnect(current);
    }

    /// Lets in as many from the line as there is room for, and tells the others their
    /// place. Call this after every change to who is in the lounge or in line.
    fn let_in(&self, current: &mut Current) {
        while current.people.len() < self.capacity
            && let Some(first) = current.line.pop_front()
        {
            first.place_in_line.send_replace(None);
            self.admit(current, first);
        }
        for (arrival, place) in current.line.iter().zip(1..) {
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
    fn admit(&self, current: &mut Current, arrival: Arrival) {
        let now = Instant::now();
        let total_exp = current.ledger.open(arrival.user_id, arrival.stored_exp);
        let progress = self.training.levels.progress(total_exp);
        // The visit looks at this when it begins, so there is no change to tell it about.
        arrival.progress.send_if_modified(|last| {
            *last = progress;
            false
        });
        let fighter = Fighter::new(&self.fighting, progress.level, now);
        let tile = self.map.entrance(arrival.user_id);
        let person = Person {
            username: arrival.username,
            appearance: arrival.appearance,
            level: progress.level,
            status: Status::new(arrival.presence, self.map.area(tile)),
            condition: fighter.condition(now),
            spot: Spot {
                tile,
                facing: Facing::Down,
            },
        };
        let place = Place {
            person: person.clone(),
            fighter,
            presence: arrival.presence,
            blocks: arrival.blocks,
            slots: Slots::new(self.slots()),
            has_camera: false,
            share: None,
            progress: arrival.progress,
            connected: arrival.connected,
            muted_until: arrival.muted_until,
            messages: arrival.messages,
            marks: arrival.marks,
            ready_at: now,
            emote_ready_at: now,
            play_ready_at: now,
            attack_ready_at: now,
            lock_ready_at: now,
            camera_ready_at: now,
            share_ready_at: now,
            recent_marks: Recent::new(now),
            recent_switches: Recent::new(now),
            voice_ready_at: now,
            end: arrival.end,
        };
        let user_id = arrival.user_id;
        let muted_until = *place.muted_until.borrow();
        let last = current.people.insert(user_id, place);
        self.announce(News::Person(person));
        if let Some(last) = last {
            last.end.tell(Ending::EnteredElsewhere);
            self.tidy_up(current, &last.person.username, last.person.spot.tile);
            self.tell_relay(Command::Leave { user_id });
            // Those who stay connected would not hear of it otherwise.
            if last.has_camera || last.share.is_some() {
                tell_partners(&current.people, last.slots.voices());
            }
            for &sharer in last.slots.voices().iter().flatten() {
                change_board(&mut current.people, sharer, |board| {
                    board.let_go(user_id, now)
                });
            }
        }
        // Only now, because the relay forgets it with every visit.
        if muted_until.is_some() {
            self.mute_voice(user_id, muted_until);
        }
    }

    fn tell_relay(&self, command: Command) {
        // An error only means that the service is stopping.
        let _ = self.relay.send(command);
    }

    /// Tells the relay until when nobody hears someone, which can be over already.
    fn mute_voice(&self, user_id: u64, until: Option<Timestamp>) {
        // Nothing here depends on the clock on the wall, which can change.
        let left = until.map(|until| until.duration_since(Timestamp::now()));
        let left = left.and_then(|left| Duration::try_from(left).ok());
        let until = left.map(|left| Instant::now() + left);
        self.tell_relay(Command::Mute { user_id, until });
    }

    /// Works out again who is connected, and tells the relay and everyone for whom that has
    /// changed. Call this after every change to who is in the lounge, where they are, whether
    /// they want to be disturbed, or who they have blocked.
    fn reconnect(&self, current: &mut Current) {
        let Current {
            people,
            connections,
            ..
        } = current;
        let everyone = people.iter().map(|(&user_id, place)| {
            let tile = place.person.spot.tile;
            Someone {
                user_id,
                tile,
                area: self.map.area_number(tile),
                is_in_meeting_room: self.map.area(tile) == AreaKind::MeetingRoom,
                do_not_disturb: place.presence.do_not_disturb,
                blocks: &place.blocks,
            }
        });
        let everyone: Vec<_> = everyone.collect();
        let latest = self.rules.connect(&everyone, connections);
        let mut voices: HashMap<u64, HashSet<u64>> = HashMap::new();
        for &(one, other) in &latest {
            voices.entry(one).or_default().insert(other);
            voices.entry(other).or_default().insert(one);
        }
        *connections = latest;

        // Everyone, because someone who is connected to the same people as before can still
        // be on another device, which knows nothing yet.
        let has_changed = |(&user_id, place): (&u64, &mut Place)| {
            let voices = voices.remove(&user_id).unwrap_or_default();
            place.slots.fill(&voices).then_some(user_id)
        };
        let changed: Vec<_> = people.iter_mut().filter_map(has_changed).collect();
        for &user_id in &changed {
            tell_connections(people, user_id);
            let voices = people[&user_id].slots.voices().to_vec();
            self.tell_relay(Command::Hear { user_id, voices });
        }
        // Only now, because apps forget what is on the share of someone who they are not
        // connected to.
        let now = Instant::now();
        for user_id in changed {
            update_board(people, user_id, now);
        }
    }

    /// Ends the knock of someone who has just left a tile, and unlocks the meeting room
    /// there if they were the last one in it. Call this whenever someone leaves a tile.
    fn tidy_up(&self, current: &mut Current, username: &str, left: Tile) {
        let Current { people, doors, .. } = current;
        if let Some(room) = self.map.meeting_room(left) {
            let mut others = people.values().map(|place| place.person.spot.tile);
            if !others.any(|tile| self.map.meeting_room(tile) == Some(room)) {
                self.change_door(doors, room, |door| door.set_lock(false));
            }
        } else if let Some(room) = self.map.doorway(left) {
            self.change_door(doors, room, |door| door.forget(username));
        }
    }

    /// Changes the door of a meeting room, and tells everyone if that made a difference.
    fn change_door(&self, doors: &mut [Door], room: &str, change: impl FnOnce(&mut Door) -> bool) {
        let door = doors.iter_mut().find(|door| door.room == room);
        if let Some(door) = door
            && change(door)
        {
            self.announce(News::Door(door.clone()));
        }
    }

    /// Shows everyone the new appearance of a user, if they are in the lounge. If they
    /// are in line, they will enter with it.
    pub fn change(&self, user_id: u64, appearance: Appearance) {
        let mut current = self.current.lock().unwrap();
        let Current { people, line, .. } = &mut *current;
        if let Some(place) = people.get_mut(&user_id) {
            place.person.appearance = appearance;
            self.announce(News::Person(place.person(Instant::now())));
        } else if let Some(waiting) = line.iter_mut().find(|other| other.user_id == user_id) {
            waiting.appearance = appearance;
        }
    }

    /// Shows everyone that the pet of a user has no name any more, if they are in the lounge and it
    /// is out. If they are in line, they will enter with it.
    pub fn clear_pet_name(&self, user_id: u64, kind: PetKind) {
        let mut current = self.current.lock().unwrap();
        let Current { people, line, .. } = &mut *current;
        let clear = |appearance: &mut Appearance| {
            let pet = appearance.pet.as_mut().filter(|pet| pet.kind == kind);
            pet.map(|pet| pet.name = None).is_some()
        };
        if let Some(place) = people.get_mut(&user_id) {
            if clear(&mut place.person.appearance) {
                self.announce(News::Person(place.person(Instant::now())));
            }
        } else if let Some(waiting) = line.iter_mut().find(|other| other.user_id == user_id) {
            clear(&mut waiting.appearance);
        }
    }

    /// Keeps everyone from hearing a user from now on until some time, or ends that (MOD-4). If
    /// they are in line, they will enter with it.
    pub fn set_mute(&self, user_id: u64, until: Option<Timestamp>) {
        let mut current = self.current.lock().unwrap();
        let Current { people, line, .. } = &mut *current;
        if let Some(place) = people.get_mut(&user_id) {
            place.muted_until.send_replace(until);
            self.mute_voice(user_id, until);
        } else if let Some(waiting) = line.iter_mut().find(|other| other.user_id == user_id) {
            waiting.muted_until.send_replace(until);
        }
    }

    /// Turns Do not disturb on or off for a user, and shows it to everyone if they are in
    /// the lounge. If they are in line, they will enter with it.
    pub fn set_do_not_disturb(&self, user_id: u64, is_on: bool) {
        let mut current = self.current.lock().unwrap();
        let Current { people, line, .. } = &mut *current;
        if let Some(place) = people.get_mut(&user_id) {
            place.presence.do_not_disturb = is_on;
            self.update_status(place);
            self.reconnect(&mut current);
        } else if let Some(waiting) = line.iter_mut().find(|other| other.user_id == user_id) {
            waiting.presence.do_not_disturb = is_on;
        }
    }

    /// Keeps two people apart from now on, because a user has blocked someone else, or undoes
    /// that (MOD-1). It works at once, also in the middle of a conversation. If the other one has
    /// blocked the user too, they stay apart until both have undone it.
    pub fn set_block(&self, user_id: u64, other_id: u64, is_blocked: bool) {
        let mut current = self.current.lock().unwrap();
        let Current { people, line, .. } = &mut *current;
        let blocks = if let Some(place) = people.get_mut(&user_id) {
            &mut place.blocks
        } else if let Some(waiting) = line.iter_mut().find(|other| other.user_id == user_id) {
            &mut waiting.blocks
        } else {
            return;
        };
        match is_blocked {
            true => blocks.insert(other_id),
            false => blocks.remove(&other_id),
        };
        self.reconnect(&mut current);

        // Both can be on the share of someone else, and stay connected to them.
        let people = &mut current.people;
        let Some(place) = people.get(&user_id) else {
            return;
        };
        let partners = place.slots.voices().to_vec();
        let now = Instant::now();
        for sharer in partners.into_iter().flatten().chain([user_id]) {
            update_board(people, sharer, now);
        }
    }

    /// Works out the status of someone again, and tells everyone if it is a new one.
    /// Call this after every change to what it depends on.
    fn update_status(&self, place: &mut Place) {
        let status = Status::new(place.presence, self.map.area(place.person.spot.tile));
        if status != place.person.status {
            place.person.status = status;
            self.announce(News::Person(place.person(Instant::now())));
        }
    }

    /// Whether someone is out of all fights because of where they are, or because they are not
    /// there to fight (PVP-2). This is what it is right now, so it also ends a fight.
    fn is_protected(&self, place: &Place) -> bool {
        let Presence {
            do_not_disturb,
            is_away,
        } = place.presence;
        let area = self.map.area(place.person.spot.tile);
        area != AreaKind::LoungeFloor || do_not_disturb || is_away
    }

    /// How far away a tile is, squared, if an attack from a spot gets there (PVP-4).
    fn reach(&self, from: Spot, to: Tile) -> Option<i64> {
        let [x, y] = [to.x - from.tile.x, to.y - from.tile.y].map(i64::from);
        let distance = x * x + y * y;
        let reach = self.fighting.reach_tiles;
        let is_near = distance as f64 <= reach * reach;
        (is_near && from.facing.is_toward(from.tile, to)).then_some(distance)
    }

    /// The nearest person who an attack from a spot can hit, if there is one.
    fn target(
        &self,
        people: &HashMap<u64, Place>,
        attacker: u64,
        from: Spot,
        now: Instant,
    ) -> Option<u64> {
        let blocks = &people.get(&attacker)?.blocks;
        let targets = people.iter().filter_map(|(&user_id, place)| {
            let distance = self.reach(from, place.person.spot.tile)?;
            let can_be_hit = user_id != attacker
                && !self.is_protected(place)
                && !place.fighter.is_safe(now)
                // The two cannot attack each other (MOD-1).
                && !blocks.contains(&user_id)
                && !place.blocks.contains(&attacker);
            // If two are as near as each other, it is always the same one.
            can_be_hit.then_some((distance, user_id))
        });
        targets.min().map(|(_, user_id)| user_id)
    }

    /// The nearest dummy that an attack from a spot can hit, if there is one.
    fn dummy<'a>(
        &self,
        dummies: &'a mut [Dummy],
        from: Spot,
        now: Instant,
    ) -> Option<&'a mut Dummy> {
        let targets = dummies.iter_mut().filter(|dummy| !dummy.is_beaten(now));
        let targets = targets.filter_map(|dummy| Some((self.reach(from, dummy.tile())?, dummy)));
        let nearest = targets.min_by_key(|&(distance, _)| distance);
        nearest.map(|(_, dummy)| dummy)
    }

    /// Gives EXP to users for a dummy that was beaten (TRN-3), also to those who have left. They
    /// find it when they return.
    fn reward(&self, current: &mut Current, user_ids: BTreeSet<u64>, now: Instant) {
        let Training {
            exp_per_dummy,
            levels,
            ..
        } = self.training;
        for user_id in user_ids {
            let ledger = &mut current.ledger;
            let Some(total_exp) = ledger.add(user_id, exp_per_dummy, levels.most_exp()) else {
                continue;
            };
            let Some(place) = current.people.get_mut(&user_id) else {
                continue;
            };
            let progress = levels.progress(total_exp);
            place.progress.send_if_modified(|last| {
                let has_changed = *last != progress;
                *last = progress;
                has_changed
            });
            let level = progress.level;
            if level > place.person.level {
                place.person.level = level;
                place.fighter.level_up(&self.fighting, level, now);
                self.announce(News::LeveledUp {
                    username: place.person.username.clone(),
                    level,
                    condition: place.fighter.condition(now),
                });
            }
        }
    }

    /// Everyone whose latest EXP is not in the database yet, and how much they have.
    pub fn unsaved_exp(&self) -> Vec<(u64, u64)> {
        self.current.lock().unwrap().ledger.unsaved()
    }

    /// Notes that the database has this much EXP for a user.
    pub fn note_saved_exp(&self, user_id: u64, exp: u64) {
        let mut current = self.current.lock().unwrap();
        current.ledger.note_saved(user_id, exp);
    }

    /// Whether a user is in the lounge, and not only in line.
    pub fn has(&self, user_id: u64) -> bool {
        self.current.lock().unwrap().people.contains_key(&user_id)
    }

    /// Where a user is, if they have a visit.
    pub fn find(&self, user_id: u64) -> Option<Whereabouts> {
        let current = self.current.lock().unwrap();
        if current.people.contains_key(&user_id) {
            return Some(Whereabouts::InLounge);
        }
        let mut line = current.line.iter();
        let is_waiting = line.any(|waiting| waiting.user_id == user_id);
        is_waiting.then_some(Whereabouts::InLine)
    }

    /// Shows everyone in the lounge what someone has written to them, but for those who have
    /// blocked the author.
    pub fn say(&self, author: u64, said: Said) {
        self.announce(News::Said { author, said });
    }

    /// Tells everyone in the lounge that a message to all of them is gone. This goes the same
    /// way as the message, so it cannot get there first.
    pub fn take_back(&self, id: u64) {
        self.announce(News::Deleted { id });
    }

    /// Hands what a user has written to everyone they are connected to, and to nobody else
    /// (SEC-3). Their own app gets it too. It is never stored (DAT-2).
    ///
    /// Returns how many others got it. There is no answer if the user is not in the lounge.
    pub fn say_nearby(&self, user_id: u64, text: String) -> Option<usize> {
        // Nobody can walk away or come nearer in the meantime.
        let current = self.current.lock().unwrap();
        let place = current.people.get(&user_id)?;
        let others: Vec<_> = place.slots.voices().iter().flatten().collect();
        if others.is_empty() {
            return Some(0);
        }
        let said = Said {
            id: None,
            username: place.person.username.clone(),
            text,
            sent_at: Timestamp::now(),
        };
        for id in others.iter().copied().chain([&user_id]) {
            let delivery = Delivery::Nearby(said.clone());
            hand(&current.people[id], Handed::Message(delivery));
        }
        Some(others.len())
    }

    /// Hands a direct message to one user, if they are in the lounge. All others find it when
    /// they return, so store it first.
    pub fn tell(&self, user_id: u64, with: String, said: Said) {
        let current = self.current.lock().unwrap();
        if let Some(place) = current.people.get(&user_id) {
            hand(place, Handed::Message(Delivery::Direct { with, said }));
        }
    }

    /// Tells one user that a direct message is gone, if they are in the lounge. This goes the
    /// same way as the message too.
    pub fn take_back_from(&self, user_id: u64, id: u64) {
        let current = self.current.lock().unwrap();
        if let Some(place) = current.people.get(&user_id) {
            hand(place, Handed::Deleted { id });
        }
    }

    /// Everyone who is in the lounge now, the doors that are locked, and the news from
    /// this moment on.
    pub fn watch(&self) -> (Vec<Person>, Vec<Door>, broadcast::Receiver<News>) {
        let current = self.current.lock().unwrap();
        let now = Instant::now();
        let people = current.people.values().map(|place| place.person(now));
        let locked = current.doors.iter().filter(|door| door.is_locked).cloned();
        (people.collect(), locked.collect(), self.news.subscribe())
    }

    /// The dummies that are hurt or beaten. Look at them after [`Visits::watch`], so that no hit
    /// is missing. One can then be among the news too, which changes nothing.
    pub fn dummies(&self) -> Vec<DummyState> {
        let current = self.current.lock().unwrap();
        let now = Instant::now();
        let hurt = current.dummies.iter().filter(|dummy| !dummy.is_unhurt(now));
        hurt.map(|dummy| dummy.state(now)).collect()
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
    progress: watch::Receiver<Progress>,
    connected: watch::Receiver<Vec<Connection>>,
    muted_until: watch::Receiver<Option<Timestamp>>,
    messages: broadcast::Sender<Handed>,
    marks: broadcast::Sender<Marked>,
    end: Arc<End>,
}

impl Visit<'_> {
    /// The place of the user in line, where 1 is next, and every change to it. There
    /// is none once they are in the lounge.
    pub fn place_in_line(&self) -> watch::Receiver<Option<usize>> {
        self.place_in_line.clone()
    }

    /// The level and the EXP of the user, and every change to them in the training room.
    pub fn progress(&self) -> watch::Receiver<Progress> {
        self.progress.clone()
    }

    /// Everyone who the user is connected to, and every change to that. In line, that is
    /// nobody.
    pub fn connected(&self) -> watch::Receiver<Vec<Connection>> {
        self.connected.clone()
    }

    /// Until when nobody hears the user, and every change to that by an admin. It does not change
    /// when that time has come.
    pub fn muted_until(&self) -> watch::Receiver<Option<Timestamp>> {
        self.muted_until.clone()
    }

    /// The nearby and direct messages for the user, from this moment on, and which direct ones
    /// are gone. No other connection ever gets them.
    pub fn messages(&self) -> broadcast::Receiver<Handed> {
        self.messages.subscribe()
    }

    /// The cursors and lines on all shares that the user is on, their own and those they see.
    /// It begins with everything that is there now, so call this again after missing something.
    pub fn marks(&self) -> broadcast::Receiver<Marked> {
        let mut current = self.visits.current.lock().unwrap();
        let marks = self.marks.subscribe();
        let people = &mut current.people;
        if let Some(place) = self.place(people) {
            let user_id = self.user_id;
            let others: Vec<_> = place.slots.voices().iter().flatten().copied().collect();
            let now = Instant::now();
            for sharer in others.into_iter().chain([user_id]) {
                change_board(people, sharer, |board| board.all(user_id, now));
            }
        }
        marks
    }

    /// Whether the user has blocked someone. Once the visit is over, this says so about everyone,
    /// because it does not know any more.
    pub fn has_blocked(&self, other_id: u64) -> bool {
        let mut current = self.visits.current.lock().unwrap();
        let place = self.place(&mut current.people);
        place.is_none_or(|place| place.blocks.contains(&other_id))
    }

    /// Asks the relay for a connection for voice and video, which replaces the last one. The
    /// answer is among the events. Too many times at once are ignored.
    pub fn open_voice(&self, offer: String, events: UnboundedSender<relay::Event>, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let Some(place) = self.place(&mut current.people) else {
            return;
        };
        let Some(ready_at) = after(place.voice_ready_at, VOICE_GAP, now) else {
            return;
        };
        place.voice_ready_at = ready_at;
        self.visits.tell_relay(Command::Open {
            user_id: self.user_id,
            offer,
            events,
        });
    }

    /// Notes whether the camera of the user is on, and tells those they are connected to.
    /// Turning it on too many times at once is ignored.
    pub fn set_camera(&self, is_on: bool, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let people = &mut current.people;
        let Some(place) = self.place(people) else {
            return;
        };
        if place.has_camera == is_on {
            return;
        }
        if is_on {
            let Some(ready_at) = after(place.camera_ready_at, CAMERA_GAP, now) else {
                return;
            };
            place.camera_ready_at = ready_at;
        }
        place.has_camera = is_on;
        let partners = place.slots.voices().to_vec();
        tell_partners(people, &partners);
    }

    /// Notes whether the user shares a screen or a window, and tells those they are connected
    /// to. The picture can have their pointer on it already, see [`marks::Change::All`]. Beginning
    /// too many times at once is ignored.
    pub fn set_share(&self, is_on: bool, has_pointer: bool, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let people = &mut current.people;
        let Some(place) = self.place(people) else {
            return;
        };
        if place.share.is_some() == is_on {
            return;
        }
        if is_on {
            let Some(ready_at) = after(place.share_ready_at, SHARE_GAP, now) else {
                return;
            };
            place.share_ready_at = ready_at;
        }
        // Every share begins without any marks, and takes them with it when it ends (CUR-11).
        let colors = self.visits.slots() + 1;
        place.share = is_on.then(|| Board::new(colors, self.visits.fade, has_pointer));
        let partners = place.slots.voices().to_vec();
        tell_partners(people, &partners);
        update_board(people, self.user_id, now);
    }

    /// Makes the share of someone the large one for the user (SHR-2). It has to be someone who
    /// they are connected to, or the user, who then gets all others small.
    pub fn enlarge(&self, username: &str) {
        let mut current = self.visits.current.lock().unwrap();
        if let Some(sharer) = self.sharer(&mut current.people, username) {
            let user_id = self.user_id;
            self.visits.tell_relay(Command::Enlarge { user_id, sharer });
        }
    }

    /// Moves the cursor of the user on a share, draws there, or changes what is on it. Only those
    /// on the same share hear of it (SEC-3). Too many times at once are ignored.
    pub fn mark(&self, sharer: &str, mut action: Action, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let people = &mut current.people;
        let Some(place) = self.place(people) else {
            return;
        };
        let is_over = match action {
            Action::Point { .. } | Action::Draw { .. } => {
                place.recent_marks.is_over(MAX_MARKS_PER_SECOND, now)
            }
            Action::Erase | Action::Clear | Action::Allow { .. } => {
                place.recent_switches.is_over(MAX_SWITCHES_PER_SECOND, now)
            }
        };
        let Some(sharer) = self.sharer(people, sharer) else {
            return;
        };
        let user_id = self.user_id;
        change_board(people, sharer, |board| match &mut action {
            _ if !is_over => board.act(user_id, action, now),
            // Or the line would never fade.
            Action::Draw {
                points,
                is_finished: true,
                ..
            } => {
                points.clear();
                board.act(user_id, action, now)
            }
            Action::Allow { request, .. } => board.refuse(user_id, *request),
            _ => marks::News::new(),
        });
    }

    /// Finds someone whose share the user can be on: those who they are connected to, and the
    /// user.
    fn sharer(&self, people: &mut HashMap<u64, Place>, username: &str) -> Option<u64> {
        let partners = self.place(people)?.slots.voices().to_vec();
        let mut sharers = partners.into_iter().flatten().chain([self.user_id]);
        sharers.find(|id| people[id].person.username == username)
    }

    /// Takes the user one step further, or turns them, and tells everyone. A step
    /// onto a seat sits them down. If they cannot get to this spot now, this returns
    /// the one where they still are.
    pub fn walk(&self, to: Spot, now: Instant) -> Result<(), Spot> {
        let map = &self.visits.map;
        let mut current = self.visits.current.lock().unwrap();
        let Current { people, doors, .. } = &mut *current;
        let others = || {
            let others = people.iter().filter(|&(&id, _)| id != self.user_id);
            others.map(|(_, place)| place.person.spot.tile)
        };
        let seat = map.seat(to.tile);
        // On the floor, avatars never block anyone (MAP-3).
        let is_taken = seat.is_some() && others().any(|tile| tile == to.tile);
        let room = map.meeting_room(to.tile);
        let is_full = room.is_some() && {
            let inside = others().filter(|&tile| map.meeting_room(tile) == room);
            inside.count() >= self.visits.rules.max_people
        };
        let Some(place) = self.place(people) else {
            return Ok(());
        };
        let person = &mut place.person;
        let from = person.spot;
        if to == from {
            return Ok(());
        }
        // They get up on the same spot (PVP-6).
        if place.fighter.is_knocked_out(now) {
            return Err(from);
        }
        // Everyone on a seat looks the way it does.
        if is_taken || seat.is_some_and(|facing| facing != to.facing) {
            return Err(from);
        }
        // Whoever is inside already can move around freely.
        if room.is_some() && room != map.meeting_room(from.tile) {
            let door = doors.iter().find(|door| Some(door.room.as_str()) == room);
            if is_full || !door.is_some_and(|door| door.lets_in(&person.username)) {
                return Err(from);
            }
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
        self.visits.update_status(place);
        // Someone who only turns is still in the doorway.
        if to.tile != from.tile {
            let username = place.person.username.clone();
            self.visits.tidy_up(&mut current, &username, from.tile);
            self.visits.reconnect(&mut current);
        }
        Ok(())
    }

    /// Locks or unlocks the meeting room that the user is in. Too many times at once are
    /// ignored.
    pub fn set_lock(&self, is_locked: bool, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let Current { people, doors, .. } = &mut *current;
        let Some(place) = self.place(people) else {
            return;
        };
        let Some(room) = self.visits.map.meeting_room(place.person.spot.tile) else {
            return;
        };
        self.visits.change_door(doors, room, |door| {
            // Only a change counts, so that nobody has to wait after someone else was
            // faster.
            if door.is_locked == is_locked {
                return false;
            }
            let Some(ready_at) = after(place.lock_ready_at, LOCK_GAP, now) else {
                return false;
            };
            place.lock_ready_at = ready_at;
            door.set_lock(is_locked)
        });
    }

    /// Knocks on the door of a locked meeting room, if the user is in its doorway. That
    /// lasts until they leave the doorway.
    pub fn knock(&self) {
        let mut current = self.visits.current.lock().unwrap();
        let Current { people, doors, .. } = &mut *current;
        let Some(Place { person, .. }) = self.place(people) else {
            return;
        };
        if let Some(room) = self.visits.map.doorway(person.spot.tile) {
            let knock = |door: &mut Door| door.knock(&person.username);
            self.visits.change_door(doors, room, knock);
        }
    }

    /// Lets in someone who has knocked on the door of the meeting room that the user is
    /// in. They still have to walk in, and cannot while the room is full.
    pub fn let_in(&self, username: &str) {
        let mut current = self.visits.current.lock().unwrap();
        let Current { people, doors, .. } = &mut *current;
        let Some(place) = self.place(people) else {
            return;
        };
        if let Some(room) = self.visits.map.meeting_room(place.person.spot.tile) {
            let let_in = |door: &mut Door| door.let_in(username);
            self.visits.change_door(doors, room, let_in);
        }
    }

    /// Attacks the nearest person in front of the user, or the nearest dummy in the training room,
    /// and shows it to everyone (PVP-4). It passes by all that cannot be hit. Attacks that come too
    /// soon are ignored, and so are those of someone who is knocked out. Those who are protected
    /// can only train.
    pub fn attack(&self, now: Instant) {
        let visits = self.visits;
        let mut current = visits.current.lock().unwrap();
        let Current {
            people, dummies, ..
        } = &mut *current;
        let Some(place) = self.place(people) else {
            return;
        };
        let is_training = visits.map.area(place.person.spot.tile) == AreaKind::TrainingRoom;
        // This only keeps people from each other (PVP-2).
        let is_protected = !is_training && visits.is_protected(place);
        if is_protected || place.fighter.is_knocked_out(now) {
            return;
        }
        let cooldown = visits.fighting.cooldown;
        let ready_at = after_with(ATTACK_LEEWAY, place.attack_ready_at, cooldown, now);
        let Some(ready_at) = ready_at else {
            return;
        };
        place.attack_ready_at = ready_at;
        // This one still counts.
        place.fighter.expose(now);

        let Person {
            username,
            level,
            spot,
            ..
        } = place.person.clone();
        let damage = visits.fighting.damage(level);
        // Those who have beaten a dummy with this.
        let mut winners = BTreeSet::new();
        let hit = if is_training {
            visits.dummy(dummies, spot, now).map(|dummy| {
                winners = dummy.hit(&visits.training, self.user_id, damage, now);
                Hit::Dummy(dummy.state(now))
            })
        } else {
            let target = visits.target(people, self.user_id, spot, now);
            let target = target.and_then(|user_id| people.get_mut(&user_id));
            target.map(|target| {
                target.fighter.hit(&visits.fighting, damage, now);
                Hit::Person {
                    username: target.person.username.clone(),
                    condition: target.fighter.condition(now),
                }
            })
        };
        visits.announce(News::Attacked { username, hit });
        visits.reward(&mut current, winners, now);
    }

    /// Shows everyone an emote of the user. Too many at once are ignored.
    pub fn emote(&self, emote: Emote, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let Some(place) = self.place(&mut current.people) else {
            return;
        };
        if place.fighter.is_knocked_out(now) {
            return;
        }
        let Some(ready_at) = after(place.emote_ready_at, EMOTE_GAP, now) else {
            return;
        };
        place.emote_ready_at = ready_at;
        let username = place.person.username.clone();
        self.visits.announce(News::Emoted { username, emote });
    }

    /// Shows everyone that a pet is happy, because the user plays with it. That can be any pet that
    /// is out. Too many times at once are ignored.
    pub fn play_with_pet(&self, owner: &str, now: Instant) {
        let mut current = self.visits.current.lock().unwrap();
        let people = &mut current.people;
        let mut everyone = people.values().map(|place| &place.person);
        let is_out = everyone.any(|one| one.username == owner && one.appearance.pet.is_some());
        let Some(place) = self.place(people).filter(|_| is_out) else {
            return;
        };
        let Some(ready_at) = after(place.play_ready_at, PLAY_GAP, now) else {
            return;
        };
        place.play_ready_at = ready_at;
        let username = owner.to_owned();
        self.visits.announce(News::PetHappy { username });
    }

    /// Notes whether the user is away, also while they are in line.
    pub fn set_away(&self, is_away: bool) {
        let mut current = self.visits.current.lock().unwrap();
        let Current { people, line, .. } = &mut *current;
        if let Some(place) = self.place(people) {
            place.presence.is_away = is_away;
            self.visits.update_status(place);
        } else if let Some(waiting) = line
            .iter_mut()
            .find(|arrival| Arc::ptr_eq(&arrival.end, &self.end))
        {
            waiting.presence.is_away = is_away;
        }
    }

    /// The place of the user in the lounge, unless they are in line, or it belongs to
    /// another device by now.
    fn place<'a>(&self, people: &'a mut HashMap<u64, Place>) -> Option<&'a mut Place> {
        let place = people.get_mut(&self.user_id);
        place.filter(|place| Arc::ptr_eq(&place.end, &self.end))
    }

    /// Returns once the visit is over for a reason that the device does not know about.
    pub async fn ended(&self) -> Ending {
        self.end.notify.notified().await;
        *self.end.why.get().expect("there is a reason for each end")
    }
}

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        let mut current = self.visits.current.lock().unwrap();
        self.visits.leave(&mut current, self.user_id, &self.end);
    }
}

fn hand(place: &Place, handed: Handed) {
    // An error only means that the device is leaving.
    let _ = place.messages.send(handed);
}

/// Changes what is on the share of someone, if they share anything, and hands the news to those
/// who should have them.
fn change_board(
    people: &mut HashMap<u64, Place>,
    sharer: u64,
    change: impl FnOnce(&mut Board) -> marks::News,
) {
    let Some(place) = people.get_mut(&sharer) else {
        return;
    };
    let Some(board) = &mut place.share else {
        return;
    };
    let news = change(board);
    let sharer = place.person.username.clone();
    for (user_id, change) in news {
        if let Some(place) = people.get(&user_id) {
            let sharer = sharer.clone();
            // An error only means that the device is leaving.
            let _ = place.marks.send(Marked { sharer, change });
        }
    }
}

/// Notes who is on the share of someone, if they share anything: they and everyone they are
/// connected to. Call this after every change to that, and to who any of them has blocked.
fn update_board(people: &mut HashMap<u64, Place>, sharer: u64, now: Instant) {
    let Some(place) = people.get_mut(&sharer) else {
        return;
    };
    // It cannot stay where it is while this looks at the people around it.
    let Some(mut board) = place.share.take() else {
        return;
    };
    let partners = people[&sharer].slots.voices().iter().flatten();
    let guests = [&sharer].into_iter().chain(partners).map(|id| Guest {
        user_id: *id,
        username: &people[id].person.username,
        blocks: &people[id].blocks,
    });
    let news = board.set_people(&guests.collect::<Vec<_>>(), now);
    if let Some(place) = people.get_mut(&sharer) {
        place.share = Some(board);
    }
    change_board(people, sharer, |_| news);
}

/// Tells everyone in the slots of a user again who they are connected to.
fn tell_partners(people: &HashMap<u64, Place>, slots: &[Option<u64>]) {
    for &user_id in slots.iter().flatten() {
        tell_connections(people, user_id);
    }
}

/// Tells the visit of a user who they are connected to.
fn tell_connections(people: &HashMap<u64, Place>, user_id: u64) {
    let place = &people[&user_id];
    let connected = place.slots.voices().iter().zip(0..);
    let connected = connected.filter_map(|(&voice, slot)| {
        let other = &people[&voice?];
        Some(Connection {
            username: other.person.username.clone(),
            slot,
            has_camera: other.has_camera,
            has_share: other.share.is_some(),
        })
    });
    place.connected.send_replace(connected.collect());
}

/// When something is over that takes `time` and begins as soon as the last one is
/// over. There is no answer if it comes too early.
fn after(ready_at: Instant, time: Duration, now: Instant) -> Option<Instant> {
    after_with(LEEWAY, ready_at, time, now)
}

/// The same with another leeway. Whoever uses it has to wait longer after that, so nobody is
/// faster than others for long.
fn after_with(
    leeway: Duration,
    ready_at: Instant,
    time: Duration,
    now: Instant,
) -> Option<Instant> {
    let start = ready_at.max(now);
    (start <= now + leeway).then(|| start + time)
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::*;
    use crate::combat::tests::RULES;
    use crate::doors::Knock;
    use crate::map;
    use crate::models::{Hair, HairColor, Look, NamedPet, Outfit, OutfitColor, PetKind, Skin};
    use crate::training::tests::RULES as TRAINING;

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

    fn with_pet(name: Option<&str>) -> Appearance {
        let pet = NamedPet {
            kind: PetKind::Fox,
            name: name.map(str::to_owned),
        };
        Appearance {
            pet: Some(pet),
            ..APPEARANCE
        }
    }

    const MILLISECOND: Duration = Duration::from_millis(1);

    const FADE: Duration = Duration::from_secs(5);

    /// Without protection on arrival, so that nothing about anyone changes with time until they
    /// are hit.
    const FIGHTING: Fighting = Fighting {
        protect: Duration::ZERO,
        ..RULES
    };

    /// A lounge with room for everyone.
    fn visits() -> Visits {
        visits_for(100)
    }

    fn visits_for(capacity: usize) -> Visits {
        visits_with(capacity, 100)
    }

    /// A lounge with room for everyone, but only for some in the meeting room.
    fn visits_with_room_for(max_people: usize) -> Visits {
        visits_with(100, max_people)
    }

    fn visits_with(capacity: usize, max_people: usize) -> Visits {
        // Nobody reads the commands.
        let (relay, _) = mpsc::unbounded_channel();
        let rules = Rules {
            range_tiles: 3.0,
            max_people,
        };
        let map = map::tests::small();
        Visits::new(map, capacity, rules, FIGHTING, TRAINING, FADE, relay)
    }

    /// A lounge where people are protected after they arrive.
    fn visits_with_protection() -> Visits {
        Visits {
            fighting: RULES,
            ..visits()
        }
    }

    fn enter<'a>(visits: &'a Visits, user_id: u64, username: &str) -> Visit<'a> {
        enter_with(visits, user_id, username, &[])
    }

    /// Someone who has blocked others.
    fn enter_with<'a>(
        visits: &'a Visits,
        user_id: u64,
        username: &str,
        blocks: &[u64],
    ) -> Visit<'a> {
        let newcomer = Newcomer {
            blocks: blocks.iter().copied().collect(),
            ..newcomer(username)
        };
        visits.enter(user_id, newcomer)
    }

    fn newcomer(username: &str) -> Newcomer {
        Newcomer {
            username: username.to_owned(),
            appearance: APPEARANCE,
            stored_exp: 0,
            do_not_disturb: false,
            blocks: HashSet::new(),
            muted_until: None,
        }
    }

    fn enter_with_exp<'a>(
        visits: &'a Visits,
        user_id: u64,
        username: &str,
        stored_exp: u64,
    ) -> Visit<'a> {
        let newcomer = Newcomer {
            stored_exp,
            ..newcomer(username)
        };
        visits.enter(user_id, newcomer)
    }

    const UNHURT: Condition = Condition {
        health: 1.0,
        recovers_in_ms: 0,
        protected_ms: 0,
    };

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
            condition: UNHURT,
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
        let (_, _, mut news) = visits.watch();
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
        let (people, _, mut news) = visits.watch();
        assert_eq!(people, [person("one")]);

        let second = enter(&visits, 2, "two");
        assert_eq!(news.try_recv().unwrap(), News::Person(person("two")));

        for name in [None, Some("Miso")] {
            let changed = Person {
                appearance: with_pet(name),
                ..person("two")
            };
            visits.change(2, with_pet(name));
            assert_eq!(news.try_recv().unwrap(), News::Person(changed.clone()));
            // Those who come later see it too.
            assert!(visits.watch().0.contains(&changed));
        }

        drop(second);
        let username = "two".to_owned();
        assert_eq!(news.try_recv().unwrap(), News::Left { username });
        assert_eq!(visits.watch().0, [person("one")]);

        // Someone who is not in the lounge does not appear there by changing.
        visits.change(2, with_pet(None));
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
        let (_, _, mut news) = visits.watch();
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
        let (_, _, mut news) = visits.watch();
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
        visits.change(1, with_pet(None));
        let (_, _, mut news) = visits.watch();
        let waiting = enter(&visits, 2, "two");
        let now = Instant::now();
        assert_eq!(waiting.walk(spot(2, 1, Facing::Right), now), Ok(()));
        waiting.emote(Emote::Wave, now);
        waiting.play_with_pet("one", now);
        visits.change(2, with_pet(None));
        assert!(news.try_recv().is_err());

        // They enter as they chose to appear in the meantime.
        drop(inside);
        let changed = Person {
            appearance: with_pet(None),
            ..person("two")
        };
        assert_eq!(visits.watch().0, [changed]);
    }

    #[test]
    fn everyone_learns_who_walks_and_who_turns() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let (_, _, mut news) = visits.watch();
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
        let (_, _, mut news) = visits.watch();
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
        let (_, _, mut news) = visits.watch();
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
        let (_, _, mut news) = visits.watch();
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
        let (_, _, mut news) = visits.watch();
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

    /// Whose pets have been happy since the last time.
    fn happy_pets(news: &mut broadcast::Receiver<News>) -> Vec<String> {
        let news = std::iter::from_fn(|| news.try_recv().ok());
        let owners = news.filter_map(|news| match news {
            News::PetHappy { username } => Some(username),
            _ => None,
        });
        owners.collect()
    }

    #[test]
    fn everyone_learns_who_has_a_happy_pet() {
        let visits = visits();
        let first = enter(&visits, 1, "one");
        let second = enter(&visits, 1, "one");
        let other = enter(&visits, 2, "two");
        visits.change(2, with_pet(None));
        let (_, _, mut news) = visits.watch();
        let mut now = Instant::now();
        // The visit on this device is over.
        first.play_with_pet("two", now);
        // Someone without a pet, and nobody at all
        for owner in ["one", "Two", "three", ""] {
            second.play_with_pet(owner, now);
        }
        assert!(happy_pets(&mut news).is_empty());

        // It can be the pet of someone else, and the user's own.
        for visit in [&second, &other] {
            visit.play_with_pet("two", now);
            assert_eq!(happy_pets(&mut news), ["two"]);
        }

        now += PLAY_GAP;
        visits.change(2, APPEARANCE);
        second.play_with_pet("two", now);
        assert!(happy_pets(&mut news).is_empty(), "it is at home");
    }

    #[test]
    fn nobody_floods_others_with_happy_pets() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let other = enter(&visits, 2, "two");
        for user_id in [1, 2] {
            visits.change(user_id, with_pet(None));
        }
        let (_, _, mut news) = visits.watch();
        let mut times_at_once = |now| {
            // More pets do not mean more news.
            for _ in 0..50 {
                visit.play_with_pet("one", now);
                visit.play_with_pet("two", now);
            }
            happy_pets(&mut news).len()
        };
        let now = Instant::now();
        assert_eq!(times_at_once(now), 2);
        assert_eq!(times_at_once(now + PLAY_GAP - MILLISECOND), 0);
        assert_eq!(times_at_once(now + PLAY_GAP), 1);

        // Nobody has to wait for a pet before they can walk or play an emote.
        drop(other);
        assert_eq!(steps_at_once(&visit, now), 3);
        visit.emote(Emote::Wave, now);
        let is_emote = |news: News| matches!(news, News::Emoted { .. });
        assert!(std::iter::from_fn(|| news.try_recv().ok()).any(is_emote));
    }

    /// Who was hit since the last time, or nobody for each attack that has missed.
    fn hits(news: &mut broadcast::Receiver<News>) -> Vec<Option<String>> {
        let news = std::iter::from_fn(|| news.try_recv().ok());
        let hits = news.filter_map(|news| match news {
            News::Attacked { hit, .. } => Some(hit.map(|hit| match hit {
                Hit::Person { username, .. } => username,
                Hit::Dummy(DummyState { tile, .. }) => format!("dummy at {}, {}", tile.x, tile.y),
            })),
            _ => None,
        });
        hits.collect()
    }

    fn hit(username: &str) -> Option<String> {
        Some(username.to_owned())
    }

    /// Attacks as often as it takes to knock out a user of level 1, and returns the time of the
    /// last attack.
    fn knock_out(attacker: &Visit, start: Instant) -> Instant {
        for count in 0..10 {
            attacker.attack(start + count * RULES.cooldown);
        }
        start + 9 * RULES.cooldown
    }

    #[test]
    fn everyone_learns_who_attacks_and_who_is_hit() {
        let visits = visits();
        let (first, _second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let (_, _, mut news) = visits.watch();
        first.attack(Instant::now());
        let attacked = News::Attacked {
            username: "one".to_owned(),
            hit: Some(Hit::Person {
                username: "two".to_owned(),
                condition: Condition {
                    health: 0.9,
                    recovers_in_ms: 10_000,
                    protected_ms: 0,
                },
            }),
        };
        assert_eq!(news.try_recv().unwrap(), attacked);
        assert!(news.try_recv().is_err());
        // Those who come later see it too.
        let people = visits.watch().0;
        let mut health: Vec<_> = people.iter().map(|one| one.condition.health).collect();
        health.sort_by(f64::total_cmp);
        assert_eq!(health, [0.9, 1.0]);
    }

    #[test]
    fn an_attack_hits_the_nearest_person_in_front() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let third = enter(&visits, 3, "three");
        let (_, _, mut news) = visits.watch();
        let mut now = Instant::now();
        let mut attack_after = |steps: &[(&Visit, Spot)]| {
            for &(visit, step) in steps {
                now += Duration::from_secs(1);
                visit.walk(step, now).unwrap();
            }
            first.attack(now);
            hits(&mut news).pop().unwrap()
        };
        // Both are to the right, and the user looks down.
        let steps = [
            (&second, spot(2, 1, Facing::Right)),
            (&third, spot(2, 1, Facing::Right)),
            (&third, spot(3, 1, Facing::Right)),
        ];
        assert_eq!(attack_after(&steps), None);
        assert_eq!(
            attack_after(&[(&first, spot(1, 1, Facing::Right))]),
            hit("two")
        );
        // Two tiles are too far.
        let steps = [
            (&second, spot(2, 2, Facing::Down)),
            (&second, spot(2, 3, Facing::Down)),
        ];
        assert_eq!(attack_after(&steps), None);
        // A diagonal is not, and it is in front from both sides.
        let up = (&second, spot(2, 2, Facing::Up));
        assert_eq!(attack_after(&[up]), hit("two"));
        let down = (&first, spot(1, 1, Facing::Down));
        assert_eq!(attack_after(&[down]), hit("two"));
        let left = (&first, spot(1, 1, Facing::Left));
        assert_eq!(attack_after(&[left]), None);
        // Nobody is nearer than someone on the same tile.
        let steps = [
            (&first, spot(1, 1, Facing::Right)),
            (&third, spot(2, 1, Facing::Left)),
            (&third, spot(1, 1, Facing::Left)),
        ];
        assert_eq!(attack_after(&steps), hit("three"));
    }

    #[test]
    fn an_attack_passes_by_those_who_cannot_be_hit() {
        // It does not matter who has blocked the other.
        for [first_blocks, second_blocks] in [[&[2][..], &[]], [&[], &[1]]] {
            let visits = visits();
            let first = enter_with(&visits, 1, "one", first_blocks);
            let _blocked = enter_with(&visits, 2, "two", second_blocks);
            let _busy = enter(&visits, 3, "three");
            let _next = enter(&visits, 4, "four");
            let _last = enter(&visits, 5, "five");
            visits.set_do_not_disturb(3, true);
            let (_, _, mut news) = visits.watch();
            let now = knock_out(&first, Instant::now()) + RULES.cooldown;
            assert_eq!(hits(&mut news), vec![hit("four"); 10]);
            // They are knocked out now.
            first.attack(now);
            assert_eq!(hits(&mut news), [hit("five")]);
        }
    }

    #[test]
    fn a_block_ends_a_fight_until_it_is_undone() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let (_, _, mut news) = visits.watch();
        let mut now = Instant::now();
        for (is_blocked, on_second, on_first) in [
            (false, hit("two"), hit("one")),
            (true, None, None),
            (false, hit("two"), hit("one")),
        ] {
            visits.set_block(1, 2, is_blocked);
            first.attack(now);
            second.attack(now);
            assert_eq!(hits(&mut news), [on_second, on_first]);
            now += 2 * RULES.cooldown;
        }
    }

    #[test]
    fn protection_begins_in_the_middle_of_a_fight() {
        type Change = fn(&Visits, &Visit, bool, Instant);
        let ways: [(&str, Change); 3] = [
            ("room", |_, visit, is_on, now| {
                let to = if is_on { INSIDE } else { DOORWAY };
                visit.walk(to, now).unwrap();
            }),
            ("away", |_, visit, is_on, _| visit.set_away(is_on)),
            ("do not disturb", |visits, visit, is_on, _| {
                visits.set_do_not_disturb(visit.user_id, is_on);
            }),
        ];
        for (how, change) in ways {
            let visits = visits();
            let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
            let mut now = walk_to_the_doorway(&first).max(walk_to_the_doorway(&second));
            let (_, _, mut news) = visits.watch();
            let mut fight = || {
                now += RULES.cooldown;
                first.attack(now);
                second.attack(now);
                (hits(&mut news), now)
            };
            let both = [hit("two"), hit("one")];
            assert_eq!(fight().0, both, "{how}");

            let (_, now) = fight();
            change(&visits, &second, true, now);
            // Only the other one can still attack, and hits nobody.
            assert_eq!(fight().0, [None], "{how}");
            let (_, now) = fight();
            change(&visits, &second, false, now);
            assert_eq!(fight().0, both, "{how}");
        }
    }

    /// A lounge with a training room.
    fn visits_with_dummies() -> Visits {
        let (relay, _) = mpsc::unbounded_channel();
        let rules = Rules {
            range_tiles: 3.0,
            max_people: 100,
        };
        let map = Map::shipped();
        Visits::new(map, 100, rules, FIGHTING, TRAINING, FADE, relay)
    }

    /// Puts someone on a spot at once, because every step on the way would take too long.
    fn put(visits: &Visits, user_id: u64, spot: Spot) {
        let mut current = visits.current.lock().unwrap();
        current.people.get_mut(&user_id).unwrap().person.spot = spot;
    }

    /// Beside the first dummy, which is on the right.
    const AT_DUMMY: Spot = Spot {
        tile: Tile { x: 38, y: 4 },
        facing: Facing::Right,
    };

    const DUMMY: &str = "dummy at 39, 4";

    /// Attacks until something is beaten that has the health of a dummy, and returns the time
    /// when the next one is back.
    fn beat_dummy(attacker: &Visit, start: Instant) -> Instant {
        for count in 0..5 {
            attacker.attack(start + count * RULES.cooldown);
        }
        start + 4 * RULES.cooldown + TRAINING.respawn
    }

    fn total_exp(visit: &Visit) -> u64 {
        visit.progress().borrow().total_exp
    }

    #[test]
    fn nobody_can_fight_in_the_training_room() {
        let visits = visits_with_dummies();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 5, "two"));
        let (_, _, mut news) = visits.watch();
        let now = Instant::now();
        first.attack(now);
        assert_eq!(hits(&mut news), [hit("two")]);

        // Without a dummy that is near enough
        let inside = spot(41, 6, Facing::Down);
        assert_eq!(visits.map.area(inside.tile), AreaKind::TrainingRoom);
        for user_id in [1, 5] {
            put(&visits, user_id, inside);
        }
        first.attack(now + RULES.cooldown);
        second.attack(now + RULES.cooldown);
        assert_eq!(hits(&mut news), [None, None]);

        // Nobody can attack from one side of the door to the other either.
        put(&visits, 1, spot(45, 12, Facing::Down));
        put(&visits, 5, spot(45, 13, Facing::Up));
        assert_eq!(
            visits.map.area(Tile { x: 45, y: 13 }),
            AreaKind::LoungeFloor
        );
        first.attack(now + 2 * RULES.cooldown);
        second.attack(now + 2 * RULES.cooldown);
        assert_eq!(hits(&mut news), [None, None]);
    }

    #[test]
    fn an_attack_hits_the_nearest_dummy_in_front() {
        let visits = visits_with_dummies();
        let visit = enter(&visits, 1, "one");
        let (_, _, mut news) = visits.watch();
        let mut now = Instant::now();
        for (spot, expected) in [
            (AT_DUMMY, hit(DUMMY)),
            (spot(38, 4, Facing::Left), None),
            (spot(37, 4, Facing::Right), None),
            (spot(38, 3, Facing::Right), hit(DUMMY)),
            (spot(38, 3, Facing::Down), hit(DUMMY)),
            (spot(38, 3, Facing::Up), None),
            (spot(43, 9, Facing::Up), hit("dummy at 43, 8")),
        ] {
            put(&visits, 1, spot);
            now += RULES.cooldown;
            visit.attack(now);
            assert_eq!(hits(&mut news), [expected], "{spot:?}");
        }
    }

    #[test]
    fn dummies_can_only_be_hit_from_inside_the_training_room() {
        let visits = Visits {
            fighting: Fighting {
                reach_tiles: 100.0,
                ..FIGHTING
            },
            ..visits_with_dummies()
        };
        let visit = enter(&visits, 1, "one");
        let (_, _, mut news) = visits.watch();
        let now = Instant::now();
        // In the doorway, and in a meeting room
        put(&visits, 1, spot(45, 13, Facing::Up));
        visit.attack(now);
        assert_eq!(hits(&mut news), [None]);
        put(&visits, 1, spot(35, 4, Facing::Right));
        assert_eq!(visits.map.area(Tile { x: 35, y: 4 }), AreaKind::MeetingRoom);
        visit.attack(now + RULES.cooldown);
        assert_eq!(hits(&mut news), []);
        assert_eq!(visits.dummies(), []);

        put(&visits, 1, spot(45, 12, Facing::Up));
        visit.attack(now + RULES.cooldown);
        assert_eq!(hits(&mut news), [hit("dummy at 43, 8")]);
    }

    #[test]
    fn everyone_learns_how_a_dummy_is_doing() {
        let visits = visits_with_dummies();
        let visit = enter(&visits, 1, "one");
        put(&visits, 1, AT_DUMMY);
        let (_, _, mut news) = visits.watch();
        let now = Instant::now();
        visit.attack(now);
        let hurt = DummyState {
            tile: Tile { x: 39, y: 4 },
            health: 0.8,
            returns_in_ms: 0,
        };
        let attacked = News::Attacked {
            username: "one".to_owned(),
            hit: Some(Hit::Dummy(hurt)),
        };
        assert_eq!(news.try_recv().unwrap(), attacked);
        // Those who come later see it too.
        assert_eq!(visits.dummies(), [hurt]);

        for count in 1..5 {
            visit.attack(now + count * RULES.cooldown);
        }
        let last = std::iter::from_fn(|| news.try_recv().ok()).last();
        let beaten = DummyState {
            health: 0.0,
            returns_in_ms: 3000,
            ..hurt
        };
        let attacked = News::Attacked {
            username: "one".to_owned(),
            hit: Some(Hit::Dummy(beaten)),
        };
        assert_eq!(last, Some(attacked));

        // Nobody can hit it until it is back.
        let back = now + 4 * RULES.cooldown + TRAINING.respawn;
        visit.attack(back - RULES.cooldown);
        assert_eq!(hits(&mut news), [None]);
        visit.attack(back);
        assert_eq!(hits(&mut news), [hit(DUMMY)]);
    }

    #[test]
    fn everyone_who_hit_a_dummy_gets_exp_even_if_they_have_left() {
        let visits = visits_with_dummies();
        let first = enter(&visits, 1, "one");
        let (second, third) = (enter(&visits, 2, "two"), enter(&visits, 3, "three"));
        let bystander = enter(&visits, 4, "four");
        let mut changes = first.progress();
        for user_id in 1..=4 {
            put(&visits, user_id, AT_DUMMY);
        }
        let now = Instant::now();
        second.attack(now);
        third.attack(now);
        // One of them is on the lounge floor by then, and the other one is not there at all.
        put(&visits, 2, spot(26, 30, Facing::Down));
        drop(third);
        for count in 0..2 {
            first.attack(now + count * RULES.cooldown);
        }
        assert_eq!([&first, &second].map(total_exp), [0, 0]);
        assert!(!changes.has_changed().unwrap());

        first.attack(now + 2 * RULES.cooldown);
        assert_eq!([&first, &second, &bystander].map(total_exp), [10, 10, 0]);
        assert!(changes.has_changed().unwrap());
        changes.mark_unchanged();
        let mut unsaved = visits.unsaved_exp();
        unsaved.sort_unstable();
        assert_eq!(unsaved, [(1, 10), (2, 10), (3, 10)]);
        // The database does not have it yet when they return.
        let third = enter(&visits, 3, "three");
        assert_eq!(total_exp(&third), 10);

        visits.note_saved_exp(1, 10);
        visits.note_saved_exp(2, 10);
        assert_eq!(visits.unsaved_exp(), [(3, 10)]);
    }

    #[test]
    fn a_fight_gives_no_exp() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        knock_out(&first, Instant::now());
        assert_eq!([&first, &second].map(total_exp), [0, 0]);
        assert!(visits.unsaved_exp().is_empty());
    }

    #[test]
    fn those_who_do_not_want_to_be_disturbed_can_train() {
        let visits = visits_with_dummies();
        let visit = enter(&visits, 1, "one");
        put(&visits, 1, AT_DUMMY);
        visits.set_do_not_disturb(1, true);
        visit.set_away(true);
        beat_dummy(&visit, Instant::now());
        assert_eq!(total_exp(&visit), 10);
    }

    #[test]
    fn a_new_level_refills_health_and_everyone_learns_of_it() {
        let visits = visits_with_dummies();
        let visit = enter_with_exp(&visits, 1, "one", 90);
        let other = enter(&visits, 5, "two");
        let now = Instant::now();
        other.attack(now);
        let condition = |now| {
            let current = visits.current.lock().unwrap();
            current.people[&1].person(now).condition
        };
        assert_eq!(condition(now).health, 0.9);

        put(&visits, 1, AT_DUMMY);
        let (_, _, mut news) = visits.watch();
        let back = beat_dummy(&visit, now);
        let news: Vec<_> = std::iter::from_fn(|| news.try_recv().ok()).collect();
        let leveled_up = News::LeveledUp {
            username: "one".to_owned(),
            level: 2,
            condition: UNHURT,
        };
        // Only after the last hit
        assert_eq!(news.len(), 6);
        assert_eq!(news[5], leveled_up);
        let progress = Progress {
            level: 2,
            total_exp: 100,
            exp: 0,
            needed: Some(200),
        };
        assert_eq!(*visit.progress().borrow(), progress);
        // Those who come later see it too.
        let people = visits.watch().0;
        let person = people.iter().find(|one| one.username == "one").unwrap();
        assert_eq!((person.level, person.condition.health), (2, 1.0));

        // The next hit takes 2% more.
        visit.attack(back);
        assert!((visits.dummies()[0].health - 0.796).abs() < 1e-9);
        // It is still the same level after another visit, before anything is saved.
        drop(visit);
        let visit = enter_with_exp(&visits, 1, "one", 90);
        assert_eq!(*visit.progress().borrow(), progress);
    }

    #[test]
    fn exp_stops_counting_at_the_highest_level() {
        let visits = visits_with_dummies();
        let visit = enter_with_exp(&visits, 1, "one", 122_480);
        put(&visits, 1, AT_DUMMY);
        let mut changes = visit.progress();
        let mut now = Instant::now();
        for (expected, level) in [(122_490, 49), (122_500, 50)] {
            now = beat_dummy(&visit, now);
            assert!(changes.has_changed().unwrap());
            let progress = *changes.borrow_and_update();
            assert_eq!((progress.total_exp, progress.level), (expected, level));
        }
        beat_dummy(&visit, now);
        assert!(!changes.has_changed().unwrap());
        assert_eq!(visits.unsaved_exp(), [(1, 122_500)]);
    }

    #[test]
    fn arriving_protects_people_until_they_attack() {
        let visits = visits_with_protection();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let (people, _, mut news) = visits.watch();
        assert!(people.iter().all(|one| one.condition.protected_ms > 4000));
        let now = Instant::now();
        // The attack counts, but the other one is still protected.
        first.attack(now);
        assert_eq!(hits(&mut news), [None]);
        second.attack(now);
        assert_eq!(hits(&mut news), [hit("one")]);
        first.attack(now + RULES.cooldown);
        assert_eq!(hits(&mut news), [hit("two")]);

        // It also ends by itself.
        let third = enter(&visits, 3, "three");
        second.walk(spot(2, 1, Facing::Right), now).unwrap();
        let later = Instant::now() + RULES.protect;
        first.attack(later - Duration::from_secs(1));
        assert_eq!(hits(&mut news), [None]);
        first.attack(later);
        assert_eq!(hits(&mut news), [hit("three")]);
        drop(third);
    }

    #[test]
    fn nobody_attacks_faster_than_others() {
        let visits = visits();
        let (first, _second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let (_, _, mut news) = visits.watch();
        let mut attacks_at_once = |now| {
            (0..100).for_each(|_| first.attack(now));
            hits(&mut news).len()
        };
        let now = Instant::now();
        assert_eq!(attacks_at_once(now), 1);
        let early = RULES.cooldown - ATTACK_LEEWAY;
        assert_eq!(attacks_at_once(now + early - MILLISECOND), 0);
        // The leeway is there once, and not again right after.
        assert_eq!(attacks_at_once(now + early), 1);
        assert_eq!(attacks_at_once(now + 2 * early), 0);
        assert_eq!(attacks_at_once(now + early + RULES.cooldown), 1);
        // Waiting for longer does not save up any more.
        assert_eq!(attacks_at_once(now + 100 * RULES.cooldown), 1);
    }

    #[test]
    fn someone_who_is_knocked_out_can_do_nothing_until_they_get_up() {
        let visits = visits_with_protection();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = knock_out(&first, Instant::now() + RULES.protect);
        let (_, _, mut news) = visits.watch();
        let start = person("two").spot;
        let step = spot(2, 1, Facing::Right);
        let last = now + RULES.knockout - MILLISECOND;
        for now in [now, last] {
            assert_eq!(second.walk(step, now), Err(start));
            assert_eq!(second.walk(spot(1, 1, Facing::Up), now), Err(start));
            second.emote(Emote::Cry, now);
            second.attack(now);
            assert!(news.try_recv().is_err());
        }

        // They get up on the same spot, and are protected.
        let up = now + RULES.knockout;
        let condition = |now| {
            let current = visits.current.lock().unwrap();
            current.people[&2].person(now).condition
        };
        assert_eq!(condition(last).health, 0.0);
        let protected = Condition {
            protected_ms: 5000,
            ..UNHURT
        };
        assert_eq!(condition(up), protected);
        first.attack(up);
        assert_eq!(hits(&mut news), [None]);
        assert_eq!(second.walk(step, up), Ok(()));
        second.walk(start, up + map::STEP_TIME).unwrap();
        second.attack(up + map::STEP_TIME);
        assert_eq!(hits(&mut news), [hit("one")]);
        first.attack(up + RULES.cooldown);
        assert_eq!(hits(&mut news), [hit("two")]);
    }

    #[test]
    fn higher_levels_win_with_fewer_hits() {
        let visits = visits();
        let first = enter(&visits, 1, "one");
        // This is level 10.
        let strong = enter_with_exp(&visits, 2, "two", 4500);
        let (_, _, mut news) = visits.watch();
        for (attacker, user_id, expected) in [(&strong, 1, 9), (&first, 2, 12)] {
            // After everything that has happened before
            let start = Instant::now() + u32::try_from(user_id).unwrap() * Duration::from_secs(60);
            let is_up = |&count: &u32| {
                let now = start + count * RULES.cooldown;
                attacker.attack(now);
                let current = visits.current.lock().unwrap();
                !current.people[&user_id].fighter.is_knocked_out(now)
            };
            let count = (0..100).take_while(is_up).count() + 1;
            assert_eq!(count, expected);
            assert_eq!(hits(&mut news).len(), expected);
        }
    }

    #[test]
    fn everything_else_goes_on_during_a_knockout() {
        let (relay, mut commands) = mpsc::unbounded_channel();
        let visits = Visits { relay, ..visits() };
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = Instant::now();
        second.set_camera(true, now);
        second.set_share(true, false, now);
        let mut changes = [&first, &second].map(Visit::connected);
        changes
            .iter_mut()
            .for_each(|change| change.mark_unchanged());
        told(&mut commands);

        let now = knock_out(&first, now);
        assert!(
            visits.current.lock().unwrap().people[&2]
                .fighter
                .is_knocked_out(now)
        );
        assert_eq!(told(&mut commands), [""; 0]);
        for changes in &changes {
            assert!(!changes.has_changed().unwrap());
        }
        assert_eq!(
            (cameras(&first), sharers(&first)),
            (vec!["two".into()], vec!["two".into()])
        );
        // They can still talk, and draw on the share.
        let mut on_first = first.messages();
        assert_eq!(visits.say_nearby(2, "ouch".to_owned()), Some(1));
        assert_eq!(handed(&mut on_first), texts(&[("two", "ouch")]));
        let mut marks = first.marks();
        marked(&mut marks);
        second.mark("two", line(1), now);
        assert_eq!(marked(&mut marks), ["two drawn"]);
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

        let (_, _, mut news) = visits.watch();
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
    fn the_first_status_that_applies_wins() {
        use AreaKind::{LoungeFloor, MeetingRoom, TrainingRoom};
        for (do_not_disturb, area, is_away, expected) in [
            (true, MeetingRoom, true, Status::DoNotDisturb),
            (true, LoungeFloor, false, Status::DoNotDisturb),
            (false, MeetingRoom, true, Status::InMeeting),
            (false, MeetingRoom, false, Status::InMeeting),
            (false, LoungeFloor, true, Status::Away),
            (false, TrainingRoom, true, Status::Away),
            (false, LoungeFloor, false, Status::Available),
            (false, TrainingRoom, false, Status::Available),
        ] {
            let presence = Presence {
                do_not_disturb,
                is_away,
            };
            let status = Status::new(presence, area);
            assert_eq!(status, expected, "{presence:?} in {area:?}");
        }
    }

    /// The statuses that everyone has been told about since the last time.
    fn status_news(news: &mut broadcast::Receiver<News>) -> Vec<Status> {
        let news = std::iter::from_fn(|| news.try_recv().ok());
        let statuses = news.filter_map(|news| match news {
            News::Person(person) => Some(person.status),
            _ => None,
        });
        statuses.collect()
    }

    #[test]
    fn do_not_disturb_stays_on_in_and_out_of_a_meeting_room() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let (_, _, mut news) = visits.watch();
        visits.set_do_not_disturb(1, true);
        assert_eq!(status_news(&mut news), [Status::DoNotDisturb]);
        // Those who come later see it too.
        assert_eq!(visits.watch().0[0].status, Status::DoNotDisturb);

        // It is still on, so there is nothing to tell.
        visits.set_do_not_disturb(1, true);
        visit.set_away(true);
        visit.set_away(false);
        let now = walk_inside(&visit);
        visit.walk(DOORWAY, now).unwrap();
        visit.walk(INSIDE, now).unwrap();
        assert_eq!(status_news(&mut news), []);

        visits.set_do_not_disturb(1, false);
        assert_eq!(status_news(&mut news), [Status::InMeeting]);
    }

    #[test]
    fn someone_who_is_away_shows_it_outside_of_meeting_rooms() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let (_, _, mut news) = visits.watch();
        visit.set_away(true);
        visit.set_away(true);
        assert_eq!(status_news(&mut news), [Status::Away]);

        // An avatar that follows someone can still go in and out.
        let now = walk_inside(&visit);
        assert_eq!(status_news(&mut news), [Status::InMeeting]);
        visit.walk(DOORWAY, now).unwrap();
        assert_eq!(status_news(&mut news), [Status::Away]);

        visit.set_away(false);
        visit.set_away(false);
        assert_eq!(status_news(&mut news), [Status::Available]);
    }

    #[test]
    fn people_in_line_enter_with_their_status() {
        let visits = visits_for(1);
        let inside = enter(&visits, 1, "one");
        let waiting = enter(&visits, 2, "two");
        let (_, _, mut news) = visits.watch();
        waiting.set_away(true);
        visits.set_do_not_disturb(2, true);
        assert_eq!(status_news(&mut news), []);

        drop(inside);
        assert_eq!(status_news(&mut news), [Status::DoNotDisturb]);
        // This was only hidden.
        visits.set_do_not_disturb(2, false);
        assert_eq!(status_news(&mut news), [Status::Away]);

        // Someone who is neither here nor in line does not appear by this.
        visits.set_do_not_disturb(1, true);
        assert_eq!(status_news(&mut news), []);
        assert_eq!(names(&visits), ["two"]);
    }

    #[test]
    fn nobody_is_away_on_a_device_that_they_have_just_entered_from() {
        // Both in the lounge and in line
        for capacity in [2, 1] {
            let visits = visits_for(capacity);
            let inside = enter(&visits, 1, "one");
            let first = enter(&visits, 2, "two");
            first.set_away(true);
            let _second = enter(&visits, 2, "two");
            // The first device has nothing to say any more.
            first.set_away(true);
            drop(inside);
            assert_eq!(visits.watch().0, [person("two")], "{capacity}");
        }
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

    /// The doorway of the meeting room, and the tile behind it.
    const DOORWAY: Spot = Spot {
        tile: Tile { x: 3, y: 1 },
        facing: Facing::Right,
    };
    const INSIDE: Spot = Spot {
        tile: Tile { x: 4, y: 1 },
        facing: Facing::Right,
    };

    /// Walks from the entrance to the doorway of the meeting room, and returns the time
    /// when the user is there.
    fn walk_to_the_doorway(visit: &Visit) -> Instant {
        let now = Instant::now();
        visit.walk(spot(2, 1, Facing::Right), now).unwrap();
        visit.walk(DOORWAY, now + map::STEP_TIME).unwrap();
        now + 2 * map::STEP_TIME
    }

    /// The same, but goes on into the room.
    fn walk_inside(visit: &Visit) -> Instant {
        let now = walk_to_the_doorway(visit);
        visit.walk(INSIDE, now).unwrap();
        now + map::STEP_TIME
    }

    /// The locked door of the meeting room, with the names of those who have knocked and
    /// whether they are let in.
    fn locked(knocks: &[(&str, bool)]) -> Door {
        let knocks = knocks.iter().map(|&(username, is_let_in)| Knock {
            username: username.to_owned(),
            is_let_in,
        });
        Door {
            room: "Room".to_owned(),
            is_locked: true,
            knocks: knocks.collect(),
        }
    }

    fn doors(visits: &Visits) -> Vec<Door> {
        visits.watch().1
    }

    /// The news about doors since the last time.
    fn door_news(news: &mut broadcast::Receiver<News>) -> Vec<Door> {
        let news = std::iter::from_fn(|| news.try_recv().ok());
        let doors = news.filter_map(|news| match news {
            News::Door(door) => Some(door),
            _ => None,
        });
        doors.collect()
    }

    #[test]
    fn a_locked_room_keeps_out_those_who_are_not_in_it() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = walk_inside(&first).max(walk_to_the_doorway(&second));
        let (_, _, mut news) = visits.watch();
        first.set_lock(true, now);
        assert_eq!(door_news(&mut news), [locked(&[])]);
        // Those who come later see it too.
        assert_eq!(doors(&visits), [locked(&[])]);

        assert_eq!(second.walk(INSIDE, now), Err(DOORWAY));
        // Knocking alone is not enough.
        second.knock();
        assert_eq!(second.walk(INSIDE, now), Err(DOORWAY));
        assert!(
            !visits
                .watch()
                .0
                .iter()
                .any(|person| { person.username == "two" && person.status == Status::InMeeting })
        );

        // Inside, the lock changes nothing.
        let deeper = spot(5, 2, Facing::Down);
        assert_eq!(first.walk(deeper, now), Ok(()));
        let now = now + map::DIAGONAL_STEP_TIME;
        assert_eq!(first.walk(INSIDE, now), Ok(()));
    }

    #[test]
    fn only_those_inside_can_lock_and_unlock_a_room() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let third = enter(&visits, 3, "three");
        let now = walk_to_the_doorway(&first).max(walk_inside(&second));
        walk_inside(&third);
        let (_, _, mut news) = visits.watch();
        first.set_lock(true, now);
        assert_eq!(door_news(&mut news), []);

        second.set_lock(true, now);
        assert_eq!(door_news(&mut news), [locked(&[])]);
        first.set_lock(false, now);
        // This is nothing new.
        third.set_lock(true, now);
        assert_eq!(door_news(&mut news), []);

        // It does not have to be the one who has locked it.
        third.set_lock(false, now);
        assert_eq!(door_news(&mut news), [Door::new("Room")]);
        assert_eq!(doors(&visits), []);
        assert_eq!(first.walk(INSIDE, now), Ok(()));
    }

    #[test]
    fn anyone_inside_can_let_someone_in_once() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let (third, fourth) = (enter(&visits, 3, "three"), enter(&visits, 4, "four"));
        let now = walk_inside(&first).max(walk_inside(&second));
        let now = now.max(walk_to_the_doorway(&third));
        let now = now.max(walk_to_the_doorway(&fourth));
        first.set_lock(true, now);
        let (_, _, mut news) = visits.watch();

        // Nobody can let in someone who has not knocked.
        second.let_in("three");
        assert_eq!(door_news(&mut news), []);
        third.knock();
        fourth.knock();
        // Again is no news.
        third.knock();
        let knocks = [
            locked(&[("three", false)]),
            locked(&[("three", false), ("four", false)]),
        ];
        assert_eq!(door_news(&mut news), knocks);

        // Those outside cannot do it, for themselves or for others.
        third.let_in("three");
        fourth.let_in("three");
        assert_eq!(door_news(&mut news), []);
        assert_eq!(third.walk(INSIDE, now), Err(DOORWAY));

        second.let_in("three");
        second.let_in("three");
        let let_in = locked(&[("three", true), ("four", false)]);
        assert_eq!(door_news(&mut news), [let_in]);
        assert_eq!(fourth.walk(INSIDE, now), Err(DOORWAY));
        assert_eq!(third.walk(INSIDE, now), Ok(()));
        assert_eq!(door_news(&mut news), [locked(&[("four", false)])]);

        // Whoever leaves has to knock again.
        let now = now + map::STEP_TIME;
        assert_eq!(third.walk(DOORWAY, now), Ok(()));
        assert_eq!(third.walk(INSIDE, now), Err(DOORWAY));
    }

    #[test]
    fn a_knock_lasts_as_long_as_someone_is_in_the_doorway() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = walk_inside(&first);
        let (_, _, mut news) = visits.watch();
        first.set_lock(true, now);
        // From the entrance, and from inside
        second.knock();
        first.knock();
        assert_eq!(door_news(&mut news), [locked(&[])]);

        let now = walk_to_the_doorway(&second).max(now);
        second.knock();
        assert_eq!(door_news(&mut news), [locked(&[("two", false)])]);
        // They can look around.
        let turned = Spot {
            facing: Facing::Up,
            ..DOORWAY
        };
        assert_eq!(second.walk(turned, now), Ok(()));
        assert_eq!(door_news(&mut news), []);

        // Walking off gives up the permission too.
        first.let_in("two");
        let beside = spot(2, 1, Facing::Left);
        let now = now + map::STEP_TIME;
        assert_eq!(second.walk(beside, now), Ok(()));
        let let_in = locked(&[("two", true)]);
        assert_eq!(door_news(&mut news), [let_in, locked(&[])]);
        let now = now + map::STEP_TIME;
        assert_eq!(second.walk(DOORWAY, now), Ok(()));
        assert_eq!(second.walk(INSIDE, now), Err(DOORWAY));

        // Leaving the lounge ends a knock, and so does coming in from another device.
        second.knock();
        drop(second);
        let second = enter(&visits, 2, "two");
        walk_to_the_doorway(&second);
        second.knock();
        let _other_device = enter(&visits, 2, "two");
        second.knock();
        let knocked = || locked(&[("two", false)]);
        let expected = [knocked(), locked(&[]), knocked(), locked(&[])];
        assert_eq!(door_news(&mut news), expected);
    }

    #[test]
    fn nobody_knocks_on_an_open_door() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = walk_inside(&first).max(walk_to_the_doorway(&second));
        let (_, _, mut news) = visits.watch();
        second.knock();
        assert_eq!(door_news(&mut news), []);

        first.set_lock(true, now);
        second.knock();
        first.set_lock(false, now);
        let knocked = locked(&[("two", false)]);
        let open = Door::new("Room");
        assert_eq!(door_news(&mut news), [locked(&[]), knocked, open]);
    }

    #[test]
    fn a_full_room_keeps_everyone_else_out() {
        let visits = visits_with_room_for(2);
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let third = enter(&visits, 3, "three");
        let now = walk_inside(&first).max(walk_inside(&second));
        let now = now.max(walk_to_the_doorway(&third));
        // It is open, but there is no place left.
        assert_eq!(third.walk(INSIDE, now), Err(DOORWAY));
        // Those inside can still move.
        assert_eq!(second.walk(spot(5, 1, Facing::Right), now), Ok(()));

        first.set_lock(true, now);
        assert_eq!(third.walk(INSIDE, now), Err(DOORWAY));
        third.knock();
        first.let_in("three");
        assert_eq!(third.walk(INSIDE, now), Err(DOORWAY));

        // They get in as soon as there is a place.
        assert_eq!(first.walk(DOORWAY, now), Ok(()));
        assert_eq!(third.walk(INSIDE, now), Ok(()));
        assert_eq!(first.walk(INSIDE, now + map::STEP_TIME), Err(DOORWAY));
    }

    #[test]
    fn a_room_unlocks_when_the_last_person_leaves() {
        type Leave = for<'a> fn(&'a Visits, Visit<'a>, Instant) -> Visit<'a>;
        let ways: [(&str, Leave); 3] = [
            ("walks out", |_, visit, now| {
                visit.walk(DOORWAY, now).unwrap();
                visit
            }),
            ("leaves the lounge and comes back", |visits, visit, _| {
                drop(visit);
                enter(visits, 2, "two")
            }),
            ("enters from another device", |visits, _visit, _| {
                enter(visits, 2, "two")
            }),
        ];
        for (how, leave) in ways {
            let visits = visits();
            let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
            let waiting = enter(&visits, 3, "three");
            let now = walk_inside(&first).max(walk_inside(&second));
            let now = now.max(walk_to_the_doorway(&waiting));
            first.set_lock(true, now);
            waiting.knock();
            let (_, _, mut news) = visits.watch();

            // Someone is still inside, even if it is not the one who has locked it.
            first.walk(DOORWAY, now).unwrap();
            assert_eq!(door_news(&mut news), [], "{how}");
            assert_eq!(first.walk(INSIDE, now), Err(DOORWAY), "{how}");

            let _second = leave(&visits, second, now);
            assert_eq!(door_news(&mut news), [Door::new("Room")], "{how}");
            assert_eq!(doors(&visits), [], "{how}");
            assert_eq!(waiting.walk(INSIDE, now), Ok(()), "{how}");
        }
    }

    #[test]
    fn nobody_floods_others_with_locks() {
        let visits = visits();
        let visit = enter(&visits, 1, "one");
        let now = walk_inside(&visit);
        let (_, _, mut news) = visits.watch();
        let mut locks_at_once = |now| {
            let locks = [true, false].into_iter().cycle().take(100);
            locks.for_each(|is_locked| visit.set_lock(is_locked, now));
            door_news(&mut news).len()
        };
        assert_eq!(locks_at_once(now), 2);
        assert_eq!(locks_at_once(now + LOCK_GAP - MILLISECOND), 0);
        assert_eq!(locks_at_once(now + LOCK_GAP), 1);
    }

    /// Who a user is connected to, by slot.
    fn connected(visit: &Visit) -> Vec<(String, usize)> {
        let connected = visit.connected();
        let connected = connected.borrow();
        let people = connected
            .iter()
            .map(|other| (other.username.clone(), other.slot));
        people.collect()
    }

    fn slots(expected: &[(&str, usize)]) -> Vec<(String, usize)> {
        let expected = expected.iter().map(|&(name, slot)| (name.to_owned(), slot));
        expected.collect()
    }

    #[test]
    fn people_are_connected_while_they_are_near_each_other() {
        // The room is 3 tiles away from the entrance.
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        assert_eq!(connected(&first), slots(&[("two", 0)]));
        assert_eq!(connected(&second), slots(&[("one", 0)]));

        // The doorway is part of the lounge floor, and the tile behind it is not.
        let now = walk_to_the_doorway(&first);
        assert_eq!(connected(&first), slots(&[("two", 0)]));
        first.walk(INSIDE, now).unwrap();
        for visit in [&first, &second] {
            assert_eq!(connected(visit), []);
        }

        // Inside, it does not matter how far apart they are, or whether they want to be
        // disturbed.
        let now = walk_inside(&second);
        for (x, y) in [(5, 2), (5, 3), (5, 4)] {
            let step = spot(x, y, Facing::Down);
            second
                .walk(step, now + y as u32 * map::DIAGONAL_STEP_TIME)
                .unwrap();
        }
        visits.set_do_not_disturb(1, true);
        assert_eq!(connected(&first), slots(&[("two", 1)]));
        assert_eq!(connected(&second), slots(&[("one", 1)]));
    }

    #[test]
    fn do_not_disturb_ends_connections_until_it_is_off() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        visits.set_do_not_disturb(2, true);
        assert_eq!((connected(&first), connected(&second)), (vec![], vec![]));
        visits.set_do_not_disturb(2, false);
        assert_eq!(connected(&first), slots(&[("two", 1)]));

        // Someone who is away still hears others, and is heard.
        second.set_away(true);
        assert_eq!(connected(&first), slots(&[("two", 1)]));
    }

    #[test]
    fn a_block_keeps_two_people_apart_whoever_enters_first() {
        for [first_blocks, second_blocks] in [[&[2][..], &[]], [&[], &[1]]] {
            let visits = visits();
            let first = enter_with(&visits, 1, "one", first_blocks);
            let second = enter_with(&visits, 2, "two", second_blocks);
            let third = enter(&visits, 3, "three");
            assert_eq!(connected(&first), slots(&[("three", 0)]));
            assert_eq!(connected(&second), slots(&[("three", 0)]));
            assert_eq!(connected(&third), slots(&[("one", 0), ("two", 1)]));
        }
    }

    #[test]
    fn a_block_ends_a_connection_at_once_and_only_until_both_have_undone_it() {
        // Everywhere on the map, also where distance does not matter
        for is_in_meeting_room in [false, true] {
            let visits = visits();
            let everyone = [(1, "one"), (2, "two"), (3, "three")];
            let everyone = everyone.map(|(user_id, name)| enter(&visits, user_id, name));
            if is_in_meeting_room {
                for visit in &everyone {
                    walk_inside(visit);
                }
            }
            let [first, second, third] = &everyone;
            let names = |visit: &Visit| {
                let mut names: Vec<_> =
                    connected(visit).into_iter().map(|(name, _)| name).collect();
                names.sort();
                names
            };
            for (blocker, blocked, is_blocked, are_apart) in [
                (1, 2, true, true),
                // Again, which changes nothing
                (1, 2, true, true),
                (2, 1, true, true),
                (1, 2, false, true),
                (2, 1, false, false),
                (2, 1, true, true),
                (2, 1, false, false),
            ] {
                visits.set_block(blocker, blocked, is_blocked);
                let [on_first, on_second] = match are_apart {
                    true => [vec!["three"], vec!["three"]],
                    false => [vec!["three", "two"], vec!["one", "three"]],
                };
                assert_eq!(names(first), on_first);
                assert_eq!(names(second), on_second);
                assert_eq!(names(third), ["one", "two"]);
            }
        }
    }

    #[test]
    fn people_in_line_enter_with_their_latest_blocks() {
        let visits = visits_for(2);
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let waiting = enter(&visits, 3, "three");
        visits.set_block(3, 1, true);
        // They are not here at all.
        visits.set_block(4, 1, true);
        drop(second);
        assert_eq!(connected(&waiting), []);
        assert_eq!(connected(&first), []);
        assert!(waiting.has_blocked(1) && !waiting.has_blocked(2));
        assert!(!first.has_blocked(3));
        visits.set_block(3, 1, false);
        assert_eq!(connected(&waiting), slots(&[("one", 0)]));
    }

    #[test]
    fn nobody_is_told_again_who_they_are_connected_to() {
        let visits = visits();
        let first = enter(&visits, 1, "one");
        let mut changes = first.connected();
        assert!(!changes.has_changed().unwrap());
        let second = enter(&visits, 2, "two");
        assert!(changes.has_changed().unwrap());
        changes.mark_unchanged();

        let now = Instant::now();
        second.walk(spot(2, 1, Facing::Right), now).unwrap();
        second.walk(spot(2, 1, Facing::Up), now).unwrap();
        // Nothing is different for others if someone continues on another device.
        let other_device = enter(&visits, 2, "two");
        assert_eq!(connected(&other_device), slots(&[("one", 0)]));
        assert!(!changes.has_changed().unwrap());
        drop(second);
        assert!(!changes.has_changed().unwrap());

        drop(other_device);
        assert!(changes.has_changed().unwrap());
        assert_eq!(connected(&first), []);
    }

    /// Whose camera is on among those who a user is connected to.
    fn cameras(visit: &Visit) -> Vec<String> {
        let connected = visit.connected();
        let connected = connected.borrow();
        let cameras = connected.iter().filter(|other| other.has_camera);
        cameras.map(|other| other.username.clone()).collect()
    }

    #[test]
    fn only_connected_people_learn_that_a_camera_is_on() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let far = enter(&visits, 3, "three");
        walk_inside(&far);
        let everyone = [&first, &second, &far];
        assert_eq!(everyone.map(cameras), [[""; 0]; 3]);
        let (_, _, mut news) = visits.watch();
        let mut changes = far.connected();
        changes.mark_unchanged();

        let now = Instant::now();
        first.set_camera(true, now);
        assert_eq!(everyone.map(cameras), [vec![], vec!["one"], vec![]]);
        assert_eq!(connected(&second), slots(&[("one", 0)]));
        // Nobody else hears about it in any way.
        assert!(news.try_recv().is_err());
        assert!(!changes.has_changed().unwrap());

        // Those who come later see it too.
        let late = enter(&visits, 4, "four");
        assert_eq!(cameras(&late), ["one"]);
        first.set_camera(false, now);
        assert_eq!([&second, &late].map(cameras), [[""; 0]; 2]);

        // It stays on for those who are connected later.
        first.set_camera(true, now);
        visits.set_do_not_disturb(1, true);
        assert_eq!([&second, &late].map(cameras), [[""; 0]; 2]);
        visits.set_do_not_disturb(1, false);
        assert_eq!([&second, &late].map(cameras), [["one"]; 2]);
    }

    #[test]
    fn the_camera_is_off_on_every_arrival() {
        let visits = visits_for(2);
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = Instant::now();
        first.set_camera(true, now);
        assert_eq!(cameras(&second), ["one"]);

        // The two are still connected, and only the device is another one.
        let other_device = enter(&visits, 1, "one");
        assert_eq!(connected(&second), slots(&[("one", 0)]));
        assert_eq!(cameras(&second), [""; 0]);
        // The first device has nothing to say any more, and neither has someone in line.
        first.set_camera(true, now);
        let waiting = enter(&visits, 3, "three");
        waiting.set_camera(true, now);
        drop(other_device);
        assert_eq!(connected(&second), slots(&[("three", 0)]));
        assert_eq!(cameras(&second), [""; 0]);
    }

    #[test]
    fn nobody_floods_others_with_a_camera_but_it_can_always_be_turned_off() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let mut changes = second.connected();
        changes.mark_unchanged();
        let mut switches_at_once = |now| {
            let mut count = 0;
            for is_on in [true, false].into_iter().cycle().take(100) {
                first.set_camera(is_on, now);
                count += usize::from(changes.has_changed().unwrap());
                changes.mark_unchanged();
            }
            assert_eq!(cameras(&second), [""; 0]);
            count
        };
        let now = Instant::now();
        // On and off, twice
        assert_eq!(switches_at_once(now), 4);
        assert_eq!(switches_at_once(now + CAMERA_GAP - MILLISECOND), 0);
        assert_eq!(switches_at_once(now + CAMERA_GAP), 2);
    }

    /// Who shares something among those who a user is connected to.
    fn sharers(visit: &Visit) -> Vec<String> {
        let connected = visit.connected();
        let connected = connected.borrow();
        let sharers = connected.iter().filter(|other| other.has_share);
        sharers.map(|other| other.username.clone()).collect()
    }

    #[test]
    fn only_connected_people_learn_of_a_share() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let far = enter(&visits, 3, "three");
        walk_inside(&far);
        let everyone = [&first, &second, &far];
        let (_, _, mut news) = visits.watch();
        let mut changes = far.connected();
        changes.mark_unchanged();

        let now = Instant::now();
        first.set_share(true, false, now);
        assert_eq!(everyone.map(sharers), [vec![], vec!["one"], vec![]]);
        assert_eq!(everyone.map(cameras), [[""; 0]; 3]);
        // Nobody else hears about it in any way.
        assert!(news.try_recv().is_err());
        assert!(!changes.has_changed().unwrap());

        // It goes on for those who are connected later, and while the user is away.
        visits.set_do_not_disturb(1, true);
        assert_eq!(sharers(&second), [""; 0]);
        visits.set_do_not_disturb(1, false);
        first.set_away(true);
        assert_eq!(sharers(&second), ["one"]);
        first.set_share(false, false, now);
        assert_eq!(sharers(&second), [""; 0]);
    }

    #[test]
    fn nobody_shares_anything_on_arrival() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = Instant::now();
        first.set_share(true, false, now);
        assert_eq!(sharers(&second), ["one"]);
        let _other_device = enter(&visits, 1, "one");
        assert_eq!(sharers(&second), [""; 0]);
        // The first device has nothing to say any more.
        first.set_share(true, false, now);
        assert_eq!(sharers(&second), [""; 0]);
    }

    #[test]
    fn nobody_floods_others_with_a_share_but_it_can_always_be_ended() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let mut changes = second.connected();
        changes.mark_unchanged();
        let now = Instant::now();
        let mut count = 0;
        for is_on in [true, false].into_iter().cycle().take(100) {
            first.set_share(is_on, false, now);
            count += usize::from(changes.has_changed().unwrap());
            changes.mark_unchanged();
        }
        // On and off, twice
        assert_eq!(count, 4);
        assert_eq!(sharers(&second), [""; 0]);
        first.set_share(true, false, now + SHARE_GAP);
        assert_eq!(sharers(&second), ["one"]);
    }

    /// What an app sends to draw a whole line from one point.
    fn line(number: u64) -> Action {
        let line = json!({
            "action": "draw", "line": number, "points": [[1, 2]], "is_finished": true,
        });
        serde_json::from_value(line).unwrap()
    }

    fn point(x: u16) -> Action {
        serde_json::from_value(json!({ "action": "point", "at": [x, 0] })).unwrap()
    }

    /// What a visit has heard about shares since the last time: whose share it is, what kind of
    /// change, and the names of those who are on it if that is new.
    fn marked(marks: &mut broadcast::Receiver<Marked>) -> Vec<String> {
        let marks = std::iter::from_fn(|| marks.try_recv().ok());
        let marks = marks.map(|Marked { sharer, change }| {
            let change = serde_json::to_value(&*change).unwrap();
            let mut words = vec![sharer, change["change"].as_str().unwrap().to_owned()];
            let people = change["people"].as_array().into_iter().flatten();
            words.extend(people.map(|person| person["username"].as_str().unwrap().to_owned()));
            words.join(" ")
        });
        marks.collect()
    }

    #[test]
    fn marks_only_reach_those_on_the_share() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let far = enter(&visits, 3, "three");
        walk_inside(&far);
        let [mut on_first, mut on_second, mut on_far] = [&first, &second, &far].map(Visit::marks);
        let (_, _, mut news) = visits.watch();
        let now = Instant::now();
        // There is no share yet.
        second.mark("one", line(1), now);
        first.set_share(true, false, now);
        for marks in [&mut on_first, &mut on_second] {
            assert_eq!(marked(marks), ["one all one two"]);
        }

        second.mark("one", point(1), now);
        first.mark("one", line(1), now);
        assert_eq!(marked(&mut on_first), ["one pointed"]);
        assert_eq!(marked(&mut on_second), ["one drawn"]);
        // Someone who is not connected can only guess the name.
        far.mark("one", line(1), now);
        second.mark("two", line(2), now);
        second.mark("nobody", line(2), now);
        for marks in [&mut on_first, &mut on_second, &mut on_far] {
            assert_eq!(marked(marks), [""; 0]);
        }
        assert!(news.try_recv().is_err());

        // Another share has marks of its own.
        second.set_share(true, false, now);
        first.mark("two", line(2), now);
        assert_eq!(marked(&mut on_second), ["two all two one", "two drawn"]);
        assert_eq!(marked(&mut on_first), ["two all two one"]);
    }

    #[test]
    fn viewers_see_each_other_even_if_they_are_not_connected() {
        let visits = visits();
        let (sharer, below) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let above = enter(&visits, 3, "three");
        let blocker = enter_with(&visits, 4, "four", &[3]);
        // The sharer stops halfway between the entrance and the one who walks on.
        let start = Instant::now();
        for (visit, last) in [(&sharer, 2), (&below, 4)] {
            for (y, step) in (1..=last).zip(0..) {
                let now = start + step * map::STEP_TIME;
                visit.walk(spot(2, y, Facing::Down), now).unwrap();
            }
        }
        let now = start + 4 * map::STEP_TIME;
        assert_eq!(connected(&sharer).len(), 3);
        let names = |visit: &Visit| {
            let mut names: Vec<_> = connected(visit).into_iter().map(|(name, _)| name).collect();
            names.sort();
            names
        };
        for visit in [&below, &above, &blocker] {
            assert_eq!(names(visit), ["one"]);
        }

        let everyone = [&sharer, &below, &above, &blocker];
        let mut marks = everyone.map(Visit::marks);
        sharer.set_share(true, false, now);
        for marks in &mut marks {
            assert_eq!(marked(marks).len(), 1);
        }
        above.mark("one", line(1), now);
        // A block still keeps two people apart (MOD-1).
        let drawn = ["one drawn"];
        let expected = [&drawn[..], &drawn, &[], &[]];
        assert_eq!(marks.each_mut().map(marked), expected);
    }

    #[test]
    fn a_block_hides_the_marks_of_two_viewers_from_each_other() {
        let visits = visits();
        let (sharer, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let third = enter(&visits, 3, "three");
        let everyone = [&sharer, &second, &third];
        let mut marks = everyone.map(Visit::marks);
        let now = Instant::now();
        sharer.set_share(true, false, now);
        second.mark("one", line(1), now);
        marks.iter_mut().for_each(|marks| drop(marked(marks)));

        // Both stay connected to the sharer, who has nothing to hear about.
        visits.set_block(3, 2, true);
        assert_eq!(connected(&sharer).len(), 2);
        let [on_sharer, on_second, on_third] = marks.each_mut().map(marked);
        assert!(on_sharer.is_empty());
        for news in [on_second, on_third] {
            assert!(
                news.len() == 1 && news[0].starts_with("one all"),
                "{news:?}"
            );
        }
        second.mark("one", point(1), now);
        third.mark("one", point(2), now);
        let [on_sharer, on_second, on_third] = marks.each_mut().map(marked);
        assert_eq!(on_sharer.len(), 2);
        assert!(on_second.is_empty() && on_third.is_empty());

        visits.set_block(3, 2, false);
        marks.iter_mut().for_each(|marks| drop(marked(marks)));
        second.mark("one", point(3), now);
        assert_eq!(marked(&mut marks[2]), ["one pointed"]);
    }

    #[test]
    fn marks_follow_who_is_on_the_share() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let mut on_first = first.marks();
        let now = Instant::now();
        first.set_share(true, false, now);
        second.mark("one", line(1), now);
        assert_eq!(marked(&mut on_first), ["one all one two", "one drawn"]);

        // Those who come get everything, and nobody else gets it again.
        let third = enter(&visits, 3, "three");
        assert_eq!(marked(&mut on_first), ["one people one two three"]);
        let mut on_third = third.marks();
        assert_eq!(marked(&mut on_third), ["one all one two three"]);

        // Whoever goes on with another device is still on the share, but does not point at
        // anything there.
        let mut on_old = second.marks();
        let other_device = enter(&visits, 2, "two");
        assert_eq!(marked(&mut on_first), ["one pointed"]);
        assert_eq!(marked(&mut on_old), ["one all one two three"]);
        second.mark("one", point(3), now);
        drop(second);
        let mut on_second = other_device.marks();
        assert_eq!(marked(&mut on_second), ["one all one two three"]);

        // Whoever walks away hears nothing any more, and cannot do anything (SEC-3).
        let later = walk_inside(&other_device);
        assert_eq!(marked(&mut on_first), ["one people one three"]);
        other_device.mark("one", line(2), later);
        third.mark("one", point(4), later);
        assert_eq!(marked(&mut on_second), [""; 0]);
        assert_eq!(marked(&mut on_first), ["one pointed"]);
        drop(third);
        assert_eq!(marked(&mut on_first), ["one people one"]);
    }

    #[test]
    fn all_marks_are_gone_when_the_share_ends() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = Instant::now();
        let has_marks = |visit: &Visit| {
            let mut marks = visit.marks();
            let marked = std::iter::from_fn(|| marks.try_recv().ok()).next()?;
            let Change::All { lines, cursors, .. } = &*marked.change else {
                panic!("not everything: {marked:?}");
            };
            assert_eq!(lines.is_empty(), cursors.is_empty());
            Some(!lines.is_empty())
        };
        first.set_share(true, false, now);
        second.mark("one", line(1), now);
        assert_eq!(has_marks(&first), Some(true));

        // Nobody can draw on it any more, and the next share is empty.
        first.set_share(false, false, now);
        second.mark("one", line(2), now);
        assert_eq!([&first, &second].map(has_marks), [None; 2]);
        first.set_share(true, false, now);
        assert_eq!([&first, &second].map(has_marks), [Some(false); 2]);

        // It also ends with the visit.
        second.mark("one", line(3), now);
        let other_device = enter(&visits, 1, "one");
        assert_eq!([&other_device, &second].map(has_marks), [None; 2]);
    }

    #[test]
    fn nobody_floods_a_share_but_a_line_can_always_be_finished() {
        let visits = visits();
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let now = Instant::now();
        first.set_share(true, false, now);
        let mut on_first = first.marks();
        marked(&mut on_first);
        let draw = |line: u64, is_finished: bool| {
            let line = json!({
                "action": "draw", "line": line, "points": [[1, 2]], "is_finished": is_finished,
            });
            serde_json::from_value::<Action>(line).unwrap()
        };
        second.mark("one", draw(1, false), now);
        for x in 0..200 {
            second.mark("one", point(x), now);
        }
        let most = MAX_MARKS_PER_SECOND as usize;
        assert_eq!(marked(&mut on_first).len(), most);
        second.mark("one", draw(1, false), now);
        assert_eq!(marked(&mut on_first), [""; 0]);
        second.mark("one", draw(1, true), now);
        assert_eq!(marked(&mut on_first), ["one drawn"]);
        // This does not get anyone around the limit.
        for line in 2..100 {
            second.mark("one", draw(line, true), now);
        }
        assert_eq!(marked(&mut on_first), [""; 0]);

        // What the sharer switches off is off, even right after they have pointed too often.
        let allow = |request: u32, drawing: bool| {
            let allow = json!({
                "action": "allow", "request": request,
                "cursors": true, "drawing": drawing, "keeps_lines": false,
            });
            serde_json::from_value::<Action>(allow).unwrap()
        };
        let mut on_second = second.marks();
        marked(&mut on_second);
        for x in 0..200 {
            first.mark("one", point(x), now);
        }
        marked(&mut on_second);
        for request in 1..=MAX_SWITCHES_PER_SECOND {
            first.mark("one", allow(request, request % 2 == 0), now);
        }
        let most = MAX_SWITCHES_PER_SECOND as usize;
        for marks in [&mut on_first, &mut on_second] {
            assert_eq!(marked(marks), vec!["one allowed"; most]);
        }
        // After too many, only the sharer hears that it is still off.
        first.mark("one", allow(6, true), now);
        assert_eq!(marked(&mut on_second), [""; 0]);
        let change = on_first.try_recv().unwrap().change;
        let expected = json!({
            "change": "allowed", "request": 6,
            "cursors": true, "drawing": false, "keeps_lines": false,
        });
        assert_eq!(serde_json::to_value(&*change).unwrap(), expected);

        second.mark("one", point(1), now + Duration::from_secs(1));
        assert_eq!(marked(&mut on_first), ["one pointed"]);
    }

    #[test]
    fn people_in_line_are_not_connected_until_they_enter() {
        let visits = visits_for(2);
        let (first, second) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let waiting = enter(&visits, 3, "three");
        assert_eq!(connected(&waiting), []);
        drop(second);
        assert_eq!(connected(&waiting), slots(&[("one", 0)]));
        assert_eq!(connected(&first), slots(&[("three", 0)]));
    }

    /// What a visit was handed since the last time, as the author and the text.
    fn handed(messages: &mut broadcast::Receiver<Handed>) -> Vec<(String, String)> {
        let messages = std::iter::from_fn(|| messages.try_recv().ok());
        let messages = messages.map(|handed| match handed {
            Handed::Message(Delivery::Nearby(said)) => {
                assert_eq!(said.id, None);
                (said.username, said.text)
            }
            other => panic!("not a nearby message: {other:?}"),
        });
        messages.collect()
    }

    fn texts(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        let expected = expected.iter();
        let expected = expected.map(|&(name, text)| (name.to_owned(), text.to_owned()));
        expected.collect()
    }

    #[test]
    fn only_connected_people_get_nearby_messages() {
        let visits = visits();
        let first = enter(&visits, 1, "one");
        let mut on_first = first.messages();
        assert_eq!(visits.say_nearby(1, "alone".to_owned()), Some(0));
        assert!(handed(&mut on_first).is_empty());

        let second = enter(&visits, 2, "two");
        let blocker = enter_with(&visits, 3, "three", &[1]);
        let [mut on_second, mut on_blocker] = [&second, &blocker].map(Visit::messages);
        let (_, _, mut news) = visits.watch();
        assert_eq!(visits.say_nearby(1, "hello".to_owned()), Some(1));
        let hello = texts(&[("one", "hello")]);
        assert_eq!(handed(&mut on_first), hello);
        assert_eq!(handed(&mut on_second), hello);
        assert!(handed(&mut on_blocker).is_empty());
        // Everyone gets the news, so it must never be in there.
        assert!(news.try_recv().is_err());

        // The wall is between them now.
        let now = walk_to_the_doorway(&second);
        second.walk(INSIDE, now).unwrap();
        assert_eq!(visits.say_nearby(1, "still there?".to_owned()), Some(0));
        assert_eq!(visits.say_nearby(3, "no".to_owned()), Some(0));
        for messages in [&mut on_first, &mut on_second, &mut on_blocker] {
            assert!(handed(messages).is_empty());
        }
    }

    #[test]
    fn messages_only_reach_the_latest_device_in_the_lounge() {
        let visits = visits_for(2);
        let (_first, old) = (enter(&visits, 1, "one"), enter(&visits, 2, "two"));
        let new = enter(&visits, 2, "two");
        let waiting = enter(&visits, 3, "three");
        let [mut on_old, mut on_new, mut on_waiting] = [&old, &new, &waiting].map(Visit::messages);

        assert_eq!(visits.say_nearby(1, "hello".to_owned()), Some(1));
        assert_eq!(handed(&mut on_new), texts(&[("one", "hello")]));
        assert!(handed(&mut on_old).is_empty());

        // Those in line can neither write nor read.
        assert!(!visits.has(3));
        assert_eq!(visits.say_nearby(3, "hello".to_owned()), None);
        let said = Said {
            id: Some(1),
            username: "one".to_owned(),
            text: "hello".to_owned(),
            sent_at: Timestamp::now(),
        };
        visits.tell(3, "one".to_owned(), said);
        visits.take_back_from(3, 1);
        assert!(handed(&mut on_waiting).is_empty());
        visits.take_back_from(2, 1);
        assert_eq!(on_new.try_recv(), Ok(Handed::Deleted { id: 1 }));
        assert!(handed(&mut on_old).is_empty());
        drop(old);
        drop(new);
        assert!(visits.has(3));
        assert_eq!(visits.say_nearby(3, "at last".to_owned()), Some(1));
        assert_eq!(handed(&mut on_waiting), texts(&[("three", "at last")]));
    }

    /// Everything that the relay was told since the last time, in short.
    fn told(commands: &mut mpsc::UnboundedReceiver<Command>) -> Vec<String> {
        let commands = std::iter::from_fn(|| commands.try_recv().ok());
        let mut told: Vec<_> = commands
            .map(|command| match command {
                Command::Open { user_id, offer, .. } => format!("{user_id} opens {offer}"),
                Command::Hear { user_id, voices } => format!("{user_id} hears {voices:?}"),
                Command::Enlarge { user_id, sharer } => format!("{user_id} enlarges {sharer}"),
                Command::Mute { user_id, until } => match until {
                    Some(_) => format!("{user_id} is muted"),
                    None => format!("{user_id} is not muted"),
                },
                Command::Leave { user_id } => format!("{user_id} leaves"),
            })
            .collect();
        // Those for different people can come in any order.
        told.sort();
        told
    }

    /// A lounge for two people, and what its relay is told.
    fn small_lounge() -> (Visits, mpsc::UnboundedReceiver<Command>) {
        let (relay, commands) = mpsc::unbounded_channel();
        let visits = Visits {
            relay,
            ..visits_for(2)
        };
        (visits, commands)
    }

    #[test]
    fn the_relay_learns_who_is_muted_again_with_each_visit() {
        let (visits, mut commands) = small_lounge();
        let in_an_hour = Timestamp::now() + Duration::from_secs(3600);
        let muted = |username| Newcomer {
            muted_until: Some(in_an_hour),
            ..newcomer(username)
        };
        let first = visits.enter(1, muted("one"));
        assert_eq!(told(&mut commands), ["1 is muted"]);
        // It forgets everything about the last visit.
        let again = visits.enter(1, muted("one"));
        assert_eq!(told(&mut commands), ["1 is muted", "1 leaves"]);
        assert_eq!(first.ended().now_or_never(), Some(Ending::EnteredElsewhere));

        let mut until = again.muted_until();
        assert_eq!(*until.borrow_and_update(), Some(in_an_hour));
        visits.set_mute(1, None);
        assert_eq!(told(&mut commands), ["1 is not muted"]);
        assert!(until.has_changed().unwrap());
        assert_eq!(*until.borrow_and_update(), None);

        // Someone in line enters with it, and nobody has to know about those who are not here.
        let _second = enter(&visits, 2, "two");
        let waiting = enter(&visits, 3, "three");
        told(&mut commands);
        visits.set_mute(3, Some(in_an_hour));
        visits.set_mute(4, Some(in_an_hour));
        assert_eq!(told(&mut commands), [""; 0]);
        drop(again);
        let told = told(&mut commands);
        assert!(told.contains(&"3 is muted".to_owned()), "{told:?}");
        assert_eq!(*waiting.muted_until().borrow(), Some(in_an_hour));
    }

    #[test]
    fn removing_someone_ends_their_visit_and_no_later_one() {
        let (visits, mut commands) = small_lounge();
        let _first = enter(&visits, 1, "one");
        let second = enter(&visits, 2, "two");
        let waiting = enter(&visits, 3, "three");
        let last = enter(&visits, 4, "four");
        assert_eq!(visits.find(2), Some(Whereabouts::InLounge));
        assert_eq!(visits.find(4), Some(Whereabouts::InLine));
        let ban = Ending::Banned(Ban { until: None });
        assert!(visits.remove(4, ban));
        assert_eq!(visits.find(4), None);
        assert_eq!(last.ended().now_or_never(), Some(ban));
        assert!(waiting.ended().now_or_never().is_none());

        // The next one in line does not wait for the app of the one who is gone.
        let (_, _, mut news) = visits.watch();
        told(&mut commands);
        assert!(visits.remove(2, Ending::Removed));
        assert!(!visits.remove(2, Ending::Removed));
        assert_eq!(second.ended().now_or_never(), Some(Ending::Removed));
        let username = "two".to_owned();
        assert_eq!(news.try_recv(), Ok(News::Left { username }));
        assert!(told(&mut commands).contains(&"2 leaves".to_owned()));
        assert_eq!(visits.find(3), Some(Whereabouts::InLounge));

        // They come back before the last visit is cleaned up, which must not end this one.
        let _again = enter(&visits, 2, "two");
        drop(second);
        assert_eq!(visits.find(2), Some(Whereabouts::InLine));
        drop(waiting);
        assert_eq!(visits.find(2), Some(Whereabouts::InLounge));
    }

    #[test]
    fn only_the_pet_that_is_meant_loses_its_name() {
        let (visits, _commands) = small_lounge();
        let with_pet = |username| {
            let mut newcomer = newcomer(username);
            newcomer.appearance.pet = Some(NamedPet {
                kind: PetKind::Cat,
                name: Some("Miso".to_owned()),
            });
            newcomer
        };
        let _first = visits.enter(1, with_pet("one"));
        let second = visits.enter(2, with_pet("two"));
        let _waiting = visits.enter(3, with_pet("three"));
        let (_, _, mut news) = visits.watch();
        visits.clear_pet_name(1, PetKind::Dog);
        assert!(news.try_recv().is_err());
        let name = |news| match news {
            Ok(News::Person(person)) => person.appearance.pet.unwrap().name,
            other => panic!("unexpected news: {other:?}"),
        };
        visits.clear_pet_name(1, PetKind::Cat);
        assert_eq!(name(news.try_recv()), None);
        // Someone in line enters without it.
        visits.clear_pet_name(3, PetKind::Cat);
        assert!(news.try_recv().is_err());
        drop(second);
        assert!(matches!(news.try_recv(), Ok(News::Left { .. })));
        assert_eq!(name(news.try_recv()), None);
    }

    #[test]
    fn the_relay_learns_whose_voice_to_pass_on() {
        let (relay, mut commands) = mpsc::unbounded_channel();
        let rules = Rules {
            range_tiles: 3.0,
            max_people: 3,
        };
        let map = map::tests::small();
        let visits = Visits::new(map, 100, rules, FIGHTING, TRAINING, FADE, relay);
        assert_eq!(visits.slots(), 2);
        let first = enter(&visits, 1, "one");
        assert_eq!(told(&mut commands), [""; 0]);
        let second = enter(&visits, 2, "two");
        let both = ["1 hears [Some(2), None]", "2 hears [Some(1), None]"];
        assert_eq!(told(&mut commands), both);

        // Only the latest device can use the voice of the user.
        let (events, _events) = mpsc::unbounded_channel();
        let now = Instant::now();
        let third = enter(&visits, 2, "two");
        assert_eq!(told(&mut commands), ["2 hears [Some(1), None]", "2 leaves"]);
        second.open_voice("old".to_owned(), events.clone(), now);
        assert_eq!(told(&mut commands), [""; 0]);
        for offer in ["a", "b", "c"] {
            third.open_voice(offer.to_owned(), events.clone(), now);
        }
        assert_eq!(told(&mut commands), ["2 opens a"]);
        third.open_voice("d".to_owned(), events, now + VOICE_GAP);
        assert_eq!(told(&mut commands), ["2 opens d"]);

        // Only the share of someone who is connected can be the large one.
        third.enlarge("one");
        assert_eq!(told(&mut commands), ["2 enlarges 1"]);
        for (visit, username) in [(&second, "one"), (&third, "nobody")] {
            visit.enlarge(username);
        }
        assert_eq!(told(&mut commands), [""; 0]);
        // Or their own, and then all others are small.
        third.enlarge("two");
        assert_eq!(told(&mut commands), ["2 enlarges 2"]);
        visits.set_do_not_disturb(1, true);
        let nobody = ["1 hears [None, None]", "2 hears [None, None]"];
        assert_eq!(told(&mut commands), nobody);
        third.enlarge("one");
        assert_eq!(told(&mut commands), [""; 0]);
        visits.set_do_not_disturb(1, false);
        let both = ["1 hears [None, Some(2)]", "2 hears [None, Some(1)]"];
        assert_eq!(told(&mut commands), both);

        drop(second);
        assert_eq!(told(&mut commands), [""; 0]);
        drop(third);
        assert_eq!(told(&mut commands), ["1 hears [None, None]", "2 leaves"]);
        drop(first);
        assert_eq!(told(&mut commands), ["1 leaves"]);
    }
}
