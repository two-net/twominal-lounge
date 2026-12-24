//! Plays with pets, and looks at them as others in the lounge do. Their names and who has one
//! out are in `appearance.rs`.

mod service;
mod support;

use reqwest::StatusCode;
use serde_json::{Value, json};
use service::{Fighter, Service, appearance, next_of_any_kind};

/// Brings a pet, or sends it home.
async fn bring(service: &Service, cookie: &str, pet: Value) {
    let mut choice = appearance();
    choice["pet"] = pet;
    let response = service.change_appearance(cookie, &choice).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

fn play_with(owner: &str) -> Value {
    json!({ "type": "play_with_pet", "username": owner })
}

/// The next message about pets or emotes.
async fn next_reaction(person: &mut Fighter) -> Value {
    loop {
        let message = next_of_any_kind(&mut person.connection).await;
        if ["pet_happy", "emoted"].contains(&message["type"].as_str().unwrap()) {
            return message;
        }
    }
}

#[tokio::test]
async fn everyone_sees_a_happy_pet_whoever_plays_with_it() {
    let service = Service::start("happy_pet", "").await;
    let owner = service.new_user("owner").await;
    bring(&service, &owner, json!({ "kind": "rabbit" })).await;
    let mut owner = Fighter::enter(&service, "owner", owner).await;
    let mut other = Fighter::new(&service, "other").await;

    let happy = json!({ "type": "pet_happy", "username": "owner" });
    other.send(play_with("owner")).await;
    assert_eq!(next_reaction(&mut owner).await, happy);
    assert_eq!(next_reaction(&mut other).await, happy);
    owner.send(play_with("owner")).await;
    assert_eq!(next_reaction(&mut owner).await, happy);
    assert_eq!(next_reaction(&mut other).await, happy);
}

#[tokio::test]
async fn nobody_can_play_with_a_pet_that_is_not_there() {
    let service = Service::start("no_pet", "").await;
    let owner = service.new_user("owner").await;
    bring(&service, &owner, json!({ "kind": "cat" })).await;
    bring(&service, &owner, Value::Null).await;
    let mut owner = Fighter::enter(&service, "owner", owner).await;
    let mut other = Fighter::new(&service, "other").await;

    for username in ["owner", "other", "nobody", ""] {
        other.send(play_with(username)).await;
    }
    other.send(json!({ "type": "play_with_pet" })).await;
    // Only this one shows.
    other
        .send(json!({ "type": "emote", "emote": "wave" }))
        .await;
    let waves = json!({ "type": "emoted", "username": "other", "emote": "wave" });
    assert_eq!(next_reaction(&mut owner).await, waves);

    // It comes back during the visit, and everyone can play with it at once.
    bring(&service, &owner.cookie, json!({ "kind": "cat" })).await;
    let pet = other.next("person").await["pet"].clone();
    assert_eq!(pet, json!({ "kind": "cat", "name": null }));
    other.send(play_with("owner")).await;
    let happy = json!({ "type": "pet_happy", "username": "owner" });
    assert_eq!(next_reaction(&mut owner).await, happy);
}
