//! The network port, and what the service answers on it: the web app, signing in,
//! the live connection, the chat, reports, what admins do and whether it is up.
//!
//! The service speaks plain http. The hosting in front of it provides the https
//! address, which encrypts the web app and the live connection alike (SEC-1).

use std::error::Error;
use std::fmt::{self, Display};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use rust_embed::Embed;
use toasty::Db;
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;
use tokio::time::timeout;

use crate::accounts::Accounts;
use crate::admins::{self, Admins, Desk};
use crate::chat::{self, Chat};
use crate::config::{self, Config};
use crate::database::reason;
use crate::live::{self, Live};
use crate::models::Theme;
use crate::relay::Command;
use crate::reports::{self, Reports};
use crate::{health, sign_in, training};

/// Connections that can wait until the service accepts them.
const BACKLOG: u32 = 1024;

/// Enough for any password that a person or a password manager comes up with.
const MAX_BODY_BYTES: usize = 64 * 1024;

/// How long the page waits for the theme of the account. Without it, the page still opens, in the
/// theme that the device remembers.
const THEME_TIMEOUT: Duration = Duration::from_secs(1);

/// The files of the web app, which `build.rs` puts together.
#[derive(Embed)]
#[folder = "$OUT_DIR/web"]
struct WebApp;

/// The configured port, reserved for this program.
///
/// Reserving it is a step of its own, so that a second copy of the program
/// stops before it touches the database (ARC-4), and yet nobody can connect
/// until the database is ready (DB-3).
pub struct Port {
    address: SocketAddr,
    socket: TcpSocket,
}

impl Port {
    pub fn reserve(config: &config::Server) -> Result<Self, PortError> {
        let address = SocketAddr::new(config.address, config.port);
        let reserve = || {
            let socket = match address {
                SocketAddr::V4(_) => TcpSocket::new_v4()?,
                SocketAddr::V6(_) => TcpSocket::new_v6()?,
            };
            // Without this, Linux and macOS refuse the port for a while after
            // a restart. On Windows, it would let two programs share the port.
            #[cfg(unix)]
            socket.set_reuseaddr(true)?;
            socket.bind(address)?;
            Ok(socket)
        };
        match reserve() {
            Ok(socket) => Ok(Self { address, socket }),
            Err(error) => Err(PortError::new(address, &error)),
        }
    }

    /// Lets people connect.
    pub fn open(self) -> Result<TcpListener, PortError> {
        self.socket
            .listen(BACKLOG)
            .map_err(|error| PortError::new(self.address, &error))
    }
}

/// Why the port could not be used, ready to show to the operator.
#[derive(Debug)]
pub struct PortError(String);

impl PortError {
    fn new(address: SocketAddr, error: &io::Error) -> Self {
        Self(format!(
            "Cannot listen on {}, port {}: {error}. These are `server.address` and `server.port` \
             in the config file",
            address.ip(),
            address.port()
        ))
    }
}

impl Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for PortError {}

/// Answers everyone who connects, and saves the EXP that they get, for as long as the service
/// runs. The relay is told whose voice, video and share to pass on.
pub async fn serve(
    listener: TcpListener,
    config: &Config,
    db: Db,
    admins: Admins,
    is_up: watch::Receiver<bool>,
    relay: UnboundedSender<Command>,
) -> io::Result<()> {
    let accounts = Arc::new(Accounts::new(db.clone(), config, admins));
    let live = Live::new(accounts.clone(), config, relay);
    let visits = live.visits();
    let router = router(config, db.clone(), is_up, accounts, live);
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    tokio::select! {
        result = axum::serve(listener, service).into_future() => result,
        never = training::run(db, visits) => never,
    }
}

fn router(
    config: &Config,
    db: Db,
    is_up: watch::Receiver<bool>,
    accounts: Arc<Accounts>,
    live: Live,
) -> Router {
    let chat = Arc::new(Chat::new(
        db.clone(),
        accounts.clone(),
        live.visits(),
        config,
    ));
    let reports = Arc::new(Reports::new(db.clone(), accounts.clone(), chat.clone()));
    let desk = Desk::new(db, accounts.clone(), chat.clone(), live.clone());
    let desk = Router::new()
        .route("/reports", post(admins::reports))
        .route("/outcome", post(admins::close))
        .route("/person", post(admins::look_up))
        .route("/delete-message", post(admins::delete_message))
        .route("/clear-pet-name", post(admins::clear_pet_name))
        .route("/mute", post(admins::mute))
        .route("/ban", post(admins::ban))
        .route("/remove", post(admins::remove))
        .with_state(Arc::new(desk));
    let chat = Router::new()
        .route("/send", post(chat::send))
        .route("/history", post(chat::history))
        .route("/conversations", post(chat::conversations))
        .route("/read", post(chat::mark_read))
        .route("/delete", post(chat::delete))
        .with_state(chat);
    Router::new()
        .route("/health", get(health::answer).with_state(is_up))
        .route("/live", get(live::connect).with_state(live.clone()))
        .route(
            "/appearance",
            post(live::change_appearance).with_state(live.clone()),
        )
        .route(
            "/do-not-disturb",
            post(live::set_do_not_disturb).with_state(live.clone()),
        )
        .route("/block", post(live::set_block).with_state(live.clone()))
        .route(
            "/push-to-talk",
            post(live::set_push_to_talk).with_state(live.clone()),
        )
        .route("/keys", post(live::set_keys).with_state(live.clone()))
        .route("/theme", post(live::set_theme).with_state(live.clone()))
        .route(
            "/reduced-motion",
            post(live::set_reduced_motion).with_state(live.clone()),
        )
        .route("/volumes", post(live::set_volumes).with_state(live))
        .nest("/chat", chat)
        .route("/report", post(reports::send).with_state(reports))
        .nest("/admin", desk)
        .route("/sign-up", post(sign_in::sign_up))
        .route("/sign-in", post(sign_in::sign_in))
        .route("/sign-out", post(sign_in::sign_out))
        .route("/recover", post(sign_in::recover))
        .route("/delete-account", post(sign_in::delete_account))
        .route("/", get(page))
        .with_state(accounts)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .fallback(get(file))
}

/// Answers with the page of the web app, and tells it the theme of the account. The live
/// connection would be too late for that, because the wrong one would show until then (THM-5).
async fn page(State(accounts): State<Arc<Accounts>>, headers: HeaderMap) -> Response {
    let page = WebApp::get("index.html").expect("the web app has a page");
    let mut page = String::from_utf8_lossy(&page.data).into_owned();
    if let Some(theme) = theme(&accounts, &headers).await {
        // `web/index.html` reads it before anything shows.
        let start = format!("<html data-theme=\"{}\"", theme.name());
        page = page.replacen("<html", &start, 1);
    }
    // As in `file`, or a reload could bring back an old theme too.
    let headers = [(CONTENT_TYPE, "text/html"), (CACHE_CONTROL, "no-cache")];
    (headers, page).into_response()
}

/// The theme of the account that a device is signed in to, if there is one.
async fn theme(accounts: &Accounts, headers: &HeaderMap) -> Option<Theme> {
    let token = sign_in::token(headers)?;
    match timeout(THEME_TIMEOUT, accounts.resume(&token)).await {
        Ok(Ok(user)) => user.map(|user| user.settings.0.theme),
        Ok(Err(error)) => {
            tracing::error!("Cannot look up a theme: {}", reason(&error));
            None
        }
        Err(_) => {
            tracing::error!("Cannot look up a theme: the database takes too long");
            None
        }
    }
}

/// Answers with any other file of the web app.
async fn file(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let Some(file) = WebApp::get(path) else {
        return (StatusCode::NOT_FOUND, "There is nothing at this address").into_response();
    };
    // The names in this folder change with the contents. Everything else has to
    // be checked each time, or a reload could bring back an old version.
    let caching = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let headers = [
        (CONTENT_TYPE, file.metadata.mimetype()),
        (CACHE_CONTROL, caching),
    ];
    (headers, file.data).into_response()
}
