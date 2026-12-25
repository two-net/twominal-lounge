//! Reports others as an app does, with a real database (MOD-2).

mod service;
mod support;

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use reqwest::StatusCode;
use serde_json::{Value, json};
use service::{LiveConnection, PASSWORD, Service, next};
use tokio::time::timeout;
use twominal_lounge::cleanup::remove_expired;
use twominal_lounge::models::{Message, Report, ReportReason};

/// Longer than any message takes.
const MOMENT: Duration = Duration::from_millis(300);

const DAY: SignedDuration = SignedDuration::from_hours(24);

/// Someone in the lounge.
struct User<'a> {
    service: &'a Service,
    cookie: String,
    app: LiveConnection,
}

impl<'a> User<'a> {
    async fn new(service: &'a Service, username: &str) -> Self {
        let cookie = service.new_user(username).await;
        let (mut app, _) = service.connect(&cookie).await;
        assert_eq!(next(&mut app).await["type"], "welcome");
        Self {
            service,
            cookie,
            app,
        }
    }

    /// Sends a request, and returns the status and the reason if it was refused.
    async fn ask(&self, path: &str, body: &Value) -> (StatusCode, String) {
        let headers = [
            ("content-type", "application/json"),
            ("cookie", self.cookie.as_str()),
        ];
        let response = self.service.post(path, &headers, body.to_string()).await;
        (response.status(), response.text().await.unwrap())
    }

    /// Writes to the lounge, or to one person, and returns the ID of the message.
    async fn write(&mut self, to: Option<&str>, text: &str) -> u64 {
        let message = match to {
            None => json!({ "chat": "lounge", "text": text }),
            Some(name) => json!({ "chat": "direct", "username": name, "text": text }),
        };
        assert_eq!(self.ask("/chat/send", &message).await, done());
        loop {
            let message = next(&mut self.app).await;
            if message["text"] == text {
                return message["id"].as_u64().unwrap();
            }
        }
    }

    async fn report(&self, body: Value) -> (StatusCode, String) {
        self.ask("/report", &body).await
    }

    /// Everything that the app hears until nothing comes for a moment, apart from news.
    async fn hears(&mut self) -> Vec<Value> {
        let mut messages = Vec::new();
        while let Ok(message) = timeout(MOMENT, next(&mut self.app)).await {
            messages.push(message);
        }
        messages
    }
}

fn done() -> (StatusCode, String) {
    (StatusCode::NO_CONTENT, String::new())
}

fn person(username: &str) -> Value {
    json!({ "about": "person", "username": username, "reason": "spam" })
}

fn message(id: u64) -> Value {
    json!({ "about": "message", "id": id, "reason": "harassment" })
}

fn gone() -> (StatusCode, String) {
    (
        StatusCode::NOT_FOUND,
        "This message is gone. You can report the person instead.".to_owned(),
    )
}

/// Everything that was reported, the oldest one first.
async fn reports(service: &Service) -> Vec<Report> {
    let mut db = service.db.clone();
    let mut reports = Report::all().exec(&mut db).await.unwrap();
    reports.sort_by_key(|report| report.id);
    reports
}

/// The copies of messages in all reports.
async fn copies(service: &Service) -> Vec<Option<String>> {
    let reports = reports(service).await.into_iter();
    reports.map(|report| report.message_text).collect()
}

#[tokio::test]
async fn people_and_messages_can_be_reported_and_nobody_else_hears_of_it() {
    let service = Service::start("report_all", "").await;
    let mut one = User::new(&service, "one").await;
    let mut two = User::new(&service, "two").await;
    let to_all = one.write(None, "rude to all").await;
    let to_two = one.write(Some("two"), "rude to two").await;
    one.hears().await;
    two.hears().await;

    // Capitals do not matter, as everywhere else.
    let mut about_person = person("ONE");
    about_person["note"] = json!(" They follow me.\r\nAll day.\0 ");
    let mut about_message = message(to_all);
    // An app cannot say who has written it, or what.
    about_message["username"] = json!("two");
    about_message["text"] = json!("made up");
    about_message["note"] = json!(" \n");
    for report in [about_person, about_message, message(to_two)] {
        assert_eq!(two.report(report).await, done());
    }

    let reports = reports(&service).await;
    let stored: Vec<_> = reports
        .iter()
        .map(|report| {
            assert_eq!((report.reporter_id, report.reported_id), (2, 1));
            assert_eq!(report.outcome, None);
            let copied = report.message_text.as_deref();
            let original = [("rude to all", to_all), ("rude to two", to_two)];
            let original = original.iter().find(|(text, _)| Some(*text) == copied);
            assert_eq!(report.message_id, original.map(|(_, id)| *id));
            let [note, text] = [&report.note, &report.message_text].map(Option::as_deref);
            (report.reason, note, text)
        })
        .collect();
    let (spam, harassment) = (ReportReason::Spam, ReportReason::Harassment);
    assert_eq!(
        stored,
        [
            (spam, Some("They follow me.\nAll day."), None),
            (harassment, None, Some("rude to all")),
            (harassment, None, Some("rude to two")),
        ]
    );
    assert_eq!(one.hears().await, Vec::<Value>::new());
    assert_eq!(two.hears().await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_report_keeps_its_copy_of_a_message_that_is_gone() {
    let service = Service::start("report_copy", "").await;
    let mut one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let deleted = one.write(None, "deleted").await;
    let expired = one.write(Some("two"), "expired").await;
    for id in [deleted, expired] {
        assert_eq!(two.report(message(id)).await, done());
    }

    let answer = one.ask("/chat/delete", &json!({ "id": deleted })).await;
    assert_eq!(answer, done());
    assert_eq!(two.report(message(deleted)).await, gone());

    // The clean-up only runs once a day, but nobody can load the message any more.
    let mut db = service.db.clone();
    Message::filter_by_id(expired)
        .update()
        .sent_at(Timestamp::now() - 31 * DAY)
        .exec(&mut db)
        .await
        .unwrap();
    assert_eq!(two.report(message(expired)).await, gone());
    remove_expired(&mut db, 30, 30, Timestamp::now())
        .await
        .unwrap();

    assert!(Message::all().exec(&mut db).await.unwrap().is_empty());
    let expected = ["deleted", "expired"].map(|text| Some(text.to_owned()));
    assert_eq!(copies(&service).await, expected);
}

#[tokio::test]
async fn a_report_has_a_reason_and_can_have_a_note() {
    let service = Service::start("report_reason", "").await;
    let one = User::new(&service, "one").await;
    let _two = User::new(&service, "two").await;
    for reason in [Value::Null, json!(""), json!("rude")] {
        let mut report = person("two");
        report["reason"] = reason;
        // The app never sends these, so the exact answer does not matter.
        let (status, _) = one.report(report).await;
        assert!(status.is_client_error(), "{status}");
    }
    let mut report = person("two");
    report.as_object_mut().unwrap().remove("reason");
    let (status, _) = one.report(report).await;
    assert!(status.is_client_error(), "{status}");

    let mut report = person("two");
    report["note"] = json!("🦉".repeat(501));
    let refused = (
        StatusCode::UNPROCESSABLE_ENTITY,
        "A note has at most 500 characters.".to_owned(),
    );
    assert_eq!(one.report(report.clone()).await, refused);
    assert!(reports(&service).await.is_empty());

    let longest = "🦉".repeat(500);
    report["note"] = json!(longest);
    assert_eq!(one.report(report).await, done());
    assert_eq!(reports(&service).await[0].note, Some(longest));
}

#[tokio::test]
async fn every_reason_of_the_app_can_be_stored() {
    let service = Service::start("report_reasons", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let _three = User::new(&service, "three").await;
    // The same as in `web/src/reports.ts`
    let reasons = ["harassment", "hate", "threats", "sexual", "spam", "other"];
    for (index, reason) in reasons.iter().enumerate() {
        // One user alone cannot send that many.
        let user = if index % 2 == 0 { &one } else { &two };
        let mut report = person("three");
        report["reason"] = json!(reason);
        assert_eq!(user.report(report).await, done());
    }
    let stored = reports(&service).await.into_iter();
    let stored: Vec<_> = stored.map(|report| json!(report.reason)).collect();
    assert_eq!(stored, reasons);
}

#[tokio::test]
async fn only_someone_else_and_what_they_have_written_to_the_user_can_be_reported() {
    let service = Service::start("report_refused", "").await;
    let mut one = User::new(&service, "one").await;
    let mut two = User::new(&service, "two").await;
    let three = User::new(&service, "three").await;
    let own = two.write(None, "my own").await;
    let between_others = one.write(Some("three"), "not for two").await;
    let block = json!({ "username": "one", "is_blocked": true });
    assert_eq!(two.ask("/block", &block).await, done());
    // The other one must not find out that this was kept from them.
    let withheld = one.write(Some("two"), "withheld").await;

    for id in [own, between_others, withheld, 1_000_000] {
        assert_eq!(two.report(message(id)).await, gone(), "{id}");
    }
    let (status, _) = two.report(person("nobody")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = two.report(person("Two")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let headers = [("content-type", "application/json")];
    let response = service.post("/report", &headers, person("one").to_string());
    assert_eq!(response.await.status(), StatusCode::UNAUTHORIZED);
    assert!(reports(&service).await.is_empty());

    // Those who are blocked can still be reported.
    assert_eq!(two.report(person("one")).await, done());
    assert_eq!(three.report(message(between_others)).await, done());
    let expected = [None, Some("not for two".to_owned())];
    assert_eq!(copies(&service).await, expected);
}

#[tokio::test]
async fn each_user_can_send_5_reports_an_hour() {
    let service = Service::start("report_limit", "").await;
    let one = User::new(&service, "one").await;
    let two = User::new(&service, "two").await;
    let _three = User::new(&service, "three").await;
    for _ in 0..5 {
        assert_eq!(one.report(person("three")).await, done());
        // What is refused does not count.
        assert_eq!(one.report(message(1_000_000)).await, gone());
    }
    let refused = (
        StatusCode::TOO_MANY_REQUESTS,
        "You have sent 5 reports within an hour, which is the most. Try again later.".to_owned(),
    );
    for _ in 0..2 {
        assert_eq!(one.report(person("three")).await, refused);
    }
    assert_eq!(reports(&service).await.len(), 5);

    // Everyone has a limit of their own, also those who are reported.
    assert_eq!(two.report(person("one")).await, done());
    assert_eq!(two.report(person("three")).await, done());
}

#[tokio::test]
async fn deleting_an_account_deletes_its_reports() {
    let service = Service::start("report_deleted", "").await;
    let leaver = User::new(&service, "leaver").await;
    let stayer = User::new(&service, "stayer").await;
    assert_eq!(leaver.report(person("stayer")).await, done());
    assert_eq!(stayer.report(person("leaver")).await, done());
    let response = service.delete_account(&leaver.cookie, PASSWORD).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(reports(&service).await.is_empty());
    let (status, _) = stayer.report(person("leaver")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
