//! Digikam's trash ("DTrash") on-disk format, so items we trash show up in
//! Digikam's own Trash view (which can restore them or empty the trash), and
//! items we restore are found the way Digikam would. Mirrors
//! `core/libs/dtrash/dtrash.cpp`:
//!
//! - Each album root has its own trash: `<root>/.dtrash/files/` holds the
//!   trashed files, `<root>/.dtrash/info/` one `<stem>.dtrashinfo` per file.
//! - The stem is `<base>-<8 random hex digits>[N]`, `base` being the file name up
//!   to its *first* dot; the trashed file is `<stem>` + the rest of the name
//!   from that dot on (`a.b.jpg` → `a-1a2b3c4d.b.jpg`). `N` (1, 2, …) is only
//!   appended when the info file name is taken.
//! - The info file is JSON: `path` (the absolute original path),
//!   `deletiontimestamp` (ISO 8601) and `imageid` (the `Images.id`, as a string —
//!   Digikam's "empty trash" uses it to retire the DB row).
//!
//! Digikam doesn't trash XMP sidecars (its Trash view lists every file in
//! `files/`, so a sidecar there would show up as an item of its own); neither
//! do we.
//!
//! No HTTP here — see `handlers::trash` for the endpoints.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::db::AlbumRoot;

const TRASH_DIR: &str = ".dtrash";
const FILES_DIR: &str = "files";
const INFO_DIR: &str = "info";
const INFO_EXT: &str = "dtrashinfo";

/// A trash entry we just created: where the image goes, and its info file.
#[derive(Debug)]
pub struct NewEntry {
    pub info_path: PathBuf,
    pub trash_path: PathBuf,
}

/// A trash entry found for an image id (see [`find_entry`]).
#[derive(Debug)]
pub struct FoundEntry {
    /// The album root whose `.dtrash` holds it.
    pub root_id: i64,
    pub info_path: PathBuf,
    /// The trashed file, in `.dtrash/files/`.
    pub trash_path: PathBuf,
    /// The original absolute path (the info file's `path`).
    pub original: PathBuf,
}

/// Split a file name at its first dot into Digikam's `baseName` and the rest
/// (dot included): `a.b.jpg` → (`a`, `.b.jpg`), `noext` → (`noext`, ``). A
/// leading dot leaves an empty base (`.hidden` → (``, `.hidden`)), like Qt's
/// `QFileInfo::baseName`.
fn split_name(name: &str) -> (&str, &str) {
    match name.find('.') {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    }
}

/// Eight random hex digits (Digikam uses the start of a random UUID). The
/// std `RandomState` is randomly keyed, which is plenty for a name that only
/// needs to be unlikely to collide (a collision just bumps the counter).
fn random_hex8(id: i64) -> String {
    let h = RandomState::new().hash_one((id, SystemTime::now()));
    format!("{:08x}", h as u32)
}

/// The current time as ISO 8601 UTC (`2026-12-07T14:03:05Z`), which Qt's
/// `Qt::ISODate` parsing (what Digikam reads the timestamp with) accepts.
fn iso_utc_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    iso_utc(secs)
}

fn iso_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Days since the epoch → civil date (Howard Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// Create the trash entry for image `id` (file `name`, at `original`) in the
/// album root `root`: make `.dtrash/{files,info}` if needed and write the info
/// file. Doesn't move the image — the caller does that to [`NewEntry::trash_path`]
/// (and removes the info file again if it can't).
pub fn create_entry(
    root: &AlbumRoot,
    name: &str,
    original: &Path,
    id: i64,
) -> io::Result<NewEntry> {
    create_entry_with(root, name, original, id, &random_hex8(id))
}

/// [`create_entry`] with the random part given (for tests).
fn create_entry_with(
    root: &AlbumRoot,
    name: &str,
    original: &Path,
    id: i64,
    hex: &str,
) -> io::Result<NewEntry> {
    let trash = root.base.join(TRASH_DIR);
    let files = trash.join(FILES_DIR);
    let info = trash.join(INFO_DIR);
    fs::create_dir_all(&files)?;
    fs::create_dir_all(&info)?;

    let body = serde_json::to_vec_pretty(&json!({
        "path": original.to_string_lossy(),
        "deletiontimestamp": iso_utc_now(),
        "imageid": id.to_string(),
    }))
    .expect("JSON serialization can't fail");

    let (base, rest) = split_name(name);
    for n in 0u32.. {
        let stem = if n == 0 {
            format!("{base}-{hex}")
        } else {
            format!("{base}-{hex}{n}")
        };
        let info_path = info.join(format!("{stem}.{INFO_EXT}"));
        // create_new: Digikam's "info file name taken → bump the counter",
        // without the check-then-create race.
        let mut f = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&info_path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = f.write_all(&body).and_then(|()| f.sync_all()) {
            let _ = fs::remove_file(&info_path);
            return Err(e);
        }
        return Ok(NewEntry {
            info_path,
            trash_path: files.join(format!("{stem}{rest}")),
        });
    }
    unreachable!("the counter is unbounded")
}

/// Find image `id`'s entry in the trash of any of `roots`, by the info files'
/// `imageid` (a string as Digikam writes it, or a number). The trashed file is
/// the info file's stem plus the rest of the original name from its first dot
/// (see the module docs). Several entries (trashed, restored elsewhere,
/// trashed again) → the newest by `deletiontimestamp` (ISO, so comparable as
/// text). Unreadable directories and malformed info files are skipped.
pub fn find_entry(roots: &HashMap<i64, AlbumRoot>, id: i64) -> Option<FoundEntry> {
    let want = id.to_string();
    let mut best: Option<(String, FoundEntry)> = None;
    for (&root_id, root) in roots {
        let trash = root.base.join(TRASH_DIR);
        let Ok(dir) = fs::read_dir(trash.join(INFO_DIR)) else {
            continue;
        };
        for entry in dir.filter_map(Result::ok) {
            let info_path = entry.path();
            if info_path.extension().and_then(|e| e.to_str()) != Some(INFO_EXT) {
                continue;
            }
            let Some(info) = fs::read(&info_path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            else {
                continue;
            };
            let matches = match &info["imageid"] {
                Value::String(s) => s.trim() == want,
                Value::Number(n) => n.as_i64() == Some(id),
                _ => false,
            };
            let Some(original) = info["path"].as_str().filter(|_| matches) else {
                continue;
            };
            let original = PathBuf::from(original);
            let (Some(stem), Some(name)) = (
                info_path.file_stem().and_then(|s| s.to_str()),
                original.file_name().and_then(|s| s.to_str()),
            ) else {
                continue;
            };
            let (_, rest) = split_name(name);
            let ts = info["deletiontimestamp"].as_str().unwrap_or("").to_string();
            let found = FoundEntry {
                root_id,
                trash_path: trash.join(FILES_DIR).join(format!("{stem}{rest}")),
                info_path,
                original,
            };
            if best.as_ref().is_none_or(|(t, _)| ts > *t) {
                best = Some((ts, found));
            }
        }
    }
    best.map(|(_, f)| f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(base: &Path) -> AlbumRoot {
        AlbumRoot {
            label: "R".into(),
            base: base.to_path_buf(),
        }
    }

    #[test]
    fn splits_names_like_qt_basename() {
        assert_eq!(split_name("img.jpg"), ("img", ".jpg"));
        assert_eq!(split_name("a.b.jpg"), ("a", ".b.jpg"));
        assert_eq!(split_name("noext"), ("noext", ""));
        assert_eq!(split_name(".hidden"), ("", ".hidden"));
    }

    #[test]
    fn formats_iso_utc() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_796_653_385), "2026-12-07T14:23:05Z");
    }

    #[test]
    fn hex8_is_eight_hex_digits() {
        let h = random_hex8(1);
        assert_eq!(h.len(), 8);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn creates_and_finds_entries() {
        let dir = tempfile::tempdir().unwrap();
        let r = root(dir.path());
        let original = dir.path().join("Album/a.b.jpg");
        let e = create_entry(&r, "a.b.jpg", &original, 42).unwrap();

        let info_name = e.info_path.file_name().unwrap().to_str().unwrap();
        assert!(info_name.starts_with("a-") && info_name.ends_with(".dtrashinfo"));
        let stem = info_name.trim_end_matches(".dtrashinfo");
        assert_eq!(
            e.trash_path,
            dir.path()
                .join(".dtrash/files")
                .join(format!("{stem}.b.jpg"))
        );
        let info: Value = serde_json::from_slice(&fs::read(&e.info_path).unwrap()).unwrap();
        assert_eq!(info["imageid"], "42");
        assert_eq!(info["path"], original.to_str().unwrap());
        assert!(info["deletiontimestamp"].as_str().unwrap().ends_with('Z'));

        let roots = HashMap::from([(7, r)]);
        let found = find_entry(&roots, 42).unwrap();
        assert_eq!(found.root_id, 7);
        assert_eq!(found.info_path, e.info_path);
        assert_eq!(found.trash_path, e.trash_path);
        assert_eq!(found.original, original);
        assert!(find_entry(&roots, 43).is_none());
    }

    #[test]
    fn finds_numeric_ids_and_the_newest_entry() {
        let dir = tempfile::tempdir().unwrap();
        let info = dir.path().join(".dtrash/info");
        fs::create_dir_all(&info).unwrap();
        let write = |stem: &str, ts: &str| {
            fs::write(
                info.join(format!("{stem}.dtrashinfo")),
                json!({"path": "/x/p.jpg", "deletiontimestamp": ts, "imageid": 5}).to_string(),
            )
            .unwrap();
        };
        write("p-00000001", "2026-01-01T00:00:00");
        write("p-00000002", "2026-06-01T00:00:00");
        fs::write(info.join("junk.dtrashinfo"), b"not json").unwrap();
        let roots = HashMap::from([(1, root(dir.path()))]);
        let found = find_entry(&roots, 5).unwrap();
        assert_eq!(
            found.trash_path,
            dir.path().join(".dtrash/files/p-00000002.jpg")
        );
    }

    #[test]
    fn bumps_the_counter_on_a_taken_name() {
        let dir = tempfile::tempdir().unwrap();
        let r = root(dir.path());
        let o = Path::new("/o/x.jpg");
        let files = dir.path().join(".dtrash/files");
        let a = create_entry_with(&r, "x.jpg", o, 1, "0000000a").unwrap();
        let b = create_entry_with(&r, "x.jpg", o, 1, "0000000a").unwrap();
        let c = create_entry_with(&r, "x.jpg", o, 1, "0000000a").unwrap();
        assert_eq!(a.trash_path, files.join("x-0000000a.jpg"));
        assert_eq!(b.trash_path, files.join("x-0000000a1.jpg"));
        assert_eq!(c.trash_path, files.join("x-0000000a2.jpg"));
        assert!(c.info_path.ends_with(".dtrash/info/x-0000000a2.dtrashinfo"));
    }
}
