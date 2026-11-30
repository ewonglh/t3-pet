// The live card's follow-up choice (#125): Queue (the message waits for the run to end) or Steer
// (it goes into the run now). Which one Enter does is the Settings → Keyboard "Follow-up behaviour"
// choice; Ctrl+Enter does the other. Pure, so the main process (settings), the renderer (keys) and the
// tests share one definition.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3FollowUp = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const CHOICES = ['queue', 'steer'];
  const DEFAULT = 'queue'; // owner decision (30/11/2026); T3 Code's own default is Steer, but the pet cannot read it

  // A saved or sent value, or the default when it is not one of the two.
  function read(v) {
    return CHOICES.includes(v) ? v : DEFAULT;
  }

  // The other choice, for Ctrl+Enter.
  function other(kind) {
    return read(kind) === 'queue' ? 'steer' : 'queue';
  }

  // What a send with Enter (ctrl false) or Ctrl+Enter (ctrl true) does, given the saved setting.
  function forKey(setting, ctrl) {
    return ctrl ? other(setting) : read(setting);
  }

  // The word the live card shows for about 2 s after a send.
  const NOTICE = { queue: 'Queued', steer: 'Steered' };
  const NOTICE_MS = 2000;

  return { CHOICES, DEFAULT, NOTICE, NOTICE_MS, read, other, forKey };
});
