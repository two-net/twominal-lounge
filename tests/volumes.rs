//! Changes the volumes as an app does, with a real database.

mod service;
mod support;

use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use service::{PASSWORD, Service, cookie, next};

async fn set_volumes(service: &Service, cookie: &str, volumes: &Value) -> Response {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let body = volumes.to_string();
    service.post("/volumes", &headers, body).await
}

/// Enters the lounge, and returns what the app is told there.
async fn enter(service: &Service, cookie: &str) -> Value {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next(&mut connection).await;
    assert_eq!(welcome["type"], "welcome", "{welcome}");
    welcome
}

#[tokio::test]
async fn the_volumes_have_a_default_until_the_user_changes_them_for_every_device() {
    let service = Service::start("volumes", "").await;
    let laptop = service.new_user("someone").await;
    let other = service.new_user("other").await;
    let standard = json!({ "voice": 100, "effects": 50 });
    assert_eq!(enter(&service, &laptop).await["volumes"], standard);

    let changed = json!({ "voice": 35, "effects": 100 });
    let response = set_volumes(&service, &laptop, &changed).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    assert_eq!(enter(&service, &desktop).await["volumes"], changed);
    let service = service.restart().await;
    assert_eq!(enter(&service, &laptop).await["volumes"], changed);
    assert_eq!(enter(&service, &other).await["volumes"], standard);

    let silent = json!({ "voice": 0, "effects": 0 });
    let response = set_volumes(&service, &desktop, &silent).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &laptop).await["volumes"], silent);
}

#[tokio::test]
async fn the_volumes_and_the_theme_do_not_undo_each_other() {
    let service = Service::start("volumes_and_theme", "").await;
    let someone = service.new_user("someone").await;
    let headers = [
        ("content-type", "application/json"),
        ("cookie", someone.as_str()),
    ];
    let volumes = json!({ "voice": 20, "effects": 5 });
    set_volumes(&service, &someone, &volumes).await;
    let theme = json!({ "theme": "dark" }).to_string();
    let response = service.post("/theme", &headers, theme).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &someone).await["volumes"], volumes);

    let volumes = json!({ "voice": 75, "effects": 0 });
    set_volumes(&service, &someone, &volumes).await;
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["volumes"], volumes);
    assert_eq!(welcome["theme"], "dark");
}

#[tokio::test]
async fn a_volume_goes_from_0_to_100() {
    let service = Service::start("invalid_volumes", "").await;
    let someone = service.new_user("someone").await;
    for volume in [json!(101), json!(300), json!(-1), json!(0.5), json!("50")] {
        for volumes in [
            json!({ "voice": volume, "effects": 50 }),
            json!({ "voice": 100, "effects": volume }),
        ] {
            let response = set_volumes(&service, &someone, &volumes).await;
            assert_eq!(
                response.status(),
                StatusCode::UNPROCESSABLE_ENTITY,
                "{volumes}"
            );
        }
    }
    let standard = json!({ "voice": 100, "effects": 50 });
    assert_eq!(enter(&service, &someone).await["volumes"], standard);
}

#[tokio::test]
async fn only_signed_in_users_can_change_the_volumes() {
    let service = Service::start("volumes_signed_out", "").await;
    let volumes = json!({ "voice": 100, "effects": 50 });
    for cookie in ["", "__Host-sign_in=made-up"] {
        let response = set_volumes(&service, cookie, &volumes).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
