//! Runs the real program with a config file next to it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;

const VALID: &str = "database.user = 'lounge'\ndatabase.password = 'hunter2-secret'\n";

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

/// Copies the program into the folder and runs it there.
fn run(folder: &Path, env: &[(&str, &str)]) -> Output {
    // Linux will not run a file that is open for writing. A test that starts a
    // program while another test is still copying can cause that, so take turns.
    static TURN: Mutex<()> = Mutex::new(());

    let built = Path::new(env!("CARGO_BIN_EXE_twominal-lounge"));
    let program = folder.join(built.file_name().unwrap());
    let child = {
        let _turn = TURN.lock().unwrap();
        fs::copy(built, &program).unwrap();
        Command::new(&program)
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    child.wait_with_output().unwrap()
}

/// Checks that the service stopped, and that its message has `expected` in it
/// and nothing of the password.
fn assert_stops(output: &Output, expected: &str) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(expected), "{stderr}");
    assert!(!stderr.contains("hunter2"), "{stderr}");
    assert!(!stdout.contains("hunter2"), "{stdout}");
}

fn assert_starts(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
}

#[test]
fn starts_with_only_the_required_settings() {
    let folder = folder("only_required");
    write_config(&folder, VALID);
    assert_starts(&run(&folder, &[]));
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

#[test]
fn ignores_environment_variables() {
    let env = [
        ("DATABASE_USER", "from_env"),
        ("DATABASE_PASSWORD", "from_env"),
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

    let valid = folder("env_valid");
    write_config(&valid, VALID);
    assert_starts(&run(&valid, &env));
}

#[cfg(unix)]
#[test]
fn stops_when_other_accounts_can_access_the_file() {
    let folder = folder("open_file");
    let config = write_config(&folder, VALID);
    for mode in [0o644, 0o640, 0o604, 0o620] {
        set_mode(&config, mode);
        assert_stops(&run(&folder, &[]), "chmod 600");
    }
    set_mode(&config, 0o600);
    assert_starts(&run(&folder, &[]));
}

#[cfg(unix)]
#[test]
fn a_symlinked_program_uses_the_file_next_to_the_real_one() {
    let real = folder("symlink_real");
    write_config(&real, VALID);
    assert_starts(&run(&real, &[]));

    let link = folder("symlink_link").join("lounge");
    let program = real.join("twominal-lounge");
    std::os::unix::fs::symlink(program, &link).unwrap();
    assert_starts(&Command::new(&link).output().unwrap());
}
