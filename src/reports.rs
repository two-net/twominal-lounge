//! What users tell the admins about each other (MOD-2): about a person, or about a message that
//! they have got from someone.
//!
//! A report has its own copy of the message, which stays when the original is deleted. The copy
//! comes from the database and never from the app, so nobody can make up what someone else has
//! written. That is why nearby messages cannot be reported: nobody stores them (DAT-2).
//!
//! The one who is reported is not told, also if they are an admin. [`crate::admins`] has what the
//! admins can do about a report.
//!
//! Notes and message text must never get into the log (REL-6).

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use toasty::Db;

use crate::accounts::{Accounts, Refusal, lock_both};
use crate::chat::{Chat, visible};
use crate::limit::Limit;
use crate::models::{Message, Report, ReportReason};

/// Reports that each user can send within [`REPORT_WINDOW`] (SEC-5).
const MAX_REPORTS: usize = 5;

const REPORT_WINDOW: Duration = Duration::from_secs(60 * 60);

/// Characters, not bytes. The web app counts them too.
const MAX_NOTE_CHARS: usize = 500;

/// What a report is about.
#[derive(Deserialize)]
#[serde(tag = "about", rename_all = "snake_case")]
enum About {
    Person { username: String },
    Message { id: u64 },
}

/// What an app sends for a new report. Cannot be printed, because of the note.
#[derive(Deserialize)]
pub struct Complaint {
    #[serde(flatten)]
    about: About,
    reason: ReportReason,
    note: Option<String>,
}

pub struct Reports {
    db: Db,
    accounts: Arc<Accounts>,
    chat: Arc<Chat>,
    /// By user ID.
    sent: Limit<u64>,
}

impl Reports {
    pub fn new(db: Db, accounts: Arc<Accounts>, chat: Arc<Chat>) -> Self {
        Self {
            db,
            accounts,
            chat,
            sent: Limit::new(MAX_REPORTS, REPORT_WINDOW),
        }
    }

    async fn send(&self, headers: &HeaderMap, complaint: Complaint) -> Result<(), Refusal> {
        let user = self.chat.user(headers).await?;
        let note = clean(complaint.note)?;
        let (reported_id, message) = match complaint.about {
            About::Person { username } => {
                let other = self.accounts.find_other(&user, &username).await?;
                (other.id, None)
            }
            About::Message { id } => {
                let message = self.chat.received(&user, id).await?;
                (message.sender_id, Some(message))
            }
        };

        let now = Instant::now();
        if !self.sent.take(user.id, now) {
            return Err(Refusal::TooManyReports);
        }
        let reason = complaint.reason;
        let result = self
            .store(user.id, reported_id, reason, note, message)
            .await;
        if result.is_err() {
            self.sent.give_back(&user.id, now);
        }
        result
    }

    async fn store(
        &self,
        reporter_id: u64,
        reported_id: u64,
        reason: ReportReason,
        note: Option<String>,
        message: Option<Message>,
    ) -> Result<(), Refusal> {
        let (message_id, message_text) = message.map(|message| (message.id, message.text)).unzip();
        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        // Both accounts can have been deleted in the meantime.
        lock_both(&mut transaction, reporter_id, reported_id).await?;
        toasty::create!(Report {
            reporter_id: reporter_id,
            reported_id: reported_id,
            reason: reason,
            note: note,
            message_text: message_text,
            message_id: message_id,
        })
        .exec(&mut transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }
}

/// A note as the admins get it, if there is anything left of it.
fn clean(note: Option<String>) -> Result<Option<String>, Refusal> {
    let note = visible(&note.unwrap_or_default());
    match note.chars().count() {
        0 => Ok(None),
        1..=MAX_NOTE_CHARS => Ok(Some(note)),
        _ => Err(Refusal::InvalidNote),
    }
}

/// Sends a report to the admins.
pub async fn send(
    State(reports): State<Arc<Reports>>,
    headers: HeaderMap,
    Json(complaint): Json<Complaint>,
) -> Result<StatusCode, Refusal> {
    reports.send(&headers, complaint).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_optional_and_has_up_to_500_characters() {
        assert!(matches!(clean(None), Ok(None)));
        for text in ["", " ", "\n\t\r\n", "\0"] {
            assert!(matches!(clean(Some(text.to_owned())), Ok(None)), "{text:?}");
        }
        for letter in ["x", "é", "🦉"] {
            let longest = letter.repeat(MAX_NOTE_CHARS);
            // What is around it does not count.
            let note = clean(Some(format!(" {longest}\n"))).unwrap();
            assert_eq!(note, Some(longest.clone()));
            let refusal = clean(Some(format!("{longest}{letter}"))).unwrap_err();
            assert!(matches!(refusal, Refusal::InvalidNote), "{refusal:?}");
        }
    }
}
