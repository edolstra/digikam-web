//! `DELETE /photos/:id` (move to Digikam's trash) and `POST /photos/:id/restore`
//! (take it back out — the client's undo). The trash format is Digikam's own
//! (see [`crate::dtrash`]), so trashed items also show in Digikam's Trash view.

use std::fs;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use rusqlite::{OptionalExtension, TransactionBehavior};

use super::write::{move_error, move_no_clobber, undo_moves};
use super::{load_image, photo_not_found, require_writes, run_blocking};
use crate::db::{album_display_path, image_abs_path, split_abs_path, AppState};
use crate::dtrash;
use crate::error::{AppError, AppResult};

/// Digikam's `Images.status` values (`DatabaseItem::Status`).
const STATUS_VISIBLE: i64 = 1;
const STATUS_TRASHED: i64 = 3;

/// `DELETE /photos/:id` — move a visible photo to its album root's trash, as
/// Digikam does: the file goes to `.dtrash/files/` with an info file next to
/// it in `.dtrash/info/`, and the row becomes Trashed with no album (what
/// Digikam's scanner does once the file is gone). Its XMP sidecars stay put,
/// like Digikam's. Requires `--allow-writes` (else 403); an unknown or already
/// trashed id is a 404, a file missing on disk a 409. All or nothing: a failure
/// leaves the DB, the file and the trash as they were. Logged.
pub async fn trash_photo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    require_writes(&state)?;
    run_blocking(&state, move |conn, state| {
        // IMMEDIATE, as in patch_photo: take the write lock up front.
        let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let img = load_image(conn, id)?;
        let root = state.roots.get(&img.album_root).ok_or_else(|| {
            AppError::Conflict(format!("album root {} unknown", img.album_root))
        })?;
        let original = image_abs_path(root, &img.relative_path, &img.name);

        // Like Digikam: the info file first, then the move. The move sits
        // between the last DB statement and the commit (see patch_photo), and
        // every failure removes the info file again.
        let entry = dtrash::create_entry(root, &img.name, &original, id).map_err(|e| {
            AppError::Internal(anyhow::anyhow!(
                "creating the trash entry in {}: {e}",
                root.base.display()
            ))
        })?;
        let drop_info = || {
            if let Err(e) = fs::remove_file(&entry.info_path) {
                tracing::error!(file = %entry.info_path.display(), error = %e,
                    "could not remove trash info file");
            }
        };
        let moved = (|| {
            conn.execute(
                "UPDATE Images SET status = ?1, album = NULL WHERE id = ?2",
                [STATUS_TRASHED, id],
            )?;
            move_no_clobber(&original, &entry.trash_path)
                .map_err(|e| move_error(e, &original, &entry.trash_path))
        })();
        if let Err(e) = moved {
            drop_info();
            return Err(e);
        }
        if let Err(e) = tx.commit() {
            undo_moves(&[(original, entry.trash_path.clone())]);
            drop_info();
            return Err(e.into());
        }
        tracing::info!(id, from = %original.display(), to = %entry.trash_path.display(), "photo trashed");
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /photos/:id/restore` — take a trashed photo back out of the trash:
/// find its entry (by image id, in any album root's trash), move the file back
/// to its original path, make the row visible in that album again, and remove
/// the info file. Requires `--allow-writes` (else 403). An unknown id is a
/// 404; a 409 when the photo isn't trashed, its trash entry is gone (restored
/// or emptied in Digikam), the original album no longer exists, or something
/// else now has its name there. All or nothing, like trashing. Logged.
pub async fn restore_photo(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    require_writes(&state)?;
    run_blocking(&state, move |conn, state| {
        // Scan the trash before taking the write lock (it reads directories).
        let entry = dtrash::find_entry(&state.roots, id);

        let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        let (status, name): (Option<i64>, String) = conn
            .query_row(
                "SELECT status, name FROM Images WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| photo_not_found(id))?;
        if status != Some(STATUS_TRASHED) {
            return Err(AppError::Conflict(format!("photo {id} is not in the trash")));
        }
        let entry = entry.ok_or_else(|| {
            AppError::Conflict(format!(
                "photo {id} has no trash entry (restored or emptied in Digikam?)"
            ))
        })?;
        let root = &state.roots[&entry.root_id];
        let original = &entry.original;
        let (rel, file_name) = split_abs_path(root, original)
            .filter(|(_, n)| *n == name)
            .ok_or_else(|| {
                AppError::Conflict(format!(
                    "photo {id}'s trash entry doesn't match it: {}",
                    original.display()
                ))
            })?;
        let album: i64 = conn
            .query_row(
                "SELECT id FROM Albums WHERE albumRoot = ?1 AND relativePath = ?2",
                rusqlite::params![entry.root_id, rel],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Conflict(format!(
                    "the album {} no longer exists",
                    album_display_path(root, &rel)
                ))
            })?;
        let dir = original.parent().expect("image path has a parent");
        if !dir.is_dir() {
            return Err(AppError::Conflict(format!(
                "album directory missing: {}",
                dir.display()
            )));
        }
        conn.execute(
            "UPDATE Images SET status = ?1, album = ?2 WHERE id = ?3",
            [STATUS_VISIBLE, album, id],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _)
                if f.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                AppError::Conflict(format!(
                    "the album already has an item named \"{file_name}\""
                ))
            }
            e => e.into(),
        })?;
        move_no_clobber(&entry.trash_path, original)
            .map_err(|e| move_error(e, &entry.trash_path, original))?;
        if let Err(e) = tx.commit() {
            undo_moves(&[(entry.trash_path.clone(), original.clone())]);
            return Err(e.into());
        }
        // The photo is back; a leftover info file would only show up as a
        // broken entry in Digikam's Trash view.
        if let Err(e) = fs::remove_file(&entry.info_path) {
            tracing::error!(file = %entry.info_path.display(), error = %e,
                "could not remove trash info file");
        }
        tracing::info!(id, from = %entry.trash_path.display(), to = %original.display(), "photo restored");
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
