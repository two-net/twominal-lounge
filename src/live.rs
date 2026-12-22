//! The live connection between the service and one app: a WebSocket that stays
//! open for as long as the app does.
//!
//! The messages are JSON. The web app has the same types in
//! `web/src/live.svelte.ts`, so change both together.

use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use serde::Serialize;
use tokio::time::{MissedTickBehavior, interval};

use crate::config::Config;

/// Proxies often close a connection that is quiet for 60 seconds.
const PING_INTERVAL: Duration = Duration::from_secs(25);

/// Far above what an app has to say, and too little to use up the memory.
const MAX_MESSAGE_BYTES: usize = 4 * 1024;

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServiceMessage {
    /// Always the first message.
    Welcome { settings: AppSettings },
}

/// The settings that the apps need, since they have no config file (CFG-7).
///
/// Anyone can read these. They are listed one by one, instead of sending parts
/// of [`Config`], so that a secret can never be among them.
#[derive(Serialize)]
struct AppSettings {
    voice: VoiceSettings,
    share: ShareSettings,
}

#[derive(Serialize)]
struct VoiceSettings {
    full_volume_tiles: f64,
    range_tiles: f64,
}

#[derive(Serialize)]
struct ShareSettings {
    fade_seconds: f64,
}

/// The message that welcomes every app. It is the same for all of them, because
/// the settings only change with a restart.
pub fn welcome(config: &Config) -> Utf8Bytes {
    let message = ServiceMessage::Welcome {
        settings: AppSettings {
            voice: VoiceSettings {
                full_volume_tiles: config.voice.full_volume_tiles,
                range_tiles: config.voice.range_tiles,
            },
            share: ShareSettings {
                fade_seconds: config.share.fade_seconds,
            },
        },
    };
    serde_json::to_string(&message)
        .expect("the message has only text keys")
        .into()
}

/// Turns the request of an app into a live connection.
pub async fn connect(State(welcome): State<Utf8Bytes>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(|socket| async {
            // An error only means that the connection is gone.
            let _ = run(socket, welcome).await;
        })
}

/// Keeps the connection going until either side ends it.
async fn run(mut socket: WebSocket, welcome: Utf8Bytes) -> Result<(), axum::Error> {
    socket.send(Message::Text(welcome)).await?;

    let mut pings = interval(PING_INTERVAL);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut has_answered = true;
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(message) => {
                    message?;
                    has_answered = true;
                }
                None => return Ok(()),
            },
            _ = pings.tick() => {
                if !has_answered {
                    return Ok(());
                }
                has_answered = false;
                socket.send(Message::Ping("".into())).await?;
            }
        }
    }
}
