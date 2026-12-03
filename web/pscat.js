// pscat.js — PostScript in the browser (Stage 16).
//
// A dependency-free ES module wrapping web/pscat.wasm (built by
// scripts/build_wasm.sh). Two ways to drive it:
//
//   const ps = await Pscat.load();
//   ps.run('0 0 300 300 rectfill showpage');   // to completion
//   ps.paintTo(canvas);
//
// or step-driven — the watch-it-draw window, in a tab:
//
//   ps.begin(source, 612, 792);
//   function frame() {
//     const more = ps.step(300);               // objects per frame
//     ps.paintTo(canvas);
//     if (more === 1) requestAnimationFrame(frame);
//     else if (more === -1) console.error(ps.error);
//   }
//   requestAnimationFrame(frame);
//
// Works in node too (no canvas there — use pixels()/width/height):
//   const ps = await Pscat.instantiate(fs.readFileSync('pscat.wasm'));
//
// SVG and PDF, byte for byte what `pscat --svg`/`--pdf` writes (#1003):
//   ps.run(source, 612, 792, 1, { svg: true, pdf: true });
//   const pages = ps.svgCount();  const first = ps.svg(0);  const doc = ps.pdf();
//
// The npm package (npm/, #566) ships this file as its core.js and wraps
// it in the documented createRenderer() API.

export class Pscat {
  /** Fetch and instantiate the wasm module (browser path). */
  static async load(url = new URL('./pscat.wasm', import.meta.url)) {
    const { instance } = await WebAssembly.instantiateStreaming(fetch(url), {});
    return new Pscat(instance);
  }

  /** Instantiate from bytes already in hand (node path). */
  static async instantiate(bytes) {
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new Pscat(instance);
  }

  constructor(instance) {
    this.ex = instance.exports;
  }

  /**
   * Queue a program (a string, or the bytes of one) on a fresh
   * width x height point page, at `scale` device pixels per point
   * (dpi / 72). `record.svg` / `record.pdf` also record the run as
   * SVG / PDF, read with svg() / pdf(). `record.svgText` (with
   * `record.svg`) writes Helvetica, Times and Courier text as SVG <text>
   * rather than glyph outlines, as `pscat --svg-text` does. A PDF writes
   * text as selectable, searchable PDF text in embedded subset fonts, as
   * `pscat --pdf` does; `record.pdfText: false` (with `record.pdf`) draws
   * every glyph as its outline instead, as `pscat --text-as-paths` does
   * (flag value 16, bit 4; value 8, bit 3, text, is the default and is
   * never needed). Throws
   * on unusable page sizes.
   */
  begin(source, width = 612, height = 792, scale = 1, record = {}) {
    const bytes = typeof source === 'string' ? new TextEncoder().encode(source) : source;
    const flags = (record.svg ? 1 : 0) | (record.pdf ? 2 : 0) | (record.svg && record.svgText ? 4 : 0)
      | (record.pdf && record.pdfText === false ? 16 : 0);
    const ptr = this.#copyIn(bytes);
    const rc = flags !== 0
      ? this.ex.ps_begin_vector(ptr, bytes.length, width, height, scale, flags)
      : scale === 1
        ? this.ex.ps_begin(ptr, bytes.length, width, height)
        : this.ex.ps_begin_scaled(ptr, bytes.length, width, height, scale);
    this.ex.ps_dealloc(ptr, bytes.length);
    if (rc !== 0) throw new RangeError(`pscat: unusable page size ${width}x${height} at scale ${scale}`);
  }

  /**
   * Cap the steps (objects executed, loop passes, and a step per KiB a
   * decode filter produces) a program may run, from now on, as
   * `pscat --max-steps` does; 0 or null lifts the cap, the default. It
   * applies to the program in progress, counting from this assignment,
   * and to every program begun after it. A wasm module has no clock, so
   * this is the only thing that stops a program inside one step() call,
   * such as one operator draining a decompression bomb. Over the cap the
   * program stops with `limitexceeded (steps)` in .error (status -1; the
   * page and stacks survive).
   *
   * Set once before begin(), it caps the whole program. Set again before
   * each step(), it caps that call's work, which is what bounds a frame
   * in a step-driven page (the site's playground does this). Throws
   * RangeError on a negative or fractional number.
   */
  set maxSteps(n) {
    if (this.ex.ps_set_max_steps(n ?? 0) !== 0) {
      throw new RangeError(`pscat: maxSteps must be a whole number >= 0, got ${n}`);
    }
  }

  /**
   * What `usertime` and `realtime` read, in milliseconds, from now on: one
   * number for both. A wasm module has no clock of its own, so both read 0
   * until this is called, and setClock(0) puts that back. Pass
   * `Date.now()`, or a page's own animation time, before each step() or
   * run(): it applies to the program in progress and to every program
   * begun after it, and holds until set again (begin() does not reset it,
   * unlike maxSteps). It only moves when you call it, so a program that
   * waits for the clock to advance inside one step() never sees it do so;
   * bound such a call with maxSteps. A fraction is cut off toward zero.
   * Throws TypeError for a non-number and RangeError for NaN, an infinity
   * or a magnitude past 2^53 - 1.
   */
  setClock(ms) {
    if (typeof ms !== 'number') throw new TypeError(`pscat: setClock needs a number of milliseconds, got ${typeof ms}`);
    if (this.ex.ps_set_clock_ms(ms) !== 0) {
      throw new RangeError(`pscat: setClock needs a finite number no larger than 2^53 - 1 in magnitude, got ${ms}`);
    }
  }

  /**
   * Record the text the program draws, from now on and for every program
   * begun after it (it holds until set again; begin() does not reset it, as
   * with setClock). Off by default. The page's pixels, SVG and PDF are the
   * same on and off. Turning it off drops what was recorded. Read it with
   * shownText() and clearShownText() (#1652).
   */
  setTextRecording(on) {
    this.ex.ps_set_text_recording(on ? 1 : 0);
  }

  /**
   * The text of the page and of every page, as an object (what `pscat
   * --text-json` writes): `{width, height, strings, pages}`. `strings` is
   * the page in progress and `pages` has one `{width, height, strings}` per
   * page pageCount() counts, each string `{text, font, size, angle, box,
   * ink}`: `box` is the line box and `ink` the exact box of the glyph
   * outlines (null where there are none), both `[x0, y0, x1, y1]` in device
   * pixels with y down; `angle` is degrees counterclockwise. Text clipped
   * away or off the page is not listed. Empty lists until
   * setTextRecording(true). Null before any begin().
   */
  shownText() {
    if (this.ex.ps_shown_text() !== 0) return null;
    const bytes = new Uint8Array(this.ex.memory.buffer, this.ex.ps_text_ptr(), this.ex.ps_text_len());
    return JSON.parse(new TextDecoder().decode(bytes));
  }

  /**
   * Forget the text of the page in progress without erasing it, for a page
   * that draws again over the same canvas; pages already emitted keep theirs.
   */
  clearShownText() {
    this.ex.ps_clear_shown_text();
  }

  /**
   * Steps run since maxSteps was last set or the program began: counted
   * only while a cap is set, 0 otherwise, and trailing the true figure
   * by up to a slice of a few thousand.
   */
  get stepsUsed() {
    return this.ex.ps_steps_used();
  }

  /**
   * Register a TrueType/OpenType font file's bytes for findfont, under
   * `name`: a font pack's file stem such as 'EBGaramond-Regular' (which
   * /Garamond then finds too, as with the installed pack). The face's
   * own PostScript name finds it as well. Throws if the bytes are not a
   * font. Fonts stay registered for this module instance.
   */
  addFont(name, bytes) {
    const n = new TextEncoder().encode(name);
    const data = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    const np = this.#copyIn(n);
    const dp = this.#copyIn(data);
    const rc = this.ex.ps_add_font(np, n.length, dp, data.length);
    this.ex.ps_dealloc(np, n.length);
    this.ex.ps_dealloc(dp, data.length);
    if (rc !== 0) throw new Error(`pscat: addFont(${name}): ${this.error || 'invalid font name'}`);
  }

  /**
   * Serve `bytes` (or a string, as UTF-8) to programs as the file `name`, with no disk: `(name) run`,
   * `(name) (r) file`, `readreals`, `status` and `filenameforall` all see it
   * (a second call with the same name replaces it). The name is matched
   * whole, after one leading './' is dropped, and wins over the built-in
   * library of the same name, so a page can replace one; `..` parts and
   * names starting with '%' are refused. Files stay registered for this
   * module instance across programs, and one registered while a program is
   * running is seen at once. Throws if the name is refused (empty, a '..'
   * part, over 4096 bytes, a file over 64 MiB, more than 4096 files or
   * 512 MiB together), leaving what was registered as it was.
   */
  addFile(name, bytes) {
    const n = new TextEncoder().encode(name);
    const data = typeof bytes === 'string' ? new TextEncoder().encode(bytes)
      : bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    const np = this.#copyIn(n);
    const dp = this.#copyIn(data);
    const rc = this.ex.ps_add_virtual_file(np, n.length, dp, data.length);
    this.ex.ps_dealloc(np, n.length);
    this.ex.ps_dealloc(dp, data.length);
    if (rc !== 0) throw new Error(`pscat: addFile(${name}): ${rc === -2 ? this.error : 'invalid file name'}`);
  }

  /** Stop serving the file `name` (see addFile). Returns whether it was registered. */
  removeFile(name) {
    const n = new TextEncoder().encode(name);
    const np = this.#copyIn(n);
    const rc = this.ex.ps_remove_virtual_file(np, n.length);
    this.ex.ps_dealloc(np, n.length);
    if (rc < 0) throw new Error(`pscat: removeFile(${name}): invalid file name`);
    return rc === 1;
  }

  #copyIn(bytes) {
    const ptr = this.ex.ps_alloc(bytes.length);
    new Uint8Array(this.ex.memory.buffer, ptr, bytes.length).set(bytes);
    return ptr;
  }

  /**
   * Execute up to n objects. Returns 1 (more work), 0 (done), or -1
   * (a PostScript error — see .error; the page and stacks survive).
   */
  step(n = 5000) {
    return this.ex.ps_step(n);
  }

  /** begin + run to completion. Returns 0, or -1 with .error set. */
  run(source, width = 612, height = 792, scale = 1, record = {}) {
    this.begin(source, width, height, scale, record);
    let status;
    do {
      status = this.step(1 << 16);
    } while (status === 1);
    return status;
  }

  get width() {
    return this.ex.ps_width();
  }

  get height() {
    return this.ex.ps_height();
  }

  /** The live page as a copied RGBA byte array (node-friendly). */
  pixels() {
    const ptr = this.ex.ps_pixels();
    const len = this.ex.ps_pixels_len();
    return new Uint8Array(this.ex.memory.buffer, ptr, len).slice();
  }

  /** The last error report ('' when the last run was clean). */
  get error() {
    const len = this.ex.ps_error_len();
    if (len === 0) return '';
    const ptr = this.ex.ps_error_ptr();
    return new TextDecoder().decode(new Uint8Array(this.ex.memory.buffer, ptr, len));
  }

  /**
   * What the program has printed with =, ==, stack, pstack or print
   * since begin() ('' when nothing). Read it during a stepped run to
   * show output as it appears.
   */
  get output() {
    const len = this.ex.ps_output_len();
    if (len === 0) return '';
    const ptr = this.ex.ps_output_ptr();
    return new TextDecoder().decode(new Uint8Array(this.ex.memory.buffer, ptr, len));
  }

  /**
   * The notes findfont raised since begin() for pack faces it replaced
   * with a built-in one (the lines the native binary prints on stderr),
   * one string per face; [] when nothing was replaced (#750).
   */
  get warnings() {
    const len = this.ex.ps_warnings_len();
    if (len === 0) return [];
    const ptr = this.ex.ps_warnings_ptr();
    return new TextDecoder().decode(new Uint8Array(this.ex.memory.buffer, ptr, len)).split('\n');
  }

  /**
   * Pages the document holds now, whatever is recorded: those showpage or
   * copypage emitted, plus the live page when it holds art or is the only
   * one. Equals svgCount() with SVG on. 0 before any begin() (#1011).
   */
  pageCount() {
    return this.ex.ps_page_count();
  }

  /** SVG pages recorded so far (0 unless begun with record.svg). */
  svgCount() {
    return this.ex.ps_svg_count();
  }

  /**
   * SVG page `page` (from 0) as a string, or null when SVG is not being
   * recorded or there is no such page. Mid-run it is the page so far.
   */
  svg(page = 0) {
    if (this.ex.ps_svg(page) !== 0) return null;
    return new TextDecoder().decode(this.#vector());
  }

  /** The whole document as PDF bytes, or null unless begun with record.pdf. */
  pdf() {
    if (this.ex.ps_pdf() !== 0) return null;
    return this.#vector().slice();
  }

  // The module's vector buffer, valid until the next ps_svg/ps_pdf/begin.
  #vector() {
    return new Uint8Array(this.ex.memory.buffer, this.ex.ps_vector_ptr(), this.ex.ps_vector_len());
  }

  /** Blit the live page into a <canvas> (resizes it to match). */
  paintTo(canvas) {
    const w = this.width;
    const h = this.height;
    if (w === 0 || h === 0) return;
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    const data = new Uint8ClampedArray(this.ex.memory.buffer, this.ex.ps_pixels(), w * h * 4).slice();
    canvas.getContext('2d').putImageData(new ImageData(data, w, h), 0, 0);
  }
}
