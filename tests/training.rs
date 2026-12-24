//! Beats dummies in the training room as apps do, with a real database.

mod service;
mod support;

use std::time::Duration;

use serde_json::{Value, json};
use service::{COOLDOWN, Fighter, Service, exp, next_of_any_kind};
use tokio::time::{Instant, sleep, sleep_until};

const SECOND: Duration = Duration::from_secs(1);

/// The dummy that people get to first, coming through the lower door.
const DUMMY: (i64, i64) = (43, 8);

/// Walks from the entrance to the right side of the dummy.
async fn walk_to_the_dummy(user: &mut Fighter) {
    // The bookcases near the entrance leave a gap from 25 to 30.
    while user.y > 26 {
        let x = user.x + i64::from(user.x < 26) - i64::from(user.x > 29);
        user.walk(x, user.y - 1, "up").await;
    }
    while user.x < 45 {
        user.walk(user.x + 1, user.y, "right").await;
    }
    while user.y > 9 {
        user.walk(user.x, user.y - 1, "up").await;
    }
    user.walk(DUMMY.0 + 1, DUMMY.1, "left").await;
}

async fn two_people(service: &Service) -> (Fighter, Fighter) {
    let mut first = Fighter::new(service, "first").await;
    let mut second = Fighter::new(service, "second").await;
    tokio::join!(
        walk_to_the_dummy(&mut first),
        walk_to_the_dummy(&mut second)
    );
    (first, second)
}

/// What someone who enters now is told.
async fn welcome(service: &Service, cookie: &str) -> Value {
    let (mut connection, _) = service.connect(cookie).await;
    let welcome = next_of_any_kind(&mut connection).await;
    assert_eq!(welcome["type"], "welcome");
    welcome
}

/// With all starting values, which takes a while.
#[tokio::test]
async fn everyone_who_hit_a_dummy_gets_exp_that_outlives_the_service() {
    let service = Service::start("training", "").await;
    let (mut first, mut second) = two_people(&service).await;
    let hurt = |health: f64| {
        let (x, y) = DUMMY;
        json!({ "x": x, "y": y, "health": health, "returns_in_ms": 0 })
    };
    // They stand on the same tile, but nobody can hit anyone else here.
    assert_eq!(second.attack().await, hurt(0.8));
    for health in [0.6, 0.4, 0.2] {
        assert_eq!(first.attack().await, hurt(health));
        sleep(COOLDOWN).await;
    }
    first.send(json!({ "type": "attack" })).await;
    for user in [&mut first, &mut second] {
        let progress = json!({
            "type": "progress", "level": 1, "total_exp": 10, "exp": 10, "needed": 100,
        });
        assert_eq!(user.next("progress").await, progress);
    }
    let beaten_at = Instant::now();

    // Those who come later see that it is beaten, and have no EXP for it.
    let late = service.new_user("late").await;
    let welcome_late = welcome(&service, &late).await;
    assert_eq!(welcome_late["progress"]["total_exp"], 0);
    let dummies = welcome_late["dummies"].as_array().unwrap();
    assert_eq!(dummies.len(), 1);
    assert_eq!(dummies[0]["health"], 0.0);
    let returns_in_ms = dummies[0]["returns_in_ms"].as_u64().unwrap();
    assert!((1..3000).contains(&returns_in_ms), "{returns_in_ms}");

    // It comes back after three seconds, with full health.
    sleep_until(beaten_at + 2 * SECOND).await;
    assert_eq!(second.attack().await, Value::Null);
    sleep_until(beaten_at + 3 * SECOND).await;
    assert_eq!(second.attack().await, hurt(0.8));

    // A crash loses nothing that is older than ten seconds.
    sleep_until(beaten_at + 10 * SECOND).await;
    let service = service.restart().await;
    for (user, total_exp) in [(&first, 10), (&second, 10)] {
        let welcome = welcome(&service, &user.cookie).await;
        assert_eq!(welcome["progress"]["total_exp"], total_exp);
        assert_eq!(welcome["dummies"], json!([]));
    }
}

#[tokio::test]
async fn everyone_sees_a_new_level_before_it_is_saved() {
    let settings = "training.dummy_health = 10\ntraining.exp_per_dummy = 300";
    let mut service = Service::start("training_levels", settings).await;
    let (mut first, mut second) = two_people(&service).await;
    assert_eq!(first.attack().await["health"], 0.0);
    let leveled_up = json!({
        "type": "leveled_up",
        "username": "first",
        "level": 3,
        "health": 1.0,
        "recovers_in_ms": 0,
        "protected_ms": 0,
    });
    assert_eq!(second.next("leveled_up").await, leveled_up);

    // Coming back at once does not bring back the old level.
    let welcome = welcome(&service, &first.cookie).await;
    let progress = json!({ "level": 3, "total_exp": 300, "exp": 0, "needed": 300 });
    assert_eq!(welcome["progress"], progress);
    let people = welcome["people"].as_array().unwrap();
    let level = |username: &str| {
        let person = people.iter().find(|one| one["username"] == username);
        person.unwrap()["level"].clone()
    };
    assert_eq!([level("first"), level("second")], [json!(3), json!(1)]);

    sleep(10 * SECOND).await;
    assert_eq!(exp(&mut service).await, [300, 0]);
}
