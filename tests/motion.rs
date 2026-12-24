//! Changes how much moves as an app does, with a real database.

mod service;
mod support;

use reqwest::{Response, StatusCode};
use serde_json::{Value, json};
use service::{PASSWORD, Service, cookie, next};

async fn set_reduced_motion(service: &Service, cookie: &str, choice: &str) -> Response {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let body = json!({ "reduced_motion": choice }).to_string();
    service.post("/reduced-motion", &headers, body).await
}

/// Enters the lounge, and returns what the app is told there.
async fn enter(service: &Service, cookie: &str) -> Value {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next(&mut connection).await;
    assert_eq!(welcome["type"], "welcome", "{welcome}");
    welcome
}

#[tokio::test]
async fn reduced_motion_follows_the_system_until_the_user_sets_it_for_every_device() {
    let service = Service::start("motion", "").await;
    let laptop = service.new_user("someone").await;
    let other = service.new_user("other").await;
    assert_eq!(enter(&service, &laptop).await["reduced_motion"], "system");

    let response = set_reduced_motion(&service, &laptop, "on").await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    assert_eq!(enter(&service, &desktop).await["reduced_motion"], "on");

    let response = set_reduced_motion(&service, &desktop, "off").await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let service = service.restart().await;
    assert_eq!(enter(&service, &laptop).await["reduced_motion"], "off");
    assert_eq!(enter(&service, &other).await["reduced_motion"], "system");

    let response = set_reduced_motion(&service, &laptop, "system").await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &laptop).await["reduced_motion"], "system");
}

#[tokio::test]
async fn reduced_motion_and_the_theme_do_not_undo_each_other() {
    let service = Service::start("motion_and_theme", "").await;
    let someone = service.new_user("someone").await;
    let headers = [
        ("content-type", "application/json"),
        ("cookie", someone.as_str()),
    ];
    set_reduced_motion(&service, &someone, "on").await;
    let theme = json!({ "theme": "dark" }).to_string();
    let response = service.post("/theme", &headers, theme).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &someone).await["reduced_motion"], "on");

    set_reduced_motion(&service, &someone, "off").await;
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["reduced_motion"], "off");
    assert_eq!(welcome["theme"], "dark");
}

#[tokio::test]
async fn only_the_three_choices_are_possible() {
    let service = Service::start("motion_unknown", "").await;
    let someone = service.new_user("someone").await;
    for choice in ["", "On", "true", "less"] {
        let response = set_reduced_motion(&service, &someone, choice).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{choice}"
        );
    }
    assert_eq!(enter(&service, &someone).await["reduced_motion"], "system");
}

#[tokio::test]
async fn only_signed_in_users_can_change_reduced_motion() {
    let service = Service::start("motion_nobody", "").await;
    for cookie in ["", "__Host-sign_in=made-up"] {
        let response = set_reduced_motion(&service, cookie, "on").await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}

/// Styles that ask the device would not know what the user has chosen in the app. Only
/// `web/src/motion.svelte.ts` may ask.
#[tokio::test]
async fn no_style_asks_the_device_about_reduced_motion() {
    let service = Service::start("motion_styles", "").await;
    let page = service.get("/").await.text().await.unwrap();
    let (_, rest) = page.split_once("href=\"/assets/index-").unwrap();
    let (name, _) = rest.split_once('"').unwrap();
    let styles = service.get(&format!("/assets/index-{name}")).await;
    assert_eq!(styles.headers()["content-type"], "text/css");
    let styles = styles.text().await.unwrap();
    assert!(!styles.contains("prefers-reduced-motion"), "{styles}");
}
