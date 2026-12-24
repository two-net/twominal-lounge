//! Signs up, signs in, signs out, recovers and deletes accounts as people do, with
//! a real database.

mod service;
mod support;

use std::time::Duration;

use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use reqwest::{Response, StatusCode};
use serde_json::json;
use service::{PASSWORD, Service, appearance, assert_ends, cookie, next, recovery_code};
use support::add_records;
use toasty::Db;
use tokio::time::{sleep, timeout};
use tokio_postgres::Client;
use twominal_lounge::models::{Block, Message, Pet, Recipient, Report, SignIn, User};

const NEW_PASSWORD: &str = "a brand new password";

/// Checks that someone was refused, and that the message has `expected` in it.
async fn assert_refused(response: Response, status: StatusCode, expected: &str) {
    assert_eq!(response.status(), status);
    assert!(!response.headers().contains_key("set-cookie"));
    let text = response.text().await.unwrap();
    assert!(text.contains(expected), "{text}");
}

async fn sign_ins(db: &mut Db) -> Vec<SignIn> {
    SignIn::all().exec(db).await.unwrap()
}

/// The only account there is.
async fn only_user(db: &mut Db) -> User {
    let mut users = User::all().exec(db).await.unwrap();
    assert_eq!(users.len(), 1);
    users.remove(0)
}

async fn id_of(db: &mut Db, username: &str) -> u64 {
    let user = User::filter_by_username_lower(username).first();
    user.exec(db).await.unwrap().unwrap().id
}

/// Every table that holds something about users.
const TABLES: [&str; 6] = ["users", "sign_ins", "pets", "messages", "blocks", "reports"];

/// How many rows each table has.
async fn count_rows(admin: &Client) -> Vec<i64> {
    let mut counts = Vec::new();
    for table in TABLES {
        let count = format!("SELECT count(*) FROM {table}");
        counts.push(admin.query_one(&count, &[]).await.unwrap().get(0));
    }
    counts
}

/// Makes the accounts look as if they were created before there were recovery
/// codes.
async fn remove_codes(db: &mut Db) {
    let update = User::all().update().recovery_code_hash(None::<String>);
    update.exec(db).await.unwrap();
}

/// Makes it look as if every device was last used some time ago.
async fn set_last_use(db: &mut Db, ago: SignedDuration) {
    let last_use = Timestamp::now() - ago;
    let update = SignIn::all().update().last_used_at(last_use);
    update.exec(db).await.unwrap();
}

/// Keeps every account locked. Requests can do all their slow work, and then wait
/// in line to change an account, so tests know what happens at the same moment.
struct Lock {
    holder: Client,
    observer: Client,
}

impl Lock {
    async fn new(service: &Service) -> Self {
        let database = &service.database;
        let holder = database.admin(&database.name).await;
        let lock = "BEGIN; SELECT FROM users FOR UPDATE";
        holder.batch_execute(lock).await.unwrap();
        let observer = database.admin(&database.name).await;
        Self { holder, observer }
    }

    /// Returns once this many requests are in line.
    async fn wait_for(&self, requests: i64) {
        let count = "SELECT count(*) FROM pg_stat_activity
            WHERE datname = current_database() AND wait_event_type = 'Lock'";
        let wait = async {
            while self
                .observer
                .query_one(count, &[])
                .await
                .unwrap()
                .get::<_, i64>(0)
                < requests
            {
                sleep(Duration::from_millis(10)).await;
            }
        };
        timeout(Duration::from_secs(10), wait).await.unwrap();
    }

    /// Lets the requests go on, once this many are in line.
    async fn release_at(&self, requests: i64) {
        self.wait_for(requests).await;
        self.holder.batch_execute("COMMIT").await.unwrap();
    }
}

#[tokio::test]
async fn a_username_and_a_password_are_all_it_takes() {
    let mut service = Service::start("sign_up", "").await;

    let response = service.sign_up("Two_Cats", PASSWORD).await;
    let set_cookie = response.headers()["set-cookie"].to_str().unwrap();
    let (_, rules) = set_cookie.split_once("; ").unwrap();
    assert_eq!(
        rules,
        "Path=/; Max-Age=34560000; Secure; HttpOnly; SameSite=Strict"
    );
    let first = cookie(&response);
    service.change_appearance(&first, &appearance()).await;
    assert_eq!(service.who_is(&first).await.unwrap(), "Two_Cats");

    // Capitals make no difference when signing in, either.
    let second = cookie(&service.sign_in("two_cats", PASSWORD).await);
    assert_ne!(first, second);
    assert_eq!(service.who_is(&second).await.unwrap(), "Two_Cats");

    // What a stranger with a copy of the database would find
    let user = User::all().first().exec(&mut service.db).await.unwrap();
    let hash = user.unwrap().password_hash;
    assert!(
        hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "{hash}"
    );
    let sign_ins = sign_ins(&mut service.db).await;
    let devices: Vec<_> = sign_ins.iter().map(|row| &*row.device_name).collect();
    assert_eq!(devices, ["Unknown device", "Firefox on Linux"]);
    for (cookie, sign_in) in [first, second].iter().zip(&sign_ins) {
        let (_, token) = cookie.split_once('=').unwrap();
        assert_eq!(token.len(), 64);
        assert_eq!(sign_in.token_hash.len(), 32);
        assert_ne!(sign_in.token_hash, token.as_bytes());
        let hex: String = sign_in
            .token_hash
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_ne!(hex, token);
    }
}

#[tokio::test]
async fn equal_passwords_do_not_look_equal() {
    let mut service = Service::start("salt", "").await;
    service.new_user("first").await;
    service.new_user("second").await;
    let users = User::all().exec(&mut service.db).await.unwrap();
    assert_ne!(users[0].password_hash, users[1].password_hash);
}

#[tokio::test]
async fn a_username_is_taken_regardless_of_capitals() {
    let service = Service::start("taken", "").await;
    service.new_user("Two_Cats").await;
    for name in ["two_cats", "TWO_CATS", "Two_Cats"] {
        let response = service.sign_up(name, PASSWORD).await;
        assert_refused(response, StatusCode::CONFLICT, "taken").await;
    }
}

#[tokio::test]
async fn only_one_of_many_gets_a_username_at_the_same_moment() {
    let mut service = Service::start("race", "").await;
    let names = ["night_owl", "Night_Owl", "NIGHT_OWL", "night_OWL"];
    let responses = join_all(names.map(|name| service.sign_up(name, PASSWORD))).await;

    let mut statuses: Vec<_> = responses.iter().map(Response::status).collect();
    statuses.sort();
    let taken = StatusCode::CONFLICT;
    assert_eq!(statuses, [StatusCode::OK, taken, taken, taken]);
    // The others left nothing behind.
    assert_eq!(User::all().exec(&mut service.db).await.unwrap().len(), 1);
    assert_eq!(sign_ins(&mut service.db).await.len(), 1);
}

#[tokio::test]
async fn names_and_passwords_that_break_the_rules_are_refused() {
    let mut service = Service::start("rules", "").await;
    let invalid = StatusCode::UNPROCESSABLE_ENTITY;

    let long = "x".repeat(21);
    for name in [
        "", "ab", &long, "two cats", "two-cats", "zoë", "owl ", "a\0b",
    ] {
        let response = service.sign_up(name, PASSWORD).await;
        assert_refused(response, invalid, "3 to 20 characters").await;
    }
    // The last one has 11 characters in 44 bytes.
    for password in ["", "elevenchars", &"🦉".repeat(11)] {
        let response = service.sign_up("night_owl", password).await;
        assert_refused(response, invalid, "at least 12 characters").await;
    }
    assert!(User::all().exec(&mut service.db).await.unwrap().is_empty());

    let accounts = [
        ("abc", "twelve chars"),
        (&long[1..], "            "),
        ("0_0", &"é".repeat(12)),
        ("long", &"password".repeat(1000)),
    ];
    for (name, password) in accounts {
        cookie(&service.sign_up(name, password).await);
        cookie(&service.sign_in(name, password).await);
    }
    // Only the whole password works.
    let response = service.sign_in("long", &"password".repeat(999)).await;
    assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
}

#[tokio::test]
async fn a_wrong_name_and_a_wrong_password_look_the_same() {
    let service = Service::start("wrong", "").await;
    service.new_user("someone").await;
    let expected = "The username or the password is wrong.";
    for (name, password) in [
        ("someone", "wrong password"),
        ("nobody", PASSWORD),
        ("", ""),
    ] {
        let response = service.sign_in(name, password).await;
        assert_refused(response, StatusCode::UNAUTHORIZED, expected).await;
    }
}

#[tokio::test]
async fn a_device_stays_signed_in_until_it_is_unused_for_too_long() {
    let service = Service::start("session", "session.days = 2\n").await;
    let cookie = service.new_user("someone").await;

    let mut service = service.restart().await;
    assert!(service.who_is(&cookie).await.is_some());

    let limit = SignedDuration::from_hours(2 * 24);
    let minute = SignedDuration::from_mins(1);
    set_last_use(&mut service.db, limit - minute).await;
    let (mut connection, response) = service.connect(&cookie).await;
    assert_eq!(next(&mut connection).await["type"], "welcome");
    // The device and the service both start counting again.
    let renewed = response.headers()["set-cookie"].to_str().unwrap();
    assert!(renewed.starts_with(&cookie), "{renewed}");
    assert!(renewed.contains("Max-Age=34560000"), "{renewed}");
    let last_use = sign_ins(&mut service.db).await[0].last_used_at;
    assert!(Timestamp::now().duration_since(last_use) < minute);

    // No clean-up has run yet, so the service has to look at the time.
    set_last_use(&mut service.db, limit + minute).await;
    assert_eq!(service.who_is(&cookie).await, None);
    // Trying again does not bring it back.
    assert_eq!(service.who_is(&cookie).await, None);
}

#[tokio::test]
async fn signing_out_ends_the_sign_in_on_the_server_too() {
    let mut service = Service::start("sign_out", "").await;
    let laptop = service.new_user("someone").await;
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);

    let (mut on_desktop, _) = service.connect(&desktop).await;
    assert_eq!(next(&mut on_desktop).await["type"], "welcome");

    let response = service.sign_out(&laptop).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let removed = response.headers()["set-cookie"].to_str().unwrap();
    assert!(removed.starts_with("__Host-sign_in=; "), "{removed}");
    assert!(removed.contains("Max-Age=0;"), "{removed}");

    // Even someone who kept a copy of the cookie is out.
    assert_eq!(service.who_is(&laptop).await, None);
    assert_eq!(sign_ins(&mut service.db).await.len(), 1);

    // The other device never noticed: its next message is about entering again.
    let (mut again, _) = service.connect(&desktop).await;
    assert_eq!(next(&mut again).await["type"], "welcome");
    assert_eq!(next(&mut on_desktop).await["type"], "entered_elsewhere");

    let mut on_desktop = again;
    service.sign_out(&desktop).await;
    assert_eq!(next(&mut on_desktop).await["type"], "signed_out");
    assert_ends(&mut on_desktop).await;
    assert_eq!(service.who_is(&desktop).await, None);
    assert!(sign_ins(&mut service.db).await.is_empty());
}

#[tokio::test]
async fn another_site_cannot_sign_people_out() {
    let service = Service::start("other_site", "").await;
    // Browsers leave the cookie out, and would obey an answer that removes it.
    let response = service.post("/sign-out", &[], String::new()).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(!response.headers().contains_key("set-cookie"));
}

#[tokio::test]
async fn the_sixth_failed_sign_in_in_a_minute_is_refused() {
    let service = Service::start("failed", "").await;
    service.new_user("someone").await;
    service.new_user("other").await;

    // Only failures count.
    for _ in 0..6 {
        cookie(&service.sign_in("someone", PASSWORD).await);
    }
    for name in ["someone", "Someone", "SOMEONE", "someone", "someone"] {
        let response = service.sign_in(name, "wrong password").await;
        assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
    }
    // From here on, guessing right must not look any different.
    for password in ["wrong password", PASSWORD] {
        let response = service.sign_in("someone", password).await;
        let refused = StatusCode::TOO_MANY_REQUESTS;
        assert_refused(response, refused, "Try again in a minute").await;
    }
    cookie(&service.sign_in("other", PASSWORD).await);
}

#[tokio::test]
async fn guessing_many_passwords_at_the_same_moment_does_not_help() {
    let service = Service::start("parallel", "").await;
    service.new_user("someone").await;
    let guesses = (0..20).map(|_| service.sign_in("someone", "wrong password"));
    let responses = join_all(guesses).await;
    let count = |status| {
        let statuses = responses.iter().map(Response::status);
        statuses.filter(|&found| found == status).count()
    };
    assert_eq!(count(StatusCode::UNAUTHORIZED), 5);
    assert_eq!(count(StatusCode::TOO_MANY_REQUESTS), 15);
}

#[tokio::test]
async fn the_21st_sign_up_in_an_hour_from_one_address_is_refused() {
    let service = Service::start("sign_ups", "").await;
    let address = "203.0.113.7";
    let sign_up = async |address: &str, name: &str, password: &str| {
        service.sign_up_from(address, name, password).await
    };

    for number in 0..20 {
        let name = format!("user_{number}");
        cookie(&sign_up(address, &name, PASSWORD).await);
        // Mistakes do not count.
        for (name, password) in [("no", PASSWORD), ("name", "short"), ("user_0", PASSWORD)] {
            let status = sign_up(address, name, password).await.status();
            assert!(status.is_client_error());
            assert_ne!(status, StatusCode::TOO_MANY_REQUESTS);
        }
    }
    // The visitor can write in front of the address, but not change it.
    for address in [address, "198.51.100.9, 203.0.113.7"] {
        let response = sign_up(address, "user_20", PASSWORD).await;
        let refused = StatusCode::TOO_MANY_REQUESTS;
        assert_refused(response, refused, "Try again in an hour").await;
    }
    cookie(&sign_up("203.0.113.8", "user_20", PASSWORD).await);
}

#[tokio::test]
async fn a_request_that_is_far_too_long_is_refused() {
    let service = Service::start("too_long", "").await;
    let response = service.sign_up("someone", &"x".repeat(64 * 1024)).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn sign_up_shows_a_recovery_code_and_nothing_shows_it_again() {
    let mut service = Service::start("code", "").await;
    let (first, code) = service.new_user_with_code("someone").await;

    let user = only_user(&mut service.db).await;
    let hash = user.recovery_code_hash.unwrap();
    assert!(
        hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "{hash}"
    );

    let response = service.sign_in("someone", PASSWORD).await;
    assert_eq!(recovery_code(response).await, None);
    let (mut connection, _) = service.connect(&first).await;
    let welcome = next(&mut connection).await.to_string();
    assert!(!welcome.contains(&code), "{welcome}");

    let (_, other) = service.new_user_with_code("other").await;
    assert_ne!(code, other);
}

#[tokio::test]
async fn the_code_sets_a_new_password_and_signs_out_every_device() {
    let mut service = Service::start("recover", "").await;
    let (laptop, code) = service.new_user_with_code("Someone").await;
    let desktop = cookie(&service.sign_in("someone", PASSWORD).await);
    let bystander = service.new_user("bystander").await;

    let (mut on_desktop, _) = service.connect(&desktop).await;
    let (mut on_other, _) = service.connect(&bystander).await;
    for connection in [&mut on_desktop, &mut on_other] {
        assert_eq!(next(connection).await["type"], "welcome");
    }

    // As someone might type it from a note.
    let typed = code.to_lowercase().replace('-', " ");
    let response = service.recover("someone", &typed, NEW_PASSWORD).await;
    let recovered = cookie(&response);
    let new_code = recovery_code(response).await.unwrap();
    assert_ne!(new_code, code);

    assert_eq!(next(&mut on_desktop).await["type"], "signed_out");
    assert_ends(&mut on_desktop).await;
    for old in [&laptop, &desktop] {
        assert_eq!(service.who_is(old).await, None);
    }
    // Only the device with the code is signed in.
    assert_eq!(service.who_is(&recovered).await.unwrap(), "Someone");
    assert_eq!(sign_ins(&mut service.db).await.len(), 2);

    let unauthorized = StatusCode::UNAUTHORIZED;
    let response = service.sign_in("someone", PASSWORD).await;
    assert_refused(response, unauthorized, "wrong").await;
    cookie(&service.sign_in("someone", NEW_PASSWORD).await);
    let response = service.recover("someone", &code, PASSWORD).await;
    assert_refused(response, unauthorized, "wrong").await;
    cookie(&service.recover("someone", &new_code, PASSWORD).await);
    cookie(&service.sign_in("someone", PASSWORD).await);

    // Nobody else noticed: their next message is about entering again.
    assert!(service.who_is(&bystander).await.is_some());
    assert_eq!(next(&mut on_other).await["type"], "entered_elsewhere");
}

#[tokio::test]
async fn a_wrong_code_is_refused_and_changes_nothing() {
    let mut service = Service::start("wrong_code", "").await;
    let (device, code) = service.new_user_with_code("someone").await;
    let (mut connection, _) = service.connect(&device).await;
    assert_eq!(next(&mut connection).await["type"], "welcome");
    let before = only_user(&mut service.db).await;

    let expected = "The username or the recovery code is wrong.";
    let almost = &code[..code.len() - 1];
    for (name, code) in [
        ("someone", "00000-00000-00000-00000"),
        ("someone", almost),
        ("someone", ""),
        ("someone", PASSWORD),
        ("nobody", &code),
    ] {
        let response = service.recover(name, code, NEW_PASSWORD).await;
        assert_refused(response, StatusCode::UNAUTHORIZED, expected).await;
    }

    let after = only_user(&mut service.db).await;
    assert_eq!(after.password_hash, before.password_hash);
    assert_eq!(after.recovery_code_hash, before.recovery_code_hash);
    assert_eq!(sign_ins(&mut service.db).await.len(), 1);
    cookie(&service.sign_in("someone", PASSWORD).await);
    // The device never noticed: its next message is about entering again.
    assert!(service.who_is(&device).await.is_some());
    assert_eq!(next(&mut connection).await["type"], "entered_elsewhere");
    // The right code still works.
    cookie(&service.recover("someone", &code, NEW_PASSWORD).await);
}

#[tokio::test]
async fn a_new_password_that_is_too_short_does_not_use_up_the_code() {
    let service = Service::start("short_new", "").await;
    let (device, code) = service.new_user_with_code("someone").await;
    // More often than wrong codes are allowed
    for _ in 0..6 {
        let response = service.recover("someone", &code, "elevenchars").await;
        let invalid = StatusCode::UNPROCESSABLE_ENTITY;
        assert_refused(response, invalid, "at least 12 characters").await;
    }
    assert!(service.who_is(&device).await.is_some());
    cookie(&service.recover("someone", &code, "twelve chars").await);
}

#[tokio::test]
async fn a_code_works_only_once_even_at_the_same_moment() {
    let mut service = Service::start("code_race", "").await;
    let (_, code) = service.new_user_with_code("someone").await;
    let passwords = ["new password 1", "new password 2", "new password 3"];
    let attempts = passwords.map(|password| service.recover("someone", &code, password));
    let lock = Lock::new(&service).await;
    let (responses, ()) = tokio::join!(join_all(attempts), lock.release_at(3));

    let mut worked = Vec::new();
    for (response, password) in responses.into_iter().zip(passwords) {
        if response.status().is_success() {
            worked.push((password, response));
        } else {
            assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
        }
    }
    let [(password, response)] = worked.try_into().unwrap();
    assert!(service.who_is(&cookie(&response)).await.is_some());
    assert_eq!(sign_ins(&mut service.db).await.len(), 1);
    // What the winner was shown is what works.
    cookie(&service.sign_in("someone", password).await);
    let new_code = recovery_code(response).await.unwrap();
    cookie(&service.recover("someone", &new_code, NEW_PASSWORD).await);
}

#[tokio::test]
async fn nobody_slips_in_with_the_old_password_during_a_recovery() {
    let mut service = Service::start("slip_in", "").await;
    let (_, code) = service.new_user_with_code("someone").await;

    // The old password is still right when the service checks it, but the
    // recovery is first in line.
    let lock = Lock::new(&service).await;
    let sign_in = async {
        lock.wait_for(1).await;
        service.sign_in("someone", PASSWORD).await
    };
    let recovery = service.recover("someone", &code, NEW_PASSWORD);
    let (recovery, sign_in, ()) = tokio::join!(recovery, sign_in, lock.release_at(2));

    assert_refused(sign_in, StatusCode::UNAUTHORIZED, "wrong").await;
    assert!(service.who_is(&cookie(&recovery)).await.is_some());
    assert_eq!(sign_ins(&mut service.db).await.len(), 1);
}

#[tokio::test]
async fn a_recovery_also_ends_a_sign_in_that_was_just_faster() {
    let mut service = Service::start("just_faster", "").await;
    let (_, code) = service.new_user_with_code("someone").await;

    let lock = Lock::new(&service).await;
    let recovery = async {
        lock.wait_for(1).await;
        service.recover("someone", &code, NEW_PASSWORD).await
    };
    let sign_in = service.sign_in("someone", PASSWORD);
    let (sign_in, recovery, ()) = tokio::join!(sign_in, recovery, lock.release_at(2));

    assert_eq!(service.who_is(&cookie(&sign_in)).await, None);
    assert!(service.who_is(&cookie(&recovery)).await.is_some());
    assert_eq!(sign_ins(&mut service.db).await.len(), 1);
}

#[tokio::test]
async fn the_sixth_wrong_code_in_a_minute_is_refused() {
    let service = Service::start("wrong_codes", "").await;
    let (_, code) = service.new_user_with_code("someone").await;
    let (_, other) = service.new_user_with_code("other").await;
    for name in ["someone", "Someone", "SOMEONE", "someone", "someone"] {
        let response = service.recover(name, &other, NEW_PASSWORD).await;
        assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
    }
    for code in [&other, &code] {
        let response = service.recover("someone", code, NEW_PASSWORD).await;
        let refused = StatusCode::TOO_MANY_REQUESTS;
        assert_refused(response, refused, "Try again in a minute").await;
    }
    // The password still works, and so do the codes of others.
    cookie(&service.sign_in("someone", PASSWORD).await);
    cookie(&service.recover("other", &other, NEW_PASSWORD).await);
}

#[tokio::test]
async fn the_code_works_right_after_too_many_wrong_passwords() {
    let service = Service::start("forgot", "").await;
    let (_, code) = service.new_user_with_code("someone").await;
    for _ in 0..5 {
        service.sign_in("someone", "wrong password").await;
    }
    let response = service.sign_in("someone", PASSWORD).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let device = cookie(&service.recover("someone", &code, NEW_PASSWORD).await);
    assert!(service.who_is(&device).await.is_some());
}

#[tokio::test]
async fn an_account_without_a_code_gets_one_at_the_next_sign_in() {
    let mut service = Service::start("no_code", "").await;
    let (device, code) = service.new_user_with_code("someone").await;
    remove_codes(&mut service.db).await;

    // Until then, it looks like any wrong code.
    for code in [&code, ""] {
        let response = service.recover("someone", code, NEW_PASSWORD).await;
        let expected = "The username or the recovery code is wrong.";
        assert_refused(response, StatusCode::UNAUTHORIZED, expected).await;
    }
    let response = service.sign_in("someone", "wrong password").await;
    assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
    let user = only_user(&mut service.db).await;
    assert_eq!(user.recovery_code_hash, None);

    // Two devices at the same moment must not be shown different codes.
    let attempts = [(); 2].map(|()| service.sign_in("someone", PASSWORD));
    let lock = Lock::new(&service).await;
    let (responses, ()) = tokio::join!(join_all(attempts), lock.release_at(2));
    let mut codes = Vec::new();
    for response in responses {
        assert!(service.who_is(&cookie(&response)).await.is_some());
        codes.extend(recovery_code(response).await);
    }
    let [new_code] = codes.try_into().unwrap();
    let response = service.sign_in("someone", PASSWORD).await;
    assert_eq!(recovery_code(response).await, None);
    // Getting a code signs nobody out, but using it does.
    assert!(service.who_is(&device).await.is_some());
    cookie(&service.recover("someone", &new_code, NEW_PASSWORD).await);
    assert_eq!(service.who_is(&device).await, None);
}

#[tokio::test]
async fn deleting_an_account_removes_everything_about_its_user_and_nothing_else() {
    let mut service = Service::start("delete", "").await;
    let laptop = service.new_user("Leaver").await;
    let desktop = cookie(&service.sign_in("leaver", PASSWORD).await);
    let stayer_device = service.new_user("stayer").await;
    service.new_user("friend").await;

    let db = &mut service.db;
    let leaver = id_of(db, "leaver").await;
    let stayer = id_of(db, "stayer").await;
    let friend = id_of(db, "friend").await;
    for (user, other) in [(leaver, stayer), (stayer, leaver), (friend, stayer)] {
        add_records(db, user, other).await;
        toasty::create!(Message {
            sender_id: user,
            recipient: Recipient::Lounge,
            text: "hello everyone",
        })
        .exec(db)
        .await
        .unwrap();
    }

    let (mut on_desktop, _) = service.connect(&desktop).await;
    let (mut on_other, _) = service.connect(&stayer_device).await;
    for connection in [&mut on_desktop, &mut on_other] {
        assert_eq!(next(connection).await["type"], "welcome");
    }

    let response = service.delete_account(&laptop, PASSWORD).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let removed = response.headers()["set-cookie"].to_str().unwrap();
    assert!(removed.starts_with("__Host-sign_in=; "), "{removed}");
    assert!(removed.contains("Max-Age=0;"), "{removed}");

    assert_eq!(next(&mut on_desktop).await["type"], "signed_out");
    assert_ends(&mut on_desktop).await;
    for old in [&laptop, &desktop] {
        assert_eq!(service.who_is(old).await, None);
    }

    let db = &mut service.db;
    let users = User::all().exec(db).await.unwrap();
    let mut users: Vec<_> = users.iter().map(|row| row.id).collect();
    users.sort();
    assert_eq!(users, [stayer, friend]);
    let mut devices: Vec<_> = sign_ins(db).await.iter().map(|row| row.user_id).collect();
    devices.sort();
    assert_eq!(devices, [stayer, friend]);
    let pets = Pet::all().exec(db).await.unwrap();
    let mut owners: Vec<_> = pets.iter().map(|row| row.owner_id).collect();
    owners.sort();
    assert_eq!(owners, [stayer, friend]);
    let messages = Message::all().exec(db).await.unwrap();
    let mut messages: Vec<_> = messages
        .into_iter()
        .map(|row| (row.id, row.sender_id, row.recipient))
        .collect();
    messages.sort_by_key(|&(id, ..)| id);
    let messages: Vec<_> = messages
        .into_iter()
        .map(|(_, sender, recipient)| (sender, recipient))
        .collect();
    assert_eq!(
        messages,
        [
            (stayer, Recipient::Lounge),
            (friend, Recipient::User { id: stayer }),
            (friend, Recipient::Lounge),
        ]
    );
    let blocks = Block::all().exec(db).await.unwrap();
    let blocks: Vec<_> = blocks
        .iter()
        .map(|row| (row.blocker_id, row.blocked_id))
        .collect();
    assert_eq!(blocks, [(friend, stayer)]);
    let reports = Report::all().exec(db).await.unwrap();
    let reports: Vec<_> = reports
        .iter()
        .map(|row| (row.reporter_id, row.reported_id))
        .collect();
    assert_eq!(reports, [(friend, stayer)]);

    let response = service.sign_in("leaver", PASSWORD).await;
    assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
    // The name is free, and whoever takes it starts from nothing.
    let new = service.new_user("leaver").await;
    assert_eq!(service.who_is(&new).await.unwrap(), "leaver");
    assert_ne!(id_of(&mut service.db, "leaver").await, leaver);

    // Nobody else noticed: their next message is about entering again.
    assert!(service.who_is(&stayer_device).await.is_some());
    assert_eq!(next(&mut on_other).await["type"], "entered_elsewhere");
}

#[tokio::test]
async fn a_wrong_password_deletes_nothing() {
    let mut service = Service::start("delete_wrong", "").await;
    let device = service.new_user("someone").await;
    service.new_user("other").await;
    let user = id_of(&mut service.db, "someone").await;
    let other = id_of(&mut service.db, "other").await;
    add_records(&mut service.db, user, other).await;
    let admin = service.database.admin(&service.database.name).await;
    let before = count_rows(&admin).await;
    let (mut connection, _) = service.connect(&device).await;
    assert_eq!(next(&mut connection).await["type"], "welcome");

    for password in ["wrong password", "", &PASSWORD[1..]] {
        let response = service.delete_account(&device, password).await;
        let expected = "The password is wrong.";
        assert_refused(response, StatusCode::UNAUTHORIZED, expected).await;
    }

    assert_eq!(count_rows(&admin).await, before);
    // The device never noticed: its next message is about entering again.
    assert!(service.who_is(&device).await.is_some());
    assert_eq!(next(&mut connection).await["type"], "entered_elsewhere");
}

#[tokio::test]
async fn a_deletion_that_fails_partway_leaves_everything_in_place() {
    let mut service = Service::start("delete_partway", "").await;
    let device = service.new_user("someone").await;
    service.new_user("other").await;
    let user = id_of(&mut service.db, "someone").await;
    let other = id_of(&mut service.db, "other").await;
    add_records(&mut service.db, user, other).await;
    // Messages to the user are deleted in a step of their own.
    add_records(&mut service.db, other, user).await;
    let admin = service.database.admin(&service.database.name).await;
    let before = count_rows(&admin).await;
    let (mut connection, _) = service.connect(&device).await;
    assert_eq!(next(&mut connection).await["type"], "welcome");

    let function = "CREATE FUNCTION fail() RETURNS trigger LANGUAGE plpgsql
        AS 'BEGIN RAISE EXCEPTION ''no''; END'";
    admin.batch_execute(function).await.unwrap();
    // More often than wrong passwords are allowed, and the password is right.
    for table in TABLES {
        let trigger = format!(
            "CREATE TRIGGER fail BEFORE DELETE ON {table} FOR EACH ROW EXECUTE FUNCTION fail()"
        );
        admin.batch_execute(&trigger).await.unwrap();
        let response = service.delete_account(&device, PASSWORD).await;
        let unavailable = StatusCode::SERVICE_UNAVAILABLE;
        assert_refused(response, unavailable, "Try again later").await;
        assert_eq!(count_rows(&admin).await, before, "{table}");
        let drop = format!("DROP TRIGGER fail ON {table}");
        admin.batch_execute(&drop).await.unwrap();
    }

    // The device never noticed: its next message is about entering again.
    assert!(service.who_is(&device).await.is_some());
    assert_eq!(next(&mut connection).await["type"], "entered_elsewhere");
    let response = service.delete_account(&device, PASSWORD).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(count_rows(&admin).await, [1, 1, 1, 0, 0, 0]);
}

#[tokio::test]
async fn only_a_device_that_is_signed_in_can_delete_the_account() {
    let mut service = Service::start("delete_signed_out", "").await;
    let device = service.new_user("someone").await;
    service.sign_out(&device).await;
    for cookie in [&device, "__Host-sign_in=", "other=cookie"] {
        let response = service.delete_account(cookie, PASSWORD).await;
        assert_refused(response, StatusCode::UNAUTHORIZED, "not signed in").await;
    }
    only_user(&mut service.db).await;
}

#[tokio::test]
async fn deleting_is_no_second_way_to_guess_a_password() {
    let mut service = Service::start("delete_guess", "").await;
    let device = service.new_user("someone").await;
    for _ in 0..3 {
        let response = service.delete_account(&device, "wrong password").await;
        assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
    }
    for _ in 0..2 {
        let response = service.sign_in("someone", "wrong password").await;
        assert_refused(response, StatusCode::UNAUTHORIZED, "wrong").await;
    }
    let refused = StatusCode::TOO_MANY_REQUESTS;
    let response = service.delete_account(&device, PASSWORD).await;
    assert_refused(response, refused, "Try again in a minute").await;
    let response = service.sign_in("someone", PASSWORD).await;
    assert_refused(response, refused, "Try again in a minute").await;
    only_user(&mut service.db).await;
}

#[tokio::test]
async fn nobody_slips_in_during_a_deletion() {
    let service = Service::start("delete_slip_in", "").await;
    let (device, code) = service.new_user_with_code("someone").await;

    // All of them are still right when the service checks them, but the first
    // deletion is first in line.
    let lock = Lock::new(&service).await;
    let others = async {
        lock.wait_for(1).await;
        tokio::join!(
            service.delete_account(&device, PASSWORD),
            service.sign_in("someone", PASSWORD),
            service.recover("someone", &code, NEW_PASSWORD),
        )
    };
    let deletion = service.delete_account(&device, PASSWORD);
    let (deletion, (again, sign_in, recovery), ()) =
        tokio::join!(deletion, others, lock.release_at(4));

    assert_eq!(deletion.status(), StatusCode::NO_CONTENT);
    let unauthorized = StatusCode::UNAUTHORIZED;
    assert_refused(again, unauthorized, "not signed in").await;
    assert_refused(sign_in, unauthorized, "wrong").await;
    assert_refused(recovery, unauthorized, "wrong").await;
    let admin = service.database.admin(&service.database.name).await;
    assert_eq!(count_rows(&admin).await, [0; 6]);
}

#[tokio::test]
async fn a_deletion_also_ends_a_sign_in_that_was_just_faster() {
    let service = Service::start("delete_faster", "").await;
    let device = service.new_user("someone").await;

    let lock = Lock::new(&service).await;
    let deletion = async {
        lock.wait_for(1).await;
        service.delete_account(&device, PASSWORD).await
    };
    let sign_in = service.sign_in("someone", PASSWORD);
    let (sign_in, deletion, ()) = tokio::join!(sign_in, deletion, lock.release_at(2));

    assert_eq!(deletion.status(), StatusCode::NO_CONTENT);
    assert_eq!(service.who_is(&cookie(&sign_in)).await, None);
    let admin = service.database.admin(&service.database.name).await;
    assert_eq!(count_rows(&admin).await, [0; 6]);
}

/// Nothing would ever delete the pet of a user who is gone.
#[tokio::test]
async fn a_pet_that_is_chosen_during_a_deletion_leaves_nothing_behind() {
    let service = Service::start("delete_pet", "").await;
    let device = service.new_user("someone").await;
    let mut with_pet = appearance();
    with_pet["pet"] = json!({ "kind": "cat" });

    let lock = Lock::new(&service).await;
    let choice = async {
        lock.wait_for(1).await;
        service.change_appearance(&device, &with_pet).await
    };
    let deletion = service.delete_account(&device, PASSWORD);
    let (deletion, choice, ()) = tokio::join!(deletion, choice, lock.release_at(2));

    assert_eq!(deletion.status(), StatusCode::NO_CONTENT);
    assert_refused(choice, StatusCode::UNAUTHORIZED, "not signed in").await;
    let admin = service.database.admin(&service.database.name).await;
    assert_eq!(count_rows(&admin).await, [0; 6]);
}

#[tokio::test]
async fn a_device_that_a_recovery_signs_out_cannot_delete_the_account() {
    let mut service = Service::start("delete_recovered", "").await;
    let (device, code) = service.new_user_with_code("someone").await;

    let lock = Lock::new(&service).await;
    let deletion = async {
        lock.wait_for(1).await;
        service.delete_account(&device, PASSWORD).await
    };
    let recovery = service.recover("someone", &code, NEW_PASSWORD);
    let (recovery, deletion, ()) = tokio::join!(recovery, deletion, lock.release_at(2));

    assert_refused(deletion, StatusCode::UNAUTHORIZED, "not signed in").await;
    assert!(service.who_is(&cookie(&recovery)).await.is_some());
    only_user(&mut service.db).await;
}

/// What a device finds when it connects in the middle of a deletion.
#[tokio::test]
async fn a_sign_in_without_an_account_counts_as_signed_out() {
    let service = Service::start("delete_connect", "").await;
    let device = service.new_user("someone").await;
    let admin = service.database.admin(&service.database.name).await;
    admin.batch_execute("DELETE FROM users").await.unwrap();
    assert_eq!(service.who_is(&device).await, None);
}
