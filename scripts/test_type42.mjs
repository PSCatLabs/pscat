// Run against the standard Wasm build to check embedded font rendering across documents.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { Pscat } from '../web/pscat.js';

const module = new WebAssembly.Module(readFileSync(process.argv[2]));
assert.deepEqual(WebAssembly.Module.imports(module), []);
const fontBytes = name => readFileSync(new URL('../fonts/' + name + '-Regular.ttf', import.meta.url));
const sans = fontBytes('LiberationSans');
const serif = fontBytes('LiberationSerif');
const mono = fontBytes('LiberationMono');

async function renderer() {
  const ps = new Pscat(await WebAssembly.instantiate(module));
  ps.addFont('TestFace', mono);
  return ps;
}

function define(font, glyphName, index) {
  const chunks = [];
  for (let i = 0; i < font.length; i += 8192) {
    chunks.push('<' + font.subarray(i, i + 8192).toString('hex') + '00>');
  }
  return `/TestFace << /FontType 42 /FontMatrix [1 0 0 1 0 0]
    /Encoding 256 array dup 65 /${glyphName} put
    /CharStrings << /.notdef 0 /${glyphName} ${index} >> /sfnts [${chunks.join('\n')}]
    >> definefont pop `;
}

function render(ps, program) {
  assert.equal(ps.run(program, 96, 64, 1, {pdf:true}), 0, ps.error);
  return {pixels: ps.pixels(), pdf: ps.pdf()};
}

const draw = '/TestFace findfont 32 scalefont setfont 12 12 moveto (A) show ';
const a = define(sans, 'custom', 37); // No Unicode mapping. Byte 65 selects B by index.
const b = define(serif, 'A', 36);
const ps = await renderer();
const custom = render(ps, a + draw);
const reference = render(await renderer(), '/Helvetica findfont 32 scalefont setfont 12 12 moveto (B) show');
assert.deepEqual(custom.pixels, reference.pixels);
assert.ok(custom.pixels.some(v => v === 0));
const serifPage = render(ps, 'save ' + b + draw + 'restore');
assert.notDeepEqual(serifPage.pixels, custom.pixels);
assert.deepEqual(serifPage, render(await renderer(), 'save ' + b + draw + 'restore'));
const host = render(await renderer(), draw);
assert.notDeepEqual(host.pixels, serifPage.pixels);
assert.deepEqual(render(ps, draw), host);
assert.notEqual(ps.run(b + ' unknownTestOperator', 96, 64), 0);
assert.deepEqual(render(ps, draw), host);

// Two different faces under the same name survive in one exported document,
// including the subset whose binding disappeared before the second was drawn.
const secondPosition = draw.replace('12 12', '52 12');
const both = render(ps, 'save ' + define(sans, 'A', 36) + draw + 'restore ' + b + secondPosition);
const pdfText = Buffer.from(both.pdf).toString('latin1');
assert.match(pdfText, /\+LiberationSans\b/);
assert.match(pdfText, /\+LiberationSerif\b/);
