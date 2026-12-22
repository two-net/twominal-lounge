//! The live connection between the service and one app: a WebSocket that stays
//! open for as long as the user is in the lounge. Only signed-in devices get one,
//! and only one device of each account at a time.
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
use serde::Serialize;
use tokio::sync::broadcast;
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at, timeout};

use crate::accounts::{Accounts, Refusal, Token, TokenHash};
use crate::config::Config;
use crate::database::reason;
use crate::models::Appearance;
use crate::sign_in;
use crate::visits::{News, Person, Visits};

/// Proxies often close a connection that is quiet for 60 seconds.
const PING_INTERVAL: Duration = Duration::from_secs(25);

/// How often a connected device is noted as used, so that its sign-in does not
/// expire while the app is open.
const RENEW_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// How long an app has to confirm that it got the last message.
const GOODBYE_TIMEOUT: Duration = Duration::from_secs(5);

/// Far above what an app has to say, and too little to use up the memory.
const MAX_MESSAGE_BYTES: usize = 4 * 1024;

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServiceMessage<'a> {
    /// The first message to a device that is in the lounge. Comes again if the
    /// device has missed something, and then replaces everything before it.
    Welcome {
        username: &'a str,
        settings: AppSettings,
        /// Everyone in the lounge, with the user of this device.
        people: Vec<Person>,
    },
    /// Someone has entered, or appears in a new way. This can be the user of this
    /// device too.
    Person(Person),
    Left {
        username: String,
    },
    /// The user has to go through the steps before the first visit (ACC-5).
    /// Always the last message.
    FirstVisit,
    /// The device is not signed in, or not any more. Always the last message.
    SignedOut,
    /// The account has entered the lounge from another device, which ends the
    /// visit on this one (ACC-7). Always the last message.
    EnteredElsewhere,
}

/// The settings that the apps need, since they have no config file (CFG-7).
///
/// Every user can read these. They are listed one by one, instead of sending
/// parts of [`Config`], so that a secret can never be among them.
#[derive(Clone, Copy, Serialize)]
struct AppSettings {
    voice: VoiceSettings,
    share: ShareSettings,
}

#[derive(Clone, Copy, Serialize)]
struct VoiceSettings {
    full_volume_tiles: f64,
    range_tiles: f64,
}

#[derive(Clone, Copy, Serialize)]
struct ShareSettings {
    fade_seconds: f64,
}

/// What every live connection needs.
#[derive(Clone)]
pub struct Live {
    accounts: Arc<Accounts>,
    visits: Arc<Visits>,
    settings: AppSettings,
}

impl Live {
    pub fn new(accounts: Arc<Accounts>, config: &Config) -> Self {
        let settings = AppSettings {
            voice: VoiceSettings {
                full_volume_tiles: config.voice.full_volume_tiles,
                range_tiles: config.voice.range_tiles,
            },
            share: ShareSettings {
                fade_seconds: config.share.fade_seconds,
            },
        };
        Self {
            accounts,
            visits: Arc::default(),
            settings,
        }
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
    Json(appearance): Json<Appearance>,
) -> Response {
    let Some(token) = sign_in::token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    match live.accounts.set_appearance(&token, appearance).await {
        Ok(user_id) => {
            live.visits.change(user_id, appearance);
            StatusCode::NO_CONTENT.into_response()
        }
        Err(refusal) => refusal.into_response(),
    }
}

/// Turns the request of an app into a live connection.
pub async fn connect(
    State(live): State<Live>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let upgrade = upgrade.max_message_size(MAX_MESSAGE_BYTES);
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
    let appearance = match live.accounts.appearance(&user).await {
        Ok(appearance) => appearance,
        Err(error) => return Refusal::from(error).into_response(),
    };
    let cookie = sign_in::keep(&token);
    let connection = upgrade.on_upgrade(move |mut socket| async move {
        let _ = match appearance {
            Some(appearance) => {
                let person = Person {
                    username: user.username,
                    appearance,
                };
                run(socket, live, token, user.id, person, sign_outs).await
            }
            None => say_goodbye(&mut socket, &ServiceMessage::FirstVisit).await,
        };
    });
    ([cookie], connection).into_response()
}

/// Keeps the connection going until either side ends it.
async fn run(
    mut socket: WebSocket,
    live: Live,
    token: Token,
    user_id: u64,
    person: Person,
    mut sign_outs: broadcast::Receiver<TokenHash>,
) -> Result<(), axum::Error> {
    let username = person.username.clone();
    let welcome = |people| ServiceMessage::Welcome {
        username: &username,
        settings: live.settings,
        people,
    };
    let visit = live.visits.enter(user_id, person);
    let (people, mut news) = live.visits.watch();
    send(&mut socket, &welcome(people)).await?;

    let token_hash = token.hash();
    let mut renewals = interval_at(Instant::now() + RENEW_INTERVAL, RENEW_INTERVAL);
    renewals.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut pings = interval(PING_INTERVAL);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut has_answered = true;
    let why = loop {
        let is_signed_out = tokio::select! {
            message = socket.recv() => match message {
                Some(message) => {
                    message?;
                    has_answered = true;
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
            latest = news.recv() => {
                let message = match latest {
                    Ok(News::Person(person)) => ServiceMessage::Person(person),
                    Ok(News::Left { username }) => ServiceMessage::Left { username },
                    // There were too many at once, so start over.
                    Err(_) => {
                        let people;
                        (people, news) = live.visits.watch();
                        welcome(people)
                    }
                };
                send(&mut socket, &message).await?;
                false
            }
            _ = renewals.tick() => live.has_ended(&token).await,
            () = visit.ended() => break ServiceMessage::EnteredElsewhere,
        };
        if is_signed_out {
            break ServiceMessage::SignedOut;
        }
    };
    // Nobody stays in the lounge while the app takes its time to hang up.
    drop(visit);
    say_goodbye(&mut socket, &why).await
}

async fn send(socket: &mut WebSocket, message: &ServiceMessage<'_>) -> Result<(), axum::Error> {
    let text = serde_json::to_string(message).expect("the message has only text keys");
    socket.send(Message::Text(text.into())).await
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
