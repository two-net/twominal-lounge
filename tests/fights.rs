//! Fights on the lounge floor as apps do, with a real database.

mod service;
mod support;

use std::time::Duration;

use futures_util::{FutureExt, SinkExt};
use reqwest::StatusCode;
use serde_json::{Value, json};
use service::{LiveConnection, Service, next_of_any_kind};
use tokio::time::{Instant, sleep, sleep_until};
use tokio_tungstenite::tungstenite::Message;
use twominal_lounge::models::User;

/// How long a step takes.
const STEP: Duration = Duration::from_millis(200);

const SECOND: Duration = Duration::from_secs(1);

/// The starting value of `combat.cooldown_ms`.
const COOLDOWN: Duration = Duration::from_millis(500);

/// Someone in the lounge.
struct Fighter {
    username: String,
    cookie: String,
    connection: LiveConnection,
    /// Everyone in the lounge when they entered.
    people: Vec<Value>,
    x: i64,
    y: i64,
}

impl Fighter {
    async fn new(service: &Service, username: &str) -> Self {
        let cookie = service.new_user(username).await;
        Self::enter(service, username, cookie).await
    }

    async fn enter(service: &Service, username: &str, cookie: String) -> Self {
        let (mut connection, _) = service.connect(&cookie).await;
        let welcome = next_of_any_kind(&mut connection).await;
        assert_eq!(welcome["type"], "welcome");
        let people = welcome["people"].as_array().unwrap().clone();
        let user = people.iter().find(|one| one["username"] == username);
        let [x, y] = ["x", "y"].map(|key| user.unwrap()[key].as_i64().unwrap());
        Self {
            username: username.to_owned(),
            cookie,
            connection,
            people,
            x,
            y,
        }
    }

    async fn send(&mut self, message: Value) {
        let message = Message::text(message.to_string());
        self.connection.send(message).await.unwrap();
    }

    /// The next message of a type.
    async fn next(&mut self, kind: &str) -> Value {
        loop {
            let message = next_of_any_kind(&mut self.connection).await;
            if message["type"] == kind {
                return message;
            }
        }
    }

    /// Asks to begin a step, or to turn.
    async fn ask_to_walk(&mut self, x: i64, y: i64, facing: &str, put_backs: u32) {
        let step =
            json!({ "type": "move", "x": x, "y": y, "facing": facing, "put_backs": put_backs });
        self.send(step).await;
    }

    async fn walk(&mut self, x: i64, y: i64, facing: &str) {
        self.ask_to_walk(x, y, facing, 0).await;
        let username = self.username.clone();
        while self.next("moved").await["username"] != username {}
        (self.x, self.y) = (x, y);
        sleep(STEP).await;
    }

    /// Attacks, and returns what everyone is told about it.
    async fn attack(&mut self) -> Value {
        self.send(json!({ "type": "attack" })).await;
        loop {
            let attacked = self.next("attacked").await;
            if attacked["username"] == self.username {
                return attacked["hit"].clone();
            }
        }
    }

    /// Attacks someone as fast as possible until they are knocked out, and returns how many hits
    /// that takes.
    async fn knock_out(&mut self, username: &str) -> usize {
        let mut count = 0;
        loop {
            let ready = Instant::now() + COOLDOWN;
            let hit = self.attack().await;
            assert_eq!(hit["username"], username, "{hit}");
            count += 1;
            if hit["health"] == 0.0 {
                return count;
            }
            sleep_until(ready).await;
        }
    }
}

/// Two people next to each other, the first one on the left. Both look at the other one.
async fn two_people(service: &Service) -> (Fighter, Fighter) {
    let mut left = Fighter::new(service, "left").await;
    let mut right = Fighter::new(service, "right").await;
    face(&mut left, &mut right).await;
    (left, right)
}

/// Walks from the entrance to someone who has a tile there further to the right.
async fn face(left: &mut Fighter, right: &mut Fighter) {
    while left.x < right.x - 1 {
        left.walk(left.x + 1, left.y, "right").await;
    }
    right.walk(right.x, right.y, "left").await;
}

async fn exp(service: &mut Service) -> Vec<u64> {
    let users = User::all().exec(&mut service.db).await.unwrap();
    users.into_iter().map(|user| user.total_exp).collect()
}

/// With all starting values, which takes a while.
#[tokio::test]
async fn a_knockout_takes_ten_hits_and_nothing_away() {
    let mut service = Service::start("knockout", "").await;
    let (mut left, mut right) = two_people(&service).await;
    // Whoever attacks first gives up the protection, and nobody has to accept anything.
    assert_eq!(right.attack().await, Value::Null);
    assert_eq!(left.attack().await["username"], "right");
    sleep(COOLDOWN).await;
    // This was the first of the ten hits.
    assert_eq!(left.knock_out("right").await, 9);
    let knocked_out_at = Instant::now();

    // Everyone sees the same.
    let hit = loop {
        let attacked = right.next("attacked").await;
        if attacked["hit"]["health"] == 0.0 {
            break attacked["hit"].clone();
        }
    };
    assert_eq!(hit["recovers_in_ms"], 3000);
    assert_eq!(hit["protected_ms"], 8000);

    // They can still talk, but not walk.
    let headers = [
        ("content-type", "application/json"),
        ("cookie", right.cookie.as_str()),
    ];
    let ouch = json!({ "chat": "nearby", "text": "ouch" }).to_string();
    let sent = service.post("/chat/send", &headers, ouch).await;
    assert_eq!(sent.status(), StatusCode::NO_CONTENT);
    assert_eq!(left.next("message").await["text"], "ouch");
    let (x, y) = (right.x, right.y);
    right.ask_to_walk(x, y - 1, "up", 0).await;
    let there = json!({ "type": "put_back", "x": x, "y": y, "facing": "left" });
    assert_eq!(right.next("put_back").await, there);

    // They get up on the same spot after three seconds, with full health and protection.
    sleep_until(knocked_out_at + 2 * SECOND).await;
    right.ask_to_walk(x, y - 1, "up", 1).await;
    assert_eq!(right.next("put_back").await, there);
    sleep_until(knocked_out_at + 3 * SECOND).await;
    let late = Fighter::new(&service, "late").await;
    let seen = late.people.iter().find(|one| one["username"] == "right");
    let seen = seen.unwrap();
    assert_eq!((&seen["x"], &seen["y"]), (&json!(x), &json!(y)));
    assert_eq!(seen["health"], 1.0);
    assert!(seen["protected_ms"].as_u64().unwrap() > 3000, "{seen}");
    assert_eq!(left.attack().await, Value::Null);
    right.ask_to_walk(x, y, "up", 2).await;
    assert_eq!(right.next("moved").await["facing"], "up");

    // That lasts for five seconds.
    sleep_until(knocked_out_at + 7 * SECOND).await;
    assert_eq!(left.attack().await, Value::Null);
    sleep_until(knocked_out_at + 8 * SECOND).await;
    let hit = left.attack().await;
    assert_eq!(
        (&hit["username"], &hit["health"]),
        (&json!("right"), &json!(0.9))
    );

    assert_eq!(exp(&mut service).await, [0, 0, 0]);
}

#[tokio::test]
async fn a_higher_level_needs_fewer_hits() {
    // Nobody has to wait for the protection to end.
    let mut service = Service::start("fight_levels", "pvp.protect_seconds = 0").await;
    let strong = service.new_user("strong").await;
    let update = User::all().update().total_exp(4500);
    update.exec(&mut service.db).await.unwrap();
    let mut strong = Fighter::enter(&service, "strong", strong).await;
    let mut weak = Fighter::new(&service, "weak").await;
    face(&mut strong, &mut weak).await;

    assert_eq!(strong.knock_out("weak").await, 9);
    sleep(3 * SECOND).await;
    assert_eq!(weak.knock_out("strong").await, 12);
    let mut exp = exp(&mut service).await;
    exp.sort_unstable();
    assert_eq!(exp, [0, 4500]);
}

#[tokio::test]
async fn a_changed_app_cannot_attack_faster_or_from_farther_away() {
    let service = Service::start("cheat", "pvp.protect_seconds = 0").await;
    let (mut left, mut right) = two_people(&service).await;
    // All at once
    for _ in 0..20 {
        left.send(json!({ "type": "attack" })).await;
    }
    let hit = left.next("attacked").await["hit"].clone();
    assert_eq!(hit["health"], 0.9);
    sleep(2 * COOLDOWN).await;
    // Everything before the next attack was ignored.
    assert_eq!(left.attack().await["health"], 0.8);

    // One tile further away
    right.walk(right.x + 1, right.y, "right").await;
    sleep(COOLDOWN).await;
    assert_eq!(left.attack().await, Value::Null);
    // Right behind the back
    left.walk(left.x + 1, left.y, "left").await;
    sleep(COOLDOWN).await;
    assert_eq!(left.attack().await, Value::Null);
}

#[tokio::test]
async fn do_not_disturb_ends_a_fight() {
    let service = Service::start("fight_disturb", "pvp.protect_seconds = 0").await;
    let (mut left, mut right) = two_people(&service).await;
    assert_eq!(left.attack().await["username"], "right");

    let cookie = right.cookie.clone();
    let headers = [
        ("content-type", "application/json"),
        ("cookie", cookie.as_str()),
    ];
    let body = json!({ "is_on": true }).to_string();
    let response = service.post("/do-not-disturb", &headers, body).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    // Those who are protected cannot attack either, so the next attack is not theirs.
    right.send(json!({ "type": "attack" })).await;
    sleep(COOLDOWN).await;
    assert_eq!(left.attack().await, Value::Null);
    let mut attackers = Vec::new();
    while attackers.len() < 2 {
        attackers.push(right.next("attacked").await["username"].clone());
    }
    assert_eq!(attackers, ["left", "left"]);
    assert!(right.next("attacked").now_or_never().is_none());
}
