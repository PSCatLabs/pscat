//! Host integration: what an application that embeds the interpreter uses to
//! extend it and to exchange data with the programs it runs.
//!
//! The rest of the supported API runs a program and reads its pages. This
//! module is for a host that does more than that: an animation engine that
//! calls one procedure per frame, an editor that feeds a program live input,
//! a server that gives programs a few operators of its own. It has sixteen
//! parts, all methods on [`Interp`]:
//!
//! - **Operators.** [`Interp::register_operator`] adds an operator backed by
//!   a Rust closure. To a program it is an ordinary operator: `bind` resolves
//!   it, `type` says `operatortype`, and an error it returns names it as the
//!   offending command.
//! - **Values.** [`Value`] is a PostScript object as plain Rust data.
//!   [`Interp::pop_value`] and [`Interp::push_value`] move one across the
//!   operand stack, [`Interp::lookup`] and [`Interp::define_value`] read and
//!   write names, and the typed `pop_*`/`push_*` methods cover the common
//!   cases without building a [`Value`].
//! - **The current path.** [`Interp::current_path`] reads it in user space as
//!   [`PathSegment`]s and [`Interp::set_current_path`] replaces it, so a host
//!   operator can measure, resample or rewrite a path the program built.
//! - **Errors as data.** [`Interp::error_details`] gives an error's name,
//!   offending command and line as fields, with a backtrace of the
//!   procedures that were running.
//! - **Interruption.** [`Interp::set_interrupt`] gives the interpreter a flag
//!   another thread can raise to stop a running program with
//!   [`PsError::Interrupted`].
//! - **Host save and restore.** [`Interp::host_save`] and
//!   [`Interp::host_restore`] take and restore a VM save for the host's own
//!   checkpoints, and [`Interp::clear_dict_stack`] empties the dictionary
//!   stack: exempt from the step and time caps and the interrupt flag, and
//!   with no name looked up, so neither a spent budget nor a program that
//!   redefined `restore` can cut them short (#1736).
//! - **Virtual files.** [`Interp::add_virtual_file`] serves a named source
//!   from memory to `run`, `(name) (r) file` and `filenameforall`, so a program can load
//!   `components/foo.ps` where no disk (or no right to read it) exists.
//! - **A raster under the transformation.** [`Interp::draw_page`] paints a
//!   [`Page`](crate::Page) the host holds through the current transformation,
//!   clip, `setalpha` and `setblendmode`, as `image` paints a program's own
//!   samples.
//! - **A check for text in the wrong font mode.**
//!   [`Interp::set_utf8_text_check`] turns on the `[utf8-in-byte-font]` lint
//!   for a host that runs programs itself, and [`Interp::utf8_text_findings`]
//!   reads what it found, with the file and line.
//! - **Open transparency groups.** [`Interp::open_group_count`] says how many
//!   `begingroup`s are open on the page, by whatever route they were opened,
//!   and [`Interp::innermost_group_serial`] names the innermost one, so a host
//!   that composes its own layers with
//!   [`swap_canvas`](crate::Interp::swap_canvas) can tell when the canvas is
//!   not the page, and whether it is still the same group.
//! - **The clip's coverage.** [`Interp::clip_coverage`] reads how much of
//!   each device pixel the current clip leaves, without painting: `None`
//!   with nothing clipped, a [`PixelBox`] for an upright clip on whole
//!   pixels, or a [`ClipMask`] of per-pixel coverage, so a host that
//!   composites its own layers can keep them inside the clip they were
//!   drawn under.
//! - **Paint recording.** [`Interp::begin_paint_recording`] and
//!   [`Interp::end_paint_recording`] keep the fills, strokes and clips a
//!   procedure makes as a [`PaintRecording`], and [`Interp::replay_paint`]
//!   paints them again on a later frame under the clip in force then,
//!   without running the procedure: the same pixels as running it again,
//!   at the cost of rasterising alone.
//! - **The `gsave` depth.** [`Interp::gsave_depth`] reads how many graphics
//!   states are saved now, so a host that runs a caller's procedure can see
//!   how many levels it left open (or closed), `endgroup`'s truncation
//!   included.
//! - **The 16-bit fill shadow.** Fills and glyphs that blend with the canvas
//!   (translucent ones, Multiply, the anti-aliased edges of opaque ones, a
//!   group's composite) composite in 16 bits behind the 8-bit canvas, and
//!   [`swap_canvas`](crate::Interp::swap_canvas) drops that shadow, so painting
//!   after a swap rounds from the 8-bit pixels (up to a level off the same
//!   painting with no swap). [`Interp::drop_fill_shadow`] drops it on purpose,
//!   without the swap: no pixel changes, no limit is charged, and it acts on
//!   the canvas `swap_canvas` would exchange (the page below the outermost
//!   open group; nothing inside a `PaintProc` with no page group).
//! - **The clock.** [`Interp::set_clock_source`] chooses what `usertime` and
//!   `realtime` read: the wall clock (the default), one fixed value, or a
//!   closure of the host's, so a host does not register operators of those
//!   names to give a program its own time. See [`ClockSource`].
//! - **Redraw.** [`Interp::redraw`] runs a program's `/redraw` procedure once
//!   with named inputs the host sets, on a fresh page, and gives the page
//!   back; [`Interp::redraw_init`] runs its optional `/init` first. Any host
//!   with inputs and no timeline (a widget, a form, an editor preview) can
//!   draw the same program the same way. See "The `/redraw` convention"
//!   below.
//!
//! Like the rest of the crate API, all of it is Experimental
//! ([`docs/STABILITY.md`](https://github.com/PSCatLabs/pscat/blob/main/docs/STABILITY.md)):
//! it can change in any release.
//!
//! The canvas itself is reached through [`Page`](crate::Page):
//! [`Interp::swap_canvas`](crate::Interp::swap_canvas) exchanges the raster a
//! program paints on, and [`Page::premultiplied_rgba8`](crate::Page::premultiplied_rgba8)
//! reads its pixels without a copy.
//!
//! ```
//! use std::cell::Cell;
//! use std::rc::Rc;
//! use pscat::Interp;
//!
//! // A host clock the program reads with `now`.
//! let clock = Rc::new(Cell::new(0.0_f64));
//! let mut interp = Interp::with_page(100, 100).expect("valid page size");
//! let c = clock.clone();
//! interp.register_operator("now", move |i| {
//!     i.push_real(c.get());
//!     Ok(())
//! })?;
//! interp.run_str("/spin { now 90 mul } bind def")?;
//! clock.set(0.5);
//! interp.run_str("spin")?;
//! assert_eq!(interp.pop_f64()?, 45.0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # The `/redraw` convention
//!
//! A program that a host draws again and again with different inputs (a
//! gauge, a button, a form field) is written the same way for every host
//! (#1564). The guide is
//! [`docs/guides/interactive-programs.md`](https://github.com/PSCatLabs/pscat/blob/main/docs/guides/interactive-programs.md);
//! the contract, as the three methods keep it:
//!
//! - **Setup.** The host runs the program once ([`Interp::run_str`] or
//!   [`Interp::run_source`]). It defines `/redraw`, a procedure that takes
//!   no operands and leaves none, and may define `/init` and defaults for
//!   its inputs. Setup does not paint.
//! - **Inputs** are names in the program's dictionary, set by the host
//!   with [`Interp::define_value`] before every call:
//!   `redraw(&[("value", 0.7.into())])` defines `/value`. They are set
//!   after setup, so they override the program's own defaults, and they
//!   stay defined between calls.
//! - **`/init`**, if the program has one, is run by the host with
//!   [`Interp::redraw_init`] after the inputs' first values and before the
//!   first redraw. It runs as plain PostScript: what it defines stays, and
//!   it paints nothing. It is the place for work that does not depend on
//!   the inputs (loading a library, a font, a table).
//! - **One call is one job.** [`Interp::redraw`] sets the inputs, then
//!   resets the graphics state (`initgraphics`, which keeps the current font)
//!   and the page (`erasepage`), then runs `/redraw` between a `save` and a `restore`. So the program
//!   starts every call from the same page and graphics state, and what it
//!   did to VM, to the graphics state and to the `gsave` and dictionary
//!   stacks is undone afterwards: a counter it `def`s in `userdict`, an
//!   array it fills, a `gsave` or `begin` it forgets to close. The picture
//!   is a function of the inputs and of the state `/init` left, which is
//!   what a second call with the same inputs relies on. Leave the page as
//!   the picture; do not call `showpage` or `copypage` (a page they emit
//!   stays in [`pages`](Interp::pages), and a long-lived host adds one per
//!   call).
//! - **What a restore does not undo:** the pixels (the next call erases
//!   them), string contents (`restore` does not roll those back), the
//!   random-number state (`rand` carries on from one call to the next: a
//!   program that draws noise seeds itself with `srand` from its inputs),
//!   and anything outside the interpreter, such as a file it wrote.
//!   A library loaded with `run` (or a font made with `definefont`) inside
//!   `/redraw` is rolled back with the rest and so loaded again every
//!   call: do it in `/init`. `quit` in `/redraw` ends that call only.
//! - **Errors.** The call returns the program's [`PsError`], with the
//!   details from [`Interp::error_details`] as for any run. A missing
//!   procedure is `Undefined(name)` and a name that is not a procedure is
//!   `Typecheck`; a refused call (these, or an input that cannot be
//!   converted) changes nothing: no input is set and the page is not
//!   touched. Their [`Interp::error_details`] are the previous run's, since
//!   no program ran. After an error in the program the state is cleaned up
//!   as after a success (VM, graphics, `gsave` and dictionary stacks, the
//!   last put back as it was even if the program `end`ed more than it
//!   `begin`ed; the page keeps the partial picture), with one
//!   exception: the operands the failed job left stay on the operand
//!   stack, so a host can show them (`pscat --pstack-on-error` does); a
//!   host that retries calls [`Interp::clear_operands`] first. On success
//!   the operand stack is cut back to its depth before the call.
//! - **Limits and panics** are those of a run: each call has the step
//!   count and time of one `run_str`, and a panic comes back as
//!   [`PsError::Panicked`] and poisons the interpreter (see "Panics").
//!   The call is for the host between completed runs: not while a
//!   [`begin_source`](Interp::begin_source) program is part way through, and
//!   not from inside a host operator. Each call is a new program, so it
//!   replaces the diagnostics of the run before it (the last error's
//!   details, the lint traces).
//!
//! `pscat --call redraw --define value=0.7 --png out.png program.ps` is the
//! same sequence from the command line.
//!
//! # Hit regions
//!
//! A program names the shapes a person can point at while it paints, and
//! the host asks afterwards which names hold a point (#1565): a button, a
//! slider's knob, a stage of a diagram. `/ok hitregion` (or `/ok
//! eohitregion`, by the even-odd rule) keeps the current path, in device
//! space, as the region `ok`, and leaves the path for the `fill` that
//! usually follows. [`Interp::hit_regions_at`] gives the names of the
//! regions that hold a device point, topmost first. The regions belong to
//! the page: an erase clears them, so with the `/redraw` convention each
//! call's regions are that call's picture's. `pscat --hit X,Y` asks the
//! same from the command line. The guide's "Hit regions" section has an
//! example (`examples/buttons.ps`).
//!
//! # Shown text
//!
//! A host that has to say what a page shows (a screen reader, a test that
//! looks for a label, a hit target for a string) asks for the text a program
//! drew (#1563). [`Interp::set_text_recording`] turns recording on before the
//! program runs; [`Interp::shown_text`] then gives the strings of the current
//! page in drawing order, each a [`ShownText`] with its characters, font,
//! size and device-space box, for a raster render as for SVG and PDF. It is
//! off by default and then costs nothing a render could notice. The page
//! owns it as it owns its pixels and hit regions: an erase clears it, so
//! with the `/redraw` convention each call's text is that call's picture's.
//! A string no part of which reaches the page the clip leaves (#1652) is not
//! shown; each string has its direction ([`ShownText::angle`]) and the exact
//! box of its ink ([`ShownText::ink`]) beside its line box; and
//! [`Interp::shown_text_pages`] keeps the text of each page a multi-page
//! program emitted. [`Interp::shown_text_json`] and `pscat --text-json FILE`
//! write it all as JSON.
//!
//! # Panics
//!
//! A panic is a bug in pscat or in a host operator, never something a
//! program can cause on purpose; this is what an embedder may assume when
//! one happens (#1560), for instance a host that runs many programs in one
//! long-lived process.
//!
//! - **Contained at the run entries.** A panic inside
//!   [`run_str`](Interp::run_str), [`run_source`](Interp::run_source),
//!   [`begin_source`](Interp::begin_source) or [`step_n`](Interp::step_n),
//!   a host operator's included, does not unwind into the host: the call
//!   returns [`PsError::Panicked`] with the panic's message. The program
//!   cannot catch it with `stopped`.
//! - **That interpreter is poisoned.** [`Interp::poisoned`] says so, and
//!   each of those entries returns the same error from then on, running no
//!   PostScript. Its accessors (`captured_stdout`, `pages`,
//!   `canvas_premultiplied_rgba8`, `operand_count` and the rest) are
//!   memory-safe and hold no borrow, but what they read is wherever the
//!   panic left it, possibly half-updated across fields: useful for a
//!   report, not as a result, and an accessor that trips over that state
//!   panics into the host (accessors are not contained). Drop it to free
//!   what it holds (dropping it after a panic is supported and tested); it
//!   cannot be repaired.
//! - **Other interpreters are not affected,** on the same thread or not,
//!   before or after the poisoned one is dropped. What every interpreter on
//!   a thread shares, the name table, cannot be left half-updated by a
//!   panic; the process-wide locks pscat takes (the font catalog, warning
//!   and cache tables) recover from a panic that poisoned them; and per-run
//!   scratch state is restored as the panic unwinds.
//! - **Not contained elsewhere.** The constructors, the page and output
//!   readers ([`Interp::pages`](crate::Interp::pages),
//!   [`swap_canvas`](crate::Interp::swap_canvas),
//!   [`draw_page`](Interp::draw_page), the SVG and PDF writers, the hit
//!   region calls [`hit_regions_at`](Interp::hit_regions_at),
//!   [`hit_region_count`](Interp::hit_region_count) and
//!   [`clear_hit_regions`](Interp::clear_hit_regions), and the shown-text
//!   calls [`set_text_recording`](Interp::set_text_recording),
//!   [`shown_text`](Interp::shown_text), [`shown_text_count`](Interp::shown_text_count)
//!   and [`clear_shown_text`](Interp::clear_shown_text)) and the
//!   value methods here run no PostScript and are not wrapped: a panic in
//!   one unwinds into the host as usual. A host that must never unwind
//!   wraps those calls in its own `catch_unwind`, and treats that
//!   interpreter as poisoned itself.
//! - **Only where panics unwind.** Containment is `catch_unwind`, so it
//!   needs `panic = "unwind"` (Rust's default). In a build with
//!   `panic = "abort"`, pscat's browser build among them, a panic still
//!   ends the process.
//! - **The panic hook still runs.** The message is printed to stderr (or
//!   wherever the host's hook sends it) when the panic happens, before the
//!   error comes back.
//! - **A nested run does not catch.** A host operator that runs a program
//!   on its own interpreter from inside a run is inside the outer call: a
//!   panic there stops the outer run too, and the operator's code after
//!   the nested call does not run. An operator that catches that unwind
//!   itself still leaves the interpreter poisoned: the outer program stops
//!   as the operator returns, with a `Panicked` whose message says only
//!   that (the panic's own message is in the payload the operator caught).
//! - **A relayed `Panicked` poisons nothing here.** A host operator may
//!   return a [`PsError::Panicked`] it got from another interpreter; this
//!   one returns it but is not poisoned. [`Interp::poisoned`] is the test
//!   for which interpreter to drop.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use thiserror::Error;

use crate::error::PsError;
use crate::gfx::PathElement;
use crate::interp::Interp;
use crate::object::{Dict, Object, OpFn, Operator, Value as Raw};

/// The most operators one interpreter can have registered with
/// [`Interp::register_operator`].
pub const MAX_HOST_OPERATORS: usize = 256;

pub use crate::clock::{ClockKind, ClockSource};
pub use crate::virtual_files::{
    MAX_VIRTUAL_FILE_BYTES, MAX_VIRTUAL_FILES, MAX_VIRTUAL_NAME_BYTES, MAX_VIRTUAL_TOTAL_BYTES,
};

/// The largest raster (in pixels) [`Interp::draw_page`] embeds in SVG or PDF
/// output. PNG output paints the host's page in place and needs no copy, so
/// it has no such limit; the recorders keep a straight-alpha copy of the
/// pixels (and, for SVG, its PNG encoding), which this bounds.
pub const MAX_EMBEDDED_RASTER_PIXELS: usize = 16 << 20;

/// How [`Interp::draw_page`] reads a raster where it is scaled.
///
/// `Nearest` takes the pixel that contains each device pixel's centre, as
/// `image` does; it keeps hard pixel edges and is what a 1:1 placement
/// reproduces exactly. `Bilinear` blends the four nearest pixels, which is
/// what a rotated or enlarged layer of soft art wants. Both leave the edge of
/// the raster anti-aliased.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Sampling {
    /// The nearest pixel.
    #[default]
    Nearest,
    /// A bilinear blend of the four nearest pixels.
    Bilinear,
}

/// How deep [`Interp::pop_value`] and [`Interp::lookup`] follow nested arrays
/// and dictionaries before giving the rest back as [`Value::Other`]. A
/// structure that contains itself stops here too, and [`MAX_VALUE_NODES`]
/// bounds how much of it is copied on the way.
pub const MAX_VALUE_DEPTH: usize = 32;

/// The most a [`Value`] that [`Interp::pop_value`] or [`Interp::lookup`]
/// copies out may hold, counted in nodes: one for each array element and
/// dictionary entry, however deep, and one for each 32 bytes of a string.
/// It bounds the copy of a structure that holds itself more than once,
/// which within [`MAX_VALUE_DEPTH`] alone could be billions of nodes
/// (`/a 2 array def a 0 a put a 1 a put`). A larger value is `limitcheck`
/// from `pop_value`, and comes back whole as [`Value::Other`] from `lookup`.
/// The empty slots a dictionary keeps after `undef` count as steps, and past
/// 64 times this many in one copy it is a `limitcheck` too.
pub const MAX_VALUE_NODES: usize = 1 << 20;

/// How a dictionary key that is not a name or a string is spelled in a
/// [`Value::Dict`]: as `==` would, shortened past these bounds.
const KEY_LIMITS: crate::object::DumpLimits = crate::object::DumpLimits {
    max_depth: 4,
    max_elements: 16,
    max_string: 128,
    max_bytes: 256,
};

/// String bytes that count as one node.
const STRING_BYTES_PER_NODE: usize = 32;

/// Nodes copied between looks at the limits; also the work one step
/// stands for.
const NODES_PER_STEP: usize = 1024;

/// Empty dictionary slots passed over that cost as much as one node. A
/// dictionary keeps the table of its largest size after `undef`, and a copy
/// walks all of it, so the copy is charged for the empty slots too (#1422).
const SLOTS_PER_NODE: usize = 4;

/// The most empty dictionary slots one conversion may pass over. Slots count
/// as steps, which bound a run but not a copy made between runs, and a
/// dictionary that holds itself twice is copied again for every path to it
/// (up to [`MAX_VALUE_NODES`] nodes): each visit walks the whole retained
/// table. No one dictionary keeps anything near this many slots, so a copy
/// that reaches it is `limitcheck`, like one past the node cap.
const MAX_SCAN_SLOTS: usize = 64 * MAX_VALUE_NODES;

/// One conversion's running count, held to the interpreter's limits.
struct Walk<'a> {
    interp: &'a Interp,
    nodes: usize,
    /// Empty dictionary slots passed over; they count as steps, not nodes, so
    /// they never push a small dictionary past [`MAX_VALUE_NODES`].
    slots: usize,
}

impl Walk<'_> {
    /// Count `n` more nodes, about to take `bytes` of heap. Past the cap it
    /// is `limitcheck`; every [`NODES_PER_STEP`] nodes, and before a large
    /// allocation, the limits are looked at as a running operator's are
    /// (outside a run only the memory cap).
    fn take(&mut self, n: usize, bytes: usize) -> Result<(), PsError> {
        let before = self.nodes;
        self.nodes = self.nodes.saturating_add(n);
        if self.nodes > MAX_VALUE_NODES {
            return Err(PsError::Limitcheck);
        }
        if self.nodes / NODES_PER_STEP != before / NODES_PER_STEP || bytes >= 4096 {
            self.interp.host_look(self.steps(), bytes)?;
        }
        Ok(())
    }

    /// Count `n` empty slots about to be passed over, and look at the
    /// limits when they add up to another step.
    fn scan(&mut self, n: usize) -> Result<(), PsError> {
        let before = self.steps();
        self.slots = self.slots.saturating_add(n);
        if self.slots > MAX_SCAN_SLOTS {
            return Err(PsError::Limitcheck);
        }
        if self.steps() != before {
            self.interp.host_look(self.steps(), 0)?;
        }
        Ok(())
    }

    /// The steps the copy so far stands for.
    fn steps(&self) -> u64 {
        (self.nodes / NODES_PER_STEP + self.slots / (SLOTS_PER_NODE * NODES_PER_STEP)) as u64
    }
}

/// A host operator's closure. `Rc`, not `Box`: the call clones the handle so
/// the closure can borrow the interpreter mutably while it runs.
pub(crate) type HostOp = Rc<dyn Fn(&mut Interp) -> Result<(), PsError>>;

/// Why [`Interp::register_operator`] refused a registration.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum RegisterError {
    /// The interpreter already has [`MAX_HOST_OPERATORS`] host operators.
    #[error("too many host operators (the limit is {MAX_HOST_OPERATORS})")]
    TooMany,
    /// The name is empty, longer than 127 bytes, or has a character a
    /// PostScript name token cannot hold (white space or one of
    /// `()<>[]{}/%`), so no program could call it.
    #[error("'{0}' is not usable as an operator name")]
    BadName(String),
}

/// A PostScript object as plain Rust data, for moving values between a
/// program and its host.
///
/// Composite values are copied: a [`Value::Array`] is the array's elements at
/// the time it was read, and pushing one makes a new array. An object with no
/// plain-data form (a procedure, a file, a save object, an operator) comes
/// back as [`Value::Other`], which can be pushed again unchanged; so a host
/// operator can take a procedure as an operand and hand it back to the
/// program to run.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A real.
    Real(f64),
    /// A name, without its slash: `/Helvetica` is `Name("Helvetica")`.
    Name(String),
    /// A string's bytes. PostScript strings are bytes, not text.
    String(Vec<u8>),
    /// A literal array's elements.
    Array(Vec<Value>),
    /// A dictionary's entries. A name or string key is its text; any other
    /// key is the text `==` would print for it, shortened past a few hundred
    /// bytes (a long array key ends in `...`). The order is the
    /// interpreter's `forall` order, stable from run to run.
    Dict(Vec<(String, Value)>),
    /// Any other object, kept as it is.
    Other(Opaque),
}

/// An object [`Value`] has no plain-data form for: a procedure, a mark, a
/// file, a save object, a graphics state or an operator. It can be pushed
/// back with [`Interp::push_value`], into the interpreter it came from.
///
/// It belongs to that interpreter. Its host operators are slots of that
/// interpreter's registrations (a procedure `bind` resolved holds them
/// too), and a save object is one of its save levels, so in another
/// interpreter it would run that one's operators under this one's names, or
/// restore the wrong VM. [`Interp::push_value`] and
/// [`Interp::define_value`] refuse one from another interpreter with
/// `invalidaccess`. (An `Opaque` holds an `Rc`, so it cannot leave its
/// thread: interpreters on separate threads never meet this.)
#[derive(Clone)]
pub struct Opaque {
    obj: Object,
    /// The interpreter it came from ([`Interp`]'s `host_id`).
    owner: u64,
}

impl Opaque {
    /// The object's PostScript type name, as the `type` operator gives it
    /// (`arraytype` for a procedure, `filetype`, `marktype`, ...).
    pub fn type_name(&self) -> &'static str {
        self.obj.type_name()
    }

    /// Whether the object is a procedure (an executable array).
    pub fn is_procedure(&self) -> bool {
        self.obj.executable && matches!(self.obj.value, Raw::Array(_))
    }
}

/// A new interpreter's `host_id`: unique in the process, never reused.
pub(crate) fn next_interp_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl std::fmt::Debug for Opaque {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Opaque({})", self.type_name())
    }
}

impl Value {
    /// The number this value holds, an integer converted to a real; `None`
    /// for anything else.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Real(r) => Some(*r),
            _ => None,
        }
    }

    /// The integer this value holds; `None` for a real or anything else.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// The boolean this value holds.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The text of a name, or of a string that is valid UTF-8.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Name(n) => Some(n),
            Value::String(s) => std::str::from_utf8(s).ok(),
            _ => None,
        }
    }

    /// The elements of an array.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    /// An array of numbers as reals; `None` if this is not an array or an
    /// element is not a number.
    pub fn as_numbers(&self) -> Option<Vec<f64>> {
        self.as_array()?.iter().map(Value::as_f64).collect()
    }

    /// The value under `key` in a dictionary.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// `obj` as a `Value`, its whole copy counted in `walk`. The caller
    /// has counted `obj` itself; a container counts its members before it
    /// copies them, so nothing is allocated past the cap.
    fn from_object(obj: &Object, depth: usize, walk: &mut Walk<'_>) -> Result<Value, PsError> {
        use std::mem::size_of;
        Ok(match &obj.value {
            Raw::Null => Value::Null,
            Raw::Boolean(b) => Value::Bool(*b),
            Raw::Integer(i) => Value::Int(*i),
            Raw::Real(r) => Value::Real(*r),
            Raw::Name(n) if !obj.executable => {
                walk.take(n.len() / STRING_BYTES_PER_NODE, n.len())?;
                Value::Name(obj.text())
            }
            Raw::String(s) if !obj.executable => {
                walk.take(s.len() / STRING_BYTES_PER_NODE, s.len())?;
                Value::String(s.to_vec())
            }
            Raw::Array(a) if !obj.executable && depth < MAX_VALUE_DEPTH => {
                let len = a.len();
                walk.take(
                    len,
                    len.saturating_mul(size_of::<Value>() + size_of::<Object>()),
                )?;
                let items = a.snapshot();
                let mut out = Vec::with_capacity(items.len());
                for o in items.iter() {
                    out.push(Value::from_object(o, depth + 1, walk)?);
                }
                Value::Array(out)
            }
            Raw::Dict(d) if depth < MAX_VALUE_DEPTH => {
                let len = d.borrow().len();
                walk.take(
                    len,
                    len.saturating_mul(size_of::<(String, Value)>() + 2 * size_of::<Object>()),
                )?;
                // `pairs` walks every slot the tables retain, live or not.
                walk.scan(d.borrow().slot_overhead())?;
                // Copied out first: the borrow must end before a member
                // that is this dictionary is read.
                let pairs = d.borrow().pairs();
                let mut out = Vec::with_capacity(pairs.len());
                for (k, v) in &pairs {
                    out.push((
                        Value::key_text(k, walk)?,
                        Value::from_object(v, depth + 1, walk)?,
                    ));
                }
                Value::Dict(out)
            }
            _ => Value::Other(Opaque {
                obj: obj.clone(),
                owner: walk.interp.host_id,
            }),
        })
    }

    /// A dictionary key's text, counted in `walk` like a value: a name or
    /// string by its length, any other key spelled as `==` would, but
    /// within [`KEY_LIMITS`] (an array key can hold itself).
    fn key_text(k: &Object, walk: &mut Walk<'_>) -> Result<String, PsError> {
        let len = match &k.value {
            Raw::Name(n) => n.len(),
            Raw::String(s) => s.len(),
            _ => {
                walk.take(KEY_LIMITS.max_bytes / STRING_BYTES_PER_NODE, 0)?;
                return Ok(k.repr_bounded(&KEY_LIMITS));
            }
        };
        walk.take(len / STRING_BYTES_PER_NODE, len)?;
        Ok(k.text())
    }

    /// The value as an object of the interpreter `owner`; `invalidaccess`
    /// for an [`Opaque`] anywhere in it that came from another one.
    fn to_object(&self, owner: u64) -> Result<Object, PsError> {
        Ok(match self {
            Value::Null => Object::lit(Raw::Null),
            Value::Bool(b) => Object::bool(*b),
            Value::Int(i) => Object::int(*i),
            Value::Real(r) => Object::real(*r),
            Value::Name(n) => Object::name(n),
            Value::String(s) => Object::string(s.clone()),
            Value::Array(items) => Object::array(
                items
                    .iter()
                    .map(|v| v.to_object(owner))
                    .collect::<Result<_, _>>()?,
            ),
            Value::Dict(entries) => {
                let mut d = Dict::new();
                for (k, v) in entries {
                    d.put(k.as_str().into(), v.to_object(owner)?);
                }
                Object::lit(Raw::Dict(Rc::new(std::cell::RefCell::new(d))))
            }
            Value::Other(o) if o.owner == owner => o.obj.clone(),
            Value::Other(_) => return Err(PsError::InvalidAccess),
        })
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Real(v)
    }
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

impl From<&str> for Value {
    /// A string, not a name: [`Value::Name`] is spelled out.
    fn from(v: &str) -> Self {
        Value::String(v.as_bytes().to_vec())
    }
}

/// One segment of a path in user space: what `pathforall` would hand a
/// program, as data. Coordinates are in the user space that is current when
/// the path is read ([`Interp::current_path`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathSegment {
    /// `x y moveto`: start a new subpath.
    MoveTo(f64, f64),
    /// `x y lineto`.
    LineTo(f64, f64),
    /// `x1 y1 x2 y2 x3 y3 curveto`: a cubic Bézier to the last point.
    CurveTo(f64, f64, f64, f64, f64, f64),
    /// `closepath`.
    Close,
}

/// The current clip's coverage, from [`Interp::clip_coverage`]: how much of
/// each device pixel painting would reach, as the clip leaves it.
///
/// Coordinates are device pixels of the raster being painted, from its
/// top-left corner, in the layout of
/// [`canvas_premultiplied_rgba8`](crate::Interp::canvas_premultiplied_rgba8):
/// the canvas, or inside a pattern's `PaintProc` the pattern cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipCoverage {
    /// Every pixel inside the box is fully covered and every pixel outside
    /// it not at all: an upright clip on whole pixels. The box is empty
    /// (`x0 == x1`, `y0 == y1`, all 0) when the clip leaves nothing.
    Rect(PixelBox),
    /// Any other clip (curved, rotated, with a fractional edge, or several
    /// pieces): the coverage of every pixel.
    Mask(ClipMask),
}

/// A box of device pixels: columns `x0..x1` and rows `y0..y1`, half-open,
/// from the top-left corner. Empty when `x0 == x1` or `y0 == y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PixelBox {
    /// The first column inside the box.
    pub x0: u32,
    /// The first row inside the box.
    pub y0: u32,
    /// The column after the last one inside the box.
    pub x1: u32,
    /// The row after the last one inside the box.
    pub y1: u32,
}

impl PixelBox {
    /// Whether the box holds no pixel.
    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
}

/// The per-pixel coverage of a clip ([`ClipCoverage::Mask`]): one byte a
/// pixel, 0 (clipped away) to 255 (fully inside), row by row from the
/// top-left. Painting an opaque colour through the clip gives each pixel
/// exactly this alpha.
///
/// It shares the interpreter's own mask rather than copying it, so reading
/// it allocates nothing, and it may be kept: it stays the clip as it was
/// when read, whatever the program does next.
/// A kept one keeps those `width * height` bytes alive, and like the
/// interpreter it is not `Send`: a host that composites on another thread
/// copies [`data`](Self::data).
#[derive(Clone)]
pub struct ClipMask {
    mask: std::rc::Rc<tiny_skia::Mask>,
    bounds: PixelBox,
}

impl ClipMask {
    /// Width in pixels: the width of the raster the clip was made for.
    pub fn width(&self) -> u32 {
        self.mask.width()
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.mask.height()
    }

    /// The coverage, `width * height` bytes, row by row from the top-left.
    pub fn data(&self) -> &[u8] {
        self.mask.data()
    }

    /// The smallest box holding every pixel with any coverage: outside it
    /// every byte is 0, so a host can confine its work to it.
    pub fn bounds(&self) -> PixelBox {
        self.bounds
    }
}

impl std::fmt::Debug for ClipMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipMask")
            .field("width", &self.width())
            .field("height", &self.height())
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ClipMask {
    fn eq(&self, other: &Self) -> bool {
        self.bounds == other.bounds
            && self.width() == other.width()
            && self.height() == other.height()
            && self.data() == other.data()
    }
}

impl Eq for ClipMask {}

/// The device-space marks a procedure made, from
/// [`Interp::end_paint_recording`], for [`Interp::replay_paint`] to paint
/// again (#1738).
///
/// It holds each fill and stroke the procedure made (its device-space path
/// and the colour, alpha, blend and line parameters it was painted with)
/// and the clips the procedure set around them, as paths: no pixels. It is
/// the host's, not the program's: `restore` and a new page leave it alone,
/// and it is replayed on any later frame whose graphics state matches the
/// one it was recorded under ([`Interp::replay_paint`] says what must
/// match). A clone shares the marks. Not `Send`, like the interpreter.
#[derive(Clone)]
pub struct PaintRecording {
    rec: Rc<crate::gfx::paint_record::Recording>,
}

impl PaintRecording {
    /// How many marks (fills and strokes) the recording replays.
    pub fn mark_count(&self) -> usize {
        self.rec.mark_count()
    }

    /// The heap the recording holds, in bytes (charged against the memory
    /// limit when it was made).
    pub fn bytes(&self) -> usize {
        self.rec.bytes()
    }
}

impl std::fmt::Debug for PaintRecording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaintRecording")
            .field("marks", &self.mark_count())
            .field("bytes", &self.bytes())
            .finish()
    }
}

/// Why a paint recording could not be made or replayed.
#[derive(Clone, Debug, PartialEq, Error)]
#[non_exhaustive]
pub enum PaintRecordError {
    /// [`Interp::begin_paint_recording`] with a recording already open.
    #[error("a paint recording is already open")]
    AlreadyRecording,
    /// [`Interp::end_paint_recording`] with no recording open.
    #[error("no paint recording is open")]
    NotRecording,
    /// The procedure did something a replay cannot reproduce, or the
    /// recording could not begin; the reason says what. The procedure still
    /// painted normally: run it again instead of replaying.
    #[error("the paint cannot be recorded: {0}")]
    Unrecordable(&'static str),
    /// [`Interp::replay_paint`] found the graphics state differing from the
    /// one the recording was made under, in what is named; nothing was
    /// painted.
    #[error("the paint recording cannot be replayed here: {0} differs")]
    Mismatch(&'static str),
    /// A limit (steps, time, memory) or the interrupt flag stopped it, as
    /// for any operator.
    #[error(transparent)]
    Limit(PsError),
}

/// For a host operator that records or replays with `?`: a limit is that
/// error, anything else `rangecheck` (the typed error has the reason).
impl From<PaintRecordError> for PsError {
    fn from(e: PaintRecordError) -> PsError {
        match e {
            PaintRecordError::Limit(e) => e,
            _ => PsError::Rangecheck,
        }
    }
}

/// What is known about an error, field by field: the data
/// [`Interp::error_report`] formats into one line. From
/// [`Interp::error_details`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ErrorDetails {
    /// The PLRM error name ([`PsError::name`]): `undefined`, `typecheck`,
    /// `limitexceeded`, `interrupt`, ...
    pub name: &'static str,
    /// The offending command: the undefined name, or the operator or name
    /// being executed when the error happened. `None` when nothing had run.
    pub command: Option<String>,
    /// The 1-based line of the most recent token scanned from program text,
    /// when one is known. It is where execution was, which for an error
    /// inside a procedure is the line that called it, not the line that
    /// defined it.
    pub line: Option<usize>,
    /// The `run` file `line` is in; `None` for a line of the main program.
    pub file: Option<String>,
    /// Which limit was passed, for a limit error.
    pub limit: Option<crate::Limit>,
    /// A syntax error's detail message.
    pub detail: Option<String>,
    /// For a limit error: the program had run to its end when the limit
    /// was read (#1736). Every object ran, and the step count or the heap
    /// it finished with is over its cap, which is still reported (the step
    /// count is exact, whatever the slicing). The time cap and the
    /// interrupt flag stop work still to do, so a program known to have
    /// finished never fails for them, and this is never set with them.
    ///
    /// `true` is a promise; `false` is not its opposite. It is `false` for
    /// every other error and for a limit that stopped the program part
    /// way, and also when the end could not be told without running
    /// something more: a slice that ended on the last object while a loop,
    /// a `stopped` context, a `run` file or a filter was still on the
    /// execution stack is reported as before, as stopped.
    pub completed: bool,
    /// The procedures that were running, innermost first: where in the
    /// program's own code the error happened. Empty for an error at the top
    /// level of the program text, which `line` locates. At most
    /// [`MAX_TRACE_FRAMES`] frames, the innermost ones.
    pub backtrace: Vec<TraceFrame>,
}

/// The most frames [`ErrorDetails::backtrace`] holds.
pub const MAX_TRACE_FRAMES: usize = 16;

/// One procedure that was running when an error happened.
///
/// A frame locates the error in the procedure itself: the element that was
/// running, shown among its neighbours, and, when the procedure was written
/// in program text, the `line` and `file` of that element.
///
/// A procedure is on the execution stack only until it issues its last
/// element (that is what makes tail calls free), so a procedure whose
/// *last* element made the failing call is not in the trace: the frames
/// are the procedures that still had something left to do.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TraceFrame {
    /// The name the procedure is defined under in a dictionary on the
    /// dictionary stack; `None` for a procedure with no name of its own (a
    /// loop body, a procedure passed as an operand).
    pub procedure: Option<String>,
    /// The index, in the procedure's body, of the element that was running.
    pub element: usize,
    /// That element between `>>>` and `<<<`, with up to five elements
    /// before it and three after, as `==` would print them (long values
    /// shortened): `0 0 moveto >>> show <<< grestore`. A leading or
    /// trailing `...` means the body goes on.
    pub excerpt: String,
    /// The 1-based line of the element that was running, where it was
    /// written: in the main program or in a `run` file. `None` when the
    /// procedure has no source line: it was made at run time (`array`,
    /// `copy`, `astore`, `aload`), came from an executable string, a `token`
    /// or an `eexec` stream (whose lines are not the program's), was read by
    /// an earlier program that had no name (see `file`), or the interpreter
    /// holds too many procedures to keep every position. `bind`, `cvx`,
    /// `cvlit` and `getinterval` keep the line; an element changed with `put`
    /// keeps the line of the token it replaced; a procedure written into with
    /// `copy`, `astore` or `putinterval` has none. Unlike
    /// [`ErrorDetails::line`], which is where execution was, this is where
    /// the procedure is *written*.
    pub line: Option<usize>,
    /// The file `line` is in: the name a `run` file was run under, or the
    /// name the host gave the main program with
    /// [`Interp::set_main_file_name`] while the procedure was read. `None`
    /// for the main program of the run that failed when no name was set, so
    /// a host that runs several programs on one interpreter (a library
    /// loaded by one, called from the next) names the one that defines
    /// procedures before running it, then clears the name:
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.set_main_file_name(Some("scene.ps"));
    /// interp.run_str("/label {\n  10 20 moveto\n  show\n} def")?;
    /// interp.set_main_file_name(None);
    /// let err = interp.run_str("1 label").unwrap_err();
    /// let frame = &interp.error_details(&err).backtrace[0];
    /// assert_eq!((frame.file.as_deref(), frame.line), (Some("scene.ps"), Some(3)));
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub file: Option<String>,
}

/// Names leaked for [`Operator::name`], which is `&'static str`. Each
/// distinct name is leaked once per process, however many interpreters
/// register it.
fn static_name(name: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut names = NAMES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(s) = names.get(name) {
        return s;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    names.insert(name.to_string(), leaked);
    leaked
}

/// Operator `N`'s entry point. An [`Operator`] is a plain function pointer
/// (the step loop calls it with no indirection through a closure), so each
/// host slot gets its own monomorphized function that looks its closure up.
fn trampoline<const N: usize>(interp: &mut Interp) -> Result<(), PsError> {
    let op = interp
        .host_ops
        .get(N)
        .cloned()
        .ok_or_else(|| PsError::Undefined(format!("host operator {N}")))?;
    let result = op(interp);
    // The operator caught a panic in a nested run itself (#1560): stop
    // here, uncatchably, not at the end of the slice.
    if let Some(message) = &interp.poisoned {
        return Err(PsError::Panicked(message.clone()));
    }
    result
}

macro_rules! trampoline_row {
    ($b:literal) => {
        [
            trampoline::<{ $b * 16 }> as OpFn,
            trampoline::<{ $b * 16 + 1 }>,
            trampoline::<{ $b * 16 + 2 }>,
            trampoline::<{ $b * 16 + 3 }>,
            trampoline::<{ $b * 16 + 4 }>,
            trampoline::<{ $b * 16 + 5 }>,
            trampoline::<{ $b * 16 + 6 }>,
            trampoline::<{ $b * 16 + 7 }>,
            trampoline::<{ $b * 16 + 8 }>,
            trampoline::<{ $b * 16 + 9 }>,
            trampoline::<{ $b * 16 + 10 }>,
            trampoline::<{ $b * 16 + 11 }>,
            trampoline::<{ $b * 16 + 12 }>,
            trampoline::<{ $b * 16 + 13 }>,
            trampoline::<{ $b * 16 + 14 }>,
            trampoline::<{ $b * 16 + 15 }>,
        ]
    };
}

static TRAMPOLINES: [[OpFn; 16]; MAX_HOST_OPERATORS / 16] = [
    trampoline_row!(0),
    trampoline_row!(1),
    trampoline_row!(2),
    trampoline_row!(3),
    trampoline_row!(4),
    trampoline_row!(5),
    trampoline_row!(6),
    trampoline_row!(7),
    trampoline_row!(8),
    trampoline_row!(9),
    trampoline_row!(10),
    trampoline_row!(11),
    trampoline_row!(12),
    trampoline_row!(13),
    trampoline_row!(14),
    trampoline_row!(15),
];

fn usable_operator_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 127
        && !name
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b == 0 || b"()<>[]{}/%".contains(&b))
}

impl Interp {
    /// Add an operator that runs `op`, a Rust closure, under `name` in
    /// systemdict. A program calls it like any built-in operator. The
    /// closure takes its operands from the interpreter with the `pop_*`
    /// methods and leaves its results with the `push_*` ones; if it returns
    /// an error, the operand stack goes back to what it was before the call
    /// and the error names the operator as its offending command, as for a
    /// built-in.
    ///
    /// Registering a name a second time replaces the closure in place:
    /// procedures already bound to the operator call the new one.
    /// Registering the name of a built-in operator replaces the built-in in
    /// systemdict for everything looked up from then on (a procedure that
    /// `bind` already resolved keeps the built-in), which is how a host
    /// takes over, say, `showpage`.
    ///
    /// The closure may capture state, typically an `Rc` the host also
    /// holds. It must not run a program on the interpreter it is given
    /// ([`run_str`](Self::run_str) from inside an operator is not
    /// supported); to have the program run something, push it and let the
    /// program `exec` it.
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.register_operator("hypot", |i| {
    ///     let (y, x) = (i.pop_f64()?, i.pop_f64()?);
    ///     i.push_real(x.hypot(y));
    ///     Ok(())
    /// })?;
    /// interp.run_str("/h { 3 4 hypot } bind def h")?;
    /// assert_eq!(interp.pop_f64()?, 5.0);
    /// // An error is the operator's own, and leaves the operands in place.
    /// let err = interp.run_str("(three) 4 hypot").unwrap_err();
    /// assert_eq!(interp.error_details(&err).command.as_deref(), Some("hypot"));
    /// assert_eq!(interp.operand_count(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn register_operator<F>(&mut self, name: &str, op: F) -> Result<(), RegisterError>
    where
        F: Fn(&mut Interp) -> Result<(), PsError> + 'static,
    {
        if !usable_operator_name(name) {
            return Err(RegisterError::BadName(name.to_string()));
        }
        let name = static_name(name);
        let slot = match self.host_op_names.iter().position(|n| *n == name) {
            Some(slot) => {
                self.host_ops[slot] = Rc::new(op);
                slot
            }
            None => {
                if self.host_ops.len() >= MAX_HOST_OPERATORS {
                    return Err(RegisterError::TooMany);
                }
                self.host_ops.push(Rc::new(op));
                self.host_op_names.push(name);
                self.host_ops.len() - 1
            }
        };
        let func = TRAMPOLINES[slot / 16][slot % 16];
        self.systemdict().borrow_mut().put(
            name.into(),
            Object::exec(Raw::Operator(Operator { name, func })),
        );
        Ok(())
    }

    /// How many objects are on the operand stack.
    pub fn operand_count(&self) -> usize {
        self.ostack.len()
    }

    /// Empty the operand stack, as `clear` does.
    ///
    /// Inside a host operator the caller's operands go the way of any other
    /// pop: if the operator then fails, they are put back, as the
    /// registration promises. From the host between runs, and in an
    /// operator that succeeds, the stack is simply empty afterwards.
    pub fn clear_operands(&mut self) {
        // Outside an operator (`op_low` is 0) nothing is recorded, so this
        // is `clear`; inside one, each pop below the operator's own pushes
        // goes to the operand ledger.
        if self.op_low == 0 {
            self.ostack.clear();
        } else {
            while self.pop().is_ok() {}
        }
    }

    /// Pop the top operand as a [`Value`]. `stackunderflow` if the stack is
    /// empty.
    ///
    /// ```
    /// use pscat::host::Value;
    /// let mut interp = pscat::Interp::new();
    /// interp.run_str("<< /Size [640 360] /Title (Dawn) /Loop true >>")?;
    /// let config = interp.pop_value()?;
    /// assert_eq!(config.get("Size").and_then(Value::as_numbers), Some(vec![640.0, 360.0]));
    /// assert_eq!(config.get("Title").and_then(Value::as_text), Some("Dawn"));
    /// assert_eq!(config.get("Loop").and_then(Value::as_bool), Some(true));
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    ///
    /// The copy is bounded by [`MAX_VALUE_NODES`] (`limitcheck` past it) and,
    /// from inside a host operator, counted against the running program's
    /// limits and the interrupt flag like any long operator
    /// ([`check_limits`](Self::check_limits)). On an error the operand is
    /// left where it was.
    pub fn pop_value(&mut self) -> Result<Value, PsError> {
        let obj = self.ostack.last().cloned().ok_or(PsError::StackUnderflow)?;
        let (value, steps) = self.value_of(&obj);
        match value {
            Ok(value) => {
                self.charge_host_steps(steps)?;
                self.pop()?;
                Ok(value)
            }
            Err(e) => {
                // The work up to the refusal is charged too; the refusal is
                // what is reported (a step cap it passes is seen next look).
                let _ = self.charge_host_steps(steps);
                Err(e)
            }
        }
    }

    /// `obj` copied out as a [`Value`], and the steps the copy stood for,
    /// whether it finished or was refused part way.
    fn value_of(&self, obj: &Object) -> (Result<Value, PsError>, u64) {
        let mut walk = Walk {
            interp: self,
            nodes: 0,
            slots: 0,
        };
        let value = walk
            .take(1, 0)
            .and_then(|()| Value::from_object(obj, 0, &mut walk));
        (value, walk.steps())
    }

    /// Push a [`Value`] onto the operand stack. An array or dictionary is a
    /// new object each time. `invalidaccess`, and nothing pushed, if the
    /// value holds a [`Value::Other`] from another interpreter (see
    /// [`Opaque`]).
    pub fn push_value(&mut self, value: &Value) -> Result<(), PsError> {
        let obj = value.to_object(self.host_id)?;
        self.ostack.push(obj);
        Ok(())
    }

    /// Push an integer.
    pub fn push_int(&mut self, v: i64) {
        self.ostack.push(Object::int(v));
    }

    /// Push a real.
    pub fn push_real(&mut self, v: f64) {
        self.ostack.push(Object::real(v));
    }

    /// Push a boolean.
    pub fn push_bool(&mut self, v: bool) {
        self.ostack.push(Object::bool(v));
    }

    /// Push a literal name: `push_name("butt")` pushes `/butt`.
    pub fn push_name(&mut self, name: &str) {
        self.ostack.push(Object::name(name));
    }

    /// Push a new string holding `bytes`.
    pub fn push_string(&mut self, bytes: &[u8]) {
        self.ostack.push(Object::string(bytes.to_vec()));
    }

    /// Push a new array of reals.
    pub fn push_numbers(&mut self, values: &[f64]) {
        self.ostack.push(Object::array(
            values.iter().map(|v| Object::real(*v)).collect(),
        ));
    }

    /// Pop a boolean; `typecheck` for anything else.
    pub fn pop_bool(&mut self) -> Result<bool, PsError> {
        match self.ostack.last().map(|o| &o.value) {
            None => Err(PsError::StackUnderflow),
            Some(Raw::Boolean(_)) => match self.pop()?.value {
                Raw::Boolean(b) => Ok(b),
                _ => Err(PsError::Typecheck),
            },
            Some(_) => Err(PsError::Typecheck),
        }
    }

    /// Pop a string and return its bytes; `typecheck` for anything else.
    pub fn pop_string(&mut self) -> Result<Vec<u8>, PsError> {
        match self.ostack.last().map(|o| &o.value) {
            None => Err(PsError::StackUnderflow),
            Some(Raw::String(_)) => match self.pop()?.value {
                Raw::String(s) => Ok(s.to_vec()),
                _ => Err(PsError::Typecheck),
            },
            Some(_) => Err(PsError::Typecheck),
        }
    }

    /// Pop a name and return its text, without the slash; `typecheck` for
    /// anything else.
    pub fn pop_name(&mut self) -> Result<String, PsError> {
        match self.ostack.last().map(|o| &o.value) {
            None => Err(PsError::StackUnderflow),
            Some(Raw::Name(_)) => Ok(self.pop()?.text()),
            Some(_) => Err(PsError::Typecheck),
        }
    }

    /// Pop an array of numbers as reals; `typecheck` if the operand is not
    /// an array or an element is not a number.
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.run_str("[1 2.5 3]")?;
    /// assert_eq!(interp.pop_numbers()?, vec![1.0, 2.5, 3.0]);
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn pop_numbers(&mut self) -> Result<Vec<f64>, PsError> {
        let nums: Option<Vec<f64>> = match self.ostack.last().map(|o| &o.value) {
            None => return Err(PsError::StackUnderflow),
            Some(Raw::Array(a)) => a
                .snapshot()
                .iter()
                .map(|o| o.num().map(|n| n.to_f64()))
                .collect(),
            Some(_) => None,
        };
        let nums = nums.ok_or(PsError::Typecheck)?;
        self.pop()?;
        Ok(nums)
    }

    /// The value `name` has on the dictionary stack, as `load` would find
    /// it; `None` if it is not defined. A value [`pop_value`](Self::pop_value)
    /// would refuse (one past [`MAX_VALUE_NODES`], or whose copy a running
    /// program's limits stop) comes back whole as [`Value::Other`]. From
    /// inside a host operator the copy counts against the step cap as
    /// `pop_value`'s does, charged at the program's next look at its limits
    /// (the next [`check_limits`](Self::check_limits), or the end of the
    /// slice) rather than at once; between runs it is free.
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.run_str("/speed 2.5 def")?;
    /// assert_eq!(interp.lookup("speed").and_then(|v| v.as_f64()), Some(2.5));
    /// assert!(interp.lookup("nosuchname").is_none());
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn lookup(&self, name: &str) -> Option<Value> {
        self.load(name).map(|o| {
            let (value, steps) = self.value_of(&o);
            // `&self`: the copy, finished or refused, is charged at the
            // program's next look at its limits, as `pop_value` charges at
            // once. Between runs a copy is free.
            if self.running() {
                let pending = &self.host_steps_pending;
                pending.set(pending.get().saturating_add(steps));
            }
            value.unwrap_or_else(|_| {
                Value::Other(Opaque {
                    obj: o.clone(),
                    owner: self.host_id,
                })
            })
        })
    }

    /// Define `name` as `value` in the current dictionary (userdict unless
    /// the program left another one open), as `def` would. `invalidaccess`,
    /// and nothing defined, if the value holds a [`Value::Other`] from
    /// another interpreter (see [`Opaque`]).
    ///
    /// ```
    /// use pscat::host::Value;
    /// let mut interp = pscat::Interp::new();
    /// interp.define_value("palette", &Value::Array(vec![0.1.into(), 0.5.into()]))?;
    /// interp.run_str("palette 1 get")?;
    /// assert_eq!(interp.pop_f64()?, 0.5);
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn define_value(&mut self, name: &str, value: &Value) -> Result<(), PsError> {
        let obj = value.to_object(self.host_id)?;
        self.define(name, obj);
        Ok(())
    }

    /// The current path in user space, segment by segment, in the order it
    /// was built. Empty when there is no current path. `undefinedresult` if
    /// the current transformation cannot be inverted (`0 0 scale`).
    ///
    /// The interpreter keeps paths in device space, in single precision, so
    /// a coordinate comes back within a small fraction of a device pixel of
    /// what the program wrote, not bit for bit.
    ///
    /// ```
    /// use pscat::host::PathSegment;
    /// let mut interp = pscat::Interp::new();
    /// interp.run_str("2 2 scale 10 10 moveto 30 10 lineto closepath")?;
    /// let path = interp.current_path()?;
    /// assert_eq!(path.len(), 3);
    /// assert_eq!(path[1], PathSegment::LineTo(30.0, 10.0));
    /// assert_eq!(path[2], PathSegment::Close);
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn current_path(&self) -> Result<Vec<PathSegment>, PsError> {
        let gfx = self.gfx();
        let elements = gfx.state().path.elements();
        if elements.is_empty() {
            return Ok(Vec::new());
        }
        // A singular matrix has no inverse; one so close to singular that
        // the inverse overflows is no more usable.
        let inv = gfx
            .ctm()
            .invert()
            .filter(|m| {
                [m.sx, m.kx, m.ky, m.sy, m.tx, m.ty]
                    .iter()
                    .all(|v| v.is_finite())
            })
            .ok_or(PsError::UndefinedResult)?;
        let user = |p: crate::gfx::DevPoint| {
            let (x, y) = (f64::from(p.x), f64::from(p.y));
            (
                f64::from(inv.sx) * x + f64::from(inv.kx) * y + f64::from(inv.tx),
                f64::from(inv.ky) * x + f64::from(inv.sy) * y + f64::from(inv.ty),
            )
        };
        Ok(elements
            .into_iter()
            .map(|e| match e {
                PathElement::Move(p) => {
                    let (x, y) = user(p);
                    PathSegment::MoveTo(x, y)
                }
                PathElement::Line(p) => {
                    let (x, y) = user(p);
                    PathSegment::LineTo(x, y)
                }
                PathElement::Curve(c1, c2, p) => {
                    let ((x1, y1), (x2, y2), (x3, y3)) = (user(c1), user(c2), user(p));
                    PathSegment::CurveTo(x1, y1, x2, y2, x3, y3)
                }
                PathElement::Close => PathSegment::Close,
            })
            .collect())
    }

    /// Replace the current path with `segments`, given in the current user
    /// space, as `newpath` followed by the matching path operators would.
    /// `nocurrentpoint` if a subpath does not start with a
    /// [`PathSegment::MoveTo`]; the path is then left empty.
    ///
    /// ```
    /// use pscat::host::PathSegment::{Close, LineTo, MoveTo};
    /// let mut interp = pscat::Interp::with_page(20, 20).expect("valid page size");
    /// interp.set_current_path(&[
    ///     MoveTo(0.0, 0.0), LineTo(20.0, 0.0), LineTo(20.0, 20.0), LineTo(0.0, 20.0), Close,
    /// ])?;
    /// interp.run_str("1 0 0 setrgbcolor fill")?;
    /// assert_eq!(&interp.pages()[0].rgba8()[..4], &[255, 0, 0, 255]);
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn set_current_path(&mut self, segments: &[PathSegment]) -> Result<(), PsError> {
        let gfx = self.gfx_mut();
        gfx.newpath();
        let built = segments.iter().try_for_each(|s| match *s {
            PathSegment::MoveTo(x, y) => {
                gfx.moveto(x, y);
                Ok(())
            }
            PathSegment::LineTo(x, y) => gfx.lineto(x, y),
            PathSegment::CurveTo(x1, y1, x2, y2, x3, y3) => gfx.curveto(x1, y1, x2, y2, x3, y3),
            PathSegment::Close => {
                gfx.closepath();
                Ok(())
            }
        });
        if built.is_err() {
            gfx.newpath();
        }
        built
    }

    /// The current clip's coverage, read from the graphics state without
    /// painting: `None` when the clip leaves every pixel fully covered (no
    /// clip, as after `initclip`, or one the size of the page or larger);
    /// [`ClipCoverage::Rect`] for an upright clip on whole pixels;
    /// [`ClipCoverage::Mask`] for any other. Under `nulldevice` nothing
    /// paints, and the coverage is an empty box.
    ///
    /// It is the coverage painting uses, not a second rendering of the clip
    /// path: what the pixels come to decides the variant, so a curved clip
    /// whose soft edge happens to fall on whole pixels is a `Rect`, and a box
    /// with one fractional edge is a `Mask`. Painting an opaque colour over
    /// the whole page through the clip gives each pixel exactly the coverage
    /// as its alpha.
    ///
    /// The first read of a clip scans its mask once (about one pass over the
    /// canvas's pixels, a byte each) and remembers the answer, so reading the
    /// same clip again, after a `gsave` or on a later call, costs nothing. No
    /// limit is charged and nothing is allocated.
    ///
    /// ```
    /// use pscat::host::{ClipCoverage, PixelBox};
    /// let mut interp = pscat::Interp::with_page(100, 50).expect("valid page size");
    /// assert_eq!(interp.clip_coverage(), None);
    /// interp.run_str("10 10 30 20 rectclip")?;
    /// // Device rows run down from the top: y 10..30 in user space is rows 20..40.
    /// let b = PixelBox { x0: 10, y0: 20, x1: 40, y1: 40 };
    /// assert_eq!(interp.clip_coverage(), Some(ClipCoverage::Rect(b)));
    /// interp.run_str("initclip newpath 50 25 20 0 360 arc clip")?;
    /// let Some(ClipCoverage::Mask(m)) = interp.clip_coverage() else { panic!("a circle") };
    /// assert_eq!((m.width(), m.height()), interp.canvas_size());
    /// assert_eq!(m.data()[25 * 100 + 50], 255); // the middle is inside
    /// assert_eq!(m.data()[0], 0); // a corner is not
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn clip_coverage(&self) -> Option<ClipCoverage> {
        use crate::gfx::ClipRead;
        let pixel_box = |[x0, y0, x1, y1]: [u32; 4]| PixelBox { x0, y0, x1, y1 };
        match self.gfx().clip_read()? {
            ClipRead::Full => None,
            ClipRead::Rect(b) => Some(ClipCoverage::Rect(pixel_box(b))),
            ClipRead::Partial(b, mask) => Some(ClipCoverage::Mask(ClipMask {
                mask,
                bounds: pixel_box(b),
            })),
        }
    }

    /// Start recording the device-space paint the program makes from now
    /// on (#1738): every `fill`, `eofill`, `rectfill`, `stroke` and
    /// `rectstroke`, and the clips set around them, until
    /// [`end_paint_recording`](Self::end_paint_recording). Painting goes on
    /// as usual; the marks are also kept, so a later frame can
    /// [`replay_paint`](Self::replay_paint) them instead of running the
    /// procedure again.
    ///
    /// The graphics state in force now is the recording's *base*: a replay
    /// needs the same state again, except the clip. Refused with a
    /// recording already open, with SVG or PDF output on (the recording is
    /// raster only), or inside a pattern's `PaintProc`. Its copy of the
    /// state is held to the memory limit.
    ///
    /// A host usually gives a program the pair as two operators of its own
    /// (the names are the host's to choose):
    ///
    /// ```
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    /// use pscat::Interp;
    /// use pscat::host::PaintRecording;
    ///
    /// let mut interp = Interp::with_page(100, 100).expect("valid page size");
    /// let kept: Rc<RefCell<Option<PaintRecording>>> = Rc::default();
    /// interp.register_operator("beginrec", |i| Ok(i.begin_paint_recording()?))?;
    /// let k = kept.clone();
    /// interp.register_operator("endrec", move |i| {
    ///     *k.borrow_mut() = Some(i.end_paint_recording()?);
    ///     Ok(())
    /// })?;
    /// let k = kept.clone();
    /// interp.register_operator("replayrec", move |i| {
    ///     let rec = k.borrow().clone().ok_or(pscat::PsError::Undefined("replayrec".into()))?;
    ///     Ok(i.replay_paint(&rec)?)
    /// })?;
    /// interp.run_str("/mark { gsave 0.2 0.4 0.8 setrgbcolor 50 50 30 0 360 arc fill grestore } def")?;
    /// // Frame 1: draw and record. Frame 2: replay under a narrower clip.
    /// interp.run_str("beginrec mark endrec")?;
    /// let erase = "gsave 1 setgray clippath fill grestore";
    /// interp.run_str(&format!("{erase} gsave 0 0 50 100 rectclip newpath replayrec grestore"))?;
    /// let replayed = interp.canvas_premultiplied_rgba8().to_vec();
    /// interp.run_str(&format!("{erase} gsave 0 0 50 100 rectclip newpath mark grestore"))?;
    /// assert_eq!(replayed, interp.canvas_premultiplied_rgba8());
    /// assert_eq!(kept.borrow().as_ref().map(|r| r.mark_count()), Some(1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn begin_paint_recording(&mut self) -> Result<(), PaintRecordError> {
        // Contained like a run, so this interpreter's own memory meter counts
        // the copy (`max_interp_memory`) and a panic poisons only it.
        let done = self.contained(|me| {
            let probe = me.paint_record_probe();
            Ok(me.gfx_mut().begin_recording(&probe))
        });
        done.unwrap_or_else(|e| Err(PaintRecordError::Limit(e)))
    }

    /// Close the recording [`begin_paint_recording`](Self::begin_paint_recording)
    /// opened and return what it holds. No recording is open afterwards,
    /// whatever the result.
    ///
    /// [`PaintRecordError::Unrecordable`] says why the paint cannot be
    /// replayed faithfully; the procedure painted normally all the same, so
    /// the host simply runs it again next time. A recording is refused when
    /// the procedure, between the two calls:
    ///
    /// - painted anything but fills and strokes: text (a Type 3 glyph's own
    ///   fills included), an image (`kernelimage` included), `shfill`, a
    ///   pattern colour, a host raster;
    /// - set the clip to anything but the base clip plus clips of its own:
    ///   `initclip`, a `cliprestore` of an entry saved before the recording,
    ///   or a `grestore`, `restore`, `setgstate` or `initgraphics` that put
    ///   back a graphics state from before it;
    /// - read the clip (`clippath`, or `.sameclip` against an older gstate),
    ///   so that its marks may depend on it;
    /// - changed the page device, began or ended a transparency group, ran
    ///   `showpage`, `copypage` or `erasepage`, or tagged a `hitregion`;
    /// - left the graphics state other than it found it, its `clipsave`
    ///   entries included (wrap the procedure in `gsave` ... `grestore`).
    pub fn end_paint_recording(&mut self) -> Result<PaintRecording, PaintRecordError> {
        let rec = self.gfx_mut().end_recording()?;
        Ok(PaintRecording { rec: Rc::new(rec) })
    }

    /// Paint `recording` again under the clip in force now: the same pixels
    /// as running the recorded procedure again here, under the same or any
    /// other clip, without running it. Each mark goes through the
    /// rasteriser the program's own `fill` and `stroke` use, with the
    /// procedure's clips intersected onto the clip in force in the order it
    /// set them; nothing else in the graphics state changes.
    ///
    /// The graphics state in force must match the recording's base in
    /// everything a fill or stroke paints with (else
    /// [`PaintRecordError::Mismatch`], naming the first difference, and
    /// nothing is painted): the CTM, the colour, the colour space's kind (and,
    /// if the procedure read it with `setcolor`, `currentcolor` or
    /// `currentcolorspace`, the very same space), whether the colour marks at
    /// all (a Separation `/None`), black generation and undercolor removal if
    /// the procedure ran `currentcmykcolor`, alpha,
    /// blend mode, the transfer function (the same object), line width, cap,
    /// join, miter limit, dash, stroke adjustment, overprint, flatness,
    /// smoothness, the current path (usually none: `newpath` before both),
    /// the current font if the procedure read it (`charpath`, `stringwidth`,
    /// `currentfont`: then the very same font dictionary), and the page
    /// device (size and CMYK model); and SVG or PDF output must be off. The
    /// clip may differ: that is the point. Under `nulldevice` nothing is
    /// painted, as the procedure would paint nothing. The host answers for the procedure
    /// painting the same marks every time it runs (a recording cannot see
    /// it read a clock or a frame number).
    ///
    /// Each mark charges what the program's operator charged for it (the
    /// rasteriser's work, a step per 1024) plus a step, and the limits and
    /// the interrupt flag are looked at before each; each clip mask is held
    /// to the memory limit before it is made.
    pub fn replay_paint(&mut self, recording: &PaintRecording) -> Result<(), PaintRecordError> {
        // Contained like a run: between runs the interpreter's memory meter
        // then counts every mask the replay makes, together.
        let done = self.contained(|me| Ok(me.replay_paint_now(recording)));
        done.unwrap_or_else(|e| Err(PaintRecordError::Limit(e)))
    }

    /// [`replay_paint`](Self::replay_paint) inside the containment.
    fn replay_paint_now(&mut self, recording: &PaintRecording) -> Result<(), PaintRecordError> {
        if self.gfx().painting_off() {
            return Ok(());
        }
        let rec = recording.rec.clone();
        if let Some(what) = self.gfx().replay_mismatch(&rec) {
            return Err(PaintRecordError::Mismatch(what));
        }
        let mut clips = crate::gfx::paint_record::ReplayClips::default();
        for i in 0..rec.mark_count() {
            self.host_poll(1).map_err(PaintRecordError::Limit)?;
            let running = self.running();
            let probe = self.paint_record_probe();
            let work = self
                .gfx_mut()
                .replay_mark(&rec, i, &mut clips, &probe)
                .map_err(PaintRecordError::Limit)?;
            if running {
                self.charge_probed_steps(work / 1024);
            }
        }
        // The last mark's charge looked at, before a successful return.
        self.host_poll(0).map_err(PaintRecordError::Limit)
    }

    /// The limits a recording or a replay looks at: all of them while a
    /// program runs (from a host operator), and between runs the memory cap
    /// alone, since the clock and the step count belong to the run that
    /// ended.
    fn paint_record_probe(&self) -> crate::limits::LimitProbe {
        if self.running() {
            self.limit_probe()
        } else {
            crate::limits::LimitProbe::memory_only(self.mem_budget())
        }
    }

    /// What is known about `err`, the error the last program run on this
    /// interpreter returned, as separate fields: the same facts
    /// [`error_report`](Self::error_report) puts in one line, for a host
    /// that reports errors as data.
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// let err = interp.run_str("1 2 add\n(a) (b) add").unwrap_err();
    /// let d = interp.error_details(&err);
    /// assert_eq!((d.name, d.command.as_deref(), d.line), ("typecheck", Some("add"), Some(2)));
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    ///
    /// For an error inside a procedure, [`ErrorDetails::backtrace`] says
    /// which procedures were running and where in each:
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.run_str("/label { 10 20 moveto show } def
    ///                 /page  { gsave 42 label grestore } def")?;
    /// let err = interp.run_str("page").unwrap_err();
    /// let trace = interp.error_details(&err).backtrace;
    /// assert_eq!(trace[0].procedure.as_deref(), Some("label"));
    /// assert_eq!(trace[0].excerpt, "10 20 moveto >>> show <<<");
    /// assert_eq!(trace[1].procedure.as_deref(), Some("page"));
    /// assert_eq!(trace[1].excerpt, "gsave 42 >>> label <<< grestore");
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn error_details(&self, err: &PsError) -> ErrorDetails {
        let command = match err {
            PsError::Undefined(name) => Some(name.clone()),
            _ => self.last_executed_name(),
        };
        let (line, file) = self.error_line_and_file();
        ErrorDetails {
            name: err.name(),
            command,
            line,
            file,
            limit: err.limit(),
            detail: match err {
                PsError::Syntax(detail) => Some(detail.clone()),
                _ => None,
            },
            completed: self.finished_past_cap && err.limit().is_some(),
            backtrace: self.error_trace.clone(),
        }
    }

    /// Give the interpreter a flag that stops a running program. While the
    /// flag is `true`, [`run_str`](Self::run_str) and
    /// [`run_source`](Self::run_source) return [`PsError::Interrupted`] at
    /// the next look: before the program starts and every few thousand
    /// steps. It stops work still to do: a program that has run its last
    /// object and is known to be done is not stopped, so a flag raised by
    /// (or during) that object leaves the run a success (#1736), and the
    /// flag, still raised, stops the next run. (Known: the end is seen
    /// without running anything more; a loop, a `stopped` context, a `run`
    /// file or a filter still on the execution stack when the last slice
    /// ended can hide it, and then the run is stopped as before; see
    /// [`ErrorDetails::completed`].) The program cannot catch it
    /// with `stopped`, nor an `Interrupted` a host operator returns. The
    /// host owns the flag: it stays raised until the host lowers it, so
    /// every later run stops too, before it runs anything. `None` takes the
    /// flag away.
    ///
    /// Like the step limit, the flag is looked at between objects, so one
    /// long-running operator finishes first unless it calls
    /// [`check_limits`](Self::check_limits) as it goes. A host that drives the machine
    /// itself with [`step_n`](Self::step_n) reads its own flag between
    /// slices; this one is not consulted there.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicBool, Ordering};
    /// use pscat::{Interp, PsError};
    ///
    /// let stop = Arc::new(AtomicBool::new(false));
    /// let mut interp = Interp::new();
    /// interp.set_interrupt(Some(stop.clone()));
    /// // Another thread would raise it; here it is raised up front.
    /// stop.store(true, Ordering::Relaxed);
    /// assert_eq!(interp.run_str("{ } loop").unwrap_err(), PsError::Interrupted);
    /// stop.store(false, Ordering::Relaxed);
    /// interp.run_str("1 1 add pop")?;
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn set_interrupt(&mut self, flag: Option<Arc<AtomicBool>>) {
        self.interrupt = flag;
    }

    /// For a host operator that does a lot of work in one call: count
    /// `steps` steps of it against the step cap, and look at the time and
    /// memory caps and the interrupt flag, as the interpreter does between
    /// objects. The interpreter looks only between objects, so an operator
    /// whose work grows with its operands (a loop whose count comes from
    /// the program, a large copy) should call this as it goes, every few
    /// thousand items, and return its error with `?`.
    ///
    /// The error is [`PsError::Interrupted`] for a raised flag, else the
    /// limit's (`StepsExceeded`, `TimeExceeded`, `MemoryExceeded`); like
    /// those, the program cannot catch it with `stopped`. A step is about
    /// what one cheap operator costs (the interpreter counts a KiB read as
    /// one), so charge in proportion to the work.
    ///
    /// It costs a branch and a load when no limits are set and no flag is
    /// raised. Called from the host between runs, it looks only at the
    /// flag and charges nothing: the limits belong to a running program.
    ///
    /// ```
    /// use pscat::{Interp, Limits, PsError};
    /// let mut interp = Interp::new();
    /// // `n spin`: n units of host work, charged as it goes.
    /// interp.register_operator("spin", |i| {
    ///     let n = i.pop_int()?;
    ///     for k in 0..n {
    ///         // ... one unit of work ...
    ///         if k % 1000 == 999 {
    ///             i.check_limits(1000)?;
    ///         }
    ///     }
    ///     Ok(())
    /// })?;
    /// interp.set_limits(Limits::none().with_max_steps(100_000))?;
    /// interp.run_str("10000 spin")?;
    /// let err = interp.run_str("{ 1000000000000 spin } stopped").unwrap_err();
    /// assert_eq!(err, PsError::StepsExceeded);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn check_limits(&mut self, steps: u64) -> Result<(), PsError> {
        self.host_poll(steps)
    }

    /// Whether the host's interrupt flag is raised.
    #[inline]
    pub(crate) fn interrupted(&self) -> bool {
        self.interrupt
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Relaxed))
    }
}

impl Interp {
    /// Take a VM save, as `save` does, and return the save object: the
    /// host's own save, for a host that keeps checkpoints of a program's
    /// state between runs (an animation engine that rolls back to the state
    /// after setup before every frame, an editor's undo) (#1736).
    ///
    /// It is the host's bookkeeping, not the program's work, so unlike
    /// running `save` as PostScript it:
    ///
    /// - is exempt from the [`Limits`](crate::Limits) step and time caps and
    ///   from the [interrupt flag](Self::set_interrupt): it charges no step
    ///   and reads neither, so a run that just stopped for one of them, or
    ///   a flag still raised, does not stop this;
    /// - looks up no name, so a program that defined its own `save` (or
    ///   `restore`, `cleardictstack`) in userdict cannot change what it does;
    /// - leaves the memory caps' count where it is, where
    ///   [`set_limits`](Self::set_limits) would start it again. The small
    ///   record a save keeps is counted like any other allocation.
    ///
    /// The operand stack is not touched. The save is an ordinary save
    /// level: a program sees it in `vmstatus`, and its own `restore` of an
    /// older save discards it, as with a save the program took. Called
    /// from a host operator, it saves at the point the program has reached.
    ///
    /// Fails only on a [poisoned](Self::poisoned) interpreter
    /// ([`PsError::Panicked`]).
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.run_str("/n 1 def")?;
    /// let setup = interp.host_save()?;
    /// // The program changes `n`, redefines `restore`, and leaves a
    /// // dictionary open: none of it reaches the host's restore.
    /// interp.run_str("/n 2 def /restore { /n 3 def } def 5 dict begin")?;
    /// interp.clear_dict_stack();
    /// interp.host_restore(&setup)?;
    /// interp.run_str("n")?;
    /// assert_eq!(interp.pop_int()?, 1);
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn host_save(&mut self) -> Result<Value, PsError> {
        // The host's call is not the run that set it.
        self.finished_past_cap = false;
        self.contained(|me| {
            let save = crate::ops::vm::save_with_mode(me);
            Ok(Value::Other(Opaque {
                obj: save,
                owner: me.host_id,
            }))
        })
    }

    /// Restore `save`, a save object from [`host_save`](Self::host_save) or
    /// one a program took and the host popped with
    /// [`pop_value`](Self::pop_value), as `restore` does: VM back to that
    /// point, the graphics state as it was there, and every newer save
    /// discarded. Exempt from the step and time caps and the interrupt
    /// flag, and done without looking up a name, as
    /// [`host_save`](Self::host_save) says. The operand stack and the
    /// dictionary stack are not touched: `restore` does not change the
    /// dictionary stack, so a host that rolls back to a checkpoint calls
    /// [`clear_dict_stack`](Self::clear_dict_stack) first, as the
    /// PostScript idiom `cleardictstack restore` does.
    ///
    /// A save is spent by the restore that uses it, which takes it off the
    /// save stack: to stay at a checkpoint, take a new save after each
    /// restore. The errors:
    ///
    /// - `typecheck`: `save` is not a save object; `invalidaccess`: it came
    ///   from another interpreter. Nothing is changed.
    /// - `invalidrestore`: it has been spent already (restored, or
    ///   discarded by the restore of an older save). Nothing is changed:
    ///   it is an error, never a panic.
    /// - `limitexceeded (memory)`: the page device in force at the save
    ///   could not be brought back within the memory cap. The restore has
    ///   happened and the save is spent; the page is not that device's.
    /// - [`PsError::Panicked`] on a [poisoned](Self::poisoned) interpreter.
    ///
    /// ```
    /// use pscat::PsError;
    /// let mut interp = pscat::Interp::new();
    /// let save = interp.host_save()?;
    /// interp.host_restore(&save)?;
    /// assert_eq!(interp.host_restore(&save), Err(PsError::InvalidRestore));
    /// # Ok::<(), PsError>(())
    /// ```
    pub fn host_restore(&mut self, save: &Value) -> Result<(), PsError> {
        self.finished_past_cap = false;
        self.contained(|me| {
            let obj = save.to_object(me.host_id)?;
            crate::ops::vm::restore_with_mode(me, &obj)
        })
    }

    /// Release `save`, a save object from [`host_save`](Self::host_save) (or
    /// one a program took and the host popped), without restoring it: the
    /// save level merges into the one below, keeping every change made since
    /// (#1762). For a host that keeps a ring of checkpoints, each a save
    /// nested in the one before, and thins out the old ones so a program that
    /// runs for hours does not keep a copy of its state per checkpoint.
    ///
    /// Afterwards the interpreter is as it would be had `save` never been
    /// taken. Every other save keeps working: restoring an older one brings
    /// back exactly the state it was taken in, restoring a newer one exactly
    /// the state that one was taken in, and `vmstatus` reports one level
    /// fewer. The graphics state `save` kept goes too, so `grestore` and
    /// `grestoreall` stop at the save below it, as in a run without it. Any
    /// save can be released, the oldest, the newest or one in between; with
    /// none below it, the copies it kept are simply freed. Released, the save
    /// is spent like a restored one. "Never taken" is about the state from
    /// the release on: what the program already did against the save's
    /// boundary while it existed (a `grestore` that stopped there) stands.
    ///
    /// Host bookkeeping, like [`host_save`](Self::host_save): exempt from
    /// the step and time caps and the interrupt flag, it looks up no name, and
    /// it frees memory rather than taking it. The work is one pass over the
    /// changes recorded since the save. The errors, after which nothing has
    /// changed:
    ///
    /// - `typecheck`: `save` is not a save object; `invalidaccess`: it came
    ///   from another interpreter.
    /// - `invalidrestore`: it has been spent already (restored, released, or
    ///   discarded by the restore of an older save).
    /// - [`PsError::Panicked`] on a [poisoned](Self::poisoned) interpreter.
    ///
    /// ```
    /// use pscat::PsError;
    /// let mut interp = pscat::Interp::new();
    /// interp.run_str("/n 1 def")?;
    /// let setup = interp.host_save()?;
    /// interp.run_str("/n 2 def")?;
    /// let old = interp.host_save()?;
    /// interp.run_str("/n 3 def")?;
    /// // Drop the older checkpoint: `n` stays 3, and the setup save still
    /// // brings back the state it was taken in.
    /// interp.host_release(&old)?;
    /// assert_eq!(interp.host_release(&old), Err(PsError::InvalidRestore));
    /// interp.run_str("n vmstatus pop pop")?;
    /// assert_eq!(interp.pop_int()?, 1); // one save level left
    /// assert_eq!(interp.pop_int()?, 3);
    /// interp.host_restore(&setup)?;
    /// interp.run_str("n")?;
    /// assert_eq!(interp.pop_int()?, 1);
    /// # Ok::<(), PsError>(())
    /// ```
    pub fn host_release(&mut self, save: &Value) -> Result<(), PsError> {
        self.finished_past_cap = false;
        self.contained(|me| {
            let obj = save.to_object(me.host_id)?;
            crate::ops::vm::release_with_mode(me, &obj)
        })
    }

    /// Empty the dictionary stack down to its permanent dictionaries
    /// (systemdict, globaldict and userdict), as `cleardictstack` does,
    /// without looking the name up. Exempt from the limits and the
    /// interrupt flag like [`host_save`](Self::host_save). Called from a
    /// host operator, it changes the running program's dictionary stack as
    /// the operator would.
    pub fn clear_dict_stack(&mut self) {
        self.clear_dict_stack_inner();
    }

    /// Restore the graphics state to the innermost save's (or the bottom
    /// one, with no save), as `grestoreall` does, without looking the name
    /// up. Exempt from the limits and the interrupt flag like
    /// [`host_save`](Self::host_save). For a host checkpoint taken in a
    /// known graphics state: the PostScript idiom is
    /// `cleardictstack grestoreall save`, which is
    /// [`clear_dict_stack`](Self::clear_dict_stack), this, then
    /// [`host_save`](Self::host_save).
    pub fn grestore_all(&mut self) {
        self.do_grestoreall();
    }
}

impl Interp {
    /// Serve `bytes` to programs under `name`: `(name) run`, `(name) (r) file`,
    /// `readreals` and `status` then read these bytes, with no disk involved.
    /// A second registration of the same name replaces the first. A program
    /// that was already running a file under the name keeps its own copy.
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.add_virtual_file("components/dot.ps", b"/dot { 3 3 moveto } def")?;
    /// interp.run_str("(components/dot.ps) run dot currentpoint")?;
    /// assert_eq!((interp.pop_f64()?, interp.pop_f64()?), (3.0, 3.0));
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    ///
    /// `bytes` is an owned `Vec<u8>` (moved in, never copied) or a borrowed
    /// slice (copied once, after every check below has passed, so a refused
    /// call allocates nothing). The sizes are looked at first: a borrowed
    /// copy is also held to `--max-memory` (`memoryexceeded` before it is made)
    /// and, called from a host operator, charged a step per KiB to the
    /// running program like any host work.
    ///
    /// The name is matched whole and exactly (one leading `./` is ignored),
    /// and wins over a disk file and the embedded `lib/` copy of the same
    /// name, so a host can replace a library. Any other name is resolved as
    /// before: registering files changes nothing else, and under read roots
    /// ([`set_read_roots`](Self::set_read_roots)) an unregistered name outside
    /// them is still `invalidfileaccess`. Virtual files are not disk reads, so
    /// the roots do not gate them: a program can read exactly the names the
    /// host registered, which is how a sandbox (`pscat-mcp`, `--allow-read`)
    /// stays closed, since only the host's own code registers a file. Only
    /// reading is served: opening one for writing, `deletefile` and
    /// `renamefile` do not see them. `filenameforall` lists them with the
    /// disk and embedded names (every name it yields opens), under read roots
    /// too, once where a virtual file shadows another name. An error inside a
    /// file `run` this way is reported with the name (`error_details().file`,
    /// the backtrace frames, `currentfilename`).
    ///
    /// Refused, with nothing changed: an empty name or one with a NUL
    /// (`rangecheck`); a name that starts with `%` (a device) or has a `..`
    /// component (`invalidfileaccess`); a name over
    /// [`MAX_VIRTUAL_NAME_BYTES`], a file over [`MAX_VIRTUAL_FILE_BYTES`], a
    /// store that would pass [`MAX_VIRTUAL_FILES`] files or
    /// [`MAX_VIRTUAL_TOTAL_BYTES`] bytes (`limitcheck`). The store counts what
    /// it keeps: each file's name and its buffer's *capacity*, so
    /// `shrink_to_fit` a `Vec` that reserved more than it holds.
    ///
    /// Each read of a virtual file copies it into the program's file object,
    /// and is charged like reading that many bytes from disk (a step per KiB
    /// against `--max-steps`, the memory cap checked before the copy), so a
    /// program that loads a large file in a loop meets its limits.
    pub fn add_virtual_file<'a>(
        &mut self,
        name: &str,
        bytes: impl Into<std::borrow::Cow<'a, [u8]>>,
    ) -> Result<(), PsError> {
        use std::borrow::Cow;
        let bytes = bytes.into();
        let (len, capacity) = match &bytes {
            Cow::Borrowed(b) => (b.len(), b.len()),
            Cow::Owned(v) => (v.len(), v.capacity()),
        };
        self.virtual_files.check(name, len, capacity)?;
        if matches!(bytes, Cow::Borrowed(_)) {
            // A copy is about to be made: under the memory cap, and as host
            // work for the program that is running (a host operator).
            self.check_alloc(len)?;
            self.charge_host_steps((len / 1024) as u64 + 1)?;
        }
        self.virtual_files.add(name, bytes.into_owned())
    }

    /// Stop serving `name` (see [`add_virtual_file`](Self::add_virtual_file));
    /// whether it was registered. Reads of it fall back to the ordinary
    /// search order.
    pub fn remove_virtual_file(&mut self, name: &str) -> bool {
        self.virtual_files.remove(name)
    }

    /// The bytes of a registered virtual file, shared, for the readers of
    /// files (`run`, `file`, `readreals`, `status`). `None` when `name` is
    /// not registered; the caller charges the copy it makes.
    pub(crate) fn virtual_file(&self, name: &str) -> Option<std::rc::Rc<Vec<u8>>> {
        self.virtual_files.get(name)
    }
}

/// Fonts a [`Utf8TextReport`] names, the rest being counted in
/// [`Utf8TextReport::more_fonts`].
pub const MAX_UTF8_TEXT_FONTS: usize = crate::lint::UTF8_FONTS_SHOWN;

/// Distinct characters a [`Utf8TextFinding`] names.
pub const MAX_UTF8_TEXT_CHARS: usize = crate::lint::UTF8_CHARS_SHOWN;

/// The most fonts past [`MAX_UTF8_TEXT_FONTS`] that [`Utf8TextReport::more_fonts`]
/// counts, so it is a floor ("at least") for a program that uses more.
pub const MAX_UTF8_TEXT_MORE_FONTS: usize = crate::lint::UTF8_MORE_FONTS_COUNTED;

/// The longest [`Utf8TextFinding::font`], in bytes before a closing `...`
/// that marks a longer name as cut.
pub const MAX_UTF8_TEXT_NAME_BYTES: usize = crate::font::UTF8_FONT_NAME_MAX;

/// UTF-8 text that a program showed in a font that reads one character per
/// byte, the finding behind the `[utf8-in-byte-font]` lint. From
/// [`Interp::utf8_text_findings`].
///
/// `(aπb) show` in Helvetica reads the two bytes of `π` as two codes and
/// draws stray accents. That is correct PostScript, so nothing fails; a font
/// with `/PSCatUnicode true` reads the string as UTF-8 instead.
///
/// One finding per font, for the first show in it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Utf8TextFinding {
    /// The font dict's `FontName` (`?` when it has none), cut to
    /// [`MAX_UTF8_TEXT_NAME_BYTES`] bytes.
    pub font: String,
    /// The non-ASCII characters shown, in order of first appearance, at most
    /// [`MAX_UTF8_TEXT_CHARS`] distinct ones.
    pub characters: Vec<char>,
    /// More distinct characters were shown than `characters` holds.
    pub more_characters: bool,
    /// The font is a Type 3 font with no glyph at the bytes of the text
    /// (#1556): its `Encoding` maps each of them to `.notdef`, as the pixel
    /// faces' (`/Phosphor` and the rest) do for anything but ASCII, so the
    /// characters draw as its `.notdef`. `false` is the other finding: an
    /// outline face that reads the bytes as Latin-1 characters, which a
    /// `/PSCatUnicode true` copy of it would read as UTF-8 instead.
    pub no_glyph: bool,
    /// The 1-based line of the most recent token scanned from program text
    /// when the first such show ran: where execution was, as for
    /// [`ErrorDetails::line`], which for a show inside a procedure is the
    /// line that called it, not the line that wrote the show. `None` when
    /// no line is known.
    pub line: Option<usize>,
    /// The file `line` is in: the name a `run` file was run under, or, for a
    /// line of the main program, the name the host gave it with
    /// [`Interp::set_main_file_name`] when the show ran. `None` when `line`
    /// is `None` or the main program has no name.
    pub file: Option<String>,
}

/// What [`Interp::utf8_text_findings`] found: at most
/// [`MAX_UTF8_TEXT_FONTS`] findings, so the report is bounded however much
/// text a program shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Utf8TextReport {
    /// One finding per font, in the order the fonts were first used.
    pub fonts: Vec<Utf8TextFinding>,
    /// Distinct fonts past [`MAX_UTF8_TEXT_FONTS`] that were shown UTF-8 text,
    /// not named in `fonts` (counted up to [`MAX_UTF8_TEXT_MORE_FONTS`]).
    pub more_fonts: usize,
}

impl Interp {
    /// Turn the check for UTF-8 text shown in a byte-mode font on or off:
    /// the `[utf8-in-byte-font]` finding of `pscat --lint` (issue #1412), for
    /// a host that builds its own interpreter. Read what it found with
    /// [`utf8_text_findings`](Self::utf8_text_findings).
    ///
    /// Off by default. While off, a show costs one extra branch and nothing
    /// else changes; turning it on never changes what a program draws, what
    /// it leaves on its stacks or how many steps it takes. While on, a show
    /// of a string with a high byte in a font with no `/PSCatUnicode true`
    /// looks at the string (at most 4096 bytes, so the work per show is
    /// bounded; a longer string is not examined) and at the font's name (at
    /// most [`MAX_UTF8_TEXT_NAME_BYTES`] bytes). It is deliberately narrow, as a false report is worse than
    /// a miss: it needs a string that is wholly well-formed UTF-8 with a
    /// non-ASCII character, an outline face that is not Symbol or
    /// ZapfDingbats, and no custom `Encoding` (or, for a Type 3 font, an
    /// `Encoding` that maps every non-ASCII byte of the string to
    /// `.notdef`, see [`Utf8TextFinding::no_glyph`]); `kshow` is not checked, and a
    /// font with `/PSCatUnicode false` is taken to want bytes. The
    /// findings it keeps are bounded by [`MAX_UTF8_TEXT_FONTS`] and
    /// [`MAX_UTF8_TEXT_CHARS`].
    ///
    /// The findings belong to the program that ran last: starting the next one
    /// (`run_str`, `run_source`, `begin_source`) forgets them, so read them after
    /// each run, including a run that returned an error (the show before the
    /// error is still reported). Turning the check off forgets them too.
    ///
    /// Like the rest of the crate API this is Experimental
    /// (`docs/STABILITY.md`): it can change in any release.
    ///
    /// ```
    /// let mut interp = pscat::Interp::with_page(100, 100).expect("valid page size");
    /// interp.set_utf8_text_check(true);
    /// interp.set_main_file_name(Some("scene.ps"));
    /// interp.run_str("/Helvetica findfont 12 scalefont setfont 5 40 moveto\n(aπb) show")?;
    /// let report = interp.utf8_text_findings();
    /// assert_eq!(report.fonts.len(), 1);
    /// let finding = &report.fonts[0];
    /// assert_eq!((finding.font.as_str(), finding.characters.as_slice()), ("Helvetica", ['π'].as_slice()));
    /// assert_eq!((finding.file.as_deref(), finding.line), (Some("scene.ps"), Some(2)));
    ///
    /// // The same text in a font that reads UTF-8 is not reported.
    /// interp.run_str("/Helvetica findfont dup length dict copy dup /PSCatUnicode true put
    ///                 /Helvetica-U exch definefont 12 scalefont setfont 5 40 moveto (aπb) show")?;
    /// assert!(interp.utf8_text_findings().fonts.is_empty());
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn set_utf8_text_check(&mut self, on: bool) {
        self.set_utf8_text_trace(on);
    }

    /// What the check turned on by
    /// [`set_utf8_text_check`](Self::set_utf8_text_check) found in the
    /// program that ran last. Empty when the check is off.
    pub fn utf8_text_findings(&self) -> Utf8TextReport {
        self.utf8_text_trace()
            .map(crate::lint::Utf8TextTrace::report)
            .unwrap_or_default()
    }

    /// How many transparency groups (`begingroup`) are open on the page now,
    /// as the interpreter itself counts them (#1494). A group counts however
    /// it was opened (the operator named in a program, `systemdict /begingroup
    /// get exec`, a procedure that calls it) and stops counting the moment
    /// the interpreter closes it: at its `endgroup`, at `erasepage`,
    /// `showpage` or `copypage`, at a `restore` that unwinds past it, when
    /// the program ends, and when an uncaught error, a limit or the
    /// interrupt flag stops it. A caught error does not close a group:
    /// `{ ... begingroup ... error } stopped` leaves it open, as it leaves a
    /// `gsave` open. A program that a host runs in slices
    /// ([`begin_source`](Interp::begin_source), [`step_n`](Interp::step_n))
    /// keeps its groups open between slices until it finishes.
    ///
    /// This is the host's answer to "is the canvas the page?". With a group
    /// open, the raster the program paints on is the group's layer, and
    /// [`swap_canvas`](Interp::swap_canvas) exchanges the page *below* it,
    /// which the group still composites onto at its `endgroup`. So a host
    /// that paints its own layers with `swap_canvas` finds that a layer
    /// swapped in while the count is above 0 is not painted on until the
    /// group closes. One exception: a group opened while nothing paints
    /// (after `nulldevice`) has no layer, is counted, and displaces
    /// nothing.
    ///
    /// The count is the page's, from anywhere. Inside a pattern's
    /// `PaintProc` it is still the number of groups the page has open (the
    /// ones opened before the pattern was painted), and the `PaintProc`'s own
    /// groups are not counted: they live on the tile, which a host cannot
    /// reach with `swap_canvas`. A `PaintProc` cannot close the page's
    /// groups either: its `endgroup` with none of its own open does nothing,
    /// so the count does not change. With no page group open the count is 0
    /// inside a `PaintProc`, where `swap_canvas` hands the page back
    /// unchanged (there is no page to exchange).
    ///
    /// A read of the interpreter's state: it is charged no steps and takes
    /// no memory, and changes nothing. It has no time accounting of its
    /// own, but the time it takes is not exempt from the time limit: it
    /// passes on the same wall clock as the rest of the run (a count of at
    /// most 64 groups, so a few comparisons). Like the rest of the crate
    /// API this is Experimental (`docs/STABILITY.md`): it can change in any
    /// release. [`innermost_group_serial`](Self::innermost_group_serial)
    /// says which group the innermost is.
    ///
    /// ```
    /// use std::{cell::RefCell, rc::Rc};
    /// let mut interp = pscat::Interp::with_page(2, 2).expect("valid page size");
    /// // A host operator reads the count while the program runs.
    /// let seen = Rc::new(RefCell::new(Vec::new()));
    /// let log = seen.clone();
    /// interp.register_operator("groups", move |i| {
    ///     log.borrow_mut().push(i.open_group_count());
    ///     Ok(())
    /// })?;
    /// interp.run_str("groups << >> begingroup groups
    ///                 << >> systemdict /begingroup get exec groups
    ///                 endgroup groups erasepage groups")?;
    /// // None, one, two (opened through `systemdict`), one again, and
    /// // `erasepage` closed the last.
    /// assert_eq!(*seen.borrow(), [0, 1, 2, 1, 0]);
    /// assert_eq!(interp.open_group_count(), 0); // and none after the run
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn open_group_count(&self) -> usize {
        self.gfx().page_group_count()
    }

    /// Which group is the innermost one open on the page: its serial, or
    /// `None` with no group open (#1494). A serial is the number of groups
    /// the interpreter has opened when this one began, counting from 1, so it
    /// is the group's own, fixed when it opens (groups opened and closed inside
    /// it do not change it), monotonic, and never repeats for the life of the interpreter: not
    /// after the group is closed, not after a `restore` or a page boundary
    /// closed it, not across runs. Equal serials mean the same group. The
    /// counter is checked, not wrapped: after `u64::MAX` groups (out of
    /// reach in practice) the last serial is `u64::MAX` and every later
    /// `begingroup` is `limitcheck`, a refusal that changes nothing.
    ///
    /// A count alone cannot say this. A procedure the host calls can close
    /// the group it is inside and open another at the same depth, and
    /// [`open_group_count`](Self::open_group_count) is the same before and
    /// after; the serial differs. Compare serials to ask "is the innermost
    /// group still the one I saw?".
    ///
    /// Like the count, it is the page's: inside a pattern's `PaintProc` it is
    /// the innermost group the page has open (the `PaintProc`'s own groups,
    /// which the tile holds, are not reported, though they take a serial from
    /// the same counter), and a `PaintProc`'s `endgroup` with none of its own
    /// open does not change it. A read: it is charged no steps and takes no
    /// memory, and its run time is not exempt from the time limit (it
    /// passes on the same wall clock as the run). Experimental like the rest
    /// of the crate API.
    ///
    /// ```
    /// use std::{cell::RefCell, rc::Rc};
    /// let mut interp = pscat::Interp::with_page(10, 10).expect("valid page size");
    /// let seen = Rc::new(RefCell::new(Vec::new()));
    /// let log = seen.clone();
    /// interp.register_operator("serial", move |i| {
    ///     log.borrow_mut().push(i.innermost_group_serial());
    ///     Ok(())
    /// })?;
    /// // Close a group and open another at the same depth: the count is 1
    /// // both times, the serial is not.
    /// interp.run_str("serial << >> begingroup serial serial endgroup
    ///                 << >> begingroup serial")?;
    /// let s = seen.borrow();
    /// assert_eq!(s[0], None);
    /// assert_eq!(s[1], s[2]); // the same group twice
    /// assert!(s[3] > s[1]);   // a different one, later
    /// assert_eq!(interp.innermost_group_serial(), None); // closed with the run
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn innermost_group_serial(&self) -> Option<u64> {
        self.gfx().innermost_page_group_serial()
    }

    /// How many graphics states are saved on the `gsave` stack now (#1497):
    /// the number of `gsave`s not yet matched by a `grestore`, as the
    /// interpreter itself counts them. A fresh interpreter reads 0, and a
    /// `gsave` makes it 1. It is the one stack the whole program shares, so
    /// a host that runs a caller's procedure and wants to know what the
    /// procedure left behind reads it before and after and subtracts. The
    /// difference can be negative: a procedure can `grestore` the levels the
    /// host pushed, down to the floors below.
    ///
    /// What moves it, each rule pinned by a test, with its condition. `d` is
    /// the depth read just before a `begingroup`.
    ///
    /// - `gsave` adds one, and `grestore` takes one off. `save` does **not**
    ///   add a level: it records the depth it found (its *record*) and the
    ///   state.
    /// - `restore` **only truncates**: the depth becomes the lower of what it
    ///   is now and the `save`'s record, and every group opened since the
    ///   `save` is closed. It never raises the depth. Usually the depth is the
    ///   record's (the levels opened since are dropped), but the record can be
    ///   higher than the depth when something removed levels beneath it, as
    ///   closing a group opened before the `save` does
    ///   (`gsave << >> begingroup save endgroup restore`: the record is 2, the
    ///   depth after `endgroup` is 1, and it stays 1 after `restore`).
    ///   `grestoreall` with a `save` live truncates to the record the same
    ///   way, except that a group opened since the `save` stops it at the
    ///   group's level and is not closed.
    /// - `grestore` has floors where it restores a state and pops nothing: the
    ///   innermost `save`'s record, a group's own level (a group opened since
    ///   that `save`), and 0; the higher one applies. A record above the
    ///   current depth (the case above) makes `grestore` pop nothing at all
    ///   until the depth is past it. `grestoreall` pops to the same floors at
    ///   once. So `after - before` can be negative.
    /// - `begingroup` takes a `gsave` level of its own, so inside a group the
    ///   depth is `d + 1`, then `d + 1 + k` after the body's `k` unmatched
    ///   `gsave`s. `endgroup` truncates the stack to the group's level and
    ///   pops that too, so afterwards it is `d`: the group's level and the `k`
    ///   levels the body left are gone, whether the body balanced its `gsave`s
    ///   or not. A `grestore` the body did extra stops at the group's level,
    ///   so `endgroup` lands on `d`. **Conditions:** the group is not a
    ///   `PaintProc`'s own over-restoring (below), and the body did not
    ///   `restore` a `save` made before the group.
    /// - A group closed by something other than its `endgroup`: `erasepage`,
    ///   `showpage`, `copypage`, the end of the run, an uncaught error, a limit
    ///   or the interrupt flag lands on `d` as `endgroup` does. A group closed
    ///   by a `restore` (or `grestoreall`) of a `save` made **before** it lands
    ///   on that `save`'s record, which is at most `d` and lower when
    ///   levels opened between the `save` and the group:
    ///   `gsave save gsave << >> begingroup gsave restore` has `d` = 2, 3 in
    ///   the group, 4 after the `gsave`, and 1 after the `restore`.
    ///   [`open_group_count`](Self::open_group_count) says whether a group is
    ///   open.
    /// - A pattern's `PaintProc` runs one level above the depth the fill
    ///   began at, and the host sees the page's levels as well as the
    ///   `PaintProc`'s own (unlike `open_group_count`, which reports the
    ///   page's groups only). When it ends, the levels it left open are
    ///   dropped, so a `PaintProc` that balances its `gsave`s leaves the depth
    ///   as it was before the pattern painted. A Type 3 glyph's `BuildChar`
    ///   or `BuildGlyph` is the same: one level up while it runs, back after
    ///   it. **Today a `PaintProc` or `BuildChar` that `grestore`s more than
    ///   it `gsave`d is not stopped at its own level**, as a `save` and a
    ///   group stop one: it pops levels of its caller's (a `PaintProc` even
    ///   ones below a page group, since a page group is no floor inside it,
    ///   after which the page's `endgroup` lands below its `d`), and the
    ///   depth stays lowered after it ends. Ghostscript raises an error there
    ///   instead. This is the interpreter's current behaviour, not a promise,
    ///   and a later release may stop at the level; a host that cannot trust
    ///   its callers' procedures should read the depth again afterwards, not
    ///   assume the landing points above.
    /// - A caught error (`stopped`, `stop`) does not unwind the levels
    ///   `gsave`d in the code between the `stopped` and the error: they stay,
    ///   exactly as a group stays open. **The exception is a callback the
    ///   interpreter runs:** an error that escapes a `PaintProc` or a
    ///   `BuildChar`, even one an outer `stopped` catches, unwinds that
    ///   callback and removes the levels it opened, so the depth after the
    ///   catch is the one before the fill or `show` (`gsave << /PatternType 1
    ///   ... /PaintProc { pop gsave gsave nosuchop } >> matrix makepattern
    ///   setpattern { 0 0 30 30 rectfill } stopped pop` reads 1 before, 4 in
    ///   the callback, 1 after). A `stopped` inside the callback is not
    ///   escaping it: the levels stay until the callback ends. An error that
    ///   is not caught and ends the run leaves the levels `gsave`d outside any
    ///   callback on the stack, and nothing resets the depth between runs
    ///   either: the next `run_str` starts from that depth, so a host that
    ///   wants a known depth reads it before running. The one exception is a
    ///   group open at the end of the run, which is closed (above).
    /// - Nothing else moves it: `showpage`, `erasepage`, `initgraphics`,
    ///   `setpagedevice` and `nulldevice` leave the depth as it is (a group
    ///   opened after `nulldevice` takes its level like any other).
    ///
    /// **A host that wants "what did this procedure leave"** reads the depth
    /// before and after and uses the difference, and must not assume the
    /// procedure balanced anything: a body can leave levels, pop its
    /// caller's, close a group by `restore`, or die in a callback. The rules
    /// above say what happens to each case; none of them makes the
    /// difference independent of what the procedure did.
    ///
    /// A read of the interpreter's state: it is charged no steps and takes
    /// no memory, and changes nothing; its run time is not exempt from the
    /// time limit (it passes on the same wall clock as the run). Between the
    /// slices of [`begin_source`](Interp::begin_source) and
    /// [`step_n`](Interp::step_n) it answers for the program so far. Like the rest of the crate API this
    /// is Experimental (`docs/STABILITY.md`): it can change in any release.
    /// There is no PostScript operator for it (Ghostscript has none either).
    ///
    /// ```
    /// use std::{cell::RefCell, rc::Rc};
    /// let mut interp = pscat::Interp::with_page(2, 2).expect("valid page size");
    /// // A host operator reads the depth while the program runs.
    /// let seen = Rc::new(RefCell::new(Vec::new()));
    /// let log = seen.clone();
    /// interp.register_operator("depth", move |i| {
    ///     log.borrow_mut().push(i.gsave_depth());
    ///     Ok(())
    /// })?;
    /// interp.run_str("depth gsave depth gsave depth grestore depth
    ///                 << >> begingroup depth gsave gsave depth endgroup depth")?;
    /// // Group opened at depth 1: its own level makes 2, the body's two
    /// // `gsave`s make 4, and `endgroup` is back to the 1 it began at.
    /// assert_eq!(*seen.borrow(), [0, 1, 2, 1, 2, 4, 1]);
    /// assert_eq!(interp.gsave_depth(), 1); // the program left one open
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn gsave_depth(&self) -> usize {
        self.gfx().gsave_depth()
    }
}

impl Interp {
    /// The names of the hit regions on the page that hold the device point
    /// `(x, y)`, topmost (last tagged) first, each name once (#1565).
    ///
    /// A program names a region while it paints with `key hitregion` (or
    /// `key eohitregion`, the even-odd rule): the current path, in device
    /// space, is kept under that name. A region holds the point if `fill`
    /// of its path would paint the device pixel the point is in, the answer
    /// `infill` gives for the same path and point; the clip is not part of
    /// it. Device space is the canvas's pixels: `x` from the left edge,
    /// `y` down from the top (a click at pixel column `i`, row `j` is any
    /// point in `i..i+1`, `j..j+1`). An empty list is a point no region
    /// holds.
    ///
    /// The regions belong to the page, as its pixels do. `erasepage`, the
    /// erase a `showpage` arms (done when the next page starts, so the
    /// regions of the page a program ended with stay, as its picture does)
    /// and a new page device clear them; each [`redraw`](Self::redraw) call
    /// starts with none. `restore` and `grestore` do not touch them. A host
    /// that draws frame after frame without erasing (layers it keeps, a
    /// canvas it swaps in) clears them itself with
    /// [`clear_hit_regions`](Self::clear_hit_regions). A tag made after a
    /// `showpage` starts the next page: the shown picture is erased from the
    /// canvas then (the emitted page and the outputs are not changed), as
    /// the next paint would. [`swap_canvas`](crate::Interp::swap_canvas)
    /// leaves the regions alone, including the regions of a page a
    /// `showpage` finished, whose erase the swap cancels.
    ///
    /// A pure read: it runs no PostScript, and the step and time limits do
    /// not apply (the regions were charged as they were tagged). The memory
    /// limit does: the copies the test makes are asked of it first, and a
    /// refusal is [`PsError::MemoryExceeded`]. Not contained (see
    /// "Panics"). Its cost is a scan of each region whose box meets the
    /// pixel, and a one-pixel rasterisation of the part of its path near
    /// the pixel.
    ///
    /// ```
    /// let mut interp = pscat::Interp::with_page(100, 100).expect("valid page size");
    /// interp.run_str("
    ///     /box { 4 2 roll moveto 1 index 0 rlineto 0 exch rlineto neg 0 rlineto closepath } def
    ///     0 0 60 60 box /panel hitregion fill
    ///     40 40 30 30 box /ok hitregion fill
    /// ")?;
    /// // Device y runs down: user (50, 50) is device (50, 50) on a 100-point page.
    /// assert_eq!(interp.hit_regions_at(50.5, 49.5)?, ["ok", "panel"]);
    /// assert_eq!(interp.hit_regions_at(10.5, 89.5)?, ["panel"]);
    /// assert!(interp.hit_regions_at(90.5, 10.5)?.is_empty());
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn hit_regions_at(&self, x: f64, y: f64) -> Result<Vec<String>, PsError> {
        let mut probe = self.limit_probe();
        probe.steps_left = None;
        probe.deadline_ns = None;
        let at = crate::gfx::DevPoint {
            x: x as f32,
            y: y as f32,
        };
        self.gfx().hit_regions_at(at, &probe)
    }

    /// How many hit regions the page holds (a name tagged twice counts
    /// twice). See [`hit_regions_at`](Self::hit_regions_at).
    pub fn hit_region_count(&self) -> usize {
        self.gfx().hit_region_count()
    }

    /// Forget the page's hit regions, for a host that draws again without
    /// erasing the page. See [`hit_regions_at`](Self::hit_regions_at).
    pub fn clear_hit_regions(&mut self) {
        self.gfx_mut().clear_hit_regions();
    }
}

/// One string a program drew, from [`Interp::shown_text`] (#1563).
///
/// A run of glyphs of one `show` (or `ashow`, `kshow`, `xshow`, `glyphshow`
/// and the rest of the family) in one font at one size and orientation: a
/// `kshow` that changes the font part way is two entries.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShownText {
    /// The characters, as Unicode where the font maps them: a Unicode-mode
    /// font's scalars (UTF-8 in the string), else the character each glyph's
    /// name has in its `Encoding` (a Symbol or Dingbats glyph by that face's
    /// table), else the code's own byte read as Latin-1 (a font whose glyph
    /// names say nothing, such as an icon face). Where a byte-mode font's
    /// `Encoding` has no glyph at the code (`.notdef`) the character is
    /// U+FFFD, since nothing says what was meant. A Unicode-mode scalar the
    /// font has no glyph for is still part of the string: it was shown.
    pub text: String,
    /// The font dict's `FontName` (`?` when it has none), cut to
    /// [`MAX_UTF8_TEXT_NAME_BYTES`] bytes.
    pub font: String,
    /// The em in device pixels: what `scalefont` was given on a
    /// one-pixel-per-point page, times the CTM's and the page's scale. A Type 1
    /// or Type 3 font has no em that survives `scalefont`, so for those it is
    /// the height of the `FontBBox` (the vertical span of a glyph cell).
    pub size: f64,
    /// The box of the string in device pixels, `[x0, y0, x1, y1]` with `x`
    /// from the left edge and `y` down from the top, as
    /// [`Interp::hit_regions_at`] takes points. The union over its glyphs of
    /// the glyph's advance by the face's ascent and descent (a Type 1 or
    /// Type 3 font's `FontBBox` heights), so a space has a box and ink can
    /// leave it by a tall accent or a slanted overhang. Rotated text gets
    /// the axis-aligned box of its rotated glyph boxes.
    pub bbox: [f64; 4],
    /// The exact box of the ink the string painted, `[x0, y0, x1, y1]` in the
    /// same device pixels as `bbox`: the tight bounds of its glyph outlines
    /// (the extremes of their curves, not the pixels antialiasing touched),
    /// before the clip. It is tighter than `bbox` where a glyph reaches
    /// beyond its advance or stops short of the face's ascent and descent,
    /// and can be wider where an italic overhangs. `None` where nothing was
    /// painted from an outline: a string of spaces, and text set in a Type 3
    /// font, whose glyph procedures paint with any operator.
    pub ink: Option<[f64; 4]>,
    /// The direction the text runs, in degrees counterclockwise as seen on
    /// the page, from `-180` (exclusive) to `180`: 0 for text that reads left
    /// to right, 90 for text that reads upward, 180 for text drawn upside
    /// down or mirrored in `x`. It is the direction of the font's x axis
    /// after the font matrix and the CTM (a mirror in `y` alone does not
    /// change it), rounded to four decimals so a quarter turn is exactly
    /// 90. A host that sees a nonzero angle knows `bbox` is the box of a
    /// rotated rectangle, not the rectangle.
    pub angle: f64,
}

impl Interp {
    /// Turn recording of the text a program draws on or off (#1563); off is
    /// the default. Turning it on keeps what is already recorded, so call it
    /// before the program runs; turning it off drops it.
    ///
    /// Recording is of the page that `show` paints to: not under
    /// `nulldevice`, not inside a pattern's `PaintProc`, and not for a glyph
    /// whose paint is suppressed. Text the clip hides is not listed (#1652):
    /// a string is shown when any of its glyphs reaches the part of the page
    /// the clip leaves (the page itself when there is no clip, so text off the
    /// page is not shown either). Each glyph is tested by its line box and
    /// its ink box against the tight box of the clip's nonzero pixels, so a
    /// circular clip still shows text in its box's corners. A string
    /// that is partly visible keeps all its characters and its whole box: a
    /// host that wants the visible part intersects it with the clip it
    /// drew under. A space counts by its line box, so a string of spaces on
    /// the page is listed. Charpath and
    /// `stringwidth` draw nothing and record nothing. A glyph that is blank
    /// when a `showpage` erase is still pending is dropped (the page it
    /// would belong to has not started), as SVG and PDF text drop it.
    ///
    /// Everything recorded answers to the limits: the memory limit is asked
    /// before each glyph is painted (a refusal leaves the page as it was),
    /// and the bytes kept are charged as work, a step per KiB.
    pub fn set_text_recording(&mut self, on: bool) {
        self.gfx_mut().set_text_recording(on);
    }

    /// The text the current page drew, in drawing order (#1563), each string
    /// with its font, size and device box ([`ShownText`]). Empty when
    /// recording is off ([`set_text_recording`](Self::set_text_recording)).
    ///
    /// The page's text is cleared as its hit regions are: by `erasepage`, by
    /// the erase `showpage` arms (done when the next page starts, so the text
    /// of the page a program ended with stays, as its picture does), by a new
    /// page device and at the start of each [`redraw`](Self::redraw) call;
    /// `restore` and `grestore` leave it. What it clears is the page in
    /// progress's: the text of pages already emitted stays, for
    /// [`shown_text_pages`](Self::shown_text_pages). A host that draws again without
    /// erasing calls [`clear_shown_text`](Self::clear_shown_text).
    /// [`swap_canvas`](crate::Interp::swap_canvas) leaves it alone.
    ///
    /// A pure read: it runs no PostScript and the step and time limits do
    /// not apply (the text was charged as it was drawn). The memory limit
    /// does: the copy is asked of it first, and a refusal is
    /// [`PsError::MemoryExceeded`]. Not contained (see "Panics").
    ///
    /// ```
    /// let mut interp = pscat::Interp::with_page(200, 100).expect("valid page size");
    /// interp.set_text_recording(true);
    /// interp.run_str("/Helvetica 20 selectfont 10 60 moveto (Hello) show")?;
    /// let text = interp.shown_text()?;
    /// assert_eq!(text.len(), 1);
    /// assert_eq!(text[0].text, "Hello");
    /// assert_eq!(text[0].font, "Helvetica");
    /// assert_eq!(text[0].size, 20.0);
    /// // Device y runs down: the baseline is at y = 100 - 60 = 40.
    /// assert!(text[0].bbox[0] == 10.0 && text[0].bbox[1] < 40.0 && text[0].bbox[3] > 40.0);
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn shown_text(&self) -> Result<Vec<ShownText>, PsError> {
        let mut probe = self.limit_probe();
        probe.steps_left = None;
        probe.deadline_ns = None;
        self.gfx().shown_text(&probe)
    }

    /// The text of every page the document has so far (#1652), parallel to
    /// [`pages`](Self::pages): one list for each page `showpage` or
    /// `copypage` emitted, then the page in progress if it holds art or is
    /// the only one, as `pages` counts them. A page's list is the strings
    /// drawn on it, each as [`shown_text`](Self::shown_text) gives them; the
    /// last list is what `shown_text` returns while the program has not
    /// erased that page. A page emitted by `copypage` keeps what it showed
    /// when it was emitted; the page the program goes on drawing has all of
    /// it, as its picture does.
    ///
    /// Text of a page that is emitted stays, in a copy-free form, for as
    /// long as recording is on; [`clear_shown_text`](Self::clear_shown_text),
    /// `erasepage` and a new page device clear the page in progress only.
    /// Recording turned on part way gives the pages emitted before it empty
    /// lists. Off, every list is empty.
    ///
    /// A pure read, with the memory limit asked as the copy grows (a
    /// refusal is [`PsError::MemoryExceeded`], before any of it is made).
    ///
    /// ```
    /// let mut interp = pscat::Interp::with_page(100, 50).expect("valid page size");
    /// interp.set_text_recording(true);
    /// interp.run_str("/Helvetica 12 selectfont 5 30 moveto (one) show showpage
    ///                 5 30 moveto (two) show showpage")?;
    /// let pages = interp.shown_text_pages()?;
    /// assert_eq!(pages.len(), interp.pages().len());
    /// assert_eq!(pages[0][0].text, "one");
    /// assert_eq!(pages[1][0].text, "two");
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn shown_text_pages(&self) -> Result<Vec<Vec<ShownText>>, PsError> {
        let mut probe = self.limit_probe();
        probe.steps_left = None;
        probe.deadline_ns = None;
        self.gfx().shown_text_pages(&probe)
    }

    /// The page's text, and every page's, as JSON (#1652): what `pscat
    /// --text-json` writes, what the C interface and the wasm module hand
    /// out. One object, compact, with `width` and `height` (the canvas, in
    /// device pixels), `strings` (the page in progress, as
    /// [`shown_text`](Self::shown_text)) and `pages`, one object per page as
    /// [`shown_text_pages`](Self::shown_text_pages) lists them, each with its
    /// own `width`, `height` and `strings`. A string is `{"text", "font",
    /// "size", "angle", "box": [x0, y0, x1, y1], "ink": [x0, y0, x1, y1] or
    /// null}`. The memory limit is asked for the lists and for the document
    /// before either is made.
    pub fn shown_text_json(&self) -> Result<String, PsError> {
        let mut probe = self.limit_probe();
        probe.steps_left = None;
        probe.deadline_ns = None;
        // Everything that exists at once, asked of the limit before any of it
        // is made: the copy of every page, the copy of the live page and the
        // document (every character escaped to six bytes, and the keys and
        // numbers of each string), so the three are not each checked against
        // the same unspent room.
        let bytes = self.gfx().shown_text_json_bytes(&probe)?;
        let pages = self.gfx().shown_text_pages(&probe)?;
        let live = self.gfx().shown_text(&probe)?;
        let (width, height) = self.canvas_size();
        let gfx = self.gfx();
        let sizes: Vec<(u32, u32)> = gfx
            .pages()
            .iter()
            .map(|p| (p.width(), p.height()))
            .chain(std::iter::once((width, height)))
            .collect();
        let mut out = String::with_capacity(bytes.min(1 << 20));
        out.push_str(&format!(
            "{{\"width\":{width},\"height\":{height},\"strings\":"
        ));
        json_strings(&mut out, &live);
        out.push_str(",\"pages\":[");
        for (i, page) in pages.iter().enumerate() {
            let (w, h) = sizes.get(i).copied().unwrap_or((width, height));
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("{{\"width\":{w},\"height\":{h},\"strings\":"));
            json_strings(&mut out, page);
            out.push('}');
        }
        out.push_str("]}");
        Ok(out)
    }

    /// How many strings the page's text holds. See [`shown_text`](Self::shown_text).
    pub fn shown_text_count(&self) -> usize {
        self.gfx().shown_text_count()
    }

    /// Forget the page's recorded text, for a host that draws again without
    /// erasing the page. Recording stays on. See [`shown_text`](Self::shown_text).
    pub fn clear_shown_text(&mut self) {
        self.gfx_mut().clear_shown_text();
    }
}

/// `list` as a JSON array of strings (#1652), appended to `out`.
fn json_strings(out: &mut String, list: &[ShownText]) {
    let number = |x: f64| serde_json::Number::from_f64(x).map_or("null".into(), |n| n.to_string());
    let boxed = |b: [f64; 4]| {
        format!(
            "[{},{},{},{}]",
            number(b[0]),
            number(b[1]),
            number(b[2]),
            number(b[3])
        )
    };
    out.push('[');
    for (i, t) in list.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"text\":{},\"font\":{},\"size\":{},\"angle\":{},\"box\":{},\"ink\":{}}}",
            serde_json::Value::from(t.text.as_str()),
            serde_json::Value::from(t.font.as_str()),
            number(t.size),
            number(t.angle),
            boxed(t.bbox),
            t.ink.map_or("null".to_string(), boxed),
        ));
    }
    out.push(']');
}

/// The name a program's drawing procedure has by the `/redraw` convention.
const REDRAW_PROCEDURE: &str = "redraw";

/// The name of the optional setup procedure of the same convention.
const INIT_PROCEDURE: &str = "init";

impl Interp {
    /// Run the program's `/init`, if it has one, after setting `inputs`:
    /// `Ok(true)` if it ran, `Ok(false)` if the program defines no `init`.
    /// The host calls it once, after setup and before the first
    /// [`redraw`](Self::redraw), with the inputs' first values.
    ///
    /// `/init` is plain PostScript, not a job: the page and graphics state
    /// are not reset, and what it defines or changes stays (that is its
    /// point: load a library or a table once). A name `init` that is not a
    /// procedure is `typecheck`. On success the operand and dictionary
    /// stacks are cut back to their depth before the call; on error the
    /// operands stay, as for [`redraw`](Self::redraw). The inputs are
    /// atomic as for `redraw`.
    ///
    /// See the module's "The `/redraw` convention".
    ///
    /// ```
    /// use pscat::host::Value;
    /// let mut interp = pscat::Interp::with_page(20, 20).expect("valid page size");
    /// interp.run_str("/init { /table [ 0 1 2 ] def } def")?;
    /// assert!(interp.redraw_init(&[("size", Value::Int(3))])?);
    /// assert!(interp.lookup("table").is_some());
    /// // A program with no `/init` is not an error.
    /// assert!(!pscat::Interp::new().redraw_init(&[])?);
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn redraw_init(&mut self, inputs: &[(&str, Value)]) -> Result<bool, PsError> {
        self.contained(|me| {
            let objects = me.input_objects(inputs)?;
            let procedure = match me.load(INIT_PROCEDURE) {
                None => {
                    me.define_objects(objects);
                    return Ok(false);
                }
                Some(_) => me.procedure_named(INIT_PROCEDURE)?,
            };
            me.define_objects(objects);
            let (operands, dicts) = (me.ostack.len(), me.dict_stack().to_vec());
            let ran = me.run_procedure(procedure);
            me.restore_dicts(&dicts);
            ran?;
            me.ostack.truncate(operands);
            Ok(true)
        })
    }

    /// Draw one frame: set `inputs`, then run the program's `/redraw` on a
    /// fresh page, and return the page. The page is a copy of the canvas
    /// (charged to `--max-memory` before it is made); a host that draws
    /// frame after frame reads the canvas in place with
    /// [`canvas_premultiplied_rgba8`](Self::canvas_premultiplied_rgba8)
    /// after [`redraw_named`](Self::redraw_named) instead.
    ///
    /// This is `redraw_named("redraw", inputs)` plus the copy; the module's
    /// "The `/redraw` convention" says what a call does and what the
    /// program may assume.
    ///
    /// ```
    /// use pscat::host::Value;
    /// let mut interp = pscat::Interp::with_page(20, 10).expect("valid page size");
    /// interp.run_str(
    ///     "/value 0 def  /redraw { 0 0 value 20 mul 10 rectfill } def",
    /// )?;
    /// let half = interp.redraw(&[("value", Value::Real(0.5))])?;
    /// let full = interp.redraw(&[("value", Value::Real(1.0))])?;
    /// // 10 of 20 columns are black, then all 20.
    /// let black = |p: &pscat::Page| p.rgba8().chunks(4).filter(|px| px[0] == 0).count();
    /// assert_eq!((black(&half), black(&full)), (100, 200));
    /// // The same inputs again give the same pixels.
    /// let again = interp.redraw(&[("value", Value::Real(0.5))])?;
    /// assert_eq!(again.rgba8(), half.rgba8());
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn redraw(&mut self, inputs: &[(&str, Value)]) -> Result<crate::Page, PsError> {
        self.contained(|me| {
            me.redraw_job(REDRAW_PROCEDURE, inputs)?;
            // The copy is an allocation the program's limits cover.
            me.check_alloc(me.canvas_premultiplied_rgba8().len())?;
            Ok(crate::Page::new(
                me.gfx().page_pixmap().clone(),
                me.gfx().scale(),
            ))
        })
    }

    /// [`redraw`](Self::redraw) for a drawing procedure of another name,
    /// leaving the picture on the canvas (read it with
    /// [`canvas_premultiplied_rgba8`](Self::canvas_premultiplied_rgba8)
    /// or [`page`](Self::page)) instead of copying a page out. The CLI's
    /// `--call NAME` is this.
    ///
    /// The steps, in order: every input is converted (a refused one,
    /// `invalidaccess` for a [`Value::Other`] of another interpreter, stops
    /// the call here); `procedure` is looked up (`undefined` if there is no
    /// such name, `typecheck` if it is not a procedure; so an input cannot
    /// supply the procedure); only then are the inputs defined in the
    /// current dictionary, so a refused call has set none; the graphics
    /// state and page are reset; the job runs between a `save` and a
    /// `restore`; and the dictionary stack is put back as it was. The last
    /// three are also done after an error, which
    /// is returned in preference to a failure of the cleanup (an
    /// `invalidrestore` when the program restored a `save` older than the
    /// job's, which leaves that older state in force).
    ///
    /// ```
    /// use pscat::PsError;
    /// let mut interp = pscat::Interp::with_page(20, 20).expect("valid page size");
    /// interp.run_str("/paint { 1 0 0 setrgbcolor 0 0 20 20 rectfill } def /n 3 def")?;
    /// interp.redraw_named("paint", &[])?;
    /// assert_eq!(&interp.canvas_premultiplied_rgba8()[..4], &[255, 0, 0, 255]);
    /// assert_eq!(
    ///     interp.redraw_named("nosuchproc", &[]),
    ///     Err(PsError::Undefined("nosuchproc".into()))
    /// );
    /// assert_eq!(interp.redraw_named("n", &[]), Err(PsError::Typecheck));
    /// # Ok::<(), PsError>(())
    /// ```
    pub fn redraw_named(
        &mut self,
        procedure: &str,
        inputs: &[(&str, Value)],
    ) -> Result<(), PsError> {
        self.contained(|me| me.redraw_job(procedure, inputs))
    }

    /// One job of the convention; the public entries wrap it in
    /// [`contained`](Self::contained).
    fn redraw_job(&mut self, procedure: &str, inputs: &[(&str, Value)]) -> Result<(), PsError> {
        // Every refusal comes before anything is changed: the inputs are
        // converted and the procedure found first, then the inputs set.
        let objects = self.input_objects(inputs)?;
        let procedure = self.procedure_named(procedure)?;
        self.define_objects(objects);
        let (operands, dicts) = (self.ostack.len(), self.dict_stack().to_vec());
        // A job starts from the same page and graphics state every time,
        // as a PostScript job does; the restore below puts the state back
        // to this one, so the next call finds it again.
        self.gfx_mut().init_graphics();
        self.gfx_mut().erase();
        // Each call's regions are its own (#1565), whatever the erase did
        // (it leaves the page alone under a null device).
        self.gfx_mut().clear_hit_regions();
        self.gfx_mut().clear_shown_text();
        let saved = crate::ops::vm::save_with_mode(self);
        let ran = self.run_procedure(procedure);
        // `restore` leaves the dictionary stack alone, and an uncaught
        // error does not unwind it either.
        self.restore_dicts(&dicts);
        let restored = crate::ops::vm::restore_with_mode(self, &saved);
        ran?;
        restored?;
        self.ostack.truncate(operands);
        Ok(())
    }

    /// Convert every input: one that cannot be converted refuses the lot.
    fn input_objects(&self, inputs: &[(&str, Value)]) -> Result<Vec<(String, Object)>, PsError> {
        let owner = self.host_id;
        inputs
            .iter()
            .map(|(name, value)| Ok((name.to_string(), value.to_object(owner)?)))
            .collect()
    }

    /// Define converted inputs in the current dictionary.
    fn define_objects(&mut self, objects: Vec<(String, Object)>) {
        for (name, object) in objects {
            self.define(&name, object);
        }
    }

    /// The procedure `name` is bound to: `undefined` if nothing is,
    /// `typecheck` if it is not an executable array.
    pub(crate) fn procedure_named(&self, name: &str) -> Result<Object, PsError> {
        match self.load(name) {
            None => Err(PsError::Undefined(name.to_string())),
            Some(o) if o.executable && matches!(o.value, Raw::Array(_)) => Ok(o),
            Some(_) => Err(PsError::Typecheck),
        }
    }

    /// Run a procedure object as a program of its own, as `exec` would: the
    /// step count and clock restart, and the host's limits and interrupt
    /// flag apply as to any [`run_str`](Self::run_str).
    ///
    /// The object is run directly, not through a lexed `exec`, so a program
    /// that redefines `/exec` cannot change what runs (#1626), and the
    /// procedure is never on the operand stack: a run that stops before it
    /// starts (a raised interrupt flag) leaves nothing behind.
    fn run_procedure(&mut self, procedure: Object) -> Result<(), PsError> {
        self.run_procedure_object(procedure)
    }

    /// Put the dictionary stack back as it was at entry: close what the job
    /// opened (`end`) and reopen what it closed, so a program that `end`s
    /// more than it `begin`s cannot take the host's dictionary with it.
    fn restore_dicts(&mut self, entry: &[Rc<std::cell::RefCell<Dict>>]) {
        // The longest prefix the stack still shares with the entry's: what is
        // above it is the job's (or replaced), what is missing is put back.
        let common = self
            .dict_stack()
            .iter()
            .zip(entry)
            .take_while(|(now, then)| Rc::ptr_eq(now, then))
            .count();
        while self.dict_stack_len() > common && self.pop_dict().is_ok() {}
        for dict in entry.iter().skip(self.dict_stack_len()) {
            self.push_dict(dict.clone());
        }
    }
}

/// Panics this process has contained at an [`Interp`] boundary
/// ([`Interp::poisoned`]): the CLI exits as a crash would when there was
/// one, whichever interpreter (a band, a sweep variant) had it.
static CONTAINED_PANICS: AtomicU64 = AtomicU64::new(0);

// The same count for the current thread, so a unit test can tell its own
// panics from those of tests running beside it.
#[cfg(test)]
thread_local! {
    static COUNTED_ON_THREAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Panics counted by interpreters on this thread (tests only).
#[cfg(test)]
pub(crate) fn contained_panics_on_thread() -> u64 {
    COUNTED_ON_THREAD.with(std::cell::Cell::get)
}

/// How many panics this process has contained at an [`Interp`] boundary.
pub(crate) fn contained_panics() -> u64 {
    CONTAINED_PANICS.load(Ordering::Relaxed)
}

/// A panic payload's message, as the default hook prints it.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no message".to_string())
}

impl Interp {
    /// The message of the panic that stopped a run of this interpreter, if
    /// one did; `None` for a healthy interpreter.
    ///
    /// A panic is a bug in pscat or in a host operator, never something a
    /// program can cause on purpose. When one happens inside
    /// [`run_str`](Interp::run_str), [`run_source`](Interp::run_source),
    /// [`begin_source`](Interp::begin_source) or [`step_n`](Interp::step_n),
    /// the call returns [`PsError::Panicked`] instead of unwinding into the
    /// host, and the interpreter is poisoned: each of those calls returns
    /// the same error from then on (`begin_source` queues nothing) and runs
    /// no PostScript. Drop it and make a new one to go on. What else an
    /// embedder may assume afterwards is in this module's "Panics" section.
    ///
    /// ```
    /// let mut interp = pscat::Interp::new();
    /// interp.register_operator("oops", |_| panic!("a host bug"))?;
    /// # let hook = std::panic::take_hook();
    /// # std::panic::set_hook(Box::new(|_| {}));
    /// let err = interp.run_str("1 oops").unwrap_err();
    /// # std::panic::set_hook(hook);
    /// assert_eq!(err, pscat::PsError::Panicked("a host bug".into()));
    /// assert_eq!(interp.poisoned(), Some("a host bug"));
    /// assert_eq!(interp.run_str("1 1 add").unwrap_err(), err);
    /// drop(interp);
    /// // Another interpreter on the thread is unaffected.
    /// pscat::Interp::new().run_str("1 1 add pop")?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn poisoned(&self) -> Option<&str> {
        self.poisoned.as_deref()
    }

    /// Run `f`, the body of a public entry that runs PostScript, so that a
    /// panic in it poisons this interpreter and comes back as
    /// [`PsError::Panicked`] instead of unwinding into the host (#1560).
    /// A poisoned interpreter runs nothing: `f` is not called.
    ///
    /// Only the outermost contained call catches. A host operator that runs
    /// a nested program on its own interpreter is inside the outer call, so
    /// its panic unwinds through the operator to the outer catch, and the
    /// operator cannot drop the error and let the outer program run on
    /// with state the panic left half-updated.
    ///
    /// `AssertUnwindSafe` is sound because nothing `f` can leave
    /// half-updated is relied on again: the interpreter is poisoned, so no
    /// later call runs it, and its accessors read data that is whole,
    /// though possibly stale (no `RefCell` stays borrowed: unwinding
    /// released every guard). What it shares with other interpreters on
    /// the thread is unwind-safe on its own: the name table's updates
    /// cannot be cut short (`name.rs`), the per-call scopes (`detached`,
    /// the shading sample cache, `guard::catch`) are restored by guards as
    /// the panic unwinds, the process-wide locks recover from poisoning, and
    /// the one counter a run leaves behind (the mesh work not yet charged)
    /// is cleared here.
    pub(crate) fn contained<T>(
        &mut self,
        f: impl FnOnce(&mut Interp) -> Result<T, PsError>,
    ) -> Result<T, PsError> {
        if let Some(message) = &self.poisoned {
            return Err(PsError::Panicked(message.clone()));
        }
        if self.contain_depth > 0 {
            // Nested: let the panic unwind to the outer catch. Poison on the
            // way through too, in case the host operator in between catches
            // the unwind itself: the interpreter must not run on then.
            struct PoisonIfUnwinding<'a>(&'a mut Interp);
            impl Drop for PoisonIfUnwinding<'_> {
                fn drop(&mut self) {
                    if std::thread::panicking() && self.0.poisoned.is_none() {
                        // The message is with the payload, which the
                        // operator holds; this one says what happened.
                        self.0.poisoned =
                            Some("a panic in a nested run, caught by a host operator".to_string());
                    }
                }
            }
            let guard = PoisonIfUnwinding(self);
            return f(guard.0);
        }
        self.contain_depth = 1;
        // The interpreter's own memory count runs only inside the outermost
        // entry (#1567), so another interpreter's run between two of ours is
        // never charged to this one.
        self.meter_run();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self)));
        self.contain_depth = 0;
        self.meter_park();
        // A nested run's panic that a host operator caught itself poisoned
        // this interpreter without unwinding to here: the run still fails.
        if let (Ok(_), Some(message)) = (&outcome, &self.poisoned) {
            let message = message.clone();
            return Err(self.note_contained_panic(message));
        }
        outcome.unwrap_or_else(|payload| {
            let message = panic_message(&*payload);
            // Dropping the payload runs its `Drop`, which could panic in
            // turn: contain that too, and forget a second payload rather
            // than drop it outside any catch.
            if let Err(again) =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(payload)))
            {
                std::mem::forget(again);
            }
            // The outer catch names the panic itself, over a nested run's
            // placeholder.
            Err(self.note_contained_panic(message))
        })
    }

    /// Leave this interpreter's contained panics out of the process-wide
    /// [`contained_panics`](crate::contained_panics) count (#1668). For an
    /// interpreter pscat runs for its own purposes and whose failure the
    /// caller absorbs, as the handwriting glyph discovery does: the panic
    /// still poisons this interpreter and still comes back to the caller as
    /// [`PsError::Panicked`], but it must not make the CLI exit 101 and
    /// write no output for a render that did not depend on it.
    pub(crate) fn uncount_panics(&mut self) {
        self.counts_panics = false;
    }

    /// What every contained panic does, whether it unwound to the outer
    /// catch or a host operator caught it in a nested run: poison this
    /// interpreter with `message`, clear the thread's per-run residue, and
    /// count it for the CLI's exit status.
    fn note_contained_panic(&mut self, message: String) -> PsError {
        crate::mesh::reset_pending();
        if self.counts_panics {
            CONTAINED_PANICS.fetch_add(1, Ordering::Relaxed);
            #[cfg(test)]
            COUNTED_ON_THREAD.with(|n| n.set(n.get() + 1));
        }
        self.poisoned = Some(message.clone());
        PsError::Panicked(message)
    }
}

/// #1560: a panic deep inside pscat, while it holds its own borrows, is
/// contained at the `Interp` boundary; the interpreter is poisoned; and
/// the other interpreters on the thread, which share its name table, keep
/// working, before and after it is dropped.
#[cfg(test)]
mod panic_tests {
    use crate::failpoint;
    use crate::{Interp, PsError};

    /// Disarm the failpoint even when an assertion fails.
    struct Disarm;
    impl Drop for Disarm {
        fn drop(&mut self) {
            failpoint::arm(None);
        }
    }

    /// The name table is per thread: each test starts from a fresh one.
    fn on_fresh_thread(f: impl FnOnce() + Send + 'static) {
        std::thread::spawn(f).join().expect("test thread");
    }

    fn page() -> Interp {
        let mut interp = Interp::with_page(16, 16).expect("valid page size");
        interp.capture_stdout();
        interp
    }

    /// The victim panics at failpoint `site` partway through a program that
    /// has a `gsave`, a transparency group, a `begin` and a `forall` open,
    /// while a bystander is in the middle of its own program.
    fn panic_at(site: &'static str, victim_program: &str) {
        let _disarm = Disarm;
        let mut bystander = page();
        bystander.begin_source(b"/acc 0 def 1 1 1000 { /acc exch acc add def } for acc =");
        assert!(
            bystander.step_n(100).expect("bystander runs"),
            "still running"
        );

        let mut victim = page();
        victim
            .run_str("(before) print /d 10 dict def")
            .expect("setup");
        failpoint::arm(Some(site));
        let err = victim.run_str(victim_program).unwrap_err();
        let message = format!("failpoint {site}");
        assert_eq!(err, PsError::Panicked(message.clone()));
        assert_eq!(err.name(), "panic");
        assert_eq!(victim.poisoned(), Some(message.as_str()));
        // Poisoned: every entry that runs PostScript returns the panic.
        assert_eq!(victim.run_str("1 1 add").unwrap_err(), err);
        victim.begin_source(b"1 1 add");
        assert_eq!(victim.step_n(10).unwrap_err(), err);
        // Its accessors still answer (stale but whole data).
        assert_eq!(victim.captured_stdout(), b"before");
        let _ = victim.open_group_count();
        let _ = victim.gsave_depth();
        crate::name::assert_consistent();

        // The bystander goes on, mid-program, and interns new names.
        while bystander.step_n(100).expect("bystander finishes") {}
        bystander
            .run_str("/brand-new-1560 7 def brand-new-1560 =")
            .expect("new names");
        assert_eq!(bystander.captured_stdout(), b"500500\n7\n");

        drop(victim);
        crate::name::assert_consistent();
        bystander
            .run_str("/after-drop-1560 8 def after-drop-1560 =")
            .expect("after the drop");
        let mut fresh = page();
        fresh
            .run_str("/x 3 def gsave x 2 mul = grestore")
            .expect("a new interpreter");
        assert_eq!(fresh.captured_stdout(), b"6\n");
        crate::name::assert_consistent();
    }

    /// A panic inside `put` while the dictionary's `RefMut` is held.
    #[test]
    fn a_panic_holding_a_dict_borrow_poisons_only_that_interpreter() {
        on_fresh_thread(|| {
            panic_at(
                "dict-put",
                "gsave << >> begingroup userdict begin \
                 [1 2 3] { d exch /k exch put } forall end endgroup grestore",
            );
        });
    }

    /// A panic inside the name table, while it is borrowed, leaves the
    /// name it was adding out of it altogether.
    #[test]
    fn a_panic_mid_intern_leaves_the_shared_table_whole() {
        on_fresh_thread(|| {
            panic_at(
                "intern",
                "gsave << >> begingroup userdict begin \
                 [1 2 3] { /never-seen-1560 exch def } forall end endgroup grestore",
            );
            assert_eq!(crate::name::lookup("never-seen-1560"), None);
            let n = crate::name::intern("never-seen-1560");
            assert_eq!(&*crate::name::resolve(n.id()), "never-seen-1560");
        });
    }

    /// A host operator that runs a nested program cannot swallow its
    /// panic: only the outermost entry catches, so the outer program stops
    /// too and the operator's code after the nested run never runs.
    #[test]
    fn a_nested_run_cannot_swallow_a_panic() {
        on_fresh_thread(|| {
            let _disarm = Disarm;
            let after = std::rc::Rc::new(std::cell::Cell::new(false));
            let mut interp = page();
            let seen = after.clone();
            interp
                .register_operator("nest", move |i| {
                    failpoint::arm(Some("dict-put"));
                    let _ = i.run_str("<< >> /k 1 put");
                    seen.set(true);
                    Ok(())
                })
                .expect("register");
            let err = interp.run_str("nest (unreached) print").unwrap_err();
            assert!(matches!(err, PsError::Panicked(_)), "{err:?}");
            assert!(!after.get(), "the operator went on after the panic");
            assert!(interp.poisoned().is_some());
            assert_eq!(interp.captured_stdout(), b"");
        });
    }

    /// A host operator that catches a nested run's unwind itself still
    /// leaves the interpreter poisoned, and the outer run fails.
    #[test]
    fn an_operator_catching_the_unwind_still_poisons() {
        on_fresh_thread(|| {
            let _disarm = Disarm;
            let mut interp = page();
            interp
                .register_operator("swallow", |i| {
                    failpoint::arm(Some("dict-put"));
                    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let _ = i.run_str("<< >> /k 1 put");
                    }));
                    assert!(caught.is_err(), "the nested panic unwinds to here");
                    Ok(())
                })
                .expect("register");
            // It stops right after the operator, not at the end of the slice.
            let err = interp.run_str("swallow (unreached) print").unwrap_err();
            assert!(matches!(err, PsError::Panicked(_)), "{err:?}");
            assert!(interp.poisoned().is_some());
            assert_eq!(interp.captured_stdout(), b"");
            assert!(matches!(
                interp.run_str("1 1 add").unwrap_err(),
                PsError::Panicked(_)
            ));
        });
    }

    /// A program cannot catch a panic with `stopped`, even one a host
    /// operator relays from another interpreter.
    #[test]
    fn stopped_does_not_catch_a_relayed_panic() {
        on_fresh_thread(|| {
            let mut interp = page();
            interp
                .register_operator("relay", |_| Err(PsError::Panicked("elsewhere".into())))
                .expect("register");
            let err = interp
                .run_str("{ relay } stopped (caught) print")
                .unwrap_err();
            assert_eq!(err, PsError::Panicked("elsewhere".into()));
            assert_eq!(interp.captured_stdout(), b"");
            // Relayed, not its own: this interpreter is not poisoned.
            assert_eq!(interp.poisoned(), None);
            interp.run_str("1 1 add pop").expect("still runs");
        });
    }
}
