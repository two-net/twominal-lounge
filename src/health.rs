//! Whether the service works, for the monitor that measures its uptime (REL-4).

use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use toasty::Db;
use tokio::sync::watch;
use tokio::time::{MissedTickBehavior, interval, timeout};

use crate::database::reason;

const CHECK_INTERVAL: Duration = Duration::from_secs(15);
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// Keeps `is_up` correct for as long as the service runs, and logs each change.
pub async fn run(mut db: Db, is_up: watch::Sender<bool>) -> ! {
    let mut checks = interval(CHECK_INTERVAL);
    checks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        checks.tick().await;
        let result = check(&mut db).await;
        if !is_up.send_replace(result.is_ok()) {
            if result.is_ok() {
                tracing::info!("The database answers again");
            }
        } else if let Err(reason) = result {
            tracing::error!("The database does not answer: {reason}");
        }
    }
}

/// Asks the database for a sign of life, and tells why there is none.
pub async fn check(db: &mut Db) -> Result<(), String> {
    match timeout(CHECK_TIMEOUT, toasty::sql::statement("SELECT 1").exec(db)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(reason(&error)),
        Err(_) => Err(format!(
            "no answer within {} seconds",
            CHECK_TIMEOUT.as_secs()
        )),
    }
}

/// Answers the monitor. Anyone can ask, so this only tells the result of the
/// last check and never reaches the database itself.
pub async fn answer(State(is_up): State<watch::Receiver<bool>>) -> Response {
    let (status, text) = if *is_up.borrow() {
        (StatusCode::OK, "The lounge is up")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "The lounge is down")
    };
    (status, [(CACHE_CONTROL, "no-store")], text).into_response()
}
