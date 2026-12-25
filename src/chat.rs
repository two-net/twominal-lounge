//! What people write to each other (CHT-1): to everyone in the lounge, to those they are
//! connected to, or to one person, who can also be offline.
//!
//! Apps send and load messages with requests. New ones come over the live connection, see
//! [`crate::live`]. An app that has just entered loads the lounge and the direct messages
//! after that, so it misses nothing. It can get some twice, and knows them by their IDs.
//!
//! The live connection also tells them when someone has deleted a message (CHT-6, MOD-4). What they
//! load can be from just before that, so they have to remember which ones are gone.
//!
//! The web app has the same types in `web/src/chat.svelte.ts`, so change both together.
//!
//! Two people cannot write to each other if one of them has blocked the other (MOD-1). The one who
//! is blocked is not told: what they write is stored and looks sent, but only they ever get it. All
//! that the other one gets has to go through [`is_for`].
//!
//! Message text must never get into the log (REL-6).

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use toasty::Db;
use toasty::stmt::{Expr, Value};

use crate::accounts::{Accounts, Refusal, has_blocked, lock, lock_both};
use crate::cleanup::days_before;
use crate::config::Config;
use crate::limit::Limit;
use crate::models::{Message, Recipient, User};
use crate::sign_in;
use crate::visits::Visits;

/// Characters, not bytes (CHT-3). The web app counts them too.
const MAX_MESSAGE_CHARS: usize = 500;

/// Messages of all kinds that each user can send within [`MESSAGE_WINDOW`] (SEC-5).
const MAX_MESSAGES: usize = 10;

const MESSAGE_WINDOW: Duration = Duration::from_secs(10);

/// How many messages an app gets at once.
const PAGE: usize = 50;

/// Something that someone has written, for the apps.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Said {
    /// Later messages have higher ones. Nearby messages have none, because they are never
    /// stored.
    pub id: Option<u64>,
    /// Who has written it.
    pub username: String,
    /// Can contain anything, so the apps must only ever show it as text (SEC-6).
    pub text: String,
    pub sent_at: Timestamp,
}

/// A new message, and the chat that it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "chat", rename_all = "snake_case")]
pub enum Delivery {
    Lounge(Said),
    Nearby(Said),
    Direct {
        /// The other one of the two, no matter who has written it.
        with: String,
        #[serde(flatten)]
        said: Said,
    },
}

/// What the app of one user gets, and the others do not.
#[derive(Debug, Clone, PartialEq)]
pub enum Handed {
    Message(Delivery),
    /// A direct message is gone (CHT-6, MOD-4).
    Deleted {
        id: u64,
    },
}

/// Who an app wants to send a message to.
#[derive(Deserialize)]
#[serde(tag = "chat", rename_all = "snake_case")]
enum To {
    Lounge,
    Nearby,
    Direct { username: String },
}

/// What an app sends for a new message. Cannot be printed, because of the text.
#[derive(Deserialize)]
pub struct Draft {
    #[serde(flatten)]
    to: To,
    text: String,
}

/// Which messages an app wants to load.
#[derive(Deserialize)]
pub struct Section {
    /// The other person in a direct chat. Without this, it is the lounge.
    with: Option<String>,
    /// Only messages from before this one.
    before: Option<u64>,
}

#[derive(Serialize)]
struct History {
    /// The name of the other person as they write it, if it is a direct chat.
    with: Option<String>,
    /// The oldest one first.
    messages: Vec<Said>,
    /// Whether there are messages from before these.
    has_more: bool,
}

/// Someone who the user has exchanged direct messages with.
#[derive(Debug, PartialEq, Serialize)]
struct Conversation {
    username: String,
    /// The ID of the latest message.
    latest: i64,
    /// How many messages the user has not read yet (CHT-7).
    unread: i64,
}

/// Which direct messages the user has read.
#[derive(Deserialize)]
pub struct Progress {
    /// Who has written them.
    username: String,
    /// The ID of the last one.
    up_to: u64,
}

/// Which message the user wants to delete.
#[derive(Deserialize)]
pub struct Unwanted {
    id: u64,
}

pub struct Chat {
    db: Db,
    accounts: Arc<Accounts>,
    visits: Arc<Visits>,
    /// By user ID.
    sent: Limit<u64>,
    retention_days: u32,
}

impl Chat {
    pub fn new(db: Db, accounts: Arc<Accounts>, visits: Arc<Visits>, config: &Config) -> Self {
        Self {
            db,
            accounts,
            visits,
            sent: Limit::new(MAX_MESSAGES, MESSAGE_WINDOW),
            retention_days: config.chat.retention_days,
        }
    }

    /// Whose device a request comes from. Someone who is banned from the lounge has no part in what
    /// people write there either.
    pub async fn user(&self, headers: &HeaderMap) -> Result<User, Refusal> {
        let token = sign_in::token(headers).ok_or(Refusal::SignedOut)?;
        let user = self.accounts.resume(&token).await?;
        let user = user.ok_or(Refusal::SignedOut)?;
        match user.ban() {
            Some(_) => Err(Refusal::Banned),
            None => Ok(user),
        }
    }

    async fn send(&self, user: User, Draft { to, text }: Draft) -> Result<(), Refusal> {
        let text = clean(&text).ok_or(Refusal::InvalidMessage)?;
        if !self.visits.has(user.id) {
            return Err(Refusal::NotInLounge);
        }
        if !self.sent.take(user.id, Instant::now()) {
            return Err(Refusal::TooManyMessages);
        }

        match to {
            To::Lounge => {
                let (said, _) = self.store(&user, Recipient::Lounge, text).await?;
                self.visits.say(user.id, said);
            }
            To::Nearby => match self.visits.say_nearby(user.id, text) {
                None => return Err(Refusal::NotInLounge),
                Some(0) => return Err(Refusal::NobodyNearby),
                Some(_) => {}
            },
            To::Direct { username } => {
                let other = self.accounts.find_other(&user, &username).await?;
                let recipient = Recipient::User { id: other.id };
                let (said, is_withheld) = self.store(&user, recipient, text).await?;
                if !is_withheld {
                    self.visits.tell(other.id, user.username, said.clone());
                }
                self.visits.tell(user.id, other.username, said);
            }
        }
        Ok(())
    }

    /// Stores a message. Show it to others only after that (REL-3), and not to the recipient if it
    /// is withheld, which this returns too.
    async fn store(
        &self,
        sender: &User,
        recipient: Recipient,
        text: String,
    ) -> Result<(Said, bool), Refusal> {
        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        let mut is_withheld = false;
        match recipient {
            // The account can have been deleted in the meantime.
            Recipient::Lounge => {
                let sender = lock(&mut transaction, sender.id).await?;
                sender.ok_or(Refusal::SignedOut)?;
            }
            Recipient::User { id } => {
                // Nobody can block the other one until this is over.
                lock_both(&mut transaction, sender.id, id).await?;
                if has_blocked(&mut transaction, sender.id, id).await? {
                    return Err(Refusal::Blocked);
                }
                is_withheld = has_blocked(&mut transaction, id, sender.id).await?;
            }
        }
        let message = toasty::create!(Message {
            sender_id: sender.id,
            recipient: recipient,
            text: text,
            is_withheld: is_withheld.then_some(true),
        })
        .exec(&mut transaction)
        .await?;
        transaction.commit().await?;
        Ok((said(message, sender.username.clone()), is_withheld))
    }

    /// The oldest time that a message can be from. The clean-up only runs once a day, so
    /// there can be some that are older (CHT-4).
    fn oldest(&self) -> Timestamp {
        days_before(Timestamp::now(), self.retention_days)
    }

    async fn history(&self, user: User, section: Section) -> Result<History, Refusal> {
        let other = match &section.with {
            Some(username) => Some(self.accounts.find_other(&user, username).await?),
            None => None,
        };
        let is_wanted = match &other {
            Some(other) => is_from_to(user.id, other.id).or(is_for(user.id, other.id)),
            None => {
                let is_lounge = Message::fields().recipient().is_lounge();
                let blocked = self.accounts.blocks(user.id).await?;
                match blocked.is_empty() {
                    true => is_lounge,
                    false => {
                        let blocked: Vec<_> = blocked.into_keys().collect();
                        is_lounge.and(Message::fields().sender_id().in_list(blocked).not())
                    }
                }
            }
        };
        let mut query = Message::filter(is_wanted)
            .filter(Message::fields().sent_at().ge(self.oldest()))
            .include(Message::fields().sender());
        if let Some(before) = section.before {
            query = query.filter(Message::fields().id().lt(before));
        }
        // One more than needed shows whether there is more.
        let mut messages = query
            .order_by(Message::fields().id().desc())
            .limit(PAGE + 1)
            .exec(&mut self.db.clone())
            .await?;
        let has_more = messages.len() > PAGE;
        messages.truncate(PAGE);
        let messages = messages.into_iter().rev().map(|message| {
            let username = message.sender.get().username.clone();
            said(message, username)
        });
        Ok(History {
            messages: messages.collect(),
            with: other.map(|other| other.username),
            has_more,
        })
    }

    /// Everyone who the user has exchanged direct messages with, the latest one first.
    async fn conversations(&self, user: User) -> Result<Vec<Conversation>, Refusal> {
        // Toasty cannot group rows by itself.
        let rows = toasty::sql::query(
            "SELECT users.username, max(messages.id), count(*) FILTER \
                 (WHERE messages.recipient_id = $1 AND messages.read_at IS NULL) \
             FROM messages JOIN users ON users.id = CASE messages.sender_id \
                 WHEN $1 THEN messages.recipient_id ELSE messages.sender_id END \
             WHERE messages.recipient = 'user' AND messages.sent_at >= $2 \
                 AND (messages.sender_id = $1 \
                     OR messages.recipient_id = $1 AND messages.is_withheld IS NOT TRUE) \
             GROUP BY users.id ORDER BY max(messages.id) DESC",
        )
        .bind(user.id)
        .bind(self.oldest())
        .exec(&mut self.db.clone())
        .await?;
        let conversations = rows.into_iter().map(|row| {
            let Value::Record(row) = row else {
                unreachable!("every row is a record");
            };
            match &row[..] {
                [
                    Value::String(username),
                    Value::I64(latest),
                    Value::I64(unread),
                ] => Conversation {
                    username: username.clone(),
                    latest: *latest,
                    unread: *unread,
                },
                // Without the values, which must not get into the log.
                _ => unreachable!("the columns have these types"),
            }
        });
        Ok(conversations.collect())
    }

    async fn mark_read(&self, user: User, progress: Progress) -> Result<(), Refusal> {
        let other = self.accounts.find_other(&user, &progress.username).await?;
        Message::filter(is_for(user.id, other.id))
            .filter(Message::fields().id().le(progress.up_to))
            .filter(Message::fields().read_at().is_none())
            .update()
            .read_at(Some(Timestamp::now()))
            .exec(&mut self.db.clone())
            .await?;
        Ok(())
    }

    /// Finds a message that the user has got from someone else. Whatever else the ID belongs to, the
    /// answer is the same, so nobody can find out which messages there are.
    pub async fn received(&self, user: &User, id: u64) -> Result<Message, Refusal> {
        let message = Message::filter_by_id(id)
            .filter(Message::fields().sent_at().ge(self.oldest()))
            .first()
            .exec(&mut self.db.clone())
            .await?;
        let has_got = |message: &Message| {
            let is_for_user = match message.recipient {
                Recipient::Lounge => true,
                // As in `is_for`
                Recipient::User { id } => id == user.id && message.is_withheld != Some(true),
            };
            is_for_user && message.sender_id != user.id
        };
        message.filter(has_got).ok_or(Refusal::MessageGone)
    }

    /// Deletes a message that the user has written, for everyone (CHT-6). Reports have a copy
    /// of their own, which stays.
    async fn delete(&self, user: User, Unwanted { id }: Unwanted) -> Result<(), Refusal> {
        let message = Message::filter_by_id(id)
            .filter(Message::fields().sender_id().eq(user.id))
            .first()
            .exec(&mut self.db.clone())
            .await?
            .ok_or(Refusal::UnknownMessage)?;
        self.discard(message).await
    }

    /// Deletes a message of anyone for everyone, which only admins can do (MOD-4). Returns the name
    /// of the author.
    pub async fn delete_any(&self, id: u64) -> Result<String, Refusal> {
        let message = Message::filter_by_id(id)
            .include(Message::fields().sender())
            .first()
            .exec(&mut self.db.clone())
            .await?
            .ok_or(Refusal::AlreadyGone)?;
        let author = message.sender.get().username.clone();
        self.discard(message).await?;
        Ok(author)
    }

    /// Deletes a message, and tells everyone who has it.
    async fn discard(&self, message: Message) -> Result<(), Refusal> {
        let (id, sender_id) = (message.id, message.sender_id);
        let recipient = message.recipient.clone();
        let is_withheld = message.is_withheld == Some(true);
        message.delete().exec(&mut self.db.clone()).await?;

        match recipient {
            Recipient::Lounge => self.visits.take_back(id),
            Recipient::User { id: other_id } => {
                if !is_withheld {
                    self.visits.take_back_from(other_id, id);
                }
                self.visits.take_back_from(sender_id, id);
            }
        }
        Ok(())
    }
}

/// Whether a message is a direct one from one user to another.
fn is_from_to(sender_id: u64, recipient_id: u64) -> Expr<bool> {
    let is_recipient = Message::fields()
        .recipient()
        .user()
        .matches(|recipient| recipient.id().eq(recipient_id));
    Message::fields()
        .sender_id()
        .eq(sender_id)
        .and(is_recipient)
}

/// Whether a message is a direct one to a user from someone else, and the user may know about it.
fn is_for(user_id: u64, sender_id: u64) -> Expr<bool> {
    let is_withheld = Message::fields().is_withheld();
    is_from_to(sender_id, user_id).and(is_withheld.is_none())
}

fn said(message: Message, username: String) -> Said {
    Said {
        id: Some(message.id),
        username,
        text: message.text,
        sent_at: message.sent_at,
    }
}

/// The text of a message as others get it, if there is something left and it is not too
/// long.
fn clean(text: &str) -> Option<String> {
    let text = visible(text);
    (1..=MAX_MESSAGE_CHARS)
        .contains(&text.chars().count())
        .then_some(text)
}

/// What others can see of a text with any number of lines.
pub fn visible(text: &str) -> String {
    // Nobody can see these, and PostgreSQL cannot store all of them.
    let is_visible = |c: &char| *c == '\n' || !c.is_control();
    let text = text.replace("\r\n", "\n").replace('\t', " ");
    let text: String = text.chars().filter(is_visible).collect();
    text.trim().to_owned()
}

/// Sends a message.
pub async fn send(
    State(chat): State<Arc<Chat>>,
    headers: HeaderMap,
    Json(draft): Json<Draft>,
) -> Result<StatusCode, Refusal> {
    let user = chat.user(&headers).await?;
    chat.send(user, draft).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Loads messages of the lounge or of a direct chat, the latest ones first. For a direct
/// chat, this also tells whether there is anyone with this name.
pub async fn history(
    State(chat): State<Arc<Chat>>,
    headers: HeaderMap,
    Json(section): Json<Section>,
) -> Result<Response, Refusal> {
    let user = chat.user(&headers).await?;
    Ok(private(chat.history(user, section).await?))
}

/// Lists the direct chats of the user.
pub async fn conversations(
    State(chat): State<Arc<Chat>>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let user = chat.user(&headers).await?;
    Ok(private(chat.conversations(user).await?))
}

/// Notes that the user has read direct messages. Their sender is not told.
pub async fn mark_read(
    State(chat): State<Arc<Chat>>,
    headers: HeaderMap,
    Json(progress): Json<Progress>,
) -> Result<StatusCode, Refusal> {
    let user = chat.user(&headers).await?;
    chat.mark_read(user, progress).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a lounge or direct message of the user. Nearby messages are never stored, so there
/// is nothing to delete.
pub async fn delete(
    State(chat): State<Arc<Chat>>,
    headers: HeaderMap,
    Json(unwanted): Json<Unwanted>,
) -> Result<StatusCode, Refusal> {
    let user = chat.user(&headers).await?;
    chat.delete(user, unwanted).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// An answer that the browser does not keep a copy of.
pub fn private(answer: impl Serialize) -> Response {
    ([(CACHE_CONTROL, "no-store")], Json(answer)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_has_1_to_500_characters() {
        for text in ["", " ", "\n\t\r\n", "\0", "\u{7}\u{1b}"] {
            assert_eq!(clean(text), None, "{text:?}");
        }
        for letter in ["x", "é", "🦉"] {
            let longest = letter.repeat(MAX_MESSAGE_CHARS);
            assert_eq!(clean(&longest).as_ref(), Some(&longest));
            // What is around it does not count.
            assert_eq!(clean(&format!(" {longest}\n")), Some(longest.clone()));
            assert_eq!(clean(&format!("{longest}{letter}")), None);
        }
    }

    #[test]
    fn only_what_nobody_can_see_is_taken_out() {
        for (text, expected) in [
            ("  hello, zoë 👋🏽 ", "hello, zoë 👋🏽"),
            ("one\r\ntwo\n\nthree", "one\ntwo\n\nthree"),
            ("one\ttwo", "one two"),
            ("nu\0ll and \u{1b}[31mred", "null and [31mred"),
            ("<b>&amp;</b>", "<b>&amp;</b>"),
        ] {
            assert_eq!(clean(text).as_deref(), Some(expected));
        }
    }
}
