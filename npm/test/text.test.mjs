// Shown text (#1652): setTextRecording / shownText / clearShownText. The same
// checks as the raw-module driver in tests/wasm.rs, through the Renderer.

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { createRenderer } from '../node.js';

const page = { width: 200, height: 100 };

test('nothing is recorded until asked, and shownText is null before a program', async () => {
  const r = await createRenderer();
  assert.equal(r.shownText(), null);
  r.render('/Helvetica 20 selectfont 10 60 moveto (Hello) show', page);
  assert.deepEqual(r.shownText().strings, []);
});

test('a string comes back with its font, size, angle, box and ink', async () => {
  const r = await createRenderer();
  r.setTextRecording(true);
  r.render('/Helvetica 20 selectfont 10 60 moveto (Hello) show', page);
  const doc = r.shownText();
  assert.equal(doc.width, 200);
  assert.equal(doc.height, 100);
  assert.equal(doc.strings.length, 1);
  const [s] = doc.strings;
  assert.equal(s.text, 'Hello');
  assert.equal(s.font, 'Helvetica');
  assert.equal(s.size, 20);
  assert.equal(s.angle, 0);
  assert.equal(s.box[0], 10);
  assert.equal(s.ink.length, 4);
  assert.ok(s.ink[0] >= s.box[0] - 1 && s.ink[1] > s.box[1] && s.ink[3] < s.box[3]);
  assert.deepEqual(doc.pages.length, 1);
  assert.deepEqual(doc.pages[0].strings, doc.strings);
});

test('the flag holds across programs and a rotated string has its angle', async () => {
  const r = await createRenderer();
  r.setTextRecording(true);
  r.render('1 pop', page);
  r.render('/Helvetica 12 selectfont 100 20 translate 90 rotate 0 0 moveto (up) show', page);
  assert.equal(r.shownText().strings[0].angle, 90);
  r.setTextRecording(false);
  assert.deepEqual(r.shownText().strings, []);
  r.render('/Helvetica 12 selectfont 10 20 moveto (off) show', page);
  assert.deepEqual(r.shownText().strings, []);
});

test('each page has its own text, and clipped text is not listed', async () => {
  const r = await createRenderer();
  r.setTextRecording(true);
  r.render(
    `/Helvetica 12 selectfont 5 30 moveto (one) show showpage
     5 30 moveto (two) show showpage
     gsave 0 0 20 100 rectclip 100 50 moveto (hidden) show grestore
     5 30 moveto (three) show`,
    page,
  );
  const doc = r.shownText();
  assert.deepEqual(doc.pages.map((p) => p.strings.map((s) => s.text)), [['one'], ['two'], ['three']]);
  assert.equal(doc.pages.length, r.pageCount());
});

test('clearShownText forgets the page in progress and keeps the emitted pages', async () => {
  const r = await createRenderer();
  r.setTextRecording(true);
  r.begin('/Helvetica 12 selectfont 5 30 moveto (one) show showpage 5 30 moveto (two) show', page);
  while (r.step(1 << 16));
  r.clearShownText();
  const doc = r.shownText();
  assert.deepEqual(doc.strings, []);
  assert.equal(doc.pages[0].strings[0].text, 'one');
});

test('recording changes no pixel', async () => {
  const a = await createRenderer();
  const b = await createRenderer();
  b.setTextRecording(true);
  const src = '/Times-Italic 30 selectfont 10 50 moveto (Pixels) show';
  assert.deepEqual(a.render(src, page).data, b.render(src, page).data);
});
