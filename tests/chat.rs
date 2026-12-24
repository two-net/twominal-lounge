//! Writes to others as an app does, with a real database.

mod service;
mod support;

use std::time::Duration;

use futures_util::SinkExt;
use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use service::{LiveConnection, PASSWORD, Service, is_news, next, next_of_any_kind};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite;
use twominal_lounge::models::{Block, Message, Recipient, Report};

/// Longer than any message takes.
const MOMENT: Duration = Duration::from_millis(300);

/// A bit longer than a step takes.
const STEP: Duration = Duration::from_millis(300);

/// Someone who has an account.
struct User<'a> {
    service: &'a Service,
    cookie: String,
}

impl<'a> User<'a> {
    async fn new(service: &'a Service, username: &str) -> Self {
        let cookie = service.new_user(username).await;
        Self { service, cookie }
    }

    async fn post(&self, path: &str, body: &Value) -> Response {
        let headers = [
            ("content-type", "application/json"),
            ("cookie", self.cookie.as_str()),
        ];
        self.service.post(path, &headers, body.to_string()).await
    }

    /// Enters the lounge.
    async fn enter(&self) -> LiveConnection {
        let (mut connection, _) = self.service.connect(&self.cookie).await;
        assert_eq!(next(&mut connection).await["type"], "welcome");
        connection
    }

    /// Sends a message, and returns the status and the reason if it was refused.
    async fn try_send(&self, message: &Value) -> (StatusCode, String) {
        let response = self.post("/chat/send", message).await;
        (response.status(), response.text().await.unwrap())
    }

    async fn send(&self, message: Value) {
        let sent = self.try_send(&message).await;
        assert_eq!(sent, (StatusCode::NO_CONTENT, String::new()), "{message}");
    }

    /// Deletes a message, and returns the status and the reason if it was refused.
    async fn try_delete(&self, id: &Value) -> (StatusCode, String) {
        let response = self.post("/chat/delete", &json!({ "id": id })).await;
        (response.status(), response.text().await.unwrap())
    }

    async fn delete(&self, id: &Value) {
        let deleted = self.try_delete(id).await;
        assert_eq!(deleted, (StatusCode::NO_CONTENT, String::new()));
    }

    async fn ask(&self, path: &str, body: &Value) -> Value {
        let response = self.post(path, body).await;
        assert_eq!(response.status(), StatusCode::OK);
        // Or the browser could keep a copy after the user has signed out.
        assert_eq!(response.headers()["cache-control"], "no-store");
        serde_json::from_str(&response.text().await.unwrap()).unwrap()
    }

    /// The texts of the latest messages, with who has written each.
    async fn history(&self, section: Value) -> Vec<(String, String)> {
        let history = self.ask("/chat/history", &section).await;
        let messages = history["messages"].as_array().unwrap().iter();
        messages.map(author_and_text).collect()
    }

    /// Each direct chat, with the number of unread messages.
    async fn conversations(&self) -> Vec<(String, u64)> {
        let conversations = self.ask("/chat/conversations", &json!({})).await;
        let conversations = conversations.as_array().unwrap().iter();
        let conversations = conversations.map(|conversation| {
            let username = conversation["username"].as_str().unwrap();
            (
                username.to_owned(),
                conversation["unread"].as_u64().unwrap(),
            )
        });
        conversations.collect()
    }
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

fn author_and_text(message: &Value) -> (String, String) {
    let [username, text] = ["username", "text"].map(|key| message[key].as_str().unwrap());
    (username.to_owned(), text.to_owned())
}

fn texts(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let expected = expected.iter();
    let expected = expected.map(|&(name, text)| (name.to_owned(), text.to_owned()));
    expected.collect()
}

/// Checks the next message in a chat, and returns it.
async fn assert_gets(app: &mut LiveConnection, chat: &str, from: &str, text: &str) -> Value {
    let message = next(app).await;
    assert_eq!(message["type"], "message", "{message}");
    assert_eq!(message["chat"], chat, "{message}");
    let expected = (from.to_owned(), text.to_owned());
    assert_eq!(author_and_text(&message), expected, "{message}");
    assert!(
        message["sent_at"]
            .as_str()
            .unwrap()
            .parse::<Timestamp>()
            .is_ok()
    );
    message
}

/// Checks that the next thing an app hears is that a message is gone.
async fn assert_loses(app: &mut LiveConnection, id: &Value, is_direct: bool) {
    let expected = json!({ "type": "deleted", "id": id, "is_direct": is_direct });
    assert_eq!(next(app).await, expected);
}

/// Checks that nobody writes to a user for a while.
async fn assert_gets_nothing(app: &mut LiveConnection) {
    if let Ok(message) = timeout(MOMENT, next(app)).await {
        panic!("unexpected message: {message}");
    }
}

async fn stored(service: &Service) -> Vec<Message> {
    let mut db = service.db.clone();
    let mut messages = Message::all().exec(&mut db).await.unwrap();
    messages.sort_by_key(|message| message.id);
    messages
}

#[tokio::test]
async fn each_kind_of_message_reaches_those_it_is_for() {
    let service = Service::start("chat_kinds", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "Two").await;
    let three = User::new(&service, "three").await;
    // The third one arrives too far away from the first one, and the second one in between.
    let (mut on_one, mut on_two) = (one.enter().await, two.enter().await);
    let mut on_three = three.enter().await;

    one.send(nearby("psst")).await;
    for app in [&mut on_one, &mut on_two] {
        let message = assert_gets(app, "nearby", "one", "psst").await;
        assert_eq!(message["id"], Value::Null);
    }
    assert_gets_nothing(&mut on_three).await;
    assert!(stored(&service).await.is_empty());

    one.send(lounge("hello everyone")).await;
    let mut ids = Vec::new();
    for app in [&mut on_one, &mut on_two, &mut on_three] {
        let message = assert_gets(app, "lounge", "one", "hello everyone").await;
        ids.push(message["id"].as_u64().unwrap());
    }

    // Capitals do not matter, as when signing in.
    one.send(direct("tWO", "hello you")).await;
    let message = assert_gets(&mut on_two, "direct", "one", "hello you").await;
    assert_eq!(message["with"], "one");
    ids.push(message["id"].as_u64().unwrap());
    let message = assert_gets(&mut on_one, "direct", "one", "hello you").await;
    assert_eq!(message["with"], "Two");
    assert_gets_nothing(&mut on_three).await;

    let stored = stored(&service).await;
    let stored: Vec<_> = stored
        .iter()
        .map(|message| (message.id, message.text.as_str(), &message.recipient))
        .collect();
    let expected = [
        (ids[0], "hello everyone", &Recipient::Lounge),
        (ids[3], "hello you", &Recipient::User { id: 2 }),
    ];
    assert_eq!(stored, expected);
}

#[tokio::test]
async fn nearby_messages_end_with_the_connection() {
    let service = Service::start("chat_nearby", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let blocked = User::new(&service, "three").await;
    toasty::create!(Block {
        blocker_id: 2,
        blocked_id: 3,
    })
    .exec(&mut service.db.clone())
    .await
    .unwrap();
    let (mut app, _) = service.connect(&one.cookie).await;
    let welcome = next_of_any_kind(&mut app).await;
    let (x, y) = (&welcome["people"][0]["x"], &welcome["people"][0]["y"]);
    let (x, y) = (x.as_i64().unwrap(), y.as_i64().unwrap());
    let (mut on_two, mut on_blocked) = (two.enter().await, blocked.enter().await);

    let nobody = (
        StatusCode::CONFLICT,
        "You are connected to nobody now, so nobody would get this.".to_owned(),
    );
    // Near enough, but one of them has blocked the other.
    assert_eq!(blocked.try_send(&nearby("hello")).await, nobody);
    one.send(nearby("hello")).await;
    assert_gets(&mut on_two, "nearby", "one", "hello").await;

    for step in 1..=6 {
        let step = json!({
            "type": "move", "x": x, "y": y - step, "facing": "up", "put_backs": 0,
        });
        let step = tungstenite::Message::text(step.to_string());
        app.send(step).await.unwrap();
        sleep(STEP).await;
    }
    assert_eq!(one.try_send(&nearby("still there?")).await, nobody);
    assert_eq!(two.try_send(&nearby("bye")).await, nobody);
    assert_gets_nothing(&mut on_two).await;
    assert_gets_nothing(&mut on_blocked).await;
    assert!(stored(&service).await.is_empty());
}

#[tokio::test]
async fn direct_messages_wait_for_someone_who_is_offline() {
    let service = Service::start("chat_offline", "").await;
    let one = service.new_user("one").await;
    let two = service.new_user("Two").await;
    let user = |cookie: &String| User {
        service: &service,
        cookie: cookie.clone(),
    };
    {
        let one = user(&one);
        let _app = one.enter().await;
        one.send(direct("Two", "are you there?")).await;
        one.send(direct("Two", "call me")).await;
        assert_eq!(one.conversations().await, [("Two".to_owned(), 0)]);
    }

    let service = service.restart().await;
    let user = |cookie: &String| User {
        service: &service,
        cookie: cookie.clone(),
    };
    let (one, two) = (user(&one), user(&two));
    let mut on_two = two.enter().await;
    assert_gets_nothing(&mut on_two).await;
    assert_eq!(two.conversations().await, [("one".to_owned(), 2)]);
    let both = texts(&[("one", "are you there?"), ("one", "call me")]);
    let history = two.ask("/chat/history", &json!({ "with": "ONE" })).await;
    assert_eq!(history["with"], "one");
    assert_eq!(history["has_more"], false);
    let messages = history["messages"].as_array().unwrap();
    assert!(messages.iter().map(author_and_text).eq(both.clone()));

    // Reading ends at a message. Whatever comes after that is still new.
    for (message, unread) in [(&messages[0], 1), (&messages[1], 0)] {
        let progress = json!({ "username": "one", "up_to": message["id"] });
        // The sender cannot do it, and is not told either.
        let wrong = json!({ "username": "Two", "up_to": message["id"] });
        for (user, progress) in [(&one, wrong), (&two, progress)] {
            let response = user.post("/chat/read", &progress).await;
            assert_eq!(response.status(), StatusCode::NO_CONTENT);
        }
        assert_eq!(two.conversations().await, [("one".to_owned(), unread)]);
    }
    assert_eq!(one.history(json!({ "with": "Two" })).await, both);
    let history = one.ask("/chat/history", &json!({ "with": "Two" })).await;
    assert!(!history.to_string().contains("read"), "{history}");
}

#[tokio::test]
async fn a_message_has_1_to_500_characters() {
    let service = Service::start("chat_length", "").await;
    let one = User::new(&service, "one").await;
    let mut app = one.enter().await;
    let refused = (
        StatusCode::UNPROCESSABLE_ENTITY,
        "A message has 1 to 500 characters.".to_owned(),
    );
    let too_long = "🦉".repeat(501);
    // More often than the limit allows, because these do not count.
    for text in ["", " \n ", "\0", &too_long].repeat(3) {
        for message in [lounge(text), nearby(text), direct("one", text)] {
            assert_eq!(one.try_send(&message).await, refused);
        }
    }
    for text in ["x".repeat(500), "🦉".repeat(500)] {
        one.send(lounge(&text)).await;
        assert_gets(&mut app, "lounge", "one", &text).await;
    }
}

#[tokio::test]
async fn the_eleventh_message_within_10_seconds_is_refused() {
    let service = Service::start("chat_limit", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let (_app, mut on_two) = (one.enter().await, two.enter().await);
    for count in 1..=10 {
        let text = count.to_string();
        let message = match count % 3 {
            0 => lounge(&text),
            1 => nearby(&text),
            _ => direct("two", &text),
        };
        one.send(message).await;
    }
    for message in [lounge("11"), nearby("11"), direct("two", "11")] {
        let (status, reason) = one.try_send(&message).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(reason.contains("too many messages"), "{reason}");
    }
    let mut got = Vec::new();
    for _ in 0..10 {
        let (_, text) = author_and_text(&next(&mut on_two).await);
        got.push(text.parse::<u32>().unwrap());
    }
    // Those to everyone take another way, so they can overtake the others.
    got.sort_unstable();
    assert!(got.into_iter().eq(1..=10));
    assert_gets_nothing(&mut on_two).await;
    // Each user has a limit of their own.
    two.send(lounge("hello")).await;
}

#[tokio::test]
async fn code_is_only_text() {
    let service = Service::start("chat_code", "").await;
    let one = User::new(&service, "one").await;
    let mut app = one.enter().await;
    let text = "<img src=x onerror=alert(1)> <script>alert(1)</script> '; DROP TABLE users; --";
    one.send(lounge(text)).await;
    assert_gets(&mut app, "lounge", "one", text).await;
    assert_eq!(one.history(json!({})).await, texts(&[("one", text)]));
    // PostgreSQL cannot store this character.
    one.send(lounge("nu\0ll")).await;
    assert_gets(&mut app, "lounge", "one", "null").await;
}

#[tokio::test]
async fn history_comes_in_parts_and_leaves_out_what_has_expired() {
    let service = Service::start("chat_history", "chat.retention_days = 7").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let three = User::new(&service, "three").await;
    let mut db = service.db.clone();
    let mut add = async |sender_id: u64, recipient: Recipient, text: &str, hours: i64| {
        toasty::create!(Message {
            sender_id: sender_id,
            recipient: recipient,
            text: text,
            sent_at: Timestamp::now() - SignedDuration::from_hours(hours),
        })
        .exec(&mut db)
        .await
        .unwrap();
    };
    // The clean-up has not run yet.
    let week = 7 * 24;
    add(1, Recipient::Lounge, "expired", week + 1).await;
    add(1, Recipient::User { id: 2 }, "expired", week + 1).await;
    add(3, Recipient::User { id: 1 }, "expired", week + 1).await;
    for count in 1..=101 {
        let sender = 1 + count % 3;
        let text = count.to_string();
        add(sender, Recipient::Lounge, &text, week - 1).await;
    }
    add(1, Recipient::User { id: 2 }, "to two", 1).await;
    add(2, Recipient::User { id: 1 }, "to one", 1).await;
    add(2, Recipient::User { id: 3 }, "to three", 1).await;

    let mut before = Value::Null;
    for (first, last, has_more) in [(52, 101, true), (2, 51, true), (1, 1, false)] {
        let section = json!({ "with": null, "before": before });
        let history = three.ask("/chat/history", &section).await;
        assert_eq!(history["with"], Value::Null);
        assert_eq!(history["has_more"], has_more);
        let messages = history["messages"].as_array().unwrap();
        let expected = (first..=last).map(|count| {
            let sender = ["one", "two", "three"][count % 3];
            (sender.to_owned(), count.to_string())
        });
        assert!(messages.iter().map(author_and_text).eq(expected));
        before = messages[0]["id"].clone();
    }

    // Everyone only gets their own direct chats.
    let expected = texts(&[("one", "to two"), ("two", "to one")]);
    assert_eq!(one.history(json!({ "with": "two" })).await, expected);
    assert_eq!(two.history(json!({ "with": "one" })).await, expected);
    let nothing = three.history(json!({ "with": "one" })).await;
    assert!(nothing.is_empty());
    let expected = texts(&[("two", "to three")]);
    assert_eq!(three.history(json!({ "with": "two" })).await, expected);
    let count = |username: &str, unread| (username.to_owned(), unread);
    assert_eq!(one.conversations().await, [count("two", 1)]);
    // The latest one comes first.
    let expected = [count("three", 0), count("one", 1)];
    assert_eq!(two.conversations().await, expected);
}

#[tokio::test]
async fn only_people_in_the_lounge_can_write_and_only_to_others() {
    let service = Service::start("chat_refused", "lounge.capacity = 1").await;
    let one = User::new(&service, "one").await;
    let waiting = User::new(&service, "two").await;
    let _app = one.enter().await;
    let (mut in_line, _) = service.connect(&waiting.cookie).await;
    assert_eq!(next(&mut in_line).await["type"], "in_line");

    let everything = || [lounge("hello"), nearby("hello"), direct("one", "hello")];
    for message in everything() {
        let (status, reason) = waiting.try_send(&message).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(reason, "You are not in the lounge.");
    }
    for (username, status, expected) in [
        ("nobody", StatusCode::NOT_FOUND, "Nobody has this username."),
        ("ONE", StatusCode::UNPROCESSABLE_ENTITY, "your own username"),
    ] {
        let (sent, reason) = one.try_send(&direct(username, "hello")).await;
        assert_eq!(sent, status);
        assert!(reason.contains(expected), "{reason}");
        for (path, body) in [
            ("/chat/history", json!({ "with": username })),
            ("/chat/read", json!({ "username": username, "up_to": 1 })),
        ] {
            assert_eq!(one.post(path, &body).await.status(), status);
        }
    }

    for cookie in ["", "__Host-sign_in=made-up"] {
        let stranger = User {
            service: &service,
            cookie: cookie.to_owned(),
        };
        for message in everything() {
            let (status, _) = stranger.try_send(&message).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
        }
        for (path, body) in [
            ("/chat/history", json!({})),
            ("/chat/conversations", json!({})),
            ("/chat/read", json!({ "username": "one", "up_to": 1 })),
            ("/chat/delete", json!({ "id": 1 })),
        ] {
            let status = stranger.post(path, &body).await.status();
            assert_eq!(status, StatusCode::UNAUTHORIZED);
        }
    }
    assert!(stored(&service).await.is_empty());
}

/// Both accounts are locked for each message, so the order matters.
#[tokio::test]
async fn two_people_can_write_to_each_other_at_the_same_moment() {
    let service = Service::start("chat_both", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let _apps = (one.enter().await, two.enter().await);
    let everything = (0..20).map(|count| match count % 2 {
        0 => one.send(direct("two", "hello")),
        _ => two.send(direct("one", "hello")),
    });
    join_all(everything).await;
    assert_eq!(stored(&service).await.len(), 20);
}

#[tokio::test]
async fn a_deleted_message_is_gone_for_everyone() {
    let service = Service::start("chat_take_back", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let three = User::new(&service, "three").await;
    let offline = User::new(&service, "offline").await;
    let (mut on_one, mut on_two) = (one.enter().await, two.enter().await);
    let mut on_three = three.enter().await;

    let mut ids = Vec::new();
    for text in ["oops", "hello"] {
        one.send(lounge(text)).await;
        for app in [&mut on_two, &mut on_three] {
            assert_gets(app, "lounge", "one", text).await;
        }
        ids.push(assert_gets(&mut on_one, "lounge", "one", text).await["id"].clone());
    }
    one.delete(&ids[0]).await;
    for app in [&mut on_one, &mut on_two, &mut on_three] {
        assert_loses(app, &ids[0], false).await;
    }
    let hello = texts(&[("one", "hello")]);
    assert_eq!(two.history(json!({})).await, hello);

    // Only the two of them hear about a direct message.
    let mut ids = Vec::new();
    for text in ["first", "second"] {
        one.send(direct("two", text)).await;
        assert_gets(&mut on_two, "direct", "one", text).await;
        ids.push(assert_gets(&mut on_one, "direct", "one", text).await["id"].clone());
    }
    for (id, left) in [(&ids[1], vec![("one".to_owned(), 1)]), (&ids[0], vec![])] {
        assert_eq!(two.conversations().await.len(), 1);
        one.delete(id).await;
        for app in [&mut on_one, &mut on_two] {
            assert_loses(app, id, true).await;
        }
        assert_eq!(two.conversations().await, left);
    }
    assert!(two.history(json!({ "with": "one" })).await.is_empty());
    assert!(one.history(json!({ "with": "two" })).await.is_empty());
    assert!(one.conversations().await.is_empty());

    // Those who are not here never get it.
    one.send(direct("offline", "are you there?")).await;
    let message = assert_gets(&mut on_one, "direct", "one", "are you there?").await;
    one.delete(&message["id"]).await;
    assert_loses(&mut on_one, &message["id"], true).await;
    let mut on_offline = offline.enter().await;
    assert_gets_nothing(&mut on_offline).await;
    assert!(offline.conversations().await.is_empty());
    assert!(offline.history(json!({ "with": "one" })).await.is_empty());

    assert_gets_nothing(&mut on_three).await;
    // The text is not only hidden.
    let stored = stored(&service).await;
    let stored: Vec<_> = stored.iter().map(|message| &message.text).collect();
    assert_eq!(stored, ["hello"]);
}

#[tokio::test]
async fn nobody_can_delete_the_message_of_someone_else() {
    let service = Service::start("chat_not_theirs", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let three = User::new(&service, "three").await;
    let (mut on_one, mut on_two) = (one.enter().await, two.enter().await);
    let mut ids = Vec::new();
    for (chat, message) in [
        ("lounge", lounge("mine")),
        ("direct", direct("two", "mine")),
    ] {
        one.send(message).await;
        assert_gets(&mut on_two, chat, "one", "mine").await;
        ids.push(assert_gets(&mut on_one, chat, "one", "mine").await["id"].clone());
    }

    // Nobody can find out which messages there are, so the answer is always the same.
    let refused = (
        StatusCode::NOT_FOUND,
        "This is not a message of yours, or it is gone already.".to_owned(),
    );
    for id in [&ids[0], &ids[1], &json!(1_000_000)] {
        for user in [&two, &three] {
            assert_eq!(user.try_delete(id).await, refused);
        }
    }
    for app in [&mut on_one, &mut on_two] {
        assert_gets_nothing(app).await;
    }
    assert_eq!(stored(&service).await.len(), 2);

    one.delete(&ids[0]).await;
    assert_eq!(one.try_delete(&ids[0]).await, refused);
}

#[tokio::test]
async fn a_report_keeps_its_copy_of_a_deleted_message() {
    let service = Service::start("chat_reported", "").await;
    let one = User::new(&service, "one").await;
    let _two = User::new(&service, "two").await;
    let mut app = one.enter().await;
    one.send(lounge("something rude")).await;
    let message = assert_gets(&mut app, "lounge", "one", "something rude").await;
    let mut db = service.db.clone();
    toasty::create!(Report {
        reporter_id: 2,
        reported_id: 1,
        reason: "rude",
        message_text: "something rude",
    })
    .exec(&mut db)
    .await
    .unwrap();

    one.delete(&message["id"]).await;
    assert!(stored(&service).await.is_empty());
    let reports = Report::all().exec(&mut db).await.unwrap();
    let copies: Vec<_> = reports
        .iter()
        .map(|report| report.message_text.as_deref())
        .collect();
    assert_eq!(copies, [Some("something rude")]);
}

#[tokio::test]
async fn deleting_an_account_ends_its_direct_chats() {
    let service = Service::start("chat_deleted", "").await;
    let leaver = User::new(&service, "leaver").await;
    let stayer = User::new(&service, "stayer").await;
    let _apps = (leaver.enter().await, stayer.enter().await);
    leaver.send(direct("stayer", "bye")).await;
    stayer.send(direct("leaver", "stay")).await;
    assert_eq!(stayer.conversations().await.len(), 1);
    let response = service.delete_account(&leaver.cookie, PASSWORD).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    assert!(stayer.conversations().await.is_empty());
    let (status, _) = stayer.try_send(&direct("leaver", "hello?")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(stored(&service).await.is_empty());
}

/// The other tests rely on this to tell a message from everything else.
#[test]
fn a_message_is_not_news() {
    for kind in ["message", "deleted"] {
        assert!(!is_news(&json!({ "type": kind })));
    }
}
