//! Accounts, and the devices that are signed in to them.

use std::error::Error;
use std::fmt::{self, Display};
use std::net::IpAddr;
use std::sync::Arc;
use std::thread::available_parallelism;
use std::time::{Duration, Instant};

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use toasty::Db;
use tokio::sync::{Semaphore, broadcast};
use tokio::task::spawn_blocking;
use tokio_postgres::error::SqlState;

use crate::cleanup::days_before;
use crate::config::{Config, is_username};
use crate::database::has_code;
use crate::limit::Limit;
use crate::models::{SignIn, User};

/// Characters, not bytes (ACC-3).
const MIN_PASSWORD_CHARS: usize = 12;

/// Failed sign-ins for each account in a minute (SEC-5).
const MAX_FAILED_SIGN_INS: usize = 5;

/// New accounts for each network address in an hour (SEC-5).
const MAX_SIGN_UPS: usize = 20;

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

/// Why someone was not signed up or signed in, ready to show to them.
#[derive(Debug)]
pub enum Refusal {
    InvalidUsername,
    InvalidPassword,
    UsernameTaken,
    WrongPassword,
    TooManyFailedSignIns,
    TooManySignUps,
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
            Self::UsernameTaken => "This username is taken. Choose another one.",
            // The same for a name that nobody has.
            Self::WrongPassword => "The username or the password is wrong.",
            Self::TooManyFailedSignIns => {
                "Too many failed sign-ins for this account. Try again in a minute."
            }
            Self::TooManySignUps => {
                "Too many new accounts from your network. Try again in an hour."
            }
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
    session_days: u32,
    /// By user ID.
    failed_sign_ins: Limit<u64>,
    sign_ups: Limit<IpAddr>,
    /// Hashing one password takes 19 MiB of memory, so only a few can be hashed
    /// at the same time.
    hashing: Arc<Semaphore>,
    sign_outs: broadcast::Sender<TokenHash>,
}

impl Accounts {
    pub fn new(db: Db, config: &Config) -> Self {
        let cores = available_parallelism().map_or(1, usize::from);
        Self {
            db,
            session_days: config.session.days,
            failed_sign_ins: Limit::new(MAX_FAILED_SIGN_INS, Duration::from_secs(60)),
            sign_ups: Limit::new(MAX_SIGN_UPS, Duration::from_secs(60 * 60)),
            hashing: Arc::new(Semaphore::new(cores)),
            sign_outs: broadcast::Sender::new(SIGN_OUT_BACKLOG),
        }
    }

    /// Creates an account and signs the device in to it.
    pub async fn sign_up(
        &self,
        username: &str,
        password: String,
        address: IpAddr,
        device_name: String,
    ) -> Result<Token, Refusal> {
        if !is_username(username) {
            return Err(Refusal::InvalidUsername);
        }
        if password.chars().count() < MIN_PASSWORD_CHARS {
            return Err(Refusal::InvalidPassword);
        }
        if self.find(username).await?.is_some() {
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
    ) -> Result<Token, Refusal> {
        let password_hash = self
            .hash_slowly(move || {
                let hash = Argon2::default().hash_password(password.as_bytes());
                hash.expect("the standard settings are valid").to_string()
            })
            .await;

        let mut db = self.db.clone();
        let mut transaction = db.transaction().await?;
        let user = toasty::create!(User {
            username: username,
            username_lower: username.to_ascii_lowercase(),
            password_hash: password_hash,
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
        let token = Token::random();
        toasty::create!(SignIn {
            user_id: user.id,
            token_hash: token.hash().to_vec(),
            device_name: device_name,
        })
        .exec(&mut transaction)
        .await?;
        transaction.commit().await?;
        Ok(token)
    }

    /// Signs a device in to an account that exists.
    pub async fn sign_in(
        &self,
        username: &str,
        password: String,
        device_name: String,
    ) -> Result<Token, Refusal> {
        let Some(user) = self.find(username).await? else {
            return Err(Refusal::WrongPassword);
        };

        // Once there are too many, not even the right password works. Anything
        // else would tell a stranger when they have found it.
        let now = Instant::now();
        if !self.failed_sign_ins.take(user.id, now) {
            return Err(Refusal::TooManyFailedSignIns);
        }
        let is_right = self
            .hash_slowly(move || {
                Argon2::default()
                    .verify_password(password.as_bytes(), user.password_hash.as_str())
                    .is_ok()
            })
            .await;
        if !is_right {
            return Err(Refusal::WrongPassword);
        }
        self.failed_sign_ins.give_back(&user.id, now);

        let token = Token::random();
        toasty::create!(SignIn {
            user_id: user.id,
            token_hash: token.hash().to_vec(),
            device_name: device_name,
        })
        .exec(&mut self.db.clone())
        .await?;
        Ok(token)
    }

    /// Tells whose device this is, if it is still signed in, and notes that it
    /// was used now (ACC-6).
    pub async fn resume(&self, token: &Token) -> toasty::Result<Option<String>> {
        let mut db = self.db.clone();
        let now = Timestamp::now();
        // The clean-up only runs once a day, so expired sign-ins can be there.
        let current = || {
            let oldest = days_before(now, self.session_days);
            SignIn::filter_by_token_hash(token.hash().to_vec())
                .filter(SignIn::fields().last_used_at().ge(oldest))
        };
        current().update().last_used_at(now).exec(&mut db).await?;
        let sign_in = current()
            .include(SignIn::fields().user())
            .first()
            .exec(&mut db)
            .await?;
        Ok(sign_in.map(|sign_in| sign_in.user.get().username.clone()))
    }

    /// Ends the sign-in of a device, and every connection that uses it.
    pub async fn sign_out(&self, token: &Token) -> toasty::Result<()> {
        let hash = token.hash();
        SignIn::filter_by_token_hash(hash.to_vec())
            .delete()
            .exec(&mut self.db.clone())
            .await?;
        // An error only means that nobody is connected.
        let _ = self.sign_outs.send(hash);
        Ok(())
    }

    /// Reports every sign-out from now on.
    pub fn sign_outs(&self) -> broadcast::Receiver<TokenHash> {
        self.sign_outs.subscribe()
    }

    async fn find(&self, username: &str) -> toasty::Result<Option<User>> {
        User::filter_by_username_lower(username.to_ascii_lowercase())
            .first()
            .exec(&mut self.db.clone())
            .await
    }

    /// Does slow work with a password, away from everything else that runs.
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
