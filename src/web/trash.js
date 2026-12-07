// ===== Trash =================================================================
// Move items to the trash — the lightbox's current item (🗑 / Delete), selection
// mode's checked items, or the grid's keyboard-selected one (Delete) — always
// after a confirmation. The server moves each file into its collection's
// trash in Digikam's own format (DELETE /api/photos/:id), so Digikam's Trash
// view can restore it later as well; within the session, `u` brings the items
// back (POST /api/photos/:id/restore).
//
// A trashed item's tile is hidden rather than removed (grid.js:
// setTilesTrashed), so an undo puts it back where it was; the lightbox and
// selection mode are told to drop it from their item lists / checks.

// Hide or unhide items everywhere in the current view.
function trashedChanged(ids, trashed) {
  setTilesTrashed(ids, trashed);
  if (trashed) SELECTION.forget(ids);
  LB.itemsChanged();
}

function trashRequest(id, restore) {
  return fetch('/api/photos/' + id + (restore ? '/restore' : ''), { method: restore ? 'POST' : 'DELETE' })
    .then(function (r) { if (!r.ok) throw new Error('HTTP ' + r.status); });
}

function trashPhotos(photos) {
  if (!photos.length) return;
  var msg = photos.length === 1
    ? 'Move "' + photos[0].name + '" to the trash?'
    : 'Move ' + photos.length + ' items to the trash?';
  confirmDialog(msg, 'Move to trash').then(function (ok) {
    if (ok) trashConfirmed(photos);
  });
}

function trashConfirmed(photos) {
  runPool(photos.map(function (p) {
    return function () { return trashRequest(p.id, false); };
  }), 4).then(function (res) {
    var done = photos.filter(function (p, i) { return res[i].ok; });
    var failed = photos.length - done.length;
    if (!done.length) { toast('moving to the trash failed', true); return; }
    trashedChanged(done.map(function (p) { return p.id; }), true);
    var label = itemsLabel(done);
    toast('moved ' + label + ' to the trash' +
      (failed ? ' (' + failed + ' of ' + photos.length + ' items failed)' : ''), failed > 0);
    // Restored items leave `pending`, so a retry after a partial failure only
    // replays the rest (restoring an item twice is a 409).
    var pending = done.slice();
    pushUndo({
      label: 'deletion of ' + label,
      undo: function () {
        return runPool(pending.map(function (p) {
          return function () {
            return trashRequest(p.id, true).then(function () {
              pending = pending.filter(function (q) { return q !== p; });
              trashedChanged([p.id], false);
            });
          };
        }), 4).then(function (res) {
          if (res.some(function (r) { return !r.ok; })) throw new Error('undo incomplete');
        });
      }
    });
  });
}
