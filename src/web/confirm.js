// ===== Confirmation dialog ===================================================
// confirmDialog(message, okLabel) → Promise<boolean>: an in-page stand-in for
// window.confirm(), for the confirmations that can come up in the lightbox
// (trash, Yandex upload). A native dialog doesn't mix with fullscreen: Firefox
// doesn't show it until fullscreen ends, Chrome ends fullscreen to show it.
// This one is hosted inside the fullscreen element when there is one (like the
// toast and the picker — the browser paints only its descendants), so the
// lightbox stays fullscreen. And its OK click is a fresh user gesture, so the
// action can still open a new tab (Yandex) past the popup blocker.
//
// OK (focused) / Enter confirms; Cancel, Esc, or a click on the backdrop
// declines; Tab and ←/→ move between the two buttons. While open it owns the
// keyboard: a capture-phase listener on window, ahead of every other key
// binding (the lightbox's, the grid's, `u`), stops all keys from reaching
// them. An Esc in fullscreen never arrives as a key (the browser takes it to
// leave fullscreen): the lightbox's fullscreenchange handler cancels the
// dialog then (CONFIRM.cancel). Opening a second dialog cancels the first.
var CONFIRM = null; // {cancel} while a dialog is open

function confirmDialog(message, okLabel) {
  if (CONFIRM) CONFIRM.cancel();
  return new Promise(function (resolve) {
    function button(cls, label) {
      var b = document.createElement('button');
      b.type = 'button';
      b.className = cls;
      b.textContent = label;
      return b;
    }
    var back = document.createElement('div');
    back.id = 'confirm';
    var box = document.createElement('div');
    box.className = 'confirm-box';
    box.setAttribute('role', 'alertdialog');
    box.setAttribute('aria-modal', 'true');
    var text = document.createElement('p');
    text.className = 'confirm-text';
    text.textContent = message;
    var cancel = button('confirm-cancel', 'Cancel');
    var ok = button('confirm-ok', okLabel || 'OK');
    var buttons = document.createElement('div');
    buttons.className = 'confirm-buttons';
    buttons.append(cancel, ok);
    box.append(text, buttons);
    back.appendChild(box);

    var api = { cancel: function () { done(false); } };
    function done(v) {
      if (CONFIRM !== api) return;
      CONFIRM = null;
      window.removeEventListener('keydown', onKey, true);
      back.remove();
      resolve(v);
    }
    function onKey(e) {
      e.stopPropagation();
      var k = e.key;
      if (k === 'Escape') { e.preventDefault(); done(false); }
      // preventDefault: a focused button would also click itself on Enter.
      else if (k === 'Enter') { e.preventDefault(); done(document.activeElement !== cancel); }
      else if (k === 'Tab' || k === 'ArrowLeft' || k === 'ArrowRight') {
        e.preventDefault();
        (document.activeElement === ok ? cancel : ok).focus();
      }
    }
    // Clicks stay in the dialog (the lightbox would take one on its letterbox
    // for a dismiss); one on the backdrop itself declines.
    back.addEventListener('click', function (e) {
      e.stopPropagation();
      if (e.target === back) done(false);
    });
    ok.addEventListener('click', function () { done(true); });
    cancel.addEventListener('click', function () { done(false); });

    CONFIRM = api;
    window.addEventListener('keydown', onKey, true);
    (document.fullscreenElement || document.body).appendChild(back);
    ok.focus();
  });
}
