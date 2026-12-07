# digikam-web

A web frontend for browsing (and, opt-in, lightly editing) the photos in a [Digikam](https://www.digikam.org/) collection: a Rust server reads Digikam's SQLite database and serves an HTTP/JSON API plus a single-page web app. **Read-only by default**: the Digikam DB is only written when the server is started with `--allow-writes`, which enables rating changes, tag editing, moving photos between albums (a move also renames the file on disk), moving photos to the trash, and creating sub-albums (uploads are planned). Goals: fast browsing of a large collection from any device (desktop, phone, TV), safe to run alongside a running Digikam, and no setup beyond pointing it at the database.

## Build & run

Everything goes through Nix (flakes). nixpkgs is pinned to **26.05**, and its Rust toolchain is used. The build uses [increments-rust](https://github.com/DeterminateSystems/increments.nix/tree/main/increments-rust) (one derivation per crate, with the crate graph computed at evaluation time), so evaluating the package or checks needs [Determinate Nix](https://docs.determinate.systems/determinate-nix) with the `wasm-builtin` experimental feature; the dev shell doesn't. Only `x86_64-linux` is built.

```bash
nix run                              # build + run with defaults
nix develop --command cargo run      # iterate inside the dev shell
nix develop --command cargo test     # unit + API integration tests (seeded temp SQLite)
nix build                            # produce ./result/bin/digikam-web
nix flake check                      # build + Rust tests + Playwright e2e
```

Config (CLI flags or env vars):
- `--database` / `DIGIKAM_DB` — path to `digikam4.db` (default `~/.local/share/digikam/db/digikam4.db`).
- `--listen` / `LISTEN_ADDR` — bind address (default `127.0.0.1:8080`). Plain HTTP; terminate TLS in a reverse proxy in front of it.
- `--thumbnail-database` / `THUMBNAIL_DB` — path to `thumbnails-digikam.db` (default: next to `--database`). Optional; without it the client falls back to full-size images.
- `--web-database` / `WEB_DB` — our own writable DB for bookmarks (`web.sql`, default: next to `--database`; created if missing).
- `--allow-writes` / `ALLOW_WRITES` — opt in to writing the Digikam DB. Off by default (the write endpoint then returns `403`).
- `--trace-sql` / `TRACE_SQL` — log every executed SQL statement.

A NixOS module is exposed as `nixosModules.default` ([nix/nixos-module.nix](nix/nixos-module.nix)).

### Tests

- **API tests** (`cargo test`): in-crate integration tests that seed a synthetic Digikam DB and drive the real router. Run in the sandbox as the flake's `tests` check.
- **e2e tests** ([tests/e2e/](tests/e2e/)): Playwright + headless Chromium against the real server, serving the same synthetic fixture ([src/fixture.rs](src/fixture.rs), via the hidden `--seed-fixture` flag) with writes enabled. Runs as the flake's `e2e` check; locally: `nix develop --command sh -c 'cargo build && DIGIKAM_WEB_BIN=$PWD/target/debug/digikam-web playwright test -c tests/e2e'`. The specs also save per-stage screenshots for visual inspection: `nix build .#checks.x86_64-linux.e2e` leaves them in `./result/`; local runs write them to `tests/e2e/test-results/screenshots/`.

> Nix flakes only see git-tracked files. After adding/renaming a file, `git add` it before `nix build`/`nix develop`, or Nix won't find it.

## Coding standards

- **Always run `cargo fmt` and `cargo clippy` before committing** (e.g. `nix develop --command cargo fmt` and `nix develop --command cargo clippy --all-targets`). Keep both clean (no clippy warnings); `nix flake check` doesn't run clippy, so this is the only gate.
- **Markdown**: don't hard-wrap paragraphs — keep each paragraph (and each list item, blockquote, or table cell) on a single line, letting the editor soft-wrap. Reserve line breaks for actual block boundaries (new paragraphs, list items, etc.).
- **Where documentation goes**: this file describes the high-level design, goals, and the intended user interface (what the user sees and can do). Code-level details — how something is implemented, function and CSS class names, edge-case mechanics — belong in comments next to the code, not here, so there's one copy to keep current.

## Architecture & design choices

- **Stack**: `axum` + `tokio`; `rusqlite` (SQLite compiled in) behind an `r2d2` pool, with DB calls on the blocking thread pool. The page is a static shell rendered with [`maud`](https://maud.lang.rs/); all CSS/JS and the other static assets are embedded in the binary.
- **Safe alongside a running Digikam**: the Digikam DB is opened read-only (and `query_only`) unless `--allow-writes` is given, never with `immutable=1` (Digikam may be changing it), and with a busy timeout so our reads and writes wait politely for Digikam's.
- **Writes** (opt-in) change Digikam's **database only** — not the files' XMP/EXIF, like Digikam with "write metadata to files" off — except that moving a photo also moves its file (and its XMP sidecar, if any). A request's changes are applied all-or-nothing. A move is refused rather than papered over when the database and disk disagree (missing directory or source file, name collision), and only works within one filesystem for now. Trashing works like Digikam's own: the file moves into its collection's trash (`.dtrash` in the collection root, in Digikam's format, its XMP sidecars staying put as with Digikam) and the photo is marked trashed in the database, so it shows up in Digikam's Trash view, where it can be restored or the trash emptied. Creating an album likewise makes both its folder and its Digikam album row. Every actual change is logged. A running Digikam won't notice our changes until it reloads.
- **Our own data** (bookmarks) lives in a separate `web.sql`, never in a Digikam DB.
- **Visibility**: only visible images are served; Digikam's trashed and obsolete ones never appear. Digikam's internal tags (color/pick labels, version history) are hidden everywhere.
- **Thumbnails**: Digikam's stored thumbnails are PGF, which browsers can't decode, so the server sends them untouched and the client decodes them in a WebAssembly worker pool ([webpgf](https://github.com/haplo/webpgf), built by [nix/webpgf.nix](nix/webpgf.nix)), rotating per the EXIF orientation. They're keyed by content hash + size, not path, because the thumbnail DB's paths go stale. Images without a stored thumbnail fall back to the original. First-paint latency was tuned against Firefox's request pacing — see [docs/thumbnail-loading-performance.md](docs/thumbnail-loading-performance.md).
- **Caching**: thumbnails and the decoder assets are content-addressed and cached as immutable; originals revalidate by content hash; the page shell is cached for an hour. The PWA service worker deliberately doesn't intercept fetches, since a service-worker response would bypass these HTTP caching rules.
- **No CORS layer**: the frontend is same-origin. A permissive CORS layer used to add `Vary: origin`, which stopped the browser reusing its cached thumbnails; only add a scoped one if a separate-origin frontend ever needs the API.
- **One outbound network call**: the server-side Yandex reverse-image search (the server uploads the image, because the browser can't read Yandex's response).
- **Frontend architecture**: a client-side SPA. The server sends the same static shell for every page URL; the client reads the album and filters from the URL, fetches the JSON API, renders in place, and keeps the URL in sync (`pushState`) so bookmarks and Back/Forward work. Long-lived pieces (the thumbnail decoder pool, the lightbox) are created once and survive navigations.

### Relevant Digikam schema
- `AlbumRoots(id, label, identifier, specificPath)` — collection roots; the identifier encodes the root's base directory.
- `Albums(id, albumRoot, relativePath)` — directories; the root album has `relativePath = "/"`.
- `Images(id, album, name, status, category, fileSize, uniqueHash, modificationDate)` — `status = 1` is visible; `category = 2` is a video.
- `ImageInformation(imageid, rating, creationDate, width, height, format, …)` — rating `-1` = unrated.
- `Tags(id, pid, name)` (top level: `pid = 0`), `TagsTree(id, pid)` (the ancestor closure), `ImageTags(imageid, tagid)`, `ImageComments`, `ImagePositions`.

## API

All endpoints are under `/api`, except the root-level `/random`. Album paths are display paths: `/<root label>/<relative path>`, e.g. `/Photos/Lego`.

| Route | Purpose |
|-------|---------|
| `GET /api/photos?album=&recursive=&tags=&min_rating=&images=&video=&aspect=&sort=&limit=&offset=` | Filtered, paginated photo/video list: `{incomplete, limit, offset, items: [PhotoSummary]}` (`incomplete` = more beyond this page). See query semantics below. |
| `GET /api/photos/:id` | Full metadata (`PhotoDetail`): the summary fields plus the absolute server path, description (Digikam's comments), GPS position, and tags (as absolute tag paths like `/places/beach`). |
| `PATCH /api/photos/:id` | Partial update (needs `--allow-writes`, else `403`): `rating` (0–5, or `null` = unrated), `tags_add` / `tags_remove` (tag ids), `album` (move to that album id). Absent fields are left alone; all-or-nothing. `422` for invalid values / unknown or internal tags / unknown album, `409` when a move conflicts with the disk, `404` for an unknown photo. |
| `DELETE /api/photos/:id` | Move to the trash (needs `--allow-writes`, else `403`), Digikam-style. `404` for an unknown or already trashed photo, `409` when its file is missing on disk. |
| `POST /api/photos/:id/restore` | Take a trashed photo back out of the trash, to where it was (needs `--allow-writes`). `409` when it isn't trashed, its trash entry is gone (restored or emptied in Digikam), its album no longer exists, or the name is taken there again. |
| `GET /api/photos/:id/file` | The original file (range requests, `ETag` revalidation, original filename for saving). |
| `GET /api/photos/:id/thumbnail` | Digikam's stored thumbnail (raw PGF) with its EXIF orientation; `404` if none. |
| `GET /api/photos/:id/reverse-search?engine=yandex` | Uploads the image to Yandex and redirects to the results. Images only (`422` for a video). |
| `GET /api/albums` | All albums, flat (`{id, path, root}`). |
| `POST /api/albums` | Create a sub-album (needs `--allow-writes`): `{parent, name}`, the parent as a display path; `201` with the new album. `422` for an invalid name (empty, `/`, a leading `.`, …) or an unknown parent (collections can't be created), `409` when the name is taken (in the database or on disk) or the parent's folder is missing. |
| `DELETE /api/albums/:id` | Remove an **empty** album (no items, no sub-albums, an empty folder) — the undo of a creation; needs `--allow-writes`. `409` when it isn't empty or its folder is missing, `422` for a collection root. |
| `GET /api/subalbums?album=&…filters…&sort=` | Direct sub-albums of an album (or the album roots, for an empty `album`), each with a recursive item count and a cover. The filters constrain counts, covers, and which sub-albums appear. Ordered newest-first, or A–Z under `sort=name`; the cover is the first item under the same sort. |
| `GET /api/tags` | The tag tree. |
| `GET` / `POST /api/bookmarks`, `DELETE /api/bookmarks/:name` | Saved views: a name + album + filters. `POST` refuses a duplicate name (`409`) unless `overwrite` is set. |
| `GET /api/health` | Liveness. |
| `GET /random?…same params as /api/photos…` | Redirects to a random matching item's original (never cached) — for photo frames and screensavers that just fetch a URL. Pass `video=false` for images only. |

### Query semantics
- **`album=/Root/rel`** — that album only, by default. An empty `album` (the virtual root above all collections) has no items of its own.
- **`recursive=true`** — also include all sub-albums (with an empty `album`: the whole collection).
- **`tags=a,b`** — every token must match (AND). A token matches a tag **and its subtags**, never a substring (`foo` ≠ `foobar`). A token starting with `/` is an absolute tag path, case-sensitive. Any other token is a name, case-insensitive, matching a tag of that name at any level **or** an album of that name (and its sub-albums) — so `vacation` finds both the `/places/vacation` tag and a `…/Vacation/…` folder.
- **`min_rating=N`** (0–5) — unrated counts as 0.
- **`images=false` / `video=false`** — exclude that media type.
- **`aspect=portrait|landscape`** — `height ≥ width` / `width ≥ height` (squares match both).
- **`sort=modified|created|name`** — newest first by file modification date (the default — Digikam's creation date is usually the import time, rarely what "newest" should mean), newest first by creation date, or A–Z by file name with natural number ordering (`9_foo` before `10_bar`).
- **Paging** — `limit` (default 25000, max 100000) and `offset`.

## User interface

The app lives at `/photos/<album path>` (`/` and `/photos` are the root); filters and the slideshow settings are query parameters, so any view can be bookmarked or shared. It's an installable PWA (installing needs HTTPS or `localhost` — e.g. behind a TLS reverse proxy or `tailscale serve`).

### The album page
- **Navbar** (sticky, deliberately minimal for phones): a `☰` bookmarks menu on the left, the breadcrumb (`⌂ › Photos › Lego › …`, each segment a link), and on the right two folder buttons (New sub-album, shown inside a collection, and Go to album) and a funnel filters menu. **Alt+↑** goes to the parent album.
- **Bookmarks menu**: saved views (album + filters) by name; `+` saves the current view (confirming before overwriting), `✕` deletes one.
- **Filters menu**: recursive on/off, minimum stars, media type (all / images / videos), aspect ratio (all / portrait / landscape), sort (modified / created / name), and a free-text tag filter, plus a clear-all. The funnel turns gold while any filter is active. The menus stay open while you click through them, so several filters can be adjusted in a row.
- **Sub-albums**: tiles with a cover, the name, and the item count, collapsed to the first two rows (with a "Show all" toggle) when there are photos below to get to. Only albums with something in them (matching the filters) are listed.
- **New sub-album** (the navbar's folder-with-plus button, inside a collection): asks for a name, creates a sub-album of the current album (its folder too), and opens it — the sub-album grid wouldn't list it while it's empty. It also lands among Move's / Go to album's recently used albums, ready to move photos into.
- **Photo grid**: grouped by day (by the sort's date) — or a flat A–Z grid when sorting by name. Thumbnails load lazily, ahead of scrolling. Videos show a ▶ badge, and rated items their stars at the bottom. Middle-click opens the original in a new tab.
- **Keyboard**: the arrow keys move a selection across the sub-albums and the photos (Home/End, PageUp/PageDown too); Enter opens it, and Delete moves it to the trash (a photo or video, after a confirmation). The selection is kept in the URL fragment, so it survives reloads and Back/Forward, and closing the lightbox selects the item last viewed.
- **Go to album** (`g` or the navbar's folder button; `g` also in the lightbox): jump straight to an album, keeping the active filters. The modal is the Move modal's album picker — the album tree with the current album highlighted, the recently used albums (shared with Move: albums jumped to and moved to both land there) below it, and a filter box at the bottom; click a row, or type part of a name and press Enter for the first match.

### Selection mode
For tagging or moving several items at once.
- **Entering**: a long press (touch or mouse) on a grid item enters selection mode and checks that item; `x` toggles the mode from the keyboard. Each grid item then shows a checkbox in its corner; a long press or a click on the checkbox toggles it, Shift-click checks/unchecks the whole range from the previously toggled item, and Space toggles the keyboard-selected item (Shift+Space: a range). Clicking an item itself still opens the lightbox; closing it returns to the grid, still in selection mode. Sub-albums aren't selectable.
- **Navbar**: the breadcrumb gives way to the selection bar: ✕ (leave), "N selected", All (Ctrl+A), None, 🏷 Tag (`t`), 📂 Move (`v`) and 🗑 Delete (Delete: moves the checked items to the trash, after a confirmation; the mode stays on).
- **Tag / Move** open the same modals as in the lightbox, for all checked items. In the Tag modal a tag only some of the items have shows as a third, "some" state (with a k/N count); clicking it cycles some → on → off → some, and Apply changes, per item, only what's needed. In the Move modal the items' album is highlighted if they all share one. A bulk change is one undo step; if it fails for some items, the message says how many, and undo covers the rest.
- **Leaving**: Esc or ✕ leaves the mode but remembers the checks, so re-entering shows them again. Navigating to another album or changing a filter clears them.

### Lightbox
Clicking a photo or video opens it full-screen (browser fullscreen where supported), scaled to fit.
- **Navigation**: ←/→, the ‹ › buttons, the mouse wheel, and swipes; Home/End; `r` (or swipe up) for a random item — random navigation shows every item once before repeating. Close with Esc, the ×, a click on the background, or the device's Back button. `f` toggles browser fullscreen without closing.
- **Videos** play automatically, with the browser's own controls; Space plays/pauses, `m` mutes.
- **Zoom** (images, up to 4×): pinch, Ctrl+wheel, `+`/`-`, or double-click/double-tap; drag to pan.
- **Controls** stay out of the way: hidden until the mouse moves or the screen is tapped, then hidden again after a couple of seconds (not shown by keyboard navigation or swipes).
- **Action row** (top left): ⓘ info, ▶ slideshow, 🏷 Tag, 📂 Move, 🗑 Delete, and 🔍 Yandex reverse-image search (images only, with a confirmation since it uploads the image).
- **Info panel** (ⓘ or `i`): file name (with a copy-the-server-path button), album, rating, format, size, resolution, dates, description, location (a map link), and tags. The album and tags are links to that album / tag. The rating stars are editable; **Ctrl+0..5** sets the rating from the keyboard.
- **Tags** (`t`): a checklist of the tag tree, with the recently used tags below it and a filter box at the bottom. Changes are staged and applied together with Enter / Apply; Esc or clicking outside discards them. Opened by a tap (on a phone), this and the other album/tag modals don't focus their filter box, so the on-screen keyboard only comes up when you tap the box; typing on a keyboard always goes to the filter.
- **Move** (`v`): pick a target album from the album tree (recently used below it — the same list as Go to album's — and a filter box at the bottom); the move happens immediately and also moves the file on disk.
- **Delete** (Delete key or 🗑): moves the item to the trash, after a confirmation, and shows the next one. Like Digikam, nothing is deleted outright: Digikam's Trash view can restore it later, or empty the trash.
- **Slideshow**: `s` starts/stops it; ▶ opens its settings (seconds per image, shuffle on/off, a "copy slideshow link" button). Images advance after the interval with a crossfade; videos play to the end. The screen is kept awake while it runs. During a shuffled slideshow, next/previous move through the shuffle order.
- **Photo frame URLs**: `autoplay=true` starts a slideshow when the page loads; `interval=<seconds>` and `shuffle=false` set its options. Browsers don't allow fullscreen without a user action, so the first key press or tap enters fullscreen (unless the browser is set up as a kiosk). Browsers may also block a slideshow's videos from playing on their own (they're then skipped), so `video=false` makes for a more reliable photo frame.
- **TV remotes**: a remote's Stop button stops the slideshow and Rewind / Fast-forward step through items (tested on LG webOS). Play/Pause aren't available to web pages there.

### Undo
`u` undoes the last change (rating, tags, move, trash, or creating an album — the latter only while the album is still empty; a selection mode change to several items counts as one), anywhere in the app, as many steps back as you like within the session. Changes and undos are confirmed with a short message at the bottom of the screen (or, for a rating changed in the open info panel, by its stars). The undo history isn't saved across reloads.

## Deliberately out of scope (for now)
- Auth, and search by date or location.
- Writes beyond ratings, tags, moves, trashing and creating albums (e.g. renaming or deleting albums). Planned: uploads and moves across filesystems.
- A Trash view: restoring (beyond undo) and emptying the trash are done in Digikam. New operations should be undoable like the existing ones.

## Source layout

- `src/main.rs` — router + startup; `config.rs` — CLI config; `error.rs` — errors → JSON responses
- `src/db.rs` — DB pools, album roots, path resolution; `query.rs` — the photo / sub-album queries and filter types; `models.rs` — the API's JSON types; `http.rs` — HTTP caching helpers; `dtrash.rs` — Digikam's trash format
- `src/handlers/` — the API handlers, by area: `browse.rs` (listings), `detail.rs`, `write.rs` (PATCH), `trash.rs` (trash / restore), `albums.rs` (create / delete albums), `media.rs` (file / thumbnail / reverse search), `bookmarks.rs`; shared plumbing in `mod.rs`
- `src/web.rs` — the page shell and static assets; `src/web/*.js` — the SPA, concatenated into one script in the order listed in `web.rs`: `state.js` (state + URL model), `undo.js`, `confirm.js` (the in-page confirmation / prompt dialog), `navbar.js`, `thumbnails.js`, `grid.js`, `meta.js` (the photo-detail cache), `picker.js` (the Tag / Move / Go to album modal, shared by the lightbox, selection mode and the grid), `trash.js`, `albums.js` (new sub-album), `lightbox.js` (core) + `lightbox-{info,slideshow,gestures}.js`, `gridnav.js`, `selection.js` (selection mode), `main.js` (bootstrap, last)
- `src/assets/` — stylesheet, icons, fixture images; `src/manifest.webmanifest`, `src/sw.js` — PWA
- `src/fixture.rs` — the synthetic test fixture (API tests + e2e); `src/tests/` — the API integration tests
- `tests/e2e/` — the Playwright suite
