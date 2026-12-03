// Types for the pscat npm package (#566). The same declarations cover the
// browser entry (index.js) and the Node one (node.js).

/** Where to load the WebAssembly module from. */
export type WasmSource =
  | URL
  | string
  | Response
  | PromiseLike<Response>
  | ArrayBuffer
  | ArrayBufferView
  | WebAssembly.Module;

export interface RendererOptions {
  /**
   * The module to load. Default: the package's own pscat.wasm. In Node a
   * string is a file path (or a URL with a scheme), and a file: URL is read
   * from disk.
   */
  wasm?: WasmSource;
}

export interface PageOptions {
  /** Page width in points (1/72 inch). Default 612 (US Letter). */
  width?: number;
  /** Page height in points. Default 792 (US Letter). */
  height?: number;
  /**
   * Device resolution. Default 72, one pixel per point. SVG and PDF are
   * sized in device pixels as on the command line, so keep 72 for a
   * print-size vector page.
   */
  dpi?: number;
  /** Also record the run as SVG, read with svg() / svgPages(). Default false. */
  svg?: boolean;
  /** Also record the run as PDF, read with pdf(). Default false. */
  pdf?: boolean;
  /**
   * With svg: write Helvetica, Times and Courier text as SVG <text>
   * (selectable, much smaller) rather than glyph outlines, as
   * `pscat --svg-text` does. Default false.
   */
  svgText?: boolean;
  /**
   * With pdf: true (the default) writes text as selectable, searchable,
   * extractable PDF text in embedded subset fonts (a face given to addFont
   * is embedded too), as `pscat --pdf` does; false draws every glyph as its
   * outline, as `pscat --text-as-paths` does. Default true.
   */
  pdfText?: boolean;
  /**
   * Cap on the steps the whole program may run, counted from begin(): objects
   * executed, loop passes, and a step per KiB a decode filter produces, as
   * `pscat --max-steps` counts them. Over it the run throws a PostScriptError
   * with errorName 'limitexceeded' and `limitexceeded (steps)` in its report;
   * the page drawn so far and the renderer survive. 0, null or undefined is no
   * limit, the default, and every begin() sets it afresh, so one program's cap
   * never carries into the next. A whole number, 0 to 2^53 - 1; anything else
   * throws RangeError (a non-number throws TypeError).
   *
   * The module has no clock, so a step cap is the only limit that stops an
   * endless loop, or one operator draining a decompression bomb, in a call to
   * render() or step(). It is a bound on work, not a deadline: an ordinary step
   * takes tens of nanoseconds, a bomb's KiB step about 11 microseconds (so a cap
   * that lets a heavy program finish still lets a bomb run for minutes). To bound each
   * frame of a stepped page instead of the whole program, see
   * FrameOptions.frameMaxSteps.
   */
  maxSteps?: number | null;
}

export interface FrameOptions extends PageOptions {
  /** Objects executed per frame. Default 5000. */
  budget?: number;
  /**
   * Cap on the steps each frame (each step(budget) call) may run, re-armed
   * before every frame so the count restarts: a program of any length passes
   * while no one frame is over it. This is what keeps a tab responsive, since
   * the work that freezes it is one call, and it is how the site's playground
   * bounds a frame (500,000 steps). Same values and errors as `maxSteps`,
   * which it replaces: both non-zero is a TypeError (one of them 0, null or
   * undefined is fine). stepsUsed then reads the latest frame's count.
   *
   * The cap is coarse. The runtime counts in slices of up to 4096 steps and
   * enforces the cap between slices, so a frame may end over it, by less than
   * one slice, without an error: the overrun is only noticed by the next call,
   * and each frame restarts the count first. A frame that runs far over the cap
   * (a runaway loop, a decompression bomb) is stopped with `limitexceeded`; a
   * cap below one slice can let many small frames each overrun it. Pick a cap
   * well above 4096, as the playground's 500,000 is.
   */
  frameMaxSteps?: number | null;
}

/** A rendered page. `data` is RGBA, row by row from the top, the ImageData layout. */
export interface RenderResult {
  width: number;
  height: number;
  data: Uint8ClampedArray;
  /** What the program printed with =, ==, print, stack or pstack. */
  output: string;
  /**
   * One note per font the program asked for that was replaced: a pack face
   * (Bangers, a Korean face, ...) not given to addFont stands in as Helvetica
   * or Courier. Each names the face, the stand-in and the addFont call that
   * supplies it. Empty when nothing was replaced.
   */
  warnings: string[];
}

/** A PostScript error raised by render() or step(). The renderer stays usable. */
export class PostScriptError extends Error {
  readonly name: 'PostScriptError';
  /** The PostScript error name: 'undefined', 'typecheck', 'syntaxerror', ... */
  readonly errorName: string;
  /** The offending command, as the interpreter reports it. */
  readonly command: string | undefined;
  /** The source line the error happened on, when known. */
  readonly line: number | undefined;
  /**
   * The `run` file the error happened in, as the program named it; `line` is
   * then that file's line. Undefined for an error in the main program.
   */
  readonly file: string | undefined;
  /**
   * The open `run` frames, innermost first (`inner.ps:5 <- outer.ps:2 <- line 1`),
   * when the error was raised inside a run file. Undefined otherwise.
   */
  readonly runChain: string | undefined;
  /** The full report: `%%[ Error: ...; OffendingCommand: ... ]%%`, plus any hint. */
  readonly report: string;
  /** What the program printed before the error. */
  readonly output: string;
  /**
   * Font substitution notes up to the error, as in RenderResult.warnings: a
   * face that fell back to Helvetica often explains the error that followed.
   * A snapshot; empty when nothing was replaced.
   */
  readonly warnings: string[];
}

/** A string the program drew, as `Renderer.shownText()` lists it. */
export interface ShownString {
  /** The characters shown, as Unicode where the font maps them. */
  text: string;
  /** The font's `FontName`, cut to 128 bytes (`?` when it has none). */
  font: string;
  /** The em in device pixels. */
  size: number;
  /** The direction the text runs, degrees counterclockwise, in (-180, 180]. */
  angle: number;
  /** The line box, `[x0, y0, x1, y1]` in device pixels, y down. */
  box: [number, number, number, number];
  /** The exact box of the glyph outlines painted, or null where there are none. */
  ink: [number, number, number, number] | null;
}

/** The strings of one page and its size in device pixels. */
export interface ShownTextPage {
  width: number;
  height: number;
  strings: ShownString[];
}

/** What `Renderer.shownText()` returns; the file `pscat --text-json` writes. */
export interface ShownTextDocument extends ShownTextPage {
  /** One entry for each page `pageCount()` counts, the last being `strings` again. */
  pages: ShownTextPage[];
}

/** Anything with a 2D context to draw into: HTMLCanvasElement, OffscreenCanvas. */
export interface CanvasLike {
  width: number;
  height: number;
  getContext(kind: '2d'): { putImageData(data: ImageData, x: number, y: number): void } | null;
}

/** One interpreter in its own WebAssembly instance. */
export class Renderer {
  private constructor();
  /** Run a program to completion on a fresh page. Throws PostScriptError. */
  render(source: string | Uint8Array, options?: PageOptions): RenderResult;
  /** Queue a program on a fresh page, to drive with step(). */
  begin(source: string | Uint8Array, options?: PageOptions): void;
  /** Execute up to `budget` objects (default 5000). True while there is more work. Throws PostScriptError. */
  step(budget?: number): boolean;
  /** begin(), then one step(budget) per iteration, yielding the frame number. The last frame is the finished page. */
  frames(source: string | Uint8Array, options?: FrameOptions): Generator<number, void, undefined>;
  /** Page width in device pixels. */
  readonly width: number;
  /** Page height in device pixels. */
  readonly height: number;
  /** What the program has printed since begin(). */
  readonly output: string;
  /** Font substitution notes since begin(), as in RenderResult.warnings. */
  readonly warnings: string[];
  /**
   * Steps run since the cap was last armed: begin() under `maxSteps`, or the
   * start of the latest frame under `frameMaxSteps`. Counted only while a cap
   * is set (0 without one) and 0 before begin(). Readable after the run
   * finishes, after a PostScriptError and after a `limitexceeded` stop. It is
   * not clipped to the cap: a run can end over it by up to one slice of the
   * runtime's counting (less than 4096 steps; 1997 was seen for a cap of 1000).
   */
  readonly stepsUsed: number;
  /**
   * Set what the program's `usertime` and `realtime` read, in milliseconds,
   * from now on: one number for both. Both read 0 until this is called (the
   * module has no clock of its own), and `setClock(0)` puts that back. It
   * applies to the program in progress, so call it between `step()` calls (or
   * inside a `frames()` loop) to put `Date.now()` or a page's own animation
   * time into each frame, and to every program begun after it: it holds until
   * set again, and `begin()` does not reset it, unlike `maxSteps`. The clock
   * moves only when you call this, so a program that waits inside one
   * `step()` for the time to advance never sees it do so; bound it with
   * `maxSteps`. A fraction is cut off toward zero. Throws TypeError for a
   * non-number and RangeError for NaN, an infinity or a magnitude past
   * 2^53 - 1.
   */
  setClock(ms: number): void;
  /**
   * Record the text the program draws, from now on: off by default, held
   * across programs (`begin()` does not reset it, as with `setClock`), the
   * page's pixels, SVG and PDF the same on and off. Turning it off drops
   * what was recorded. Read it with `shownText()`.
   */
  setTextRecording(on: boolean): void;
  /**
   * The text the page drew. `strings` is the page in progress; `pages` has
   * one entry for each page `pageCount()` counts. Text clipped away, or off
   * the page, is not listed. The lists are empty until
   * `setTextRecording(true)`. `null` before any `begin()` or `render()`.
   */
  shownText(): ShownTextDocument | null;
  /**
   * Forget the page in progress's text without erasing the page, for a
   * program that draws again over it. Pages already emitted keep theirs.
   */
  clearShownText(): void;
  /** A copy of the page as RGBA bytes. */
  pixels(): Uint8ClampedArray;
  /** The page as width, height, RGBA data, output and warnings. */
  image(): RenderResult;
  /**
   * Pages the run holds now: those showpage/copypage emitted, plus the page
   * being drawn when it holds art (or is the only one). Works between step()
   * calls and after the run, whatever is recorded (pixels, SVG, PDF); equals
   * svgPages().length with { svg: true } and the PDF's page count with
   * { pdf: true }. 0 before begin().
   */
  pageCount(): number;
  /**
   * SVG page `page` (from 0): the bytes `pscat --svg` writes for the same
   * program, page size and dpi. Needs a program begun with { svg: true };
   * throws RangeError for a page the document does not have.
   */
  svg(page?: number): string;
  /** Every SVG page in order. Needs { svg: true }. */
  svgPages(): string[];
  /**
   * The whole document as one PDF: the bytes `pscat --pdf` writes for the
   * same program, page size and dpi. Needs { pdf: true }.
   */
  pdf(): Uint8Array;
  /** The page as an ImageData (needs a global ImageData: browsers, workers). */
  imageData(): ImageData;
  /** Draw the page into a canvas, resizing it to the page. */
  paintTo(canvas: CanvasLike): void;
  /**
   * Make a TrueType/OpenType font available to findfont, under `name`: the
   * font pack's file stem, e.g. 'EBGaramond-Regular' (/Garamond then finds it
   * too). The PostScript standard 35 are built in; other faces stand in until
   * added, and say so in `warnings`.
   */
  addFont(name: string, bytes: ArrayBuffer | ArrayBufferView): void;
  /**
   * Serve `bytes` (or a string, as UTF-8) to programs as the file `name`,
   * with no disk: `(name) run`, `(name) (r) file`, `readreals`, `status` and
   * `filenameforall` read it. A second call with the same name replaces it,
   * and the name wins over the built-in library of the same name. Files stay
   * for this renderer, across programs. Throws when the name is empty, has a
   * `..` part or starts with `%`, or a bound is passed (64 MiB a file, 4096
   * files, 512 MiB together).
   */
  addFile(name: string, bytes: string | ArrayBuffer | ArrayBufferView): void;
  /** Stop serving the file `name`. Returns whether it was registered. */
  removeFile(name: string): boolean;
}

/** Load the interpreter and return a Renderer. */
export function createRenderer(options?: RendererOptions): Promise<Renderer>;
