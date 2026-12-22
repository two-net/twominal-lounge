//! Signs up, signs in and signs out as people do, with a real database.

mod service;
mod support;

use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use reqwest::{Response, StatusCode};
use service::{PASSWORD, Service, assert_ends, cookie, next};
use toasty::Db;
use twominal_lounge::models::{SignIn, User};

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

/// Makes it look as if every device was last used some time ago.
async fn set_last_use(db: &mut Db, ago: SignedDuration) {
    let last_use = Timestamp::now() - ago;
    let update = SignIn::all().update().last_used_at(last_use);
    update.exec(db).await.unwrap();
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
    assert_eq!(statuses, [StatusCode::NO_CONTENT, taken, taken, taken]);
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

    let (mut tab, _) = service.connect(&laptop).await;
    let (mut other_tab, _) = service.connect(&laptop).await;
    let (mut other_device, _) = service.connect(&desktop).await;
    for connection in [&mut tab, &mut other_tab, &mut other_device] {
        assert_eq!(next(connection).await["type"], "welcome");
    }

    let response = service.sign_out(&laptop).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let removed = response.headers()["set-cookie"].to_str().unwrap();
    assert!(removed.starts_with("__Host-sign_in=; "), "{removed}");
    assert!(removed.contains("Max-Age=0;"), "{removed}");

    for connection in [&mut tab, &mut other_tab] {
        assert_eq!(next(connection).await["type"], "signed_out");
        assert_ends(connection).await;
    }
    // Even someone who kept a copy of the cookie is out.
    assert_eq!(service.who_is(&laptop).await, None);
    assert_eq!(sign_ins(&mut service.db).await.len(), 1);

    // The other device never noticed: its next message is the last of all.
    assert!(service.who_is(&desktop).await.is_some());
    service.sign_out(&desktop).await;
    assert_eq!(next(&mut other_device).await["type"], "signed_out");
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
