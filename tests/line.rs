//! Fills the lounge, and waits in line as an app does.

mod service;
mod support;

use futures_util::future::join_all;
use futures_util::{FutureExt, StreamExt};
use serde_json::{Value, json};
use service::{LiveConnection, PASSWORD, Service, assert_ends, cookie, next, next_of_any_kind};
use tokio_tungstenite::tungstenite::Message;

const CONFIG: &str = "lounge.capacity = 2";

fn in_line(place: usize) -> Value {
    json!({ "type": "in_line", "place": place })
}

/// Connects a device, and returns the first message too.
async fn connect(service: &Service, cookie: &str) -> (LiveConnection, Value) {
    let (mut connection, _) = service.connect(cookie).await;
    let message = next_of_any_kind(&mut connection).await;
    (connection, message)
}

/// Connects a new user, and returns the first message too.
async fn arrive(service: &Service, username: &str) -> (LiveConnection, Value) {
    let cookie = service.new_user(username).await;
    connect(service, &cookie).await
}

/// The names of everyone in the lounge, in order.
fn names(welcome: &Value) -> Vec<&str> {
    assert_eq!(welcome["type"], "welcome", "{welcome}");
    let people = welcome["people"].as_array().unwrap().iter();
    let mut names: Vec<_> = people.map(|p| p["username"].as_str().unwrap()).collect();
    names.sort();
    names
}

/// Checks that nothing about the lounge has arrived.
fn assert_quiet(connection: &mut LiveConnection) {
    assert_eq!(all_that_came(connection), [""; 0]);
}

/// The types of all messages that have arrived.
fn all_that_came(connection: &mut LiveConnection) -> Vec<String> {
    let mut types = Vec::new();
    while let Some(message) = connection.next().now_or_never() {
        match message.unwrap().unwrap() {
            Message::Ping(_) => {}
            Message::Text(text) => {
                let message: Value = serde_json::from_str(&text).unwrap();
                types.push(message["type"].as_str().unwrap().to_owned());
            }
            other => panic!("unexpected message: {other}"),
        }
    }
    types
}

#[tokio::test]
async fn the_first_in_line_enters_when_someone_leaves() {
    let service = Service::start("line", CONFIG).await;
    let (first, _) = arrive(&service, "first").await;
    let (mut second, welcome) = arrive(&service, "second").await;
    assert_eq!(names(&welcome), ["first", "second"]);

    let (mut third, message) = arrive(&service, "third").await;
    assert_eq!(message, in_line(1));
    let (mut fourth, message) = arrive(&service, "fourth").await;
    assert_eq!(message, in_line(2));

    // The apps in line say nothing.
    drop(first);
    let welcome = next_of_any_kind(&mut third).await;
    assert_eq!(names(&welcome), ["second", "third"]);
    assert_eq!(welcome["username"], "third");
    assert_eq!(next_of_any_kind(&mut fourth).await, in_line(1));

    // In the lounge, nobody has heard of those who only wait.
    let message = next_of_any_kind(&mut second).await;
    assert_eq!(message, json!({ "type": "left", "username": "first" }));
    let message = next_of_any_kind(&mut second).await;
    assert_eq!(message["type"], "person");
    assert_eq!(message["username"], "third");
    // Whom they are connected to can come at any time.
    let rest = all_that_came(&mut second);
    assert!(rest.iter().all(|kind| kind == "connected"), "{rest:?}");
    // And those who wait do not hear about the lounge.
    assert_quiet(&mut fourth);
}

#[tokio::test]
async fn leaving_the_line_frees_the_place() {
    let service = Service::start("leave_line", CONFIG).await;
    let (first, _) = arrive(&service, "first").await;
    let (_second, _) = arrive(&service, "second").await;
    let (third, message) = arrive(&service, "third").await;
    assert_eq!(message, in_line(1));
    let device = service.new_user("fourth").await;
    let (mut fourth, message) = connect(&service, &device).await;
    assert_eq!(message, in_line(2));
    let (mut fifth, message) = arrive(&service, "fifth").await;
    assert_eq!(message, in_line(3));

    drop(third);
    assert_eq!(next_of_any_kind(&mut fourth).await, in_line(1));
    assert_eq!(next_of_any_kind(&mut fifth).await, in_line(2));

    // Signing out leaves the line too.
    service.sign_out(&device).await;
    let message = next_of_any_kind(&mut fourth).await;
    assert_eq!(message, json!({ "type": "signed_out" }));
    assert_eq!(next_of_any_kind(&mut fifth).await, in_line(1));
    assert_ends(&mut fourth).await;

    drop(first);
    let welcome = next_of_any_kind(&mut fifth).await;
    assert_eq!(names(&welcome), ["fifth", "second"]);
}

#[tokio::test]
async fn the_lounge_never_holds_too_many() {
    let service = Service::start("rush", CONFIG).await;
    let mut devices = Vec::new();
    for number in 0..10 {
        devices.push(service.new_user(&format!("user_{number}")).await);
    }
    let arrivals = devices.iter().map(|device| connect(&service, device));
    let (mut inside, mut line) = (Vec::new(), Vec::new());
    for (connection, message) in join_all(arrivals).await {
        match message["place"].as_u64() {
            Some(place) => line.push((place, connection)),
            None => {
                assert!(names(&message).len() <= 2, "{message}");
                inside.push(connection);
            }
        }
    }
    assert_eq!(inside.len(), 2);
    line.sort_by_key(|&(place, _)| place);
    let places: Vec<_> = line.iter().map(|&(place, _)| place).collect();
    assert_eq!(places, [1, 2, 3, 4, 5, 6, 7, 8]);

    // Everyone gets their turn, in order.
    for (_, mut connection) in line {
        drop(inside.remove(0));
        let welcome = loop {
            let message = next_of_any_kind(&mut connection).await;
            if message["type"] != "in_line" {
                break message;
            }
        };
        assert_eq!(names(&welcome).len(), 2);
        inside.push(connection);
    }
}

#[tokio::test]
async fn another_device_of_the_account_does_not_wait_again() {
    let service = Service::start("line_devices", CONFIG).await;
    let (first, _) = arrive(&service, "first").await;
    let laptop = service.new_user("second").await;
    let (mut on_laptop, _) = connect(&service, &laptop).await;
    let waiting = service.new_user("third").await;
    let (mut third, message) = connect(&service, &waiting).await;
    assert_eq!(message, in_line(1));
    let (mut fourth, message) = arrive(&service, "fourth").await;
    assert_eq!(message, in_line(2));

    // The visit moves to the other device, although the lounge is full.
    let desktop = cookie(&service.sign_in("second", PASSWORD).await);
    let (_on_desktop, welcome) = connect(&service, &desktop).await;
    assert_eq!(names(&welcome), ["first", "second"]);
    assert_eq!(next(&mut on_laptop).await["type"], "entered_elsewhere");
    assert_ends(&mut on_laptop).await;

    // So does a place in line.
    let (mut other_tab, message) = connect(&service, &waiting).await;
    assert_eq!(message, in_line(1));
    assert_eq!(next(&mut third).await["type"], "entered_elsewhere");
    assert_ends(&mut third).await;
    assert_quiet(&mut fourth);

    drop(first);
    let welcome = next_of_any_kind(&mut other_tab).await;
    assert_eq!(names(&welcome), ["second", "third"]);
    assert_eq!(next_of_any_kind(&mut fourth).await, in_line(1));
}
