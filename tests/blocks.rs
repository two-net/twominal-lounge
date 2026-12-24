//! Blocks others as an app does, with a real database (MOD-1).

mod service;
mod support;

use std::time::Duration;

use futures_util::future::join_all;
use reqwest::StatusCode;
use serde_json::{Value, json};
use service::{COOLDOWN, Fighter, LiveConnection, PASSWORD, Service, cookie, next_with_voice};
use tokio::time::{sleep, timeout};
use twominal_lounge::models::{Block, Message};

/// Longer than any message takes.
const MOMENT: Duration = Duration::from_millis(300);

/// Nobody has to wait for the protection to end.
const CONFIG: &str = "pvp.protect_seconds = 0";

/// Sends a request, and returns the status and the answer.
async fn ask(service: &Service, cookie: &str, path: &str, body: Value) -> (StatusCode, String) {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let response = service.post(path, &headers, body.to_string()).await;
    (response.status(), response.text().await.unwrap())
}

fn done() -> (StatusCode, String) {
    (StatusCode::NO_CONTENT, String::new())
}

async fn block(service: &Service, cookie: &str, username: &str, is_blocked: bool) {
    let choice = json!({ "username": username, "is_blocked": is_blocked });
    assert_eq!(ask(service, cookie, "/block", choice).await, done());
}

async fn send(service: &Service, cookie: &str, message: Value) -> (StatusCode, String) {
    ask(service, cookie, "/chat/send", message).await
}

fn lounge(text: &str) -> Value {
    json!({ "chat": "lounge", "text": text })
}

fn nearby(text: &str) -> Value {
    json!({ "chat": "nearby", "text": text })
}

fn direct(username: &str, text: &str) -> Value {
    json!({ "chat": "direct", "username": username, "text": text })
}

/// The texts of the latest messages in the direct chat with someone, or in the lounge.
async fn history(service: &Service, cookie: &str, with: Option<&str>) -> Vec<String> {
    let (status, answer) = ask(service, cookie, "/chat/history", json!({ "with": with })).await;
    assert_eq!(status, StatusCode::OK);
    let history: Value = serde_json::from_str(&answer).unwrap();
    let messages = history["messages"].as_array().unwrap().iter();
    let texts = messages.map(|message| message["text"].as_str().unwrap().to_owned());
    texts.collect()
}

/// Each direct chat, with the number of unread messages.
async fn conversations(service: &Service, cookie: &str) -> Vec<(String, u64)> {
    let (status, answer) = ask(service, cookie, "/chat/conversations", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let conversations: Vec<Value> = serde_json::from_str(&answer).unwrap();
    let conversations = conversations.iter().map(|one| {
        let username = one["username"].as_str().unwrap().to_owned();
        (username, one["unread"].as_u64().unwrap())
    });
    conversations.collect()
}

/// Everything that an app hears until nothing comes for a moment.
async fn hears(app: &mut LiveConnection) -> Vec<Value> {
    let mut messages = Vec::new();
    while let Ok(message) = timeout(MOMENT, next_with_voice(app)).await {
        messages.push(message);
    }
    messages
}

fn texts(messages: &[Value]) -> Vec<&str> {
    let texts = messages.iter().filter(|one| one["type"] == "message");
    texts.map(|one| one["text"].as_str().unwrap()).collect()
}

/// The names of those who an app was told last that the user is connected to.
fn connected(messages: &[Value]) -> Option<Vec<&str>> {
    let latest = messages.iter().rfind(|one| one["type"] == "connected")?;
    let people = latest["people"].as_array().unwrap().iter();
    Some(
        people
            .map(|one| one["username"].as_str().unwrap())
            .collect(),
    )
}

/// Two people next to each other who look at each other, the first one on the left.
async fn two_people(service: &Service) -> (Fighter, Fighter) {
    let mut left = Fighter::new(service, "left").await;
    let mut right = Fighter::new(service, "right").await;
    while left.x < right.x - 1 {
        left.walk(left.x + 1, left.y, "right").await;
    }
    right.walk(right.x, right.y, "left").await;
    for user in [&mut left, &mut right] {
        hears(&mut user.connection).await;
    }
    (left, right)
}

/// Those who a user has blocked, as the app learns when it connects.
async fn blocked(service: &Service, cookie: &str) -> Vec<String> {
    let (mut app, _) = service.connect(cookie).await;
    let welcome = next_with_voice(&mut app).await;
    assert_eq!(welcome["type"], "welcome");
    let mut blocked: Vec<String> = serde_json::from_value(welcome["blocked"].clone()).unwrap();
    blocked.sort();
    blocked
}

#[tokio::test]
async fn a_block_ends_all_contact_at_once_and_only_one_of_them_knows() {
    let service = Service::start("block_contact", CONFIG).await;
    let (mut left, mut right) = two_people(&service).await;
    let (on_left, on_right) = (left.cookie.clone(), right.cookie.clone());
    assert_eq!(send(&service, &on_right, nearby("hello")).await, done());
    assert_eq!(texts(&hears(&mut left.connection).await), ["hello"]);
    assert_eq!(left.attack().await["username"], "right");
    hears(&mut left.connection).await;
    hears(&mut right.connection).await;

    // Capitals do not matter, as everywhere else.
    block(&service, &on_left, "RIGHT", true).await;
    let mut told = Vec::new();
    for user in [&mut left, &mut right] {
        let news = hears(&mut user.connection).await;
        assert_eq!(connected(&news), Some(vec![]));
        assert_eq!(news.len(), 1, "{news:?}");
        told.extend(news);
    }

    let nobody = (
        StatusCode::CONFLICT,
        "You are connected to nobody now, so nobody would get this.".to_owned(),
    );
    for cookie in [&on_left, &on_right] {
        assert_eq!(send(&service, cookie, nearby("psst")).await, nobody);
    }
    let refused = (
        StatusCode::CONFLICT,
        "You have blocked this person. Unblock them to write to them.".to_owned(),
    );
    let answer = send(&service, &on_left, direct("right", "from left")).await;
    assert_eq!(answer, refused);
    // This looks as if it had worked.
    let answer = send(&service, &on_right, direct("left", "from right")).await;
    assert_eq!(answer, done());
    // Only the one who has blocked someone misses something here. The other one would notice.
    for (cookie, text) in [(&on_left, "left to all"), (&on_right, "right to all")] {
        assert_eq!(send(&service, cookie, lounge(text)).await, done());
    }
    sleep(COOLDOWN).await;
    for user in [&mut left, &mut right] {
        user.send(json!({ "type": "attack" })).await;
    }

    let (left_hears, right_hears) =
        tokio::join!(hears(&mut left.connection), hears(&mut right.connection));
    assert_eq!(texts(&left_hears), ["left to all"]);
    let mut got = texts(&right_hears);
    got.sort_unstable();
    assert_eq!(got, ["from right", "left to all", "right to all"]);
    for news in [&left_hears, &right_hears] {
        let attacks = news.iter().filter(|one| one["type"] == "attacked");
        let hits: Vec<_> = attacks.map(|one| &one["hit"]).collect();
        assert_eq!(hits, [&Value::Null, &Value::Null]);
    }
    for message in told.iter().chain(&right_hears) {
        let message = message.to_string();
        assert!(
            !message.contains("block") && !message.contains("withheld"),
            "{message}"
        );
    }

    // The same goes for what they load.
    assert!(history(&service, &on_left, Some("right")).await.is_empty());
    assert!(conversations(&service, &on_left).await.is_empty());
    assert_eq!(history(&service, &on_left, None).await, ["left to all"]);
    let sent = history(&service, &on_right, Some("left")).await;
    assert_eq!(sent, ["from right"]);
    let chats = conversations(&service, &on_right).await;
    assert_eq!(chats, [("left".to_owned(), 0)]);
    let all = history(&service, &on_right, None).await;
    assert_eq!(all, ["left to all", "right to all"]);
}

#[tokio::test]
async fn undoing_a_block_brings_contact_back_but_not_what_was_written() {
    let service = Service::start("block_undone", CONFIG).await;
    let (mut left, mut right) = two_people(&service).await;
    let (on_left, on_right) = (left.cookie.clone(), right.cookie.clone());
    for text in ["before", "withheld", "after"] {
        if text != "before" {
            block(&service, &on_left, "right", text == "withheld").await;
        }
        assert_eq!(
            send(&service, &on_right, direct("left", text)).await,
            done()
        );
    }

    let news = hears(&mut left.connection).await;
    assert_eq!(texts(&news), ["before", "after"]);
    assert_eq!(connected(&news), Some(vec!["right"]));
    let news = hears(&mut right.connection).await;
    assert_eq!(texts(&news), ["before", "withheld", "after"]);
    assert_eq!(connected(&news), Some(vec!["left"]));
    let with_right = history(&service, &on_left, Some("right")).await;
    assert_eq!(with_right, ["before", "after"]);
    let chats = conversations(&service, &on_left).await;
    assert_eq!(chats, [("right".to_owned(), 2)]);
    assert_eq!(
        send(&service, &on_left, direct("right", "hi")).await,
        done()
    );
    assert_eq!(send(&service, &on_left, nearby("hi")).await, done());
    sleep(COOLDOWN).await;
    assert_eq!(left.attack().await["username"], "right");

    // Reading does not reach what the user does not know about.
    let mut db = service.db.clone();
    let mut messages = Message::all().exec(&mut db).await.unwrap();
    messages.sort_by_key(|message| message.id);
    let progress = json!({ "username": "right", "up_to": messages[2].id });
    assert_eq!(
        ask(&service, &on_left, "/chat/read", progress).await,
        done()
    );
    let messages = Message::all().exec(&mut db).await.unwrap();
    let withheld = messages.iter().find(|message| message.text == "withheld");
    let withheld = withheld.unwrap();
    assert_eq!((withheld.is_withheld, withheld.read_at), (Some(true), None));
    assert!(
        conversations(&service, &on_left)
            .await
            .contains(&("right".to_owned(), 0))
    );

    // Neither does deleting it.
    hears(&mut left.connection).await;
    hears(&mut right.connection).await;
    let id = json!({ "id": withheld.id });
    assert_eq!(ask(&service, &on_right, "/chat/delete", id).await, done());
    assert_eq!(hears(&mut left.connection).await, Vec::<Value>::new());
    let gone = json!({ "type": "deleted", "id": withheld.id, "is_direct": true });
    assert_eq!(hears(&mut right.connection).await, [gone]);
}

#[tokio::test]
async fn a_block_outlasts_every_visit() {
    let service = Service::start("block_stays", CONFIG).await;
    let left = service.new_user("left").await;
    let right = service.new_user("Right").await;
    let _offline = service.new_user("offline").await;
    {
        let (_on_left, _) = service.connect(&left).await;
        let (_on_right, _) = service.connect(&right).await;
        sleep(MOMENT).await;
        // Doing it twice makes no difference.
        for username in ["right", "offline", "right"] {
            block(&service, &left, username, true).await;
        }
        assert_eq!(
            send(&service, &right, direct("left", "secret")).await,
            done()
        );
    }
    for cookie in [&left, &right] {
        assert_eq!(
            service.sign_out(cookie).await.status(),
            StatusCode::NO_CONTENT
        );
    }

    let service = service.restart().await;
    let left = cookie(&service.sign_in("left", PASSWORD).await);
    let right = cookie(&service.sign_in("right", PASSWORD).await);
    // With the names as their owners write them
    assert_eq!(blocked(&service, &left).await, ["Right", "offline"]);
    assert!(blocked(&service, &right).await.is_empty());

    let (mut on_left, _) = service.connect(&left).await;
    let (mut on_right, _) = service.connect(&right).await;
    for app in [&mut on_left, &mut on_right] {
        let news = hears(app).await;
        assert_eq!(connected(&news).unwrap_or_default(), Vec::<&str>::new());
    }
    assert!(conversations(&service, &left).await.is_empty());
    // It has not disappeared for the one who wrote it, who could wonder why.
    assert_eq!(history(&service, &right, Some("left")).await, ["secret"]);

    block(&service, &left, "right", false).await;
    block(&service, &left, "right", false).await;
    assert_eq!(connected(&hears(&mut on_left).await), Some(vec!["Right"]));
    assert_eq!(connected(&hears(&mut on_right).await), Some(vec!["left"]));
    assert!(history(&service, &left, Some("right")).await.is_empty());
    drop(on_left);
    assert_eq!(blocked(&service, &left).await, ["offline"]);
}

#[tokio::test]
async fn both_have_to_undo_it_if_both_have_blocked_the_other() {
    let service = Service::start("block_both", CONFIG).await;
    let (mut left, mut right) = two_people(&service).await;
    let (on_left, on_right) = (left.cookie.clone(), right.cookie.clone());
    // Both accounts are locked for each of these, so the order matters.
    let everything = (0..20).map(|count| match count % 2 {
        0 => block(&service, &on_left, "right", true),
        _ => block(&service, &on_right, "left", true),
    });
    join_all(everything).await;
    let mut db = service.db.clone();
    assert_eq!(Block::all().exec(&mut db).await.unwrap().len(), 2);
    for user in [&mut left, &mut right] {
        assert_eq!(connected(&hears(&mut user.connection).await), Some(vec![]));
    }

    block(&service, &on_left, "right", false).await;
    for user in [&mut left, &mut right] {
        assert!(hears(&mut user.connection).await.is_empty());
    }
    assert_eq!(left.attack().await, Value::Null);
    // Now it is the other one who must not notice.
    assert_eq!(
        send(&service, &on_left, direct("right", "hi")).await,
        done()
    );
    let (status, _) = send(&service, &on_right, direct("left", "hi")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(conversations(&service, &on_right).await.is_empty());

    block(&service, &on_right, "left", false).await;
    let news = hears(&mut left.connection).await;
    assert_eq!(connected(&news), Some(vec!["right"]));
}

/// An app can lose its connection at any time, and connect again. This hardly ever meets the exact
/// moment that `Live::blocking` is for, so it does not show that the lock is needed.
#[tokio::test]
async fn nobody_enters_without_a_block_that_they_have_just_made() {
    let service = Service::start("block_race", CONFIG).await;
    let left = service.new_user("left").await;
    let right = service.new_user("right").await;
    let (_on_right, _) = service.connect(&right).await;
    for _ in 0..20 {
        let enter = async {
            let (mut app, _) = service.connect(&left).await;
            assert_eq!(next_with_voice(&mut app).await["type"], "welcome");
            app
        };
        let (mut on_left, ()) = tokio::join!(enter, block(&service, &left, "right", true));
        // The two can have been connected for a moment, if the block came after that.
        let mut latest = Vec::new();
        while let Ok(message) = timeout(MOMENT / 6, next_with_voice(&mut on_left)).await {
            latest.push(message);
        }
        assert_eq!(connected(&latest).unwrap_or_default(), Vec::<&str>::new());
        drop(on_left);
        block(&service, &left, "right", false).await;
    }
}

#[tokio::test]
async fn only_someone_else_can_be_blocked() {
    let service = Service::start("block_refused", CONFIG).await;
    let left = service.new_user("left").await;
    let _right = service.new_user("right").await;
    for is_blocked in [true, false] {
        for (cookie, username, status, expected) in [
            (&*left, "nobody", StatusCode::NOT_FOUND, "Nobody has this"),
            (&left, "LEFT", StatusCode::UNPROCESSABLE_ENTITY, "your own"),
            ("", "right", StatusCode::UNAUTHORIZED, "not signed in"),
            (
                "__Host-sign_in=made-up",
                "right",
                StatusCode::UNAUTHORIZED,
                "not signed in",
            ),
        ] {
            let choice = json!({ "username": username, "is_blocked": is_blocked });
            let (refused, reason) = ask(&service, cookie, "/block", choice).await;
            assert_eq!(refused, status);
            assert!(reason.contains(expected), "{reason}");
        }
    }
    let mut db = service.db.clone();
    assert!(Block::all().exec(&mut db).await.unwrap().is_empty());
}
