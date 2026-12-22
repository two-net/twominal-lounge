//! Changes push to talk as an app does, with a real database.

mod service;
mod support;

use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use service::{PASSWORD, Service, cookie, next};

async fn set_push_to_talk(service: &Service, cookie: &str, push_to_talk: &Value) -> Response {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    service
        .post("/push-to-talk", &headers, push_to_talk.to_string())
        .await
}

/// Enters the lounge, and returns what the app is told there.
async fn enter(service: &Service, cookie: &str) -> Value {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next(&mut connection).await;
    assert_eq!(welcome["type"], "welcome", "{welcome}");
    welcome
}

#[tokio::test]
async fn push_to_talk_is_off_until_the_user_turns_it_on_for_every_device() {
    let service = Service::start("push_to_talk", "").await;
    let laptop = service.new_user("someone").await;
    let other = service.new_user("other").await;
    let standard = json!({ "is_on": false, "key": "V" });
    assert_eq!(enter(&service, &laptop).await["push_to_talk"], standard);

    let changed = json!({ "is_on": true, "key": "ShiftLeft" });
    let response = set_push_to_talk(&service, &laptop, &changed).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    assert_eq!(enter(&service, &desktop).await["push_to_talk"], changed);
    let service = service.restart().await;
    assert_eq!(enter(&service, &laptop).await["push_to_talk"], changed);
    assert_eq!(enter(&service, &other).await["push_to_talk"], standard);

    // The key is still there for the next time.
    let off = json!({ "is_on": false, "key": "ShiftLeft" });
    let response = set_push_to_talk(&service, &laptop, &off).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &laptop).await["push_to_talk"], off);
}

#[tokio::test]
async fn push_to_talk_and_do_not_disturb_do_not_undo_each_other() {
    let service = Service::start("talk_and_disturb", "").await;
    let someone = service.new_user("someone").await;
    let headers = [
        ("content-type", "application/json"),
        ("cookie", someone.as_str()),
    ];
    let push_to_talk = json!({ "is_on": true, "key": "B" });

    let response = set_push_to_talk(&service, &someone, &push_to_talk).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let body = json!({ "is_on": true }).to_string();
    let response = service.post("/do-not-disturb", &headers, body).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["push_to_talk"], push_to_talk);
    assert_eq!(welcome["people"][0]["status"], "do_not_disturb");

    let push_to_talk = json!({ "is_on": false, "key": "V" });
    let response = set_push_to_talk(&service, &someone, &push_to_talk).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["push_to_talk"], push_to_talk);
    assert_eq!(welcome["people"][0]["status"], "do_not_disturb");
}

#[tokio::test]
async fn a_key_has_a_short_and_simple_name() {
    let service = Service::start("invalid_key", "").await;
    let someone = service.new_user("someone").await;
    for key in ["", " ", "Shift Left", "ü", "<b>", &"V".repeat(33)] {
        let push_to_talk = json!({ "is_on": true, "key": key });
        let response = set_push_to_talk(&service, &someone, &push_to_talk).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY, "{key}");
    }
    let standard = json!({ "is_on": false, "key": "V" });
    assert_eq!(enter(&service, &someone).await["push_to_talk"], standard);
}

#[tokio::test]
async fn only_signed_in_users_can_change_push_to_talk() {
    let service = Service::start("talk_signed_out", "").await;
    let push_to_talk = json!({ "is_on": true, "key": "V" });
    for cookie in ["", "__Host-sign_in=made-up"] {
        let response = set_push_to_talk(&service, cookie, &push_to_talk).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
