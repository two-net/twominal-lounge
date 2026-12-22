//! Meets in a meeting room as apps do, and tries to get in as a changed app would.

mod service;
mod support;

use std::time::Duration;

use futures_util::SinkExt;
use serde_json::{Value, json};
use service::{LiveConnection, Service, next_of_any_kind};
use tokio::time::sleep;
use tokio_tungstenite::tungstenite::Message;

/// How long a step takes.
const STEP: Duration = Duration::from_millis(200);

const CONFIG: &str = "voice.max_people = 2";

/// The room that is closest to the entrance, its doorway and the tile behind that.
const ROOM: &str = "Meeting room 7";
const DOORWAY: (i64, i64) = (41, 27);
const INSIDE: (i64, i64) = (41, 28);

async fn send(connection: &mut LiveConnection, message: Value) {
    let message = Message::text(message.to_string());
    connection.send(message).await.unwrap();
}

async fn walk(connection: &mut LiveConnection, (x, y): (i64, i64), facing: &str, put_backs: u32) {
    let step = json!({ "type": "move", "x": x, "y": y, "facing": facing, "put_backs": put_backs });
    send(connection, step).await;
}

/// The next message of a type. Skips those about others who walk around.
async fn next_of(connection: &mut LiveConnection, kind: &str) -> Value {
    loop {
        let message = next_of_any_kind(connection).await;
        if message["type"] == kind {
            return message;
        }
        let others = ["person", "moved", "left"];
        assert!(
            others.contains(&message["type"].as_str().unwrap()),
            "{message}"
        );
    }
}

/// Enters the lounge, and walks to the doorway of the room.
async fn arrive(service: &Service, username: &str) -> LiveConnection {
    let cookie = service.new_user(username).await;
    let (mut connection, _) = service.connect(&cookie).await;
    let welcome = next_of_any_kind(&mut connection).await;
    let people = welcome["people"].as_array().unwrap();
    let user = people.iter().find(|p| p["username"] == username).unwrap();
    let (mut x, mut y) = (user["x"].as_i64().unwrap(), user["y"].as_i64().unwrap());
    // Bookcases leave a gap from 25 to 30, and the wall of the room goes up to 27.
    while (x, y) != DOORWAY {
        let last = (x, y);
        if y > 26 && x < 41 {
            x += i64::from(x < 26) - i64::from(x > 29);
            y -= 1;
        } else if x < 41 {
            x += 1;
        } else {
            y += 1;
        }
        let facing = if y < last.1 { "up" } else { "right" };
        walk(&mut connection, (x, y), facing, 0).await;
        // A diagonal step takes longer.
        sleep(if x != last.0 && y != last.1 {
            STEP * 3 / 2
        } else {
            STEP
        })
        .await;
    }
    connection
}

/// The door of the room, with the names of those who have knocked and whether they are
/// let in.
fn door(is_locked: bool, knocks: &[(&str, bool)]) -> Value {
    let knock = |&(username, is_let_in): &(&str, bool)| json!({ "username": username, "is_let_in": is_let_in });
    let knocks: Vec<_> = knocks.iter().map(knock).collect();
    json!({ "type": "door", "room": ROOM, "is_locked": is_locked, "knocks": knocks })
}

fn put_back() -> Value {
    let (x, y) = DOORWAY;
    json!({ "type": "put_back", "x": x, "y": y, "facing": "right" })
}

#[tokio::test]
async fn a_changed_app_cannot_enter_a_locked_or_a_full_room() {
    let service = Service::start("rooms", CONFIG).await;
    let (mut host, mut guest, mut third) = tokio::join!(
        arrive(&service, "host"),
        arrive(&service, "guest"),
        arrive(&service, "third"),
    );

    walk(&mut host, INSIDE, "down", 0).await;
    send(&mut host, json!({ "type": "lock", "is_locked": true })).await;
    for connection in [&mut host, &mut guest, &mut third] {
        assert_eq!(next_of(connection, "door").await, door(true, &[]));
    }
    // Those who come later see it too.
    let late = service.new_user("late").await;
    let (mut on_late, _) = service.connect(&late).await;
    let welcome = next_of_any_kind(&mut on_late).await;
    let locked = json!([{ "room": ROOM, "is_locked": true, "knocks": [] }]);
    assert_eq!(welcome["doors"], locked);

    // Without the checks of the app, it is up to the service.
    walk(&mut guest, INSIDE, "down", 0).await;
    assert_eq!(next_of(&mut guest, "put_back").await, put_back());
    for message in [
        json!({ "type": "lock", "is_locked": false }),
        json!({ "type": "let_in", "username": "guest" }),
        json!({ "type": "knock" }),
        json!({ "type": "let_in", "username": "guest" }),
    ] {
        send(&mut guest, message).await;
    }
    assert_eq!(
        next_of(&mut host, "door").await,
        door(true, &[("guest", false)])
    );
    walk(&mut guest, INSIDE, "down", 1).await;
    assert_eq!(
        next_of(&mut guest, "door").await,
        door(true, &[("guest", false)])
    );
    assert_eq!(next_of(&mut guest, "put_back").await, put_back());

    send(&mut host, json!({ "type": "let_in", "username": "guest" })).await;
    assert_eq!(
        next_of(&mut guest, "door").await,
        door(true, &[("guest", true)])
    );
    walk(&mut guest, INSIDE, "down", 2).await;
    assert_eq!(next_of(&mut guest, "door").await, door(true, &[]));

    // Now the room is full, and stays so for someone who is let in.
    for expected in [
        door(true, &[("guest", false)]),
        door(true, &[("guest", true)]),
        door(true, &[]),
    ] {
        assert_eq!(next_of(&mut third, "door").await, expected);
    }
    send(&mut third, json!({ "type": "knock" })).await;
    assert_eq!(
        next_of(&mut third, "door").await,
        door(true, &[("third", false)])
    );
    send(&mut guest, json!({ "type": "let_in", "username": "third" })).await;
    assert_eq!(
        next_of(&mut third, "door").await,
        door(true, &[("third", true)])
    );
    walk(&mut third, INSIDE, "down", 0).await;
    assert_eq!(next_of(&mut third, "put_back").await, put_back());
    // Unlocked or not
    send(&mut guest, json!({ "type": "lock", "is_locked": false })).await;
    assert_eq!(next_of(&mut third, "door").await, door(false, &[]));
    walk(&mut third, INSIDE, "down", 1).await;
    assert_eq!(next_of(&mut third, "put_back").await, put_back());

    // The room unlocks by itself when both are gone.
    send(&mut host, json!({ "type": "lock", "is_locked": true })).await;
    assert_eq!(next_of(&mut third, "door").await, door(true, &[]));
    walk(&mut host, DOORWAY, "up", 0).await;
    drop(guest);
    assert_eq!(next_of(&mut third, "door").await, door(false, &[]));
    walk(&mut third, INSIDE, "down", 2).await;
    let entered =
        json!({ "type": "moved", "username": "third", "x": 41, "y": 28, "facing": "down" });
    while next_of(&mut third, "moved").await != entered {}
}
