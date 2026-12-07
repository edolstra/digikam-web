// ===== Grid + sub-album tiles ================================================
// Every grid item is a `div.tile` (plus `.vtile` for a video) — a container, so
// it can hold the selection-mode checkbox (selection.js) over the image. The
// tile carries the item's id (`item-<id>`: keyboard-nav target + URL fragment),
// the media URL for the lightbox (`data-src`), and its PhotoSummary (`_photo`,
// for the lightbox info panel and the picker); the inner `img.thumb` is what
// the thumbnail pipeline paints. A trashed item's tile stays in the DOM, hidden
// (`.trashed`, see setTilesTrashed) — excluded here, so the lightbox, keyboard
// navigation and selection mode all skip it.
var TILE_SEL = '.grid > .tile:not(.trashed)';

// The current grid's PhotoSummaries by id — the same objects as the tiles'
// `_photo`s and the lightbox items' `photo`s — so a change applied by id (a
// move or rating, possibly replayed later by undo) can update the local copy
// in place. `gridTiles` holds the tiles by id (not getElementById: a sub-album
// tile's `item-<name>` id can clash with a photo's `item-<id>`).
var gridPhotos = {};
var gridTiles = {};
// Whether the current grid's listing was cut off (`incomplete`), for its count.
var gridIncomplete = false;

// The "N photo(s) or video(s)" line above the grid, counting the visible tiles.
function renderGridCount() {
  var el = document.querySelector('#photos > .count');
  if (el) {
    el.textContent = document.querySelectorAll(TILE_SEL).length +
      (gridIncomplete ? '+' : '') + ' photo(s) or video(s)';
  }
}

// Hide (`trashed` true) or unhide the tiles of the photos `ids` — those in the
// current grid; others (e.g. after navigating away) are ignored. A day group
// left with no visible tile is hidden along with its heading, and the count
// follows. A keyboard selection on a tile being hidden moves to the next
// visible item (or the previous one, at the end). The lightbox and selection
// mode are told separately (trash.js).
function setTilesTrashed(ids, trashed) {
  var ts = ids.map(function (id) { return gridTiles[id]; }).filter(Boolean);
  if (!ts.length) return;
  if (trashed && selected && ts.indexOf(selected) !== -1) {
    var all = navItems();
    var i = all.indexOf(selected);
    var keep = function (el) { return ts.indexOf(el) === -1; };
    var after = all.slice(i + 1).filter(keep), before = all.slice(0, i).filter(keep);
    setSelected(after[0] || before[before.length - 1] || null);
    if (selected) syncSelectionHash();
    else history.replaceState(history.state, '', location.pathname + location.search);
  }
  ts.forEach(function (t) { t.classList.toggle('trashed', trashed); });
  ts.forEach(function (t) {
    var grid = t.parentNode;
    var empty = !grid.querySelector(TILE_SEL);
    grid.classList.toggle('trashed-group', empty);
    var h2 = grid.previousElementSibling;
    if (h2 && h2.tagName === 'H2') h2.classList.toggle('trashed-group', empty);
  });
  renderGridCount();
}

// A tile's rating badge: one ★ per star, bottom center; empty when unrated
// (or rated 0).
function renderTileStars(tile) {
  var k = tile._photo.rating || 0;
  tile.querySelector('.stars').textContent = '★'.repeat(k);
}

// Photo `id`'s rating changed (k = 0..5, or null for unrated): update the local
// copy and its tile, if it's in the current grid.
function photoRated(id, k) {
  var p = gridPhotos[id];
  if (p) p.rating = k;
  if (gridTiles[id]) renderTileStars(gridTiles[id]);
}

function buildTile(p) {
  var full = '/api/photos/' + p.id + '/file';
  var tile = document.createElement('div');
  tile.className = p.is_video ? 'tile vtile' : 'tile';
  tile.id = 'item-' + p.id;
  tile.dataset.src = full;
  tile.title = p.name || '';
  tile._photo = p;
  gridPhotos[p.id] = p;
  gridTiles[p.id] = tile;
  var img = document.createElement('img');
  img.className = 'thumb';
  img.dataset.id = p.id;
  img.alt = '';
  img.draggable = false; // holding the mouse down (a long press) must not start a drag
  // Reserve the width from the aspect ratio (grid row height is 200px) so the
  // layout doesn't reflow as thumbnails decode in: on a photo's image (the
  // tile shrink-wraps it), on a video's ▶-badged box (its poster fills it).
  // A photo gets the original as its decode fallback; a video has no
  // `data-full` (no still to fall back to: a missing thumbnail leaves the ▶).
  var reserve = (p.width && p.height) ? Math.round(200 * p.width / p.height) + 'px' : '';
  if (p.is_video) {
    tile.style.width = reserve;
  } else {
    img.dataset.full = full;
    img.style.width = reserve;
  }
  tile.appendChild(img);
  var check = document.createElement('span');
  check.className = 'check'; // the selection-mode checkbox (shown only in that mode)
  tile.appendChild(check);
  var stars = document.createElement('span');
  stars.className = 'stars';
  tile.appendChild(stars);
  renderTileStars(tile);
  return tile;
}

// Fetch /api/photos for the current album + filters and build the day-grouped
// grid. `token` is the render() generation: if a newer navigation has started by
// the time this resolves, bail before touching the DOM.
function buildGrid(host, token) {
  return fetch('/api/photos?' + apiParams().toString())
    .then(function (r) { return r.json(); })
    .then(function (page) {
      if (token !== renderToken) return;
      host.textContent = '';
      gridPhotos = {};
      gridTiles = {};
      gridIncomplete = !!page.incomplete;
      if (!page.items.length) {
        // A real album with no direct photos gets a note; the virtual root just
        // shows its sub-albums, with no message.
        if (state.album.length) {
          var none = document.createElement('p');
          none.textContent = 'No photos or videos in this album.';
          host.appendChild(none);
        }
        return;
      }
      var count = document.createElement('p');
      count.className = 'count';
      count.textContent = page.items.length + (page.incomplete ? '+' : '') + ' photo(s) or video(s)';
      host.appendChild(count);
      if (state.sort === 'name') {
        // Name sort: a single flat A–Z grid, no day grouping.
        var flat = document.createElement('div');
        flat.className = 'grid';
        host.appendChild(flat);
        page.items.forEach(function (p) { flat.appendChild(buildTile(p)); });
        return;
      }
      // Group into contiguous runs by day (the API already orders newest-first).
      // The grouping date follows the sort: creation date for `created`, else the
      // modification date.
      var dateField = state.sort === 'created' ? 'creation_date' : 'modification_date';
      var curDay = null, grid = null;
      page.items.forEach(function (p) {
        var d = p[dateField];
        var day = (d && d.length >= 10) ? d.slice(0, 10) : 'Unknown date';
        if (day !== curDay) {
          curDay = day;
          var h2 = document.createElement('h2');
          h2.textContent = day;
          host.appendChild(h2);
          grid = document.createElement('div');
          grid.className = 'grid';
          host.appendChild(grid);
        }
        grid.appendChild(buildTile(p));
      });
    })
    .catch(function () {
      if (token !== renderToken) return;
      host.textContent = '';
      gridPhotos = {};
      gridTiles = {};
      var err = document.createElement('p');
      err.textContent = 'Failed to load photos or videos.';
      host.appendChild(err);
    });
}

// Fill `#subalbums` from /api/subalbums for the current album + filters (an empty
// album lists the roots). Each tile is the cover image (lazy thumbnail pipeline)
// with the bold name + count overlaid, linking to that sub-album. Inside a
// collection, a last + tile creates a new sub-album (albums.js) — so the grid
// shows even in an album without sub-albums. It's a button, not an `a.album`,
// so keyboard navigation (GRID_SEL) passes it by.
function buildSubalbums(host, token) {
  return fetch('/api/subalbums?' + apiParams().toString())
    .then(function (r) { return r.json(); })
    .then(function (subs) {
      if (token !== renderToken) return;
      host.textContent = '';
      var canCreate = state.album.length > 0;
      if (!subs.length && !canCreate) return;
      var wrap = document.createElement('div');
      wrap.className = 'albums';
      subs.forEach(function (s) {
        var a = document.createElement('a');
        a.className = 'album';
        a.id = 'item-' + encodeURIComponent(s.name); // keyboard-nav target + fragment
        a.href = albumHref(s.path);
        if (s.cover) {
          var img = document.createElement('img');
          img.className = 'thumb';
          img.dataset.id = s.cover.id;
          // A video cover has a stored thumbnail but no still to fall back to, so
          // (like grid video posters) we don't set data-full on it.
          if (!s.cover.is_video) img.dataset.full = '/api/photos/' + s.cover.id + '/file';
          img.alt = '';
          a.appendChild(img);
        }
        var cap = document.createElement('span');
        cap.className = 'caption';
        var title = document.createElement('span');
        title.className = 'title';
        title.textContent = s.name;
        var cnt = document.createElement('span');
        cnt.className = 'cnt';
        cnt.textContent = '(' + s.photo_count + ')';
        cap.appendChild(title);
        cap.appendChild(document.createTextNode(' '));
        cap.appendChild(cnt);
        a.appendChild(cap);
        wrap.appendChild(a);
      });
      if (canCreate) {
        var add = document.createElement('button');
        add.type = 'button';
        add.className = 'album-new';
        add.title = 'New sub-album';
        add.setAttribute('aria-label', 'New sub-album');
        var plus = document.createElement('span');
        plus.className = 'plus';
        plus.textContent = '+';
        var cap = document.createElement('span');
        cap.className = 'caption-new';
        cap.textContent = 'New album';
        add.append(plus, cap);
        add.addEventListener('click', createSubalbum);
        wrap.appendChild(add);
      }
      host.appendChild(wrap);
      initSubalbumCollapse(wrap, subs.length);
    })
    .catch(function () { if (token === renderToken) host.textContent = ''; });
}

// ===== Collapsible sub-album grid ============================================
// A long sub-album list pushes the album's photos a screen (or ten) down, so the
// tiles start collapsed to the first SUBALBUM_ROWS rows (`.albums.collapsed`, an
// inline max-height clip) with a "Show all N sub-albums" toggle underneath —
// unless the album has no photos of its own (render() then calls
// uncollapseSubalbums: there's nothing below to get to). Clipped tiles stay in
// the DOM: the thumbnail observer leaves their covers alone (IntersectionObserver
// honors the clip) and keyboard nav skips them (navItems). Each render starts
// collapsed again.
var SUBALBUM_ROWS = 2;
var subsResize = null;

// Set up the collapse on a freshly built (and attached) sub-album grid.
function initSubalbumCollapse(wrap, total) {
  var btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'albums-toggle';
  wrap.after(btn);
  var expanded = false, collapsible = true;
  // (Re)measure: the rows wrap with the width, so whether anything overflows —
  // and where the clip goes — is decided from the live layout.
  function layout() {
    var rows = [], right = 0;
    for (var c = wrap.firstElementChild; c; c = c.nextElementSibling) {
      if (!rows.length || c.offsetTop > rows[rows.length - 1] + 1) rows.push(c.offsetTop);
      if (rows.length === 1) right = c.offsetLeft + c.offsetWidth; // first row's right edge
    }
    var clips = collapsible && rows.length > SUBALBUM_ROWS;
    var clipped = clips && !expanded;
    btn.hidden = !clips;
    // Span the tiles (the first, fullest row), not the container: the packed
    // tiles leave a ragged gap at the right.
    btn.style.width = (right - wrap.firstElementChild.offsetLeft) + 'px';
    btn.textContent = expanded ? 'Show fewer ▴' : 'Show all ' + total + ' sub-albums ▾';
    wrap.classList.toggle('collapsed', clipped);
    wrap.style.maxHeight = clipped
      ? (rows[SUBALBUM_ROWS - 1] - rows[0] + wrap.firstElementChild.offsetHeight) + 'px'
      : '';
  }
  wrap.__setExpanded = function (on) { expanded = on; layout(); };
  wrap.__uncollapse = function () { collapsible = false; layout(); };
  btn.addEventListener('click', function () {
    wrap.__setExpanded(!expanded);
    if (expanded) return;
    // Collapsing: drop a selection that's now clipped away, and keep the toggle
    // in view (it jumped up by the height of the hidden rows).
    if (selected && isClippedTile(selected)) {
      setSelected(null);
      history.replaceState(history.state, '', location.pathname + location.search);
    }
    scrollTileIntoView(btn, 8);
  });
  if (subsResize) subsResize.disconnect();
  subsResize = new ResizeObserver(layout);
  subsResize.observe(wrap);
  layout();
}

function uncollapseSubalbums() {
  var wrap = document.querySelector('#subalbums .albums');
  if (wrap && wrap.__uncollapse) wrap.__uncollapse();
}

// Is `el` a sub-album tile hidden below a collapsed grid's clip?
function isClippedTile(el) {
  var wrap = el && el.parentNode;
  if (!wrap || !wrap.classList || !wrap.classList.contains('collapsed')) return false;
  return el.offsetTop - wrap.firstElementChild.offsetTop >= wrap.clientHeight;
}

