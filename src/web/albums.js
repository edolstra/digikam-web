// ===== New sub-album =========================================================
// The + tile at the end of the sub-album grid (grid.js) asks for a name and
// creates that sub-album of the current album (POST /api/albums: a folder on
// disk plus Digikam's album row), then opens it — the grid only lists albums
// with something in them, so a new, empty one wouldn't show there. It's also
// put at the top of the albums recently used by Move / Go to album, ready to
// move photos into. `u` removes it again while it's still empty (DELETE
// /api/albums/:id), leaving it for its parent if it's being viewed.
function createSubalbum() {
  if (!state.album.length) return; // the virtual root: no collections from here
  var parent = '/' + state.album.join('/');
  promptDialog('New album in ' + parent, 'Create', 'Album name').then(function (name) {
    if (name === null) return;
    fetch('/api/albums', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ parent: parent, name: name })
    }).then(function (r) {
      return r.json().catch(function () { return {}; }).then(function (body) {
        if (!r.ok) throw new Error(body.error || 'HTTP ' + r.status);
        return body;
      });
    }).then(function (album) {
      toast('created album ' + album.path);
      PICKER.albumUsed(album.id, album.path);
      pushUndo({
        label: 'creation of album ' + album.path,
        undo: function () {
          return fetch('/api/albums/' + album.id, { method: 'DELETE' }).then(function (r) {
            if (!r.ok) throw new Error('HTTP ' + r.status);
            // Viewing it (or something below it, by now)? Go to its parent.
            var here = '/' + state.album.join('/');
            if (here === album.path || here.indexOf(album.path + '/') === 0) {
              navigateTo(albumHref(album.path.slice(0, album.path.lastIndexOf('/'))));
            }
          });
        }
      });
      navigateTo(albumHref(album.path));
    }, function (e) {
      toast('creating the album failed: ' + e.message, true);
    });
  });
}
