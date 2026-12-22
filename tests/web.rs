//! Talks to the service as a browser does.

mod service;
mod support;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Response, StatusCode};
use service::{Service, assert_ends, next};
use tokio_tungstenite::tungstenite::Message;

/// Every setting that apps get has a value that is not the starting value, and
/// there is one that they must not get.
const CONFIG: &str = "
    voice.full_volume_tiles = 4
    voice.range_tiles = 7.5
    share.fade_seconds = 2
    admins = ['private_admin']
";

fn header<'a>(response: &'a Response, name: &str) -> &'a str {
    response.headers()[name].to_str().unwrap()
}

#[tokio::test]
async fn the_address_opens_the_web_app() {
    let service = Service::start("web_app", CONFIG).await;

    let page = service.get("/").await;
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(header(&page, "content-type"), "text/html");
    // Or a reload could bring back an old version.
    assert_eq!(header(&page, "cache-control"), "no-cache");
    let page = page.text().await.unwrap();
    assert!(page.contains("<title>Twominal Lounge</title>"), "{page}");

    for (before, content_type) in [
        ("src=\"/assets/", "text/javascript"),
        ("href=\"/assets/", "text/css"),
    ] {
        let (_, rest) = page.split_once(before).expect(before);
        let (name, _) = rest.split_once('"').unwrap();
        let file = service.get(&format!("/assets/{name}")).await;
        assert_eq!(file.status(), StatusCode::OK, "{name}");
        assert_eq!(header(&file, "content-type"), content_type);
        assert!(header(&file, "cache-control").contains("immutable"));
        assert!(!file.text().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_unknown_address_is_not_found() {
    let service = Service::start("unknown", CONFIG).await;
    for path in ["/nothing", "/assets/nothing.js", "/../Cargo.toml"] {
        let response = service.get(path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn the_monitor_is_told_whether_the_service_is_up() {
    let service = Service::start("monitor", CONFIG).await;
    for (state, status) in [
        (true, StatusCode::OK),
        (false, StatusCode::SERVICE_UNAVAILABLE),
        (true, StatusCode::OK),
    ] {
        service.report.send_replace(state);
        let response = service.get("/health").await;
        assert_eq!(response.status(), status);
        // Or the monitor could be told about a state that is long gone.
        assert_eq!(header(&response, "cache-control"), "no-store");
    }
}

#[tokio::test]
async fn the_live_connection_starts_with_the_settings_for_apps_and_no_secret() {
    let service = Service::start("welcome", CONFIG).await;
    let cookie = service.new_user("Someone").await;
    let (mut connection, _) = service.connect(&cookie).await;
    let welcome = connection.next().await.unwrap().unwrap();
    // This is everything that apps are told. Add a setting here only if every
    // user may know it.
    assert_eq!(
        welcome.to_text().unwrap(),
        r#"{"type":"welcome","username":"Someone","settings":{"voice":{"full_volume_tiles":4.0,"range_tiles":7.5},"share":{"fade_seconds":2.0}}}"#
    );
}

#[tokio::test]
async fn a_device_that_is_not_signed_in_learns_only_that() {
    let service = Service::start("signed_out", CONFIG).await;
    for cookie in ["", "__Host-sign_in=", "__Host-sign_in=made-up"] {
        let (mut connection, response) = service.connect(cookie).await;
        assert!(!response.headers().contains_key("set-cookie"));
        let message = connection.next().await.unwrap().unwrap();
        assert_eq!(message.to_text().unwrap(), r#"{"type":"signed_out"}"#);
        assert_ends(&mut connection).await;
    }
}

#[tokio::test]
async fn a_message_that_is_too_long_ends_the_connection() {
    let service = Service::start("long_message", CONFIG).await;
    let cookie = service.new_user("someone").await;
    let (mut connection, _) = service.connect(&cookie).await;
    next(&mut connection).await;

    connection
        .send(Message::text("x".repeat(4 * 1024)))
        .await
        .unwrap();
    connection
        .send(Message::Ping("still here".into()))
        .await
        .unwrap();
    while connection.next().await.unwrap().unwrap() != Message::Pong("still here".into()) {}

    connection
        .send(Message::text("x".repeat(4 * 1024 + 1)))
        .await
        .unwrap();
    assert_ends(&mut connection).await;
}
