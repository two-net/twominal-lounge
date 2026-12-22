//! Runs the real program with a config file next to it.

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use support::{TestDatabase, free_port};
use twominal_lounge::config::Config;

/// Complete, but for tests that stop before the database is used.
const VALID: &str = "database.user = 'lounge'\ndatabase.password = 'hunter2-secret'\n";

const READY: &str = "Twominal Lounge is ready\n";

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
    stderr: String,
    /// What it answered at its address, if it was ready.
    page: String,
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

    let mut stdout = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut stdout)
        .unwrap();
    let mut page = String::new();
    if stdout == READY {
        page = open_page(program);
        child.kill().unwrap();
    }
    let mut stderr = String::new();
    let mut pipe = child.stderr.take().unwrap();
    pipe.read_to_string(&mut stderr).unwrap();
    Run {
        code: child.wait().unwrap().code(),
        stdout,
        stderr,
        page,
    }
}

/// Opens the address in the config file next to the program, as a browser does.
fn open_page(program: &Path) -> String {
    let config = program
        .canonicalize()
        .unwrap()
        .with_file_name("config.toml");
    let server = Config::parse(&fs::read_to_string(config).unwrap())
        .unwrap()
        .server;
    let mut connection = TcpStream::connect((server.address, server.port)).unwrap();
    connection.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
    let mut page = String::new();
    connection.read_to_string(&mut page).unwrap();
    page
}

/// Checks that the service stopped, and that its message has `expected` in it
/// and nothing of the password.
fn assert_stops(run: &Run, expected: &str) {
    let Run { stdout, stderr, .. } = run;
    assert_eq!(run.code, Some(1), "{stderr}");
    assert!(stderr.contains(expected), "{stderr}");
    assert!(!stderr.contains("hunter2"), "{stderr}");
    assert!(!stdout.contains("hunter2"), "{stdout}");
}

fn assert_starts(run: &Run) {
    assert_eq!(run.stdout, READY, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    let title = "<title>Twominal Lounge</title>";
    assert!(run.page.contains(title), "{}", run.page);
}

#[tokio::test]
async fn starts_on_a_server_without_the_database_and_starts_again() {
    let database = TestDatabase::new("start").await;
    let folder = folder("start");
    write_config(&folder, &database.config());
    assert_starts(&run(&folder, &[]));

    let tables = database
        .admin(&database.name)
        .await
        .query("SELECT FROM pg_tables WHERE tablename = 'users'", &[])
        .await
        .unwrap();
    assert_eq!(tables.len(), 1);

    let start = Instant::now();
    assert_starts(&run(&folder, &[]));
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[tokio::test]
async fn stops_before_it_uses_the_database_when_the_port_is_taken() {
    let database = TestDatabase::new("port_taken").await;
    let folder = folder("port_taken");
    let config = database.config();
    write_config(&folder, &config);
    let port = Config::parse(&config).unwrap().server.port;
    let _other = TcpListener::bind(("127.0.0.1", port)).unwrap();

    let expected = format!("Cannot listen on 127.0.0.1, port {port}");
    assert_stops(&run(&folder, &[]), &expected);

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
    let port = free_port();
    write_config(
        &folder,
        &format!("{VALID}database.port = 1\nserver.port = {port}"),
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
