'use strict';
// The virtualised list (#163): spare pool rows must be hidden even when a row class sets its own
// `display`, so a shorter result list never leaves old rows on screen.
const test = require('node:test');
const assert = require('node:assert/strict');
const V = require('../src/shared/vlist');

function fakeEl() {
  return { style: {}, dataset: {}, hidden: false, children: [], parentNode: null,
    setAttribute() {}, appendChild(c) { c.parentNode = this; this.children.push(c); },
    removeChild(c) { this.children = this.children.filter((x) => x !== c); },
    addEventListener() {}, removeEventListener() {} };
}

test('vlist: rows beyond a shorter list get display:none, and come back when it grows', () => {
  global.document = { createElement: () => fakeEl() };
  try {
    let n = 10;
    const viewport = Object.assign(fakeEl(), { clientHeight: 400, scrollTop: 0 });
    const list = V.create({ viewport, height: 40, overscan: 0, count: () => n,
      create: () => fakeEl(), update: (el, i) => { el.label = 'row ' + i; } });
    list.refresh(true);
    const rows = viewport.children[0].children;
    assert.equal(rows.length, 10);
    assert.ok(rows.every((r) => !r.hidden && r.style.display === ''));
    n = 1; list.refresh(true);
    assert.equal(rows.filter((r) => r.style.display !== 'none').length, 1);
    assert.ok(rows.slice(1).every((r) => r.hidden && r.style.display === 'none'));
    n = 0; list.refresh(true);
    assert.ok(rows.every((r) => r.hidden && r.style.display === 'none'));
    n = 3; list.refresh(true);
    assert.equal(rows.filter((r) => !r.hidden && r.style.display === '').length, 3);
  } finally { delete global.document; }
});

test('vlist: range() is the painted [start, end) window, and empty before the first paint', () => {
  global.document = { createElement: () => fakeEl() };
  try {
    let n = 100;
    const viewport = Object.assign(fakeEl(), { clientHeight: 400, scrollTop: 0 });
    const list = V.create({ viewport, height: 40, overscan: 2, count: () => n,
      create: () => fakeEl(), update: () => {} });
    assert.deepEqual(list.range(), { start: 0, end: 0 });
    list.refresh(true);
    // 400 px / 40 px = 10 rows on screen, plus two of overscan at each end.
    assert.deepEqual(list.range(), { start: 0, end: 12 });
    viewport.scrollTop = 4000; list.refresh(true);
    assert.deepEqual(list.range(), { start: 98, end: 100 });
    n = 0; list.refresh(true);
    assert.deepEqual(list.range(), { start: 0, end: 0 });
  } finally { delete global.document; }
});
