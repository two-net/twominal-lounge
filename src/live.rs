//! The live connection between the service and one app: a WebSocket that stays
//! open for as long as the user is in the lounge, or in line for it. Only signed-in
//! devices get one, and only one device of each account at a time.
//!
//! The messages are JSON. The web app has the same types in
//! `web/src/live.svelte.ts`, so change both together.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::SinkExt;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::sync::{OwnedRwLockWriteGuard, RwLock, broadcast, watch};
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at, sleep_until, timeout};

use crate::accounts::{Accounts, Arrival, Choice, Refusal, Token, TokenHash};
use crate::chat::{Delivery, Handed};
use crate::combat::{Condition, Fighting};
use crate::config::Config;
use crate::connections::Rules;
use crate::database::reason;
use crate::doors::Door;
use crate::level::Progress;
use crate::map::Map;
use crate::marks::{Action, Change};
use crate::models::{Ban, Keys, NamedPet, ReducedMotion, Theme, Volumes};
use crate::relay::{self, Command};
use crate::sign_in;
use crate::training::{DummyState, Training};
use crate::visits::{Connection, Emote, Ending, Hit, Marked, Newcomer, News, Person, Spot, Visits};

/// Proxies often close a connection that is quiet for 60 seconds.
const PING_INTERVAL: Duration = Duration::from_secs(25);

/// How often a connected device is noted as used, so that its sign-in does not
/// expire while the app is open.
const RENEW_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// How long an app has to confirm that it got the last message.
const GOODBYE_TIMEOUT: Duration = Duration::from_secs(5);

/// Far above what an app has to say, and too little to use up the memory. The longest message is
/// the offer of a connection for voice, video and shares. Browsers need about 6,000 bytes for
/// what the app itself sends there.
const MAX_MESSAGE_BYTES: usize = 8 * 1024;

/// The offer also has three parts for each slot. Browsers need up to about 4,000 bytes for them.
const MAX_SLOT_BYTES: usize = 6 * 1024;

/// How long news can wait for more, so that they travel together. Sending each
/// step of 200 people to 200 people by itself would keep the server busy. This is
/// part of the 150 ms until others see a movement (PRF-1).
const NEWS_DELAY: Duration = Duration::from_millis(20);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AppMessage {
    /// The user begins a step to the tile next to them, or turns. A step onto a seat
    /// sits them down.
    Move {
        #[serde(flatten)]
        to: Spot,
        /// How many times the app has been told [`ServiceMessage::PutBack`].
        put_backs: u32,
    },
    Emote {
        emote: Emote,
    },
    /// The user attacks whoever is in front of them, or a dummy (PVP-4).
    Attack,
    /// The user plays with a pet, which can be their own (PET-5).
    PlayWithPet {
        /// Whose pet it is.
        username: String,
    },
    /// Locks or unlocks the meeting room that the user is in (MAP-9).
    Lock {
        is_locked: bool,
    },
    /// Knocks on the door of the locked meeting room whose doorway the user is in.
    Knock,
    /// Lets in someone who has knocked on the door of the meeting room that the user is
    /// in.
    LetIn {
        username: String,
    },
    /// The user has just pressed a key or moved the pointer, so they are not away
    /// (STA-1). The other messages do not show that, because an avatar can follow
    /// someone by itself.
    Active,
    /// The app wants a connection for voice and video, or a new one because the last one
    /// has failed. The offer is what WebRTC calls by this name. It has a line for the
    /// microphone, and one for each slot to receive the voice there. The same follows for the
    /// camera, and then for shares, with a line for the sharp share and one for the small one.
    OpenVoice {
        offer: String,
    },
    /// The user has turned the camera on or off.
    Camera {
        is_on: bool,
    },
    /// The user has begun to share a screen or a window, or has stopped (SHR-1).
    Share {
        is_on: bool,
        /// Whether the shared picture has the pointer of the user on it already. The desktop app
        /// says so, because its cursor would only be a second one there.
        #[serde(default)]
        has_pointer: bool,
    },
    /// The user sees this share large from now on (SHR-2).
    Enlarge {
        username: String,
    },
    /// The user points at something on a share, draws there, or changes what is on it (CUR-1,
    /// CUR-3). It can be their own share too.
    Mark {
        /// Whose share it is.
        sharer: String,
        #[serde(flatten)]
        action: Action,
    },
}

/// What an app asks for to turn Do not disturb or push to talk on or off.
#[derive(Deserialize)]
pub struct Switch {
    is_on: bool,
}

/// What an app asks for to block someone, or to undo that.
#[derive(Deserialize)]
pub struct BlockChoice {
    username: String,
    is_blocked: bool,
}

/// What an app asks for to change the theme.
#[derive(Deserialize)]
pub struct ThemeChoice {
    theme: Theme,
}

/// What an app asks for to change how much moves.
#[derive(Deserialize)]
pub struct MotionChoice {
    reduced_motion: ReducedMotion,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServiceMessage<'a> {
    /// The lounge is full, and the user is in line (MAP-10). Comes again whenever
    /// their place changes, until [`ServiceMessage::Welcome`] lets them in.
    InLine {
        /// 1 is next.
        place: usize,
    },
    /// The first message to a device that is in the lounge. Comes again if the
    /// device has missed something, and then replaces everything before it.
    Welcome {
        username: &'a str,
        /// Whether to show what only admins can do. The service checks it again each time, see
        /// [`crate::admins`].
        is_admin: bool,
        settings: AppSettings,
        /// As it was when the device connected. Only its app can have changed it since then,
        /// and knows about it.
        push_to_talk: bool,
        /// As they were when the device connected too.
        keys: &'a Keys,
        /// And this.
        theme: Theme,
        /// And this.
        reduced_motion: ReducedMotion,
        /// And these.
        volumes: Volumes,
        /// The level and the EXP of the user.
        progress: Progress,
        /// All pets that the user has ever had out, with their names. These are as they were when
        /// the device connected too.
        pets: &'a [NamedPet],
        /// Everyone who the user has blocked, also those who are not here. These are as they were
        /// when the device connected too. Nobody else is told (MOD-1).
        blocked: Vec<&'a str>,
        /// See [`ServiceMessage::Muted`].
        muted_until: Option<Timestamp>,
        /// Everyone in the lounge, with the user of this device.
        people: Vec<Person>,
        /// The meeting rooms that are locked. All others are open.
        doors: Vec<Door>,
        /// The dummies that are hurt or beaten. All others have full health.
        dummies: Vec<DummyState>,
    },
    /// Someone has entered, or appears in a new way. This can be the user of this
    /// device too.
    Person(Person),
    /// Someone begins a step to this spot, or turns. This can be the user of this
    /// device too.
    Moved {
        username: String,
        #[serde(flatten)]
        spot: Spot,
    },
    /// Someone plays an emote. This can be the user of this device too.
    Emoted {
        username: String,
        emote: Emote,
    },
    /// Someone plays with a pet, and it is happy (PET-5).
    PetHappy {
        /// Whose pet it is. This can be the user of this device too.
        username: String,
    },
    /// Someone attacks. This can be the user of this device too, and so can the one who is hit.
    Attacked {
        username: String,
        hit: Option<Hit>,
    },
    /// Someone has reached a new level, and has full health again (TRN-7). This can be the user
    /// of this device too.
    LeveledUp {
        username: String,
        level: u32,
        #[serde(flatten)]
        condition: Condition,
    },
    /// The user has got EXP. Nobody else is told.
    Progress(Progress),
    /// The service has refused a move of this device, and the user is still here.
    /// It ignores everything that the app sends before it knows about this.
    PutBack(Spot),
    Left {
        username: String,
    },
    /// Someone has locked or unlocked a meeting room, or something about the knocks
    /// there is new.
    Door(Door),
    /// The answer to [`AppMessage::OpenVoice`]. There is none if the offer was not
    /// understood.
    VoiceAnswer {
        answer: String,
    },
    /// Everyone who the user is connected to (VOC-2), whether their camera is on, and whether
    /// they share something. They hear and see the user, and the user hears and sees them.
    /// Replaces the last message of this kind. The app forgets it with every
    /// [`ServiceMessage::Welcome`].
    Connected {
        people: Vec<Connection>,
    },
    /// Someone has written to the user, or the user to someone. Lounge and direct messages
    /// from before a [`ServiceMessage::Welcome`] have to be loaded, see [`crate::chat`].
    Message(Delivery),
    /// The author of a lounge or direct message has deleted it, or an admin has (CHT-6, MOD-4).
    /// The app may not have it, or may get it only after this, from what it is loading.
    Deleted {
        id: u64,
        is_direct: bool,
    },
    /// Something new about the cursors and lines on a share that the user is on. The app forgets
    /// them with every [`ServiceMessage::Welcome`], and when the share is not among those of
    /// [`ServiceMessage::Connected`] any more.
    Marks {
        /// Whose share it is. This can be the user of this device.
        sharer: String,
        #[serde(flatten)]
        change: &'a Change,
    },
    /// An admin has muted the user for everyone, or that is over (MOD-4). The service passes on
    /// nothing from the microphone until then, so the app must not look as if it did. Nobody else
    /// is told.
    Muted {
        /// Not set once the user can be heard again. The app hears of that too.
        until: Option<Timestamp>,
    },
    /// The user has to go through the steps before the first visit (ACC-5).
    /// Always the last message.
    FirstVisit,
    /// The device is not signed in, or not any more. Always the last message.
    SignedOut,
    /// The account has entered the lounge from another device, which ends the
    /// visit on this one (ACC-7). Always the last message.
    EnteredElsewhere,
    /// An admin has removed the user, who can come back (MOD-4). Always the last message.
    Removed,
    /// An admin has banned the user, who cannot enter until that is over (MOD-4). Always the last
    /// message.
    Banned(Ban),
}

impl From<Ending> for ServiceMessage<'_> {
    fn from(why: Ending) -> Self {
        match why {
            Ending::EnteredElsewhere => Self::EnteredElsewhere,
            Ending::Removed => Self::Removed,
            Ending::Banned(ban) => Self::Banned(ban),
        }
    }
}

/// The settings that the apps need, since they have no config file (CFG-7).
///
/// Every user can read these. They are listed one by one, instead of sending
/// parts of [`Config`], so that a secret can never be among them.
#[derive(Clone, Copy, Serialize)]
struct AppSettings {
    voice: VoiceSettings,
    share: ShareSettings,
    combat: CombatSettings,
}

#[derive(Clone, Copy, Serialize)]
struct VoiceSettings {
    full_volume_tiles: f64,
    range_tiles: f64,
    /// Most people in a meeting room.
    max_people: u32,
    /// How many voices an app can receive at once, how many videos and how many shares.
    slots: usize,
}

#[derive(Clone, Copy, Serialize)]
struct ShareSettings {
    fade_seconds: f64,
}

#[derive(Clone, Copy, Serialize)]
struct CombatSettings {
    cooldown_ms: u32,
}

/// What every live connection needs.
#[derive(Clone)]
pub struct Live {
    accounts: Arc<Accounts>,
    visits: Arc<Visits>,
    /// Held while a block, an appearance, a mute or a ban is saved and then applied to the visit of
    /// a user, and shared by those who enter with what the database has. Otherwise, someone who
    /// enters at that moment could do so without it.
    changes: Arc<RwLock<()>>,
    settings: AppSettings,
    /// How long someone does nothing until they are away.
    away_after: Duration,
}

impl Live {
    pub fn new(accounts: Arc<Accounts>, config: &Config, relay: UnboundedSender<Command>) -> Self {
        let rules = Rules {
            range_tiles: config.voice.range_tiles,
            max_people: config.voice.max_people as usize,
        };
        let capacity = config.lounge.capacity as usize;
        let fade = Duration::from_secs_f64(config.share.fade_seconds);
        let fighting = Fighting::new(config);
        let training = Training::new(&config.training);
        let map = Map::shipped();
        let visits = Visits::new(map, capacity, rules, fighting, training, fade, relay);
        let settings = AppSettings {
            voice: VoiceSettings {
                full_volume_tiles: config.voice.full_volume_tiles,
                range_tiles: config.voice.range_tiles,
                max_people: config.voice.max_people,
                slots: visits.slots(),
            },
            share: ShareSettings {
                fade_seconds: config.share.fade_seconds,
            },
            combat: CombatSettings {
                cooldown_ms: config.combat.cooldown_ms,
            },
        };
        Self {
            accounts,
            visits: Arc::new(visits),
            changes: Arc::default(),
            settings,
            away_after: Duration::from_secs(60 * u64::from(config.presence.away_minutes)),
        }
    }

    /// Who is in the lounge.
    pub fn visits(&self) -> Arc<Visits> {
        self.visits.clone()
    }

    /// Keeps everyone from entering until something new about a user is saved and applied to their
    /// visit.
    pub async fn changing(&self) -> OwnedRwLockWriteGuard<()> {
        self.changes.clone().write_owned().await
    }

    /// Whether a sign-in has ended while its device was connected.
    async fn has_ended(&self, token: &Token) -> bool {
        match self.accounts.resume(token).await {
            Ok(user) => user.is_none(),
            Err(error) => {
                tracing::error!("Cannot look up a sign-in: {}", reason(&error));
                false
            }
        }
    }
}

/// Changes how a user appears, and shows it to everyone in the lounge. The steps
/// before the first visit end with this too.
pub async fn change_appearance(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(choice): Json<Choice>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    // On its own, so that it does not end halfway if the app hangs up.
    let change = tokio::spawn(async move {
        let _guard = live.changing().await;
        let changed = live.accounts.set_appearance(&token, choice).await;
        changed.map(|(user_id, appearance)| live.visits.change(user_id, appearance))
    });
    match change.await.expect("changing an appearance has no fault") {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// Turns Do not disturb on or off, and shows it to everyone in the lounge. It stays that
/// way on every device, until the user changes it again.
pub async fn set_do_not_disturb(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(Switch { is_on }): Json<Switch>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    match live.accounts.set_do_not_disturb(&token, is_on).await {
        Ok(user_id) => {
            live.visits.set_do_not_disturb(user_id, is_on);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refusal) => refusal.into_response(),
    }
}

/// Blocks someone, or undoes that, which ends or allows all contact between the two at once. The
/// other one is not told (MOD-1).
pub async fn set_block(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(BlockChoice {
        username,
        is_blocked,
    }): Json<BlockChoice>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    // On its own, so that it does not end halfway if the app hangs up.
    let change = tokio::spawn(async move {
        let _guard = live.changing().await;
        let ids = live.accounts.set_block(&token, &username, is_blocked).await;
        ids.map(|(user_id, other_id)| live.visits.set_block(user_id, other_id, is_blocked))
    });
    match change.await.expect("changing a block does not fail") {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// Changes whether the user talks only while they hold a key. Nobody else has to know.
pub async fn set_push_to_talk(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(Switch { is_on }): Json<Switch>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    match live.accounts.set_push_to_talk(&token, is_on).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// Changes what the keys do, which follows the user to every device (SET-4). Nobody else has to
/// know.
pub async fn set_keys(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(keys): Json<Keys>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    match live.accounts.set_keys(&token, keys).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// Changes the theme, which follows the user to every device (THM-4). Nobody else has to know.
pub async fn set_theme(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(ThemeChoice { theme }): Json<ThemeChoice>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    match live.accounts.set_theme(&token, theme).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// Changes how much moves, which follows the user to every device (ANI-5). Nobody else has to
/// know.
pub async fn set_reduced_motion(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(MotionChoice { reduced_motion }): Json<MotionChoice>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    let result = live.accounts.set_reduced_motion(&token, reduced_motion);
    match result.await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// Changes how loud the app is, which follows the user to every device (SET-1). Nobody else has
/// to know.
pub async fn set_volumes(
    State(live): State<Live>,
    headers: HeaderMap,
    Json(volumes): Json<Volumes>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    match live.accounts.set_volumes(&token, volumes).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

/// Turns the request of an app into a live connection.
pub async fn connect(
    State(live): State<Live>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let max_message_bytes = MAX_MESSAGE_BYTES + live.visits.slots() * MAX_SLOT_BYTES;
    let upgrade = upgrade.max_message_size(max_message_bytes);
    // Before the look-up, so that no sign-out can fall between the two.
    let sign_outs = live.accounts.sign_outs();
    let signed_in = match sign_in::token(&headers) {
        Some(token) => match live.accounts.resume(&token).await {
            Ok(user) => user.map(|user| (token, user)),
            Err(error) => return Refusal::from(error).into_response(),
        },
        None => None,
    };

    // Errors that are ignored from here on only mean that the connection is gone.
    let Some((token, user)) = signed_in else {
        // Scripts cannot see why a browser failed to connect, so let it connect
        // and then say so.
        return upgrade.on_upgrade(|mut socket| async move {
            let _ = say_goodbye(&mut socket, &ServiceMessage::SignedOut).await;
        });
    };
    let cookie = sign_in::keep(&token);
    let connection = upgrade.on_upgrade(move |socket| async move {
        let _ = run(socket, live, token, user.id, sign_outs).await;
    });
    ([cookie], connection).into_response()
}

/// Keeps the connection going until either side ends it.
async fn run(
    mut socket: WebSocket,
    live: Live,
    token: Token,
    user_id: u64,
    mut sign_outs: broadcast::Receiver<TokenHash>,
) -> Result<(), axum::Error> {
    // Only now, because the app decides how long it takes to get here.
    let guard = live.changes.read().await;
    let arrival = match live.accounts.arrival(user_id).await {
        Ok(arrival) => arrival,
        Err(error) => {
            tracing::error!("Cannot look up who enters: {}", reason(&error));
            // The app says that the connection is lost, and offers to try again.
            return Ok(());
        }
    };
    let arrival = match arrival {
        // The account has been deleted since the last look-up.
        None => Err(ServiceMessage::SignedOut),
        Some(Arrival {
            user,
            appearance,
            blocks,
        }) => match (user.ban(), appearance) {
            (Some(ban), _) => Err(ServiceMessage::Banned(ban)),
            (None, None) => Err(ServiceMessage::FirstVisit),
            (None, Some((appearance, pets))) => Ok((user, appearance, pets, blocks)),
        },
    };
    let (user, appearance, pets, blocks) = match arrival {
        Ok(arrival) => arrival,
        Err(why) => {
            drop(guard);
            return say_goodbye(&mut socket, &why).await;
        }
    };
    let newcomer = Newcomer {
        username: user.username.clone(),
        appearance,
        stored_exp: user.total_exp,
        do_not_disturb: user.settings.0.do_not_disturb,
        blocks: blocks.keys().copied().collect(),
        muted_until: user.mute(),
    };
    let visit = live.visits.enter(user.id, newcomer);
    drop(guard);
    let is_admin = live.accounts.admins().has(user.id);
    let mut place_in_line = visit.place_in_line();
    let mut progress = visit.progress();
    let mut connected = visit.connected();
    let mut muted_until = visit.muted_until();
    let mut messages = visit.messages();
    let (voice, mut voice_events) = mpsc::unbounded_channel();
    // Tells the app where the user is. From the lounge, there are news after that.
    let arrive = |place_in_line: &mut watch::Receiver<Option<usize>>,
                  progress: &mut watch::Receiver<Progress>,
                  muted_until: &mut watch::Receiver<Option<Timestamp>>| {
        // On a line of its own, because this stays locked for as long as it is
        // borrowed, and `watch` waits for those who change it.
        let place = *place_in_line.borrow_and_update();
        if let Some(place) = place {
            return (ServiceMessage::InLine { place }, None);
        }
        let (people, doors, news) = live.visits.watch();
        // Only now, because the news do not have this.
        let progress = *progress.borrow_and_update();
        let muted_until = *muted_until.borrow_and_update();
        let welcome = ServiceMessage::Welcome {
            username: &user.username,
            is_admin,
            settings: live.settings,
            push_to_talk: user.settings.0.push_to_talk,
            keys: &user.settings.0.keys,
            theme: user.settings.0.theme,
            reduced_motion: user.settings.0.reduced_motion,
            volumes: user.settings.0.volumes(),
            progress,
            pets: &pets,
            blocked: blocks.values().map(String::as_str).collect(),
            muted_until: muted_until.filter(|&until| until > Timestamp::now()),
            people,
            doors,
            dummies: live.visits.dummies(),
        };
        (welcome, Some(news))
    };
    let (message, mut news) = arrive(&mut place_in_line, &mut progress, &mut muted_until);
    send(&mut socket, &message).await?;
    let mut marks = visit.marks();

    let token_hash = token.hash();
    let mut renewals = interval_at(Instant::now() + RENEW_INTERVAL, RENEW_INTERVAL);
    renewals.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut pings = interval(PING_INTERVAL);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut has_answered = true;
    let mut put_backs = 0;
    // Not set while the user is away already.
    let mut away_at = Some(Instant::now() + live.away_after);
    // Set while there are news that wait for more.
    let mut send_news_at: Option<Instant> = None;
    // Set while an admin has muted the user.
    let mut unmute_at = end_of(user.mute());
    let why = loop {
        let news_time = send_news_at.unwrap_or_else(Instant::now);
        let away_time = away_at.unwrap_or_else(Instant::now);
        let unmute_time = unmute_at.unwrap_or_else(Instant::now);
        let is_signed_out = tokio::select! {
            message = socket.recv() => match message {
                Some(message) => {
                    let message = message?;
                    has_answered = true;
                    let now = Instant::now().into_std();
                    match read(&message) {
                        Some(AppMessage::Move { to, put_backs: known }) if known == put_backs => {
                            if let Err(spot) = visit.walk(to, now) {
                                put_backs += 1;
                                send(&mut socket, &ServiceMessage::PutBack(spot)).await?;
                            }
                        }
                        Some(AppMessage::Emote { emote }) => visit.emote(emote, now),
                        Some(AppMessage::Attack) => visit.attack(now),
                        Some(AppMessage::PlayWithPet { username }) => {
                            visit.play_with_pet(&username, now);
                        }
                        Some(AppMessage::Lock { is_locked }) => visit.set_lock(is_locked, now),
                        Some(AppMessage::Knock) => visit.knock(),
                        Some(AppMessage::LetIn { username }) => visit.let_in(&username),
                        Some(AppMessage::Active) => {
                            away_at = Some(Instant::now() + live.away_after);
                            visit.set_away(false);
                        }
                        Some(AppMessage::OpenVoice { offer }) => {
                            visit.open_voice(offer, voice.clone(), now);
                        }
                        Some(AppMessage::Camera { is_on }) => visit.set_camera(is_on, now),
                        Some(AppMessage::Share { is_on, has_pointer }) => {
                            visit.set_share(is_on, has_pointer, now);
                        }
                        Some(AppMessage::Enlarge { username }) => visit.enlarge(&username),
                        Some(AppMessage::Mark { sharer, action }) => {
                            visit.mark(&sharer, action, now);
                        }
                        Some(AppMessage::Move { .. }) | None => {}
                    }
                    false
                }
                None => return Ok(()),
            },
            _ = pings.tick() => {
                if !has_answered {
                    return Ok(());
                }
                has_answered = false;
                socket.send(Message::Ping("".into())).await?;
                false
            }
            sign_out = sign_outs.recv() => match sign_out {
                Ok(hash) => hash == token_hash,
                // There were too many at once, and this one may be among them.
                Err(_) => live.has_ended(&token).await,
            },
            Ok(()) = place_in_line.changed() => {
                let message;
                (message, news) = arrive(&mut place_in_line, &mut progress, &mut muted_until);
                if news.is_some() {
                    // These can be here already, but the app only takes them after the welcome.
                    connected.mark_changed();
                    marks = visit.marks();
                }
                send(&mut socket, &message).await?;
                false
            }
            Some(latest) = next_news(&mut news) => {
                let message = match latest {
                    Ok(News::Person(person)) => ServiceMessage::Person(person),
                    Ok(News::Moved { username, spot }) => ServiceMessage::Moved { username, spot },
                    Ok(News::Emoted { username, emote }) => ServiceMessage::Emoted { username, emote },
                    Ok(News::PetHappy { username }) => ServiceMessage::PetHappy { username },
                    Ok(News::Attacked { username, hit }) => ServiceMessage::Attacked { username, hit },
                    Ok(News::LeveledUp { username, level, condition }) => {
                        ServiceMessage::LeveledUp { username, level, condition }
                    }
                    Ok(News::Left { username }) => ServiceMessage::Left { username },
                    Ok(News::Door(door)) => ServiceMessage::Door(door),
                    Ok(News::Said { author, .. }) if visit.has_blocked(author) => continue,
                    Ok(News::Said { said, .. }) => ServiceMessage::Message(Delivery::Lounge(said)),
                    Ok(News::Deleted { id }) => ServiceMessage::Deleted { id, is_direct: false },
                    // There were too many at once, so start over.
                    Err(_) => {
                        let message;
                        (message, news) = arrive(&mut place_in_line, &mut progress, &mut muted_until);
                        // The app has forgotten these too.
                        connected.mark_changed();
                        marks = visit.marks();
                        message
                    }
                };
                socket.feed(text(&message)).await?;
                send_news_at.get_or_insert_with(|| Instant::now() + NEWS_DELAY);
                false
            }
            handed = messages.recv() => {
                let message = match handed {
                    Ok(Handed::Message(delivery)) => ServiceMessage::Message(delivery),
                    Ok(Handed::Deleted { id }) => ServiceMessage::Deleted { id, is_direct: true },
                    // As above. The app then loads all but the nearby messages again.
                    Err(_) => {
                        let message;
                        (message, news) = arrive(&mut place_in_line, &mut progress, &mut muted_until);
                        connected.mark_changed();
                        marks = visit.marks();
                        message
                    }
                };
                send(&mut socket, &message).await?;
                false
            }
            Ok(()) = connected.changed() => {
                let people = connected.borrow_and_update().clone();
                send(&mut socket, &ServiceMessage::Connected { people }).await?;
                false
            }
            Ok(()) = progress.changed() => {
                let latest = *progress.borrow_and_update();
                send(&mut socket, &ServiceMessage::Progress(latest)).await?;
                false
            }
            Ok(()) = muted_until.changed() => {
                let until = *muted_until.borrow_and_update();
                unmute_at = end_of(until);
                send(&mut socket, &ServiceMessage::Muted { until }).await?;
                false
            }
            // The relay has the same time, and passes on the voice again by itself.
            () = sleep_until(unmute_time), if unmute_at.is_some() => {
                unmute_at = None;
                send(&mut socket, &ServiceMessage::Muted { until: None }).await?;
                false
            }
            marked = marks.recv() => {
                match marked {
                    Ok(Marked { sharer, change }) => {
                        let change = &*change;
                        socket.feed(text(&ServiceMessage::Marks { sharer, change })).await?;
                        send_news_at.get_or_insert_with(|| Instant::now() + NEWS_DELAY);
                    }
                    // There were too many at once. What comes now replaces all of them, and
                    // nothing else has to start over.
                    Err(_) => marks = visit.marks(),
                }
                false
            }
            Some(event) = voice_events.recv() => {
                match event {
                    relay::Event::Answer(answer) => {
                        send(&mut socket, &ServiceMessage::VoiceAnswer { answer }).await?;
                    }
                    // Talking is as good as pressing a key (STA-1).
                    relay::Event::Speech => {
                        away_at = Some(Instant::now() + live.away_after);
                        visit.set_away(false);
                    }
                }
                false
            }
            () = sleep_until(news_time), if send_news_at.is_some() => {
                socket.flush().await?;
                send_news_at = None;
                false
            }
            () = sleep_until(away_time), if away_at.is_some() => {
                away_at = None;
                visit.set_away(true);
                false
            }
            _ = renewals.tick() => live.has_ended(&token).await,
            why = visit.ended() => break why.into(),
        };
        if is_signed_out {
            break ServiceMessage::SignedOut;
        }
    };
    // Nobody stays in the lounge while the app takes its time to hang up.
    drop(visit);
    say_goodbye(&mut socket, &why).await
}

/// When a mute ends, if there is one and it is not over.
fn end_of(until: Option<Timestamp>) -> Option<Instant> {
    let left = until?.duration_since(Timestamp::now());
    Some(Instant::now() + Duration::try_from(left).ok()?)
}

/// Waits for the next news from the lounge. Someone in line does not get any.
async fn next_news(
    news: &mut Option<broadcast::Receiver<News>>,
) -> Option<Result<News, broadcast::error::RecvError>> {
    match news {
        Some(news) => Some(news.recv().await),
        None => None,
    }
}

/// Reads what an app says. Anything that is not understood is ignored.
fn read(message: &Message) -> Option<AppMessage> {
    match message {
        Message::Text(text) => serde_json::from_str(text).ok(),
        _ => None,
    }
}

fn text(message: &ServiceMessage<'_>) -> Message {
    let text = serde_json::to_string(message).expect("the message has only text keys");
    Message::Text(text.into())
}

async fn send(socket: &mut WebSocket, message: &ServiceMessage<'_>) -> Result<(), axum::Error> {
    socket.send(text(message)).await
}

/// Says why the connection ends, and hangs up.
async fn say_goodbye(socket: &mut WebSocket, why: &ServiceMessage<'_>) -> Result<(), axum::Error> {
    send(socket, why).await?;
    socket.send(Message::Close(None)).await?;
    // Firefox forgets the message if the connection is cut before it has
    // answered. After the answer, there is nothing left to receive.
    let answer = async { while let Some(Ok(_)) = socket.recv().await {} };
    let _ = timeout(GOODBYE_TIMEOUT, answer).await;
    Ok(())
}
