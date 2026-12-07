//! `DELETE /api/photos/:id` (move to Digikam's trash) and
//! `POST /api/photos/:id/restore`. Fixture: image 100 (`img001.jpg`) lives in
//! album 2 (`/Animals`) with a real file at `root/Animals/img001.jpg`.

use std::path::PathBuf;

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::{item_count, Fixture};

/// `Images.status` and `Images.album` straight from the DB.
fn db_row(fx: &Fixture, id: i64) -> (i64, Option<i64>) {
    fx.state
        .pool
        .get()
        .unwrap()
        .query_row(
            "SELECT status, album FROM Images WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

/// The files in a trash subdirectory (`files` / `info`), sorted.
fn trash_dir(fx: &Fixture, sub: &str) -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir(fx.root_base.join(".dtrash").join(sub)) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = dir.map(|e| e.unwrap().path()).collect();
    v.sort();
    v
}

async fn restore(fx: &Fixture, id: u64) -> (StatusCode, Value) {
    fx.post_json(&format!("/api/photos/{id}/restore"), &json!({}))
        .await
}

#[tokio::test]
async fn trashes_and_restores_in_digikams_format() {
    let fx = Fixture::new();
    let original = fx.root_base.join("Animals/img001.jpg");
    let bytes = std::fs::read(&original).unwrap();

    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NO_CONTENT);

    // The file moved into the root's .dtrash/files as `img001-<8 hex>.jpg`.
    assert!(!original.exists());
    let files = trash_dir(&fx, "files");
    assert_eq!(files.len(), 1);
    let trashed = files[0].file_name().unwrap().to_str().unwrap().to_string();
    let stem = trashed.strip_suffix(".jpg").unwrap();
    let hex = stem.strip_prefix("img001-").unwrap();
    assert!(hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(std::fs::read(&files[0]).unwrap(), bytes);

    // Its info file: JSON with the original path, the id (as a string), and
    // an ISO timestamp.
    let infos = trash_dir(&fx, "info");
    assert_eq!(
        infos,
        vec![fx.root_base.join(format!(".dtrash/info/{stem}.dtrashinfo"))]
    );
    let info: Value = serde_json::from_slice(&std::fs::read(&infos[0]).unwrap()).unwrap();
    assert_eq!(info["path"], original.to_str().unwrap());
    assert_eq!(info["imageid"], "100");
    let ts = info["deletiontimestamp"].as_str().unwrap();
    assert!(ts.len() == 20 && ts.as_bytes()[10] == b'T' && ts.ends_with('Z'));

    // The row is Trashed with no album, and gone from the API.
    assert_eq!(db_row(&fx, 100), (3, None));
    assert_eq!(fx.get("/api/photos/100").await.0, StatusCode::NOT_FOUND);
    let (_, page) = fx.get_json("/api/photos?recursive=true").await;
    assert!(page["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["id"] != 100));

    // Restore: back where it was, visible again, trash empty.
    let (status, _) = restore(&fx, 100).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(std::fs::read(&original).unwrap(), bytes);
    assert_eq!(db_row(&fx, 100), (1, Some(2)));
    assert!(trash_dir(&fx, "files").is_empty());
    assert!(trash_dir(&fx, "info").is_empty());
    let (status, detail) = fx.get_json("/api/photos/100").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["album_path"], "/Collection/Animals");
}

#[tokio::test]
async fn listing_count_drops_while_trashed() {
    let fx = Fixture::new();
    let (_, before) = fx.get_json("/api/photos?recursive=true").await;
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NO_CONTENT);
    let (_, after) = fx.get_json("/api/photos?recursive=true").await;
    assert_eq!(item_count(&after), item_count(&before) - 1);
}

#[tokio::test]
async fn sidecar_stays_put() {
    // Like Digikam: only the image goes to the trash.
    let fx = Fixture::new();
    let sidecar = fx.root_base.join("Animals/img001.jpg.xmp");
    std::fs::write(&sidecar, b"<x:xmpmeta/>").unwrap();
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NO_CONTENT);
    assert!(sidecar.exists());
    assert_eq!(trash_dir(&fx, "files").len(), 1);
}

#[tokio::test]
async fn trashing_twice_is_a_404() {
    let fx = Fixture::new();
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NO_CONTENT);
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NOT_FOUND);
    assert_eq!(fx.delete("/api/photos/9999").await, StatusCode::NOT_FOUND);
    assert_eq!(trash_dir(&fx, "info").len(), 1);
}

#[tokio::test]
async fn forbidden_without_allow_writes() {
    let mut fx = Fixture::new();
    fx.state.allow_writes = false;
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::FORBIDDEN);
    assert_eq!(restore(&fx, 100).await.0, StatusCode::FORBIDDEN);
    assert_eq!(db_row(&fx, 100), (1, Some(2)));
    assert!(fx.root_base.join("Animals/img001.jpg").exists());
}

#[tokio::test]
async fn missing_file_is_a_conflict_and_changes_nothing() {
    let fx = Fixture::new();
    std::fs::remove_file(fx.root_base.join("Animals/img001.jpg")).unwrap();
    let status = fx.delete("/api/photos/100").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(db_row(&fx, 100), (1, Some(2)));
    assert!(trash_dir(&fx, "info").is_empty());
}

#[tokio::test]
async fn restore_of_a_visible_photo_is_a_conflict() {
    let fx = Fixture::new();
    assert_eq!(restore(&fx, 100).await.0, StatusCode::CONFLICT);
    assert_eq!(restore(&fx, 9999).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn restore_without_a_trash_entry_is_a_conflict() {
    // E.g. the item was restored or the trash emptied in Digikam meanwhile.
    let fx = Fixture::new();
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NO_CONTENT);
    std::fs::remove_dir_all(fx.root_base.join(".dtrash/info")).unwrap();
    let (status, body) = restore(&fx, 100).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("trash entry"));
    assert_eq!(db_row(&fx, 100), (3, None));
}

#[tokio::test]
async fn restore_onto_an_existing_file_is_a_conflict() {
    let fx = Fixture::new();
    let original = fx.root_base.join("Animals/img001.jpg");
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NO_CONTENT);
    std::fs::write(&original, b"something else").unwrap();
    assert_eq!(restore(&fx, 100).await.0, StatusCode::CONFLICT);
    // Nothing changed: the newcomer is untouched, the trash intact.
    assert_eq!(std::fs::read(&original).unwrap(), b"something else");
    assert_eq!(db_row(&fx, 100), (3, None));
    assert_eq!(trash_dir(&fx, "files").len(), 1);
    assert_eq!(trash_dir(&fx, "info").len(), 1);
}

#[tokio::test]
async fn restore_into_a_taken_name_is_a_conflict() {
    // Another row took the name in the album meanwhile (e.g. Digikam scanned
    // a new file with that name — here without a file on disk).
    let fx = Fixture::new();
    assert_eq!(fx.delete("/api/photos/100").await, StatusCode::NO_CONTENT);
    fx.state
        .pool
        .get()
        .unwrap()
        .execute(
            "INSERT INTO Images(id, album, name, status, category) \
             VALUES (900, 2, 'img001.jpg', 1, 1)",
            [],
        )
        .unwrap();
    assert_eq!(restore(&fx, 100).await.0, StatusCode::CONFLICT);
    assert_eq!(db_row(&fx, 100), (3, None));
    assert_eq!(trash_dir(&fx, "files").len(), 1);
}
