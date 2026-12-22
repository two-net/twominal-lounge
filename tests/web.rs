//! Talks to the service as a browser does, without a database.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Response, StatusCode};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use twominal_lounge::config::Config;
use twominal_lounge::web;

/// Every setting that apps get, and every database setting, has a value that is
/// easy to find.
const CONFIG: &str = "
    voice.full_volume_tiles = 4
    voice.range_tiles = 7.5
    share.fade_seconds = 2
    database.host = 'private-host'
    database.name = 'private-name'
    database.user = 'private-user'
    database.password = 'private-password'
    admins = ['private_admin']
";

/// Starts the service on a free port.
async fn start() -> SocketAddr {
    let (_, is_up) = watch::channel(true);
    start_with(is_up).await
}

async fn start_with(is_up: watch::Receiver<bool>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let config = Config::parse(CONFIG).unwrap();
    tokio::spawn(async move { web::serve(listener, &config, is_up).await });
    address
}

async fn get(address: SocketAddr, path: &str) -> Response {
    reqwest::get(format!("http://{address}{path}"))
        .await
        .unwrap()
}

fn header<'a>(response: &'a Response, name: &str) -> &'a str {
    response.headers()[name].to_str().unwrap()
}

type LiveConnection = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn connect(address: SocketAddr) -> LiveConnection {
    let (connection, _) = connect_async(format!("ws://{address}/live")).await.unwrap();
    connection
}

#[tokio::test]
async fn the_address_opens_the_web_app() {
    let address = start().await;

    let page = get(address, "/").await;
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
        let file = get(address, &format!("/assets/{name}")).await;
        assert_eq!(file.status(), StatusCode::OK, "{name}");
        assert_eq!(header(&file, "content-type"), content_type);
        assert!(header(&file, "cache-control").contains("immutable"));
        assert!(!file.text().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn an_unknown_address_is_not_found() {
    let address = start().await;
    for path in ["/nothing", "/assets/nothing.js", "/../Cargo.toml"] {
        let response = get(address, path).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn the_monitor_is_told_whether_the_service_is_up() {
    let (report, is_up) = watch::channel(true);
    let address = start_with(is_up).await;
    for (state, status) in [
        (true, StatusCode::OK),
        (false, StatusCode::SERVICE_UNAVAILABLE),
        (true, StatusCode::OK),
    ] {
        report.send_replace(state);
        let response = get(address, "/health").await;
        assert_eq!(response.status(), status);
        // Or the monitor could be told about a state that is long gone.
        assert_eq!(header(&response, "cache-control"), "no-store");
    }
}

#[tokio::test]
async fn the_live_connection_starts_with_the_settings_for_apps_and_no_secret() {
    let mut connection = connect(start().await).await;
    let welcome = connection.next().await.unwrap().unwrap();
    let welcome = welcome.to_text().unwrap();
    // This is everything that apps are told. Add a setting here only if anyone
    // may know it.
    assert_eq!(
        welcome,
        r#"{"type":"welcome","settings":{"voice":{"full_volume_tiles":4.0,"range_tiles":7.5},"share":{"fade_seconds":2.0}}}"#
    );
    assert!(!welcome.contains("private"));
}

#[tokio::test]
async fn a_message_that_is_too_long_ends_the_connection() {
    let mut connection = connect(start().await).await;
    connection.next().await.unwrap().unwrap();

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

    let ends = async { while let Some(Ok(_)) = connection.next().await {} };
    timeout(Duration::from_secs(5), ends).await.unwrap();
}
