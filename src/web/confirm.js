// ===== Confirmation / prompt dialog ==========================================
// confirmDialog(message, okLabel) → Promise<boolean> and
// promptDialog(message, okLabel, placeholder) → Promise<string|null> (the
// trimmed text, or null when cancelled): in-page stand-ins for window.confirm()
// and window.prompt(), for the questions that can come up in the lightbox
// (trash, Yandex upload) and the grid (a new album's name). A native dialog
// doesn't mix with fullscreen: Firefox doesn't show it until fullscreen ends,
// Chrome ends fullscreen to show it. This one is hosted inside the fullscreen
// element when there is one (like the toast and the picker — the browser
// paints only its descendants), so the lightbox stays fullscreen. And its OK
// click is a fresh user gesture, so the action can still open a new tab
// (Yandex) past the popup blocker.
//
// OK (focused, or the text box in a prompt) / Enter confirms; Cancel, Esc, or
// a click on the backdrop declines; Tab moves between the controls, and ←/→
// between the buttons (in the text box they move the caret). A prompt's OK is
// disabled while the text is blank. While open the dialog owns the keyboard: a
// capture-phase listener on window, ahead of every other key binding (the
// lightbox's, the grid's, `u`), stops all keys from reaching them — without
// cancelling their default action, so typing works. An Esc in fullscreen never
// arrives as a key (the browser takes it to leave fullscreen): the lightbox's
// fullscreenchange handler cancels the dialog then (CONFIRM.cancel). Opening a
// second dialog cancels the first.
var CONFIRM = null; // {cancel} while a dialog is open

function confirmDialog(message, okLabel) {
  return openDialog(message, okLabel, null).then(function (v) { return v !== null; });
}

function promptDialog(message, okLabel, placeholder) {
  return openDialog(message, okLabel, placeholder || '');
}

// The shared dialog: with `placeholder` null a confirmation (resolves to true
// or null), else a prompt with a text box (resolves to the text or null).
function openDialog(message, okLabel, placeholder) {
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
    box.setAttribute('role', placeholder === null ? 'alertdialog' : 'dialog');
    box.setAttribute('aria-modal', 'true');
    var text = document.createElement('p');
    text.className = 'confirm-text';
    text.textContent = message;
    box.appendChild(text);
    var input = null;
    if (placeholder !== null) {
      input = document.createElement('input');
      input.type = 'text';
      input.className = 'confirm-input';
      input.placeholder = placeholder;
      input.setAttribute('aria-label', placeholder || message);
      input.autocomplete = 'off';
      box.appendChild(input);
    }
    var cancel = button('confirm-cancel', 'Cancel');
    var ok = button('confirm-ok', okLabel || 'OK');
    var buttons = document.createElement('div');
    buttons.className = 'confirm-buttons';
    buttons.append(cancel, ok);
    box.appendChild(buttons);
    back.appendChild(box);
    var controls = input ? [input, cancel, ok] : [cancel, ok];

    var api = { cancel: function () { done(null); } };
    function done(v) {
      if (CONFIRM !== api) return;
      CONFIRM = null;
      window.removeEventListener('keydown', onKey, true);
      back.remove();
      resolve(v);
    }
    function value() { return input ? input.value.trim() : ''; }
    function accept() {
      if (input && !value()) return; // nothing to submit yet
      done(input ? value() : true);
    }
    function onKey(e) {
      e.stopPropagation();
      var k = e.key, ae = document.activeElement;
      if (k === 'Escape') { e.preventDefault(); done(null); }
      // preventDefault: a focused button would also click itself on Enter.
      else if (k === 'Enter') {
        e.preventDefault();
        if (ae === cancel) done(null); else accept();
      }
      else if (k === 'Tab') {
        e.preventDefault();
        var i = controls.indexOf(ae);
        var n = (i + (e.shiftKey ? controls.length - 1 : 1)) % controls.length;
        controls[i === -1 ? 0 : n].focus();
      }
      else if ((k === 'ArrowLeft' || k === 'ArrowRight') && (ae === ok || ae === cancel)) {
        e.preventDefault();
        (ae === ok ? cancel : ok).focus();
      }
    }
    // Clicks stay in the dialog (the lightbox would take one on its letterbox
    // for a dismiss); one on the backdrop itself declines.
    back.addEventListener('click', function (e) {
      e.stopPropagation();
      if (e.target === back) done(null);
    });
    ok.addEventListener('click', accept);
    cancel.addEventListener('click', function () { done(null); });
    if (input) {
      ok.disabled = true;
      input.addEventListener('input', function () { ok.disabled = !value(); });
    }

    CONFIRM = api;
    window.addEventListener('keydown', onKey, true);
    (document.fullscreenElement || document.body).appendChild(back);
    (input || ok).focus();
  });
}
