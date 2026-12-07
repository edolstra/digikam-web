//! `POST /api/albums` (create a sub-album) and `DELETE /api/albums/:id`
//! (remove an empty one). Fixture: root `Collection` (`root/`) with albums 1
//! (`/`), 2 (`/Animals`, with photos and a folder on disk), 3
//! (`/Animals/Cats`) and 4 (`/Beach`).

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::Fixture;

async fn create(fx: &Fixture, parent: &str, name: &str) -> (StatusCode, Value) {
    fx.post_json("/api/albums", &json!({ "parent": parent, "name": name }))
        .await
}

/// The `Albums` row for a relativePath in root 1: `(id, date)`.
fn db_album(fx: &Fixture, rel: &str) -> Option<(i64, Option<String>)> {
    use rusqlite::OptionalExtension;
    fx.state
        .pool
        .get()
        .unwrap()
        .query_row(
            "SELECT id, date FROM Albums WHERE albumRoot = 1 AND relativePath = ?1",
            [rel],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .unwrap()
}

#[tokio::test]
async fn creates_and_deletes_a_subalbum() {
    let fx = Fixture::new();
    let (status, body) = create(&fx, "/Collection/Animals", " Birds ").await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["path"], "/Collection/Animals/Birds");
    assert_eq!(body["root"], "Collection");
    let dir = fx.root_base.join("Animals/Birds");
    assert!(dir.is_dir());

    // Digikam's columns: the relativePath, and today's date as an ISO date.
    let (id, date) = db_album(&fx, "/Animals/Birds").unwrap();
    assert_eq!(body["id"], id);
    let date = date.unwrap();
    assert!(date.len() == 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-');

    let (_, albums) = fx.get_json("/api/albums").await;
    assert!(albums
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["path"] == "/Collection/Animals/Birds"));

    // And away again (the undo).
    assert_eq!(
        fx.delete(&format!("/api/albums/{id}")).await,
        StatusCode::NO_CONTENT
    );
    assert!(db_album(&fx, "/Animals/Birds").is_none());
    assert!(!dir.exists());
}

#[tokio::test]
async fn creates_under_a_collection_root() {
    let fx = Fixture::new();
    let (status, body) = create(&fx, "/Collection", "Trips").await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["path"], "/Collection/Trips");
    assert!(db_album(&fx, "/Trips").is_some());
    assert!(fx.root_base.join("Trips").is_dir());
}

#[tokio::test]
async fn refuses_existing_names() {
    let fx = Fixture::new();
    // An album row (Cats; its folder doesn't even exist on disk).
    let (status, body) = create(&fx, "/Collection/Animals", "Cats").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("already exists"));
    assert!(!fx.root_base.join("Animals/Cats").exists());

    // A folder (or file) Digikam doesn't know about: refused, not adopted.
    std::fs::create_dir(fx.root_base.join("Animals/Dogs")).unwrap();
    let (status, _) = create(&fx, "/Collection/Animals", "Dogs").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(db_album(&fx, "/Animals/Dogs").is_none());
}

#[tokio::test]
async fn missing_parent_folder_is_a_conflict() {
    // /Beach has a row but no folder on disk.
    let fx = Fixture::new();
    let (status, _) = create(&fx, "/Collection/Beach", "Sunsets").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(db_album(&fx, "/Beach/Sunsets").is_none());
}

#[tokio::test]
async fn refuses_invalid_names_and_parents() {
    let fx = Fixture::new();
    for name in ["", "  ", "a/b", ".", "..", ".hidden", "a\nb"] {
        let (status, _) = create(&fx, "/Collection/Animals", name).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "name {name:?}");
    }
    let (status, _) = create(&fx, "/Collection/Animals", &"x".repeat(256)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for parent in ["/Collection/Nope", "/Nope", "", "/"] {
        let (status, _) = create(&fx, parent, "New").await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "parent {parent:?}"
        );
    }
}

#[tokio::test]
async fn forbidden_without_allow_writes() {
    let mut fx = Fixture::new();
    fx.state.allow_writes = false;
    let (status, _) = create(&fx, "/Collection/Animals", "Birds").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(fx.delete("/api/albums/3").await, StatusCode::FORBIDDEN);
    assert!(!fx.root_base.join("Animals/Birds").exists());
}

#[tokio::test]
async fn deletes_only_empty_albums() {
    let fx = Fixture::new();
    // Photos in it.
    assert_eq!(fx.delete("/api/albums/2").await, StatusCode::CONFLICT);
    // A collection's root album.
    assert_eq!(
        fx.delete("/api/albums/1").await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(fx.delete("/api/albums/999").await, StatusCode::NOT_FOUND);

    // Sub-albums in it.
    let (_, parent) = create(&fx, "/Collection", "Trips").await;
    let (_, child) = create(&fx, "/Collection/Trips", "Rome").await;
    let parent_id = parent["id"].as_i64().unwrap();
    assert_eq!(
        fx.delete(&format!("/api/albums/{parent_id}")).await,
        StatusCode::CONFLICT
    );

    // A file on disk that isn't in the DB: refused, the row stays.
    let child_id = child["id"].as_i64().unwrap();
    let stray = fx.root_base.join("Trips/Rome/stray.jpg");
    std::fs::write(&stray, b"x").unwrap();
    assert_eq!(
        fx.delete(&format!("/api/albums/{child_id}")).await,
        StatusCode::CONFLICT
    );
    assert!(db_album(&fx, "/Trips/Rome").is_some());

    // Emptied: child, then parent.
    std::fs::remove_file(&stray).unwrap();
    assert_eq!(
        fx.delete(&format!("/api/albums/{child_id}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        fx.delete(&format!("/api/albums/{parent_id}")).await,
        StatusCode::NO_CONTENT
    );
    assert!(!fx.root_base.join("Trips").exists());
}

#[tokio::test]
async fn missing_folder_blocks_deletion() {
    // The folder vanished behind our back: the DB and disk disagree.
    let fx = Fixture::new();
    let (_, body) = create(&fx, "/Collection/Animals", "Birds").await;
    std::fs::remove_dir(fx.root_base.join("Animals/Birds")).unwrap();
    let id = body["id"].as_i64().unwrap();
    assert_eq!(
        fx.delete(&format!("/api/albums/{id}")).await,
        StatusCode::CONFLICT
    );
    assert!(db_album(&fx, "/Animals/Birds").is_some());
}
