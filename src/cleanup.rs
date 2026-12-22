//! The daily clean-up of expired messages and sign-ins (DB-6).

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use toasty::Db;
use tokio::time::{MissedTickBehavior, interval};

use crate::config::Config;
use crate::database::reason;
use crate::models::{Message, SignIn};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Cleans up now and then once a day, for as long as the service runs.
pub async fn run(mut db: Db, config: &Config) -> ! {
    let mut days = interval(DAY);
    days.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        days.tick().await;
        let now = Timestamp::now();
        let result = remove_expired(
            &mut db,
            config.chat.retention_days,
            config.session.days,
            now,
        )
        .await;
        if let Err(error) = result {
            let reason = reason(&error);
            tracing::error!("The daily clean-up failed and runs again tomorrow: {reason}");
        }
    }
}

/// Deletes messages sent more than `message_days` days before `now`, and
/// sign-ins left unused for more than `sign_in_days` days.
pub async fn remove_expired(
    db: &mut Db,
    message_days: u32,
    sign_in_days: u32,
    now: Timestamp,
) -> toasty::Result<()> {
    let oldest_message = days_before(now, message_days);
    Message::filter(Message::fields().sent_at().lt(oldest_message))
        .delete()
        .exec(db)
        .await?;
    let oldest_sign_in = days_before(now, sign_in_days);
    SignIn::filter(SignIn::fields().last_used_at().lt(oldest_sign_in))
        .delete()
        .exec(db)
        .await?;
    Ok(())
}

/// The time that was `days` times 24 hours before `now`.
pub fn days_before(now: Timestamp, days: u32) -> Timestamp {
    now - SignedDuration::from_hours(24 * i64::from(days))
}
