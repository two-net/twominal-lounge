//! Runs the real program with a config file next to it.

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use jiff::Timestamp;
use support::{TestDatabase, free_port};
use twominal_lounge::config::Config;
use twominal_lounge::database;
use twominal_lounge::models::{Message, Recipient, User};

/// Complete, but for tests that stop before the database is used.
const VALID: &str = "database.user = 'lounge'\ndatabase.password = 'hunter2-secret'\n";

const READY: &str = "Twominal Lounge is ready\n";

const STARTING: &str = concat!(
    "Twominal Lounge ",
    env!("CARGO_PKG_VERSION"),
    " is starting"
);

/// An empty folder for one test.
fn folder(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// Writes the config file so that only this account can read it.
fn write_config(folder: &Path, text: &str) -> PathBuf {
    let path = folder.join("config.toml");
    fs::write(&path, text).unwrap();
    #[cfg(unix)]
    set_mode(&path, 0o600);
    path
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// What the program did until it was ready or stopped by itself.
struct Run {
    /// The exit code, if it stopped by itself.
    code: Option<i32>,
    stdout: String,
    log: String,
    /// What it answered at its address, if it was ready.
    page: String,
    /// What it told the monitor, if it was ready.
    health: String,
}

impl Run {
    /// The level and the text of each entry in the log. Every line has to be an
    /// entry with a time.
    fn entries(&self) -> Vec<(&str, &str)> {
        let entry = |line| {
            let (time, entry) = str::split_once(line, ' ')?;
            time.parse::<Timestamp>().ok()?;
            entry.trim_start().split_once(' ')
        };
        let entries = self.log.lines().map(entry).collect::<Option<_>>();
        entries.unwrap_or_else(|| panic!("a line is not an entry: {}", self.log))
    }
}

/// Copies the program into the folder and runs it there.
fn run(folder: &Path, env: &[(&str, &str)]) -> Run {
    // Linux will not run a file that is open for writing. A test that starts a
    // program while another test is still copying can cause that, so take turns.
    static TURN: Mutex<()> = Mutex::new(());

    let built = Path::new(env!("CARGO_BIN_EXE_twominal-lounge"));
    let program = folder.join(built.file_name().unwrap());
    let _turn = TURN.lock().unwrap();
    fs::copy(built, &program).unwrap();
    run_program(&program, env)
}

/// Runs the program until it stops by itself or is ready, and then stops it.
fn run_program(program: &Path, env: &[(&str, &str)]) -> Run {
    let mut child = Command::new(program)
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let [mut log, mut page, mut health, mut stdout] = [const { String::new() }; 4];
    let mut lines = BufReader::new(child.stderr.take().unwrap());
    while lines.read_line(&mut log).unwrap() > 0 {
        if log.ends_with(READY) {
            page = open(program, "/");
            health = open(program, "/health");
            child.kill().unwrap();
        }
    }
    let mut pipe = child.stdout.take().unwrap();
    pipe.read_to_string(&mut stdout).unwrap();
    Run {
        code: child.wait().unwrap().code(),
        stdout,
        log,
        page,
        health,
    }
}

/// Opens a path at the address in the config file next to the program, as a
/// browser does.
fn open(program: &Path, path: &str) -> String {
    let config = program
        .canonicalize()
        .unwrap()
        .with_file_name("config.toml");
    let server = Config::parse(&fs::read_to_string(config).unwrap())
        .unwrap()
        .server;
    let mut connection = TcpStream::connect((server.address, server.port)).unwrap();
    write!(connection, "GET {path} HTTP/1.0\r\n\r\n").unwrap();
    let mut answer = String::new();
    connection.read_to_string(&mut answer).unwrap();
    answer
}

/// Checks that the service stopped, and that its message has `expected` in it
/// and nothing of the password.
fn assert_stops(run: &Run, expected: &str) {
    let log = &run.log;
    assert_eq!(run.code, Some(1), "{log}");
    let (level, text) = *run.entries().last().unwrap();
    assert_eq!(level, "ERROR", "{log}");
    assert!(text.contains(expected), "{log}");
    assert!(!log.contains("hunter2"), "{log}");
    assert_eq!(run.stdout, "");
}

fn assert_starts(run: &Run) {
    let log = &run.log;
    assert!(log.ends_with(READY), "{log}");
    assert!(run.entries().iter().all(|entry| entry.0 == "INFO"), "{log}");
    assert!(!log.contains("hunter2"), "{log}");
    assert_eq!(run.stdout, "");
    assert!(run.health.starts_with("HTTP/1.0 200"), "{}", run.health);
    let title = "<title>Twominal Lounge</title>";
    assert!(run.page.contains(title), "{}", run.page);
}

#[tokio::test]
async fn starts_on_a_server_without_the_database_and_starts_again() {
    let database = TestDatabase::new("start").await;
    let folder = folder("start");
    let config = database.config();
    write_config(&folder, &config);
    let first = run(&folder, &[]);
    assert_starts(&first);
    let texts: Vec<_> = first.entries().iter().map(|entry| entry.1).collect();
    assert_eq!(texts[0], STARTING);
    assert_eq!(texts[1], format!("Created database `{}`", database.name));
    assert_eq!(texts[2], "Applied migration `0000_create_tables.sql`");

    let tables = database
        .admin(&database.name)
        .await
        .query("SELECT FROM pg_tables WHERE tablename = 'users'", &[])
        .await
        .unwrap();
    assert_eq!(tables.len(), 1);

    let start = Instant::now();
    let second = run(&folder, &[]);
    assert_starts(&second);
    assert!(start.elapsed() < Duration::from_secs(30));
    // Nothing else is new, so nothing else is logged.
    let port = Config::parse(&config).unwrap().voice.port;
    let voice = format!("Apps send voice and video to 127.0.0.1, port {port}, with UDP and TCP");
    let expected = [
        ("INFO", STARTING),
        ("INFO", &voice),
        ("INFO", READY.trim_end()),
    ];
    assert_eq!(second.entries(), expected);
}

/// Everything in the database, as text.
#[cfg(unix)]
async fn contents(database: &TestDatabase) -> Vec<String> {
    let admin = database.admin(&database.name).await;
    let tables = admin
        .query(
            "SELECT tablename FROM pg_tables WHERE schemaname = 'public' ORDER BY tablename",
            &[],
        )
        .await
        .unwrap();
    let mut contents = Vec::new();
    for table in tables {
        let table: &str = table.get(0);
        let sql = format!("SELECT to_jsonb(t)::text FROM \"{table}\" t ORDER BY 1");
        for row in admin.query(&sql, &[]).await.unwrap() {
            contents.push(format!("{table}: {}", row.get::<_, &str>(0)));
        }
    }
    contents
}

/// Follows the steps for restoring in OPERATING.md.
#[cfg(unix)]
#[tokio::test]
async fn a_backup_can_be_restored_to_a_clean_server() {
    use std::os::unix::fs::PermissionsExt;

    let new_user = async |database: &TestDatabase, name: &str| {
        let config = Config::parse(&database.config()).unwrap();
        let mut db = database::open(&config.database).await.unwrap();
        let user = toasty::create!(User {
            username: name,
            username_lower: name,
            password_hash: "hash",
        });
        let user = user.exec(&mut db).await.unwrap();
        let message = toasty::create!(Message {
            sender_id: user.id,
            recipient: Recipient::Lounge,
            text: "hello, zoë 👋",
        });
        message.exec(&mut db).await.unwrap();
    };
    let original = TestDatabase::new("backup").await;
    new_user(&original, "someone").await;
    let before = contents(&original).await;
    assert!(before.iter().any(|row| row.contains("zoë 👋")));

    let folder = folder("backup");
    let backups = folder.join("backups");
    fs::create_dir(&backups).unwrap();
    for (name, days) in [("old.dump", 14), ("recent.dump", 13)] {
        let file = fs::File::create(backups.join(name)).unwrap();
        let age = Duration::from_secs(days * 24 * 60 * 60 + 60);
        file.set_modified(SystemTime::now() - age).unwrap();
    }
    let names = || {
        let files = fs::read_dir(&backups).unwrap();
        let mut names: Vec<_> = files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    };
    let back_up = |database: &str| {
        let mut command = original.command("sh");
        let command = command.arg("backup.sh").arg(&backups);
        command.env("PGDATABASE", database).status().unwrap()
    };

    assert!(!back_up("missing").success());
    assert_eq!(names(), ["old.dump", "recent.dump"]);
    assert!(back_up(&original.name).success());
    let names = names();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(names[1], "recent.dump");
    let backup = backups.join(&names[0]);
    // It holds everything that users wrote.
    let mode = fs::metadata(&backup).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let clean = TestDatabase::on_a_clean_server("backup").await;
    let name = &clean.name;
    let mut create = clean.command("createdb");
    create.arg(format!("--owner={name}")).arg(name);
    assert!(create.status().unwrap().success());
    let mut restore = clean.command("pg_restore");
    restore
        .arg(format!("--dbname={name}"))
        .args(["--no-owner", "--exit-on-error"])
        .arg(format!("--role={name}"))
        .arg(&backup);
    assert!(restore.status().unwrap().success());

    write_config(&folder, &clean.config());
    let run = run(&folder, &[]);
    assert_starts(&run);
    assert_eq!(run.entries().len(), 3, "{}", run.log);
    assert_eq!(contents(&clean).await, before);
    // New rows get new numbers, so they do not clash with the restored ones.
    new_user(&clean, "newcomer").await;
}

#[tokio::test]
async fn stops_before_it_uses_the_database_when_the_port_is_taken() {
    let database = TestDatabase::new("port_taken").await;
    let folder = folder("port_taken");
    let text = database.config();
    write_config(&folder, &text);
    let config = Config::parse(&text).unwrap();
    for (port, what) in [
        (config.server.port, "listen on"),
        (config.voice.port, "listen for voice on"),
    ] {
        let _other = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let expected = format!("Cannot {what} 127.0.0.1, port {port}");
        assert_stops(&run(&folder, &[]), &expected);
    }

    let created = database
        .admin("postgres")
        .await
        .query(
            "SELECT FROM pg_database WHERE datname = $1",
            &[&database.name],
        )
        .await
        .unwrap();
    assert!(created.is_empty());
}

#[tokio::test]
async fn stops_without_showing_a_password_that_is_wrong() {
    let database = TestDatabase::new("wrong_password").await;
    let folder = folder("wrong_password");
    let config = database.config().replace("hunter2", "wrong-hunter2");
    write_config(&folder, &config);
    let run = run(&folder, &[]);
    assert_stops(&run, "Cannot connect to database");
    assert_stops(&run, "password authentication failed");
}

#[test]
fn stops_when_there_is_no_database_server() {
    let folder = folder("no_server");
    // Nothing can listen on port 1 without special rights.
    let (port, voice_port) = (free_port(), free_port());
    write_config(
        &folder,
        &format!(
            "{VALID}database.port = 1\nserver.port = {port}\nvoice.address = '127.0.0.1'\n\
             voice.port = {voice_port}"
        ),
    );
    assert_stops(&run(&folder, &[]), "on localhost, port 1");
}

#[test]
fn stops_when_the_file_is_missing() {
    let folder = folder("missing_file");
    assert_stops(&run(&folder, &[]), "config.toml is missing");
}

#[test]
fn stops_when_a_required_setting_is_missing() {
    let folder = folder("missing_setting");
    write_config(&folder, "database.password = 'hunter2-secret'");
    assert_stops(&run(&folder, &[]), "`database.user` is required");
}

#[test]
fn stops_when_a_value_is_not_valid() {
    let folder = folder("invalid_value");
    write_config(&folder, &format!("{VALID}server.port = 99999"));
    assert_stops(&run(&folder, &[]), "`server.port` is not valid");
}

#[test]
fn stops_without_showing_a_password_that_lacks_a_quote() {
    let folder = folder("missing_quote");
    write_config(
        &folder,
        "database.user = 'lounge'\ndatabase.password = 'hunter2-secret\n",
    );
    assert_stops(&run(&folder, &[]), "line 2, column");
}

#[tokio::test]
async fn ignores_environment_variables() {
    let env = [
        ("DATABASE_USER", "from_env"),
        ("DATABASE_PASSWORD", "from_env"),
        ("DATABASE_URL", "from_env"),
        ("PGHOST", "from_env"),
        ("PGPORT", "1"),
        ("PGDATABASE", "from_env"),
        ("PGUSER", "from_env"),
        ("PGPASSWORD", "from_env"),
        ("SERVER_PORT", "bad"),
        ("server.port", "bad"),
        ("RUST_LOG", "trace"),
    ];

    let without_password = folder("env_without_password");
    write_config(&without_password, "database.user = 'lounge'");
    assert_stops(
        &run(&without_password, &env),
        "`database.password` is required",
    );

    let database = TestDatabase::new("env").await;
    let valid = folder("env_valid");
    write_config(&valid, &database.config());
    assert_starts(&run(&valid, &env));
}

#[cfg(unix)]
#[tokio::test]
async fn stops_when_other_accounts_can_access_the_file() {
    let database = TestDatabase::new("open_file").await;
    let folder = folder("open_file");
    let config = write_config(&folder, &database.config());
    for mode in [0o644, 0o640, 0o604, 0o620] {
        set_mode(&config, mode);
        assert_stops(&run(&folder, &[]), "chmod 600");
    }
    set_mode(&config, 0o600);
    assert_starts(&run(&folder, &[]));
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_program_uses_the_file_next_to_the_real_one() {
    let database = TestDatabase::new("symlink").await;
    let real = folder("symlink_real");
    write_config(&real, &database.config());
    assert_starts(&run(&real, &[]));

    let link = folder("symlink_link").join("lounge");
    let program = real.join("twominal-lounge");
    std::os::unix::fs::symlink(program, &link).unwrap();
    assert_starts(&run_program(&link, &[]));
}
