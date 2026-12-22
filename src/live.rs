//! The live connection between the service and one app: a WebSocket that stays
//! open for as long as the app does. Only signed-in devices get one.
//!
//! The messages are JSON. The web app has the same types in
//! `web/src/live.svelte.ts`, so change both together.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use tokio::sync::broadcast;
use tokio::time::{Instant, MissedTickBehavior, interval, interval_at};

use crate::accounts::{Accounts, Refusal, Token, TokenHash};
use crate::config::Config;
use crate::database::reason;
use crate::sign_in;

/// Proxies often close a connection that is quiet for 60 seconds.
const PING_INTERVAL: Duration = Duration::from_secs(25);

/// How often a connected device is noted as used, so that its sign-in does not
/// expire while the app is open.
const RENEW_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Far above what an app has to say, and too little to use up the memory.
const MAX_MESSAGE_BYTES: usize = 4 * 1024;

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServiceMessage<'a> {
    /// The first message to a device that is signed in.
    Welcome {
        username: &'a str,
        settings: AppSettings,
    },
    /// The device is not signed in, or not any more. Always the last message.
    SignedOut,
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
        Self { accounts, settings }
    }

    /// Whether a sign-in has ended while its device was connected.
    async fn has_ended(&self, token: &Token) -> bool {
        match self.accounts.resume(token).await {
            Ok(username) => username.is_none(),
            Err(error) => {
                tracing::error!("Cannot look up a sign-in: {}", reason(&error));
                false
            }
        }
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
            Ok(username) => username.map(|username| (token, username)),
            Err(error) => return Refusal::from(error).into_response(),
        },
        None => None,
    };

    // In both cases, an error only means that the connection is gone.
    let Some((token, username)) = signed_in else {
        // Scripts cannot see why a browser failed to connect, so let it connect
        // and then say so.
        return upgrade.on_upgrade(|mut socket| async move {
            let _ = say_signed_out(&mut socket).await;
        });
    };
    let cookie = sign_in::keep(&token);
    let connection = upgrade.on_upgrade(|socket| async move {
        let _ = run(socket, live, token, username, sign_outs).await;
    });
    ([cookie], connection).into_response()
}

/// Keeps the connection going until either side ends it.
async fn run(
    mut socket: WebSocket,
    live: Live,
    token: Token,
    username: String,
    mut sign_outs: broadcast::Receiver<TokenHash>,
) -> Result<(), axum::Error> {
    let welcome = ServiceMessage::Welcome {
        username: &username,
        settings: live.settings,
    };
    send(&mut socket, &welcome).await?;

    let token_hash = token.hash();
    let mut renewals = interval_at(Instant::now() + RENEW_INTERVAL, RENEW_INTERVAL);
    renewals.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut pings = interval(PING_INTERVAL);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut has_answered = true;
    loop {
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
            _ = renewals.tick() => live.has_ended(&token).await,
        };
        if is_signed_out {
            return say_signed_out(&mut socket).await;
        }
    }
}

async fn send(socket: &mut WebSocket, message: &ServiceMessage<'_>) -> Result<(), axum::Error> {
    let text = serde_json::to_string(message).expect("the message has only text keys");
    socket.send(Message::Text(text.into())).await
}

/// Says that the device is not signed in, and hangs up.
async fn say_signed_out(socket: &mut WebSocket) -> Result<(), axum::Error> {
    send(socket, &ServiceMessage::SignedOut).await?;
    socket.send(Message::Close(None)).await
}
