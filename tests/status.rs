//! Changes the status of a user as an app does, and looks at it as others in the lounge
//! do, with a real database.

mod service;
mod support;

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use service::{LiveConnection, PASSWORD, Service, cookie, next_of_any_kind};
use tokio::time::{Instant, timeout_at};
use tokio_tungstenite::tungstenite::Message;

const SECOND: Duration = Duration::from_secs(1);

/// What `presence.away_minutes = 1` means.
const AWAY_AFTER: Duration = Duration::from_secs(60);

async fn send(connection: &mut LiveConnection, message: &Value) {
    let message = Message::text(message.to_string());
    connection.send(message).await.unwrap();
}

async fn set_do_not_disturb(service: &Service, cookie: &str, is_on: bool) -> Response {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let body = json!({ "is_on": is_on });
    service
        .post("/do-not-disturb", &headers, body.to_string())
        .await
}

/// Enters the lounge, and returns the status of a user who is there.
async fn enter(service: &Service, cookie: &str, username: &str) -> (LiveConnection, Value) {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next_of_any_kind(&mut connection).await;
    let people = welcome["people"].as_array().unwrap();
    let person = people.iter().find(|person| person["username"] == username);
    let status = person.unwrap()["status"].clone();
    (connection, status)
}

/// The next message, which has to be about a user in the lounge, and their status there.
async fn next_status(connection: &mut LiveConnection, username: &str) -> Value {
    let message = next_of_any_kind(connection).await;
    assert_eq!(message["type"], "person", "{message}");
    assert_eq!(message["username"], username, "{message}");
    message["status"].clone()
}

#[tokio::test]
async fn do_not_disturb_stays_on_until_the_user_turns_it_off() {
    let service = Service::start("do_not_disturb", "").await;
    let other = service.new_user("other").await;
    let (mut on_other, _) = enter(&service, &other, "other").await;
    let laptop = service.new_user("someone").await;
    let (mut connection, status) = enter(&service, &laptop, "someone").await;
    assert_eq!(status, "available");
    assert_eq!(next_status(&mut on_other, "someone").await, "available");

    let response = set_do_not_disturb(&service, &laptop, true).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    // The app of the user learns it in the same way.
    for connection in [&mut connection, &mut on_other] {
        let status = next_status(connection, "someone").await;
        assert_eq!(status, "do_not_disturb");
    }

    // Neither another device nor a restart of the service changes it.
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    let (_on_desktop, status) = enter(&service, &desktop, "someone").await;
    assert_eq!(status, "do_not_disturb");
    let service = service.restart().await;
    let (mut connection, status) = enter(&service, &laptop, "someone").await;
    assert_eq!(status, "do_not_disturb");

    let response = set_do_not_disturb(&service, &laptop, false).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(next_status(&mut connection, "someone").await, "available");
    drop(connection);
    let (_connection, status) = enter(&service, &laptop, "someone").await;
    assert_eq!(status, "available");
}

#[tokio::test]
async fn only_signed_in_users_can_turn_on_do_not_disturb() {
    let service = Service::start("disturb_signed_out", "").await;
    for cookie in ["", "__Host-sign_in=made-up"] {
        let response = set_do_not_disturb(&service, cookie, true).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}

/// Reads until a moment, which also answers the pings of the service, and checks that
/// nobody is away before that.
async fn nobody_is_away_until(connection: &mut LiveConnection, end: Instant) {
    while let Ok(message) = timeout_at(end, connection.next()).await {
        let message = message.unwrap().unwrap();
        assert!(!message.to_string().contains("away"), "{message}");
    }
}

/// Takes just over a minute, which is the shortest time that the config file allows.
#[tokio::test]
async fn someone_who_does_nothing_is_away_until_they_are_active() {
    let service = Service::start("away", "presence.away_minutes = 1").await;
    let someone = service.new_user("someone").await;
    let other = service.new_user("other").await;
    let (mut connection, _) = service.connect(&someone).await;
    let welcome = next_of_any_kind(&mut connection).await;
    let (x, y) = (&welcome["people"][0]["x"], &welcome["people"][0]["y"]);
    let (mut on_other, _) = enter(&service, &other, "someone").await;
    let active = json!({ "type": "active" });

    // The minute starts again with this.
    nobody_is_away_until(&mut connection, Instant::now() + 5 * SECOND).await;
    let start = Instant::now();
    send(&mut connection, &active).await;
    let half = start + AWAY_AFTER / 2;
    tokio::join!(
        nobody_is_away_until(&mut connection, half),
        nobody_is_away_until(&mut on_other, half),
    );
    // Only one of them does something. An avatar can walk without the user, so a move
    // does not count.
    send(&mut on_other, &active).await;
    let turn = json!({ "type": "move", "x": x, "y": y, "facing": "up", "put_backs": 0 });
    send(&mut connection, &turn).await;
    let almost = start + AWAY_AFTER - SECOND;
    tokio::join!(
        nobody_is_away_until(&mut connection, almost),
        nobody_is_away_until(&mut on_other, almost),
    );
    for connection in [&mut connection, &mut on_other] {
        assert_eq!(next_status(connection, "someone").await, "away");
    }

    send(&mut connection, &active).await;
    for connection in [&mut connection, &mut on_other] {
        assert_eq!(next_status(connection, "someone").await, "available");
    }
}
