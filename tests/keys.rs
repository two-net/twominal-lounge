//! Changes the keys as an app does, with a real database.

mod service;
mod support;

use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use service::{PASSWORD, Service, cookie, next};

/// The keys that everyone starts with (SET-2).
fn standard() -> Value {
    json!({
        "walk_up_key": "W",
        "walk_left_key": "A",
        "walk_down_key": "S",
        "walk_right_key": "D",
        "attack_key": "F",
        "interact_key": "E",
        "wave_key": "1",
        "clap_key": "2",
        "laugh_key": "3",
        "dance_key": "4",
        "cheer_key": "5",
        "cry_key": "6",
        "chat_key": "T",
        "mute_key": "M",
        "push_to_talk_key": "V",
    })
}

/// The same with some other keys.
fn standard_but(changes: &[(&str, &str)]) -> Value {
    let mut keys = standard();
    for (action, key) in changes {
        assert!(keys[action].is_string(), "{action}");
        keys[action] = json!(key);
    }
    keys
}

async fn set_keys(service: &Service, cookie: &str, keys: &Value) -> Response {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    service.post("/keys", &headers, keys.to_string()).await
}

/// Enters the lounge, and returns what the app is told there.
async fn enter(service: &Service, cookie: &str) -> Value {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next(&mut connection).await;
    assert_eq!(welcome["type"], "welcome", "{welcome}");
    welcome
}

#[tokio::test]
async fn every_key_has_a_default_until_the_user_changes_it_for_every_device() {
    let service = Service::start("keys", "").await;
    let laptop = service.new_user("someone").await;
    let other = service.new_user("other").await;
    assert_eq!(enter(&service, &laptop).await["keys"], standard());

    let changed = json!({
        "walk_up_key": "I",
        "walk_left_key": "J",
        "walk_down_key": "K",
        "walk_right_key": "L",
        "attack_key": "ShiftLeft",
        "interact_key": "Slash",
        "wave_key": "F1",
        "clap_key": "F2",
        "laugh_key": "F3",
        "dance_key": "F4",
        "cheer_key": "Numpad5",
        "cry_key": "Numpad6",
        "chat_key": "Backquote",
        "mute_key": "0",
        "push_to_talk_key": "IntlBackslash",
    });
    let response = set_keys(&service, &laptop, &changed).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    assert_eq!(enter(&service, &desktop).await["keys"], changed);
    service.sign_out(&laptop).await;
    let laptop = cookie(&service.sign_in("someone", PASSWORD).await);
    assert_eq!(enter(&service, &laptop).await["keys"], changed);
    let service = service.restart().await;
    assert_eq!(enter(&service, &laptop).await["keys"], changed);
    assert_eq!(enter(&service, &other).await["keys"], standard());
}

#[tokio::test]
async fn keys_can_swap_their_jobs_and_go_back() {
    let service = Service::start("swapped_keys", "").await;
    let someone = service.new_user("someone").await;
    let swapped = standard_but(&[("attack_key", "V"), ("push_to_talk_key", "F")]);
    for keys in [swapped, standard()] {
        let response = set_keys(&service, &someone, &keys).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(enter(&service, &someone).await["keys"], keys);
    }
}

#[tokio::test]
async fn one_key_cannot_have_two_jobs() {
    let service = Service::start("taken_key", "").await;
    let someone = service.new_user("someone").await;
    for change in [
        ("attack_key", "E"),
        ("walk_up_key", "S"),
        ("cry_key", "1"),
        ("mute_key", "V"),
        ("push_to_talk_key", "F"),
    ] {
        let response = set_keys(&service, &someone, &standard_but(&[change])).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{change:?}"
        );
        let problem = response.text().await.unwrap();
        assert_eq!(problem, "One key cannot have two jobs.");
    }
    assert_eq!(enter(&service, &someone).await["keys"], standard());
}

#[tokio::test]
async fn a_key_has_a_short_and_simple_name() {
    let service = Service::start("invalid_key", "").await;
    let someone = service.new_user("someone").await;
    for key in ["", " ", "Shift Left", "ü", "<b>", &"V".repeat(33)] {
        for action in ["walk_up_key", "push_to_talk_key"] {
            let response = set_keys(&service, &someone, &standard_but(&[(action, key)])).await;
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY, "{key}");
        }
    }
    assert_eq!(enter(&service, &someone).await["keys"], standard());
}

#[tokio::test]
async fn the_keys_and_push_to_talk_do_not_undo_each_other() {
    let service = Service::start("keys_and_talk", "").await;
    let someone = service.new_user("someone").await;
    let headers = [
        ("content-type", "application/json"),
        ("cookie", someone.as_str()),
    ];
    let keys = standard_but(&[("push_to_talk_key", "B")]);
    set_keys(&service, &someone, &keys).await;
    let body = json!({ "is_on": true }).to_string();
    let response = service.post("/push-to-talk", &headers, body).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &someone).await["keys"], keys);

    let keys = standard_but(&[("chat_key", "C")]);
    set_keys(&service, &someone, &keys).await;
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["keys"], keys);
    assert_eq!(welcome["push_to_talk"], true);
}

#[tokio::test]
async fn only_signed_in_users_can_change_their_keys() {
    let service = Service::start("keys_signed_out", "").await;
    for cookie in ["", "__Host-sign_in=made-up"] {
        let response = set_keys(&service, cookie, &standard()).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
