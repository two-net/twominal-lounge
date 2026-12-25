//! Runs the service inside a test, and talks to it as a browser does.

#![allow(dead_code, reason = "not every test needs everything here")]

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use toasty::Db;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Message, handshake};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use twominal_lounge::admins::Admins;
use twominal_lounge::config::Config;
use twominal_lounge::models::User;
use twominal_lounge::voice::Voice;
use twominal_lounge::{database, web};

use crate::support::TestDatabase;

pub const PASSWORD: &str = "correct horse battery staple";

pub type LiveConnection = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Service {
    pub address: SocketAddr,
    /// Where apps send voice.
    pub voice: SocketAddr,
    pub database: TestDatabase,
    /// A way to the database that does not go through the service.
    pub db: Db,
    /// Tells the service whether it is up.
    pub report: watch::Sender<bool>,
    settings: String,
    task: JoinHandle<()>,
}

impl Service {
    /// Starts the service on a free port, with a database of its own and with
    /// `settings` in its config file.
    pub async fn start(test: &str, settings: &str) -> Self {
        Self::on(TestDatabase::new(test).await, settings.to_owned()).await
    }

    /// The same, but apps send voice to the address that this computer has in its network. Firefox
    /// does not send any to 127.0.0.1.
    pub async fn start_in_network(test: &str) -> Self {
        let database = TestDatabase::new(test).await;
        let mut config = Config::parse(&database.config()).unwrap();
        config.voice.address = None;
        Self::run(database, config, String::new()).await
    }

    async fn on(database: TestDatabase, settings: String) -> Self {
        let config = Config::parse(&format!("{}{settings}", database.config())).unwrap();
        Self::run(database, config, settings).await
    }

    async fn run(database: TestDatabase, config: Config, settings: String) -> Self {
        let db = database::open(&config.database).await.unwrap();
        let admins = Admins::find(&db, &config.admins).await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let voice = Voice::reserve(&config).await.unwrap();
        let voice_address = voice.address();
        let (report, is_up) = watch::channel(true);
        let task = tokio::spawn({
            let db = db.clone();
            let relay = voice.commands();
            async move {
                tokio::select! {
                    result = web::serve(listener, &config, db, admins, is_up, relay) => result.unwrap(),
                    never = voice.run() => never,
                }
            }
        });
        Self {
            address,
            voice: voice_address,
            database,
            db,
            report,
            settings,
            task,
        }
    }

    /// Stops the service and starts it again with the same database.
    pub async fn restart(self) -> Self {
        let settings = self.settings.clone();
        self.restart_with(&settings).await
    }

    /// The same with other settings in the config file. Admins need this, because they have to sign
    /// up before they are in the list.
    pub async fn restart_with(self, settings: &str) -> Self {
        self.task.abort();
        Self::on(self.database, settings.to_owned()).await
    }

    pub async fn get(&self, path: &str) -> Response {
        let address = self.address;
        reqwest::get(format!("http://{address}{path}"))
            .await
            .unwrap()
    }

    pub async fn post(&self, path: &str, headers: &[(&str, &str)], body: String) -> Response {
        let mut request = Client::new().post(format!("http://{}{path}", self.address));
        for &(name, value) in headers {
            request = request.header(name, value);
        }
        request.body(body).send().await.unwrap()
    }

    pub async fn sign_up(&self, username: &str, password: &str) -> Response {
        self.sign_up_from("198.51.100.1", username, password).await
    }

    /// Signs up from a network address, as the https proxy reports it.
    pub async fn sign_up_from(&self, network: &str, username: &str, password: &str) -> Response {
        let headers = [
            ("content-type", "application/json"),
            ("x-forwarded-for", network),
        ];
        let body = json!({ "username": username, "password": password });
        self.post("/sign-up", &headers, body.to_string()).await
    }

    pub async fn sign_in(&self, username: &str, password: &str) -> Response {
        let headers = [
            ("content-type", "application/json"),
            (
                "user-agent",
                "Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0",
            ),
        ];
        let body = json!({ "username": username, "password": password });
        self.post("/sign-in", &headers, body.to_string()).await
    }

    /// Creates an account that can enter the lounge, and returns the cookie of the
    /// device.
    pub async fn new_user(&self, username: &str) -> String {
        self.new_user_with_code(username).await.0
    }

    /// Creates an account that can enter the lounge, and returns the cookie of the
    /// device and the recovery code.
    pub async fn new_user_with_code(&self, username: &str) -> (String, String) {
        let response = self.sign_up(username, PASSWORD).await;
        let cookie = cookie(&response);
        let chosen = self.change_appearance(&cookie, &appearance()).await;
        assert_eq!(chosen.status(), StatusCode::NO_CONTENT);
        (cookie, recovery_code(response).await.unwrap())
    }

    /// Changes how the user of a device appears to others.
    pub async fn change_appearance(&self, cookie: &str, appearance: &Value) -> Response {
        let headers = [("content-type", "application/json"), ("cookie", cookie)];
        self.post("/appearance", &headers, appearance.to_string())
            .await
    }

    /// Sets a new password with a recovery code.
    pub async fn recover(&self, username: &str, code: &str, new_password: &str) -> Response {
        let headers = [("content-type", "application/json")];
        let body = json!({
            "username": username,
            "recovery_code": code,
            "password": new_password,
        });
        self.post("/recover", &headers, body.to_string()).await
    }

    pub async fn sign_out(&self, cookie: &str) -> Response {
        let headers = [("cookie", cookie)];
        self.post("/sign-out", &headers, String::new()).await
    }

    /// Deletes the account that a device is signed in to.
    pub async fn delete_account(&self, cookie: &str, password: &str) -> Response {
        let headers = [("content-type", "application/json"), ("cookie", cookie)];
        let body = json!({ "password": password });
        self.post("/delete-account", &headers, body.to_string())
            .await
    }

    /// Opens a live connection, and returns the answer to the request too.
    pub async fn connect(&self, cookie: &str) -> (LiveConnection, handshake::client::Response) {
        let url = format!("ws://{}/live", self.address);
        let mut request = url.into_client_request().unwrap();
        let headers = request.headers_mut();
        headers.insert("cookie", cookie.parse().unwrap());
        connect_async(request).await.unwrap()
    }

    /// The name that a device is signed in with, if it is. Enters the lounge to
    /// find out, which ends the visit that the account has.
    pub async fn who_is(&self, cookie: &str) -> Option<String> {
        let (mut connection, _) = self.connect(cookie).await;
        let message = next(&mut connection).await;
        match message["type"].as_str().unwrap() {
            "welcome" => Some(message["username"].as_str().unwrap().to_owned()),
            "signed_out" => {
                assert_ends(&mut connection).await;
                None
            }
            other => panic!("unexpected message: {other}"),
        }
    }
}

/// How long a step takes.
const STEP: Duration = Duration::from_millis(200);

/// The starting value of `combat.cooldown_ms`.
pub const COOLDOWN: Duration = Duration::from_millis(500);

/// Someone in the lounge.
pub struct Fighter {
    pub username: String,
    pub cookie: String,
    pub connection: LiveConnection,
    /// Everyone in the lounge when they entered.
    pub people: Vec<Value>,
    pub x: i64,
    pub y: i64,
}

impl Fighter {
    pub async fn new(service: &Service, username: &str) -> Self {
        let cookie = service.new_user(username).await;
        Self::enter(service, username, cookie).await
    }

    pub async fn enter(service: &Service, username: &str, cookie: String) -> Self {
        let (mut connection, _) = service.connect(&cookie).await;
        let welcome = next_of_any_kind(&mut connection).await;
        assert_eq!(welcome["type"], "welcome");
        let people = welcome["people"].as_array().unwrap().clone();
        let user = people.iter().find(|one| one["username"] == username);
        let [x, y] = ["x", "y"].map(|key| user.unwrap()[key].as_i64().unwrap());
        Self {
            username: username.to_owned(),
            cookie,
            connection,
            people,
            x,
            y,
        }
    }

    pub async fn send(&mut self, message: Value) {
        let message = Message::text(message.to_string());
        self.connection.send(message).await.unwrap();
    }

    /// The next message of a type.
    pub async fn next(&mut self, kind: &str) -> Value {
        loop {
            let message = next_of_any_kind(&mut self.connection).await;
            if message["type"] == kind {
                return message;
            }
        }
    }

    /// Asks to begin a step, or to turn.
    pub async fn ask_to_walk(&mut self, x: i64, y: i64, facing: &str, put_backs: u32) {
        let step =
            json!({ "type": "move", "x": x, "y": y, "facing": facing, "put_backs": put_backs });
        self.send(step).await;
    }

    pub async fn walk(&mut self, x: i64, y: i64, facing: &str) {
        self.ask_to_walk(x, y, facing, 0).await;
        let username = self.username.clone();
        while self.next("moved").await["username"] != username {}
        (self.x, self.y) = (x, y);
        sleep(STEP).await;
    }

    /// Attacks, and returns what everyone is told about it.
    pub async fn attack(&mut self) -> Value {
        self.send(json!({ "type": "attack" })).await;
        loop {
            let attacked = self.next("attacked").await;
            if attacked["username"] == self.username {
                return attacked["hit"].clone();
            }
        }
    }

    /// Attacks someone as fast as possible until they are knocked out, and returns how many hits
    /// that takes.
    pub async fn knock_out(&mut self, username: &str) -> usize {
        let mut count = 0;
        loop {
            let ready = Instant::now() + COOLDOWN;
            let hit = self.attack().await;
            assert_eq!(hit["username"], username, "{hit}");
            count += 1;
            if hit["health"] == 0.0 {
                return count;
            }
            sleep_until(ready).await;
        }
    }
}

/// The total EXP of every account, as the database has it, in the order of their names.
pub async fn exp(service: &mut Service) -> Vec<u64> {
    let mut users = User::all().exec(&mut service.db).await.unwrap();
    users.sort_by(|one, other| one.username.cmp(&other.username));
    users.into_iter().map(|user| user.total_exp).collect()
}

/// How new users appear in tests, as the app sends it.
pub fn appearance() -> Value {
    json!({
        "look": {
            "skin": "tan",
            "hair": "bob",
            "hair_color": "pink",
            "outfit": "hoodie",
            "outfit_color": "blue",
        },
        "pet": null,
    })
}

/// The cookie that a device gets when it is signed in, as it sends it back.
pub fn cookie(response: &Response) -> String {
    assert!(response.status().is_success(), "{}", response.status());
    let cookie = response.headers()["set-cookie"].to_str().unwrap();
    cookie.split_once(';').unwrap().0.to_owned()
}

/// The recovery code that a device is told to show, if there is one.
pub async fn recovery_code(response: Response) -> Option<String> {
    assert_eq!(response.status(), StatusCode::OK);
    // Or the device could keep a copy.
    assert_eq!(response.headers()["cache-control"], "no-store");
    let body: Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    // Nothing else is there, apart from the theme.
    let code = body.get("recovery_code");
    let expected = 1 + usize::from(code.is_some());
    assert!(body["theme"].is_string(), "{body}");
    assert_eq!(body.as_object().unwrap().len(), expected, "{body}");
    code.map(|code| code.as_str().unwrap().to_owned())
}

/// The next message from the service, apart from news about people.
pub async fn next(connection: &mut LiveConnection) -> Value {
    loop {
        let message = next_of_any_kind(connection).await;
        if !is_news(&message) {
            return message;
        }
    }
}

/// Whether a message is only about someone who enters, changes, moves, plays an emote,
/// attacks, gets EXP or leaves, about a pet, about a door, or about who can hear each other.
pub fn is_news(message: &Value) -> bool {
    let news = [
        "person",
        "moved",
        "emoted",
        "pet_happy",
        "attacked",
        "leveled_up",
        "progress",
        "left",
        "door",
        "connected",
    ];
    news.contains(&message["type"].as_str().unwrap())
}

/// The next message from the service, apart from those about voice. They depend on who is
/// nearby, which most tests are not about.
pub async fn next_of_any_kind(connection: &mut LiveConnection) -> Value {
    loop {
        let message = next_with_voice(connection).await;
        if message["type"] != "connected" {
            return message;
        }
    }
}

/// The next message from the service, whatever it is about.
pub async fn next_with_voice(connection: &mut LiveConnection) -> Value {
    let read = async {
        loop {
            if let Message::Text(text) = connection.next().await.unwrap().unwrap() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    };
    timeout(Duration::from_secs(5), read).await.unwrap()
}

/// Checks that the service ends the connection without another message.
pub async fn assert_ends(connection: &mut LiveConnection) {
    let ends = async {
        while let Some(Ok(message)) = connection.next().await {
            assert!(!message.is_text(), "{message}");
        }
    };
    timeout(Duration::from_secs(5), ends).await.unwrap();
}
