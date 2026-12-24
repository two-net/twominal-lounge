//! Changes the theme as an app does, with a real database.

mod service;
mod support;

use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use service::{PASSWORD, Service, cookie, next};

async fn set_theme(service: &Service, cookie: &str, theme: &str) -> Response {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let body = json!({ "theme": theme }).to_string();
    service.post("/theme", &headers, body).await
}

/// Enters the lounge, and returns what the app is told there.
async fn enter(service: &Service, cookie: &str) -> Value {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next(&mut connection).await;
    assert_eq!(welcome["type"], "welcome", "{welcome}");
    welcome
}

/// Opens the page, and returns how it starts, up to the theme that the service has put there.
async fn page(service: &Service, cookie: &str) -> String {
    let request = Client::new().get(format!("http://{}/", service.address));
    let response = request.header("cookie", cookie).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/html");
    // Or a reload could bring back an old theme.
    assert_eq!(response.headers()["cache-control"], "no-cache");
    let page = response.text().await.unwrap();
    assert!(page.contains("<title>Twominal Lounge</title>"), "{page}");
    let (start, _) = page.split_once("<head>").unwrap();
    start.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn page_in(theme: &str) -> String {
    format!("<!doctype html> <html data-theme=\"{theme}\" lang=\"en\">")
}

async fn theme_of(response: Response) -> Value {
    let body: Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    body["theme"].clone()
}

#[tokio::test]
async fn the_theme_is_that_of_the_system_until_the_user_chooses_one_for_every_device() {
    let service = Service::start("theme", "").await;
    let laptop = service.new_user("someone").await;
    let other = service.new_user("other").await;
    assert_eq!(enter(&service, &laptop).await["theme"], "system");
    assert_eq!(page(&service, &laptop).await, page_in("system"));

    let response = set_theme(&service, &laptop, "dark").await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = service.sign_in("someone", PASSWORD).await;
    let desktop = cookie(&response);
    assert_eq!(theme_of(response).await, "dark");
    assert_eq!(page(&service, &desktop).await, page_in("dark"));
    assert_eq!(enter(&service, &desktop).await["theme"], "dark");

    let response = set_theme(&service, &desktop, "light").await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let service = service.restart().await;
    assert_eq!(page(&service, &laptop).await, page_in("light"));
    assert_eq!(enter(&service, &laptop).await["theme"], "light");
    assert_eq!(page(&service, &other).await, page_in("system"));
    assert_eq!(enter(&service, &other).await["theme"], "system");

    let response = set_theme(&service, &laptop, "system").await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(page(&service, &laptop).await, page_in("system"));
}

#[tokio::test]
async fn a_device_gets_the_theme_with_every_way_to_sign_in() {
    let service = Service::start("theme_arrival", "").await;
    let response = service.sign_up("new", PASSWORD).await;
    assert_eq!(theme_of(response).await, "system");

    let (device, code) = service.new_user_with_code("someone").await;
    set_theme(&service, &device, "dark").await;
    let response = service.recover("someone", &code, PASSWORD).await;
    assert_eq!(theme_of(response).await, "dark");
}

/// The app then takes the one that the device remembers.
#[tokio::test]
async fn the_page_has_no_theme_for_a_device_that_is_not_signed_in() {
    let service = Service::start("theme_signed_out", "").await;
    let someone = service.new_user("someone").await;
    set_theme(&service, &someone, "dark").await;
    service.sign_out(&someone).await;
    for cookie in ["", "__Host-sign_in=made-up", &someone] {
        let page = page(&service, cookie).await;
        assert_eq!(page, "<!doctype html> <html lang=\"en\">");
    }
}

/// The build can replace `light-dark()` for old browsers, see `web/vite.config.ts`. Then some
/// colors would follow the device, whatever the user has chosen.
#[tokio::test]
async fn every_color_follows_the_chosen_theme() {
    let service = Service::start("theme_colors", "").await;
    let page = service.get("/").await.text().await.unwrap();
    let (_, rest) = page.split_once("href=\"/assets/index-").unwrap();
    let (name, _) = rest.split_once('"').unwrap();
    let styles = service.get(&format!("/assets/index-{name}")).await;
    assert_eq!(styles.headers()["content-type"], "text/css");
    let styles = styles.text().await.unwrap();
    assert!(styles.contains("light-dark("), "{styles}");
    assert!(!styles.contains("prefers-color-scheme"), "{styles}");
}

#[tokio::test]
async fn the_theme_and_push_to_talk_do_not_undo_each_other() {
    let service = Service::start("theme_and_talk", "").await;
    let someone = service.new_user("someone").await;
    let headers = [
        ("content-type", "application/json"),
        ("cookie", someone.as_str()),
    ];
    set_theme(&service, &someone, "dark").await;
    let push_to_talk = json!({ "is_on": true, "key": "B" });
    let response = service
        .post("/push-to-talk", &headers, push_to_talk.to_string())
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(enter(&service, &someone).await["theme"], "dark");

    set_theme(&service, &someone, "light").await;
    let welcome = enter(&service, &someone).await;
    assert_eq!(welcome["theme"], "light");
    assert_eq!(welcome["push_to_talk"], push_to_talk);
}

#[tokio::test]
async fn only_the_three_themes_can_be_chosen() {
    let service = Service::start("theme_unknown", "").await;
    let someone = service.new_user("someone").await;
    for theme in ["", "Dark", "sepia", "\"><script>"] {
        let response = set_theme(&service, &someone, theme).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{theme}"
        );
    }
    assert_eq!(page(&service, &someone).await, page_in("system"));
}

#[tokio::test]
async fn only_signed_in_users_can_change_the_theme() {
    let service = Service::start("theme_nobody", "").await;
    for cookie in ["", "__Host-sign_in=made-up"] {
        let response = set_theme(&service, cookie, "dark").await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
