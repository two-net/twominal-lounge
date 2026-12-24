//! Changes push to talk as an app does, with a real database.

mod service;
mod support;

use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use service::{PASSWORD, Service, cookie, next};

async fn set_push_to_talk(service: &Service, cookie: &str, is_on: bool) -> Response {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let body = json!({ "is_on": is_on }).to_string();
    service.post("/push-to-talk", &headers, body).await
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
    assert_eq!(enter(&service, &laptop).await["push_to_talk"], false);

    let response = set_push_to_talk(&service, &laptop, true).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    assert_eq!(enter(&service, &desktop).await["push_to_talk"], true);
    let service = service.restart().await;
    assert_eq!(enter(&service, &laptop).await["push_to_talk"], true);
    assert_eq!(enter(&service, &other).await["push_to_talk"], false);

    let response = set_push_to_talk(&service, &laptop, false).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &laptop).await["push_to_talk"], false);
}

#[tokio::test]
async fn push_to_talk_and_do_not_disturb_do_not_undo_each_other() {
    let service = Service::start("talk_and_disturb", "").await;
    let someone = service.new_user("someone").await;
    let headers = [
        ("content-type", "application/json"),
        ("cookie", someone.as_str()),
    ];

    let response = set_push_to_talk(&service, &someone, true).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let body = json!({ "is_on": true }).to_string();
    let response = service.post("/do-not-disturb", &headers, body).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["push_to_talk"], true);
    assert_eq!(welcome["people"][0]["status"], "do_not_disturb");

    let response = set_push_to_talk(&service, &someone, false).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["push_to_talk"], false);
    assert_eq!(welcome["people"][0]["status"], "do_not_disturb");
}

#[tokio::test]
async fn only_signed_in_users_can_change_push_to_talk() {
    let service = Service::start("talk_signed_out", "").await;
    for cookie in ["", "__Host-sign_in=made-up"] {
        let response = set_push_to_talk(&service, cookie, true).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
