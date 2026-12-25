//! Accounts, and the devices that are signed in to them.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt::{self, Display};
use std::net::IpAddr;
use std::sync::Arc;
use std::thread::available_parallelism;
use std::time::{Duration, Instant};

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use jiff::Timestamp;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use toasty::{Db, Json, Transaction};
use tokio::sync::{Semaphore, broadcast};
use tokio::task::spawn_blocking;
use tokio_postgres::error::SqlState;

use crate::admins::Admins;
use crate::cleanup::days_before;
use crate::config::{Config, is_username};
use crate::database::has_code;
use crate::limit::Limit;
use crate::models::{
    Appearance, Block, Keys, Look, Message, NamedPet, Pet, PetKind, ReducedMotion, Settings,
    SignIn, Theme, User, Volumes,
};

/// Characters, not bytes (ACC-3).
const MIN_PASSWORD_CHARS: usize = 12;

/// Wrong passwords for each account in a minute (SEC-5). Signing in and deleting
/// the account count together, or there would be two ways to guess.
const MAX_WRONG_PASSWORDS: usize = 5;

/// Wrong recovery codes for each account in a minute. They are counted apart from
/// wrong passwords, or the code would not work right after five of those.
const MAX_WRONG_CODES: usize = 5;

/// New accounts for each network address in an hour (SEC-5).
const MAX_SIGN_UPS: usize = 20;

/// More than the longest name that browsers have for a key.
const MAX_KEY_LENGTH: usize = 32;

/// Characters, not bytes (PET-3).
const MAX_PET_NAME_CHARS: usize = 20;

/// Sign-outs that a busy connection can catch up on. One that misses more looks
/// in the database instead.
const SIGN_OUT_BACKLOG: usize = 64;

/// What the database knows a token by.
pub type TokenHash = [u8; 32];

/// The secret that keeps one device signed in. It can only be sent to that
/// device, and it cannot be printed by accident.
pub struct Token(String);

impl Token {
    fn random() -> Self {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).expect("the system has random numbers");
        Self(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// A token as a device sent it, which can be anything.
    pub fn received(text: &str) -> Self {
        Self(text.to_owned())
    }

    /// The token itself. Never log it or put it in an error message.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// One fast round is enough here, unlike for passwords: nobody can guess 32
    /// random bytes.
    pub fn hash(&self) -> TokenHash {
        Sha256::digest(&self.0).into()
    }
}

/// The digits of a recovery code: Crockford's base 32, which has no letters that
/// look like a digit or like each other.
const CODE_DIGITS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 100 random bits, which nobody can guess.
const CODE_LENGTH: usize = 20;

/// Digits between two dashes, when a code is shown.
const CODE_GROUP: usize = 5;

/// The way back in to an account after its password is lost (ACC-4). It is shown
/// once, and it cannot be printed by accident.
///
/// Holds the digits only, without the dashes.
pub struct RecoveryCode(String);

impl RecoveryCode {
    fn random() -> Self {
        let mut bytes = [0; CODE_LENGTH];
        getrandom::fill(&mut bytes).expect("the system has random numbers");
        // 256 is a multiple of 32, so every digit is equally likely.
        let digits = bytes.map(|byte| CODE_DIGITS[usize::from(byte) % CODE_DIGITS.len()]);
        Self(digits.map(char::from).iter().collect())
    }

    /// A code as someone typed it, which can be anything. Capitals, spaces and
    /// dashes make no difference, and neither do letters that look like a digit.
    pub fn received(text: &str) -> Self {
        let digits = text.chars().filter(char::is_ascii_alphanumeric);
        let digits = digits.map(|digit| match digit.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            digit => digit,
        });
        Self(digits.collect())
    }

    /// The code as its owner sees it. Never log it or put it in an error
    /// message.
    pub fn expose(&self) -> String {
        let digits: Vec<char> = self.0.chars().collect();
        let groups = digits.chunks(CODE_GROUP).map(String::from_iter);
        groups.collect::<Vec<_>>().join("-")
    }
}

/// What a device gets once it is signed in.
pub struct SignedIn {
    pub token: Token,
    /// The one that the user has chosen (THM-4).
    pub theme: Theme,
    /// Set if the account has just got a new code. This is the only chance to
    /// show it.
    pub recovery_code: Option<RecoveryCode>,
}

/// How a user wants to appear to others.
#[derive(Deserialize)]
pub struct Choice {
    look: Look,
    /// The pet to bring. All others go home, or stay there.
    pet: Option<PetChoice>,
}

#[derive(Deserialize)]
struct PetChoice {
    kind: PetKind,
    /// Without this, the pet keeps the name that it has. An empty one takes the name away.
    name: Option<String>,
}

/// Everything about a user that matters when they enter the lounge.
pub struct Arrival {
    pub user: User,
    /// How they appear, and all pets that they have ever had out. Empty until they have been
    /// through the steps before the first visit (ACC-5).
    pub appearance: Option<(Appearance, Vec<NamedPet>)>,
    /// See [`Accounts::blocks`].
    pub blocks: HashMap<u64, String>,
}

/// Why someone cannot do something with an account, in the chat, with a report or as an admin,
/// ready to show to them.
#[derive(Debug)]
pub enum Refusal {
    InvalidUsername,
    InvalidPassword,
    InvalidKey,
    KeyTaken,
    InvalidVolume,
    InvalidPetName,
    UsernameTaken,
    WrongPassword,
    /// From someone who is signed in already.
    WrongOwnPassword,
    WrongRecoveryCode,
    SignedOut,
    TooManyWrongPasswords,
    TooManyWrongCodes,
    TooManySignUps,
    InvalidMessage,
    TooManyMessages,
    UnknownMessage,
    /// From someone who wants to report it.
    MessageGone,
    InvalidNote,
    TooManyReports,
    UnknownUsername,
    /// They cannot write to themselves, or report themselves.
    OwnUsername,
    /// Only ever for the one who has blocked the other. Nothing tells the other one (MOD-1).
    Blocked,
    NobodyNearby,
    NotInLounge,
    /// From someone who cannot enter the lounge now either. The app shows until when.
    Banned,
    /// From someone who wants to do what only admins can.
    NotAdmin,
    /// Everything from here on is only for admins. This is about someone who is one too.
    IsAdmin,
    /// About someone else, unlike [`Refusal::NotInLounge`].
    NotHere,
    UnknownReport,
    /// About a message of anyone, unlike [`Refusal::UnknownMessage`].
    AlreadyGone,
    NoPetName,
    InvalidOutcome,
    InvalidLength,
    /// Not their fault. The reason is only for the log.
    Database(toasty::Error),
}

impl Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidUsername => {
                "A username has 3 to 20 characters: letters A to Z, digits and underscores."
            }
            Self::InvalidPassword => "A password has at least 12 characters.",
            Self::InvalidKey => "This key does not work here. Choose another one.",
            Self::KeyTaken => "One key cannot have two jobs.",
            Self::InvalidVolume => "A volume goes from 0 to 100%.",
            Self::InvalidPetName => "The name of a pet has at most 20 characters.",
            Self::UsernameTaken => "This username is taken. Choose another one.",
            // The same for a name that nobody has.
            Self::WrongPassword => "The username or the password is wrong.",
            Self::WrongOwnPassword => "The password is wrong.",
            // The same for a name that nobody has, and for an account that has no
            // code.
            Self::WrongRecoveryCode => "The username or the recovery code is wrong.",
            Self::SignedOut => "You are not signed in any more.",
            Self::TooManyWrongPasswords => {
                "Too many wrong passwords for this account. Try again in a minute."
            }
            Self::TooManyWrongCodes => {
                "Too many wrong recovery codes for this account. Try again in a minute."
            }
            Self::TooManySignUps => {
                "Too many new accounts from your network. Try again in an hour."
            }
            Self::InvalidMessage => "A message has 1 to 500 characters.",
            Self::TooManyMessages => {
                "You are sending too many messages at once. Try again in a few seconds."
            }
            // The same for a message of someone else, which is none of their business.
            Self::UnknownMessage => "This is not a message of yours, or it is gone already.",
            // The same for a message that they never got.
            Self::MessageGone => "This message is gone. You can report the person instead.",
            Self::InvalidNote => "A note has at most 500 characters.",
            Self::TooManyReports => {
                "You have sent 5 reports within an hour, which is the most. Try again later."
            }
            Self::UnknownUsername => "Nobody has this username.",
            Self::OwnUsername => "This is your own username. Choose someone else.",
            Self::Blocked => "You have blocked this person. Unblock them to write to them.",
            // Someone can be near all the same, so this must not say anything else.
            Self::NobodyNearby => "You are connected to nobody now, so nobody would get this.",
            Self::NotInLounge => "You are not in the lounge.",
            Self::Banned => "An admin has banned you from the lounge.",
            Self::NotAdmin => "Only admins can do this.",
            Self::IsAdmin => {
                "This person is an admin too. Whoever runs the lounge can take them off the list of \
                 admins."
            }
            Self::NotHere => "This person is not in the lounge now.",
            Self::UnknownReport => "This report is gone.",
            Self::AlreadyGone => "This message is gone already.",
            Self::NoPetName => "This pet has no name any more.",
            Self::InvalidOutcome => "An outcome has 1 to 500 characters.",
            Self::InvalidLength => "This cannot last that long.",
            Self::Database(_) => "The lounge has a problem. Try again later.",
        })
    }
}

impl Error for Refusal {}

impl From<toasty::Error> for Refusal {
    fn from(error: toasty::Error) -> Self {
        Self::Database(error)
    }
}

pub struct Accounts {
    db: Db,
    admins: Admins,
    session_days: u32,
    /// By user ID.
    wrong_passwords: Limit<u64>,
    /// By user ID.
    wrong_codes: Limit<u64>,
    sign_ups: Limit<IpAddr>,
    /// Hashing one password takes 19 MiB of memory, so only a few can be hashed
    /// at the same time.
    hashing: Arc<Semaphore>,
    sign_outs: broadcast::Sender<TokenHash>,
}

impl Accounts {
    pub fn new(db: Db, config: &Config, admins: Admins) -> Self {
        let cores = available_parallelism().map_or(1, usize::from);
        Self {
            db,
            admins,
            session_days: config.session.days,
            wrong_passwords: Limit::new(MAX_WRONG_PASSWORDS, Duration::from_secs(60)),
            wrong_codes: Limit::new(MAX_WRONG_CODES, Duration::from_secs(60)),
            sign_ups: Limit::new(MAX_SIGN_UPS, Duration::from_secs(60 * 60)),
            hashing: Arc::new(Semaphore::new(cores)),
            sign_outs: broadcast::Sender::new(SIGN_OUT_BACKLOG),
        }
    }

    pub fn admins(&self) -> &Admins {
        &self.admins
    }

    /// Creates an account and signs the device in to it.
    pub async fn sign_up(
        &self,
        username: &str,
        password: String,
        address: IpAddr,
        device_name: String,
    ) -> Result<SignedIn, Refusal> {
        if !is_username(username) {
            return Err(Refusal::InvalidUsername);
        }
        check_password(&password)?;
        // The same answer for the name of an admin who has no account, or it would tell who the
        // admins are.
        if self.admins.has_listed(username) || self.find(username).await?.is_some() {
            return Err(Refusal::UsernameTaken);
        }

        let now = Instant::now();
        if !self.sign_ups.take(address, now) {
            return Err(Refusal::TooManySignUps);
        }
        let result = self.create(username, password, device_name).await;
        if result.is_err() {
            self.sign_ups.give_back(&address, now);
        }
        result
    }

    async fn create(
        &self,
        username: &str,
        password: String,
        device_name: String,
    ) -> Result<SignedIn, Refusal> {
        let recovery_code = RecoveryCode::random();
        let (password_hash, code_hash) = self.hash_both(password, &recovery_code).await;

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        let user = toasty::create!(User {
            username: username,
            username_lower: username.to_ascii_lowercase(),
            password_hash: password_hash,
            recovery_code_hash: Some(code_hash),
        })
        .exec(&mut transaction)
        .await
        // Someone else took the name while the password was being hashed.
        .map_err(
            |error| match has_code(&error, &SqlState::UNIQUE_VIOLATION) {
                true => Refusal::UsernameTaken,
                false => error.into(),
            },
        )?;
        let token = add_sign_in(&mut transaction, user.id, device_name).await?;
        transaction.commit().await?;
        Ok(SignedIn {
            token,
            theme: user.settings.0.theme,
            recovery_code: Some(recovery_code),
        })
    }

    /// Signs a device in to an account that exists.
    pub async fn sign_in(
        &self,
        username: &str,
        password: String,
        device_name: String,
    ) -> Result<SignedIn, Refusal> {
        let Some(user) = self.find(username).await? else {
            return Err(Refusal::WrongPassword);
        };

        // Once there are too many, not even the right password works. Anything
        // else would tell a stranger when they have found it.
        let now = Instant::now();
        if !self.wrong_passwords.take(user.id, now) {
            return Err(Refusal::TooManyWrongPasswords);
        }
        if !self.is_right(password, user.password_hash.clone()).await {
            return Err(Refusal::WrongPassword);
        }
        self.wrong_passwords.give_back(&user.id, now);

        // Accounts from before there were recovery codes get one now.
        let mut new_code = None;
        if user.recovery_code_hash.is_none() {
            let code = RecoveryCode::random();
            let hash = self.hash(code.0.clone()).await;
            new_code = Some((code, hash));
        }

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        // The password can have been replaced while it was being checked. Then
        // every device has just been signed out, and this one must not slip in.
        let current = lock(&mut transaction, user.id).await?;
        let Some(current) = current.filter(|now| now.password_hash == user.password_hash) else {
            return Err(Refusal::WrongPassword);
        };
        // Another device can have been faster, and shown a code already.
        let mut recovery_code = None;
        if let Some((code, hash)) = new_code
            && current.recovery_code_hash.is_none()
        {
            User::filter_by_id(user.id)
                .update()
                .recovery_code_hash(Some(hash))
                .exec(&mut transaction)
                .await?;
            recovery_code = Some(code);
        }
        let token = add_sign_in(&mut transaction, user.id, device_name).await?;
        transaction.commit().await?;
        Ok(SignedIn {
            token,
            theme: current.settings.0.theme,
            recovery_code,
        })
    }

    /// Sets a new password with the recovery code, which is used up by this.
    /// Signs out every device, and then signs this one in (ACC-4).
    pub async fn recover(
        &self,
        username: &str,
        code: RecoveryCode,
        new_password: String,
        device_name: String,
    ) -> Result<SignedIn, Refusal> {
        check_password(&new_password)?;
        let Some(user) = self.find(username).await? else {
            return Err(Refusal::WrongRecoveryCode);
        };
        let Some(old_code_hash) = user.recovery_code_hash else {
            return Err(Refusal::WrongRecoveryCode);
        };

        // As for passwords, not even the right code works after too many.
        let now = Instant::now();
        if !self.wrong_codes.take(user.id, now) {
            return Err(Refusal::TooManyWrongCodes);
        }
        if !self.is_right(code.0, old_code_hash.clone()).await {
            return Err(Refusal::WrongRecoveryCode);
        }
        self.wrong_codes.give_back(&user.id, now);

        let new_code = RecoveryCode::random();
        let (password_hash, code_hash) = self.hash_both(new_password, &new_code).await;

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        // Someone else can have used the same code in the meantime.
        let current = lock(&mut transaction, user.id).await?;
        if current.and_then(|now| now.recovery_code_hash) != Some(old_code_hash) {
            return Err(Refusal::WrongRecoveryCode);
        }
        User::filter_by_id(user.id)
            .update()
            .password_hash(password_hash)
            .recovery_code_hash(Some(code_hash))
            .exec(&mut transaction)
            .await?;
        let ended = SignIn::filter_by_user_id(user.id)
            .exec(&mut transaction)
            .await?;
        SignIn::filter_by_user_id(user.id)
            .delete()
            .exec(&mut transaction)
            .await?;
        let token = add_sign_in(&mut transaction, user.id, device_name).await?;
        transaction.commit().await?;

        self.announce_sign_outs(ended);
        Ok(SignedIn {
            token,
            theme: user.settings.0.theme,
            recovery_code: Some(new_code),
        })
    }

    /// Deletes the account that a device is signed in to, with everything stored
    /// about its user (ACC-8). Signs out every device.
    pub async fn delete(&self, token: &Token, password: String) -> Result<(), Refusal> {
        let Some(user) = self.resume(token).await? else {
            return Err(Refusal::SignedOut);
        };

        // As for signing in, not even the right password works after too many.
        let now = Instant::now();
        if !self.wrong_passwords.take(user.id, now) {
            return Err(Refusal::TooManyWrongPasswords);
        }
        if !self.is_right(password, user.password_hash.clone()).await {
            return Err(Refusal::WrongOwnPassword);
        }
        self.wrong_passwords.give_back(&user.id, now);

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        // The account can have been deleted or recovered in the meantime. Both
        // sign out every device, and so this one.
        let current = lock(&mut transaction, user.id).await?;
        let Some(current) = current.filter(|now| now.password_hash == user.password_hash) else {
            return Err(Refusal::SignedOut);
        };
        let ended = SignIn::filter_by_user_id(user.id)
            .exec(&mut transaction)
            .await?;
        // These are not linked to the account, unlike everything else.
        let is_recipient = Message::fields()
            .recipient()
            .user()
            .matches(|recipient| recipient.id().eq(user.id));
        Message::filter(is_recipient)
            .delete()
            .exec(&mut transaction)
            .await?;
        current.delete().exec(&mut transaction).await?;
        transaction.commit().await?;

        self.announce_sign_outs(ended);
        Ok(())
    }

    /// How a user appears to others, and all pets that they have ever had out. Empty until they
    /// have been through the steps before the first visit (ACC-5).
    pub async fn appearance(
        &self,
        user: &User,
    ) -> toasty::Result<Option<(Appearance, Vec<NamedPet>)>> {
        let Some(Json(look)) = user.look else {
            return Ok(None);
        };
        let pets = Pet::filter_by_owner_id(user.id)
            .exec(&mut self.db.clone())
            .await?;
        let out = pets.iter().position(|pet| pet.is_out);
        let pets: Vec<_> = pets.into_iter().map(NamedPet::from).collect();
        let pet = out.map(|index| pets[index].clone());
        Ok(Some((Appearance { look, pet }, pets)))
    }

    /// Looks up a user who is about to enter, as they are now. There is none if the account has
    /// been deleted.
    pub async fn arrival(&self, user_id: u64) -> toasty::Result<Option<Arrival>> {
        let user = User::filter_by_id(user_id).first();
        let Some(user) = user.exec(&mut self.db.clone()).await? else {
            return Ok(None);
        };
        Ok(Some(Arrival {
            appearance: self.appearance(&user).await?,
            blocks: self.blocks(user_id).await?,
            user,
        }))
    }

    /// Changes how the user of a device appears to others. Returns who that is, and how they
    /// appear now. The first time, this lets them into the lounge.
    pub async fn set_appearance(
        &self,
        token: &Token,
        Choice { look, pet }: Choice,
    ) -> Result<(u64, Appearance), Refusal> {
        let pet = match pet {
            Some(PetChoice { kind, name }) => Some((kind, name.map(pet_name).transpose()?)),
            None => None,
        };
        let Some(User { id, .. }) = self.resume(token).await? else {
            return Err(Refusal::SignedOut);
        };

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        // The account can have been deleted in the meantime.
        if lock(&mut transaction, id).await?.is_none() {
            return Err(Refusal::SignedOut);
        }
        User::filter_by_id(id)
            .update()
            .look(Some(Json(look)))
            .exec(&mut transaction)
            .await?;
        // A pet that goes home keeps its name for the next time.
        Pet::filter_by_owner_id(id)
            .update()
            .is_out(false)
            .exec(&mut transaction)
            .await?;
        let mut out = None;
        if let Some((kind, new_name)) = pet {
            let same_kind = || Pet::filter_by_owner_id_and_kind(id, kind);
            let name = match same_kind().first().exec(&mut transaction).await? {
                Some(pet) => {
                    let name = new_name.unwrap_or(pet.name);
                    let update = same_kind().update().is_out(true).name(name.clone());
                    update.exec(&mut transaction).await?;
                    name
                }
                None => {
                    let name = new_name.flatten();
                    toasty::create!(Pet {
                        owner_id: id,
                        kind: kind,
                        name: name.clone(),
                        is_out: true,
                    })
                    .exec(&mut transaction)
                    .await?;
                    name
                }
            };
            out = Some(NamedPet { kind, name });
        }
        transaction.commit().await?;
        Ok((id, Appearance { look, pet: out }))
    }

    /// Turns Do not disturb on or off for the user of a device, and returns who that is.
    pub async fn set_do_not_disturb(&self, token: &Token, is_on: bool) -> Result<u64, Refusal> {
        let change = |settings: &mut Settings| settings.do_not_disturb = is_on;
        self.change_settings(token, change).await
    }

    /// Turns push to talk on or off for the user of a device, on every device (PTT-1).
    pub async fn set_push_to_talk(&self, token: &Token, is_on: bool) -> Result<u64, Refusal> {
        let change = |settings: &mut Settings| settings.push_to_talk = is_on;
        self.change_settings(token, change).await
    }

    /// Changes what the keys do for the user of a device, on every device (SET-4).
    pub async fn set_keys(&self, token: &Token, keys: Keys) -> Result<u64, Refusal> {
        let all = keys.all();
        let is_name = |key: &str| {
            let is_simple = key.bytes().all(|byte| byte.is_ascii_alphanumeric());
            is_simple && (1..=MAX_KEY_LENGTH).contains(&key.len())
        };
        if !all.into_iter().all(is_name) {
            return Err(Refusal::InvalidKey);
        }
        if HashSet::from(all).len() < all.len() {
            return Err(Refusal::KeyTaken);
        }
        let change = |settings: &mut Settings| settings.keys = keys;
        self.change_settings(token, change).await
    }

    /// Changes the theme for the user of a device, on every device (THM-4).
    pub async fn set_theme(&self, token: &Token, theme: Theme) -> Result<u64, Refusal> {
        let change = |settings: &mut Settings| settings.theme = theme;
        self.change_settings(token, change).await
    }

    /// Changes how much moves for the user of a device, on every device (ANI-5).
    pub async fn set_reduced_motion(
        &self,
        token: &Token,
        reduced_motion: ReducedMotion,
    ) -> Result<u64, Refusal> {
        let change = |settings: &mut Settings| settings.reduced_motion = reduced_motion;
        self.change_settings(token, change).await
    }

    /// Changes how loud the app is for the user of a device, on every device (SET-1).
    pub async fn set_volumes(
        &self,
        token: &Token,
        Volumes { voice, effects }: Volumes,
    ) -> Result<u64, Refusal> {
        if voice.max(effects) > 100 {
            return Err(Refusal::InvalidVolume);
        }
        let change = |settings: &mut Settings| {
            settings.voice_volume = voice;
            settings.effects_volume = effects;
        };
        self.change_settings(token, change).await
    }

    /// Changes some settings of the user of a device, and returns the ID of the user.
    async fn change_settings(
        &self,
        token: &Token,
        change: impl FnOnce(&mut Settings),
    ) -> Result<u64, Refusal> {
        let Some(User { id, .. }) = self.resume(token).await? else {
            return Err(Refusal::SignedOut);
        };

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        // The account can have been deleted in the meantime. The other settings can have
        // changed too, so take them from here.
        let Some(User { settings, .. }) = lock(&mut transaction, id).await? else {
            return Err(Refusal::SignedOut);
        };
        let Json(mut settings) = settings;
        change(&mut settings);
        User::filter_by_id(id)
            .update()
            .settings(Json(settings))
            .exec(&mut transaction)
            .await?;
        transaction.commit().await?;
        Ok(id)
    }

    /// Those who a user has blocked, by user ID, with their names. It does not have those who have
    /// blocked the user, so whatever keeps two people apart has to look at both of them (MOD-1).
    pub async fn blocks(&self, user_id: u64) -> toasty::Result<HashMap<u64, String>> {
        let blocks = Block::filter(Block::fields().blocker_id().eq(user_id))
            .include(Block::fields().blocked())
            .exec(&mut self.db.clone())
            .await?;
        let blocked = blocks.into_iter().map(|block| {
            let username = block.blocked.get().username.clone();
            (block.blocked_id, username)
        });
        Ok(blocked.collect())
    }

    /// Blocks someone for the user of a device, or undoes that. Returns the IDs of both, with
    /// the user first.
    pub async fn set_block(
        &self,
        token: &Token,
        username: &str,
        is_blocked: bool,
    ) -> Result<(u64, u64), Refusal> {
        let Some(user) = self.resume(token).await? else {
            return Err(Refusal::SignedOut);
        };
        let other = self.find_other(&user, username).await?;

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        lock_both(&mut transaction, user.id, other.id).await?;
        let was_blocked = has_blocked(&mut transaction, user.id, other.id).await?;
        if is_blocked && !was_blocked {
            toasty::create!(Block {
                blocker_id: user.id,
                blocked_id: other.id,
            })
            .exec(&mut transaction)
            .await?;
        } else if !is_blocked && was_blocked {
            Block::filter_by_blocker_id_and_blocked_id(user.id, other.id)
                .delete()
                .exec(&mut transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok((user.id, other.id))
    }

    /// Tells whose device this is, if it is still signed in, and notes that it
    /// was used now (ACC-6).
    pub async fn resume(&self, token: &Token) -> toasty::Result<Option<User>> {
        let mut db = self.db.clone();
        let now = Timestamp::now();
        // The clean-up only runs once a day, so expired sign-ins can be there.
        let current = || {
            let oldest = days_before(now, self.session_days);
            SignIn::filter_by_token_hash(token.hash().to_vec())
                .filter(SignIn::fields().last_used_at().ge(oldest))
        };
        current().update().last_used_at(now).exec(&mut db).await?;
        let Some(sign_in) = current().first().exec(&mut db).await? else {
            return Ok(None);
        };
        // The account can have been deleted since the last query.
        User::filter_by_id(sign_in.user_id)
            .first()
            .exec(&mut db)
            .await
    }

    /// Ends the sign-in of a device, and every connection that uses it.
    pub async fn sign_out(&self, token: &Token) -> toasty::Result<()> {
        let hash = token.hash();
        SignIn::filter_by_token_hash(hash.to_vec())
            .delete()
            .exec(&mut self.db.clone())
            .await?;
        self.announce_sign_out(hash);
        Ok(())
    }

    /// Ends every connection that uses a sign-in. Delete the sign-in first.
    fn announce_sign_out(&self, hash: TokenHash) {
        // An error only means that nobody is connected.
        let _ = self.sign_outs.send(hash);
    }

    /// Does the same for many sign-ins.
    fn announce_sign_outs(&self, ended: Vec<SignIn>) {
        for sign_in in ended {
            let hash = sign_in.token_hash.try_into();
            self.announce_sign_out(hash.expect("every stored hash has the same length"));
        }
    }

    /// Reports every sign-out from now on.
    pub fn sign_outs(&self) -> broadcast::Receiver<TokenHash> {
        self.sign_outs.subscribe()
    }

    /// Finds an account by its name, regardless of capitals.
    pub async fn find(&self, username: &str) -> toasty::Result<Option<User>> {
        User::filter_by_username_lower(username.to_ascii_lowercase())
            .first()
            .exec(&mut self.db.clone())
            .await
    }

    /// Finds someone who a user wants to write to, block or report, which cannot be the user.
    pub async fn find_other(&self, user: &User, username: &str) -> Result<User, Refusal> {
        let other = self.find(username).await?;
        let other = other.ok_or(Refusal::UnknownUsername)?;
        match other.id == user.id {
            true => Err(Refusal::OwnUsername),
            false => Ok(other),
        }
    }

    /// What to store instead of a password or a recovery code (SEC-4).
    async fn hash(&self, secret: String) -> String {
        self.hash_slowly(move || {
            let hash = Argon2::default().hash_password(secret.as_bytes());
            hash.expect("the standard settings are valid").to_string()
        })
        .await
    }

    async fn hash_both(&self, password: String, code: &RecoveryCode) -> (String, String) {
        let password_hash = self.hash(password).await;
        (password_hash, self.hash(code.0.clone()).await)
    }

    /// Whether a password or a recovery code is the one that a hash was made of.
    async fn is_right(&self, secret: String, hash: String) -> bool {
        self.hash_slowly(move || {
            Argon2::default()
                .verify_password(secret.as_bytes(), hash.as_str())
                .is_ok()
        })
        .await
    }

    /// Does slow work with a secret, away from everything else that runs.
    async fn hash_slowly<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> T {
        let permit = self.hashing.clone().acquire_owned().await;
        let permit = permit.expect("the semaphore is never closed");
        spawn_blocking(move || {
            // Held until the work is done, even if the device hangs up before.
            let _permit = permit;
            work()
        })
        .await
        .expect("hashing does not fail")
    }
}

fn check_password(password: &str) -> Result<(), Refusal> {
    match password.chars().count() < MIN_PASSWORD_CHARS {
        true => Err(Refusal::InvalidPassword),
        false => Ok(()),
    }
}

/// The name of a pet as others see it, if there is anything left of it (PET-3).
fn pet_name(text: String) -> Result<Option<String>, Refusal> {
    // Nobody can see these, and PostgreSQL cannot store all of them.
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let name = text.trim();
    match name.chars().count() {
        0 => Ok(None),
        1..=MAX_PET_NAME_CHARS => Ok(Some(name.to_owned())),
        _ => Err(Refusal::InvalidPetName),
    }
}

/// Reads an account as it is now, and keeps others from changing it until the
/// transaction ends.
pub async fn lock(transaction: &mut Transaction<'_>, user_id: u64) -> toasty::Result<Option<User>> {
    // Toasty cannot lock rows by itself.
    toasty::sql::statement("SELECT FROM users WHERE id = $1 FOR UPDATE")
        .bind(user_id)
        .exec(transaction)
        .await?;
    // A query of its own, because it has to start after the wait for the lock.
    User::filter_by_id(user_id).first().exec(transaction).await
}

/// Keeps others from changing the accounts of a user and someone else until the transaction ends.
/// Both can have been deleted in the meantime.
pub async fn lock_both(
    transaction: &mut Transaction<'_>,
    user_id: u64,
    other_id: u64,
) -> Result<(), Refusal> {
    // Always in the same order, or two people who do something to each other could wait for each
    // other forever.
    for id in [user_id.min(other_id), user_id.max(other_id)] {
        if lock(transaction, id).await?.is_none() {
            return Err(match id == user_id {
                true => Refusal::SignedOut,
                false => Refusal::UnknownUsername,
            });
        }
    }
    Ok(())
}

/// Whether a user has blocked someone else. Lock both before this, so that it stays that way.
pub async fn has_blocked(
    transaction: &mut Transaction<'_>,
    user_id: u64,
    other_id: u64,
) -> toasty::Result<bool> {
    let block = Block::filter_by_blocker_id_and_blocked_id(user_id, other_id);
    Ok(block.first().exec(transaction).await?.is_some())
}

async fn add_sign_in(
    transaction: &mut Transaction<'_>,
    user_id: u64,
    device_name: String,
) -> toasty::Result<Token> {
    let token = Token::random();
    toasty::create!(SignIn {
        user_id: user_id,
        token_hash: token.hash().to_vec(),
        device_name: device_name,
    })
    .exec(transaction)
    .await?;
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pet_name_has_up_to_20_characters() {
        for text in ["", " ", "\t\r\n", "\0"] {
            assert!(matches!(pet_name(text.to_owned()), Ok(None)), "{text:?}");
        }
        for letter in ["x", "é", "🦉"] {
            assert_eq!(pet_name(letter.to_owned()).unwrap().unwrap(), letter);
            let longest = letter.repeat(MAX_PET_NAME_CHARS);
            // What is around it does not count, and neither does what nobody can see.
            let name = pet_name(format!(" \u{7}{longest}\n")).unwrap();
            assert_eq!(name, Some(longest.clone()));
            let refusal = pet_name(format!("{longest}{letter}")).unwrap_err();
            assert!(matches!(refusal, Refusal::InvalidPetName), "{refusal:?}");
        }
        let name = pet_name("<b>Sir Fox</b>".to_owned()).unwrap();
        assert_eq!(name.as_deref(), Some("<b>Sir Fox</b>"));
    }

    #[test]
    fn a_recovery_code_is_easy_to_write_down() {
        let code = RecoveryCode::random().expose();
        let groups: Vec<_> = code.split('-').collect();
        assert_eq!(groups.len(), 4, "{code}");
        for group in groups {
            assert_eq!(group.len(), 5, "{code}");
            assert!(group.bytes().all(|digit| CODE_DIGITS.contains(&digit)));
        }
        assert_ne!(code, RecoveryCode::random().expose());
    }

    #[test]
    fn a_recovery_code_can_be_typed_in_many_ways() {
        let expected = "01234-56789-ABCDE-FGHJK";
        for text in [
            expected,
            "0123456789ABCDEFGHJK",
            "01234-56789-abcde-fghjk",
            " 01234 56789 abcde fghjk\n",
            "o1234\u{2013}56789\u{2013}ABCDE\u{2013}FGHJK",
            "OI234-56789-ABCDE-FGHJK",
            "Ol234-56789-ABCDE-FGHJK",
        ] {
            assert_eq!(RecoveryCode::received(text).expose(), expected, "{text}");
        }
        for text in ["", "-", "🦉", "01234-56789-ABCDE-FGHJ"] {
            assert_ne!(RecoveryCode::received(text).expose(), expected, "{text}");
        }
    }
}
