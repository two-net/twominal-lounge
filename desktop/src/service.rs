//! The service that the web app comes from, and whether it is there.
//!
//! The window could just open the web app. But then nobody would know why nothing shows: on macOS,
//! Tauri does not tell when a page fails to load, and on Windows, it says that all is well.

use std::time::Duration;

use reqwest::Client;
use tauri::utils::config::FrontendDist;
use tauri::{AppHandle, Url};
use tokio::time::{Instant, sleep, timeout_at};

/// How long to wait for one answer. The network may be back by the next question.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(4);

/// How long to wait before asking again.
const RETRY_GAP: Duration = Duration::from_millis(500);

/// Where the web app is.
pub fn address(app: &AppHandle) -> Url {
    let build = &app.config().build;
    let address = match &build.frontend_dist {
        _ if tauri::is_dev() => build.dev_url.as_ref(),
        Some(FrontendDist::Url(address)) => Some(address),
        _ => None,
    };
    address
        .expect("tauri.conf.json has the address of the service")
        .clone()
}

/// Asks the service whether it is up, until it says so. Returns whether it did in time.
pub async fn wait(address: Url, deadline: Instant) -> bool {
    // There has to be one for https. The updater uses the same one, but only once it asks.
    #[expect(
        deprecated,
        reason = "the other one takes much longer to build, and nothing here is secret"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let Ok(client) = Client::builder().timeout(ANSWER_TIMEOUT).build() else {
        return false;
    };
    let Ok(health) = address.join("/health") else {
        return false;
    };
    let answer = async {
        while !is_up(&client, &health).await {
            sleep(RETRY_GAP).await;
        }
    };
    timeout_at(deadline, answer).await.is_ok()
}

/// While the service restarts, the proxy in front of it still answers, but with an error.
async fn is_up(client: &Client, health: &Url) -> bool {
    let answer = client.get(health.clone()).send().await;
    answer.is_ok_and(|answer| answer.status().is_success())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use tauri::async_runtime::block_on;

    use super::*;

    /// Answers each request with the next of these, and then with nothing any more.
    fn service(answers: &'static [&'static str]) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for answer in answers {
                let (mut connection, _) = listener.accept().unwrap();
                let mut request = [0; 1024];
                let length = connection.read(&mut request).unwrap();
                assert!(request[..length].starts_with(b"GET /health HTTP/1.1\r\n"));
                let headers = "content-length: 0\r\nconnection: close";
                write!(connection, "HTTP/1.1 {answer}\r\n{headers}\r\n\r\n").unwrap();
            }
        });
        address.parse().unwrap()
    }

    /// Returns whether the service was there, and how many milliseconds that took.
    fn wait_for(address: Url, patience_ms: u64) -> (bool, u128) {
        block_on(async {
            let start = Instant::now();
            let is_there = wait(address, start + Duration::from_millis(patience_ms)).await;
            (is_there, start.elapsed().as_millis())
        })
    }

    #[test]
    fn a_service_that_is_up_is_there_at_once() {
        let (is_there, ms) = wait_for(service(&["200 OK"]), 5_000);
        assert!(is_there);
        assert!(ms < 500, "{ms}");
    }

    #[test]
    fn a_service_that_restarts_is_there_as_soon_as_it_is_up() {
        let answers = &["502 Bad Gateway", "503 Service Unavailable", "200 OK"];
        let (is_there, ms) = wait_for(service(answers), 5_000);
        assert!(is_there);
        assert!((1_000..2_000).contains(&ms), "{ms}");
    }

    #[test]
    fn a_service_that_cannot_be_reached_is_not_there_after_the_deadline() {
        // The system lets this one connect, but nobody ever answers.
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let silent_address = format!("http://{}", silent.local_addr().unwrap());
        let gone = service(&[]);
        for address in [silent_address.parse().unwrap(), gone] {
            let (is_there, ms) = wait_for(address, 1_200);
            assert!(!is_there);
            assert!((1_200..1_700).contains(&ms), "{ms}");
        }
    }
}
