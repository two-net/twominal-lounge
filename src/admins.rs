//! Who the admins are (MOD-3), and what they can do about reports, messages and people (MOD-4).
//!
//! The config file names them, and nothing in the database says so. Every request goes through
//! [`Desk::admin`] first, whatever the app shows. Admins cannot mute, remove or ban each other:
//! the operator takes someone off the list for that.
//!
//! Everything that changes something leaves an entry in the log, with the admin and the person
//! (MOD-5). The log adds the time. Whatever someone has written must never get in there (REL-6),
//! which goes for messages, notes, outcomes and the names of pets.
//!
//! The web app has the same types in `web/src/admin.ts`, so change both together.

use std::collections::HashSet;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use toasty::Db;

use crate::accounts::{Accounts, Refusal, lock};
use crate::chat::{Chat, private, visible};
use crate::live::Live;
use crate::models::{Ban, FOR_GOOD, Message, NamedPet, Pet, PetKind, Report, ReportReason, User};
use crate::visits::{Ending, Whereabouts};

/// How many reports an app gets at once.
const PAGE: usize = 50;

/// Characters, not bytes. The web app counts them too.
const MAX_OUTCOME_CHARS: usize = 500;

/// The longest mute, and the longest ban that is not for good: a year.
const MAX_MINUTES: u32 = 365 * 24 * 60;

/// Everyone who has the admin role, from one start of the service to the next.
#[derive(Debug, Default)]
pub struct Admins {
    /// By user ID, which nobody else ever gets, also when an admin deletes the account.
    ids: HashSet<u64>,
    /// Every name in the list, in lowercase, also those without an account.
    names: HashSet<String>,
}

impl Admins {
    /// Looks up who is meant by the names in the config file. Call it at start, before anyone can
    /// sign up.
    pub async fn find(db: &Db, listed: &[String]) -> toasty::Result<Self> {
        let mut admins = Self::default();
        for username in listed {
            let name = username.to_ascii_lowercase();
            let user = User::filter_by_username_lower(name.clone());
            match user.first().exec(&mut db.clone()).await? {
                Some(user) => {
                    admins.ids.insert(user.id);
                }
                None => tracing::info!(
                    "`admins` in the config file has {username}, who has no account. Nobody can \
                     sign up with this name while it is in the list"
                ),
            }
            admins.names.insert(name);
        }
        Ok(admins)
    }

    pub fn has(&self, user_id: u64) -> bool {
        self.ids.contains(&user_id)
    }

    /// Whether nobody can sign up with a name, or they could claim to be an admin (MOD-3).
    pub fn has_listed(&self, username: &str) -> bool {
        self.names.contains(&username.to_ascii_lowercase())
    }
}

/// Which reports an app wants to load.
#[derive(Deserialize)]
pub struct Section {
    /// Whether these are the ones that an admin has dealt with, or all others.
    is_done: bool,
    /// Only reports from before this one.
    before: Option<u64>,
}

#[derive(Serialize)]
struct Cases {
    /// The latest one first.
    reports: Vec<Case>,
    /// Whether there are reports from before these.
    has_more: bool,
}

/// A report, as the admins see it.
#[derive(Serialize)]
struct Case {
    id: u64,
    reporter: String,
    reported: String,
    reason: ReportReason,
    note: Option<String>,
    /// The copy of the reported message, if it is about one.
    message_text: Option<String>,
    /// The original, for as long as it is there.
    message_id: Option<u64>,
    reported_at: Timestamp,
    outcome: Option<String>,
}

/// What has become of a report. Cannot be printed, because of the text.
#[derive(Deserialize)]
pub struct Verdict {
    /// The ID of the report.
    id: u64,
    outcome: String,
}

/// Who an admin wants to look up or remove.
#[derive(Deserialize)]
pub struct Subject {
    username: String,
}

/// What an admin has to know about someone.
#[derive(Serialize)]
struct Record {
    /// The name as they write it.
    username: String,
    is_admin: bool,
    /// Not set if they are offline.
    whereabouts: Option<Whereabouts>,
    muted_until: Option<Timestamp>,
    ban: Option<Ban>,
    /// The pet that is out, or that will be when they return.
    pet: Option<NamedPet>,
}

/// Which message an admin wants to delete.
#[derive(Deserialize)]
pub struct Unwanted {
    id: u64,
}

/// Which pet an admin wants to take the name from.
#[derive(Deserialize)]
pub struct Unnamed {
    /// Whose pet it is.
    username: String,
    kind: PetKind,
}

/// A mute or a ban.
#[derive(Deserialize)]
pub struct Measure {
    username: String,
    length: Length,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Length {
    Minutes(u32),
    /// Only for a ban.
    ForGood,
    /// Ends the one that there is.
    Over,
}

impl Length {
    /// When something ends that begins now. In whole seconds, because it is there to be read.
    fn end(self) -> Result<Option<Timestamp>, Refusal> {
        let now = Timestamp::now().as_second();
        let now = Timestamp::from_second(now).expect("this has just been the time");
        match self {
            Self::Minutes(minutes @ 1..=MAX_MINUTES) => {
                Ok(Some(now + SignedDuration::from_mins(minutes.into())))
            }
            Self::Minutes(_) => Err(Refusal::InvalidLength),
            Self::ForGood => Ok(Some(FOR_GOOD)),
            Self::Over => Ok(None),
        }
    }
}

/// Where the admins do their work.
pub struct Desk {
    db: Db,
    accounts: Arc<Accounts>,
    chat: Arc<Chat>,
    live: Live,
}

impl Desk {
    pub fn new(db: Db, accounts: Arc<Accounts>, chat: Arc<Chat>, live: Live) -> Self {
        Self {
            db,
            accounts,
            chat,
            live,
        }
    }

    /// Which admin a request comes from. Everyone else is refused.
    async fn admin(&self, headers: &HeaderMap) -> Result<User, Refusal> {
        let user = self.chat.user(headers).await?;
        match self.accounts.admins().has(user.id) {
            true => Ok(user),
            false => Err(Refusal::NotAdmin),
        }
    }

    /// Finds someone who an admin wants to mute, remove or ban, which cannot be another admin.
    async fn subject(&self, admin: &User, username: &str) -> Result<User, Refusal> {
        let other = self.accounts.find_other(admin, username).await?;
        match self.accounts.admins().has(other.id) {
            true => Err(Refusal::IsAdmin),
            false => Ok(other),
        }
    }

    /// Reports about an admin are left out for them, because whoever has sent one was told that
    /// the person does not hear of it.
    async fn reports(&self, admin: User, section: Section) -> Result<Cases, Refusal> {
        let mut db = self.db.clone();
        let outcome = Report::fields().outcome();
        let is_wanted = match section.is_done {
            true => outcome.is_some(),
            false => outcome.is_none(),
        };
        let mut query = Report::filter(is_wanted)
            .filter(Report::fields().reported_id().ne(admin.id))
            .include(Report::fields().reporter())
            .include(Report::fields().reported());
        if let Some(before) = section.before {
            query = query.filter(Report::fields().id().lt(before));
        }
        // One more than needed shows whether there is more.
        let mut reports = query
            .order_by(Report::fields().id().desc())
            .limit(PAGE + 1)
            .exec(&mut db)
            .await?;
        let has_more = reports.len() > PAGE;
        reports.truncate(PAGE);

        let ids: Vec<_> = reports.iter().filter_map(|one| one.message_id).collect();
        let mut originals = HashSet::new();
        if !ids.is_empty() {
            let messages = Message::filter(Message::fields().id().in_list(ids));
            let messages = messages.exec(&mut db).await?;
            originals.extend(messages.into_iter().map(|message| message.id));
        }
        let reports = reports.into_iter().map(|report| Case {
            id: report.id,
            reporter: report.reporter.get().username.clone(),
            reported: report.reported.get().username.clone(),
            reason: report.reason,
            message_id: report.message_id.filter(|id| originals.contains(id)),
            note: report.note,
            message_text: report.message_text,
            reported_at: report.reported_at,
            outcome: report.outcome,
        });
        Ok(Cases {
            reports: reports.collect(),
            has_more,
        })
    }

    async fn close(&self, admin: User, Verdict { id, outcome }: Verdict) -> Result<(), Refusal> {
        let outcome = visible(&outcome);
        if !(1..=MAX_OUTCOME_CHARS).contains(&outcome.chars().count()) {
            return Err(Refusal::InvalidOutcome);
        }
        let mut db = self.db.clone();
        let report = Report::filter_by_id(id)
            .filter(Report::fields().reported_id().ne(admin.id))
            .include(Report::fields().reported())
            .first()
            .exec(&mut db)
            .await?
            .ok_or(Refusal::UnknownReport)?;
        Report::filter_by_id(id)
            .update()
            .outcome(Some(outcome))
            .exec(&mut db)
            .await?;
        tracing::info!(
            "Admin {} has recorded the outcome of report {id} about {}",
            admin.username,
            report.reported.get().username
        );
        Ok(())
    }

    async fn look_up(&self, username: &str) -> Result<Record, Refusal> {
        let user = self.accounts.find(username).await?;
        let user = user.ok_or(Refusal::UnknownUsername)?;
        let pet = Pet::filter_by_owner_id(user.id)
            .filter(Pet::fields().is_out().eq(true))
            .first()
            .exec(&mut self.db.clone())
            .await?;
        Ok(Record {
            is_admin: self.accounts.admins().has(user.id),
            whereabouts: self.live.visits().find(user.id),
            muted_until: user.mute(),
            ban: user.ban(),
            pet: pet.map(NamedPet::from),
            username: user.username,
        })
    }

    async fn delete_message(&self, admin: User, id: u64) -> Result<(), Refusal> {
        let author = self.chat.delete_any(id).await?;
        tracing::info!(
            "Admin {} has deleted message {id} of {author}",
            admin.username
        );
        Ok(())
    }

    async fn clear_pet_name(
        &self,
        admin: User,
        Unnamed { username, kind }: Unnamed,
    ) -> Result<(), Refusal> {
        let owner = self.accounts.find(&username).await?;
        let owner = owner.ok_or(Refusal::UnknownUsername)?;

        let _guard = self.live.changing().await;
        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        // The account can have been deleted in the meantime.
        let owner = lock(&mut transaction, owner.id).await?;
        let owner = owner.ok_or(Refusal::UnknownUsername)?;
        let same_pet = || Pet::filter_by_owner_id_and_kind(owner.id, kind);
        let pet = same_pet().first().exec(&mut transaction).await?;
        if pet.is_none_or(|pet| pet.name.is_none()) {
            return Err(Refusal::NoPetName);
        }
        let update = same_pet().update().name(None::<String>);
        update.exec(&mut transaction).await?;
        transaction.commit().await?;
        let pet_kind = kind;
        let kind = format!("{kind:?}").to_lowercase();
        tracing::info!(
            "Admin {} has cleared the name of the {kind} of {}",
            admin.username,
            owner.username
        );
        self.live.visits().clear_pet_name(owner.id, pet_kind);
        Ok(())
    }

    async fn mute(&self, admin: User, measure: Measure) -> Result<(), Refusal> {
        let Measure { username, length } = measure;
        if length == Length::ForGood {
            return Err(Refusal::InvalidLength);
        }
        let until = length.end()?;
        let user = self.measured(&admin, &username, until).await?;
        if until.is_none() && user.mute().is_none() {
            return Ok(());
        }

        let _guard = self.live.changing().await;
        let update = User::filter_by_id(user.id).update().muted_until(until);
        update.exec(&mut self.db.clone()).await?;
        let (admin, name) = (admin.username, user.username);
        match until {
            Some(until) => tracing::info!("Admin {admin} has muted {name} until {until}"),
            None => tracing::info!("Admin {admin} has ended the mute of {name}"),
        }
        self.live.visits().set_mute(user.id, until);
        Ok(())
    }

    async fn ban(&self, admin: User, measure: Measure) -> Result<(), Refusal> {
        let Measure { username, length } = measure;
        let until = length.end()?;
        let user = self.measured(&admin, &username, until).await?;
        if until.is_none() && user.ban().is_none() {
            return Ok(());
        }

        let _guard = self.live.changing().await;
        let update = User::filter_by_id(user.id).update().banned_until(until);
        update.exec(&mut self.db.clone()).await?;
        let (admin, name) = (admin.username, user.username);
        match length {
            Length::Minutes(_) => {
                let until = until.expect("it has an end");
                tracing::info!("Admin {admin} has banned {name} until {until}");
            }
            Length::ForGood => tracing::info!("Admin {admin} has banned {name} for good"),
            Length::Over => tracing::info!("Admin {admin} has ended the ban of {name}"),
        }
        if let Some(until) = until {
            let why = Ending::Banned(Ban::new(until));
            self.live.visits().remove(user.id, why);
        }
        Ok(())
    }

    /// Finds someone for a mute or a ban. Someone who has become an admin since then can still
    /// have one, so ending it always works.
    async fn measured(
        &self,
        admin: &User,
        username: &str,
        until: Option<Timestamp>,
    ) -> Result<User, Refusal> {
        match until {
            Some(_) => self.subject(admin, username).await,
            None => self.accounts.find_other(admin, username).await,
        }
    }

    async fn remove(&self, admin: User, username: &str) -> Result<(), Refusal> {
        let user = self.subject(&admin, username).await?;
        if !self.live.visits().remove(user.id, Ending::Removed) {
            return Err(Refusal::NotHere);
        }
        tracing::info!(
            "Admin {} has removed {} from the lounge",
            admin.username,
            user.username
        );
        Ok(())
    }
}

/// Does something that must not end halfway if the app of the admin hangs up.
async fn finish(
    action: impl Future<Output = Result<(), Refusal>> + Send + 'static,
) -> Result<StatusCode, Refusal> {
    let action = tokio::spawn(action);
    action.await.expect("what an admin does has no fault")?;
    Ok(StatusCode::NO_CONTENT)
}

/// Loads reports, the latest ones first.
pub async fn reports(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(section): Json<Section>,
) -> Result<Response, Refusal> {
    let admin = desk.admin(&headers).await?;
    Ok(private(desk.reports(admin, section).await?))
}

/// Records what has become of a report, also if it has an outcome already.
pub async fn close(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(verdict): Json<Verdict>,
) -> Result<StatusCode, Refusal> {
    let admin = desk.admin(&headers).await?;
    finish(async move { desk.close(admin, verdict).await }).await
}

/// Finds someone by their name, also if they are offline.
pub async fn look_up(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(Subject { username }): Json<Subject>,
) -> Result<Response, Refusal> {
    desk.admin(&headers).await?;
    Ok(private(desk.look_up(&username).await?))
}

/// Deletes a lounge or direct message of anyone, for everyone.
pub async fn delete_message(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(Unwanted { id }): Json<Unwanted>,
) -> Result<StatusCode, Refusal> {
    let admin = desk.admin(&headers).await?;
    finish(async move { desk.delete_message(admin, id).await }).await
}

/// Takes the name from a pet, and shows that to everyone. Its owner can give it another one.
pub async fn clear_pet_name(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(unnamed): Json<Unnamed>,
) -> Result<StatusCode, Refusal> {
    let admin = desk.admin(&headers).await?;
    finish(async move { desk.clear_pet_name(admin, unnamed).await }).await
}

/// Keeps everyone from hearing someone, or ends that. They can still do everything else.
pub async fn mute(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(measure): Json<Measure>,
) -> Result<StatusCode, Refusal> {
    let admin = desk.admin(&headers).await?;
    finish(async move { desk.mute(admin, measure).await }).await
}

/// Removes someone and keeps them out, or ends that.
pub async fn ban(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(measure): Json<Measure>,
) -> Result<StatusCode, Refusal> {
    let admin = desk.admin(&headers).await?;
    finish(async move { desk.ban(admin, measure).await }).await
}

/// Ends the visit of someone, who can come back.
pub async fn remove(
    State(desk): State<Arc<Desk>>,
    headers: HeaderMap,
    Json(Subject { username }): Json<Subject>,
) -> Result<StatusCode, Refusal> {
    let admin = desk.admin(&headers).await?;
    finish(async move { desk.remove(admin, &username).await }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_has_at_least_a_minute_and_at_most_a_year() {
        for minutes in [0, MAX_MINUTES + 1, u32::MAX] {
            let end = Length::Minutes(minutes).end();
            assert!(matches!(end, Err(Refusal::InvalidLength)), "{minutes}");
        }
        for minutes in [1, MAX_MINUTES] {
            let end = Length::Minutes(minutes).end().unwrap().unwrap();
            let left = end.duration_since(Timestamp::now()).as_secs();
            let expected = i64::from(minutes) * 60;
            assert!((expected - 2..=expected).contains(&left), "{left}");
        }
        assert_eq!(Length::Over.end().unwrap(), None);
    }

    #[test]
    fn apps_are_told_that_a_ban_for_good_has_no_end() {
        let until = Length::ForGood.end().unwrap().unwrap();
        assert_eq!(until.to_string(), "9999-01-01T00:00:00Z");
        assert_eq!(Ban::new(until), Ban { until: None });
        let year = Length::Minutes(MAX_MINUTES).end().unwrap().unwrap();
        assert_eq!(Ban::new(year), Ban { until: Some(year) });
    }

    #[test]
    fn apps_can_name_every_length() {
        for (text, expected) in [
            (r#"{"minutes":60}"#, Length::Minutes(60)),
            (r#""for_good""#, Length::ForGood),
            (r#""over""#, Length::Over),
        ] {
            assert_eq!(serde_json::from_str::<Length>(text).unwrap(), expected);
        }
    }
}
