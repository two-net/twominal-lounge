//! Acts on reports and people as the app of an admin does, with a real database (MOD-3 to MOD-5).

mod service;
mod support;

use std::io;
use std::sync::{Mutex, Once};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use reqwest::StatusCode;
use serde_json::{Value, json};
use service::{
    LiveConnection, PASSWORD, Service, assert_ends, cookie, next, next_of_any_kind, recovery_code,
};
use tokio::time::{sleep, timeout};
use twominal_lounge::models::{FOR_GOOD, Message, Pet, PetKind, Report, ReportReason, User};

/// Longer than any message takes.
const MOMENT: Duration = Duration::from_millis(300);

/// Capitals do not matter, and the last one has no account.
const ADMINS: &str = "admins = ['Boss', 'second_boss', 'Nobody_Yet']\n";

/// A service with two admins, `boss` and `second_boss`. They have to sign up before they are in the
/// list, as in real life.
async fn start(test: &str) -> Service {
    start_with(test, "").await
}

async fn start_with(test: &str, settings: &str) -> Service {
    let service = Service::start(test, settings).await;
    for username in ["boss", "second_boss"] {
        service.new_user(username).await;
    }
    service.restart_with(&format!("{ADMINS}{settings}")).await
}

/// The cookie of another device of someone who has an account already.
async fn sign_in(service: &Service, username: &str) -> String {
    cookie(&service.sign_in(username, PASSWORD).await)
}

/// Sends a request, and returns the status and the answer.
async fn ask(service: &Service, cookie: &str, path: &str, body: &Value) -> (StatusCode, String) {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let response = service.post(path, &headers, body.to_string()).await;
    (response.status(), response.text().await.unwrap())
}

/// Does something that has to work.
async fn act(service: &Service, cookie: &str, path: &str, body: Value) {
    let answer = ask(service, cookie, path, &body).await;
    assert_eq!(answer, done(), "{path} {body}");
}

/// Loads something that has to be there.
async fn load(service: &Service, cookie: &str, path: &str, body: Value) -> Value {
    let headers = [("content-type", "application/json"), ("cookie", cookie)];
    let response = service.post(path, &headers, body.to_string()).await;
    assert_eq!(response.status(), StatusCode::OK, "{path} {body}");
    // Or the browser could keep a copy.
    assert_eq!(response.headers()["cache-control"], "no-store");
    serde_json::from_str(&response.text().await.unwrap()).unwrap()
}

async fn reports(service: &Service, cookie: &str, is_done: bool) -> Vec<Value> {
    let body = json!({ "is_done": is_done });
    let answer = load(service, cookie, "/admin/reports", body).await;
    assert_eq!(answer["has_more"], false);
    answer["reports"].as_array().unwrap().clone()
}

/// Enters the lounge, and returns what the service says first.
async fn enter(service: &Service, cookie: &str) -> (LiveConnection, Value) {
    let (mut app, _) = service.connect(cookie).await;
    let first = next(&mut app).await;
    (app, first)
}

/// Enters the lounge, where nothing keeps the user out.
async fn arrive(service: &Service, cookie: &str) -> LiveConnection {
    let (app, first) = enter(service, cookie).await;
    assert_eq!(first["type"], "welcome", "{first}");
    app
}

/// Everything that an app hears until nothing comes for a moment, apart from news.
async fn hears(app: &mut LiveConnection) -> Vec<Value> {
    let mut messages = Vec::new();
    while let Ok(message) = timeout(MOMENT, next(app)).await {
        messages.push(message);
    }
    messages
}

/// Writes to the lounge, or to one person, and returns the ID of the message.
async fn write(service: &Service, cookie: &str, to: Option<&str>, text: &str) -> u64 {
    let message = match to {
        None => json!({ "chat": "lounge", "text": text }),
        Some(name) => json!({ "chat": "direct", "username": name, "text": text }),
    };
    act(service, cookie, "/chat/send", message).await;
    let mut db = service.db.clone();
    let messages = Message::all().exec(&mut db).await.unwrap();
    messages.iter().map(|message| message.id).max().unwrap()
}

/// How someone is in the database.
async fn stored(service: &Service, username: &str) -> User {
    let user = User::filter_by_username_lower(username.to_owned()).first();
    user.exec(&mut service.db.clone()).await.unwrap().unwrap()
}

fn done() -> (StatusCode, String) {
    (StatusCode::NO_CONTENT, String::new())
}

fn only_admins() -> (StatusCode, String) {
    (StatusCode::FORBIDDEN, "Only admins can do this.".to_owned())
}

fn minutes(username: &str, minutes: u32) -> Value {
    json!({ "username": username, "length": { "minutes": minutes } })
}

fn about(username: &str, length: &str) -> Value {
    json!({ "username": username, "length": length })
}

/// Whether a time that an app was told is so many minutes from now.
fn is_in_minutes(time: &Value, minutes: i64) -> bool {
    let time: Timestamp = time.as_str().unwrap().parse().unwrap();
    let left = time.duration_since(Timestamp::now()).as_secs();
    (minutes * 60 - 10..=minutes * 60).contains(&left)
}

#[tokio::test]
async fn the_role_comes_with_the_list_and_goes_with_it() {
    let service = Service::start("admin_role", "").await;
    let one = service.new_user("One").await;
    let section = json!({ "is_done": false });
    let (_app, welcome) = enter(&service, &one).await;
    assert_eq!(welcome["is_admin"], false);
    let answer = ask(&service, &one, "/admin/reports", &section).await;
    assert_eq!(answer, only_admins());

    // Capitals do not matter.
    let service = service.restart_with("admins = ['oNE']").await;
    let (_app, welcome) = enter(&service, &one).await;
    assert_eq!(welcome["is_admin"], true);
    assert_eq!(reports(&service, &one, false).await, [json!(null); 0]);

    let service = service.restart_with("admins = []").await;
    let (_app, welcome) = enter(&service, &one).await;
    assert_eq!(welcome["is_admin"], false);
    let answer = ask(&service, &one, "/admin/reports", &section).await;
    assert_eq!(answer, only_admins());
}

#[tokio::test]
async fn nobody_can_sign_up_with_a_listed_name() {
    let service = start("admin_names").await;
    let taken = service.sign_up("boss", PASSWORD).await;
    let taken = (taken.status(), taken.text().await.unwrap());
    assert_eq!(taken.0, StatusCode::CONFLICT);
    // The answer does not tell that this one is only in the list.
    for username in ["nobody_yet", "NOBODY_YET"] {
        let refused = service.sign_up(username, PASSWORD).await;
        let refused = (refused.status(), refused.text().await.unwrap());
        assert_eq!(refused, taken);
    }

    // Or someone else could be the admin after the next start.
    let boss = sign_in(&service, "boss").await;
    let deleted = service.delete_account(&boss, PASSWORD).await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    for _ in 0..2 {
        let refused = service.sign_up("Boss", PASSWORD).await;
        assert_eq!(refused.status(), StatusCode::CONFLICT);
    }
    let service = service.restart().await;
    let refused = service.sign_up("Boss", PASSWORD).await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);

    let service = service.restart_with("").await;
    let response = service.sign_up("Boss", PASSWORD).await;
    assert!(recovery_code(response).await.is_some());
}

#[tokio::test]
async fn an_admin_reads_reports_and_records_what_has_become_of_them() {
    let service = start("admin_reports").await;
    let boss = sign_in(&service, "boss").await;
    let one = service.new_user("one").await;
    let two = service.new_user("Two").await;
    let _on_two = arrive(&service, &two).await;
    let rude = write(&service, &two, Some("one"), "something rude").await;
    let spam = write(&service, &two, None, "buy this").await;
    for report in [
        json!({ "about": "person", "username": "two", "reason": "threats", "note": "All day" }),
        json!({ "about": "message", "id": rude, "reason": "harassment", "note": "" }),
        json!({ "about": "message", "id": spam, "reason": "spam" }),
        json!({ "about": "person", "username": "Boss", "reason": "other", "note": "Too strict" }),
    ] {
        act(&service, &one, "/report", report).await;
    }
    act(&service, &two, "/chat/delete", json!({ "id": spam })).await;

    // Not the one about them, or whoever has sent it would have been told something wrong.
    let open = reports(&service, &boss, false).await;
    let case = |id: u64, reason, note, text, message| {
        json!({
            "id": id,
            "reporter": "one",
            "reported": "Two",
            "reason": reason,
            "note": note,
            "message_text": text,
            "message_id": message,
            "reported_at": open[3 - id as usize]["reported_at"],
            "outcome": null,
        })
    };
    let nothing = Value::Null;
    let expected = [
        case(
            3,
            "spam",
            nothing.clone(),
            json!("buy this"),
            nothing.clone(),
        ),
        case(
            2,
            "harassment",
            nothing.clone(),
            json!("something rude"),
            json!(rude),
        ),
        case(
            1,
            "threats",
            json!("All day"),
            nothing.clone(),
            nothing.clone(),
        ),
    ];
    assert_eq!(open, expected);
    let second = sign_in(&service, "second_boss").await;
    let others = reports(&service, &second, false).await;
    assert_eq!(others.len(), 4);
    assert_eq!(
        (&others[0]["id"], &others[0]["reported"]),
        (&json!(4), &json!("boss"))
    );

    for (id, outcome) in [
        (2, " Muted.\r\nFor a day "),
        (3, "Nothing to do"),
        (2, "Banned"),
    ] {
        let verdict = json!({ "id": id, "outcome": outcome });
        act(&service, &boss, "/admin/outcome", verdict).await;
        let mut db = service.db.clone();
        let stored = Report::get_by_id(&mut db, id).await.unwrap();
        let expected = outcome.trim().replace('\r', "");
        assert_eq!(stored.outcome, Some(expected));
    }
    let ids = |reports: Vec<Value>| -> Vec<_> {
        let reports = reports.iter();
        reports
            .map(|report| report["id"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(ids(reports(&service, &boss, false).await), [1]);
    let closed = reports(&service, &boss, true).await;
    assert_eq!(closed[1]["outcome"], "Banned");
    assert_eq!(ids(closed), [3, 2]);

    let longest = "🦉".repeat(500);
    for (id, outcome, status) in [
        (1, " \n", StatusCode::UNPROCESSABLE_ENTITY),
        (1, &*format!("{longest}!"), StatusCode::UNPROCESSABLE_ENTITY),
        (4, "I am not", StatusCode::NOT_FOUND),
        (1000, "Lost", StatusCode::NOT_FOUND),
        (1, &longest, StatusCode::NO_CONTENT),
    ] {
        let verdict = json!({ "id": id, "outcome": outcome });
        let (answer, _) = ask(&service, &boss, "/admin/outcome", &verdict).await;
        assert_eq!(answer, status, "{id}");
    }
    assert_eq!(reports(&service, &second, false).await.len(), 1);
}

#[tokio::test]
async fn reports_come_in_pages() {
    let service = start("admin_pages").await;
    let boss = sign_in(&service, "boss").await;
    service.new_user("one").await;
    let mut db = service.db.clone();
    for _ in 0..101 {
        toasty::create!(Report {
            reporter_id: 2,
            reported_id: 3,
            reason: ReportReason::Spam,
        })
        .exec(&mut db)
        .await
        .unwrap();
    }
    let mut before = None;
    let mut ids = Vec::new();
    for (count, has_more) in [(50, true), (50, true), (1, false)] {
        let section = json!({ "is_done": false, "before": before });
        let page = load(&service, &boss, "/admin/reports", section).await;
        assert_eq!(page["has_more"], has_more);
        let page = page["reports"].as_array().unwrap();
        assert_eq!(page.len(), count);
        ids.extend(page.iter().map(|report| report["id"].as_u64().unwrap()));
        before = ids.last().copied();
    }
    assert!(ids.into_iter().eq((1..=101).rev()));
}

#[tokio::test]
async fn what_an_admin_deletes_is_gone_for_everyone_at_once() {
    let service = start("admin_messages").await;
    let boss = sign_in(&service, "boss").await;
    let [one, two, three] = ["one", "two", "three"].map(async |name| service.new_user(name).await);
    let (one, two, three) = (one.await, two.await, three.await);
    let mut on_one = arrive(&service, &one).await;
    let mut on_two = arrive(&service, &two).await;
    let mut on_three = arrive(&service, &three).await;
    let to_all = write(&service, &one, None, "to all").await;
    let to_two = write(&service, &one, Some("two"), "to two").await;
    for app in [&mut on_one, &mut on_two, &mut on_three] {
        hears(app).await;
    }

    // An admin does not have to be in the lounge.
    let delete = async |id| {
        act(
            &service,
            &boss,
            "/admin/delete-message",
            json!({ "id": id }),
        )
        .await
    };
    delete(to_all).await;
    let deleted =
        |id: u64, is_direct| [json!({ "type": "deleted", "id": id, "is_direct": is_direct })];
    for app in [&mut on_one, &mut on_two, &mut on_three] {
        assert_eq!(hears(app).await, deleted(to_all, false));
    }
    delete(to_two).await;
    assert_eq!(hears(&mut on_three).await, [json!(null); 0]);
    for app in [&mut on_one, &mut on_two] {
        assert_eq!(hears(app).await, deleted(to_two, true));
    }
    let messages = Message::all().exec(&mut service.db.clone()).await.unwrap();
    assert!(messages.is_empty());
    let again = json!({ "id": to_all });
    let (status, _) = ask(&service, &boss, "/admin/delete-message", &again).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_pet_loses_its_name_for_everyone_at_once() {
    let service = start("admin_pets").await;
    let boss = sign_in(&service, "boss").await;
    let one = service.new_user("one").await;
    let two = service.new_user("two").await;
    let mut appearance = service::appearance();
    for (kind, name) in [("dog", "Rex"), ("cat", "Something rude")] {
        appearance["pet"] = json!({ "kind": kind, "name": name });
        let changed = service.change_appearance(&one, &appearance).await;
        assert_eq!(changed.status(), StatusCode::NO_CONTENT);
    }
    let _on_one = arrive(&service, &one).await;
    let mut on_two = arrive(&service, &two).await;
    let found = load(
        &service,
        &boss,
        "/admin/person",
        json!({ "username": "ONE" }),
    )
    .await;
    let expected = json!({
        "username": "one",
        "is_admin": false,
        "whereabouts": "in_lounge",
        "muted_until": null,
        "ban": null,
        "pet": { "kind": "cat", "name": "Something rude" },
    });
    assert_eq!(found, expected);

    let clear = |kind| json!({ "username": "one", "kind": kind });
    act(&service, &boss, "/admin/clear-pet-name", clear("cat")).await;
    let person = loop {
        let message = next_of_any_kind(&mut on_two).await;
        if message["type"] == "person" && message["username"] == "one" {
            break message;
        }
    };
    assert_eq!(person["pet"], json!({ "kind": "cat", "name": null }));
    for kind in ["cat", "fox"] {
        let (status, _) = ask(&service, &boss, "/admin/clear-pet-name", &clear(kind)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{kind}");
    }
    let names = async || {
        let mut pets = Pet::all().exec(&mut service.db.clone()).await.unwrap();
        pets.sort_by_key(|pet| pet.id);
        let pets = pets.into_iter();
        pets.map(|pet| (pet.kind, pet.name)).collect::<Vec<_>>()
    };
    // Only this one, because the others can have nice names.
    let rex = (PetKind::Dog, Some("Rex".to_owned()));
    assert_eq!(names().await, [rex, (PetKind::Cat, None)]);

    // Also a pet that is not out, which nobody sees at the moment.
    act(&service, &boss, "/admin/clear-pet-name", clear("dog")).await;
    assert_eq!(names().await, [(PetKind::Dog, None), (PetKind::Cat, None)]);
}

#[tokio::test]
async fn only_the_one_who_is_muted_is_told_and_until_when() {
    let service = start("admin_mute").await;
    let boss = sign_in(&service, "boss").await;
    let one = service.new_user("one").await;
    let two = service.new_user("two").await;
    let mut on_one = arrive(&service, &one).await;
    let mut on_two = arrive(&service, &two).await;

    act(&service, &boss, "/admin/mute", minutes("one", 60)).await;
    let told = hears(&mut on_one).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["type"], "muted");
    assert!(is_in_minutes(&told[0]["until"], 60), "{told:?}");
    // It is only about the voice.
    let hello = write(&service, &one, None, "hello").await;
    let heard = hears(&mut on_two).await;
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["id"], hello);
    hears(&mut on_one).await;

    // The app also has to know it after a reload, and the service after a restart.
    let service = service.restart().await;
    let (mut on_one, welcome) = enter(&service, &one).await;
    assert_eq!(welcome["muted_until"], told[0]["until"]);
    let found = load(
        &service,
        &boss,
        "/admin/person",
        json!({ "username": "one" }),
    )
    .await;
    assert_eq!(found["muted_until"], told[0]["until"]);

    for _ in 0..2 {
        act(&service, &boss, "/admin/mute", about("one", "over")).await;
    }
    let over = json!({ "type": "muted", "until": null });
    assert_eq!(hears(&mut on_one).await, std::slice::from_ref(&over));
    assert_eq!(stored(&service, "one").await.muted_until, None);

    for (length, status) in [
        (json!("for_good"), StatusCode::UNPROCESSABLE_ENTITY),
        (json!({ "minutes": 0 }), StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({ "minutes": 1_000_000 }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let mute = json!({ "username": "one", "length": length });
        let (answer, _) = ask(&service, &boss, "/admin/mute", &mute).await;
        assert_eq!(answer, status, "{length}");
    }

    // The app has no clock of its own for this.
    let soon = Timestamp::now() + SignedDuration::from_millis(1500);
    let update = User::filter_by_username_lower("one").update();
    let update = update.muted_until(Some(soon));
    update.exec(&mut service.db.clone()).await.unwrap();
    let (mut on_one, welcome) = enter(&service, &one).await;
    assert!(welcome["muted_until"].is_string(), "{welcome}");
    assert_eq!(next(&mut on_one).await, over);
    assert!(Timestamp::now() >= soon);
    let (_app, welcome) = enter(&service, &one).await;
    assert_eq!(welcome["muted_until"], Value::Null);
}

#[tokio::test]
async fn someone_who_is_removed_can_come_back() {
    let service = start_with("admin_remove", "lounge.capacity = 1").await;
    let boss = sign_in(&service, "boss").await;
    let one = service.new_user("one").await;
    let two = service.new_user("two").await;
    let mut on_one = arrive(&service, &one).await;
    let (mut on_two, first) = enter(&service, &two).await;
    assert_eq!(first["type"], "in_line");
    let person = json!({ "username": "two" });
    let found = load(&service, &boss, "/admin/person", person.clone()).await;
    assert_eq!(found["whereabouts"], "in_line");

    // Someone in line too, and the one in the lounge does not notice.
    act(&service, &boss, "/admin/remove", person.clone()).await;
    assert_eq!(next(&mut on_two).await, json!({ "type": "removed" }));
    assert_ends(&mut on_two).await;
    assert_eq!(hears(&mut on_one).await, [json!(null); 0]);
    let refused = (
        StatusCode::CONFLICT,
        "This person is not in the lounge now.".to_owned(),
    );
    let answer = ask(&service, &boss, "/admin/remove", &person).await;
    assert_eq!(answer, refused);
    let found = load(&service, &boss, "/admin/person", person).await;
    assert_eq!(found["whereabouts"], Value::Null);

    // The place is free for the next one, whatever the app of the other one does.
    let (mut on_two, first) = enter(&service, &two).await;
    assert_eq!(first["type"], "in_line");
    act(
        &service,
        &boss,
        "/admin/remove",
        json!({ "username": "one" }),
    )
    .await;
    assert_eq!(next(&mut on_two).await["type"], "welcome");
    assert_eq!(next(&mut on_one).await, json!({ "type": "removed" }));
    assert_ends(&mut on_one).await;
    let (_app, first) = enter(&service, &one).await;
    assert_eq!(first["type"], "in_line");
}

#[tokio::test]
async fn a_ban_ends_the_visit_and_keeps_the_user_out_until_it_is_over() {
    let service = start("admin_ban").await;
    let boss = sign_in(&service, "boss").await;
    let one = service.new_user("one").await;
    let two = service.new_user("two").await;
    let mut on_one = arrive(&service, &one).await;
    let mut on_two = arrive(&service, &two).await;
    let written = write(&service, &two, None, "hello").await;
    hears(&mut on_one).await;

    act(&service, &boss, "/admin/ban", minutes("one", 24 * 60)).await;
    let told = next(&mut on_one).await;
    assert_eq!(told["type"], "banned");
    assert!(is_in_minutes(&told["until"], 24 * 60), "{told}");
    assert_ends(&mut on_one).await;
    loop {
        let message = next_of_any_kind(&mut on_two).await;
        if message["type"] == "left" {
            assert_eq!(message["username"], "one");
            break;
        }
    }

    // Neither from this device nor from a new one, and not after a restart either
    let service = service.restart().await;
    let other = sign_in(&service, "one").await;
    for device in [&one, &other] {
        let (mut app, first) = enter(&service, device).await;
        assert_eq!(first, told);
        assert_ends(&mut app).await;
        let banned = (
            StatusCode::FORBIDDEN,
            "An admin has banned you from the lounge.".to_owned(),
        );
        for (path, body) in [
            (
                "/chat/send",
                json!({ "chat": "lounge", "text": "let me in" }),
            ),
            ("/chat/history", json!({ "chat": "lounge" })),
            (
                "/report",
                json!({ "about": "message", "id": written, "reason": "spam" }),
            ),
        ] {
            assert_eq!(ask(&service, device, path, &body).await, banned, "{path}");
        }
    }

    // A new ban replaces the last one, and the app is told that this one has no end.
    act(&service, &boss, "/admin/ban", about("one", "for_good")).await;
    assert_eq!(stored(&service, "one").await.banned_until, Some(FOR_GOOD));
    let for_good = json!({ "type": "banned", "until": null });
    assert_eq!(enter(&service, &one).await.1, for_good);
    let found = load(
        &service,
        &boss,
        "/admin/person",
        json!({ "username": "one" }),
    )
    .await;
    assert_eq!(found["ban"], json!({ "until": null }));
    act(&service, &boss, "/admin/ban", about("one", "over")).await;
    arrive(&service, &one).await;

    let soon = Timestamp::now() + SignedDuration::from_secs(1);
    let update = User::filter_by_username_lower("one").update();
    let update = update.banned_until(Some(soon));
    update.exec(&mut service.db.clone()).await.unwrap();
    assert_eq!(enter(&service, &one).await.1["type"], "banned");
    sleep(Duration::from_millis(1100)).await;
    arrive(&service, &one).await;

    // Whoever is banned can still leave for good (ACC-8).
    act(&service, &boss, "/admin/ban", about("one", "for_good")).await;
    let deleted = service.delete_account(&one, PASSWORD).await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
}

/// Everything that admins can do with what `one` and `two` have in the tests below.
fn everything(message: u64) -> Vec<(&'static str, Value)> {
    let person = json!({ "username": "two" });
    vec![
        ("/admin/reports", json!({ "is_done": false })),
        ("/admin/person", person.clone()),
        (
            "/admin/outcome",
            json!({ "id": 1, "outcome": "secret outcome" }),
        ),
        (
            "/admin/clear-pet-name",
            json!({ "username": "two", "kind": "cat" }),
        ),
        ("/admin/delete-message", json!({ "id": message })),
        ("/admin/mute", minutes("two", 10)),
        ("/admin/remove", person),
        ("/admin/ban", about("two", "for_good")),
        ("/admin/mute", about("two", "over")),
        ("/admin/ban", about("two", "over")),
    ]
}

/// Lets `two` enter with a pet that has a name, and `one` report a message of them. Returns the app
/// of `two` and the message.
async fn prepare(service: &Service, one: &str, two: &str) -> (LiveConnection, u64) {
    let mut appearance = service::appearance();
    appearance["pet"] = json!({ "kind": "cat", "name": "secret pet" });
    let changed = service.change_appearance(two, &appearance).await;
    assert_eq!(changed.status(), StatusCode::NO_CONTENT);
    let mut on_two = arrive(service, two).await;
    let message = write(service, two, None, "secret message").await;
    hears(&mut on_two).await;
    let report = json!({
        "about": "message", "id": message, "reason": "spam", "note": "secret note",
    });
    act(service, one, "/report", report).await;
    (on_two, message)
}

#[tokio::test]
async fn nobody_else_can_do_what_admins_can() {
    let service = start("admin_refused").await;
    let one = service.new_user("one").await;
    let two = service.new_user("two").await;
    let (mut on_two, message) = prepare(&service, &one, &two).await;

    for (path, body) in everything(message) {
        for user in [&one, &two] {
            assert_eq!(
                ask(&service, user, path, &body).await,
                only_admins(),
                "{path}"
            );
        }
        for signed_out in ["", "sign_in=made-up"] {
            let (status, _) = ask(&service, signed_out, path, &body).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        }
    }
    let mut db = service.db.clone();
    assert_eq!(hears(&mut on_two).await, [json!(null); 0]);
    let user = stored(&service, "two").await;
    assert_eq!((user.muted_until, user.banned_until), (None, None));
    assert_eq!(Message::all().exec(&mut db).await.unwrap().len(), 1);
    assert_eq!(Report::all().exec(&mut db).await.unwrap()[0].outcome, None);
    let pets = Pet::all().exec(&mut db).await.unwrap();
    assert_eq!(pets[0].name.as_deref(), Some("secret pet"));
}

#[tokio::test]
async fn admins_cannot_act_on_each_other_or_on_themselves() {
    let service = start("admin_admins").await;
    let boss = sign_in(&service, "boss").await;
    let second = sign_in(&service, "second_boss").await;
    let mut on_second = arrive(&service, &second).await;
    for (username, status) in [
        ("Second_Boss", StatusCode::CONFLICT),
        ("boss", StatusCode::UNPROCESSABLE_ENTITY),
        ("nobody_yet", StatusCode::NOT_FOUND),
    ] {
        for (path, body) in [
            ("/admin/mute", minutes(username, 10)),
            ("/admin/ban", minutes(username, 10)),
            ("/admin/ban", about(username, "for_good")),
            ("/admin/remove", json!({ "username": username })),
        ] {
            let (answer, _) = ask(&service, &boss, path, &body).await;
            assert_eq!(answer, status, "{path} {username}");
        }
    }
    assert_eq!(hears(&mut on_second).await, [json!(null); 0]);

    // Someone who was banned first and is in the list since then. They have no say until another
    // admin ends it.
    let update = User::filter_by_username_lower("second_boss").update();
    let update = update.banned_until(Some(FOR_GOOD));
    update.exec(&mut service.db.clone()).await.unwrap();
    let section = json!({ "is_done": false });
    let (status, _) = ask(&service, &second, "/admin/reports", &section).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    act(&service, &boss, "/admin/ban", about("second_boss", "over")).await;
    assert_eq!(reports(&service, &second, false).await, [json!(null); 0]);
}

/// The log of all tests in this file. The names in it tell which test an entry is from.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct ToMemory;

impl io::Write for ToMemory {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn each_action_leaves_one_entry_in_the_log_without_what_people_have_written() {
    static START: Once = Once::new();
    START.call_once(|| {
        let log = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_target(false);
        log.with_writer(|| ToMemory).init();
    });
    let service = Service::start("admin_log", "").await;
    let logger = service.new_user("Logger").await;
    let one = service.new_user("one").await;
    let two = service.new_user("two").await;
    let service = service
        .restart_with("admins = ['logger', 'log_nobody']")
        .await;
    let (_on_two, message) = prepare(&service, &one, &two).await;

    for (path, body) in everything(message) {
        // In this order, everything can be done once. What does not work leaves no entry.
        for is_first in [true, false] {
            let (status, answer) = ask(&service, &logger, path, &body).await;
            assert!(!is_first || status.is_success(), "{path} {answer}");
            if ["/admin/outcome", "/admin/mute", "/admin/ban"].contains(&path) {
                break;
            }
        }
    }
    let log = String::from_utf8(LOG.lock().unwrap().clone()).unwrap();
    let entries: Vec<_> = log
        .lines()
        .filter(|entry| entry.contains("Logger") || entry.contains("log_nobody"))
        .map(|entry| {
            let (time, entry) = entry.split_once(' ').unwrap();
            assert!(time.parse::<Timestamp>().is_ok(), "{time}");
            entry.trim_start().strip_prefix("INFO ").unwrap()
        })
        .collect();
    let muted = entries[4].strip_prefix("Admin Logger has muted two until ");
    let muted = json!(muted.unwrap());
    assert!(is_in_minutes(&muted, 10), "{muted}");
    let expected = [
        "`admins` in the config file has log_nobody, who has no account. Nobody can sign up with \
         this name while it is in the list",
        "Admin Logger has recorded the outcome of report 1 about two",
        "Admin Logger has cleared the name of the cat of two",
        &format!("Admin Logger has deleted message {message} of two"),
        entries[4],
        "Admin Logger has removed two from the lounge",
        "Admin Logger has banned two for good",
        "Admin Logger has ended the mute of two",
        "Admin Logger has ended the ban of two",
    ];
    assert_eq!(entries, expected);
    assert!(!log.contains("secret"), "{log}");
}
