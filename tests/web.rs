//! Talks to the service as a browser does.

mod service;
mod support;

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Response, StatusCode};
use service::{LiveConnection, PASSWORD, Service, assert_ends, cookie, is_news, next};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

/// Every setting that apps get has a value that is not the starting value, and
/// there is one that they must not get.
const CONFIG: &str = "
    voice.full_volume_tiles = 4
    voice.range_tiles = 7.5
    voice.max_people = 12
    share.fade_seconds = 2
    combat.cooldown_ms = 600
    pvp.protect_seconds = 0
    admins = ['private_admin']
";

fn header<'a>(response: &'a Response, name: &str) -> &'a str {
    response.headers()[name].to_str().unwrap()
}

#[tokio::test]
async fn the_address_opens_the_web_app() {
    let service = Service::start("web_app", CONFIG).await;

    // The second one is for the desktop app.
    for (path, title) in [
        ("/", "<title>Twominal Lounge</title>"),
        (
            "/overlay.html",
            "<title>Twominal Lounge – cursors and lines</title>",
        ),
    ] {
        let page = service.get(path).await;
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(header(&page, "content-type"), "text/html");
        // Or a reload could bring back an old version.
        assert_eq!(header(&page, "cache-control"), "no-cache");
        let page = page.text().await.unwrap();
        assert!(page.contains(title), "{page}");

        for (before, content_type) in [
            ("src=\"/assets/", "text/javascript"),
            ("rel=\"stylesheet\" crossorigin href=\"/assets/", "text/css"),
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
        r#"{"type":"welcome","username":"Someone","is_admin":false,"settings":{"voice":{"full_volume_tiles":4.0,"range_tiles":7.5,"max_people":12,"slots":11},"share":{"fade_seconds":2.0},"combat":{"cooldown_ms":600}},"push_to_talk":false,"keys":{"walk_up_key":"W","walk_left_key":"A","walk_down_key":"S","walk_right_key":"D","attack_key":"F","interact_key":"E","wave_key":"1","clap_key":"2","laugh_key":"3","dance_key":"4","cheer_key":"5","cry_key":"6","chat_key":"T","mute_key":"M","push_to_talk_key":"V"},"theme":"system","reduced_motion":"system","volumes":{"voice":100,"effects":50},"progress":{"level":1,"total_exp":0,"exp":0,"needed":100},"pets":[],"blocked":[],"muted_until":null,"people":[{"username":"Someone","look":{"skin":"tan","hair":"bob","hair_color":"pink","outfit":"hoodie","outfit_color":"blue"},"pet":null,"level":1,"status":"available","health":1.0,"recovers_in_ms":0,"protected_ms":0,"x":26,"y":34,"facing":"down"}],"doors":[],"dummies":[]}"#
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

/// Firefox shows nothing of the last message otherwise.
#[tokio::test]
async fn the_service_waits_for_the_answer_before_it_hangs_up() {
    let service = Service::start("goodbye", CONFIG).await;
    // Libraries answer by themselves, so this does without one.
    let mut connection = TcpStream::connect(service.address).await.unwrap();
    let request = "GET /live HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\n\
        Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
        Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    connection.write_all(request.as_bytes()).await.unwrap();

    let mut received = Vec::new();
    let read = connection.read_to_end(&mut received);
    let is_open = timeout(Duration::from_millis(500), read).await.is_err();
    let text = String::from_utf8_lossy(&received);
    assert!(text.contains(r#"{"type":"signed_out"}"#), "{text}");
    assert!(is_open);

    // An empty closing message, as every app has to encode it.
    let answer = [0x88, 0x80, 0, 0, 0, 0];
    connection.write_all(&answer).await.unwrap();
    let read = connection.read_to_end(&mut received);
    timeout(Duration::from_secs(2), read)
        .await
        .unwrap()
        .unwrap();
}

/// Checks that the service still answers, and that it had nothing to say before,
/// apart from news about people.
async fn assert_undisturbed(connection: &mut LiveConnection) {
    let ping = Message::Ping("still here".into());
    connection.send(ping).await.unwrap();
    loop {
        match connection.next().await.unwrap().unwrap() {
            Message::Pong(_) => return,
            Message::Ping(_) => {}
            Message::Text(text) if is_news(&serde_json::from_str(&text).unwrap()) => {}
            other => panic!("unexpected message: {other}"),
        }
    }
}

#[tokio::test]
async fn an_account_is_in_the_lounge_from_one_device_at_a_time() {
    let service = Service::start("one_device", "").await;
    let laptop = service.new_user("someone").await;
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    let other = service.new_user("other").await;
    let (mut on_other, _) = service.connect(&other).await;
    assert_eq!(next(&mut on_other).await["type"], "welcome");
    let (mut last, _) = service.connect(&laptop).await;
    assert_eq!(next(&mut last).await["type"], "welcome");

    // The device that has to leave stays signed in, so it can come back. Two
    // tabs of one browser count as two devices.
    for device in [&desktop, &laptop, &laptop] {
        let (mut connection, _) = service.connect(device).await;
        assert_eq!(next(&mut connection).await["type"], "welcome");
        assert_eq!(next(&mut last).await["type"], "entered_elsewhere");
        assert_ends(&mut last).await;
        assert_undisturbed(&mut connection).await;
        last = connection;
    }
    assert_undisturbed(&mut on_other).await;
}

#[tokio::test]
async fn a_message_that_is_too_long_ends_the_connection() {
    let service = Service::start("long_message", CONFIG).await;
    let cookie = service.new_user("someone").await;
    let (mut connection, _) = service.connect(&cookie).await;
    next(&mut connection).await;

    // An offer of a connection for voice, video and shares has parts for each of the 11 slots.
    let max_bytes = 8 * 1024 + 11 * 6 * 1024;
    connection
        .send(Message::text("x".repeat(max_bytes)))
        .await
        .unwrap();
    connection
        .send(Message::Ping("still here".into()))
        .await
        .unwrap();
    while connection.next().await.unwrap().unwrap() != Message::Pong("still here".into()) {}

    connection
        .send(Message::text("x".repeat(max_bytes + 1)))
        .await
        .unwrap();
    assert_ends(&mut connection).await;
}
