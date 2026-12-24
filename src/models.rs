//! Everything the service stores (DAT-1).
//!
//! The database schema and its migrations are generated from these types and
//! never written by hand (DB-2). After a change here, run
//!
//! ```text
//! toasty migrate generate --name what_changed
//! ```
//!
//! and commit the new files in `toasty/` with it. The tool comes from
//! `cargo install toasty-cli --version 0.12.0`. Services apply the new
//! migration the next time they start.
//!
//! - Make a new field an `Option`, or add it to [`Settings`]. A migration cannot
//!   fill in a required column for rows that already exist.
//! - Never rename or remove a part of a [`Look`] or a [`PetKind`]. The rows that
//!   have it could not be read any more.
//! - PostgreSQL does not know how the tables are linked. Toasty deletes linked
//!   rows itself, following the relations below, so delete through these types.
//! - For the same reason, PostgreSQL accepts rows about a user who is gone, and
//!   nothing would ever delete them. Lock the user before adding rows about
//!   them, as `accounts.rs` does for sign-ins.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use toasty::{Deferred, Embed, Json, Model};

#[derive(Debug, Model)]
pub struct User {
    #[key]
    #[auto]
    pub id: u64,
    /// The name as its owner writes it, which is the name others see.
    pub username: String,
    /// The name in lowercase, so that it is unique regardless of capitals.
    #[unique]
    pub username_lower: String,
    pub password_hash: String,
    /// Empty for accounts from before there were recovery codes, until someone
    /// signs in to them.
    pub recovery_code_hash: Option<String>,
    /// Empty until the user has been through the steps before the first visit
    /// (ACC-5).
    #[column(type = jsonb)]
    pub look: Option<Json<Look>>,
    /// The level is worked out from this and never stored (DAT-3).
    #[default(0)]
    pub total_exp: u64,
    #[column(type = jsonb)]
    #[default(Json(Settings::default()))]
    pub settings: Json<Settings>,
    #[default(Timestamp::now())]
    pub signed_up_at: Timestamp,
    pub last_visit_at: Option<Timestamp>,
    pub muted_until: Option<Timestamp>,
    pub banned_until: Option<Timestamp>,

    #[has_many]
    pub sign_ins: Deferred<Vec<SignIn>>,
    #[has_many(pair = owner)]
    pub pets: Deferred<Vec<Pet>>,
    #[has_many(pair = sender)]
    pub sent_messages: Deferred<Vec<Message>>,
    #[has_many(pair = blocker)]
    pub blocks: Deferred<Vec<Block>>,
    #[has_many(pair = blocked)]
    pub blocked_by: Deferred<Vec<Block>>,
    #[has_many(pair = reporter)]
    pub reports_made: Deferred<Vec<Report>>,
    #[has_many(pair = reported)]
    pub reports_received: Deferred<Vec<Report>>,
}

/// How a user appears to everyone in the lounge.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Appearance {
    pub look: Look,
    /// The pet that is out, if there is one.
    pub pet: Option<NamedPet>,
}

/// A pet as everyone sees it. Where it is follows from the steps of its owner, so only the apps
/// know that, see `web/src/pets.ts`. Nothing here ever has to ask, because pets block nobody and
/// have no part in fights (PET-6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NamedPet {
    pub kind: PetKind,
    /// See [`Pet::name`].
    pub name: Option<String>,
}

impl From<Pet> for NamedPet {
    fn from(Pet { kind, name, .. }: Pet) -> Self {
        Self { kind, name }
    }
}

/// How an avatar looks: one ready-made part of each kind, and its colors (MAP-8).
///
/// The web app has the same parts in `web/src/appearance.ts`, and draws them. So
/// change both together.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub skin: Skin,
    pub hair: Hair,
    pub hair_color: HairColor,
    pub outfit: Outfit,
    pub outfit_color: OutfitColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skin {
    Porcelain,
    Fair,
    Tan,
    Olive,
    Brown,
    Deep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hair {
    None,
    Short,
    Spiky,
    Curly,
    Bob,
    Long,
    Ponytail,
    Bun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairColor {
    Black,
    Brown,
    Auburn,
    Blond,
    Gray,
    Pink,
    Blue,
    Green,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outfit {
    TShirt,
    Hoodie,
    Jacket,
    Suit,
    Dress,
    Overalls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutfitColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    White,
    Black,
}

/// The settings that follow a user to every device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub push_to_talk: bool,
    pub push_to_talk_key: String,
    /// Percent.
    pub voice_volume: u8,
    /// Percent.
    pub effects_volume: u8,
    pub reduced_motion: ReducedMotion,
    /// Stays on until the user turns it off (STA-1).
    pub do_not_disturb: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            push_to_talk: false,
            push_to_talk_key: "V".to_owned(),
            voice_volume: 100,
            effects_volume: 50,
            reduced_motion: ReducedMotion::System,
            do_not_disturb: false,
        }
    }
}

impl Settings {
    pub fn push_to_talk(&self) -> PushToTalk {
        PushToTalk {
            is_on: self.push_to_talk,
            key: self.push_to_talk_key.clone(),
        }
    }

    pub fn volumes(&self) -> Volumes {
        Volumes {
            voice: self.voice_volume,
            effects: self.effects_volume,
        }
    }
}

/// Whether the microphone only sends sound while the user holds a key, and which one
/// (PTT-1, PTT-4).
///
/// The web app names the key in `web/src/keys.ts`. The service only keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushToTalk {
    pub is_on: bool,
    pub key: String,
}

/// How loud the app plays voices and its own sounds, in percent (SET-1). The web app does the
/// rest, see `web/src/volumes.svelte.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Volumes {
    pub voice: u8,
    pub effects: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Dark,
    Light,
}

impl Theme {
    /// What the web app calls it, see `web/src/theme.svelte.ts`.
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

/// Whether less moves in the app (ANI-5). The web app does the rest, see
/// `web/src/motion.svelte.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReducedMotion {
    /// As the device says.
    System,
    On,
    Off,
}

/// A device that is signed in.
#[derive(Debug, Model)]
pub struct SignIn {
    #[key]
    #[auto]
    pub id: u64,
    #[index]
    pub user_id: u64,
    #[belongs_to]
    pub user: Deferred<User>,
    #[unique]
    pub token_hash: Vec<u8>,
    pub device_name: String,
    #[default(Timestamp::now())]
    pub last_used_at: Timestamp,
}

/// A user has at most one pet of each kind.
#[derive(Debug, Model)]
#[unique(owner_id, kind)]
pub struct Pet {
    #[key]
    #[auto]
    pub id: u64,
    pub owner_id: u64,
    #[belongs_to]
    pub owner: Deferred<User>,
    pub kind: PetKind,
    /// Empty until the owner gives it one, and once an admin has cleared it.
    pub name: Option<String>,
    /// A user has at most one pet out at a time (PET-1).
    pub is_out: bool,
}

/// Every kind is available from the start (PET-2). The web app has the same ones
/// in `web/src/appearance.ts`, and draws them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Embed, Serialize, Deserialize)]
#[column(type = text)]
#[serde(rename_all = "snake_case")]
pub enum PetKind {
    Cat,
    Dog,
    Rabbit,
    Fox,
    Hedgehog,
    Duck,
}

/// A lounge or direct message. Nearby messages are never stored (DAT-2). See
/// [`crate::chat`].
#[derive(Debug, Model)]
pub struct Message {
    #[key]
    #[auto]
    pub id: u64,
    #[index]
    pub sender_id: u64,
    #[belongs_to]
    pub sender: Deferred<User>,
    pub recipient: Recipient,
    pub text: String,
    #[default(Timestamp::now())]
    pub sent_at: Timestamp,
    /// When the recipient of a direct message has read it. Always empty for the lounge.
    pub read_at: Option<Timestamp>,
}

/// Who a message is for.
///
/// This is not a relation on purpose. Toasty empties an optional relation when
/// the other side is deleted, and a direct message without a recipient would
/// look like one for the whole lounge. Deleting an account therefore deletes the
/// messages to its user in a step of its own.
#[derive(Debug, Clone, PartialEq, Embed)]
pub enum Recipient {
    Lounge,
    User {
        #[index]
        id: u64,
    },
}

#[derive(Debug, Model)]
#[key(blocker_id, blocked_id)]
pub struct Block {
    pub blocker_id: u64,
    #[belongs_to]
    pub blocker: Deferred<User>,
    #[index]
    pub blocked_id: u64,
    #[belongs_to]
    pub blocked: Deferred<User>,
}

#[derive(Debug, Model)]
pub struct Report {
    #[key]
    #[auto]
    pub id: u64,
    #[index]
    pub reporter_id: u64,
    #[belongs_to]
    pub reporter: Deferred<User>,
    #[index]
    pub reported_id: u64,
    #[belongs_to]
    pub reported: Deferred<User>,
    pub reason: String,
    pub note: Option<String>,
    /// A copy of the reported message, which stays after the original is gone.
    pub message_text: Option<String>,
    #[default(Timestamp::now())]
    pub reported_at: Timestamp,
    /// Empty until an admin has dealt with the report.
    pub outcome: Option<String>,
}
