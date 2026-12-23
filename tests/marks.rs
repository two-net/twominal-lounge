//! Points at things and draws on a share as apps do, over the live connection.

mod service;
mod support;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use futures_util::SinkExt;
use serde_json::{Value, json};
use service::{LiveConnection, Service, next_with_voice};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;

/// Long enough for everything that is on its way.
const MOMENT: Duration = Duration::from_millis(300);

async fn send(app: &mut LiveConnection, message: Value) {
    let message = Message::text(message.to_string());
    app.send(message).await.unwrap();
}

/// Someone in the lounge, with their app.
struct User {
    app: LiveConnection,
    x: i64,
    y: i64,
}

impl User {
    /// Enters as the next new user. The third one arrives 6 tiles away from the first one, which
    /// is too far, and the second one is between them.
    async fn enter(service: &Service, username: &str) -> Self {
        let cookie = service.new_user(username).await;
        let (mut app, _) = service.connect(&cookie).await;
        let welcome = next_with_voice(&mut app).await;
        assert_eq!(welcome["type"], "welcome");
        let people = welcome["people"].as_array().unwrap();
        let user = people.iter().find(|p| p["username"] == username).unwrap();
        let (x, y) = (user["x"].as_i64().unwrap(), user["y"].as_i64().unwrap());
        Self { app, x, y }
    }

    async fn share(&mut self, is_on: bool) {
        send(&mut self.app, json!({ "type": "share", "is_on": is_on })).await;
    }

    /// Does something on the share of `sharer`.
    async fn mark(&mut self, sharer: &str, mut action: Value) {
        action["type"] = "mark".into();
        action["sharer"] = sharer.into();
        send(&mut self.app, action).await;
    }

    async fn draw(&mut self, sharer: &str, line: u64, points: Value, is_finished: bool) {
        let action = json!({
            "action": "draw", "line": line, "points": points, "is_finished": is_finished,
        });
        self.mark(sharer, action).await;
    }

    /// Walks up or down.
    async fn walk(&mut self, y: i64) {
        while self.y != y {
            self.y += (y - self.y).signum();
            let step = json!({
                "type": "move", "x": self.x, "y": self.y, "facing": "up", "put_backs": 0,
            });
            send(&mut self.app, step).await;
            sleep(MOMENT).await;
        }
    }

    /// The next message about marks, without what is the same in all of them.
    async fn next(&mut self) -> Value {
        loop {
            let mut message = next_with_voice(&mut self.app).await;
            if message["type"] == "marks" {
                message.as_object_mut().unwrap().remove("type");
                return message;
            }
        }
    }

    /// Checks that nothing about marks is on its way.
    async fn hears_nothing(&mut self) {
        let message = timeout(MOMENT, self.next()).await;
        assert!(message.is_err(), "{message:?}");
    }
}

/// The color of everyone on a share.
fn colors(message: &Value) -> HashMap<&str, u64> {
    let people = message["people"].as_array().unwrap().iter();
    let color = |person: &Value| person["color"].as_u64().unwrap();
    people
        .map(|person| (person["username"].as_str().unwrap(), color(person)))
        .collect()
}

fn drawn(username: &str, line: u64, points: Value, is_finished: bool) -> Value {
    json!({
        "sharer": "second", "change": "drawn",
        "username": username, "line": line, "points": points, "is_finished": is_finished,
    })
}

#[tokio::test]
async fn three_people_point_and_draw_on_a_share() {
    let service = Service::start("marks", "share.fade_seconds = 1").await;
    // Only the second one is connected to both others.
    let mut first = User::enter(&service, "first").await;
    let mut second = User::enter(&service, "second").await;
    let mut third = User::enter(&service, "third").await;
    assert_eq!((second.x - first.x, third.x - first.x), (3, 6));
    second.share(true).await;
    let mut latest = Vec::new();
    for user in [&mut first, &mut second, &mut third] {
        let all = user.next().await;
        assert_eq!(
            (&all["sharer"], &all["change"]),
            (&"second".into(), &"all".into())
        );
        assert_eq!((&all["cursors"], &all["lines"]), (&json!([]), &json!([])));
        latest.push(all);
    }
    // Everyone knows the same people, and nobody has the color of someone else.
    let known = colors(&latest[0]);
    assert_eq!(
        known.keys().copied().collect::<HashSet<_>>(),
        ["first", "second", "third"].into()
    );
    assert_eq!(known.values().collect::<HashSet<_>>().len(), 3);
    assert!(latest.iter().all(|all| colors(all) == known));

    let point = json!({ "action": "point", "at": [2500, 5000] });
    first.mark("second", point).await;
    let pointed = json!({
        "sharer": "second", "change": "pointed", "username": "first", "at": [2500, 5000],
    });
    for user in [&mut second, &mut third] {
        assert_eq!(user.next().await, pointed);
    }

    // The line arrives in the same parts in which it is drawn. The sharer can draw too.
    for (points, is_finished) in [
        (json!([[0, 0], [10_000, 10_000]]), false),
        (json!([[1, 2]]), false),
        (json!([]), true),
    ] {
        first.draw("second", 1, points.clone(), is_finished).await;
        let expected = drawn("first", 1, points, is_finished);
        for user in [&mut second, &mut third] {
            assert_eq!(user.next().await, expected);
        }
    }
    second.draw("second", 9, json!([[5, 5]]), true).await;
    for user in [&mut first, &mut third] {
        assert_eq!(user.next().await, drawn("second", 9, json!([[5, 5]]), true));
    }
    first.hears_nothing().await;

    // Someone who comes later gets the lines that have not faded.
    third.draw("second", 3, json!([[7, 7]]), false).await;
    second.next().await;
    sleep(Duration::from_secs(1)).await;
    // The fourth user would arrive too far away, and the fifth one arrives where the first is.
    service.new_user("fourth").await;
    let mut late = User::enter(&service, "fifth").await;
    assert_eq!(late.x, first.x, "the entrance is different");
    let all = late.next().await;
    assert_eq!(colors(&all).len(), 4);
    let line = json!({
        "username": "third", "line": 3, "color": known["third"],
        "points": [[7, 7]], "finished_ms_ago": null,
    });
    assert_eq!(all["lines"], json!([line]));
    let people = first.next().await;
    assert_eq!(people["change"], "drawn");
    let people = first.next().await;
    assert_eq!(
        (&people["change"], colors(&people).len()),
        (&"people".into(), 4)
    );
}

#[tokio::test]
async fn marks_reach_nobody_who_is_not_on_the_share() {
    let service = Service::start("marks_far", "").await;
    let mut first = User::enter(&service, "first").await;
    let mut second = User::enter(&service, "second").await;
    let mut third = User::enter(&service, "third").await;
    first.share(true).await;
    for user in [&mut first, &mut second] {
        assert_eq!(user.next().await["change"], "all");
    }
    second.draw("first", 1, json!([[1, 1]]), true).await;
    assert_eq!(first.next().await["change"], "drawn");
    // This one is too far away, and cannot do anything there either (SEC-3).
    third.draw("first", 1, json!([[1, 1]]), true).await;
    third.hears_nothing().await;
    first.hears_nothing().await;

    // Whoever walks away does not hear anything more.
    let y = first.y;
    first.walk(y - 6).await;
    let people = first.next().await;
    assert_eq!(colors(&people).keys().collect::<Vec<_>>(), [&"first"]);
    first.draw("first", 1, json!([[2, 2]]), true).await;
    second.draw("first", 2, json!([[2, 2]]), true).await;
    second.hears_nothing().await;
    first.hears_nothing().await;

    // When the share ends, everything on it is gone, also for the next one.
    first.share(false).await;
    first.share(true).await;
    let all = first.next().await;
    assert_eq!((&all["change"], &all["lines"]), (&"all".into(), &json!([])));
    second.hears_nothing().await;
}

#[tokio::test]
async fn the_sharer_decides_what_is_on_the_share() {
    let service = Service::start("marks_sharer", "").await;
    let mut first = User::enter(&service, "first").await;
    let mut second = User::enter(&service, "second").await;
    second.share(true).await;
    for user in [&mut first, &mut second] {
        assert_eq!(user.next().await["change"], "all");
    }
    let allow = |cursors: bool, drawing: bool, keeps_lines: bool| {
        json!({
            "request": 1, "cursors": cursors, "drawing": drawing, "keeps_lines": keeps_lines,
        })
    };
    let action = |name: &str, mut allowed: Value| {
        allowed["action"] = name.into();
        allowed
    };
    let point = json!({ "action": "point", "at": [1, 1] });
    let erased = |username: &str, line: u64| {
        json!({
            "sharer": "second", "change": "erased",
            "lines": [{ "username": username, "line": line }],
        })
    };

    // Only the sharer can do any of this.
    for name in ["clear", "allow"] {
        first
            .mark("second", action(name, allow(false, false, false)))
            .await;
    }
    first.hears_nothing().await;
    second.hears_nothing().await;

    // Without drawing and the cursors of others, only the sharer still has one.
    second
        .mark("second", action("allow", allow(false, false, false)))
        .await;
    for user in [&mut first, &mut second] {
        let mut expected = allow(false, false, false);
        (expected["sharer"], expected["change"]) = ("second".into(), "allowed".into());
        assert_eq!(user.next().await, expected);
    }
    first.mark("second", point.clone()).await;
    second.hears_nothing().await;
    second.mark("second", point).await;
    assert_eq!(first.next().await["change"], "pointed");
    // Whoever draws sees it at once, so their app has to take it back.
    first.draw("second", 1, json!([[1, 1]]), false).await;
    assert_eq!(first.next().await, erased("first", 1));
    second.hears_nothing().await;

    // Everyone can only erase their own lines, and the sharer all of them.
    second
        .mark("second", action("allow", allow(true, true, true)))
        .await;
    for user in [&mut first, &mut second] {
        let all = user.next().await;
        assert_eq!(all["change"], "all");
        assert_eq!(all["allowed"]["keeps_lines"], true);
    }
    first.draw("second", 2, json!([[1, 1]]), true).await;
    second.next().await;
    second.draw("second", 1, json!([[1, 1]]), true).await;
    first.next().await;
    first.mark("second", json!({ "action": "erase" })).await;
    for user in [&mut first, &mut second] {
        assert_eq!(user.next().await, erased("first", 2));
    }
    second.mark("second", json!({ "action": "clear" })).await;
    for user in [&mut first, &mut second] {
        assert_eq!(user.next().await, erased("second", 1));
    }
}

#[tokio::test]
async fn viewers_learn_whether_the_picture_has_the_pointer_of_the_sharer() {
    let service = Service::start("marks_pointer", "").await;
    let mut first = User::enter(&service, "first").await;
    let mut second = User::enter(&service, "second").await;
    // The web app does not say anything about it.
    first.share(true).await;
    for user in [&mut first, &mut second] {
        assert_eq!(user.next().await["has_pointer"], false);
    }
    let share = json!({ "type": "share", "is_on": true, "has_pointer": true });
    send(&mut second.app, share).await;
    for user in [&mut first, &mut second] {
        let all = user.next().await;
        assert_eq!(
            (&all["sharer"], &all["has_pointer"]),
            (&"second".into(), &true.into())
        );
    }
}

#[tokio::test]
async fn someone_from_the_line_learns_after_the_welcome_what_is_shared() {
    // It has to come in this order each time, and the wrong one can happen by luck only.
    for round in 0..5 {
        let config = "lounge.capacity = 2";
        let service = Service::start(&format!("marks_line_{round}"), config).await;
        // The third one arrives near the second one only.
        let first = User::enter(&service, "first").await;
        let mut second = User::enter(&service, "second").await;
        second.share(true).await;
        let cookie = service.new_user("third").await;
        let (mut third, _) = service.connect(&cookie).await;
        assert_eq!(next_with_voice(&mut third).await["type"], "in_line");
        drop(first);

        let mut latest = Vec::new();
        while let Ok(message) = timeout(MOMENT, next_with_voice(&mut third)).await {
            // The app forgets everything that came before it.
            if message["type"] == "welcome" {
                latest.clear();
            }
            latest.push(message);
        }
        let last = |kind: &str| latest.iter().rfind(|message| message["type"] == kind);
        assert_eq!(latest[0]["type"], "welcome");
        assert_eq!(last("connected").unwrap()["people"][0]["has_share"], true);
        let marks = last("marks").unwrap();
        assert_eq!((&marks["change"], colors(marks).len()), (&"all".into(), 2));
    }
}

/// Everything until others see a mark has to take 150 ms at most, 95% of the time (PRF-1). Most
/// of that is for the network and the apps.
#[tokio::test]
async fn others_see_a_line_grow_without_delay() {
    let service = Service::start("marks_delay", "").await;
    let mut first = User::enter(&service, "first").await;
    let mut second = User::enter(&service, "second").await;
    first.share(true).await;
    for user in [&mut first, &mut second] {
        assert_eq!(user.next().await["change"], "all");
    }
    let mut delays = Vec::new();
    for x in 0..60 {
        let start = Instant::now();
        second.draw("first", 1, json!([[x, 0]]), false).await;
        assert_eq!(first.next().await["points"], json!([[x, 0]]));
        delays.push(start.elapsed());
        sleep(Duration::from_millis(10)).await;
    }
    delays.sort_unstable();
    let delay = delays[delays.len() * 95 / 100];
    assert!(delay < Duration::from_millis(60), "{delay:?}");
}
