//! `POST /albums` (create a sub-album: a folder on disk + Digikam's `Albums`
//! row) and `DELETE /albums/:id` (remove an *empty* album again — the client's
//! undo of a creation).

use std::fs;
use std::io::ErrorKind;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use rusqlite::{OptionalExtension, TransactionBehavior};
use serde::Deserialize;

use super::{require_writes, run_blocking};
use crate::db::{album_display_path, image_abs_path, AppState};
use crate::error::{AppError, AppResult};
use crate::models::AlbumNode;
use crate::query::{album_root_and_rel, album_segments, escape_like};

/// Body of `POST /albums`.
#[derive(Debug, Deserialize)]
pub struct NewAlbum {
    /// The parent album's display path (`/Collection/Animals`), as in the
    /// `album=` query parameter.
    parent: String,
    /// The new album's (folder) name.
    name: String,
}

/// `POST /albums` — create a sub-album of `parent` named `name`, the way
/// Digikam does: the folder on disk plus an `Albums` row (`relativePath`,
/// today's `date`; `modificationDate` left NULL, so Digikam's next scan looks
/// at the folder once — its scanner reuses the row rather than adding one).
/// Requires `--allow-writes` (else 403). A 422 for an invalid name (empty,
/// `/`, `.`/`..`, a leading `.` — a hidden folder, like the trash's `.dtrash`
/// — control characters, over 255 bytes) or an unknown parent (also the
/// virtual top level: collections aren't created here); a 409 when an album or
/// a file/folder of that name already exists, or the parent's folder is
/// missing on disk. All or nothing. Logged. Returns 201 with the new album.
pub async fn create_album(
    State(state): State<AppState>,
    Json(req): Json<NewAlbum>,
) -> AppResult<(StatusCode, Json<AlbumNode>)> {
    require_writes(&state)?;
    let name = checked_name(&req.name)?;
    let node = run_blocking(&state, move |conn, state| {
        let segments = album_segments(&req.parent);
        let unknown = || AppError::Unprocessable(format!("unknown album {}", req.parent));
        let (label, rel) = album_root_and_rel(&segments).ok_or_else(unknown)?;
        let (&root_id, root) = state
            .roots
            .iter()
            .find(|(_, r)| r.label == label)
            .ok_or_else(unknown)?;
        let parent_rel = rel.unwrap_or_else(|| "/".into());

        // IMMEDIATE, as in patch_photo: take the write lock up front.
        let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        conn.query_row(
            "SELECT 1 FROM Albums WHERE albumRoot = ?1 AND relativePath = ?2",
            rusqlite::params![root_id, parent_rel],
            |_| Ok(()),
        )
        .optional()?
        .ok_or_else(unknown)?;
        let new_rel = if parent_rel == "/" {
            format!("/{name}")
        } else {
            format!("{parent_rel}/{name}")
        };
        let path = album_display_path(root, &new_rel);
        conn.execute(
            "INSERT INTO Albums (albumRoot, relativePath, date) \
             VALUES (?1, ?2, date('now', 'localtime'))",
            rusqlite::params![root_id, new_rel],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _)
                if f.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                AppError::Conflict(format!("an album named \"{name}\" already exists"))
            }
            e => e.into(),
        })?;
        let id = conn.last_insert_rowid();
        // The folder comes last, between the final DB statement and the
        // commit (as with moves): a failed mkdir drops the transaction, a
        // failed commit removes the folder again. `create_dir`, not
        // `create_dir_all`: the parent must exist, and an existing folder
        // (one Digikam hasn't scanned yet, say) is refused, not adopted.
        let dir = image_abs_path(root, &parent_rel, &name);
        fs::create_dir(&dir).map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => AppError::Conflict(format!(
                "a file or folder named \"{name}\" already exists in {}",
                dir.parent().expect("has a parent").display()
            )),
            ErrorKind::NotFound => AppError::Conflict(format!(
                "the album's folder is missing on disk: {}",
                dir.parent().expect("has a parent").display()
            )),
            _ => AppError::Internal(anyhow::anyhow!("creating {}: {e}", dir.display())),
        })?;
        if let Err(e) = tx.commit() {
            if let Err(e) = fs::remove_dir(&dir) {
                tracing::error!(dir = %dir.display(), error = %e, "could not remove new album folder");
            }
            return Err(e.into());
        }
        tracing::info!(id, path = %path, dir = %dir.display(), "album created");
        Ok(AlbumNode {
            id: id as u64,
            path,
            root: root.label.clone(),
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(node)))
}

/// Validate (and trim) a new album name; see [`create_album`].
fn checked_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    let bad = |why: &str| {
        Err(AppError::Unprocessable(format!(
            "invalid album name: {why}"
        )))
    };
    if name.is_empty() {
        return bad("empty");
    }
    if name.contains('/') {
        return bad("it can't contain '/'");
    }
    if name.starts_with('.') {
        return bad("it can't start with '.'");
    }
    if name.chars().any(char::is_control) {
        return bad("it can't contain control characters");
    }
    if name.len() > 255 {
        return bad("too long");
    }
    Ok(name.to_string())
}

/// `DELETE /albums/:id` — remove an album, but only an **empty** one: no
/// `Images` rows of any status (Digikam's `delete_album` trigger would delete
/// them along with the row), no sub-albums, and an empty folder on disk. It's
/// the undo of [`create_album`]; there's no UI for deleting albums otherwise.
/// Requires `--allow-writes` (else 403). A 404 for an unknown id, a 422 for a
/// collection's root album, a 409 when the album isn't empty (in the DB or on
/// disk) or its folder is missing. All or nothing. Logged.
pub async fn delete_album(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    require_writes(&state)?;
    run_blocking(&state, move |conn, state| {
        let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let (root_id, rel): (i64, String) = conn
            .query_row(
                "SELECT albumRoot, relativePath FROM Albums WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("album {id} not found")))?;
        if rel == "/" {
            return Err(AppError::Unprocessable(
                "a collection's root album can't be deleted".into(),
            ));
        }
        let root = state
            .roots
            .get(&root_id)
            .ok_or_else(|| AppError::Conflict(format!("album root {root_id} unknown")))?;
        let path = album_display_path(root, &rel);
        let has_items: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM Images WHERE album = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if has_items {
            return Err(AppError::Conflict(format!("album {path} isn't empty")));
        }
        let has_subalbums: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM Albums WHERE albumRoot = ?1 \
               AND relativePath LIKE ?2 ESCAPE '\\')",
            rusqlite::params![root_id, format!("{}/%", escape_like(&rel))],
            |r| r.get(0),
        )?;
        if has_subalbums {
            return Err(AppError::Conflict(format!("album {path} has sub-albums")));
        }
        conn.execute("DELETE FROM Albums WHERE id = ?1", [id])?;
        // As in create_album: the folder between the last statement and the
        // commit. remove_dir only removes an empty folder.
        let dir = root.base.join(rel.trim_start_matches('/'));
        fs::remove_dir(&dir).map_err(|e| match e.kind() {
            ErrorKind::NotFound => {
                AppError::Conflict(format!("the album's folder is missing: {}", dir.display()))
            }
            ErrorKind::DirectoryNotEmpty => AppError::Conflict(format!(
                "the album's folder isn't empty: {}",
                dir.display()
            )),
            _ => AppError::Internal(anyhow::anyhow!("removing {}: {e}", dir.display())),
        })?;
        if let Err(e) = tx.commit() {
            if let Err(e) = fs::create_dir(&dir) {
                tracing::error!(dir = %dir.display(), error = %e, "could not recreate album folder");
            }
            return Err(e.into());
        }
        tracing::info!(id, path = %path, dir = %dir.display(), "album deleted");
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
