// The package ships the `slim` build (#1715, docs/dev/SLIM_BUILD.md): what it
// leaves out fails cleanly, as a filter pscat does not have, and what it
// keeps still works.

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';

import { createRenderer, PostScriptError } from '../node.js';

const page = { width: 10, height: 10 };

test('a filter the slim build leaves out is undefined, and the renderer stays usable', async () => {
  const r = await createRenderer();
  const cases = [
    '(abc) /CCITTFaxDecode filter',
    '(abc) << /Columns 8 >> /CCITTFaxDecode filter',
    '100 string << /Columns 8 >> /CCITTFaxEncode filter',
    '100 string << /Columns 1 /Rows 1 /Colors 1 >> /DCTEncode filter',
  ];
  for (const program of cases) {
    assert.throws(() => r.render(program, page), (e) => {
      assert.ok(e instanceof PostScriptError, program);
      assert.equal(e.errorName, 'undefined', program);
      // The report names the filter, as for any filter name pscat lacks.
      assert.equal(e.command, program.match(/\/(\w+) filter$/)[1], program);
      return true;
    });
    // The same error as for a filter name pscat has never had.
    const bogus = program.replace(/\/\w+ filter$/, '/NoSuchDecode filter');
    assert.throws(() => r.render(bogus, page), (e) => {
      assert.equal(e.errorName, 'undefined', bogus);
      assert.equal(e.command, 'NoSuchDecode', bogus);
      return true;
    });
    // `stopped` catches it like any other error, so a program can test for it.
    assert.equal(r.render(`{ ${program} } stopped =`, page).output, 'true\n', program);
  }
  assert.equal(r.render('3 4 add =', page).output, '7\n');
});

test('the filters the slim build keeps still encode and decode', async () => {
  const r = await createRenderer();
  // Each decoder stops at its encoder's end marker, so the zeros after it in
  // the string are never read.
  const roundTrip = (enc, dec) =>
    `/s 200 string def /f s /${enc} filter def f (hello) writestring f closefile
     s /${dec} filter 5 string readstring pop =`;
  for (const [enc, dec] of [
    ['ASCIIHexEncode', 'ASCIIHexDecode'],
    ['ASCII85Encode', 'ASCII85Decode'],
    ['FlateEncode', 'FlateDecode'],
    ['LZWEncode', 'LZWDecode'],
  ]) {
    assert.equal(r.render(roundTrip(enc, dec), page).output, 'hello\n', enc);
  }
});

test('ReusableStreamDecode stays in the slim build and rereads its data', async () => {
  const r = await createRenderer();
  const program = `(68656c6c6f>) << /Filter /ASCIIHexDecode >> /ReusableStreamDecode filter /d exch def
    d 10 string readstring pop = d 0 setfileposition d 2 string readstring pop =`;
  assert.equal(r.render(program, page).output, 'hello\nhe\n');
});

test('the compiled-in libraries are the stripped copies', async () => {
  // A build without `slim` would pass every other test here: this one fails.
  const r = await createRenderer();
  const disk = await readFile(new URL('../../lib/artkit.ps', import.meta.url));
  const read = `/n 0 def /f (lib/artkit.ps) (r) file def
    { f 65536 string readstring exch length n add /n exch def not { exit } if } loop n =`;
  const n = Number(r.render(read, page).output);
  assert.ok(n > 0 && n < disk.length * 0.7, `lib/artkit.ps is ${n} bytes here, ${disk.length} on disk`);
});

test('a font from lib/fonts still loads and draws', async () => {
  const r = await createRenderer();
  const img = r.render('(lib/fonts/neon.ps) run /Neon findfont 30 scalefont setfont 10 10 moveto (AB) show', {
    width: 100,
    height: 60,
  });
  assert.deepEqual(img.warnings, []);
  let ink = 0;
  for (let i = 0; i < img.data.length; i += 4) if (img.data[i] + img.data[i + 1] + img.data[i + 2] < 765) ink++;
  assert.ok(ink > 50, `only ${ink} inked pixels`);
});

test('the compiled-in libraries still run with their comments stripped', async () => {
  const r = await createRenderer();
  const img = r.render('(lib/artkit.ps) run /frnd where { pop (ok) } { (missing) } ifelse print', {
    width: 20,
    height: 20,
  });
  assert.equal(img.output, 'ok');
});
