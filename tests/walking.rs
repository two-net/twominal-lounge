//! Walks around the map as an app does, and looks at it as others in the lounge do.

mod service;
mod support;

use std::time::Duration;

use futures_util::SinkExt;
use serde_json::{Value, json};
use service::{LiveConnection, Service, next_of_any_kind};
use tokio::time::sleep;
use tokio_tungstenite::tungstenite::Message;
use twominal_lounge::models::User;

/// How long a step takes.
const STEP: Duration = Duration::from_millis(200);

fn moved(username: &str, x: i64, y: i64, facing: &str) -> Value {
    json!({ "type": "moved", "username": username, "x": x, "y": y, "facing": facing })
}

fn emoted(username: &str, emote: &str) -> Value {
    json!({ "type": "emoted", "username": username, "emote": emote })
}

fn put_back(x: i64, y: i64, facing: &str) -> Value {
    json!({ "type": "put_back", "x": x, "y": y, "facing": facing })
}

/// Enters the lounge, and returns the tile where the user is.
async fn enter(service: &Service, cookie: &str) -> (LiveConnection, i64, i64) {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next_of_any_kind(&mut connection).await;
    assert_eq!(welcome["type"], "welcome");
    let people = welcome["people"].as_array().unwrap();
    let is_user = |person: &&Value| person["username"] == welcome["username"];
    let user = people.iter().find(is_user).unwrap();
    let (x, y) = (user["x"].as_i64().unwrap(), user["y"].as_i64().unwrap());
    (connection, x, y)
}

async fn send(connection: &mut LiveConnection, message: &Value) {
    let message = Message::text(message.to_string());
    connection.send(message).await.unwrap();
}

/// Sends a move of an app that was put back `put_backs` times.
async fn walk(connection: &mut LiveConnection, x: i64, y: i64, facing: &str, put_backs: u32) {
    let message = json!({
        "type": "move",
        "x": x,
        "y": y,
        "facing": facing,
        "put_backs": put_backs,
    });
    send(connection, &message).await;
}

/// Two people at the entrance: the connection of the first one, the tile they are
/// on, and the connection of the other one.
async fn two_people(service: &Service) -> (LiveConnection, i64, i64, LiveConnection) {
    let someone = service.new_user("someone").await;
    let other = service.new_user("other").await;
    let (mut connection, x, y) = enter(service, &someone).await;
    let (on_other, ..) = enter(service, &other).await;
    let entered = next_of_any_kind(&mut connection).await;
    assert_eq!(entered["username"], "other");
    (connection, x, y, on_other)
}

#[tokio::test]
async fn everyone_sees_everyone_else_walk() {
    let service = Service::start("walk", "").await;
    let (mut connection, x, y, mut on_other) = two_people(&service).await;
    for (x, y, facing) in [
        (x, y - 1, "up"),
        (x + 1, y - 2, "right"),
        (x + 1, y - 2, "down"),
        (x, y - 2, "left"),
    ] {
        walk(&mut connection, x, y, facing, 0).await;
        for connection in [&mut connection, &mut on_other] {
            let message = next_of_any_kind(connection).await;
            assert_eq!(message, moved("someone", x, y, facing));
        }
        sleep(STEP).await;
    }

    // Those who come later see it too.
    let late = service.new_user("late").await;
    let (mut on_late, _) = service.connect(&late).await;
    let welcome = next_of_any_kind(&mut on_late).await;
    let people = welcome["people"].as_array().unwrap();
    let is_there = people.iter().any(|person| {
        let spot = (&person["x"], &person["y"], &person["facing"]);
        person["username"] == "someone" && spot == (&json!(x), &json!(y - 2), &json!("left"))
    });
    assert!(is_there, "{welcome}");
}

#[tokio::test]
async fn a_changed_app_cannot_go_through_walls_or_jump() {
    let service = Service::start("walls", "").await;
    let (mut connection, x, y, mut on_other) = two_people(&service).await;
    // The entrance is next to the wall at the bottom of the map. The others are too
    // far away, outside of the map, and more than any map has.
    let blocked = [
        (x, y + 1),
        (x, y - 2),
        (x, -1),
        (i32::MAX.into(), i32::MIN.into()),
    ];
    for (times, (to_x, to_y)) in (0..).zip(blocked) {
        walk(&mut connection, to_x, to_y, "up", times).await;
        let message = next_of_any_kind(&mut connection).await;
        assert_eq!(message, put_back(x, y, "down"));
    }

    // Nobody else has seen any of this.
    walk(&mut connection, x, y - 1, "up", 4).await;
    let message = next_of_any_kind(&mut on_other).await;
    assert_eq!(message, moved("someone", x, y - 1, "up"));
}

#[tokio::test]
async fn a_changed_app_cannot_walk_faster_than_others() {
    let service = Service::start("speed", "").await;
    let (mut connection, x, y, mut on_other) = two_people(&service).await;
    // All at once. The first few could also come from a network that was stuck.
    for step in 1..=10 {
        walk(&mut connection, x, y - step, "up", 0).await;
    }
    let mut steps = 0;
    let last = loop {
        let message = next_of_any_kind(&mut connection).await;
        if message["type"] == "put_back" {
            break message;
        }
        steps += 1;
    };
    assert!(steps <= 3, "{steps}");
    let y = last["y"].as_i64().unwrap();
    assert_eq!(last["x"], x);

    // The moves after that one were ignored, so the app was put back only once and
    // can go on from there.
    sleep(3 * STEP).await;
    walk(&mut connection, x, y - 1, "up", 1).await;
    let there = moved("someone", x, y - 1, "up");
    for connection in [&mut connection, &mut on_other] {
        loop {
            let message = next_of_any_kind(connection).await;
            assert_eq!(message["type"], "moved");
            if message == there {
                break;
            }
            assert!(message["y"].as_i64().unwrap() >= y, "{message}");
        }
    }
}

#[tokio::test]
async fn everyone_sees_someone_sit_down() {
    let service = Service::start("sit", "").await;
    let (mut connection, mut x, mut y, mut on_other) = two_people(&service).await;
    // The nearest sofa has its back to the entrance, and goes from 26 to 29. On the
    // way there, bookcases leave a gap from 25 to 30.
    while y > 23 {
        x += i64::from(x < 26) - i64::from(x > 29);
        y -= 1;
        walk(&mut connection, x, y, "up", 0).await;
        for connection in [&mut connection, &mut on_other] {
            let message = next_of_any_kind(connection).await;
            assert_eq!(message, moved("someone", x, y, "up"));
        }
        sleep(STEP).await;
    }
    walk(&mut connection, x, 22, "up", 0).await;
    for connection in [&mut connection, &mut on_other] {
        let message = next_of_any_kind(connection).await;
        assert_eq!(message, moved("someone", x, 22, "up"));
    }

    // Those who come later see it too.
    let late = service.new_user("late").await;
    let (mut on_late, _) = service.connect(&late).await;
    let welcome = next_of_any_kind(&mut on_late).await;
    let people = welcome["people"].as_array().unwrap();
    let is_there = people.iter().any(|person| {
        person["username"] == "someone" && (&person["x"], &person["y"]) == (&json!(x), &json!(22))
    });
    assert!(is_there, "{welcome}");
}

#[tokio::test]
async fn everyone_sees_the_emotes() {
    let service = Service::start("emotes", "").await;
    let (mut connection, _, _, mut on_other) = two_people(&service).await;
    // The service does not pass on what it does not know.
    for emote in [json!("fly"), json!(null)] {
        send(&mut connection, &json!({ "type": "emote", "emote": emote })).await;
    }
    for emote in ["wave", "clap", "laugh", "dance", "cheer", "cry"] {
        send(&mut connection, &json!({ "type": "emote", "emote": emote })).await;
        for connection in [&mut connection, &mut on_other] {
            let message = next_of_any_kind(connection).await;
            assert_eq!(message, emoted("someone", emote));
        }
        sleep(Duration::from_millis(500)).await;
    }
}

#[tokio::test]
async fn a_move_that_cannot_be_read_is_ignored() {
    let service = Service::start("unreadable", "").await;
    let (mut connection, x, y, _on_other) = two_people(&service).await;
    let complete = json!({ "type": "move", "x": x, "y": y - 1, "facing": "up", "put_backs": 0 });
    for (key, value) in [
        ("type", json!("fly")),
        ("x", json!(0.5)),
        ("y", json!(null)),
        ("facing", json!("north")),
        ("put_backs", json!(-1)),
    ] {
        let mut message = complete.clone();
        message[key] = value;
        send(&mut connection, &message).await;
    }
    send(&mut connection, &json!([])).await;

    send(&mut connection, &complete).await;
    let message = next_of_any_kind(&mut connection).await;
    assert_eq!(message, moved("someone", x, y - 1, "up"));
}

#[tokio::test]
async fn each_visit_starts_at_the_entrance() {
    let service = Service::start("entrance", "").await;
    let device = service.new_user("someone").await;
    let (mut connection, x, y) = enter(&service, &device).await;
    walk(&mut connection, x, y - 1, "up", 0).await;
    let message = next_of_any_kind(&mut connection).await;
    assert_eq!(message, moved("someone", x, y - 1, "up"));

    let (_connection, new_x, new_y) = enter(&service, &device).await;
    assert_eq!((new_x, new_y), (x, y));
}

#[tokio::test]
async fn the_level_comes_from_the_exp() {
    let mut service = Service::start("level", "training.max_level = 4").await;
    let device = service.new_user("someone").await;
    for (total_exp, level) in [(0, 1), (100, 2), (1_000_000, 4)] {
        let update = User::all().update().total_exp(total_exp);
        update.exec(&mut service.db).await.unwrap();
        let (mut connection, _) = service.connect(&device).await;
        let welcome = next_of_any_kind(&mut connection).await;
        assert_eq!(welcome["people"][0]["level"], level);
        assert_eq!(welcome["people"][0]["status"], "available");
    }
}
