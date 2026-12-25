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
//! - Never rename or remove a part of a [`Look`], a [`PetKind`] or a [`ReportReason`].
//!   The rows that have it could not be read any more.
//! - PostgreSQL does not know how the tables are linked. Toasty deletes linked
//!   rows itself, following the relations below, so delete through these types.
//! - For the same reason, PostgreSQL accepts rows about a user who is gone, and
//!   nothing would ever delete them. Lock the user before adding rows about
//!   them, as `accounts.rs` does for sign-ins.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use toasty::{Deferred, Embed, Json, Model};

/// When a ban ends that is for good: the start of the year 9999. It is not the latest time that
/// there is, because PostgreSQL would round that one up to one that nothing can read.
pub const FOR_GOOD: Timestamp = Timestamp::constant(253_370_764_800, 0);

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
    /// Can be over already, see [`User::mute`].
    pub muted_until: Option<Timestamp>,
    /// Can be over already, see [`User::ban`]. It is [`FOR_GOOD`] for one that never ends.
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

impl User {
    /// Until when nobody hears the user, if an admin has muted them and it is not over (MOD-4).
    pub fn mute(&self) -> Option<Timestamp> {
        self.muted_until.filter(|&until| until > Timestamp::now())
    }

    /// The ban that keeps the user out of the lounge, if there is one and it is not over (MOD-4).
    pub fn ban(&self) -> Option<Ban> {
        let until = self.banned_until.filter(|&until| until > Timestamp::now());
        until.map(Ban::new)
    }
}

/// A ban, as the apps are told about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ban {
    /// Not set if it is for good.
    pub until: Option<Timestamp>,
}

impl Ban {
    pub fn new(until: Timestamp) -> Self {
        Self {
            until: (until < FOR_GOOD).then_some(until),
        }
    }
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
    #[serde(flatten)]
    pub keys: Keys,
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
            keys: Keys::default(),
            voice_volume: 100,
            effects_volume: 50,
            reduced_motion: ReducedMotion::System,
            do_not_disturb: false,
        }
    }
}

impl Settings {
    pub fn volumes(&self) -> Volumes {
        Volumes {
            voice: self.voice_volume,
            effects: self.effects_volume,
        }
    }
}

/// The key for each action (SET-2). The arrow keys always walk too, so they are not in here.
///
/// The web app names the keys in `web/src/keys.ts`, and has the same defaults in
/// `web/src/keys.svelte.ts`. The service only keeps them, and makes sure that no key has two
/// jobs (SET-4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub walk_up_key: String,
    pub walk_left_key: String,
    pub walk_down_key: String,
    pub walk_right_key: String,
    pub attack_key: String,
    pub interact_key: String,
    pub wave_key: String,
    pub clap_key: String,
    pub laugh_key: String,
    pub dance_key: String,
    pub cheer_key: String,
    pub cry_key: String,
    pub chat_key: String,
    pub mute_key: String,
    pub push_to_talk_key: String,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            walk_up_key: "W".to_owned(),
            walk_left_key: "A".to_owned(),
            walk_down_key: "S".to_owned(),
            walk_right_key: "D".to_owned(),
            attack_key: "F".to_owned(),
            interact_key: "E".to_owned(),
            wave_key: "1".to_owned(),
            clap_key: "2".to_owned(),
            laugh_key: "3".to_owned(),
            dance_key: "4".to_owned(),
            cheer_key: "5".to_owned(),
            cry_key: "6".to_owned(),
            chat_key: "T".to_owned(),
            mute_key: "M".to_owned(),
            push_to_talk_key: "V".to_owned(),
        }
    }
}

impl Keys {
    pub fn all(&self) -> [&str; 15] {
        // Without `..`, so that no new one can be forgotten here.
        let Self {
            walk_up_key,
            walk_left_key,
            walk_down_key,
            walk_right_key,
            attack_key,
            interact_key,
            wave_key,
            clap_key,
            laugh_key,
            dance_key,
            cheer_key,
            cry_key,
            chat_key,
            mute_key,
            push_to_talk_key,
        } = self;
        [
            walk_up_key,
            walk_left_key,
            walk_down_key,
            walk_right_key,
            attack_key,
            interact_key,
            wave_key,
            clap_key,
            laugh_key,
            dance_key,
            cheer_key,
            cry_key,
            chat_key,
            mute_key,
            push_to_talk_key,
        ]
    }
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
    /// Set if the recipient of a direct message had blocked the sender (MOD-1). The recipient
    /// never gets it, also when they undo that. The sender still has it, or it would tell them.
    pub is_withheld: Option<bool>,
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

/// What someone has told the admins about someone else (MOD-2). See [`crate::reports`].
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
    pub reason: ReportReason,
    pub note: Option<String>,
    /// A copy of the reported message, which stays after the original is gone.
    pub message_text: Option<String>,
    /// The ID of the original, so that an admin can delete it. This is not a relation, because the
    /// report outlives the message. Empty for reports from before this was stored.
    pub message_id: Option<u64>,
    #[default(Timestamp::now())]
    pub reported_at: Timestamp,
    /// What has become of it, in the words of an admin. Empty until one has dealt with the report.
    pub outcome: Option<String>,
}

/// The web app has the same ones in `web/src/reports.ts`, with what users read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Embed, Serialize, Deserialize)]
#[column(type = text)]
#[serde(rename_all = "snake_case")]
pub enum ReportReason {
    Harassment,
    Hate,
    Threats,
    Sexual,
    Spam,
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_before_all_keys_could_change_keep_the_one_for_push_to_talk() {
        let stored =
            r#"{"theme":"dark","push_to_talk":true,"push_to_talk_key":"B","voice_volume":35}"#;
        let settings: Settings = serde_json::from_str(stored).unwrap();
        let keys = Keys {
            push_to_talk_key: "B".to_owned(),
            ..Keys::default()
        };
        let expected = Settings {
            theme: Theme::Dark,
            push_to_talk: true,
            keys,
            voice_volume: 35,
            ..Settings::default()
        };
        assert_eq!(settings, expected);
        let stored = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&stored).unwrap(), expected);
    }
}
