//! The service's settings, read once at start from one file next to the program.
//!
//! Nothing here reads environment variables or any other file (CFG-2), and no
//! error message repeats a value from the file, because that value could be the
//! database password (CFG-3).

use std::fmt::{self, Display};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::net::{IpAddr, Ipv4Addr};
use std::ops::RangeInclusive;
use std::path::Path;

use toml::{Table, Value};

pub const FILE_NAME: &str = "config.toml";
pub const SAMPLE_FILE_NAME: &str = "config.sample.toml";

/// Upper limit for every number except ports. It is far above any sensible
/// setting and keeps sums such as total EXP well inside 64 bits.
const MAX: u32 = 1_000_000;

/// The longest name PostgreSQL keeps. It silently cuts longer ones short.
const MAX_POSTGRES_NAME_BYTES: usize = 63;

#[derive(Debug, PartialEq)]
pub struct Config {
    pub server: Server,
    pub database: Database,
    /// Usernames that have the admin role, as written in the file. Usernames
    /// are unique regardless of capitals, so compare them that way.
    pub admins: Vec<String>,
    pub lounge: Lounge,
    pub session: Session,
    pub presence: Presence,
    pub chat: Chat,
    pub voice: Voice,
    pub share: Share,
    pub combat: Combat,
    pub pvp: Pvp,
    pub training: Training,
}

#[derive(Debug, PartialEq)]
pub struct Server {
    /// Network address the service listens on.
    pub address: IpAddr,
    /// Port the service listens on.
    pub port: u16,
}

#[derive(Debug, PartialEq)]
pub struct Database {
    /// PostgreSQL server.
    pub host: String,
    /// PostgreSQL port.
    pub port: u16,
    /// Database, created at first start if missing.
    pub name: String,
    /// Database account.
    pub user: String,
    /// Database password.
    pub password: Password,
}

#[derive(Debug, PartialEq)]
pub struct Lounge {
    /// Most people in the lounge at once.
    pub capacity: u32,
}

#[derive(Debug, PartialEq)]
pub struct Session {
    /// Days a device stays signed in without use.
    pub days: u32,
}

#[derive(Debug, PartialEq)]
pub struct Presence {
    /// Minutes without activity before a user is Away.
    pub away_minutes: u32,
}

#[derive(Debug, PartialEq)]
pub struct Chat {
    /// Days that lounge and direct messages are kept.
    pub retention_days: u32,
}

#[derive(Debug, PartialEq)]
pub struct Voice {
    /// The public address of this service, which browsers send voice and video to. If it is
    /// not set, that is the address of this computer.
    pub address: Option<IpAddr>,
    /// Port for voice and video, for both UDP and TCP. Never the same as `server.port`.
    pub port: u16,
    /// Distance up to which voices are at full volume. Always less than
    /// `range_tiles`.
    pub full_volume_tiles: f64,
    /// Distance at which voices reach silence and connections end.
    pub range_tiles: f64,
    /// Most people in a meeting room; elsewhere, a user plus everyone they are
    /// connected to.
    pub max_people: u32,
}

#[derive(Debug, PartialEq)]
pub struct Share {
    /// Time before a finished line fades.
    pub fade_seconds: f64,
}

#[derive(Debug, PartialEq)]
pub struct Combat {
    /// Health taken by one hit from a level 1 user.
    pub damage: f64,
    /// How far an attack reaches.
    pub reach_tiles: f64,
    /// Shortest time between two attacks.
    pub cooldown_ms: u32,
}

#[derive(Debug, PartialEq)]
pub struct Pvp {
    /// Health of a level 1 user.
    pub health: f64,
    /// Time without being hit before health refills.
    pub heal_seconds: f64,
    /// Time spent knocked out.
    pub knockout_seconds: f64,
    /// Protection after arriving or getting up.
    pub protect_seconds: f64,
}

#[derive(Debug, PartialEq)]
pub struct Training {
    /// Health of a dummy.
    pub dummy_health: f64,
    /// Time before a beaten dummy comes back.
    pub respawn_seconds: f64,
    /// EXP for beating a dummy.
    pub exp_per_dummy: u32,
    /// EXP step in the level formula: level n to n + 1 takes n times this.
    pub level_step: u32,
    /// Highest level.
    pub max_level: u32,
    /// Extra health and damage for each level above 1, as a percentage of the
    /// level 1 values.
    pub strength_percent: f64,
}

/// A password that cannot be printed by accident.
#[derive(PartialEq)]
pub struct Password(String);

impl Password {
    /// The password itself. Never log it or put it in an error message.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Why the settings could not be used, ready to show to the operator.
#[derive(Debug)]
pub struct ConfigError(String);

impl ConfigError {
    fn missing(name: &str) -> Self {
        Self(format!("`{name}` is required but missing"))
    }

    fn invalid(name: &str, expected: impl Display) -> Self {
        Self(format!("`{name}` is not valid: expected {expected}"))
    }
}

impl Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Reads the config file next to the program. Call it once, at start.
    pub fn load() -> Result<Self, ConfigError> {
        // Following symlinks makes "next to the program" mean the same folder
        // on every system; `current_exe` alone differs between them.
        let program = std::env::current_exe()
            .and_then(|path| path.canonicalize())
            .map_err(|error| ConfigError(format!("Cannot locate the program's folder: {error}")))?;
        let path = program.with_file_name(FILE_NAME);

        let text = read_private(&path)?;
        Self::parse(&text)
            .map_err(|error| ConfigError(format!("Config file {}: {error}", path.display())))
    }

    /// Reads the settings from the text of a config file.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut s = Settings::parse(text)?;

        let config = Self {
            server: Server {
                address: s.ip_address("server.address", Ipv4Addr::UNSPECIFIED.into())?,
                port: s.whole("server.port", 8080, 1..=u16::MAX)?,
            },
            database: Database {
                host: s.text("database.host", "localhost", usize::MAX)?,
                port: s.whole("database.port", 5432, 1..=u16::MAX)?,
                name: s.text("database.name", "twominal_lounge", MAX_POSTGRES_NAME_BYTES)?,
                user: s.required_text("database.user", MAX_POSTGRES_NAME_BYTES)?,
                password: Password(s.required_text("database.password", usize::MAX)?),
            },
            admins: s.usernames("admins")?,
            lounge: Lounge {
                capacity: s.whole("lounge.capacity", 200, 1..=MAX)?,
            },
            session: Session {
                days: s.whole("session.days", 30, 1..=MAX)?,
            },
            presence: Presence {
                away_minutes: s.whole("presence.away_minutes", 10, 1..=MAX)?,
            },
            chat: Chat {
                retention_days: s.whole("chat.retention_days", 30, 1..=MAX)?,
            },
            voice: Voice {
                address: s.public_address("voice.address")?,
                port: s.whole("voice.port", 8081, 1..=u16::MAX)?,
                full_volume_tiles: s.above_zero("voice.full_volume_tiles", 3.0)?,
                range_tiles: s.above_zero("voice.range_tiles", 6.0)?,
                max_people: s.whole("voice.max_people", 10, 2..=MAX)?,
            },
            share: Share {
                fade_seconds: s.zero_or_more("share.fade_seconds", 5.0)?,
            },
            combat: Combat {
                damage: s.above_zero("combat.damage", 10.0)?,
                reach_tiles: s.above_zero("combat.reach_tiles", 1.5)?,
                cooldown_ms: s.whole("combat.cooldown_ms", 500, 1..=MAX)?,
            },
            pvp: Pvp {
                health: s.above_zero("pvp.health", 100.0)?,
                heal_seconds: s.above_zero("pvp.heal_seconds", 10.0)?,
                knockout_seconds: s.zero_or_more("pvp.knockout_seconds", 3.0)?,
                protect_seconds: s.zero_or_more("pvp.protect_seconds", 5.0)?,
            },
            training: Training {
                dummy_health: s.above_zero("training.dummy_health", 50.0)?,
                respawn_seconds: s.zero_or_more("training.respawn_seconds", 3.0)?,
                exp_per_dummy: s.whole("training.exp_per_dummy", 10, 1..=MAX)?,
                level_step: s.whole("training.level_step", 100, 1..=MAX)?,
                max_level: s.whole("training.max_level", 50, 1..=MAX)?,
                strength_percent: s.zero_or_more("training.strength_percent", 2.0)?,
            },
        };
        s.reject_unknown()?;

        // Voices fade between the two distances, so there must be a gap.
        if config.voice.full_volume_tiles >= config.voice.range_tiles {
            return Err(ConfigError::invalid(
                "voice.full_volume_tiles",
                "a number below `voice.range_tiles`",
            ));
        }
        // Voice uses TCP too, so the two cannot share a port.
        if config.voice.port == config.server.port {
            return Err(ConfigError::invalid(
                "voice.port",
                "another port than `server.port`",
            ));
        }
        Ok(config)
    }
}

/// Reads the file, unless accounts other than its owner have access to it.
fn read_private(path: &Path) -> Result<String, ConfigError> {
    let cannot_read = |error: std::io::Error| match error.kind() {
        ErrorKind::NotFound => ConfigError(format!(
            "Config file {} is missing. Create it from {SAMPLE_FILE_NAME}",
            path.display()
        )),
        _ => ConfigError(format!(
            "Config file {} cannot be read: {error}",
            path.display()
        )),
    };
    let mut file = File::open(path).map_err(cannot_read)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = file.metadata().map_err(cannot_read)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(ConfigError(format!(
                "Config file {0} is open to other accounts (mode {1:03o}), and it holds the \
                 database password. Run: chmod 600 '{0}'",
                path.display(),
                mode & 0o777
            )));
        }
    }

    let mut text = String::new();
    file.read_to_string(&mut text).map_err(cannot_read)?;
    Ok(text)
}

/// The settings in the file that have not been taken out yet.
struct Settings(Table);

impl Settings {
    fn parse(text: &str) -> Result<Self, ConfigError> {
        // The toml error quotes the line it stopped at, which can be the line
        // with the password. Only its position may leave this function.
        text.parse::<Table>().map(Self).map_err(|error| {
            let place = match error.span() {
                Some(span) => {
                    let (line, column) = position(text, span.start);
                    format!("line {line}, column {column} is not valid")
                }
                None => "the file is not valid TOML".to_owned(),
            };
            ConfigError(format!(
                "{place}. Each line must be `name = value`, with text in quotes"
            ))
        })
    }

    /// Takes a setting out by its full name, such as `server.port`.
    fn take(&mut self, name: &str) -> Result<Option<Value>, ConfigError> {
        let Some((group, key)) = name.split_once('.') else {
            return Ok(self.0.remove(name));
        };
        match self.0.get_mut(group) {
            None => Ok(None),
            Some(Value::Table(settings)) => Ok(settings.remove(key)),
            Some(_) => Err(ConfigError::invalid(group, "a group of settings")),
        }
    }

    /// Reports the first setting nobody took, so that a typing mistake is not
    /// silently replaced by a starting value.
    fn reject_unknown(&self) -> Result<(), ConfigError> {
        for (name, value) in &self.0 {
            let unknown = match value {
                Value::Table(group) => match group.keys().next() {
                    Some(key) => format!("{name}.{key}"),
                    None => continue,
                },
                _ => name.clone(),
            };
            return Err(ConfigError(format!("`{unknown}` is not a known setting")));
        }
        Ok(())
    }

    fn whole<T>(
        &mut self,
        name: &str,
        default: T,
        range: RangeInclusive<T>,
    ) -> Result<T, ConfigError>
    where
        T: TryFrom<i64> + PartialOrd + Display,
    {
        let Some(value) = self.take(name)? else {
            return Ok(default);
        };
        value
            .as_integer()
            .and_then(|number| T::try_from(number).ok())
            .filter(|number| range.contains(number))
            .ok_or_else(|| {
                let (low, high) = (range.start(), range.end());
                ConfigError::invalid(name, format!("a whole number from {low} to {high}"))
            })
    }

    fn above_zero(&mut self, name: &str, default: f64) -> Result<f64, ConfigError> {
        let expected = format!("a number above 0 and up to {MAX}");
        self.decimal(name, default, &expected, |number| number > 0.0)
    }

    fn zero_or_more(&mut self, name: &str, default: f64) -> Result<f64, ConfigError> {
        let expected = format!("a number from 0 to {MAX}");
        self.decimal(name, default, &expected, |number| number >= 0.0)
    }

    fn decimal(
        &mut self,
        name: &str,
        default: f64,
        expected: &str,
        is_high_enough: fn(f64) -> bool,
    ) -> Result<f64, ConfigError> {
        let number = match self.take(name)? {
            None => return Ok(default),
            Some(Value::Integer(number)) => number as f64,
            Some(Value::Float(number)) => number,
            Some(_) => return Err(ConfigError::invalid(name, expected)),
        };
        // TOML has `nan` and `inf`; neither passes both comparisons.
        if is_high_enough(number) && number <= f64::from(MAX) {
            Ok(number)
        } else {
            Err(ConfigError::invalid(name, expected))
        }
    }

    fn text(&mut self, name: &str, default: &str, max_bytes: usize) -> Result<String, ConfigError> {
        match self.take(name)? {
            None => Ok(default.to_owned()),
            Some(value) => checked_text(name, value, max_bytes),
        }
    }

    fn required_text(&mut self, name: &str, max_bytes: usize) -> Result<String, ConfigError> {
        let value = self.take(name)?.ok_or_else(|| ConfigError::missing(name))?;
        checked_text(name, value, max_bytes)
    }

    fn ip_address(&mut self, name: &str, default: IpAddr) -> Result<IpAddr, ConfigError> {
        let Some(value) = self.take(name)? else {
            return Ok(default);
        };
        value
            .as_str()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| ConfigError::invalid(name, "an IP address in quotes"))
    }

    /// An address that others can connect to. Empty text is the same as leaving it out.
    fn public_address(&mut self, name: &str) -> Result<Option<IpAddr>, ConfigError> {
        let value = self.take(name)?;
        let text = match &value {
            None => "",
            Some(Value::String(text)) => text,
            // Never an address
            Some(_) => "-",
        };
        if text.is_empty() {
            return Ok(None);
        }
        let address = text.parse().ok();
        let address = address.filter(|address: &IpAddr| {
            // These stand for every address, or for many computers.
            !address.is_unspecified() && !address.is_multicast()
        });
        let expected = "the IP address of one computer in quotes";
        address
            .map(Some)
            .ok_or_else(|| ConfigError::invalid(name, expected))
    }

    fn usernames(&mut self, name: &str) -> Result<Vec<String>, ConfigError> {
        let Some(value) = self.take(name)? else {
            return Ok(Vec::new());
        };
        let usernames = match value {
            Value::Array(items) => items
                .into_iter()
                .map(|item| match item {
                    Value::String(text) if is_username(&text) => Some(text),
                    _ => None,
                })
                .collect(),
            _ => None,
        };
        usernames.ok_or_else(|| {
            ConfigError::invalid(
                name,
                "a list of usernames in quotes, each with 3 to 20 letters A to Z, digits or \
                 underscores",
            )
        })
    }
}

fn checked_text(name: &str, value: Value, max_bytes: usize) -> Result<String, ConfigError> {
    match value {
        Value::String(text) if !text.is_empty() && text.len() <= max_bytes => Ok(text),
        _ if max_bytes == usize::MAX => Err(ConfigError::invalid(
            name,
            "text in quotes that is not empty",
        )),
        _ => Err(ConfigError::invalid(
            name,
            format!("text in quotes, 1 to {max_bytes} bytes long"),
        )),
    }
}

/// The username rule for accounts (ACC-2).
pub fn is_username(text: &str) -> bool {
    (3..=20).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The line and column of a byte offset, both counted from 1.
fn position(text: &str, offset: usize) -> (usize, usize) {
    let before = &text.as_bytes()[..offset.min(text.len())];
    let line_start = before
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |newline| newline + 1);
    let line = before.iter().filter(|&&byte| byte == b'\n').count() + 1;
    let column = String::from_utf8_lossy(&before[line_start..])
        .chars()
        .count()
        + 1;
    (line, column)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUIRED: &str = "database.user = 'lounge'\ndatabase.password = 'hunter2-secret'\n";

    /// The error for a file that has the required settings plus `extra`.
    fn error_with(extra: &str) -> String {
        match Config::parse(&format!("{REQUIRED}{extra}")) {
            Ok(_) => panic!("accepted: {extra}"),
            Err(error) => error.to_string(),
        }
    }

    fn starting_values() -> Config {
        Config {
            server: Server {
                address: "0.0.0.0".parse().unwrap(),
                port: 8080,
            },
            database: Database {
                host: "localhost".into(),
                port: 5432,
                name: "twominal_lounge".into(),
                user: "lounge".into(),
                password: Password("hunter2-secret".into()),
            },
            admins: vec![],
            lounge: Lounge { capacity: 200 },
            session: Session { days: 30 },
            presence: Presence { away_minutes: 10 },
            chat: Chat { retention_days: 30 },
            voice: Voice {
                address: None,
                port: 8081,
                full_volume_tiles: 3.0,
                range_tiles: 6.0,
                max_people: 10,
            },
            share: Share { fade_seconds: 5.0 },
            combat: Combat {
                damage: 10.0,
                reach_tiles: 1.5,
                cooldown_ms: 500,
            },
            pvp: Pvp {
                health: 100.0,
                heal_seconds: 10.0,
                knockout_seconds: 3.0,
                protect_seconds: 5.0,
            },
            training: Training {
                dummy_health: 50.0,
                respawn_seconds: 3.0,
                exp_per_dummy: 10,
                level_step: 100,
                max_level: 50,
                strength_percent: 2.0,
            },
        }
    }

    #[test]
    fn settings_left_out_use_their_starting_values() {
        assert_eq!(Config::parse(REQUIRED).unwrap(), starting_values());
    }

    #[test]
    fn settings_in_the_file_replace_the_starting_values() {
        let config = Config::parse(
            r#"
            admins = ["Two", "night_owl"]

            [server]
            address = "::1"
            port = 9000

            [database]
            user = "lounge"
            password = "hunter2-secret"

            [voice]
            address = "203.0.113.5"
            port = 40000

            [combat]
            damage = 12.5
            reach_tiles = 2

            [pvp]
            protect_seconds = 0
            "#,
        )
        .unwrap();

        let mut expected = starting_values();
        expected.admins = vec!["Two".into(), "night_owl".into()];
        expected.server.address = "::1".parse().unwrap();
        expected.server.port = 9000;
        expected.voice.address = Some("203.0.113.5".parse().unwrap());
        expected.voice.port = 40000;
        expected.combat.damage = 12.5;
        expected.combat.reach_tiles = 2.0;
        expected.pvp.protect_seconds = 0.0;
        assert_eq!(config, expected);
        assert_eq!(config.database.password.expose(), "hunter2-secret");
    }

    #[test]
    fn a_missing_or_empty_required_setting_is_named() {
        let cases = [
            ("", "`database.user` is required but missing"),
            (
                "database.user = 'lounge'",
                "`database.password` is required but missing",
            ),
            (
                "database.user = ''\ndatabase.password = 'x'",
                "`database.user` is not valid",
            ),
            (
                "database.user = 'lounge'\ndatabase.password = ''",
                "`database.password` is not valid",
            ),
        ];
        for (text, expected) in cases {
            let error = Config::parse(text).unwrap_err().to_string();
            assert!(error.contains(expected), "{text:?} gave: {error}");
        }
    }

    #[test]
    fn an_invalid_value_is_named() {
        let long_name = format!("database.name = '{}'", "x".repeat(64));
        let cases = [
            ("server.address = 'localhost'", "server.address"),
            ("server.address = 1", "server.address"),
            ("server.port = 0", "server.port"),
            ("server.port = 65536", "server.port"),
            ("server.port = '8080'", "server.port"),
            ("server.port = 8080.0", "server.port"),
            ("database.host = ''", "database.host"),
            ("database.port = -1", "database.port"),
            (&long_name, "database.name"),
            ("admins = 'Two'", "admins"),
            ("admins = ['Two', 'no spaces']", "admins"),
            ("admins = ['ab']", "admins"),
            ("admins = ['zoë']", "admins"),
            ("admins = [12345]", "admins"),
            ("lounge.capacity = 0", "lounge.capacity"),
            ("session.days = 1000001", "session.days"),
            ("presence.away_minutes = 0", "presence.away_minutes"),
            ("chat.retention_days = true", "chat.retention_days"),
            ("voice.address = 'lounge.example'", "voice.address"),
            ("voice.address = '0.0.0.0'", "voice.address"),
            ("voice.address = '224.0.0.1'", "voice.address"),
            ("voice.address = 1", "voice.address"),
            ("voice.port = 0", "voice.port"),
            ("voice.port = 8080", "voice.port"),
            ("server.port = 8081", "voice.port"),
            ("voice.max_people = 1", "voice.max_people"),
            ("voice.range_tiles = 0", "voice.range_tiles"),
            ("share.fade_seconds = -0.5", "share.fade_seconds"),
            ("combat.damage = nan", "combat.damage"),
            ("combat.reach_tiles = inf", "combat.reach_tiles"),
            ("combat.cooldown_ms = 0", "combat.cooldown_ms"),
            ("pvp.health = '100'", "pvp.health"),
            ("training.max_level = 1.5", "training.max_level"),
            ("training = 5", "training"),
        ];
        for (extra, name) in cases {
            let error = error_with(extra);
            assert!(
                error.contains(&format!("`{name}` is not valid")),
                "{extra:?} gave: {error}"
            );
        }
    }

    #[test]
    fn voices_need_distance_to_fade_over() {
        for extra in [
            "voice.full_volume_tiles = 6",
            "voice.range_tiles = 2",
            "voice.full_volume_tiles = 9\nvoice.range_tiles = 8",
        ] {
            let error = error_with(extra);
            assert!(error.contains("`voice.full_volume_tiles`"), "{error}");
            assert!(error.contains("`voice.range_tiles`"), "{error}");
        }
    }

    #[test]
    fn an_unknown_setting_is_named() {
        for (extra, name) in [
            ("pvp.heatlh = 50", "pvp.heatlh"),
            ("port = 8080", "port"),
            ("[mail]\nhost = 'x'", "mail.host"),
            ("[training]\nadmins = ['Two']", "training.admins"),
        ] {
            let error = error_with(extra);
            assert!(
                error.contains(&format!("`{name}` is not a known setting")),
                "{extra:?} gave: {error}"
            );
        }
    }

    #[test]
    fn a_line_that_cannot_be_read_is_located() {
        let error = error_with("server.port = \n");
        assert!(error.contains("line 3, column"), "{error}");
    }

    #[test]
    fn the_password_is_never_shown() {
        for line in [
            "database.password = \"hunter2",
            "database.password = hunter2",
            "database.password = 'hunter2' hunter2",
            "database.password = \"hunter2\\q\"",
            "database.password = 'hunter2'\ndatabase.password = 'hunter2'",
            "database.password = ['hunter2']",
            "database.password = { hunter2 = 'hunter2' }",
            "database.password.hunter2 = 'hunter2'",
            "database.password = 'hunter2'\nserver.port = 'hunter2'",
        ] {
            let error = Config::parse(&format!("database.user = 'lounge'\n{line}\n")).unwrap_err();
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains("hunter2"), "{line:?} gave: {shown}");
        }

        let error =
            Config::parse("database.user = 'lounge'\ndatabase.password = 90210").unwrap_err();
        assert!(error.to_string().contains("`database.password`"));
        assert!(!format!("{error} {error:?}").contains("90210"));

        let shown = format!("{:?}", Config::parse(REQUIRED).unwrap());
        assert!(shown.contains("[redacted]"));
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn the_sample_file_matches_the_code() {
        let sample = include_str!("../config.sample.toml");
        assert!(sample.contains("\ndatabase.password = \"\"\n"));

        let unedited = Config::parse(sample).unwrap_err().to_string();
        assert!(unedited.contains("`database.user`"), "{unedited}");

        // Settings are commented out as `#name = value`, notes as `# text`.
        let switched_on: String = sample
            .lines()
            .map(|line| match line.strip_prefix('#') {
                Some(setting) if setting.starts_with(|c: char| c.is_ascii_lowercase()) => setting,
                _ => line,
            })
            .map(|line| match line {
                "database.user = \"\"" => "database.user = 'lounge'",
                "database.password = \"\"" => "database.password = 'hunter2-secret'",
                _ => line,
            })
            .flat_map(|line| [line, "\n"])
            .collect();
        assert_eq!(Config::parse(&switched_on).unwrap(), starting_values());

        let settings = switched_on
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .count();
        assert_eq!(settings, 31);
    }
}
