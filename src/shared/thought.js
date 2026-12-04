// The live card's thought line (#195): the agent's latest reasoning shown in place of "Working…".
// Only the first line worth showing is used, with markdown marks removed and whitespace collapsed,
// cut to about 60 characters. Pure, so the main process and the tests share one definition.
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.T3Thought = api;
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  const MAX = 60;

  // A reasoning text to one short line, or '' when there is nothing to show. Fenced code blocks are
  // dropped (they are not a thought line). A fence left open, as when the text was cut short inside a
  // code block, drops everything after it, so a line of code is never shown; then the first non-empty line
  // gets its markdown marks removed and its whitespace collapsed, and is cut at `max` with "…".
  function oneLine(text, max = MAX) {
    if (typeof text !== 'string') return '';
    const clean = text
      .replace(/\r\n?/g, '\n')
      .replace(/```[^\n]*\n[\s\S]*?```/g, '\n')
      .replace(/```[\s\S]*$/, '');
    for (const raw of clean.split('\n')) {
      const line = raw
        .replace(/^\s{0,3}(#{1,6}|[-*+>]|\d+[.)])\s+/, '')
        .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
        .replace(/[*_`~]+/g, '')
        .replace(/\s+/g, ' ')
        .trim();
      if (!line) continue;
      return line.length > max ? line.slice(0, max - 1).trimEnd() + '…' : line;
    }
    return '';
  }

  return { MAX, oneLine };
});
