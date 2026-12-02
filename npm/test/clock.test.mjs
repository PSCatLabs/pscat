// The host clock (#1583): `usertime` and `realtime` read 0 in the module until
// the page calls setClock(ms), then read what it set. The same checks as the
// raw-module driver in tests/wasm.rs, through the Renderer.

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { createRenderer, PostScriptError } from '../node.js';

const page = { width: 10, height: 10 };
const BOTH = 'realtime usertime 2 array astore ==';

function both(r) {
  return r.render(BOTH, page).output.trim();
}

test('both clocks read 0 until the page sets one', async () => {
  const r = await createRenderer();
  assert.equal(both(r), '[0 0]');
});

test('setClock sets realtime and usertime, above 2^32, and cuts a fraction toward zero', async () => {
  const r = await createRenderer();
  r.setClock(1_700_000_000_123);
  assert.equal(both(r), '[1700000000123 1700000000123]');
  r.setClock(2500.9);
  assert.equal(both(r), '[2500 2500]');
  r.setClock(-7.5);
  assert.equal(both(r), '[-7 -7]');
  r.setClock(Number.MAX_SAFE_INTEGER);
  assert.equal(both(r), '[9007199254740991 9007199254740991]');
});

test('setClock between step() calls reaches the program in progress', async () => {
  const r = await createRenderer();
  r.setClock(1000);
  r.begin('realtime = (wait) = 1 1 add pop usertime =', page);
  assert.equal(r.step(3), true);
  r.setClock(5000);
  while (r.step(1000));
  assert.equal(r.output.replace(/\s+/g, ' ').trim(), '1000 wait 5000');
});

test('a frames() loop can feed the clock each frame', async () => {
  const r = await createRenderer();
  let t = 0;
  let last;
  for (const _ of r.frames('10 { realtime = } repeat', { ...page, budget: 8 })) {
    r.setClock(t += 100);
    last = r.output;
  }
  assert.match(last, /^(\d+\n)+$/);
  const seen = last.trim().split('\n').map(Number);
  assert.ok(seen.every((v, i) => i === 0 || v >= seen[i - 1]), `non-decreasing: ${seen}`);
  assert.ok(seen.some((v) => v > 0), `the clock reached the program: ${seen}`);
});

test('the clock holds across programs, begin() does not reset it, and 0 puts the default back', async () => {
  const r = await createRenderer();
  r.setClock(42);
  assert.equal(both(r), '[42 42]');
  r.begin('', page);
  assert.equal(both(r), '[42 42]');
  r.setClock(0);
  assert.equal(both(r), '[0 0]');
});

test('a bad value is refused before it changes anything', async () => {
  const r = await createRenderer();
  r.setClock(9);
  for (const bad of [NaN, Infinity, -Infinity, 2 ** 53, -(2 ** 53)]) {
    assert.throws(() => r.setClock(bad), RangeError, String(bad));
  }
  for (const bad of ['5', null, undefined, true, 5n, {}]) {
    assert.throws(() => r.setClock(bad), TypeError, String(bad));
  }
  assert.equal(both(r), '[9 9]');
});

test('two renderers keep their own clocks', async () => {
  const a = await createRenderer();
  const b = await createRenderer();
  a.setClock(11);
  b.setClock(22);
  assert.equal(both(a), '[11 11]');
  assert.equal(both(b), '[22 22]');
});

test('the clock does not advance by itself: a wait on it is stopped by maxSteps', async () => {
  const r = await createRenderer();
  r.setClock(100);
  assert.throws(
    () => r.render('realtime 1000 add { realtime 1 index lt not { exit } if } loop', { ...page, maxSteps: 20000 }),
    (e) => e instanceof PostScriptError && e.errorName === 'limitexceeded',
  );
});
