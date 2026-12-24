//! Chooses an avatar and a pet, and looks at them as others in the lounge do, with
//! a real database.

mod service;
mod support;

use reqwest::StatusCode;
use serde_json::{Value, json};
use service::{PASSWORD, Service, appearance, assert_ends, cookie, next, next_of_any_kind};
use toasty::Db;
use twominal_lounge::models::{Pet, PetKind, User};

/// Every part of an avatar that the web app offers.
const PARTS: [(&str, &[&str]); 5] = [
    (
        "skin",
        &["porcelain", "fair", "tan", "olive", "brown", "deep"],
    ),
    (
        "hair",
        &[
            "none", "short", "spiky", "curly", "bob", "long", "ponytail", "bun",
        ],
    ),
    (
        "hair_color",
        &[
            "black", "brown", "auburn", "blond", "gray", "pink", "blue", "green",
        ],
    ),
    (
        "outfit",
        &["t_shirt", "hoodie", "jacket", "suit", "dress", "overalls"],
    ),
    (
        "outfit_color",
        &[
            "red", "orange", "yellow", "green", "blue", "purple", "white", "black",
        ],
    ),
];

/// Every pet that the web app offers.
const PETS: [&str; 6] = ["cat", "dog", "rabbit", "fox", "hedgehog", "duck"];

/// Without protection on arrival, what others see of a user does not change with time.
const CONFIG: &str = "pvp.protect_seconds = 0";

/// What others see of a user who has just entered, and has chosen to appear like this. Each
/// of the first users has a tile of their own at the entrance.
fn person(username: &str, user_id: u64, appearance: &Value) -> Value {
    let mut appearance = appearance.clone();
    if let Some(pet) = appearance["pet"].as_object_mut() {
        pet.entry("name").or_insert(Value::Null);
    }
    json!({
        "username": username,
        "look": appearance["look"],
        "pet": appearance["pet"],
        "level": 1,
        "status": "available",
        "health": 1.0,
        "recovers_in_ms": 0,
        "protected_ms": 0,
        "x": 23 + 3 * (user_id % 4),
        "y": 34,
        "facing": "down",
    })
}

/// The message that shows a user to everyone.
fn news(username: &str, user_id: u64, appearance: &Value) -> Value {
    let mut news = person(username, user_id, appearance);
    news["type"] = json!("person");
    news
}

/// Someone with a pet that keeps the name it has, if it has one.
fn with_pet(kind: Option<&str>) -> Value {
    let mut appearance = appearance();
    appearance["pet"] = kind.map_or(Value::Null, |kind| json!({ "kind": kind }));
    appearance
}

fn with_named_pet(kind: &str, name: &str) -> Value {
    let mut appearance = appearance();
    appearance["pet"] = json!({ "kind": kind, "name": name });
    appearance
}

/// The pets of the only user, with whether they are out.
async fn pets(db: &mut Db) -> Vec<(PetKind, Option<String>, bool)> {
    let mut pets = Pet::all().exec(db).await.unwrap();
    pets.sort_by_key(|pet| pet.id);
    let pets = pets.into_iter();
    pets.map(|pet| (pet.kind, pet.name, pet.is_out)).collect()
}

#[tokio::test]
async fn a_new_account_chooses_before_it_enters() {
    let service = Service::start("first_visit", CONFIG).await;
    let other = service.new_user("other").await;
    let (mut on_other, _) = service.connect(&other).await;
    assert_eq!(next(&mut on_other).await["type"], "welcome");

    let device = cookie(&service.sign_up("Someone", PASSWORD).await);
    // Leaving halfway changes nothing, so the steps come back.
    for _ in 0..2 {
        let (mut connection, _) = service.connect(&device).await;
        let message = next_of_any_kind(&mut connection).await;
        assert_eq!(message, json!({ "type": "first_visit" }));
        assert_ends(&mut connection).await;
    }

    let chosen = with_pet(Some("duck"));
    let response = service.change_appearance(&device, &chosen).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let (mut connection, _) = service.connect(&device).await;
    let welcome = next_of_any_kind(&mut connection).await;
    assert_eq!(welcome["type"], "welcome");
    let people = welcome["people"].as_array().unwrap();
    assert_eq!(people.len(), 2);
    assert!(people.contains(&person("Someone", 2, &chosen)), "{welcome}");
    assert!(people.contains(&person("other", 1, &appearance())));

    // This is the first that anyone else hears of the new user.
    let message = next_of_any_kind(&mut on_other).await;
    assert_eq!(message, news("Someone", 2, &chosen));
    drop(connection);
    let message = next_of_any_kind(&mut on_other).await;
    assert_eq!(message, json!({ "type": "left", "username": "Someone" }));
}

#[tokio::test]
async fn a_change_shows_to_everyone_at_once_and_stays() {
    let service = Service::start("change", CONFIG).await;
    let someone = service.new_user("Someone").await;
    let other = service.new_user("other").await;
    let (mut on_other, _) = service.connect(&other).await;
    assert_eq!(next(&mut on_other).await["type"], "welcome");
    let (mut connection, _) = service.connect(&someone).await;
    assert_eq!(next(&mut connection).await["type"], "welcome");
    let entered = next_of_any_kind(&mut on_other).await;
    assert_eq!(entered, news("Someone", 1, &appearance()));

    let mut changed = with_pet(Some("fox"));
    changed["look"]["hair"] = json!("curly");
    changed["look"]["outfit_color"] = json!("red");
    let response = service.change_appearance(&someone, &changed).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    for connection in [&mut on_other, &mut connection] {
        let message = next_of_any_kind(connection).await;
        assert_eq!(message, news("Someone", 1, &changed));
    }

    let service = service.restart().await;
    let (mut connection, _) = service.connect(&someone).await;
    let welcome = next(&mut connection).await;
    assert_eq!(welcome["people"], json!([person("Someone", 1, &changed)]));
}

#[tokio::test]
async fn an_appearance_that_is_incomplete_or_unknown_changes_nothing() {
    let mut service = Service::start("incomplete", "").await;
    let device = cookie(&service.sign_up("someone", PASSWORD).await);

    let mut old = appearance();
    old["pet"] = json!("cat");
    let cat = json!({ "pet": { "kind": "cat" } });
    let mut refused = vec![json!({}), cat, old, with_pet(Some("dragon"))];
    for (part, _) in PARTS {
        let mut missing = appearance();
        missing["look"].as_object_mut().unwrap().remove(part);
        let mut unknown = appearance();
        unknown["look"][part] = json!("golden");
        let mut empty = appearance();
        empty["look"][part] = json!("");
        refused.extend([missing, unknown, empty]);
    }
    for appearance in refused {
        let response = service.change_appearance(&device, &appearance).await;
        let status = response.status();
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{appearance}");
    }

    let users = User::all().exec(&mut service.db).await.unwrap();
    assert!(users[0].look.is_none());
    assert!(pets(&mut service.db).await.is_empty());
}

#[tokio::test]
async fn a_new_account_can_use_every_part_and_every_pet() {
    let service = Service::start("every_part", CONFIG).await;
    let device = service.new_user("someone").await;
    let (mut connection, _) = service.connect(&device).await;
    assert_eq!(next(&mut connection).await["type"], "welcome");

    let mut choices: Vec<_> = PETS.map(|pet| with_pet(Some(pet))).into();
    for (part, names) in PARTS {
        for name in names {
            let mut choice = appearance();
            choice["look"][part] = json!(name);
            choices.push(choice);
        }
    }
    for choice in choices {
        let response = service.change_appearance(&device, &choice).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT, "{choice}");
        let message = next_of_any_kind(&mut connection).await;
        assert_eq!(message, news("someone", 1, &choice));
    }
}

#[tokio::test]
async fn a_user_has_one_pet_of_each_kind_and_one_out_at_a_time() {
    let mut service = Service::start("pets", "").await;
    let device = service.new_user("someone").await;
    assert!(pets(&mut service.db).await.is_empty());

    let named = with_named_pet("cat", "Miso");
    service.change_appearance(&device, &named).await;
    let cat = |is_out| (PetKind::Cat, Some("Miso".to_owned()), is_out);
    let dog = |is_out| (PetKind::Dog, None, is_out);

    // Pets at home are still there, with their names.
    for (pet, expected) in [
        (Some("cat"), vec![cat(true)]),
        (Some("dog"), vec![cat(false), dog(true)]),
        (None, vec![cat(false), dog(false)]),
        (Some("cat"), vec![cat(true), dog(false)]),
    ] {
        let response = service.change_appearance(&device, &with_pet(pet)).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(pets(&mut service.db).await, expected, "{pet:?}");
        let (mut connection, _) = service.connect(&device).await;
        let welcome = next(&mut connection).await;
        let pet = &welcome["people"][0]["pet"];
        let is_out = expected.iter().find(|(.., is_out)| *is_out);
        assert_eq!(pet, &json!(is_out.map(shown)));
        // The user can still find those at home by their names.
        let all: Vec<_> = expected.iter().map(shown).collect();
        let mut pets = welcome["pets"].as_array().unwrap().clone();
        pets.sort_by_key(|pet| pet["kind"].to_string());
        assert_eq!(pets, all);
    }
}

/// A pet as the apps get it.
fn shown((kind, name, _): &(PetKind, Option<String>, bool)) -> Value {
    json!({ "kind": kind, "name": name })
}

#[tokio::test]
async fn everyone_learns_the_name_of_a_pet_at_once() {
    let service = Service::start("pet_name", CONFIG).await;
    let someone = service.new_user("Someone").await;
    let other = service.new_user("other").await;
    let (mut on_other, _) = service.connect(&other).await;
    assert_eq!(next(&mut on_other).await["type"], "welcome");
    let (mut connection, _) = service.connect(&someone).await;
    assert_eq!(next(&mut connection).await["type"], "welcome");
    next_of_any_kind(&mut on_other).await;

    let owls = "🦉".repeat(20);
    let mut new_look = with_pet(Some("fox"));
    new_look["look"]["hair"] = json!("curly");
    for (choice, name) in [
        (with_pet(Some("fox")), None),
        (with_named_pet("fox", "M"), Some("M")),
        (with_named_pet("fox", &format!(" {owls}\n")), Some(&*owls)),
        // Another avatar changes nothing about the pet.
        (new_look, Some(&*owls)),
        // Swapped, sent home, and out again
        (with_named_pet("duck", "Sir Quack"), Some("Sir Quack")),
        (with_pet(None), None),
        (with_pet(Some("fox")), Some(&*owls)),
        (with_named_pet("fox", " "), None),
        (with_pet(Some("duck")), Some("Sir Quack")),
    ] {
        let response = service.change_appearance(&someone, &choice).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT, "{choice}");
        let mut expected = news("Someone", 1, &choice);
        if !choice["pet"].is_null() {
            expected["pet"]["name"] = json!(name);
        }
        for connection in [&mut on_other, &mut connection] {
            assert_eq!(next_of_any_kind(connection).await, expected);
        }
    }

    // It is still there after everything has started again, on another device too.
    let service = service.restart().await;
    service.sign_out(&someone).await;
    let device = cookie(&service.sign_in("Someone", PASSWORD).await);
    let (mut connection, _) = service.connect(&device).await;
    let welcome = next(&mut connection).await;
    let duck = json!({ "kind": "duck", "name": "Sir Quack" });
    assert_eq!(welcome["people"][0]["pet"], duck);
    assert!(welcome["pets"].as_array().unwrap().contains(&duck));
}

#[tokio::test]
async fn a_name_that_is_too_long_changes_nothing() {
    let mut service = Service::start("long_pet_name", "").await;
    let device = service.new_user("someone").await;
    let named = with_named_pet("cat", "Miso");
    service.change_appearance(&device, &named).await;
    let expected = [(PetKind::Cat, Some("Miso".to_owned()), true)];

    for (kind, letter) in [("cat", "x"), ("cat", "🦉"), ("dog", "é")] {
        let mut choice = with_named_pet(kind, &letter.repeat(21));
        choice["look"]["hair"] = json!("curly");
        let response = service.change_appearance(&device, &choice).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let text = response.text().await.unwrap();
        assert!(text.contains("at most 20 characters"), "{text}");
        assert_eq!(pets(&mut service.db).await, expected);
        let users = User::all().exec(&mut service.db).await.unwrap();
        let look = json!(users[0].look.as_ref().unwrap().0);
        assert_eq!(look, appearance()["look"]);
    }
}

#[tokio::test]
async fn only_a_device_that_is_signed_in_can_change_the_appearance() {
    let mut service = Service::start("change_signed_out", "").await;
    let device = service.new_user("someone").await;
    service.sign_out(&device).await;
    for cookie in [&device, "__Host-sign_in=", "other=cookie"] {
        let changed = with_pet(Some("cat"));
        let response = service.change_appearance(cookie, &changed).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let text = response.text().await.unwrap();
        assert!(text.contains("not signed in"), "{text}");
    }
    assert!(pets(&mut service.db).await.is_empty());
}
