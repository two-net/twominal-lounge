//! How devices sign up, sign in and sign out, how people get back in to an
//! account after they lost its password, and how they delete it.
//!
//! A device keeps its token in a cookie that scripts cannot read, and that the
//! browser never sends along when another site makes the request. This protects
//! the live connection too.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::header::{CACHE_CONTROL, COOKIE, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::accounts::{Accounts, RecoveryCode, Refusal, SignedIn, Token};
use crate::database::reason;
use crate::models::Theme;

/// Browsers accept a name with this prefix only from this exact address, over
/// https.
const COOKIE_NAME: &str = "__Host-sign_in";

/// 400 days, the longest that browsers keep a cookie. It starts again each time
/// the app connects. When a sign-in expires is up to the service, not to this.
const COOKIE_SECONDS: u32 = 400 * 24 * 60 * 60;

const FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// Cannot be printed, because of the password.
#[derive(Deserialize)]
pub struct Credentials {
    username: String,
    password: String,
}

/// Cannot be printed, because of the code and the password.
#[derive(Deserialize)]
pub struct Recovery {
    username: String,
    recovery_code: String,
    /// The new one.
    password: String,
}

/// Cannot be printed, because of the password.
#[derive(Deserialize)]
pub struct Deletion {
    password: String,
}

/// The body of the answer to a device that is signed in now.
#[derive(Serialize)]
struct Arrival {
    /// The app shows a few pages before its live connection could tell.
    theme: Theme,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery_code: Option<String>,
}

pub async fn sign_up(
    State(accounts): State<Arc<Accounts>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(Credentials { username, password }): Json<Credentials>,
) -> Response {
    let address = network_address(peer.ip(), &headers);
    let device = device_name(&headers);
    answer(accounts.sign_up(&username, password, address, device).await)
}

pub async fn sign_in(
    State(accounts): State<Arc<Accounts>>,
    headers: HeaderMap,
    Json(Credentials { username, password }): Json<Credentials>,
) -> Response {
    let device = device_name(&headers);
    answer(accounts.sign_in(&username, password, device).await)
}

pub async fn recover(
    State(accounts): State<Arc<Accounts>>,
    headers: HeaderMap,
    Json(recovery): Json<Recovery>,
) -> Response {
    let Recovery {
        username,
        recovery_code,
        password,
    } = recovery;
    let code = RecoveryCode::received(&recovery_code);
    let device = device_name(&headers);
    answer(accounts.recover(&username, code, password, device).await)
}

fn answer(result: Result<SignedIn, Refusal>) -> Response {
    let SignedIn {
        token,
        theme,
        recovery_code,
    } = match result {
        Ok(signed_in) => signed_in,
        Err(refusal) => return refusal.into_response(),
    };
    let arrival = Arrival {
        theme,
        recovery_code: recovery_code.map(|code| code.expose()),
    };
    // No copy may stay on the device, since the code is shown only once.
    let headers = [keep(&token), (CACHE_CONTROL, "no-store".to_owned())];
    (headers, Json(arrival)).into_response()
}

pub async fn sign_out(State(accounts): State<Arc<Accounts>>, headers: HeaderMap) -> Response {
    // Other sites can send people here too, but then the cookie is missing. It
    // must stay on the device in that case.
    let Some(token) = token(&headers) else {
        return StatusCode::NO_CONTENT.into_response();
    };
    match accounts.sign_out(&token).await {
        Ok(()) => (StatusCode::NO_CONTENT, [cookie("", 0)]).into_response(),
        Err(error) => Refusal::from(error).into_response(),
    }
}

/// Deletes the account that the device is signed in to.
pub async fn delete_account(
    State(accounts): State<Arc<Accounts>>,
    headers: HeaderMap,
    Json(Deletion { password }): Json<Deletion>,
) -> Response {
    let Some(token) = token(&headers) else {
        return Refusal::SignedOut.into_response();
    };
    match accounts.delete(&token, password).await {
        Ok(()) => (StatusCode::NO_CONTENT, [cookie("", 0)]).into_response(),
        Err(refusal) => refusal.into_response(),
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::InvalidUsername
            | Self::InvalidPassword
            | Self::InvalidKey
            | Self::KeyTaken
            | Self::InvalidVolume
            | Self::InvalidPetName
            | Self::InvalidMessage
            | Self::InvalidNote
            | Self::InvalidOutcome
            | Self::InvalidLength
            | Self::OwnUsername => StatusCode::UNPROCESSABLE_ENTITY,
            Self::UsernameTaken
            | Self::Blocked
            | Self::NobodyNearby
            | Self::NotInLounge
            | Self::NotHere
            | Self::IsAdmin
            | Self::NoPetName => StatusCode::CONFLICT,
            Self::UnknownUsername
            | Self::UnknownMessage
            | Self::MessageGone
            | Self::AlreadyGone
            | Self::UnknownReport => StatusCode::NOT_FOUND,
            Self::Banned | Self::NotAdmin => StatusCode::FORBIDDEN,
            Self::WrongPassword
            | Self::WrongOwnPassword
            | Self::WrongRecoveryCode
            | Self::SignedOut => StatusCode::UNAUTHORIZED,
            Self::TooManyWrongPasswords
            | Self::TooManyWrongCodes
            | Self::TooManySignUps
            | Self::TooManyMessages
            | Self::TooManyReports => StatusCode::TOO_MANY_REQUESTS,
            Self::Database(error) => {
                tracing::error!(
                    "Cannot read or change an account, a message or a report: {}",
                    reason(error)
                );
                StatusCode::SERVICE_UNAVAILABLE
            }
        };
        (status, self.to_string()).into_response()
    }
}

/// The header that makes a device keep its token, from now on.
pub fn keep(token: &Token) -> (HeaderName, String) {
    cookie(token.expose(), COOKIE_SECONDS)
}

fn cookie(value: &str, seconds: u32) -> (HeaderName, String) {
    let cookie = format!(
        "{COOKIE_NAME}={value}; Path=/; Max-Age={seconds}; Secure; HttpOnly; SameSite=Strict"
    );
    (SET_COOKIE, cookie)
}

/// The token that a device sent along.
pub fn token(headers: &HeaderMap) -> Option<Token> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|&(name, _)| name == COOKIE_NAME)
        .map(|(_, value)| Token::received(value))
}

/// The network address that a sign-up counts for.
///
/// The https proxy connects from its own address, and adds the visitor's to the
/// end of a header. Everything before that comes from the visitor, who can write
/// anything there. So can everyone who reaches the service without the proxy,
/// which is why the header only counts when it comes from a private address.
fn network_address(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    let peer = peer.to_canonical();
    let is_private = match peer {
        IpAddr::V4(peer) => peer.is_loopback() || peer.is_private(),
        IpAddr::V6(peer) => peer.is_loopback() || peer.is_unique_local(),
    };
    let forwarded = || {
        let last = headers.get_all(FORWARDED_FOR).iter().next_back()?;
        let last = last.to_str().ok()?.rsplit(',').next()?;
        last.trim().parse::<IpAddr>().ok()
    };
    let address = is_private.then(forwarded).flatten().unwrap_or(peer);
    match address.to_canonical() {
        // A single home gets this many addresses, so they count as one.
        IpAddr::V6(address) => {
            let network = address.to_bits() >> 64 << 64;
            Ipv6Addr::from_bits(network).into()
        }
        address => address,
    }
}

/// A name that tells a user's devices apart, such as "Firefox on Windows".
fn device_name(headers: &HeaderMap) -> String {
    // Browsers also name others that they are compatible with, so the order
    // matters.
    const BROWSERS: [(&str, &str); 5] = [
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ];
    const SYSTEMS: [(&str, &str); 4] = [
        ("Windows", "Windows"),
        ("Macintosh", "macOS"),
        ("CrOS", "ChromeOS"),
        ("Linux", "Linux"),
    ];

    let agent = headers
        .get(USER_AGENT)
        .and_then(|agent| agent.to_str().ok());
    let agent = agent.unwrap_or_default();
    let find = |names: &[(&str, &'static str)]| {
        let found = names.iter().find(|(part, _)| agent.contains(part));
        found.map(|&(_, name)| name)
    };
    match (find(&BROWSERS), find(&SYSTEMS)) {
        (Some(browser), Some(system)) => format!("{browser} on {system}"),
        (Some(name), None) | (None, Some(name)) => name.to_owned(),
        (None, None) => "Unknown device".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn the_network_address_comes_from_the_proxy_and_nobody_else() {
        let cases: [(&str, &[&str], &str); 13] = [
            // Straight from the internet, whatever the visitor claims
            ("203.0.113.7", &[], "203.0.113.7"),
            ("203.0.113.7", &["198.51.100.1"], "203.0.113.7"),
            // Through a proxy on this computer, or in front of a container
            ("127.0.0.1", &["198.51.100.1"], "198.51.100.1"),
            ("172.18.0.1", &["198.51.100.1"], "198.51.100.1"),
            ("::1", &["198.51.100.1"], "198.51.100.1"),
            ("fd00::1", &["198.51.100.1"], "198.51.100.1"),
            ("::ffff:127.0.0.1", &["::ffff:198.51.100.1"], "198.51.100.1"),
            // The visitor sent the header too
            ("127.0.0.1", &["1.1.1.1, 198.51.100.1"], "198.51.100.1"),
            ("127.0.0.1", &["1.1.1.1", "198.51.100.1"], "198.51.100.1"),
            // The proxy does not tell
            ("127.0.0.1", &[], "127.0.0.1"),
            ("127.0.0.1", &["unknown"], "127.0.0.1"),
            // One home
            ("127.0.0.1", &["2001:db8:1:2:3:4:5:6"], "2001:db8:1:2::"),
            ("2001:db8:1:2:ffff::1", &[], "2001:db8:1:2::"),
        ];
        for (peer, forwarded, expected) in cases {
            let mut headers = HeaderMap::new();
            for value in forwarded {
                headers.append(FORWARDED_FOR, HeaderValue::from_static(value));
            }
            let address = network_address(peer.parse().unwrap(), &headers);
            assert_eq!(address.to_string(), expected, "{peer} {forwarded:?}");
        }
    }

    #[test]
    fn the_token_is_found_among_other_cookies() {
        let find = |cookies: &[&'static str]| {
            let mut headers = HeaderMap::new();
            for cookies in cookies {
                headers.append(COOKIE, HeaderValue::from_static(cookies));
            }
            token(&headers).map(|token| token.expose().to_owned())
        };
        let expected = Some("abc".to_owned());
        assert_eq!(find(&["__Host-sign_in=abc"]), expected);
        assert_eq!(find(&["a=b; __Host-sign_in=abc; c=d"]), expected);
        assert_eq!(find(&["a=b", "__Host-sign_in=abc"]), expected);
        assert_eq!(find(&["sign_in=abc; x__Host-sign_in=abc"]), None);
        assert_eq!(find(&[]), None);
    }

    #[test]
    fn devices_are_named_after_their_browser_and_system() {
        let cases = [
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0",
                "Firefox on Windows",
            ),
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, \
                 like Gecko) Version/18.0 Safari/605.1.15",
                "Safari on macOS",
            ),
            (
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
                 Chrome/140.0.0.0 Safari/537.36",
                "Chrome on Linux",
            ),
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like \
                 Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0",
                "Edge on Windows",
            ),
            ("curl/8.7.1", "Unknown device"),
        ];
        for (agent, expected) in cases {
            let mut headers = HeaderMap::new();
            headers.insert(USER_AGENT, HeaderValue::from_static(agent));
            assert_eq!(device_name(&headers), expected);
        }
        assert_eq!(device_name(&HeaderMap::new()), "Unknown device");
    }
}
