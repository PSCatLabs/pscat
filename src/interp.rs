//! The interpreter: [`Interp`].
//!
//! Internally, the execution machine: operand stack, dictionary stack, and
//! an explicit execution stack.
//!
//! Execution uses an explicit stack of frames rather than host recursion,
//! for three reasons that all pay off in later stages:
//!
//! 1. Deeply recursive PostScript programs must not consume Rust call
//!    stack — depth is bounded by our own limit, and overflow becomes a
//!    catchable `execstackoverflow` instead of a process abort.
//! 2. The machine can be stepped one object at a time, which is the hook
//!    Stage 2's live rendering will drive (run N steps, present a frame).
//! 3. A procedure frame that has yielded its last element is popped
//!    *before* that element executes, so tail-recursive PostScript runs in
//!    constant execution-stack space for free.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::PsError;
use crate::font::{ShowCtx, ShowStep};
use crate::gfx::{DEFAULT_PAGE, Gfx, GraphicsState};
use crate::image::{ImageCtx, ImageStep};
use crate::lexer::{Lexer, Token};
use crate::limits::{Limits, LimitsError};
use crate::object::{
    Dict, ERROR_NAME_LIMIT, Num, Object, PsArray, PsString, SaveHandle, Value, cap_text,
};
use crate::ops;

/// Generous enough for any sane program (procedure calls in tail position
/// don't consume frames at all), small enough that runaway recursion is an
/// error rather than unbounded memory growth.
pub(crate) const EXEC_STACK_LIMIT: usize = 10_000;

/// The deepest the dictionary stack may be, permanent dictionaries included:
/// the `MaxDictStack` user parameter reads back this value (#1789).
pub(crate) const MAX_DICT_STACK: usize = 500;

/// Nesting cap for `{ { { ... } } }` at scan time; the scanner recurses per
/// nesting level, so this bounds Rust stack use on malicious input.
const PROC_NESTING_LIMIT: usize = 500;

/// `execute_resolved`'s `via` for an object that was not reached through a
/// name. No interned name has this id.
const NO_NAME: u32 = u32::MAX;
/// A `run` file's name as an error report shows it (issue #1043): capped
/// like an offending command, with `;` and `]` percent-escaped so a name
/// cannot forge the report's `; ` field separator or its ` ]%%` end
/// (`pscat-mcp` splits on both, #745), and CR/LF escaped so the report
/// stays one line (consumers read the first stderr line).
pub(crate) fn report_name(name: &str) -> String {
    cap_text(name, ERROR_NAME_LIMIT)
        .replace(';', "%3B")
        .replace(']', "%5D")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
}

/// The values the operand ledger keeps in place (#1047); an operator that
/// pops more spills to a `Vec`.
const LEDGER_SLOTS: usize = 8;
/// `op_tags`: a real, not an integer; the value was executable; the value
/// is in `op_objs`; a boolean.
const TAG_REAL: u8 = 1;
const TAG_EXEC: u8 = 2;
const TAG_OBJ: u8 = 4;
const TAG_BOOL: u8 = 8;

/// The object a ledger entry of `bits` and `tag` stands for.
fn ledger_value(bits: u64, tag: u8) -> Object {
    let value = if tag & TAG_BOOL != 0 {
        Value::Boolean(bits != 0)
    } else if tag & TAG_REAL != 0 {
        Value::Real(f64::from_bits(bits))
    } else {
        Value::Integer(bits as i64)
    };
    Object {
        value,
        executable: tag & TAG_EXEC != 0,
        readonly: false,
        noaccess: false,
        packed: false,
    }
}

/// How many innermost `run` frames an error report's `Run chain` names
/// before eliding to the outermost one (issue #1043).
const ERROR_CHAIN_LIMIT: usize = 8;

/// The most characters an interpreter reports as having no glyph (#1425).
const MISSING_GLYPH_NOTES: usize = 32;

/// What a procedure literal (an executable array met in a body) runs as,
/// so the step loop dispatches it like any operator (#864).
#[inline(never)]
fn proc_literal_op(it: &mut Interp) -> Result<(), PsError> {
    it.proc_literal()
}

/// A procedure literal (an executable array met in a body).
#[inline(always)]
fn is_proc_literal(o: &Object) -> bool {
    o.executable && matches!(o.value, Value::Array(_))
}

/// The body of procedure literal `o`, for a fused conditional to run.
#[inline(always)]
fn proc_body(o: &Object) -> Option<PsArray> {
    match &o.value {
        Value::Array(a) => Some(a.clone()),
        _ => None,
    }
}

/// The procedure literal `o` as the object pushed for it: executable, with
/// the access attributes of the slot it sits in.
#[inline(always)]
fn proc_literal_object(o: &Object) -> Option<Object> {
    match &o.value {
        Value::Array(_) => {
            let mut lit = o.clone();
            lit.executable = true;
            Some(lit)
        }
        _ => None,
    }
}

/// Whether procedure element `o` runs the operator named `op` (#864): `Some(
/// NO_NAME)` if it is that operator, `Some(id)` if it is the executable name
/// `name_id` and that name resolves to the operator in `dstack` right now,
/// `None` otherwise. Only the operator's own name is looked up, so other
/// names cost one compare.
#[inline(always)]
fn runs_operator(o: &Object, dstack: &[Rc<RefCell<Dict>>], op: &str, name_id: u32) -> Option<u32> {
    if !o.executable {
        return None;
    }
    // By the operator's name, not its function's address: the same
    // function can have several addresses, and two functions one. Every
    // operator object carries the name it is registered under in
    // systemdict. `op` is the name systemdict's own object carries, and
    // any copy of that object holds the same `&'static str`: equal
    // pointers (and lengths) mean equal names, so the fast check is never
    // wrong, and the text compare covers any other operator object.
    let is_op = |o: &Object| {
        o.executable
            && matches!(&o.value, Value::Operator(f) if std::ptr::eq(f.name, op) || f.name == op)
    };
    match &o.value {
        Value::Operator(_) => is_op(o).then_some(NO_NAME),
        Value::Name(n) if n.id() == name_id => dstack
            .iter()
            .rev()
            .find_map(|d| d.borrow().get_id_ref(name_id).map(is_op))
            .is_some_and(|b| b)
            .then_some(name_id),
        _ => None,
    }
}

/// The dictionaries that are always on the dictionary stack, bottom first:
/// systemdict, globaldict (#1159), userdict. `end` and `cleardictstack`
/// never go below them, and `countdictstack` is 3 at the start, as in gs.
pub(crate) const PERMANENT_DICTS: usize = 3;

/// The dictionaries behind four PLRM names (#1469): `statusdict`,
/// `serverdict`, `GlobalFontDirectory` (also named `SharedFontDirectory`)
/// and the one `1183615869 internaldict` returns. Each is empty at start, so
/// an `Interp` pays four small allocations and no table memory until a
/// program writes into one. None is on the dictionary stack.
///
/// A program can make any of them hold itself, and only `systemdict` points
/// at three of them, so `Drop for Interp` empties them like the permanent
/// dictionaries.
pub(crate) struct PlrmDicts {
    statusdict: Rc<RefCell<Dict>>,
    serverdict: Rc<RefCell<Dict>>,
    /// Global VM in gs (`gcheck` true), and `eq` to `SharedFontDirectory`.
    pub(crate) global_fonts: Rc<RefCell<Dict>>,
    /// Not reachable by any name: only `internaldict` hands it out.
    pub(crate) internal: Rc<RefCell<Dict>>,
}

impl PlrmDicts {
    fn new() -> Self {
        let new = || Rc::new(RefCell::new(Dict::new()));
        PlrmDicts {
            statusdict: new(),
            serverdict: new(),
            global_fonts: new(),
            internal: new(),
        }
    }

    /// Bind the names in `systemdict`, and fill `statusdict` (#1596).
    fn install(&self, system: &mut Dict) {
        for (name, dict) in [
            ("statusdict", &self.statusdict),
            ("serverdict", &self.serverdict),
            ("GlobalFontDirectory", &self.global_fonts),
            ("SharedFontDirectory", &self.global_fonts),
        ] {
            system.put(name.into(), Object::lit(Value::Dict(dict.clone())));
        }
        crate::ops::statusdict::install(&mut self.statusdict.borrow_mut(), system);
        // The one thing gs keeps in `serverdict` that pscat defines (#1270).
        self.serverdict.borrow_mut().put(
            "exitserver".into(),
            Object::exec(Value::Operator(crate::object::Operator {
                name: "exitserver",
                func: crate::ops::params::exitserver,
            })),
        );
    }

    fn all(&self) -> impl Iterator<Item = &Rc<RefCell<Dict>>> {
        [
            &self.statusdict,
            &self.serverdict,
            &self.global_fonts,
            &self.internal,
        ]
        .into_iter()
    }
}

/// The most bytes of a procedure's name a backtrace frame keeps
/// ([`crate::host::TraceFrame::procedure`]).
const TRACE_NAME_BYTES: usize = 256;

/// `name`, cut to [`TRACE_NAME_BYTES`] at a character boundary with `...`
/// after it: a backtrace is made after the limits stop looking, so it must
/// not copy a name of any size the program chose.
fn shorten_name(name: &str) -> String {
    if name.len() <= TRACE_NAME_BYTES {
        return name.to_string();
    }
    let mut cut = TRACE_NAME_BYTES;
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut out = String::with_capacity(cut + 3);
    out.push_str(&name[..cut]);
    out.push_str("...");
    out
}

/// A procedure frame popped as it issued its last element (a tail call),
/// with what identifies the moment: the execution stack's depth after the
/// pop and, when the frame under it is a procedure, that procedure's `pc`,
/// or when it is a scanner, where the token it last read starts. While the
/// last element runs, both still hold. Once anything else runs they do
/// not: a frame pushed or popped changes the depth, a step of the
/// procedure underneath advances its `pc`, a scanner underneath reads the
/// next token, and a loop frame underneath pushes its next body or pops
/// itself.
struct TailCall {
    body: PsArray,
    depth: usize,
    /// The procedure underneath's `pc`, or the scanner underneath's token
    /// offset; `usize::MAX` under anything else.
    parent_pc: usize,
}

/// Whose `def` is running, for the lint's library-name trace (#1456).
enum DefOrigin {
    /// Written in the program's own text, on this line.
    Program(u32),
    /// Written in a `run` file.
    Library,
    /// Not told at constant cost.
    Unknown,
}

enum Frame {
    /// Tokens being scanned incrementally from program source.
    Scanner(Lexer),
    /// A procedure (executable array) being executed element by element.
    Proc { body: PsArray, pc: usize },
    /// `repeat`: run the body `remaining` more times.
    Repeat { body: PsArray, remaining: i64 },
    /// `loop`: run the body until `exit` (or an error) unwinds it.
    Loop { body: PsArray },
    /// `for`: push the control value, run the body, advance, repeat.
    For { body: PsArray, control: ForControl },
    /// `forall`: push element(s), run the body, advance.
    Forall { body: PsArray, src: ForallSrc },
    /// `pathforall`: one path element per step — push its user-space
    /// coordinates, run the matching proc (move/line/curve/close).
    /// The path is snapshotted at operator time; holds no external
    /// state, so unwinding needs no cleanup.
    PathForall {
        elems: Vec<PathForallEl>,
        idx: usize,
        /// moveto, lineto, curveto, closepath procs, in that order.
        procs: Box<[Object; 4]>,
    },
    /// The boundary a `stopped` context plants: reached normally, it pops
    /// and pushes `false`; `stop` (or a recoverable error) unwinds to it
    /// and pushes `true`.
    StopMark,
    /// The show family: one glyph per step; Type 3 glyphs and kshow
    /// procs run as ordinary frames above this one (see `crate::font`).
    Show(Box<ShowCtx>),
    /// image/imagemask/colorimage accumulating sample data; procedure
    /// data sources run as frames above (see `crate::image`).
    Image(Box<ImageCtx>),
    /// A one-shot continuation: an operator that must run a PostScript
    /// procedure mid-flight (a Separation tint transform) parks its
    /// completion here and pushes the procedure above; when the
    /// procedure finishes, the continuation consumes its results.
    /// Holds no external state, so unwinding needs no cleanup.
    PostOp(PostOp),
    /// A pattern's `PaintProc` running at the pattern's first use (#1038,
    /// #1341). Reached, the tile is made and the operands the marking
    /// operator had put back; unwound, the capture is dropped and the page
    /// put back (`Gfx::abort_pattern`), leaving the pattern to run again at
    /// its next use.
    Pattern(Box<PatternRun>),
    /// An `execform` PaintProc running (#1271). Reached, the form's work is
    /// done (the operand clean-up, the `grestore`); unwound, the operands
    /// the form had come back and so does the graphics state.
    Form(Box<FormRun>),
    /// `--profile` (issue #737): planted under the body of a procedure
    /// called through a name. Reached, or unwound, it closes that call in
    /// the profiler. Only exists while profiling.
    ProfReturn,
}

/// What `next_item` hands the step loop.
enum Item {
    /// An object scanned from source, to execute (or push).
    Obj(Object),
    /// A procedure frame with an element left is on top: the step loop
    /// runs that element with [`Interp::proc_step`], in this same step
    /// (#863). Procedure elements never pass through `next_item`'s
    /// `Action` machinery. Also returned, with a loop frame on top, when a
    /// run of `EMPTY_RUN` empty-body iterations pauses (#900); `proc_step`
    /// then finds no procedure and the step does nothing more.
    Proc,
}

/// What [`Interp::proc_step`] did with the top of the execution stack.
enum ProcStep {
    /// A procedure element that is an operator: call it. In the plain loop
    /// a procedure literal comes as `Op(proc_literal_op)` too (#864).
    Op(crate::object::OpFn),
    /// A procedure element that is an executable name: look it up and run it.
    Name(u32),
    /// A procedure literal, to push with [`Interp::proc_literal`]: what
    /// `proc_step::<true>` returns for one, so `--profile-ops` can tell it
    /// from an operator. The plain loop gets it as
    /// `Op(proc_literal_op)` (#864), so it has no arm of its own there.
    Lit,
    /// A procedure element that is an executable string or file: it runs
    /// as source, as in Ghostscript, via [`Interp::proc_source`].
    Src,
    /// A procedure element that is pushed (a literal other than a
    /// procedure body): already on the operand stack.
    Pushed,
    /// The top frame is not a procedure: take the general path.
    Other,
}

pub(crate) enum PostOp {
    /// A Separation tint transform finished: pop the alt-space
    /// components it produced and make them the current color (the
    /// color space itself stays Separation).
    /// With a CIE-based alternate (#1731) the components go through it.
    SeparationColor {
        alt_ncomp: u32,
        cie: Option<Rc<crate::cie::Space>>,
    },
    /// `settransfer`/`setcolortransfer` sampling their procedures (#1267):
    /// stays on the execution stack, calling the next procedure each time it
    /// is reached, until every table is made. Holds no external state: the
    /// transfer is installed only when the last procedure has run.
    Transfer(Box<crate::transfer::Run>),
    /// `setscreen`, `setcolorscreen` and `sethalftone` calling their spot
    /// functions (#1268): stays on the execution stack, making the next call
    /// each time it is reached. The screen is installed when the last has run.
    Screen(Box<crate::screen::Run>),
    /// A DeviceN tint transform being sampled (#1275): stays on the
    /// execution stack, making the next call each time it is reached, and
    /// does what the run is for when the last point is in.
    Tint(Box<crate::tint::Run>),
    /// A decode filter's data-source procedure has run (#1697): its string is
    /// the data, and the operator that asked for it runs again.
    Feed(Box<FeedRun>),
    /// A CIE-based space's procedures being sampled (#1698): stays on the
    /// execution stack, making the next call each time it is reached; the
    /// space is installed when the last is in (`Interp::finish_cie`).
    Cie(Box<crate::cie::Run>),
}

/// A data-source procedure running for a decode filter that ran out of data.
pub(crate) struct FeedRun {
    feed: Rc<crate::file::ProcFeed>,
    /// The operand stack's depth when the procedure was called: it must
    /// leave exactly one object above it, a string (gs says `typecheck`
    /// for anything else, an empty procedure included).
    depth: usize,
}

/// A `PaintProc` running at a pattern's first use (#1341).
pub(crate) struct PatternRun {
    lazy: Rc<crate::pattern::LazyPattern>,
    /// The operand stack's depth under the operands `saved` holds.
    keep: usize,
    /// The top operands as the marking operator left them (it has not
    /// popped any): gs gives the `PaintProc` the dictionary above them,
    /// and the operator finds them as it left them.
    saved: Vec<Object>,
}

/// An `execform` PaintProc running (#1271).
pub(crate) struct FormRun {
    /// The operands as `execform` found them, the form on top, or the top
    /// [`FORM_KEEP`] of them.
    saved: Vec<Object>,
    /// The operand stack's depth under `saved`.
    keep: usize,
}

/// How many operands `execform` keeps a copy of, to put back when its form
/// fails: the top 256 of the stack. A PaintProc is given the whole stack, as
/// in gs. When a failure comes the first `keep` operands are taken to be
/// what they were: a PaintProc that pops below the copy and pushes the stack
/// back above it, or one that changes the operands under the copy and leaves
/// the stack as deep, is not undone (the stack is cut to `keep` and the copy
/// put on top of it). One that leaves the stack *shallower* than `keep` is
/// left as it left it.
const FORM_KEEP: usize = 256;

/// Forms nested this deep are never refused for the pixels of their clip
/// masks ([`Interp::form_preflight`]); deeper ones are held to
/// [`crate::pattern::MAX_NESTED_PIXELS`] together. A page is at most 8000
/// pixels a side (64 million), so four masks are at most 256 MB: a form
/// inside a form (inside a form ...) works on any page pscat makes, and a
/// form that paints itself is stopped there, where gs's own depth would be
/// gigabytes.
const FORM_NESTING_FLOOR: usize = 4;

/// Most forms open at once: a form whose PaintProc paints itself stops here
/// with `execstackoverflow`, as gs does at its own depth (308 there), and
/// as a pattern that names itself does at [`crate::pattern::MAX_CAPTURE_DEPTH`].
/// Each open form holds a `gsave` level and a page-sized clip.
const MAX_FORM_DEPTH: usize = 64;

/// What the memory limit is asked for each table slot of a form dictionary's
/// snapshot: the entry, its key and a control byte, doubled for the load
/// factor.
const FORM_DICT_SLOT_BYTES: usize = 2 * (std::mem::size_of::<Object>() + 8 + 1);

/// How many operands `execform`'s clean-up looks at between two looks at the
/// limits, and the steps it charges for them.
const FORM_SCAN_CHUNK: usize = 1024;

/// How many operands a pattern's `PaintProc` start keeps a copy of, to put
/// back when the tile is made or the program is stopped by a limit (#1505): the
/// top 256 of the stack, as `execform`'s [`FORM_KEEP`]. A `PaintProc` is given
/// the whole stack, as in gs; one that takes operands below the copy loses
/// them (the stack is cut to what is under the copy and the copy put on top).
const PATTERN_KEEP: usize = 256;

/// One `pathforall` element, coordinates already in user space.
pub(crate) enum PathForallEl {
    Move(f64, f64),
    Line(f64, f64),
    Curve([f64; 6]),
    Close,
}

pub(crate) enum ForallSrc {
    /// Elements are fetched live, so mutation mid-loop is visible —
    /// matching PostScript.
    Array(PsArray, usize),
    /// Bytes pushed as integers.
    Str(PsString, usize),
    /// Dict pairs are snapshotted when `forall` starts; the PLRM leaves
    /// order and mid-loop mutation behavior unspecified. The dictionary is
    /// kept for `execstack` to show (#1468).
    Pairs(Rc<RefCell<Dict>>, Vec<(Object, Object)>, usize),
}

pub(crate) struct ForControl {
    current: f64,
    increment: f64,
    limit: f64,
    /// All three operands were integers, so the pushed control values are
    /// integers too, per the PLRM.
    integral: bool,
}

impl ForControl {
    pub(crate) fn new(initial: Num, increment: Num, limit: Num) -> Self {
        let integral = matches!(
            (initial, increment, limit),
            (Num::Int(_), Num::Int(_), Num::Int(_))
        );
        ForControl {
            current: initial.to_f64(),
            increment: increment.to_f64(),
            limit: limit.to_f64(),
            integral,
        }
    }

    /// A zero increment never finishes — that matches PostScript, where
    /// such a loop runs until `exit`.
    fn finished(&self) -> bool {
        if self.increment >= 0.0 {
            self.current > self.limit
        } else {
            self.current < self.limit
        }
    }

    fn value(&self) -> Object {
        self.number(self.current)
    }

    fn number(&self, v: f64) -> Object {
        if self.integral {
            Object::int(v as i64)
        } else {
            Object::real(v)
        }
    }

    /// The next control value, the increment and the limit, as `execstack`
    /// shows them (gs 10.07.1: `1 2 9 { ... } for` shows `3 2 9` in the
    /// first pass).
    fn parts(&self) -> [Object; 3] {
        [
            self.number(self.current),
            self.number(self.increment),
            self.number(self.limit),
        ]
    }
}

/// One undo entry in the save/restore journal: the whole backing store
/// of an array or dict as it was when first mutated at the current save
/// level (object-granularity copy-on-write — see `docs/dev/VM.md`). Strings are
/// exempt from restore per PLRM §3.7.3.2, so they never appear here.
enum JEntry {
    Array {
        data: Rc<crate::object::ArrayStore>,
        old: Vec<Object>,
    },
    Dict {
        dict: Rc<RefCell<Dict>>,
        old: Dict,
    },
    /// A `gstate` object overwritten by `currentgstate` or `copy` (#394).
    GState {
        gs: Rc<RefCell<crate::gfx::GraphicsState>>,
        old: Box<crate::gfx::GraphicsState>,
    },
}

impl JEntry {
    /// The storage pointer a save record's `seen` set keys this entry by.
    fn key(&self) -> usize {
        match self {
            JEntry::Array { data, .. } => Rc::as_ptr(data) as usize,
            JEntry::Dict { dict, .. } => Rc::as_ptr(dict) as usize,
            JEntry::GState { gs, .. } => Rc::as_ptr(gs) as usize,
        }
    }

    /// The VM epoch the container was made in; 0 (older than every save)
    /// for a `gstate` object, which carries no stamp.
    fn born(&self) -> u64 {
        match self {
            JEntry::Array { data, .. } => data.born(),
            JEntry::Dict { dict, .. } => dict.try_borrow().map_or(0, |d| d.born()),
            JEntry::GState { .. } => 0,
        }
    }
}

/// The VM epoch a dictionary was made in, for the journal's skip rule; 0
/// (journal it) if it is borrowed for writing, which no caller does.
fn dict_born(d: &Rc<RefCell<Dict>>) -> u64 {
    d.try_borrow().map_or(0, |d| d.born())
}

/// The interpreter-side record behind a `save` object.
struct SaveRecord {
    handle: Rc<SaveHandle>,
    /// The VM epoch this save opened (#1762): an array or dictionary stamped
    /// with it or a later one was made after the save, so while this is the
    /// innermost save the journal copies none of its changes.
    epoch: u64,
    /// Journal length at save time; restore undoes back to here.
    journal_mark: usize,
    embedded_font_count: usize,
    /// `setpacking` is VM state: `restore` brings the old mode back.
    packing: bool,
    /// Backing-store pointers already journaled at this level. The
    /// journal entry keeps the `Rc` alive, so pointer reuse can't alias.
    seen: HashSet<usize>,
    /// Graphics snapshot (same mechanism as Type 3 glyph contexts):
    /// restore = grestoreall to the save point.
    gfx_depth: usize,
    gfx_state: Box<GraphicsState>,
    /// `setobjectformat` is VM state: `restore` brings the old value back.
    object_format: u8,
    /// The user parameters (#1270) are local VM in gs: `restore` brings the
    /// saved set back. Shared with the live set until the first write.
    user_params: Rc<Vec<crate::ops::params::PVal>>,
}

/// A PostScript interpreter with its own page, stacks and virtual memory.
///
/// Run a program with [`run_str`](Self::run_str) or
/// [`run_source`](Self::run_source), then read what it drew with
/// [`pages`](Self::pages) (or [`svg_pages`](Self::svg_pages) /
/// [`pdf_document`](Self::pdf_document) when those were enabled first).
/// State persists between runs, the way it does in a REPL: a second
/// `run_str` sees what the first one defined, and draws on the same page.
///
/// ```
/// let mut interp = pscat::Interp::new(); // US Letter, 612x792 points, 72 dpi
/// interp.run_str("/square { dup mul } def")?;
/// interp.capture_stdout();
/// interp.run_str("7 square ==")?;
/// assert_eq!(interp.captured_stdout(), b"49\n");
/// # Ok::<(), pscat::PsError>(())
/// ```
///
/// Not `Send`: see the [crate docs](crate#threads).
pub struct Interp {
    pub(crate) ostack: Vec<Object>,
    /// The closures behind the operators a host registered
    /// ([`Interp::register_operator`], `src/host.rs`), by slot, and the
    /// name each slot was registered under.
    pub(crate) host_ops: Vec<crate::host::HostOp>,
    pub(crate) host_op_names: Vec<&'static str>,
    /// This interpreter's identity among those in the process, which a
    /// [`host::Opaque`](crate::host::Opaque) carries so that one cannot be
    /// pushed into another interpreter (whose host operator slots, save
    /// levels and so on are not its own).
    pub(crate) host_id: u64,
    /// Steps of host-side copies that could not borrow the interpreter
    /// mutably ([`Interp::lookup`]), charged at the next look at the limits
    /// (`sync_decode_budget`).
    pub(crate) host_steps_pending: std::cell::Cell<u64>,
    /// The host's stop flag ([`Interp::set_interrupt`]).
    pub(crate) interrupt: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// The message of the panic that stopped a run, once one has: this
    /// interpreter then runs nothing more ([`Interp::poisoned`], #1560).
    pub(crate) poisoned: Option<String>,
    /// Whether a panic this interpreter contains counts toward the process's
    /// [`contained_panics`](crate::contained_panics), the CLI's exit-101
    /// latch. False only for an interpreter pscat runs for itself whose
    /// failure the caller absorbs (the handwriting glyph discovery, #1668),
    /// so its panic cannot suppress a render that does not depend on it.
    pub(crate) counts_panics: bool,
    /// How many contained entries (`run_source`, `begin_source`,
    /// `step_n`) are running now: only the outermost catches a panic, so a
    /// host operator that runs a nested program cannot swallow it.
    pub(crate) contain_depth: u32,
    /// The procedures that were running when the last uncaught error left
    /// the machine, innermost first ([`Interp::error_details`]).
    pub(crate) error_trace: Vec<crate::host::TraceFrame>,
    /// The procedure whose frame was most recently popped as it issued its
    /// last element, for the backtrace: without it the commonest error
    /// site, the last operator of a procedure, would have no frame. Kept by
    /// moving the body here where it used to be dropped, so the step loop
    /// does the same work it did. See [`TailCall`].
    tail: Option<TailCall>,
    dstack: Vec<Rc<RefCell<Dict>>>,
    estack: Vec<Frame>,
    /// Mutation journal + live save records. Empty save stack = no
    /// journaling (the common, zero-overhead path).
    journal: Vec<JEntry>,
    save_stack: Vec<SaveRecord>,
    /// `setglobal`'s allocation mode and the modes `save` recorded (#1146).
    pub(crate) vm_mode: crate::ops::vm::VmMode,
    /// User and system parameters (#1270).
    pub(crate) params: crate::ops::params::ParamState,
    /// `globaldict` (#1159): the dictionary that stands in for global VM.
    /// Always on the dictionary stack, under userdict; `restore` never rolls it back.
    pub(crate) globaldict: Rc<RefCell<Dict>>,
    /// The dictionaries pscat defines for PLRM names (#1469), kept here so
    /// `Drop` can empty them and `gcheck` can recognise the global one.
    pub(crate) plrm_dicts: PlrmDicts,
    pub(crate) quit_requested: bool,
    /// The program ran to its end and a cap it had passed was read after
    /// (#1736): [`ErrorDetails::completed`](crate::host::ErrorDetails::completed).
    /// Cleared when the next program is queued.
    pub(crate) finished_past_cap: bool,
    /// The most recently executed name (interned id — resolving to
    /// text only happens at error time), for `OffendingCommand`.
    last_name: Option<u32>,
    /// The interned ids of the names `if` and `ifelse` (#864's fused
    /// conditionals).
    if_id: u32,
    ifelse_id: u32,
    /// The names systemdict's `if` and `ifelse` operator objects carry:
    /// every copy of them (a bound body's) holds the same `&'static str`,
    /// so [`runs_operator`] matches them by pointer before comparing text.
    if_name: &'static str,
    ifelse_name: &'static str,
    /// Fused steps run (#864); see [`Interp::fused_steps`].
    fused_steps: u64,
    /// Steps left in the running slice after the current one (#864): a
    /// fused run of several elements is charged here. Each step loop sets
    /// it on entry (`step_n_timed` to zero, so it never fuses); nothing
    /// runs a step loop from inside an operator, so it is not reentered.
    slice_left: usize,
    /// The budget of the running slice (#1213): `slice_budget - slice_left`
    /// is the steps it has run, which the step cap counts the moment an
    /// operator looks at it, not at the end of the slice. Equal to
    /// `slice_left` between slices, so it then reads zero.
    slice_budget: usize,
    /// The error most recently caught by a `stopped`, kept so that a
    /// `stop` which reaches the top level can report it the way
    /// Ghostscript's outermost job wrapper does (issue #142).
    ///
    /// A payload cache, not the authority on which error is pending:
    /// `$error` is that, since it is a VM dict a `restore` rolls back
    /// while this field is not. This supplies only what `$error` has
    /// nowhere to keep — `syntaxerror`'s detail — and only when the two
    /// still agree on the error's name.
    caught_error: Option<PsError>,
    /// The offending object an `errordict` handler was run on (issue
    /// #372), waiting for `recover`/`record_error` to put it in
    /// `$error /command` as is. Ghostscript keeps the object itself
    /// (`(abc)`, `/foo`, `2`), not a name. Consumed by the next error,
    /// caught or not, so a REPL cannot carry it into an unrelated one.
    error_command: Option<Object>,
    /// The line most recently scanned from the main program source or a
    /// `run` file (issues #17, #1043) — `None` when no line is known.
    /// Scanning an eexec stream or executable string leaves it as it was
    /// (see `Lexer::line`). Sticky across procedure calls: an error deep
    /// inside a previously-defined procedure is attributed to the line
    /// that most recently touched real source text, not the procedure's
    /// original definition site — this interpreter doesn't tag objects
    /// with a source position.
    last_line: Option<usize>,
    /// The `run` file `last_line` belongs to (issue #1043); `None` when it
    /// is a line of the main program.
    last_file: Option<Rc<str>>,
    /// The operator-name shadows seen as `def` and `store` ran, when
    /// [`Interp::trace_operator_shadows`] turned tracing on (issue #1109);
    /// `None` otherwise, which costs `def` one branch.
    shadow_trace: Option<Box<crate::lint::ShadowTrace>>,
    /// The strings of UTF-8 text a show gave a byte-mode font, when
    /// [`Interp::trace_utf8_text`] turned tracing on (issue #1412); `None`
    /// otherwise, which costs `begin_show` one branch.
    utf8_text_trace: Option<Box<crate::lint::Utf8TextTrace>>,
    /// Where the procedure bodies scanned from the main program and `run`
    /// files were written (#1405): what a backtrace frame's line and file
    /// are read from, and the lint's def sites. Behind a pointer to keep
    /// the interpreter's hot fields where they were. See `srcpos.rs`.
    source_lines: Box<RefCell<crate::srcpos::BodyLines>>,
    /// `source_lines`' generation, shared so the traced step loop reads it
    /// without borrowing the table (#1366).
    src_gen: Rc<std::cell::Cell<u32>>,
    /// The file the CLI gave as the main program (issue #1056), for
    /// `currentfilename`. Kept apart from `Lexer::run_name` so that a
    /// main-program line stays a bare number in error reports. Set only
    /// by [`Interp::set_main_file_name`]; `None` for `-e`, stdin and
    /// library users.
    main_file_name: Option<Rc<str>>,
    /// The operand-stack depth at each source token, when
    /// [`Interp::trace_stack_leaks`] turned it on (issue #1081), so
    /// `[stack-leak]` can name the line that left the oldest item. `None`
    /// otherwise, which costs `sync_scan_line` one branch.
    stack_trace: Option<Box<crate::lint::StackTrace>>,
    /// Whether `step_n` runs a slice in the instrumented copy of the step
    /// loop, `step_n_timed`: `--profile-ops` times operators, or `--lint`
    /// traces stack leaks (#1366). One flag, so the plain path tests one byte.
    instrumented: bool,
    /// Operator names a program tried to overwrite in the read-only
    /// systemdict (issue #1337), with the type of value it tried to store:
    /// the `[shadowed-operator]` lint reports them, since the store itself
    /// no longer leaves a mark on systemdict. Filled only on the refusal
    /// path, and bounded by the number of operators.
    refused_system_stores: std::collections::HashMap<u32, (crate::name::PsName, &'static str)>,
    /// The `run` frames open when the last uncaught error left the machine
    /// (issue #1043), innermost first: `(file, line)`, `None` for the
    /// main program. Taken in `step_n` before it unwinds the execution
    /// stack (limit errors included); its innermost entry is the location
    /// `error_report` gives. Cleared by `begin_source` and by a top-level
    /// `stop`, so it never outlives the error it describes.
    error_chain: Vec<(Option<Rc<str>>, usize)>,
    /// The font names `findfont` has already printed a stand-in note for
    /// (issue #728), so a `save`/`restore` loop warns once per name per
    /// interpreter, not once per call.
    pub(crate) font_notes_shown: std::collections::HashSet<String>,
    /// The missing-glyph notes (#1425) given so far, one per character, up
    /// to [`MISSING_GLYPH_NOTES`]; then one note that the rest go unsaid.
    missing_glyph_notes: usize,
    /// The notes `findfont` raised for substituted pack faces this run,
    /// one per name, newline-joined. The wasm build has no stderr, so
    /// the npm package reads them here (`Renderer.warnings`, issue #750).
    pub(crate) font_warnings: String,
    /// State for `rand`/`srand`/`rrand`. Deterministic by default —
    /// reproducible art is a feature here, not a bug.
    pub(crate) rand_state: i64,
    /// When set, every `srand` call ignores its operand and reseeds
    /// with this value instead (issue #21's `--sweep-seed`) — lets a
    /// sweep drive the RNG on found art that hardcodes its own
    /// `N srand` line, with no source edit needed. The exception is an
    /// `srand` of a value `rrand` handed out under the override (a
    /// saved stream coming back, issue #202), which restores it exactly.
    /// `seed_override_fired`
    /// records whether an override actually intercepted a call (or
    /// sampled the override-seeded noise table, see `noise_from_override`),
    /// so a sweep over a script that never calls `srand` or samples noise
    /// can be flagged instead of silently producing identical frames.
    pub(crate) seed_override: Option<i64>,
    /// The permutation table the noise operators sample (`noiseseed`,
    /// issue #734). Separate from `rand_state`, so noise never moves a
    /// `rand` sequence.
    pub(crate) noise_perm: [u8; 256],
    /// `noise_perm` was built from the seed override (issue #753), and the
    /// program has not called `noiseseed` since. A program's own
    /// `noiseseed` clears it and keeps its own table; sampling the table
    /// while it is set counts as the override firing.
    pub(crate) noise_from_override: bool,
    pub(crate) seed_override_fired: bool,
    /// `setpacking` flag — tracked, but packed arrays are ordinary
    /// arrays here (ops/level2.rs).
    pub(crate) packing: bool,
    /// `setobjectformat` (#733): 0 off, 1 to 4 the binary object sequence
    /// byte order. Starts at 2 (IEEE, low byte first) on every platform,
    /// which is Ghostscript's default on a little-endian host.
    pub(crate) object_format: u8,
    /// `usertime`'s zero point.
    pub(crate) clock: crate::clock::Clock,
    /// What `usertime` and `realtime` read (#1566): the wall clock unless a
    /// host chose otherwise. The run's own time limit does not read it.
    pub(crate) clock_source: crate::clock::ClockSource,
    /// Non-Font resource categories (ops/level2.rs). Font shares
    /// FontDirectory instead.
    resources: crate::ops::level2::CategoryMap,
    /// The instances defined in global VM: `restore` does not undo them
    /// (gs's `.Instances` against `.LocalInstances`, #1602).
    pub(crate) global_resources: crate::ops::level2::CategoryMap,
    /// The built-in instances of a resource category (the listed categories,
    /// the fifteen encodings): made on first use, never undefined (#1602).
    pub(crate) builtin_resources: crate::ops::level2::CategoryMap,
    /// The default colour rendering dictionary (#1269), built when first
    /// asked for: what `currentcolorrendering` gives with none set and the
    /// `/DefaultColorRendering` instance of the `ColorRendering` category.
    pub(crate) default_crd: Option<Object>,
    /// CIE-based spaces already sampled (#1698), most recently used last, at
    /// most `cie::CACHE_SIZE`: a space equal by content to one of them is not
    /// sampled again (gs keeps the profiles it makes from them).
    pub(crate) cie_cache: Vec<(crate::cie::Key, Rc<crate::cie::Space>)>,
    /// A CIE-based space sampled for an operator that runs again next
    /// (#1731: an alternate, a Pattern base, a shading's space), with the
    /// array it was set from; the operator finds it by that array
    /// (`ops::color::cie_ready`) and empties the slot when it goes on. An
    /// error or `stop` empties it too (`unwind_all`, `do_stop`).
    pub(crate) pending_cie: Option<(Object, Rc<crate::cie::Space>)>,
    /// The initial black-generation and undercolor-removal procedure
    /// (`{pop 0}`), one object for both, built when first read back (#1269).
    pub(crate) default_bg_ucr: Option<Object>,
    /// Patterns `makepattern` made (#1038), by the address of the pattern
    /// dictionary it returned. The weak reference tells a live entry from
    /// one whose dictionary is gone (and whose address may be reused);
    /// dead entries are dropped as new ones come.
    pub(crate) patterns: std::collections::HashMap<
        usize,
        (std::rc::Weak<RefCell<Dict>>, crate::pattern::PatternRef),
    >,
    /// How many `execform` PaintProcs are running (#1271): the open
    /// [`Frame::Form`]s. Counted up when one is pushed and down when it
    /// leaves, by completion, a stop or an abort alike.
    form_depth: usize,
    /// Set by the CLI's single-run path: dropping this `Interp` leaves the
    /// dictionary graph alone (see `Drop for Interp`).
    keep_dicts_on_drop: bool,
    /// Set by the CLI: `Drop` leaves a timed run's buffered stdout to the
    /// process's own flushes (#1457). See
    /// [`leave_stdout_to_process`](Interp::leave_stdout_to_process).
    leave_stdout: bool,
    /// When set, `=`, `==`, `stack`, `pstack` and `print` append here
    /// instead of writing to the process's stdout (issue #252). The
    /// browser build turns it on, since a wasm32 module has no stdout,
    /// so the playground can show what a program prints. Off by default:
    /// the CLI, REPL and MCP server keep writing straight to stdout.
    stdout_capture: Option<Vec<u8>>,
    /// Set once the capture buffer has dropped output and carries the
    /// truncation note; later writes are discarded.
    stdout_truncated: bool,
    /// How full Ghostscript's 128-byte `%stdout` and `%stderr` buffers would
    /// be after what the program wrote (#1685): an encode filter writing to
    /// one is given the room gs's is, since `ASCIIHexEncode`'s line breaks
    /// depend on it. A model only: output here is never held back by it.
    pub(crate) gs_stdio_fill: [Cell<usize>; 2],
    /// What fd 1 and fd 2 are, for the timed path (#1457): looked at on
    /// the first write of a run, not before (a host may move the
    /// descriptors between runs), and forgotten when the next run starts.
    #[cfg(unix)]
    fd_kinds: Cell<[Option<crate::timed_write::FdKind>; 2]>,
    /// When set, what the program writes to stderr (`(%stderr)` files,
    /// `handleerror`, `findfont`'s stand-in notes) is dropped; the notes
    /// still collect in `font_warnings`. `pscat --bands` sets it on every
    /// band but the top one (#877).
    quiet_stderr: bool,
    /// Caps on the running program (issue #604); `Limits::none()` unless
    /// `set_limits` was called, and then every limit check is skipped.
    limits: Limits,
    /// The most device pixels a page `setpagedevice` makes may have
    /// (`--max-pixels`, #909); `None` leaves only the 8000-a-side ceiling.
    pub(crate) max_page_pixels: Option<u64>,
    /// `setpagedevice` keys already warned about as unsupported, and
    /// whether an explicit page's refusal was noted (#909): each once.
    pub(crate) page_device_notes: std::collections::HashSet<String>,
    /// How `kernelimage` runs its procedure (`.kernelmode`, #742).
    pub(crate) kernel_mode: crate::kernel::KernelMode,
    /// `.kernelmath /fast` (#1100): `sin`, `cos` and `atan` vectorised
    /// in `kernelimage`'s compiled kernels. On unless `PSCAT_KERNEL_MATH`
    /// is `exact` ([`crate::kernel::default_fast_math`]).
    pub(crate) kernel_fast_math: bool,
    /// `.kernelshare`: when the kernel compiler shares procedure bodies.
    pub(crate) kernel_share: crate::kernel::compile::ShareMode,
    /// `.kernelcaps`: the kernel compiler's size caps (a test hook).
    pub(crate) kernel_caps: [usize; 3],
    /// Reasons a `kernelimage` procedure did not compile, each noted once.
    pub(crate) kernel_notes: std::collections::HashSet<String>,
    /// `kernelimage` calls finished by the compiled path, by it with some
    /// pixels left to the interpreter, and wholly by the interpreter
    /// (`.kernelstats`).
    pub(crate) kernel_stats: (i64, i64, i64),
    /// Steps run by the current program (`begin_source` zeroes it).
    steps_used: u64,
    /// Starts when the current program does; read only when `limits` has a
    /// time cap.
    run_clock: crate::clock::Clock,
    /// Process heap bytes when `set_limits` ran: the process-wide memory
    /// cap counts growth from here.
    mem_base: usize,
    /// This interpreter's own heap count (#1567, `Limits::max_interp_memory`):
    /// running inside the outermost contained entry, parked between them.
    imeter: crate::limits::InterpMeter,
    /// Loop iterations until the next `poll_slow` (see `tick`).
    poll_in: u32,
    /// The limits as the decode filters this interpreter makes see them,
    /// and the bytes they decoded since the last look (#1187). Every
    /// `filter` and `eexec` gets a handle; `sync_decode_budget` takes the
    /// bytes as steps and refreshes the probe wherever the limits are read.
    decode_budget: Rc<crate::limits::DecodeBudget>,
    /// Where a decode filter whose data source is a procedure asks to have it
    /// run (#1697): see [`crate::file::ProcFeed`]. Read only when a step
    /// ended in [`PsError::NeedInput`].
    feed_slot: crate::file::FeedSlot,
    /// Directories the program may write files in (issue #740); empty
    /// unless `set_write_roots` was called.
    write_roots: crate::write_roots::WriteRoots,
    /// Directories the program may read files from (issue #763); `None`
    /// (the default) reads wherever the search order finds a file.
    read_roots: Option<crate::read_roots::ReadRoots>,
    /// Named in-memory files served to `run` and `file` (#1407); empty
    /// unless a host called `add_virtual_file`.
    pub(crate) virtual_files: crate::virtual_files::VirtualFiles,
    /// Disk files the program has open for writing (issue #762), weakly:
    /// a file nothing refers to any more drops, closing its descriptor and
    /// flushing itself. Counted against [`MAX_OPEN_OUTPUT_FILES`] and
    /// flushed together by [`Interp::flush_outputs`].
    open_outputs: Vec<std::rc::Weak<RefCell<crate::file::PsFile>>>,
    /// Set by a disk file dropped with bytes it could not write; shared
    /// with each [`DiskSink`](crate::file::DiskSink) this interpreter opens.
    lost_write: Rc<Cell<bool>>,
    /// Bytes the program has handed to disk files so far (issue #762). An
    /// `Arc` so the bands of a `--bands` render can count against one
    /// budget ([`Interp::share_write_count`], #1045).
    bytes_written: Arc<AtomicU64>,
    /// Set when a write to the process's stdout failed because the reader
    /// had gone (a closed pipe, `| head`), so the CLI can end quietly
    /// instead of reporting the `ioerror` that follows (#1059). Cleared when
    /// a `stopped` catches an error, so a later, unrelated `ioerror` is not
    /// taken for it.
    stdout_epipe_error: bool,
    /// The most bytes it may hand to disk files; `None` for no cap.
    max_write_bytes: Option<u64>,
    /// `--profile` (issue #737): `Some` while profiling. A program that
    /// is not profiled never looks at it per step (see `step_n`).
    profile: Option<Box<crate::profile::Profiler>>,
    /// `--profile-ops`: the name of the operator `proc_step::<true>` last
    /// returned as `ProcStep::Op`, for `step_n_timed` to label its row with
    /// (the step itself carries only the function). Written only there.
    op_name: &'static str,
    /// The operand ledger (#1047). While an operator runs, `op_low` is the
    /// stack depth below which it has popped only its caller's values; each
    /// of those is recorded as it is popped, topmost first, so that if the
    /// operator fails [`run_op`](Self::run_op) can cut the stack back to
    /// `op_low` and push them back: the stack is as it was before the
    /// operator ran, as in Ghostscript. Zero outside an operator, so a pop
    /// there records nothing.
    pub(crate) op_low: usize,
    /// How many values the ledger holds.
    op_saved: usize,
    /// The first [`LEDGER_SLOTS`] values, as `op_tags` says: a number's
    /// bits in `op_bits` (numbers are nearly everything an operator pops,
    /// and keeping eight bytes is what keeps the ledger off the step's
    /// cost), anything else a copy in `op_objs`.
    op_bits: [u64; LEDGER_SLOTS],
    op_tags: [u8; LEDGER_SLOTS],
    /// The ledger's other values, in order: the non-numbers among the first
    /// `LEDGER_SLOTS`, then every value after them.
    op_objs: Vec<Object>,
    pub(crate) gfx: Gfx,
}

/// The most a captured stdout keeps (see [`Interp::capture_stdout`]): a
/// runaway `{ 1 == } loop` in a browser tab must not grow without limit.
pub const STDOUT_CAPTURE_LIMIT: usize = 64 * 1024;

/// Steps per `step_n` call in `run_source` when a time or memory limit is
/// set: small enough to notice a runaway within milliseconds, large enough
/// that the clock read is lost in the noise.
const LIMITED_SLICE: usize = 512;

/// The most disk files a program may have open for writing at once
/// (issue #762); one more is `limitcheck`.
pub const MAX_OPEN_OUTPUT_FILES: usize = 64;

/// Loop iterations between looks at the limits from inside `next_item`.
const POLL_PERIOD: u32 = 1024;

/// The most iterations of an empty loop body (`{ } loop`, `1 1 1e9 { } for`)
/// one step runs; they are free up to there, as they always were, so a short
/// empty loop keeps its step count (#900).
const EMPTY_RUN: u32 = 1024;
const STDOUT_TRUNCATED: &[u8] = b"\n%% output truncated: more than 64 KB\n";

/// Whether `scale` (device pixels per point, dpi / 72) can size a canvas:
/// finite and above zero. A NaN or 0 would otherwise round to a 1x1 page
/// and a negative one would mirror the page (#1133).
fn usable_scale(scale: f32) -> bool {
    scale.is_finite() && scale > 0.0
}

impl Interp {
    /// An interpreter with a US Letter page (612x792 points) at 72 dpi.
    /// Nothing chose that size, so a program's `setpagedevice /PageSize`
    /// may replace it. Equivalent to [`new_scaled(1.0)`](Self::new_scaled).
    pub fn new() -> Self {
        // A scale of 1 gives the 612x792-pixel default page; this cannot fail.
        Self::new_scaled(1.0).expect("default page size is valid")
    }

    /// The same interpreter as [`new`](Self::new), rendered at `scale`
    /// device pixels per point (`scale` is dpi / 72, so 2.0 renders at
    /// 144 dpi). The page is US Letter (612x792 points) until something
    /// chooses another size: a program's `setpagedevice /PageSize` may
    /// replace it, and the replacement page keeps `scale`. This is the
    /// constructor for a host that picks a resolution but leaves the page
    /// size to the program; [`with_page_scaled`](Self::with_page_scaled)
    /// fixes the size instead, so `setpagedevice` cannot change it.
    ///
    /// `None` if `scale` is not a positive finite number, or if the
    /// page is more than 8000 pixels on a side at that scale (about 10.1
    /// for Letter). A program that then asks for a larger page at that
    /// scale gets `configurationerror` from `setpagedevice`, as under `new`.
    ///
    /// ```
    /// let mut interp = pscat::Interp::new_scaled(2.0).expect("valid scale");
    /// interp.run_str("<< /PageSize [200 100] >> setpagedevice showpage")?;
    /// let page = &interp.pages()[0];
    /// assert_eq!((page.width(), page.height()), (400, 200));
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn new_scaled(scale: f32) -> Option<Self> {
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let mut interp = Self::with_page_scaled(DEFAULT_PAGE.0, DEFAULT_PAGE.1, scale)?;
        interp
            .gfx
            .set_page_size_source(crate::gfx::PageSizeSource::Default);
        Some(interp)
    }

    /// An interpreter with a `width`x`height`-point page at 72 dpi (one
    /// pixel per point). `None` if the size is unusable: zero, or more than
    /// 8000 pixels on a side. The caller chose the size, so it is
    /// [`PageSizeSource::Explicit`](crate::gfx::PageSizeSource): a program's
    /// `setpagedevice` cannot change it (#909).
    pub fn with_page(width: u32, height: u32) -> Option<Self> {
        Self::with_page_scaled(width, height, 1.0)
    }

    /// A page of `width`x`height` *points* rendered at `scale` device
    /// pixels per point: `scale` is dpi / 72, so 2.0 renders at 144 dpi.
    /// `None` if `scale` is not a positive finite number, or if the page is
    /// more than 8000 pixels on a side at that scale.
    /// Explicit, like [`with_page`](Self::with_page); a host that wants the
    /// program's `setpagedevice` to size the page uses
    /// [`new_scaled`](Self::new_scaled) instead.
    pub fn with_page_scaled(width: u32, height: u32, scale: f32) -> Option<Self> {
        if !usable_scale(scale) {
            return None;
        }
        let px = |points: u32| ((points as f32 * scale).round() as u32).max(1);
        let (pw, ph) = (px(width), px(height));
        // Same ceiling as --page: keeps a huge dpi from attempting a
        // multi-gigabyte canvas.
        if pw > 8000 || ph > 8000 {
            return None;
        }
        let mut gfx = Gfx::with_scale(pw, ph, scale)?;
        gfx.set_page_points(f64::from(width), f64::from(height));
        gfx.set_page_size_source(crate::gfx::PageSizeSource::Explicit);
        let mut system = Dict::new();
        ops::install_all(&mut system);
        let op_name = |name: &'static str| match system.get(name).map(|o| o.value) {
            Some(Value::Operator(op)) => op.name,
            _ => name,
        };
        let (if_name, ifelse_name) = (op_name("if"), op_name("ifelse"));
        // Error machinery: $error is where recovered errors are recorded;
        // errordict holds a handler per error name, so a program can
        // re-raise a caught error with `errordict /name get exec` (issue
        // #372). A handler installed over one of them is not yet
        // consulted when an error happens — see docs/archive/NOTES.md.
        let mut errordict = Dict::new();
        ops::misc::install_errordict(&mut errordict);
        system.put(
            "errordict".into(),
            Object::lit(Value::Dict(Rc::new(RefCell::new(errordict)))),
        );
        let mut error_state = Dict::new();
        error_state.put("newerror".into(), Object::bool(false));
        system.put(
            "$error".into(),
            Object::lit(Value::Dict(Rc::new(RefCell::new(error_state)))),
        );
        let system = Rc::new(RefCell::new(system));
        let user = Rc::new(RefCell::new(Dict::new()));
        // The permanent dicts are reachable by name, per the PLRM —
        // found code writes `userdict /x get` and `systemdict begin`
        // routinely. (systemdict referencing itself is an Rc cycle;
        // `Drop for Interp` empties systemdict to break it.)
        system.borrow_mut().put(
            "systemdict".into(),
            Object::lit(Value::Dict(system.clone())),
        );
        system
            .borrow_mut()
            .put("userdict".into(), Object::lit(Value::Dict(user.clone())));
        let globaldict = Rc::new(RefCell::new(Dict::new()));
        system.borrow_mut().put(
            "globaldict".into(),
            Object::lit(Value::Dict(globaldict.clone())),
        );
        // `shareddict` is the same dictionary under its PLRM name (#1270):
        // gs defines it as `globaldict`, `eq` and all.
        system.borrow_mut().put(
            "shareddict".into(),
            Object::lit(Value::Dict(globaldict.clone())),
        );
        let plrm_dicts = PlrmDicts::new();
        plrm_dicts.install(&mut system.borrow_mut());
        let source_lines: Box<RefCell<crate::srcpos::BodyLines>> = Box::default();
        let src_gen = source_lines.borrow().generation_handle();
        Some(Interp {
            ostack: Vec::new(),
            host_ops: Vec::new(),
            host_op_names: Vec::new(),
            host_id: crate::host::next_interp_id(),
            poisoned: None,
            counts_panics: true,
            contain_depth: 0,
            host_steps_pending: std::cell::Cell::new(0),
            interrupt: None,
            error_trace: Vec::new(),
            tail: None,
            dstack: vec![system, globaldict.clone(), user],
            estack: Vec::new(),
            journal: Vec::new(),
            save_stack: Vec::new(),
            vm_mode: Default::default(),
            params: Default::default(),
            globaldict,
            plrm_dicts,
            quit_requested: false,
            finished_past_cap: false,
            last_name: None,
            if_id: crate::name::intern("if").id(),
            if_name,
            ifelse_name,
            ifelse_id: crate::name::intern("ifelse").id(),
            fused_steps: 0,
            slice_left: 0,
            slice_budget: 0,
            caught_error: None,
            error_command: None,
            last_line: None,
            last_file: None,
            shadow_trace: None,
            utf8_text_trace: None,
            source_lines,
            src_gen,
            main_file_name: None,
            stack_trace: None,
            instrumented: false,
            refused_system_stores: Default::default(),
            error_chain: Vec::new(),
            font_notes_shown: std::collections::HashSet::new(),
            missing_glyph_notes: 0,
            font_warnings: String::new(),
            rand_state: 1,
            seed_override: None,
            noise_perm: crate::ops::noise::perm_from_seed(0),
            noise_from_override: false,
            seed_override_fired: false,
            packing: false,
            object_format: 2,
            clock: crate::clock::Clock::start(),
            clock_source: crate::clock::ClockSource::wall(),
            resources: Default::default(),
            global_resources: Default::default(),
            builtin_resources: Default::default(),
            default_crd: None,
            cie_cache: Vec::new(),
            pending_cie: None,
            default_bg_ucr: None,
            patterns: Default::default(),
            form_depth: 0,
            keep_dicts_on_drop: false,
            leave_stdout: false,
            stdout_capture: None,
            stdout_truncated: false,
            gs_stdio_fill: [Cell::new(0), Cell::new(0)],
            #[cfg(unix)]
            fd_kinds: Cell::new([None; 2]),
            quiet_stderr: false,
            limits: Limits::none(),
            max_page_pixels: None,
            page_device_notes: std::collections::HashSet::new(),
            kernel_mode: crate::kernel::KernelMode::Auto,
            kernel_fast_math: crate::kernel::default_fast_math(),
            kernel_share: crate::kernel::compile::ShareMode::Auto,
            kernel_caps: crate::kernel::compile::DEFAULT_CAPS,
            kernel_notes: std::collections::HashSet::new(),
            kernel_stats: (0, 0, 0),
            steps_used: 0,
            run_clock: crate::clock::Clock::start(),
            mem_base: 0,
            imeter: crate::limits::InterpMeter::Parked { used: 0 },
            poll_in: POLL_PERIOD,
            decode_budget: Rc::default(),
            feed_slot: Rc::default(),
            write_roots: Default::default(),
            read_roots: None,
            virtual_files: Default::default(),
            open_outputs: Vec::new(),
            lost_write: Rc::new(Cell::new(false)),
            bytes_written: Arc::new(AtomicU64::new(0)),
            stdout_epipe_error: false,
            max_write_bytes: None,
            profile: None,
            op_name: "",
            op_low: 0,
            op_saved: 0,
            op_bits: [0; LEDGER_SLOTS],
            op_tags: [0; LEDGER_SLOTS],
            op_objs: Vec::new(),
            gfx,
        })
    }

    /// Run a whole program to completion. On error the program is aborted
    /// and the error returned; the page and operand stack keep what it had
    /// done so far (see [`error_report`](Self::error_report)). Text that
    /// is not UTF-8 goes through [`run_source`](Self::run_source).
    ///
    /// A panic inside pscat (a bug) does not unwind out of this call: it
    /// comes back as [`PsError::Panicked`], and the interpreter is
    /// [poisoned](Self::poisoned), so every later run on it returns that
    /// error again. Other interpreters are unaffected; see the
    /// [`host`](crate::host) module's "Panics" section.
    pub fn run_str(&mut self, src: &str) -> Result<(), PsError> {
        self.run_source(src.as_bytes())
    }

    /// [`run_str`](Self::run_str) for program text as bytes, which is what
    /// PostScript files are: binary data and Latin-1 strings are fine. A DOS
    /// EPS file (one that starts with the binary header `C5 D0 D3 C6`) runs
    /// its PostScript section alone; a header that is truncated or points
    /// outside the file is a [`PsError::Syntax`] saying so (see
    /// [`dos_eps`](crate::dos_eps)).
    pub fn run_source(&mut self, src: &[u8]) -> Result<(), PsError> {
        self.contained(|me| me.run_source_unguarded(src))
    }

    /// [`run_source`](Self::run_source) without the panic containment.
    fn run_source_unguarded(&mut self, src: &[u8]) -> Result<(), PsError> {
        self.begin_source_unguarded(src);
        self.run_queued_unguarded()
    }

    /// Run `procedure` as a program of its own, as `exec` would, without
    /// looking up any name: the step count and clock restart as for
    /// [`run_str`](Self::run_str), and nothing is pushed on the operand
    /// stack. A program that redefines `/exec` (or anything else) cannot
    /// change what runs (#1626).
    pub(crate) fn run_procedure_object(&mut self, procedure: Object) -> Result<(), PsError> {
        self.contained(|me| {
            me.begin_source_unguarded(b"");
            if let Err(e) = me.exec_object(procedure) {
                me.snapshot_error_chain(&e);
                me.unwind_all(e.is_uncatchable());
                return Err(e);
            }
            me.run_queued_unguarded()
        })
    }

    /// Run what [`begin_source`](Self::begin_source) queued to completion.
    fn run_queued_unguarded(&mut self) -> Result<(), PsError> {
        // Time and memory are looked at once per `step_n` call, so a run
        // with either limit takes smaller slices to notice sooner.
        let slice = if self.limits.max_time.is_some() || self.limits.limits_memory() {
            LIMITED_SLICE
        } else {
            4096
        };
        // The host's stop flag ([`Interp::set_interrupt`]) is looked at
        // before every slice, the first included, so a raised flag stops a
        // program short enough to finish in one slice before it starts.
        // Uncatchable like a limit, since the program is unwound from
        // outside the machine. One load per slice. It stops work still to
        // do: a program that has run its last object is not stopped, so
        // the flag is not read after the last slice (#1736), and a slice
        // that ended on the last object finds the end in a pass that runs
        // nothing. Before the first slice nothing has run, so a raised flag
        // stops even an empty program.
        let mut started = false;
        loop {
            let budget = if self.interrupted() {
                if !started || !self.nothing_left() {
                    return Err(self.interrupt_run());
                }
                1
            } else {
                slice
            };
            started = true;
            if !self.step_n_unguarded(budget)? {
                break;
            }
            // A host operator caught a nested run's panic itself (#1560).
            if self.poisoned.is_some() {
                break;
            }
        }
        Ok(())
    }

    /// Whether the program has nothing left to run (#1736): every frame on
    /// the execution stack is a procedure at its end or program text with
    /// only whitespace and comments unread, so the next pass only finds the
    /// end. `false` when that cannot be told without running something (a
    /// loop, a `stopped` context, a file or filter being run). The cold
    /// path of the looks before a slice: a cap or the flag that would stop
    /// the program lets it finish instead when this is `true`.
    #[cold]
    #[inline(never)]
    fn nothing_left(&self) -> bool {
        self.estack.iter().all(|frame| match frame {
            Frame::Proc { body, pc } => *pc >= body.len(),
            Frame::Scanner(lexer) => lexer.has_nothing_left(),
            _ => false,
        })
    }

    /// Stop the program for the host's flag: record where it was, unwind.
    #[cold]
    #[inline(never)]
    fn interrupt_run(&mut self) -> PsError {
        self.snapshot_error_chain(&PsError::Interrupted);
        // As for a time limit: the groups the program left open are dropped,
        // not composited, so the host's stop is prompt.
        self.unwind_interrupted();
        PsError::Interrupted
    }

    /// Put [`Limits`] on the programs this interpreter runs from now on.
    /// `Limits::none()` takes them off again. The step count and the clock
    /// restart with each program ([`begin_source`](Self::begin_source),
    /// [`run_str`](Self::run_str)); the memory cap counts heap growth from
    /// this call (both the process-wide `max_memory` and the interpreter's
    /// own `max_interp_memory`). Fails, and changes nothing, if either
    /// memory cap is set and [`TrackingAllocator`](crate::TrackingAllocator)
    /// is not installed.
    ///
    /// ```
    /// use pscat::{Interp, Limits};
    /// let mut interp = Interp::new();
    /// interp.set_limits(Limits::none().with_max_steps(1_000))?;
    /// assert!(interp.run_str("1 2 add pop").is_ok());
    /// # Ok::<(), pscat::LimitsError>(())
    /// ```
    pub fn set_limits(&mut self, limits: Limits) -> Result<(), LimitsError> {
        if limits.limits_memory() && !crate::memtrack::installed() {
            return Err(LimitsError::AllocatorNotInstalled);
        }
        self.limits = limits;
        self.mem_base = crate::memtrack::live_bytes();
        // Counting starts now; inside a run (a host operator), the run goes
        // on counting.
        self.imeter = crate::limits::InterpMeter::Parked { used: 0 };
        if self.contain_depth > 0 {
            self.imeter = self.imeter.run();
        }
        self.gfx.set_memory_budget(self.mem_budget());
        self.steps_used = 0;
        self.poll_in = POLL_PERIOD;
        self.slice_budget = self.slice_left;
        self.run_clock = crate::clock::Clock::start();
        #[cfg(unix)]
        self.fd_kinds.set([None; 2]);
        self.decode_budget.reset(self.limit_probe());
        crate::mesh::reset_pending();
        self.refresh_frame_probes();
        Ok(())
    }

    /// Cap the pages `setpagedevice` may make at `max` device pixels
    /// (`pscat --max-pixels`, #909); `None` (the default) leaves only the
    /// 8000-pixels-a-side ceiling every page has. A larger `/PageSize` is a
    /// `configurationerror`, with a stderr line saying why. The page the
    /// interpreter was made with is the host's to check.
    pub fn set_max_page_pixels(&mut self, max: Option<u64>) {
        self.max_page_pixels = max;
    }

    /// Count the process-wide memory cap's ([`Limits::max_memory`]) heap
    /// growth from `base` bytes (a
    /// [`memtrack::live_bytes`](crate::memtrack::live_bytes) level) instead
    /// of the level when [`set_limits`](Self::set_limits) ran. For a host
    /// that runs several interpreters under one budget: `pscat --bands`
    /// gives every band the same base, taken before any band starts (#844).
    /// Call it after `set_limits`, which resets the base. The interpreter's
    /// own cap, [`Limits::max_interp_memory`], is not affected.
    pub fn set_memory_base(&mut self, base: usize) {
        self.mem_base = base;
        self.gfx.set_memory_budget(self.mem_budget());
        self.decode_budget.set_probe(self.limit_probe());
        self.refresh_frame_probes();
    }

    /// The limits in force ([`Limits::none`] by default).
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Let programs write files inside `dirs` (issue #740; the CLI's
    /// `--allow-write DIR`): `(path) (w) file`, `(a) file`, `renamefile`
    /// and `deletefile` work on paths that resolve inside one of them, and
    /// refuse every other disk path with `invalidfileaccess`, `..` and
    /// symlink escapes included (`src/write_roots.rs`). None by default;
    /// an empty slice takes them away again. Fails, changing nothing, if a
    /// directory doesn't exist.
    ///
    /// ```no_run
    /// let mut interp = pscat::Interp::new();
    /// interp.set_write_roots(&["out"])?;
    /// interp.run_str("(out/hello.txt) (w) file dup (hi) writestring closefile").unwrap();
    /// # Ok::<(), String>(())
    /// ```
    pub fn set_write_roots<P: AsRef<std::path::Path>>(&mut self, dirs: &[P]) -> Result<(), String> {
        self.write_roots = crate::write_roots::WriteRoots::new(dirs)?;
        Ok(())
    }

    /// The canonical write roots (empty by default).
    pub fn write_roots(&self) -> &[std::path::PathBuf] {
        self.write_roots.dirs()
    }

    /// The write policy, for the operators that write to disk.
    pub(crate) fn write_policy(&self) -> &crate::write_roots::WriteRoots {
        &self.write_roots
    }

    /// Cap the bytes a program may write to disk files (issue #762; the
    /// CLI's `--max-write-bytes`); `None` removes the cap, and it is off by
    /// default. The count is for the interpreter's whole life, starts at
    /// zero, and is the bytes handed to `write`, `writestring`,
    /// `writehexstring` and `writereals`, so overwriting a file after
    /// `setfileposition` counts again. A write that would pass the cap
    /// writes nothing and raises `limitcheck`. Calling this again also
    /// starts the count again (on a fresh count of its own, so it leaves
    /// alone one shared with other interpreters).
    pub fn set_max_write_bytes(&mut self, max: Option<u64>) {
        self.max_write_bytes = max;
        self.bytes_written = Arc::new(AtomicU64::new(0));
    }

    /// Count this interpreter's writes in `count`, which other
    /// interpreters may hold too, so they all spend one
    /// [`Interp::set_max_write_bytes`] budget (`--bands`, #1045). Call it
    /// after `set_max_write_bytes`, which starts a count of its own.
    pub fn share_write_count(&mut self, count: Arc<AtomicU64>) {
        self.bytes_written = count;
    }

    /// Whether the last error raised failed a write to stdout because its
    /// reader had gone (`EPIPE`), and nothing has caught it: an `ioerror`
    /// that is that, not a fault in the program.
    pub fn stdout_epipe_error(&self) -> bool {
        self.stdout_epipe_error
    }

    /// The write-bytes cap ([`Interp::set_max_write_bytes`]).
    pub fn max_write_bytes(&self) -> Option<u64> {
        self.max_write_bytes
    }

    /// Whether `n` more bytes fit under the write cap.
    pub(crate) fn check_write_bytes(&self, n: u64) -> Result<(), PsError> {
        match self.max_write_bytes {
            Some(max) if self.bytes_written.load(Ordering::Relaxed).saturating_add(n) > max => {
                Err(PsError::Limitcheck)
            }
            _ => Ok(()),
        }
    }

    /// Count `n` bytes against the write cap, or `limitcheck`.
    pub(crate) fn charge_write_bytes(&mut self, n: u64) -> Result<(), PsError> {
        let Some(max) = self.max_write_bytes else {
            self.bytes_written.fetch_add(n, Ordering::Relaxed);
            return Ok(());
        };
        // One atomic check-and-add: bands sharing the count must not both
        // pass a check that only one of them fits under. A compare-exchange
        // loop, not `fetch_update`, which newer toolchains rename.
        let mut used = self.bytes_written.load(Ordering::Relaxed);
        loop {
            let total = used.saturating_add(n);
            if total > max {
                return Err(PsError::Limitcheck);
            }
            match self.bytes_written.compare_exchange_weak(
                used,
                total,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(()),
                Err(now) => used = now,
            }
        }
    }

    /// Forget output files that are closed or gone, and refuse (with
    /// `limitcheck`) another one when [`MAX_OPEN_OUTPUT_FILES`] are open.
    /// Called before a disk file is opened, so a refusal truncates nothing.
    pub(crate) fn check_output_slot(&mut self) -> Result<(), PsError> {
        self.open_outputs.retain(|w| {
            w.upgrade()
                .is_some_and(|f| f.try_borrow().map_or(true, |f| f.is_open()))
        });
        if self.open_outputs.len() >= MAX_OPEN_OUTPUT_FILES {
            return Err(PsError::Limitcheck);
        }
        Ok(())
    }

    /// The note a [`DiskSink`](crate::file::DiskSink) sets when it is dropped
    /// with bytes it could not write.
    pub(crate) fn lost_write_note(&self) -> Rc<Cell<bool>> {
        self.lost_write.clone()
    }

    /// Track a disk output file just opened (after `check_output_slot`).
    pub(crate) fn register_output(&mut self, f: &crate::file::FileHandle) {
        self.open_outputs.push(Rc::downgrade(f));
    }

    /// Write out the buffered bytes of every open disk file, and report a
    /// failure: a file whose write failed, or one that was dropped without
    /// being closed and could not write (disk full), is `ioerror`. Every
    /// file is flushed regardless. The `pscat` binary calls this on every
    /// exit path, so a program that lost data exits non-zero; an embedder
    /// that leaves files open should call it before it drops the `Interp`
    /// (the drop flushes too, but cannot tell anyone). The note about a
    /// dropped file is cleared by this call.
    pub fn flush_outputs(&mut self) -> Result<(), PsError> {
        let flushed = self.flush_files();
        if self.lost_write.replace(false) {
            return Err(PsError::Io);
        }
        flushed
    }

    /// [`Interp::flush_outputs`] for the places that cannot raise (`showpage`,
    /// `quit`, `flush`, before a read): the bytes go out, and a failure stays
    /// on the file (or in the dropped-file note) for the exit flush to report.
    pub(crate) fn flush_files(&mut self) -> Result<(), PsError> {
        let mut result = Ok(());
        for w in &self.open_outputs {
            if let Some(f) = w.upgrade()
                && let Ok(mut f) = f.try_borrow_mut()
                && let Err(e) = f.flush_disk()
            {
                result = Err(e);
            }
        }
        result
    }

    /// Confine reads to `dirs` (issue #763; the CLI's `--read-root DIR`,
    /// and what `pscat-mcp` always does): `(path) (r) file`, `run`,
    /// `readreals` and `filenameforall` read and list only files that
    /// resolve inside one of them, and refuse the rest with
    /// `invalidfileaccess`, `..` and symlink escapes included
    /// (`src/read_roots.rs`). The embedded copy of `lib/` stays available.
    /// An empty slice confines reads to that embedded copy alone. Fails,
    /// changing nothing, if a directory doesn't exist.
    ///
    /// ```no_run
    /// let mut interp = pscat::Interp::new();
    /// interp.set_read_roots(&["."])?;
    /// assert!(interp.run_str("(/etc/hosts) (r) file").is_err());
    /// # Ok::<(), String>(())
    /// ```
    pub fn set_read_roots<P: AsRef<std::path::Path>>(&mut self, dirs: &[P]) -> Result<(), String> {
        self.read_roots = Some(crate::read_roots::ReadRoots::new(dirs)?);
        Ok(())
    }

    /// Lift the read confinement again: reads are open, the default.
    pub fn clear_read_roots(&mut self) {
        self.read_roots = None;
    }

    /// The canonical read roots, or `None` when reads are open (the
    /// default).
    pub fn read_roots(&self) -> Option<&[std::path::PathBuf]> {
        self.read_roots.as_ref().map(|r| r.dirs())
    }

    /// The read policy, for the operators that read from disk.
    pub(crate) fn read_policy(&self) -> Option<&crate::read_roots::ReadRoots> {
        self.read_roots.as_ref()
    }

    /// Where writing to `name` would go: a path inside the write roots, or
    /// the PostScript error the program gets (`invalidfileaccess` outside
    /// them or with none set). Operators that open files for writing use
    /// this check, through [`crate::write_roots::WriteRoots::open`].
    pub fn writable_path(&self, name: &str) -> Result<std::path::PathBuf, PsError> {
        self.write_roots.resolve_open(name)
    }

    /// What is left of the step and time limits, for work done off the
    /// machine (a compiled kernel, #742): steps still allowed, and the
    /// deadline as a `Clock::mono_ns` instant.
    pub(crate) fn remaining_budget(&self) -> (Option<u64>, Option<u64>) {
        let steps = self
            .limits
            .max_steps
            .map(|m| m.saturating_sub(self.steps_so_far()));
        let deadline = self.limits.max_time.map(|t| {
            // In u128, never cast: a huge `max_time` (`Duration::MAX`, or
            // `u64::MAX` ms) must not wrap `as_millis` into a negative or
            // small number, which put the deadline at once (#1661). A limit
            // too far off to add saturates, and the clock never reaches it.
            let used = self.run_clock.elapsed_ms().max(0) as u128;
            let left = u64::try_from(t.as_millis().saturating_sub(used)).unwrap_or(u64::MAX);
            crate::clock::Clock::mono_ns().saturating_add(left.saturating_mul(1_000_000))
        });
        (steps, deadline)
    }

    /// Steps the program has run: the count taken at the end of the last
    /// slice, and the running slice's own so far (#1213). Its objects are
    /// `slice_budget - slice_left`, which the step loop keeps anyway, and
    /// its loop iterations `tick` has not charged yet are `poll_in` short of
    /// a period, so counting them costs the step loop nothing.
    fn steps_so_far(&self) -> u64 {
        let objects = self.slice_budget.saturating_sub(self.slice_left) as u64;
        let ticks = u64::from(POLL_PERIOD - self.poll_in);
        self.steps_used
            .saturating_add(objects)
            .saturating_add(ticks)
    }

    /// The step cap is passed, counting the running slice's steps so far.
    fn steps_over_cap(&self) -> bool {
        self.limits
            .max_steps
            .is_some_and(|max| self.steps_so_far() > max)
    }

    /// The limits for a loop that cannot borrow the interpreter (#1176,
    /// [`LimitProbe`](crate::limits::LimitProbe)).
    #[inline]
    pub(crate) fn limit_probe(&self) -> crate::limits::LimitProbe {
        if self.limits.is_none() {
            return crate::limits::LimitProbe::NONE;
        }
        self.limit_probe_set()
    }

    /// [`limit_probe`](Self::limit_probe) with a limit set: out of line,
    /// so the inlined test above is all that the interpreter's hot loop
    /// (`next_item`'s image and show frames) carries (#1669).
    #[inline(never)]
    fn limit_probe_set(&self) -> crate::limits::LimitProbe {
        let (steps_left, deadline_ns) = self.remaining_budget();
        crate::limits::LimitProbe {
            steps_left,
            deadline_ns,
            memory: self.mem_budget(),
        }
    }

    /// The memory caps in force: the process-wide one and this
    /// interpreter's own, with its meter as it stands (#1567).
    pub(crate) fn mem_budget(&self) -> crate::limits::MemBudget {
        crate::limits::MemBudget {
            process: self.limits.max_memory.map(|max| (self.mem_base, max)),
            interp: self.limits.max_interp_memory.map(|max| (self.imeter, max)),
        }
    }

    /// The outermost contained entry begins (#1567): this interpreter's
    /// meter starts counting the thread's allocations, and every holder of
    /// the caps (the page, the decode filters, paused show and image frames)
    /// gets it. Nothing to do without an interpreter cap.
    pub(crate) fn meter_run(&mut self) {
        if self.limits.max_interp_memory.is_some() {
            self.imeter = self.imeter.run();
            self.push_meter();
        }
    }

    /// The outermost contained entry ends: the meter is frozen where it is,
    /// so what other interpreters on the thread do until this one runs
    /// again is not counted, whoever looks at the caps meanwhile.
    pub(crate) fn meter_park(&mut self) {
        if self.limits.max_interp_memory.is_some() {
            self.imeter = self.imeter.park();
            self.push_meter();
        }
    }

    /// Hand the meter to what holds a copy of the caps between looks at the
    /// limits: the page (and its groups) and the decode filters. Only the
    /// meter changes: the step and time parts of their probes stay. Show
    /// and image frames need nothing: each step of one takes a fresh probe.
    fn push_meter(&mut self) {
        let meter = self.imeter;
        self.gfx.set_interp_meter(meter);
        self.decode_budget.set_interp_meter(meter);
    }

    /// Count `n` steps done off the machine.
    pub(crate) fn charge_steps(&mut self, n: u64) {
        self.steps_used = self.steps_used.saturating_add(n);
    }

    /// The handle every decode filter this interpreter makes holds (#1187).
    pub(crate) fn decode_budget(&self) -> Rc<crate::limits::DecodeBudget> {
        self.decode_budget.clone()
    }

    /// Take what the decode filters decoded since the last look as steps
    /// (a step per KiB, as for a whole-file read), then give them the
    /// limits as they stand now. Called wherever the limits are read; only
    /// under limits, so the clock reads it makes cost nothing otherwise.
    fn sync_decode_budget(&mut self) {
        // Mesh shading work (#1325) is counted the same way, so it is
        // charged whether the operator that did it succeeded or failed.
        let mesh = crate::mesh::take_pending_steps();
        let host = self.host_steps_pending.take();
        // So is the work of transparency groups that ended with no operator
        // to charge it (#1406).
        let groups = self.gfx.take_group_work();
        if self.limits.is_none() {
            return;
        }
        let steps = self
            .decode_budget
            .take_steps()
            .saturating_add(mesh)
            .saturating_add(host)
            .saturating_add(groups);
        self.steps_used = self.steps_used.saturating_add(steps);
        self.decode_budget.set_probe(self.limit_probe());
    }

    /// Whether any directory was allowed for writing (`set_write_roots`):
    /// `(path) (w) file` can succeed only then.
    pub(crate) fn can_write_files(&self) -> bool {
        !self.write_roots.is_empty()
    }

    /// The permanent systemdict.
    pub(crate) fn systemdict(&self) -> Rc<RefCell<Dict>> {
        self.dstack[0].clone()
    }

    /// Interpreter steps the current program has run, counted only while
    /// some [`Limits`] are set (otherwise 0). A KiB read by `file` or `run`
    /// counts as one step. The count moves in slices (up
    /// to 4096 steps, 512 with a time or memory limit); a slice's steps are
    /// added when it ends, whether it ended in more work, a finish or an
    /// error (#1213), so the figure is the same however the program is
    /// sliced. Between slices it is exact; inside an operator, the operator
    /// sees the steps its own slice has run too (#1772), and the copies a
    /// host call such as [`lookup`](Self::lookup) has made and the program
    /// has not yet been charged for, so a host that reads it before and
    /// after some work gets the work's cost, wherever the slice boundaries
    /// fall. Not yet in it: the KiB a decode filter has produced and the
    /// mesh and transparency-group work since the last look at the limits,
    /// which only a `&mut` look can take.
    pub fn steps_used(&self) -> u64 {
        if self.limits.is_none() {
            // Nothing is counted without a limit: the figure stays 0.
            return self.steps_used;
        }
        self.steps_so_far()
            .saturating_add(self.host_steps_pending.get())
    }

    /// This interpreter's own heap growth in bytes, as
    /// [`Limits::max_interp_memory`] counts it (#1567): what its runs
    /// allocated and did not free since [`set_limits`](Self::set_limits).
    /// `None` when that cap is not set. Exact on the interpreter's thread,
    /// between runs and inside one (a host operator).
    pub fn interp_memory_used(&self) -> Option<usize> {
        self.limits
            .max_interp_memory
            .map(|_| self.imeter.growth().max(0) as usize)
    }

    /// Queue a program for execution without running it; drive it with
    /// [`step_n`](Self::step_n). This is the live-rendering entry point:
    /// run a slice, look at the page, run the next.
    ///
    /// On a [poisoned](Self::poisoned) interpreter it queues nothing: the
    /// next [`step_n`](Self::step_n) returns the panic.
    pub fn begin_source(&mut self, src: &[u8]) {
        let _ = self.contained(|me| {
            me.begin_source_unguarded(src);
            Ok(())
        });
    }

    /// [`begin_source`](Self::begin_source) without the panic containment.
    fn begin_source_unguarded(&mut self, src: &[u8]) {
        self.quit_requested = false;
        self.finished_past_cap = false;
        // A canvas the last program could not restore within the memory cap
        // stopped that program; it does not stop this one (#909).
        self.gfx.clear_memory_refused();
        // Group ends the last program's abort did belong to that program.
        let _ = self.gfx.take_group_work();
        self.last_name = None;
        self.last_line = None;
        self.last_file = None;
        // The new program's lines start again from 1: forget what the last
        // unnamed one wrote (#1405); the lint matches positions in one text,
        // so it forgets everything (#1338).
        self.source_lines
            .borrow_mut()
            .begin_program(self.shadow_trace.is_some());
        // What is on the stack now was left by an earlier program (#1366).
        if let Some(trace) = self.stack_trace.as_mut() {
            trace.begin_program(self.ostack.len());
        }
        self.error_chain.clear();
        self.error_trace.clear();
        self.host_steps_pending.set(0);
        // Each run starts with gs's stdio buffers empty, as a new gs would.
        for fill in &self.gs_stdio_fill {
            fill.set(0);
        }
        #[cfg(unix)]
        self.fd_kinds.set([None; 2]);
        if !self.limits.is_none() {
            self.steps_used = 0;
            self.poll_in = POLL_PERIOD;
            self.slice_budget = self.slice_left;
            self.run_clock = crate::clock::Clock::start();
            self.decode_budget.reset(self.limit_probe());
            crate::mesh::reset_pending();
            self.refresh_frame_probes();
        }
        // What the last program tried to store into systemdict belongs to
        // that program; this one must not be linted for it (#1337).
        self.refused_system_stores.clear();
        if let Some(trace) = self.shadow_trace.as_mut() {
            trace.forget_system();
            trace.names.begin_program();
        }
        // The text the last program showed is that program's (#1412).
        if let Some(trace) = self.utf8_text_trace.as_mut() {
            trace.clear();
        }
        // A DOS EPS file runs its PostScript section alone (#1572). A header
        // that is cut short or lies about its section queues a scanner that
        // fails with the reason, so the host gets a normal error from
        // `step_n`, as for any other program that cannot be read.
        let lexer = match crate::dos_eps::postscript_section(src) {
            Ok(program) => Lexer::main_program(program.to_vec()),
            Err(e) => Lexer::failing(PsError::Syntax(e.to_string())),
        };
        self.estack.push(Frame::Scanner(
            lexer.with_limits(self.decode_budget.clone()),
        ));
    }

    /// Execute up to `budget` objects. A step that executes no object, such
    /// as a run of up to `EMPTY_RUN` iterations of an empty loop body,
    /// counts as one, so the call always returns after bounded work (#900).
    /// `Ok(true)` means work remains. On
    /// error (or `quit`) the execution stack is cleared — the program is
    /// aborted — but the operand stack and canvas are left for inspection.
    /// A panic inside pscat returns [`PsError::Panicked`] and poisons the
    /// interpreter, as for [`run_str`](Self::run_str).
    pub fn step_n(&mut self, budget: usize) -> Result<bool, PsError> {
        self.contained(|me| me.step_n_unguarded(budget))
    }

    /// [`step_n`](Self::step_n) without the panic containment.
    fn step_n_unguarded(&mut self, budget: usize) -> Result<bool, PsError> {
        // One call site for `step_n_inner`, so the compiler inlines the hot
        // loop here as it always did; the limits are all in the cold
        // `limit_budget` and `after_slice` (issue #604).
        let limited = !self.limits.is_none();
        let budget = if limited {
            match self.limit_budget(budget) {
                Ok(n) => n,
                Err(e) => {
                    #[cfg(unix)]
                    self.stdout_at_end(false, false);
                    self.snapshot_error_chain(&e);
                    self.unwind_all(e.is_uncatchable());
                    return Err(e);
                }
            }
        } else {
            budget
        };
        // `--profile-ops` times every operator, in its own copy of the loop
        // (checked once per slice, so the plain loop carries no per-step test).
        // `--lint` samples the operand stack after every step in the same copy
        // (#1366).
        let mut result = if self.instrumented {
            let result = self.step_n_timed(budget);
            // The last step of the slice ran after the last sample.
            self.note_stack_step(false);
            result
        } else {
            self.step_n_inner(budget)
        };
        // A program that is done ends the transparency groups it left open
        // before the limits are looked at, so their work is held to them
        // (#1406); an aborted one ends them in `unwind_all`.
        if matches!(result, Ok(false)) || (result.is_ok() && self.quit_requested) {
            self.gfx.end_open_groups();
        }
        if limited {
            result = self.after_slice(result);
        }
        // The run is over: under a time limit, its buffered stdout is held
        // to the limit wherever it is sent later, never by a flush that
        // could block (#1457).
        #[cfg(unix)]
        if result.is_err() || matches!(result, Ok(false)) || self.quit_requested {
            self.stdout_at_end(result.is_ok(), false);
        }
        if result.is_err() || self.quit_requested {
            // Every uncaught error, limits included, passes here with the
            // execution stack still whole: the one place to record the
            // open `run` frames before they are dropped (#1043).
            if let Err(e) = &result {
                self.snapshot_error_chain(e);
            }
            if matches!(result, Err(PsError::Interrupted)) {
                self.unwind_interrupted();
            } else {
                self.unwind_all(result.as_ref().err().is_some_and(PsError::is_uncatchable));
            }
        }
        result
    }

    /// Before a slice under `Limits`: refuse if one is already passed, and
    /// return the budget to run, no bigger than the steps the program has
    /// left. The step cap costs nothing per step: the inner loop gets a
    /// smaller budget and `after_slice` adds it to the count afterwards.
    #[cold]
    #[inline(never)]
    fn limit_budget(&mut self, budget: usize) -> Result<usize, PsError> {
        self.sync_decode_budget();
        let refused = match self.check_time_and_memory() {
            Err(e) => Some(e),
            Ok(()) => self
                .limits
                .max_steps
                // One step past the cap is allowed, so a program of exactly
                // `max` steps is not refused for the pass that finds it done.
                .filter(|&max| self.steps_used > max)
                .map(|_| PsError::StepsExceeded),
        };
        if let Some(e) = refused {
            // A program whose last object ended the last slice has nothing
            // left to stop (#1736): the pass that finds its end runs no
            // object, and `after_slice` reads the caps as for any finish.
            // A canvas a restore could not bring back is a failure of the
            // work itself, never a finish.
            if !self.gfx.memory_refused() && self.nothing_left() {
                return Ok(1);
            }
            return Err(e);
        }
        let mut n = budget;
        if let Some(max) = self.limits.max_steps {
            let left = (max - self.steps_used).saturating_add(1);
            n = n.min(usize::try_from(left).unwrap_or(usize::MAX));
        }
        Ok(n)
    }

    /// After a slice under `Limits`: charge what the slice ran (#1213) and
    /// the loop iterations `tick` has not charged yet, whether it ended in
    /// more work, a finish or an error, so a program that finishes inside a
    /// slice is held to the step cap too and the count is the same however
    /// the program is sliced; then look at the steps, the clock and the heap
    /// again, so a program that passes a cap in its last slice is reported,
    /// not let through as a clean run. A slice that errors past the step cap
    /// reports the cap, not the error it hit on the way: the overrun is the
    /// root cause, and an error from a later object would hide it.
    #[cold]
    #[inline(never)]
    fn after_slice(&mut self, result: Result<bool, PsError>) -> Result<bool, PsError> {
        let ran = self.slice_budget.saturating_sub(self.slice_left) as u64;
        // Between slices the running count is zero again (before anything
        // that reads the limits below, which count it).
        self.slice_budget = self.slice_left;
        let pending = u64::from(POLL_PERIOD - self.poll_in);
        self.poll_in = POLL_PERIOD;
        self.steps_used = self.steps_used.saturating_add(pending).saturating_add(ran);
        self.sync_decode_budget();
        match result {
            Err(e) => {
                // An ordinary error past the cap is the cap's: see above.
                // An interrupt stays itself: the host asked for it.
                Err(if !e.is_uncatchable() && self.steps_over_cap() {
                    PsError::StepsExceeded
                } else {
                    e
                })
            }
            Ok(more) => {
                // A slice that ran its whole budget is held to the cap by
                // the next `limit_budget`, which sees the steps it ran:
                // the pass that only finds the program done is allowed, as
                // it always was, and a host that re-arms the cap per slice
                // (the playground) never meets its own cap in one frame.
                let past = if more {
                    self.limits
                        .max_steps
                        .is_some_and(|max| self.steps_used.saturating_sub(ran) > max)
                } else {
                    self.steps_over_cap()
                };
                // The program ran its last object (or `quit`): the time
                // cap and the host's flag stop work still to do, and there
                // is none, so they are not read (#1736). The step and
                // memory caps measure what it used, and an overrun is
                // still reported (#1213), marked as a finish
                // ([`ErrorDetails::completed`](crate::host::ErrorDetails::completed)).
                let finished = !more || self.quit_requested;
                if past {
                    self.finished_past_cap = finished;
                    return Err(PsError::StepsExceeded);
                }
                if !finished {
                    if let Err(e) = self.check_time_and_memory() {
                        // The slice ended on the program's last object, and
                        // the pass that finds the end is still to come: the
                        // next slice's look lets it run (`limit_budget`).
                        if self.gfx.memory_refused() || !self.nothing_left() {
                            return Err(e);
                        }
                    }
                } else if self.gfx.memory_refused() {
                    return Err(PsError::MemoryExceeded);
                } else if self.memory_exceeded() {
                    self.finished_past_cap = true;
                    return Err(PsError::MemoryExceeded);
                }
                Ok(more)
            }
        }
    }

    fn check_time_and_memory(&self) -> Result<(), PsError> {
        // A page device a restore could not bring back within the memory
        // cap (#909): the canvas was refused, and the run stops here.
        if self.gfx.memory_refused() {
            return Err(PsError::MemoryExceeded);
        }
        if let Some(max) = self.limits.max_time
            && self.run_clock.elapsed_ms() as u128 >= max.as_millis()
        {
            return Err(PsError::TimeExceeded);
        }
        if self.limits.limits_memory() && self.mem_budget().exceeded_by(0) {
            return Err(PsError::MemoryExceeded);
        }
        Ok(())
    }

    /// Called once per loop iteration, from inside `next_item`. A loop whose
    /// body is empty (`{ } loop`, `1 1 1000000000 { } for`) yields no object,
    /// so it runs up to `EMPTY_RUN` iterations before it returns to `step_n`
    /// where the limits are read; this counts the iterations itself. One decrement and a branch per
    /// iteration; the slow part runs once per `POLL_PERIOD`.
    #[inline]
    fn tick(&mut self) -> Result<(), PsError> {
        self.poll_in -= 1;
        if self.poll_in == 0 {
            self.poll_slow()
        } else {
            Ok(())
        }
    }

    #[cold]
    #[inline(never)]
    fn poll_slow(&mut self) -> Result<(), PsError> {
        self.poll_in = POLL_PERIOD;
        if self.limits.is_none() {
            return Ok(());
        }
        // A loop iteration counts as a step, on top of the objects its body
        // executes.
        self.steps_used = self.steps_used.saturating_add(u64::from(POLL_PERIOD));
        self.sync_decode_budget();
        if self.steps_over_cap() {
            return Err(PsError::StepsExceeded);
        }
        self.check_time_and_memory()
    }

    /// The heap has grown past `--max-memory`, or this interpreter's share
    /// past its own cap (the kernel compiler's look, between interpreter
    /// steps).
    pub(crate) fn memory_exceeded(&self) -> bool {
        self.limits.limits_memory() && self.mem_budget().exceeded_by(0)
    }

    /// The limits' look during a whole-file read (issue #702, `file::
    /// read_path_limited`), once per chunk and while waiting on a stalled
    /// source. Each of the `kib` whole KiB read since the last look is one
    /// step, so a step cap bounds a read too; `will_alloc` is heap the buffer
    /// is about to take, refused before it is made.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_read(&mut self, kib: usize, will_alloc: usize) -> Result<(), PsError> {
        self.steps_used = self.steps_used.saturating_add(kib as u64);
        self.sync_decode_budget();
        if self.steps_over_cap() {
            return Err(PsError::StepsExceeded);
        }
        if will_alloc > 0 {
            self.check_alloc(will_alloc)?;
        }
        self.check_time_and_memory()
    }

    /// The limits' look from inside one long operator (#1176): the same
    /// checks a slice ends with, raising the same uncatchable
    /// `limitexceeded`. `steps` is the work done since the last look, in
    /// the operator's own unit (a KiB read, 1024 path segments); 0 charges
    /// nothing and only reads the clock and the heap. Free when no limit is
    /// set, so an operator can call it every few thousand items of its loop.
    #[inline]
    pub(crate) fn poll_limits(&mut self, steps: u64) -> Result<(), PsError> {
        if self.limits.is_none() {
            return Ok(());
        }
        self.poll_limits_slow(steps)
    }

    #[cold]
    #[inline(never)]
    fn poll_limits_slow(&mut self, steps: u64) -> Result<(), PsError> {
        self.steps_used = self.steps_used.saturating_add(steps);
        self.sync_decode_budget();
        if self.steps_over_cap() {
            return Err(PsError::StepsExceeded);
        }
        self.check_time_and_memory()
    }

    /// The look a host's own work takes ([`Interp::check_limits`]): the
    /// host's interrupt flag always, and while a program runs (from inside
    /// a host operator), `steps` more steps charged and the limits read as
    /// a slice's end reads them. Outside a run the limits are left alone:
    /// the clock and step count belong to the run that ended.
    pub(crate) fn host_poll(&mut self, steps: u64) -> Result<(), PsError> {
        if self.interrupted() {
            return Err(PsError::Interrupted);
        }
        if self.estack.is_empty() {
            return Ok(());
        }
        self.poll_limits(steps)
    }

    /// Whether a program is running: the host is inside an operator, not
    /// between runs.
    pub(crate) fn running(&self) -> bool {
        !self.estack.is_empty()
    }

    /// Charge `steps` of a host-side copy to the running program, as
    /// [`host_poll`](Self::host_poll) does; nothing between runs, when the
    /// host is reading results.
    pub(crate) fn charge_host_steps(&mut self, steps: u64) -> Result<(), PsError> {
        if self.estack.is_empty() || steps == 0 {
            return Ok(());
        }
        self.host_poll(steps)
    }

    /// [`host_poll`](Self::host_poll) for work that cannot borrow the
    /// interpreter mutably (copying a value out, `src/host.rs`): the same
    /// looks, with `steps` counted as if charged but not charged. Outside
    /// a run only the memory cap is read, with `will_alloc` bytes about to
    /// be taken.
    pub(crate) fn host_look(&self, steps: u64, will_alloc: usize) -> Result<(), PsError> {
        if self.estack.is_empty() {
            return self.check_alloc(will_alloc);
        }
        if self.interrupted() {
            return Err(PsError::Interrupted);
        }
        if self.limits.is_none() {
            return Ok(());
        }
        if let Some(max) = self.limits.max_steps
            && self
                .steps_so_far()
                .saturating_add(self.host_steps_pending.get())
                .saturating_add(steps)
                > max
        {
            return Err(PsError::StepsExceeded);
        }
        self.check_alloc(will_alloc)?;
        self.check_time_and_memory()
    }

    /// A copy of `bytes` bytes of a string is about to be made: ask the memory
    /// cap for it first, then count it as work, a step per KiB as a file read
    /// is (#1428, #1499). Call it after every other refusal, so a refused call
    /// costs nothing, and before the copy.
    pub(crate) fn charge_copy(&mut self, bytes: usize) -> Result<(), PsError> {
        self.check_alloc(bytes)?;
        self.poll_limits((bytes / 1024) as u64)
    }

    /// Count a pass over `bytes` bytes of a string that makes no copy as work
    /// (a step per KiB), for an operator that reads it in place (#1499).
    pub(crate) fn charge_scan(&mut self, bytes: usize) -> Result<(), PsError> {
        self.poll_limits((bytes / 1024) as u64)
    }

    /// A copy of `slots` array elements or dictionary entries is about to be
    /// made (`copy`, `putinterval`, #1524): the memory cap is asked for the
    /// copy first, then it counts as work, a step per 64 slots as the
    /// `UserObjects` copies are (`ops/level2.rs`). Free under 64 slots, so an
    /// ordinary copy reads no clock.
    pub(crate) fn charge_slots(&mut self, slots: usize) -> Result<(), PsError> {
        if slots < 64 {
            return Ok(());
        }
        self.check_alloc(slots.saturating_mul(std::mem::size_of::<Object>()))?;
        self.poll_limits((slots / 64) as u64)
    }

    /// [`charge_slots`](Self::charge_slots) for a copy of `slots` elements
    /// written into `dst`, with the journal's copy of `dst`'s whole backing
    /// store that the first write inside a `save` makes (however short the
    /// view): both asked of the memory cap and counted, before either is made
    /// (#1524, as `ops::control::preflight_write` does for `execstack`).
    pub(crate) fn charge_slots_into(&mut self, dst: &PsArray, slots: usize) -> Result<(), PsError> {
        let journal = self.array_snapshot_slots(dst);
        self.charge_slots(slots.saturating_add(journal))
    }

    /// The look an operator takes after it made a large result and before
    /// it publishes it (pushes it, or writes it into an operand), #1524. The
    /// clock or the heap can pass a limit while the result is made, after
    /// the operator's last look; refused here, the operand ledger still puts
    /// the operands back and nothing was changed. Free under 1024 items.
    pub(crate) fn look_before_publish(&mut self, items: usize) -> Result<(), PsError> {
        if items < 1024 {
            return Ok(());
        }
        self.poll_limits(0)
    }

    /// Refuse an allocation of `bytes` that would pass the memory cap,
    /// before making it. For the operators that can ask for megabytes in
    /// one step (`array`, `string`); everything else is caught by the
    /// per-slice check in `step_n_limited`.
    #[inline]
    pub(crate) fn check_alloc(&self, bytes: usize) -> Result<(), PsError> {
        if self.limits.limits_memory() {
            return self.check_alloc_slow(bytes);
        }
        Ok(())
    }

    /// [`check_alloc`](Self::check_alloc) with a memory cap set. Out of
    /// line: `check_alloc` is inlined into `execute_resolved` and so into
    /// the hot loop, where the caps' whole look cost 2-3% of instructions
    /// on a plain run with no limits (#1669).
    #[cold]
    #[inline(never)]
    fn check_alloc_slow(&self, bytes: usize) -> Result<(), PsError> {
        if self.mem_budget().exceeded_by(bytes) {
            return Err(PsError::MemoryExceeded);
        }
        Ok(())
    }

    /// Per-frame teardown shared by every unwind path — `unwind_all`
    /// (abort: an unhandled error or `quit`) and `do_stop` (recoverable:
    /// `stop`, or an error caught by an enclosing `stopped`). Any frame
    /// kind that holds state needing explicit cleanup when it's dropped
    /// mid-flight belongs here, not duplicated in both callers — missing
    /// one path is exactly how the eexec case (below) went unnoticed
    /// until issue #17's lint mode made it visible (round 5 of that
    /// PR's cross-model review: the first fix only covered
    /// `unwind_all`, missing that `stopped` catching an error/`stop`
    /// inside an eexec stream goes through `do_stop` instead — worse
    /// than the abort case, since execution *continues* afterward with
    /// a phantom systemdict on top of the dict stack, so a subsequent
    /// `def` lands in the wrong dictionary).
    fn cleanup_unwound_frame(&mut self, frame: Frame, limit: bool) {
        match frame {
            // Type 3 glyph contexts' graphics-state snapshot and paint
            // suppression must not leak past the show that created them.
            Frame::Show(mut ctx) => {
                // A character reported on the step that failed.
                let missing = ctx.take_missing();
                self.note_missing_glyphs(missing);
                ctx.cleanup(&mut self.gfx);
                self.after_device_change();
            }
            // A profiled call unwound by `stop`, an error, `exit` or `quit`
            // ends here.
            Frame::ProfReturn => self.prof_exit(),
            // A PaintProc unwound: the page comes back (#1038). A limit that
            // stopped the program in it puts the marking operator's operands
            // back, as one that refuses the tile at its end does (#1505); an
            // error leaves the stack as it found it, as gs does, and so does
            // a `stop`.
            Frame::Pattern(run) => {
                self.gfx.abort_pattern();
                if limit {
                    self.put_back_pattern_operands(run.keep, run.saved);
                }
            }
            // An `execform` unwound: the form's operands and graphics state
            // come back (#1271).
            Frame::Form(run) => self.abort_form(*run),
            // A `sethalftone` (or a `setscreen` or `setcolorscreen` given a
            // dictionary) whose spot function failed or was stopped (by a
            // limit too) has the stack cut back to its dictionary, as gs does
            // (#1268, #1637).
            Frame::PostOp(PostOp::Screen(run)) => {
                run.settle_after_error(&mut self.ostack);
            }
            // `begin_eexec` pushes systemdict for the encrypted stream's
            // duration, popped on normal completion via
            // `Action::PopScannerAndDict`; a scanner dropped mid-flight
            // needs the same pop or systemdict ends up pushed twice.
            // Only when the *exact* dict `begin_eexec` pushed (by
            // identity, not merely "whatever's on top") is still there,
            // though: PostScript running inside the encrypted stream is
            // free to manage the dict stack itself (a Type 1 font's own
            // `currentdict end ... Private begin` is exactly this) —
            // `end`-ing the injected copy and `begin`-ning a
            // program-owned dict of its own before stopping/erroring
            // must not have that dict popped out from under it here
            // (round 6 of PR #59's review: an unconditional pop did).
            Frame::Scanner(lexer)
                if lexer.pop_systemdict && self.dstack.len() > PERMANENT_DICTS =>
            {
                if let Some(top) = self.dstack.last()
                    && Rc::ptr_eq(top, &self.dstack[0])
                {
                    self.dstack.pop();
                }
            }
            _ => {}
        }
    }

    /// [`unwind_all`](Self::unwind_all) for a program the host stopped
    /// (its interrupt flag, or a host operator's `Interrupted`): the groups
    /// it left open are dropped, not composited, as for a time limit, so
    /// the stop is prompt.
    fn unwind_interrupted(&mut self) {
        let probe = self.gfx.expire_group_probe();
        self.unwind_all(true);
        self.gfx.set_group_probe(probe);
    }

    /// Abort the program: drop every frame (see `cleanup_unwound_frame`
    /// for what each kind needs).
    ///
    /// `limit`: a limit or an interrupt stopped it, which no `stopped` could
    /// catch (`PsError::is_uncatchable`), so the frames that keep operands
    /// for an error hand them back.
    fn unwind_all(&mut self, limit: bool) {
        // A CIE-based space sampled for an operator that did not go on.
        self.pending_cie = None;
        while let Some(frame) = self.estack.pop() {
            self.cleanup_unwound_frame(frame, limit);
        }
        // With the pattern captures unwound, the groups the program left
        // open end, so the canvas is the page again (#1406).
        self.gfx.end_open_groups();
    }

    /// [`step_n_inner`](Self::step_n_inner) with a clock read around each
    /// operator (`--profile-ops`). Kept as a copy of the loop, not a generic
    /// parameter of it: the plain loop must stay exactly as the compiler
    /// had it (#737 measured a generic version 19% slower on `fib`). The
    /// helpers it shares with that loop are `#[inline(always)]` so the
    /// second call site does not cost them their inlining.
    ///
    /// Time is taken only for operators the loop reaches by pointer or by
    /// name. An operator's own work is what is timed: `for`, `if` and
    /// `repeat` only push a frame (their bodies run as later steps, and
    /// are timed there), and `show` and `image` do their work in later
    /// frame steps of `next_item`, so they show only their set-up here.
    #[cold]
    #[inline(never)]
    fn step_n_timed(&mut self, budget: usize) -> Result<bool, PsError> {
        // No steps to spare: a procedure literal is pushed alone, never
        // fused, so every operator is still timed and counted on its own.
        // `slice_budget` then counts the steps run (#1213).
        self.slice_left = 0;
        self.slice_budget = 0;
        let timing = self.profile.as_deref().is_some_and(|p| p.ops_on());
        let tracing = self.stack_trace.is_some();
        for _ in 0..budget {
            self.slice_budget += 1;
            if self.quit_requested {
                self.slice_budget -= 1;
                return Ok(false);
            }
            if tracing {
                self.note_stack_step(true);
            }
            let mut step = self.proc_step::<true>();
            if let ProcStep::Other = step {
                match self.next_item() {
                    Ok(None) => {
                        self.slice_budget -= 1;
                        return Ok(false);
                    }
                    Ok(Some(Item::Proc)) => step = self.proc_step::<true>(),
                    Ok(Some(Item::Obj(obj))) => {
                        let done = match (&obj.value, obj.executable) {
                            (Value::Name(n), true) if timing => self.execute_name_timed(n.id()),
                            (Value::Operator(op), true) if timing => {
                                self.timed_op(op.name, op.func)
                            }
                            _ => self.execute_element(obj),
                        };
                        if let Err(e) = done {
                            self.recover(e)?;
                        }
                        continue;
                    }
                    Err(e) => {
                        self.sync_scan_line();
                        self.recover(e)?;
                        continue;
                    }
                }
            }
            let done = match step {
                // A procedure literal is not an operator: not timed
                // (and never fused here, `slice_left` being zero).
                ProcStep::Lit => self.proc_literal(),
                ProcStep::Src => self.proc_source(),
                ProcStep::Op(func) if timing => self.timed_op(self.op_name, func),
                ProcStep::Op(func) => self.run_op(func, ""),
                ProcStep::Name(id) if timing => self.execute_name_timed(id),
                ProcStep::Name(id) => self.execute_name(id),
                ProcStep::Pushed | ProcStep::Other => continue,
            };
            if let Err(e) = done {
                self.recover(e)?;
            }
        }
        Ok(!self.estack.is_empty())
    }

    #[inline(never)]
    fn timed_op(&mut self, name: &'static str, func: crate::object::OpFn) -> Result<(), PsError> {
        let t0 = crate::clock::Clock::mono_ns();
        let r = self.run_op(func, name);
        let ns = crate::clock::Clock::mono_ns().saturating_sub(t0);
        if let Some(p) = self.profile.as_mut() {
            p.record_op(name, ns);
        }
        r
    }

    /// `execute_name`, timing the operator if the name resolves to one.
    fn execute_name_timed(&mut self, id: u32) -> Result<(), PsError> {
        self.last_name = Some(id);
        let resolved = self
            .load_id(id)
            .ok_or_else(|| PsError::Undefined(crate::name::resolve(id).to_string()))?;
        if resolved.executable
            && let Value::Operator(op) = &resolved.value
        {
            return self.timed_op(op.name, op.func);
        }
        self.execute_resolved(resolved, id)
    }

    // `step_n_timed` is a copy of this loop (`--profile-ops`, and `--lint`'s stack
    // trace): change both.
    fn step_n_inner(&mut self, budget: usize) -> Result<bool, PsError> {
        // An explicit count of the steps left, so a fused run of several
        // elements (#864) can charge each of them.
        self.slice_left = budget;
        self.slice_budget = budget;
        while self.slice_left > 0 {
            self.slice_left -= 1;
            if self.quit_requested {
                // Nothing ran: not a step (#1213).
                self.slice_left += 1;
                return Ok(false);
            }
            // A procedure element (nearly every step of a bound library)
            // is dispatched straight from the frame. Anything else goes
            // through `next_item`, which hands back `Item::Proc` when a
            // loop iteration (or a frame finishing) leaves a procedure on
            // top: its first element runs in this same step, as it always
            // has.
            let done = match self.proc_step::<false>() {
                ProcStep::Op(func) => self.run_op(func, ""),
                ProcStep::Name(id) => self.execute_name(id),
                ProcStep::Src => self.proc_source(),
                ProcStep::Pushed | ProcStep::Lit => continue,
                ProcStep::Other => match self.next_item() {
                    Ok(None) => {
                        // The pass that finds the program done runs no
                        // object: not a step (#1213).
                        self.slice_left += 1;
                        return Ok(false);
                    }
                    Ok(Some(Item::Obj(obj))) => self.execute_element(obj),
                    Ok(Some(Item::Proc)) => match self.proc_step::<false>() {
                        ProcStep::Op(func) => self.run_op(func, ""),
                        ProcStep::Name(id) => self.execute_name(id),
                        ProcStep::Src => self.proc_source(),
                        // `Other`: a run of empty loop iterations paused
                        // with no procedure on top (#900), a step that
                        // did nothing.
                        ProcStep::Pushed | ProcStep::Lit | ProcStep::Other => continue,
                    },
                    Err(e) => {
                        // A scan/syntax error short-circuits out of
                        // next_item before any Action ran, so the failing
                        // Scanner frame is still on top with its line set.
                        self.sync_scan_line();
                        self.recover(e)?;
                        continue;
                    }
                },
            };
            if let Err(e) = done {
                self.recover(e)?;
            }
        }
        Ok(!self.estack.is_empty())
    }

    /// One step of a procedure frame on top of the execution stack, taken
    /// without going through `next_item` (#863): the element is looked at
    /// in place (one momentary borrow, released before anything executes,
    /// so a `put` into the running procedure is still seen, #323). A
    /// literal is pushed right here, numbers copied without the
    /// out-of-line `clone`; an operator or executable name comes back for
    /// the caller to run. As in `next_item`, the frame is popped as it
    /// yields its last element, before that element runs (tail calls).
    /// `sync_scan_line` is not needed: the top frame is not a scanner.
    #[inline(always)]
    fn proc_step<const TIMED: bool>(&mut self) -> ProcStep {
        let Interp {
            estack,
            ostack,
            op_name,
            ..
        } = self;
        let Some(Frame::Proc { body, pc }) = estack.last_mut() else {
            return ProcStep::Other;
        };
        let i = *pc;
        // `pc` is advanced in here, except for a procedure literal, which
        // `proc_literal` takes from where it is; `pc` then still points
        // inside the body, so the tail pop below is not taken.
        let Some(step) = body.peek(i, |o| {
            if o.executable {
                match &o.value {
                    Value::Operator(op) => {
                        *pc = i + 1;
                        if TIMED {
                            *op_name = op.name;
                        }
                        return ProcStep::Op(op.func);
                    }
                    Value::Name(n) => {
                        *pc = i + 1;
                        return ProcStep::Name(n.id());
                    }
                    Value::Array(_) => {
                        return if TIMED {
                            ProcStep::Lit
                        } else {
                            ProcStep::Op(proc_literal_op)
                        };
                    }
                    // Run as source, not pushed (#1122). Off the hot path:
                    // only an executable string or file reaches it.
                    Value::String(_) | Value::File(_) => return ProcStep::Src,
                    _ => {}
                }
            }
            ostack.push(o.clone_inline());
            *pc = i + 1;
            ProcStep::Pushed
        }) else {
            // Not reached (an exhausted frame is popped as it yields its
            // last element), but `next_item` knows what to do with one.
            return ProcStep::Other;
        };
        if *pc >= body.len() {
            // Known to be this `Proc` frame: take just its body, not
            // through the general frame drop glue. It is kept for the
            // backtrace in place of the one kept before, which is dropped
            // here instead: the same work as dropping this one.
            if let Some(Frame::Proc { body, .. }) = self.estack.pop() {
                let parent_pc = match self.estack.last() {
                    Some(Frame::Proc { pc, .. }) => *pc,
                    Some(Frame::Scanner(lexer)) => lexer.token_start(),
                    _ => usize::MAX,
                };
                self.tail = Some(TailCall {
                    body,
                    depth: self.estack.len(),
                    parent_pc,
                });
            }
        }
        step
    }

    /// The executable string or file at the top frame's `pc` (#1122): take
    /// it, advance past it, and run it as source, as Ghostscript does for
    /// one met in an executing procedure (`[ (8 9 add) cvx ] cvx exec`
    /// leaves 17). As in `proc_step`, the frame is popped as it yields its
    /// last element, before that element runs.
    #[inline(never)]
    fn proc_source(&mut self) -> Result<(), PsError> {
        let Some(Frame::Proc { body, pc }) = self.estack.last_mut() else {
            unreachable!("a procedure source with no procedure frame on top")
        };
        let i = *pc;
        let Some(obj) = body.peek(i, |o| o.clone()) else {
            return Ok(());
        };
        *pc = i + 1;
        if *pc >= body.len()
            && let Some(Frame::Proc { body, .. }) = self.estack.pop()
        {
            drop(body);
            // A frame left without `proc_step` recording it: the record
            // of an earlier one must not outlive its parent (`TailCall`).
            self.tail = None;
        }
        self.execute_resolved(obj, NO_NAME)
    }

    /// The procedure literal at the top frame's `pc` (#864): push it, or
    /// run it fused with the elements after it, as one step, when they are
    /// `{ } if` or `{ } { } ifelse` and the operand under the literal is a
    /// boolean ([`fused_conditional`](Self::fused_conditional)); a fused
    /// run's extra steps are charged to `slice_left`. Never fails: a fused
    /// run is only taken where it cannot.
    fn proc_literal(&mut self) -> Result<(), PsError> {
        let left = self.slice_left;
        if left > 0
            && let Some(Object {
                value: Value::Boolean(c),
                ..
            }) = self.ostack.last()
            && let Some(extra) = self.fused_conditional(left, *c)
        {
            self.slice_left -= extra;
            return Ok(());
        }
        let Some(Frame::Proc { body, pc }) = self.estack.last_mut() else {
            unreachable!("a procedure literal with no procedure frame on top")
        };
        let i = *pc;
        // The body's handle copied in place, not through `Value::clone`.
        // The whole object goes on, access flags and all: a nested procedure
        // `bind` made read-only is still read-only once it is on the stack
        // (#1189).
        if let Some(Some(lit)) = body.peek(i, proc_literal_object) {
            self.ostack.push(lit);
        }
        *pc = i + 1;
        if *pc >= body.len() {
            // Known to be this `Proc` frame: drop just its body.
            if let Some(Frame::Proc { body, .. }) = self.estack.pop() {
                drop(body);
                self.tail = None;
            }
        }
        Ok(())
    }

    /// The procedure literal at the top frame's `pc` and the elements after
    /// it, as one step, if they are `{ } if` or `{ } { } ifelse`; `c` is the
    /// boolean on top of the operand stack. A fused run of `n` elements
    /// takes `n - 1` of the `left` steps, so it runs only when that many
    /// are left, and the step count is the same either way. Returns those
    /// extra steps, or `None` if nothing fuses (nothing is done then).
    ///
    /// Nothing is compiled or remembered: the elements are read from the
    /// body as it is now, under one borrow. That is the same as reading
    /// them a step apart, since pushing a literal runs no code that could
    /// change the body or the dictionaries in between. A run fuses only
    /// where the conditional cannot fail (a boolean and procedure literals
    /// as its operands, and room on the execution stack for the branch), so
    /// every error is raised by unfused elements, exactly as before.
    /// The conditional counts when it is the operator itself (a bound body)
    /// or the name `if` or `ifelse` resolving to it now (an unbound one);
    /// then `last_name` is set as running the name would set it.
    #[inline(never)]
    fn fused_conditional(&mut self, left: usize, c: bool) -> Option<usize> {
        let Interp {
            estack,
            ostack,
            dstack,
            if_id,
            ifelse_id,
            if_name,
            ifelse_name,
            ..
        } = self;
        let depth = estack.len();
        let Some(Frame::Proc { body, pc }) = estack.last_mut() else {
            return None;
        };
        let i = *pc;
        // (elements fused, the branch to run, the name it ran through)
        let (n, branch, via) = body.with_slice(|els| {
            let lit = els.get(i)?;
            let next = els.get(i + 1)?;
            if let Some(via) = runs_operator(next, dstack, if_name, *if_id) {
                return Some((2, if c { proc_body(lit) } else { None }, via));
            }
            if left < 2 || !is_proc_literal(next) {
                return None;
            }
            let via = runs_operator(els.get(i + 2)?, dstack, ifelse_name, *ifelse_id)?;
            Some((3, proc_body(if c { lit } else { next }), via))
        })?;
        let tail = i + n >= body.len();
        // The branch's frame goes where `if` would put it, after the tail
        // pop. If that would overflow the execution stack, nothing fuses:
        // the elements run one at a time and `if` raises the error.
        let branch = branch.filter(|b| !b.is_empty());
        if branch.is_some() && depth - usize::from(tail) >= EXEC_STACK_LIMIT {
            return None;
        }
        ostack.pop();
        *pc = i + n;
        if tail {
            self.estack.pop();
            self.tail = None;
        }
        if via != NO_NAME {
            self.last_name = Some(via);
        }
        self.fused_steps += 1;
        if let Some(b) = branch {
            self.estack.push(Frame::Proc { body: b, pc: 0 });
        }
        Some(n - 1)
    }

    /// The number of fused steps run so far (#864): a test's check that a
    /// fused path was taken at all.
    #[doc(hidden)]
    pub fn fused_steps(&self) -> u64 {
        self.fused_steps
    }

    /// If a `stopped` context encloses the error, record it in `$error`,
    /// unwind to the context, and push `true` — errors are catchable.
    /// Otherwise propagate; the front end reports it.
    #[inline(always)]
    fn recover(&mut self, e: PsError) -> Result<(), PsError> {
        // A frame's read (an executing filter, an image's data) ran dry on a
        // procedure source (#1697): run it and step the frame again.
        if matches!(e, PsError::NeedInput) {
            return match self.begin_feed(None) {
                Ok(()) => Ok(()),
                Err(e) => self.recover(e),
            };
        }
        self.blame_image();
        let command = self.error_command.take();
        // A limit error is never catchable: `stopped` would otherwise let a
        // runaway program swallow it and carry on (issue #604). Nor is an
        // interrupt, which a host operator can return as well as the flag.
        if e.is_uncatchable() || !self.estack.iter().any(|f| matches!(f, Frame::StopMark)) {
            return Err(e);
        }
        self.record_error(&e, command);
        self.stdout_epipe_error = false;
        self.caught_error = Some(e);
        self.do_stop();
        self.push(Object::bool(true));
        Ok(())
    }

    /// The error a top-level `stop` should report, if any (issue #142).
    ///
    /// Gated on `$error /newerror`, which is what Ghostscript's outermost
    /// job wrapper keys off — verified against it directly, including the
    /// quirk that a `stop` used for plain control flow *after* an earlier
    /// caught-and-handled error reports that stale error, while a `stop`
    /// with no error ever recorded reports nothing at all.
    ///
    /// `$error` is the authority on *which* error, not the `caught_error`
    /// cache. `$error` is a VM dict, so a `restore` rolls it back like
    /// anything else and can leave it naming an earlier error than the
    /// one last caught — the cache would then report the wrong one
    /// (Codex review of PR #138). The cache is consulted only to supply
    /// a payload `$error` has nowhere to keep, and only when it agrees
    /// with `$error` about the error's name.
    ///
    /// `last_name` is restored from `$error /command` for the same
    /// reason: by the time `stop` runs, the caller's cleanup and the
    /// `stop` itself have overwritten it, so `error_report` would name
    /// `stop` as the offending command rather than the `div` or `add`
    /// that actually failed. That write is why this takes `&mut self`
    /// and is named `take_` — it is only reached once `do_stop` has
    /// already drained the execution stack, so nothing but the report
    /// that immediately follows can observe it.
    ///
    /// `last_line` is deliberately *not* restored alongside it, so the
    /// report pairs the original operator with the `stop`'s own line.
    /// `$error` has nowhere to keep a line number, and the only other
    /// source is a Rust-side cache — which is exactly what a `restore`
    /// desynchronizes, the bug this method's `$error`-first design
    /// exists to avoid. A slightly wrong line beats a confidently wrong
    /// error (review of PR #138).
    pub(crate) fn take_top_level_stop_error(&mut self) -> Option<PsError> {
        let (newerror, errorname, command) = match self.load("$error") {
            Some(obj) => match &obj.value {
                Value::Dict(d) => {
                    let d = d.borrow();
                    let flag = matches!(
                        d.get("newerror").map(|o| o.value.clone()),
                        Some(Value::Boolean(true))
                    );
                    let name = match d.get("errorname").map(|o| o.value.clone()) {
                        Some(Value::Name(n)) => Some(n.to_string()),
                        _ => None,
                    };
                    // Any object can be there: an errordict handler
                    // stores the one it was run on (issue #372).
                    let cmd = d.get("command");
                    (flag, name, cmd)
                }
                _ => (false, None, None),
            },
            None => (false, None, None),
        };
        // The machine has unwound; whatever chain an earlier uncaught
        // error left no longer describes this report.
        self.error_chain.clear();
        if !newerror {
            return None;
        }
        let name = errorname?;
        let text = command.as_ref().map(Object::text);
        let rebuilt = PsError::from_name(&name, text.clone())?;
        // Rebuilt from `$error` for everything `$error` can express,
        // which is everything but `syntaxerror`'s detail — matching the
        // cache on the name alone is not enough, since two different
        // `undefined`s share it and a restore can leave `$error` naming
        // the earlier one (Codex review of PR #138).
        let err = match (&rebuilt, &self.caught_error) {
            (PsError::Syntax(_), Some(cached @ PsError::Syntax(_))) => cached.clone(),
            _ => rebuilt,
        };
        if let Some(c) = text {
            self.last_name = Some(crate::name::intern(&c).id());
        }
        // `stop` raises this error: it stays the recorded command's, not
        // `stop`'s (#1047).
        self.error_command = command;
        Some(err)
    }

    /// Called by an `errordict` handler (issue #372): the object it was
    /// run on is the offending command, for `$error /command` and for
    /// the report of an error nothing catches.
    pub(crate) fn set_error_command(&mut self, obj: Object) {
        self.last_name = Some(crate::name::intern(&obj.text()).id());
        self.error_command = Some(obj);
    }

    fn record_error(&mut self, e: &PsError, command: Option<Object>) {
        let command = match command {
            Some(obj) => Some(obj),
            None => match e {
                PsError::Undefined(n) => Some(Object::exec(Value::Name(crate::name::intern(n)))),
                _ => self
                    .last_name
                    .map(|id| Object::exec(Value::Name(crate::name::resolve(id)))),
            },
        };
        let error_dict = match self.load("$error") {
            Some(obj) => match &obj.value {
                Value::Dict(d) => Some(d.clone()),
                _ => None,
            },
            None => None,
        };
        if let Some(d) = error_dict {
            // $error is a VM dict; its writes roll back like any other.
            self.journal_dict(&d);
            let mut d = d.borrow_mut();
            d.put("newerror".into(), Object::bool(true));
            d.put(
                "errorname".into(),
                Object::lit(Value::Name(e.name().into())),
            );
            if let Some(c) = command {
                d.put("command".into(), c);
            }
        }
    }

    /// Refresh `last_line` from the innermost frame if it's a
    /// main-program `Scanner` — a no-op (line stays sticky) otherwise.
    /// Called both when a token is successfully yielded *and* when
    /// scanning it failed (`next_token` sets its line before dispatch
    /// succeeds or fails, so the frame reflects the failing token's
    /// line either way — it just hasn't been popped yet, since the
    /// error propagated before any `Action` was applied).
    fn sync_scan_line(&mut self) {
        if self.stack_trace.is_some()
            && matches!(self.estack.last(), Some(Frame::Scanner(l)) if l.line().is_some())
        {
            self.note_stack_depth();
        }
        if let Some(Frame::Scanner(lexer)) = self.estack.last()
            && let Some(line) = lexer.line()
        {
            self.last_line = Some(line);
            // Per token: compare pointers so the common case (same file
            // as the last token) touches no reference count.
            let name = lexer.run_name();
            let same = match (name, &self.last_file) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                self.last_file = name.cloned();
            }
        }
    }

    /// Point `last_line`/`last_file` back at the innermost source still
    /// on the execution stack (#1043). Without this, an error right after
    /// `run` returns inside a procedure (`/f { (lib.ps) run 1 0 div } def`)
    /// would name the finished file, since no token is scanned between.
    fn restore_scan_location(&mut self) {
        // The file's last token is still `last_line`: credit what it left.
        if self.stack_trace.is_some() {
            self.note_stack_depth();
        }
        for frame in self.estack.iter().rev() {
            if let Frame::Scanner(lexer) = frame
                && let Some(line) = lexer.line()
            {
                self.last_line = Some(line);
                self.last_file = lexer.run_name().cloned();
                return;
            }
        }
    }

    /// Record the open `run` frames for `error_report` (issue #1043).
    /// Called by `step_n` only for an error nothing caught, before it
    /// unwinds, so a `stopped` loop used as control flow pays nothing.
    fn snapshot_error_chain(&mut self, err: &PsError) {
        self.snapshot_error_trace(err);
        self.error_chain.clear();
        for frame in self.estack.iter().rev() {
            if let Frame::Scanner(lexer) = frame
                && let Some(line) = lexer.line()
            {
                self.error_chain.push((lexer.run_name().cloned(), line));
            }
        }
    }

    /// Record the procedures on the execution stack for
    /// [`Interp::error_details`]: for each, the name it is defined under
    /// (when a dictionary on the dictionary stack holds this very array),
    /// which of its elements was running, and that element with a few of
    /// its neighbours. Runs only for an error nothing caught, with the
    /// stack still whole, so it costs a working program nothing.
    ///
    /// It runs for every uncaught error, a limit error included, after the
    /// limits have stopped looking, so its work is bounded by constants and
    /// not by the program: at most `MAX_TRACE_FRAMES` frames of bounded
    /// excerpts, and one pass over at most `NAME_SCAN` name entries of the
    /// dictionary stack for all the frames' names together, copying none.
    /// The empty slots a dictionary keeps after `undef` count against a
    /// budget of their own (`SLOTS_PER_ENTRY` to an entry of `NAME_SCAN`), so
    /// what the program once put in a dictionary and removed does not make
    /// the scan dearer, and a dictionary that only grew costs nothing extra.
    fn snapshot_error_trace(&mut self, err: &PsError) {
        use crate::host::{MAX_TRACE_FRAMES, TraceFrame};
        // Dictionary entries looked at for the frames' names, all frames
        // together. A procedure defined past them is reported unnamed.
        const NAME_SCAN: usize = 1 << 16;
        // Retained empty table slots (beyond what a table that only grew
        // has) that cost as much as looking at one entry. An iteration
        // passes over the slots a dictionary kept after `undef` too, so a
        // dictionary that was once huge is charged for them (#1422), from a
        // budget of its own: the entry budget above is as it always was. A
        // slot is a byte or two of control data, an entry a compare, so
        // this overcharges.
        const SLOTS_PER_ENTRY: usize = 4;
        // Elements shown before and after the one that was running.
        const BEFORE: usize = 5;
        const AFTER: usize = 3;
        let limits = crate::object::DumpLimits {
            max_depth: 1,
            max_elements: 3,
            max_string: 24,
            max_bytes: 40,
        };
        // The procedure whose last element is the one running, if the
        // record of it is still current (see `TailCall`). Under a scanner
        // the depth alone cannot tell (program text runs at one depth), so
        // there the scanner must not have moved on, and the last element
        // must also be the offending command.
        let tail = self.tail.as_ref().filter(|t| {
            t.depth == self.estack.len()
                && match self.estack.last() {
                    Some(Frame::Proc { pc, .. }) => *pc == t.parent_pc,
                    // Program text runs at one depth: the scanner must not
                    // have read a token since (`fine pop`, where the later
                    // `pop` fails, is not `fine`'s last `pop`).
                    Some(Frame::Scanner(lexer)) if lexer.token_start() != t.parent_pc => false,
                    Some(Frame::Scanner(_)) | None => {
                        let last = t.body.len().saturating_sub(1);
                        let runs = |o: &Object| match &o.value {
                            Value::Name(_) if o.executable => Some(o.text()),
                            Value::Operator(op) if o.executable => Some(op.name.to_string()),
                            _ => None,
                        };
                        let command = match err {
                            PsError::Undefined(name) => Some(name.clone()),
                            _ => self.last_executed_name(),
                        };
                        command.is_some() && t.body.peek(last, runs).flatten() == command
                    }
                    Some(_) => true,
                }
        });
        let live = self.estack.iter().rev().filter_map(|f| match f {
            // `pc` is the element to run next: the one running is before it.
            Frame::Proc { body, pc } => Some((body, pc.saturating_sub(1))),
            _ => None,
        });
        let mut trace = Vec::new();
        let mut bodies: Vec<&PsArray> = Vec::new();
        // For a `--lint` run (#1456): the names the excerpts show, by frame.
        let lint_names = self.shadow_trace.is_some();
        let mut read: Vec<(usize, u32)> = Vec::new();
        for (body, at) in tail
            .map(|t| (&t.body, t.body.len().saturating_sub(1)))
            .into_iter()
            .chain(live)
        {
            if trace.len() == MAX_TRACE_FRAMES {
                break;
            }
            let (from, to) = (at.saturating_sub(BEFORE), (at + AFTER + 1).min(body.len()));
            if lint_names {
                // The elements up to and including the running one had run
                // (a procedure's body runs in order); the ones after had not.
                for k in from..to.min(at + 1) {
                    let id = body
                        .peek(k, |o| match &o.value {
                            Value::Name(n) if o.executable => Some(n.id()),
                            _ => None,
                        })
                        .flatten();
                    if let Some(id) = id {
                        read.push((trace.len(), id));
                    }
                }
            }
            let mut excerpt = String::new();
            if from > 0 {
                excerpt.push_str("... ");
            }
            for k in from..to {
                let text = body
                    .peek(k, |o| o.repr_bounded(&limits))
                    .unwrap_or_default();
                if k == at {
                    excerpt.push_str(">>> ");
                    excerpt.push_str(&text);
                    excerpt.push_str(" <<<");
                } else {
                    excerpt.push_str(&text);
                }
                if k + 1 < to {
                    excerpt.push(' ');
                }
            }
            if to < body.len() {
                excerpt.push_str(" ...");
            }
            trace.push(TraceFrame {
                procedure: None,
                element: at,
                excerpt,
                line: None,
                file: None,
            });
            bodies.push(body);
        }
        // Names: the dictionary stack innermost first (systemdict holds no
        // procedures), each dictionary in `forall` order, the first entry
        // holding a frame's very array naming it; as a search per frame
        // would, in one pass. Only name keys: a procedure under a string
        // key is left unnamed.
        let mut unnamed = trace.len();
        let mut budget = NAME_SCAN;
        let mut slot_budget = NAME_SCAN * SLOTS_PER_ENTRY;
        'dicts: for d in self.dstack.iter().skip(1).rev() {
            let Ok(d) = d.try_borrow() else { continue };
            // Past the slot budget the rest is unnamed, as for any other
            // dictionary too large to scan: not skipped, since an outer
            // definition would then win over the innermost one.
            let overhead = d.name_overhead();
            if overhead > slot_budget {
                break 'dicts;
            }
            slot_budget -= overhead;
            for (id, v) in d.name_entries() {
                if unnamed == 0 || budget == 0 {
                    break 'dicts;
                }
                budget -= 1;
                let Value::Array(a) = &v.value else { continue };
                if !v.executable {
                    continue;
                }
                for (frame, body) in trace.iter_mut().zip(&bodies) {
                    if frame.procedure.is_none() && a.same_object(body) {
                        frame.procedure = Some(shorten_name(&crate::name::resolve(id)));
                        unnamed -= 1;
                    }
                }
            }
        }
        // Where each element was written: one binary search per frame, in a
        // table the scanner kept (#1405).
        let lines = self.source_lines.borrow();
        // Which frames were written in a `run` file: `file` is also set for
        // the main program when the host names it, as the CLI does.
        let mut library = vec![false; if lint_names { trace.len() } else { 0 }];
        for (i, (frame, body)) in trace.iter_mut().zip(&bodies).enumerate() {
            if let Some(p) = lines.position(body, frame.element) {
                frame.line = Some(p.line as usize);
                frame.file = p.file.as_deref().map(report_name);
            }
            if lint_names {
                library[i] = lines
                    .line_of(body, frame.element)
                    .is_some_and(|(_, file)| file.is_some());
            }
        }
        drop(lines);
        // The names the library procedures on the stack read by name (#1456):
        // those of a frame written in a `run` file, once each.
        if let Some(lint) = self.shadow_trace.as_mut() {
            let mut names: Vec<u32> = Vec::new();
            for (frame, id) in read {
                if library[frame] && !names.contains(&id) {
                    names.push(id);
                }
            }
            lint.names.set_read(names);
        }
        self.error_trace = trace;
    }

    /// `N`, `N (file)` or `N (file); Run chain: file:N <- outer:M <- line K`
    /// (issue #1043). A main-program line stays a bare number, so the
    /// report for a single-file program reads exactly as before.
    fn error_location(&self, line: usize) -> String {
        let file = match self.error_chain.first() {
            Some((f, _)) => f,
            None => &self.last_file,
        };
        let Some(file) = file else {
            return line.to_string();
        };
        let mut out = format!("{line} ({})", report_name(file));
        if self.error_chain.len() > 1 {
            let link = |(f, l): &(Option<Rc<str>>, usize)| match f {
                Some(f) => format!("{}:{l}", report_name(f)),
                None => format!("line {l}"),
            };
            let chain = &self.error_chain;
            let mut links: Vec<String>;
            if chain.len() > ERROR_CHAIN_LIMIT + 1 {
                // Deep `run` recursion: keep the innermost frames and the
                // outermost one, elide the middle.
                links = chain[..ERROR_CHAIN_LIMIT].iter().map(link).collect();
                links.push("...".to_string());
                links.extend(chain.last().map(link));
            } else {
                links = chain.iter().map(link).collect();
            }
            out.push_str("; Run chain: ");
            out.push_str(&links.join(" <- "));
        }
        out
    }

    /// The line and `run` file an error is attributed to, as
    /// [`error_report`](Self::error_report) picks them: the innermost open
    /// source when the error left the machine, else the sticky location.
    pub(crate) fn error_line_and_file(&self) -> (Option<usize>, Option<String>) {
        match self.error_chain.first() {
            Some((file, line)) => (Some(*line), file.as_ref().map(|f| report_name(f))),
            None => (
                self.last_line,
                self.last_line
                    .and(self.last_file.as_ref())
                    .map(|f| report_name(f)),
            ),
        }
    }

    /// LaserWriter-style error report, e.g.
    /// `%%[ Error: undefined; OffendingCommand: frobnicate ]%%`. Appends
    /// `; Line: N` (issue #17) when the line of the most recent token
    /// scanned from the program or a `run` file is known — see
    /// `last_line`'s doc comment for what "known" excludes. A `run` file's
    /// line names the file, `Line: 5 (inner.ps)`, followed by the chain of
    /// open `run` frames when there is one (issue #1043,
    /// `error_location`).
    pub fn error_report(&self, err: &PsError) -> String {
        let kind = match err {
            PsError::Syntax(detail) => format!("syntaxerror ({detail})"),
            _ => match err.limit() {
                Some(limit) => format!("limitexceeded ({limit})"),
                None => err.name().to_string(),
            },
        };
        let command = match err {
            PsError::Undefined(name) => cap_text(name, ERROR_NAME_LIMIT),
            _ => self.last_executed_name().map_or_else(
                || "--none--".to_string(),
                |n| cap_text(&n, ERROR_NAME_LIMIT),
            ),
        };
        // The chain's innermost entry is the source still open when the
        // error left the machine, which beats the sticky location: a
        // `stop` that unwound a `run` file mid-procedure scans no token
        // to correct it. The sticky one serves a top-level `stop`, whose
        // stack is already drained (no chain).
        let line = self.error_chain.first().map(|(_, l)| *l).or(self.last_line);
        match line {
            Some(line) => {
                let at = self.error_location(line);
                format!("%%[ Error: {kind}; OffendingCommand: {command}; Line: {at} ]%%")
            }
            None => format!("%%[ Error: {kind}; OffendingCommand: {command} ]%%"),
        }
    }

    /// Pull the next object to execute off the execution stack, popping
    /// exhausted frames and iterating loop frames as needed.
    #[inline(always)]
    fn next_item(&mut self) -> Result<Option<Item>, PsError> {
        // Frame inspection and stack mutation can't overlap borrows, so
        // each pass decides on an action first, then applies it.
        enum Action {
            Yield(Item),
            Pop,
            PopThenPush(Object),
            PopThenPush2(Object, Object),
            Iterate(PsArray),
            IterateWith(Object, PsArray),
            IterateWith2(Object, Object, PsArray),
            /// Show frame: push operands, then execute the target with
            /// procedure-call semantics (BuildChar, kshow proc).
            ExecWith(Vec<Object>, Object),
            /// Show frame did synchronous work; go around again.
            Nothing,
            /// An eexec source finished: it carried a systemdict push
            /// that ends with it.
            PopScannerAndDict,
            /// A binary object sequence was scanned (raw bytes): decode it
            /// and run its top-level objects in order, as if each had been
            /// a token (#733).
            RunSequence(Vec<u8>),
            /// A `run` file's scanner is exhausted (#1043): pop it and give
            /// the error location back to the source that ran it.
            PopRunScanner,
            /// A profiled call returned (`--profile`).
            ProfExit,
            /// A pattern's `PaintProc` returned (#1038).
            PatternDone,
            /// An `execform` PaintProc returned (#1271).
            FormDone,
            /// A marking glyph step found a current pattern whose
            /// `PaintProc` has not run (#1341): run it, then step again.
            RunPattern(Rc<crate::pattern::LazyPattern>, Object),
            /// A data-source procedure returned its string (#1697): hand
            /// it to the filter and carry on.
            Feed(Rc<crate::file::ProcFeed>),
            /// A CIE-based space's last procedure returned (#1698).
            CieDone,
        }
        // Iterations of an empty body yield nothing, so they run here, in a
        // row, inside one step. After `EMPTY_RUN` of them the call returns
        // `Item::Proc` with no procedure on top, which the step loops take
        // as a step that did nothing; so `step_n` always gets back control
        // and every slice is bounded (#900).
        let mut empty_run = 0u32;
        loop {
            // A Type 3 glyph's end restores its graphics state, which can
            // bring an older page device back (#909).
            let mut stepped_show = false;
            // A finished image's shading-pattern layer work (#1298).
            let mut layer_work = 0;
            // An image frame steps with the limits now in force, not the
            // ones it began with: its data-source procedure has spent steps
            // since, which its shading pattern's layer must not spend again
            // (Codex round 2 on PR #1367).
            let image_probe =
                matches!(self.estack.last(), Some(Frame::Image(_))).then(|| self.limit_probe());
            // The frame first: it is the cheaper test, and this runs on
            // every pass (#1669).
            let show_probe = (matches!(self.estack.last(), Some(Frame::Show(_)))
                && !self.limits.is_none())
            .then(|| self.limit_probe());
            let action = {
                // Split borrow: the scanner needs the dictionary stack
                // (for //immediate names), the show frame the graphics
                // state, while the frame itself is borrowed.
                let Interp {
                    estack,
                    dstack,
                    gfx,
                    ostack,
                    object_format,
                    shadow_trace,
                    source_lines,
                    main_file_name,
                    ..
                } = self;
                let Some(frame) = estack.last_mut() else {
                    return Ok(None);
                };
                match frame {
                    Frame::Scanner(lexer) => match lexer.next_token_in(*object_format != 0)? {
                        None => {
                            if lexer.pop_systemdict {
                                Action::PopScannerAndDict
                            } else if lexer.run_name().is_some() {
                                Action::PopRunScanner
                            } else {
                                Action::Pop
                            }
                        }
                        Some(Token::RBrace) => {
                            return Err(PsError::Syntax("'}' with no matching '{'".to_string()));
                        }
                        Some(Token::LBrace) => {
                            let positions = Positions {
                                table: source_lines,
                                main_name: main_file_name,
                                lint: shadow_trace.is_some(),
                            };
                            let body = scan_procedure(lexer, 0, dstack, Some(&positions));
                            // A body cut by a dry procedure source gives back
                            // everything it took, its `{` too (#1697).
                            lexer.end_scan(&body)?;
                            Action::Yield(Item::Obj(body?))
                        }
                        Some(Token::ImmediateName(n)) => {
                            Action::Yield(Item::Obj(resolve_immediate(&n, dstack)?))
                        }
                        Some(Token::BinarySeq(bytes)) => Action::RunSequence(bytes),
                        Some(tok) => Action::Yield(Item::Obj(token_to_object(tok))),
                    },
                    // The step loop runs procedure elements itself
                    // (`proc_step`, #863). An exhausted frame is popped
                    // as it yields its last element, so this `Pop` is
                    // only a safeguard.
                    Frame::Proc { body, pc } => {
                        if *pc < body.len() {
                            return Ok(Some(Item::Proc));
                        }
                        Action::Pop
                    }
                    Frame::Repeat { body, remaining } => {
                        if *remaining <= 0 {
                            Action::Pop
                        } else {
                            *remaining -= 1;
                            Action::Iterate(body.clone())
                        }
                    }
                    Frame::Loop { body } => Action::Iterate(body.clone()),
                    Frame::PathForall { elems, idx, procs } => match elems.get(*idx) {
                        None => Action::Pop,
                        Some(el) => {
                            let (coords, proc) = match el {
                                PathForallEl::Move(x, y) => {
                                    (vec![Object::real(*x), Object::real(*y)], procs[0].clone())
                                }
                                PathForallEl::Line(x, y) => {
                                    (vec![Object::real(*x), Object::real(*y)], procs[1].clone())
                                }
                                PathForallEl::Curve(c) => (
                                    c.iter().map(|v| Object::real(*v)).collect(),
                                    procs[2].clone(),
                                ),
                                PathForallEl::Close => (Vec::new(), procs[3].clone()),
                            };
                            *idx += 1;
                            Action::ExecWith(coords, proc)
                        }
                    },
                    Frame::For { body, control } => {
                        if control.finished() {
                            Action::Pop
                        } else {
                            let v = control.value();
                            control.current += control.increment;
                            Action::IterateWith(v, body.clone())
                        }
                    }
                    Frame::Forall { body, src } => match src {
                        ForallSrc::Array(a, i) => match a.get(*i) {
                            None => Action::Pop,
                            Some(el) => {
                                *i += 1;
                                Action::IterateWith(el, body.clone())
                            }
                        },
                        ForallSrc::Str(s, i) => match s.byte(*i) {
                            None => Action::Pop,
                            Some(b) => {
                                *i += 1;
                                Action::IterateWith(Object::int(i64::from(b)), body.clone())
                            }
                        },
                        ForallSrc::Pairs(_, pairs, i) => match pairs.get(*i) {
                            None => Action::Pop,
                            Some((k, v)) => {
                                let (k, v) = (k.clone(), v.clone());
                                *i += 1;
                                Action::IterateWith2(k, v, body.clone())
                            }
                        },
                    },
                    // Reached from above means the stopped procedure ran
                    // to completion without stopping.
                    Frame::StopMark => Action::PopThenPush(Object::bool(false)),
                    Frame::ProfReturn => Action::ProfExit,
                    Frame::Pattern(_) => Action::PatternDone,
                    Frame::Form(_) => Action::FormDone,
                    Frame::Show(ctx) => {
                        // A glyph to paint in a pattern whose `PaintProc`
                        // has not run: run it, and this step again after.
                        if ctx.paints()
                            && let Some((lazy, dict)) = gfx.pending_pattern()
                        {
                            Action::RunPattern(lazy, dict)
                        } else {
                            stepped_show = true;
                            // With the limits now in force, as an image
                            // frame steps (#1332): a glyph's pattern layout
                            // is held against the steps left, and the work
                            // is charged below.
                            if let Some(probe) = show_probe {
                                ctx.set_limit_probe(probe);
                            }
                            let step = ctx.step(gfx);
                            layer_work = ctx.take_work();
                            let step = step?;
                            match step {
                                ShowStep::Pop => Action::Pop,
                                ShowStep::PopPushWidth(wx, wy) => {
                                    Action::PopThenPush2(Object::real(wx), Object::real(wy))
                                }
                                ShowStep::Exec { operands, target } => {
                                    Action::ExecWith(operands, target)
                                }
                                ShowStep::Again => Action::Nothing,
                            }
                        }
                    }
                    Frame::PostOp(PostOp::Transfer(run)) => match run.step(ostack)? {
                        crate::transfer::Step::Call(input, proc) => {
                            Action::ExecWith(vec![Object::real(input)], proc)
                        }
                        crate::transfer::Step::Done(done) => {
                            match done {
                                crate::transfer::Done::Transfer(t) => gfx.set_transfer(t),
                                crate::transfer::Done::BlackGeneration(t) => {
                                    gfx.set_black_generation(t)
                                }
                                crate::transfer::Done::UndercolorRemoval(t) => {
                                    gfx.set_undercolor_removal(t)
                                }
                            }
                            Action::Pop
                        }
                    },
                    Frame::PostOp(PostOp::Tint(run)) => match run.step(ostack)? {
                        crate::tint::Step::Call(operands, proc) => Action::ExecWith(operands, proc),
                        crate::tint::Step::Done(sampled) => {
                            crate::tint::finish(gfx, run, sampled);
                            Action::Pop
                        }
                    },
                    Frame::PostOp(PostOp::Cie(run)) => match run.step(ostack)? {
                        crate::cie::Step::Call(x, proc) => {
                            Action::ExecWith(vec![Object::real(x)], proc)
                        }
                        crate::cie::Step::Done => Action::CieDone,
                    },
                    Frame::PostOp(PostOp::Screen(run)) => match run.step(ostack)? {
                        crate::screen::Step::Call(x, y, spot) => {
                            Action::ExecWith(vec![Object::real(x), Object::real(y)], spot)
                        }
                        crate::screen::Step::Done(h, short) => {
                            gfx.set_halftone(Some(h));
                            // gs installs the screen, then runs out of operands.
                            if short {
                                return Err(PsError::StackUnderflow);
                            }
                            Action::Pop
                        }
                    },
                    Frame::PostOp(PostOp::Feed(run)) => {
                        // Exactly one object above the operands, and a
                        // string; anything else stays on the stack for the
                        // error, as in gs.
                        let string = ostack.len() == run.depth + 1
                            && matches!(ostack.last().map(|o| &o.value), Some(Value::String(_)));
                        if !string {
                            return Err(PsError::Typecheck);
                        }
                        Action::Feed(run.feed.clone())
                    }
                    Frame::PostOp(op) => {
                        match op {
                            PostOp::Transfer(_)
                            | PostOp::Screen(_)
                            | PostOp::Tint(_)
                            | PostOp::Feed(_)
                            | PostOp::Cie(_) => {
                                unreachable!("matched above")
                            }
                            PostOp::SeparationColor { alt_ncomp, cie } => {
                                let n = *alt_ncomp as usize;
                                // Checked before anything is popped: a bad
                                // result stays on the stack (#1047).
                                let Some(top) = ostack.len().checked_sub(n).map(|i| &ostack[i..])
                                else {
                                    return Err(PsError::StackUnderflow);
                                };
                                if top.iter().any(|o| o.num().is_none()) {
                                    return Err(PsError::Typecheck);
                                }
                                let mut comps = [0f64; 4];
                                for slot in comps[..n].iter_mut().rev() {
                                    let o = ostack.pop().ok_or(PsError::StackUnderflow)?;
                                    *slot = match o.value {
                                        Value::Integer(i) => i as f64,
                                        Value::Real(r) => r,
                                        _ => return Err(PsError::Typecheck),
                                    };
                                }
                                match (cie, n) {
                                    // Clamped into its ranges, not to 0..1
                                    // (gs, #1731).
                                    (Some(space), _) => {
                                        let (r, g, b) = space.rgb(&comps[..n]);
                                        gfx.set_rgb(r, g, b);
                                    }
                                    (None, 1) => gfx.set_rgb(comps[0], comps[0], comps[0]),
                                    (None, 3) => gfx.set_rgb(comps[0], comps[1], comps[2]),
                                    _ => gfx.set_cmyk(comps[0], comps[1], comps[2], comps[3]),
                                }
                            }
                        }
                        Action::Pop
                    }
                    Frame::Image(ctx) => {
                        if ctx.waiting() {
                            // The data-source procedure's result, which must
                            // be a string; anything else stays on the stack
                            // for the error, as in Ghostscript (#1047).
                            match ostack.last().map(|o| &o.value) {
                                Some(Value::String(_)) => {}
                                Some(_) => return Err(PsError::Typecheck),
                                None => return Err(PsError::StackUnderflow),
                            }
                            let s = ostack.pop().ok_or(PsError::StackUnderflow)?;
                            ctx.supply(s)?;
                        }
                        if let Some(probe) = image_probe {
                            ctx.probe = probe;
                        }
                        match ctx.step(gfx)? {
                            ImageStep::Exec(p) => Action::ExecWith(Vec::new(), p),
                            ImageStep::Done => {
                                layer_work = ctx.layer_work.take();
                                Action::Pop
                            }
                        }
                    }
                }
            };
            if layer_work > 0 {
                self.charge_probed_steps(layer_work / 1024);
            }
            if stepped_show {
                if let Some(Frame::Show(ctx)) = self.estack.last_mut() {
                    let missing = ctx.take_missing();
                    self.note_missing_glyphs(missing);
                }
                self.after_device_change();
                self.device_restore_result()?;
            }
            match action {
                Action::Yield(o) => {
                    self.sync_scan_line();
                    return Ok(Some(o));
                }
                Action::Pop => {
                    self.estack.pop();
                }
                Action::Feed(feed) => {
                    let obj = self.ostack.last().ok_or(PsError::StackUnderflow)?;
                    obj.check_readable()?;
                    let Value::String(s) = &obj.value else {
                        return Err(PsError::Typecheck);
                    };
                    // The copy into the filter's buffer is asked of the heap
                    // and counted as work (a step per KiB) before it is made.
                    let len = s.len();
                    let s = s.clone();
                    self.charge_copy(len)?;
                    feed.deliver(&s.borrow_bytes());
                    self.ostack.pop();
                    self.estack.pop();
                }
                Action::PopThenPush(o) => {
                    self.estack.pop();
                    self.push(o);
                }
                Action::PopThenPush2(a, b) => {
                    self.estack.pop();
                    self.push(a);
                    self.push(b);
                }
                Action::Iterate(body) => {
                    self.tick()?;
                    if body.is_empty() {
                        empty_run += 1;
                        if empty_run == EMPTY_RUN {
                            return Ok(Some(Item::Proc));
                        }
                        continue;
                    }
                    self.push_proc_frame(body)?;
                }
                Action::IterateWith(v, body) => {
                    self.tick()?;
                    self.push(v);
                    if body.is_empty() {
                        empty_run += 1;
                        if empty_run == EMPTY_RUN {
                            return Ok(Some(Item::Proc));
                        }
                        continue;
                    }
                    self.push_proc_frame(body)?;
                }
                Action::IterateWith2(a, b, body) => {
                    self.tick()?;
                    self.push(a);
                    self.push(b);
                    if body.is_empty() {
                        empty_run += 1;
                        if empty_run == EMPTY_RUN {
                            return Ok(Some(Item::Proc));
                        }
                        continue;
                    }
                    self.push_proc_frame(body)?;
                }
                Action::ExecWith(operands, target) => {
                    for o in operands {
                        self.push(o);
                    }
                    let empty = target.executable
                        && matches!(&target.value, Value::Array(a) if a.is_empty());
                    self.exec_object(target)?;
                    // An empty procedure yields nothing, like an empty loop
                    // body: count it toward the same run (#903).
                    if empty {
                        empty_run += 1;
                        if empty_run == EMPTY_RUN {
                            return Ok(Some(Item::Proc));
                        }
                    }
                }
                // A show frame that painted a glyph itself (#903).
                Action::Nothing => {
                    empty_run += 1;
                    if empty_run == EMPTY_RUN {
                        return Ok(Some(Item::Proc));
                    }
                }
                Action::PopScannerAndDict => {
                    if let Some(frame) = self.estack.pop() {
                        self.cleanup_unwound_frame(frame, false);
                    }
                }
                Action::RunSequence(bytes) => {
                    // The scanner is still the top frame: errors from running
                    // the sequence belong to its line, as for a plain token.
                    self.sync_scan_line();
                    let items = self.decode_sequence(&bytes)?;
                    // An executable string in the sequence runs as the
                    // procedure frame meets it (`proc_source`, #1122).
                    self.push_proc_frame(PsArray::from_vec(items))?;
                }
                Action::PopRunScanner => {
                    self.estack.pop();
                    self.restore_scan_location();
                }
                Action::ProfExit => {
                    self.estack.pop();
                    self.prof_exit();
                }
                Action::PatternDone => {
                    if let Some(Frame::Pattern(run)) = self.estack.pop() {
                        self.finish_pattern(*run)?;
                    }
                }
                Action::FormDone => {
                    if let Some(Frame::Form(run)) = self.estack.pop() {
                        self.finish_form(*run)?;
                    }
                }
                Action::RunPattern(lazy, dict) => {
                    self.realize_pattern(lazy, dict, None)?;
                }
                Action::CieDone => {
                    if let Some(Frame::PostOp(PostOp::Cie(run))) = self.estack.pop() {
                        self.finish_cie(*run)?;
                    }
                }
            }
        }
    }

    /// Execute one object a scanner yielded. Only executable names and
    /// operators actually execute here; an executable array in this
    /// position is *pushed* (that's what makes `{...}` a deferred
    /// procedure), as is everything literal. An executable string or file
    /// can only get here through `//name`, and runs as source, as it does
    /// in an executing procedure (#1321).
    #[inline(always)]
    fn execute_element(&mut self, obj: Object) -> Result<(), PsError> {
        match (&obj.value, obj.executable) {
            (Value::Name(n), true) => self.execute_name(n.id()),
            (Value::Operator(op), true) => self.run_op(op.func, op.name),
            (Value::String(_) | Value::File(_), true) => self.execute_resolved(obj, NO_NAME),
            _ => {
                self.push(obj);
                Ok(())
            }
        }
    }

    /// Run procedure `body` as a call of `id`: plant a [`Frame::ProfReturn`]
    /// below its frame and open the call in the profiler.
    ///
    /// A procedure whose last element calls another (or itself) drops its
    /// frame first, so a chain of tail calls leaves a run of markers on top
    /// of the exec stack, one per procedure in tail position. A call to a
    /// name already in that run counts but plants no new marker, which keeps
    /// tail recursion at constant depth, as it is without `--profile`. (The
    /// time then belongs to the innermost open call, the last procedure of
    /// the chain to plant a marker: with mutual tail recursion `ping` <->
    /// `pong`, the body of both counts as `pong`'s exclusive time.)
    ///
    /// Each open call holds two exec-stack slots (marker and body frame),
    /// so non-tail recursion runs out at about half the depth it does in a
    /// plain run (`execstackoverflow`, about 5,000 levels instead of 10,000).
    #[cold]
    #[inline(never)]
    fn prof_call(&mut self, id: u32, body: PsArray) -> Result<(), PsError> {
        let run = self
            .estack
            .iter()
            .rev()
            .take_while(|f| matches!(f, Frame::ProfReturn))
            .count();
        let Some(p) = self.profile.as_mut() else {
            return self.push_proc_frame(body);
        };
        if run > 0 && p.tail_has(run, id) {
            p.count_only(id);
            return self.push_proc_frame(body);
        }
        self.push_frame(Frame::ProfReturn)?;
        if let Some(p) = self.profile.as_mut() {
            p.enter(id);
        }
        let pushed = self.push_proc_frame(body);
        if pushed.is_err() {
            self.estack.pop();
            if let Some(p) = self.profile.as_mut() {
                p.abort_enter();
            }
        }
        pushed
    }

    fn prof_exit(&mut self) {
        if let Some(p) = self.profile.as_mut() {
            p.exit();
        }
    }

    /// Turn on the per-procedure profile (`pscat --profile`, issue #737)
    /// for the programs this interpreter runs from now on. Call it before
    /// the program starts: a call already running is not counted.
    #[doc(hidden)]
    pub fn enable_profile(&mut self) {
        self.profile = Some(Box::new(crate::profile::Profiler::new()));
    }

    /// Also record who called whom (`--profile-graph`); call it right
    /// after [`enable_profile`](Self::enable_profile).
    #[doc(hidden)]
    pub fn enable_profile_graph(&mut self) {
        if let Some(p) = self.profile.as_mut() {
            p.set_graph();
        }
    }

    /// Also time each built-in operator (`--profile-ops`); call it right
    /// after [`enable_profile`](Self::enable_profile). Slows the run more
    /// than `--profile` alone: two clock reads per operator. Rows are
    /// keyed by `Operator::name`, as operator identity is (#881, #885).
    #[doc(hidden)]
    pub fn enable_profile_ops(&mut self) {
        if let Some(p) = self.profile.as_mut() {
            p.set_ops();
            self.instrumented = true;
        }
    }

    /// What the profile has recorded so far (finished calls only), or
    /// `None` if [`enable_profile`](Self::enable_profile) was not called.
    #[doc(hidden)]
    pub fn profile_report(&self) -> Option<crate::profile::ProfileReport> {
        self.profile.as_ref().map(|p| p.report())
    }

    /// Execute the executable name with interned id `id`: look it up on
    /// the dictionary stack and run what it resolves to. Numbers come out
    /// of the dictionary copied inline (#863).
    #[inline]
    fn execute_name(&mut self, id: u32) -> Result<(), PsError> {
        self.last_name = Some(id);
        let resolved = self
            .dstack
            .iter()
            .rev()
            .find_map(|d| d.borrow().get_id_ref(id).map(Object::clone_inline))
            .ok_or_else(|| undefined(id))?;
        self.execute_resolved(resolved, id)
    }

    /// Execute the object a name resolved to. Unlike `execute_element`,
    /// an executable array here *runs* — this is a procedure call.
    ///
    /// `via` is the name the object was reached through, or [`NO_NAME`]
    /// (`exec`, a conditional's branch): `--profile` attributes a
    /// procedure body to the name it ran through (#737).
    #[inline(always)]
    fn execute_resolved(&mut self, mut obj: Object, via: u32) -> Result<(), PsError> {
        // A name may resolve to another executable name; follow the chain
        // with a budget so `a -> b -> a` cycles error out instead of
        // spinning forever.
        let mut hops = 0;
        loop {
            if !obj.executable {
                self.push(obj);
                return Ok(());
            }
            match &obj.value {
                Value::Operator(op) => return self.run_op(op.func, op.name),
                Value::Array(_) => {
                    // Move the body out rather than cloning it (and then
                    // dropping `obj`): one refcount round trip fewer.
                    let Value::Array(body) = obj.value else {
                        unreachable!()
                    };
                    if via != NO_NAME && self.profile.is_some() {
                        return self.prof_call(via, body);
                    }
                    return self.push_proc_frame(body);
                }
                // An executable string runs as source — the `(...) cvx
                // exec` idiom found code uses constantly.
                Value::String(s) => {
                    // `noaccess` forbids running it (#1321).
                    if obj.noaccess {
                        return Err(PsError::InvalidAccess);
                    }
                    // The scanner works on a copy of the string, so the
                    // copy is asked of the memory cap first (#1209).
                    self.check_alloc(s.len())?;
                    let lexer = Lexer::new(s.to_vec())
                        .with_limits(self.decode_budget.clone())
                        .exit_through();
                    return self.push_frame(Frame::Scanner(lexer));
                }
                // An executable file runs in place, sharing its position
                // with everything else holding the handle.
                Value::File(f) => {
                    if obj.noaccess {
                        return Err(PsError::InvalidAccess);
                    }
                    let lexer = Lexer::from_file(f.clone())
                        .with_limits(self.decode_budget.clone())
                        .exit_through();
                    return self.push_frame(Frame::Scanner(lexer));
                }
                Value::Name(n) => {
                    hops += 1;
                    if hops > 100 {
                        return Err(PsError::Limitcheck);
                    }
                    let id = n.id();
                    self.last_name = Some(id);
                    let next = self
                        .load_id(id)
                        .ok_or_else(|| PsError::Undefined(n.to_string()))?;
                    obj = next;
                }
                _ => {
                    self.push(obj);
                    return Ok(());
                }
            }
        }
    }

    /// `execstackoverflow` if running `obj` would need a frame and the
    /// execution stack is full: `if`, `ifelse` and `exec` ask before they
    /// take their operands, so the error leaves them on the stack, as in
    /// Ghostscript (#1047). An executable name counts for what it resolves
    /// to (#1242): `/r cvx exec` on a full stack leaves `r`.
    #[inline]
    pub(crate) fn exec_room(&self, obj: &Object) -> Result<(), PsError> {
        if self.estack.len() < EXEC_STACK_LIMIT {
            return Ok(());
        }
        if self.would_push_frame(obj) {
            return Err(PsError::ExecStackOverflow);
        }
        Ok(())
    }

    /// Whether `execute_resolved` would push a frame to run `obj`. Only
    /// asked on a full execution stack, so it is out of line. It follows an
    /// executable name chain as `execute_resolved` does (same 100-hop
    /// budget, no write to `last_name`) and stops at anything that fails or
    /// runs without a frame (an undefined name, an operator, a `noaccess`
    /// string or file): execution raises those errors itself.
    #[cold]
    #[inline(never)]
    fn would_push_frame(&self, obj: &Object) -> bool {
        let mut cur = obj.clone();
        let mut hops = 0;
        loop {
            if !cur.executable {
                return false;
            }
            match &cur.value {
                Value::Array(a) => return !a.is_empty(),
                Value::String(_) | Value::File(_) => return !cur.noaccess,
                Value::Name(n) => {
                    hops += 1;
                    if hops > 100 {
                        return false;
                    }
                    match self.load_id(n.id()) {
                        Some(next) => cur = next,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
    }

    #[inline(always)]
    fn push_proc_frame(&mut self, body: PsArray) -> Result<(), PsError> {
        if body.is_empty() {
            return Ok(());
        }
        if self.estack.len() >= EXEC_STACK_LIMIT {
            return Err(PsError::ExecStackOverflow);
        }
        self.estack.push(Frame::Proc { body, pc: 0 });
        Ok(())
    }

    /// A marking operator's gate (#1341): when the current colour is a
    /// pattern whose `PaintProc` has not run, start it and arrange for the
    /// operator `op` to run again once the tile is made, returning `true`:
    /// the operator returns at once, having changed nothing. `false`:
    /// nothing to run, carry on. gs does the same at the first mark.
    pub(crate) fn pattern_gate(&mut self, op: crate::object::Operator) -> Result<bool, PsError> {
        let Some((lazy, dict)) = self.gfx.pending_pattern() else {
            return Ok(false);
        };
        self.realize_pattern(lazy, dict, Some(op))?;
        Ok(true)
    }

    /// Run `lazy`'s `PaintProc` now, with `dict` on the operand stack
    /// above whatever is there. `retry` is run again after it.
    pub(crate) fn realize_pattern(
        &mut self,
        lazy: Rc<crate::pattern::LazyPattern>,
        dict: Object,
        retry: Option<crate::object::Operator>,
    ) -> Result<(), PsError> {
        let Value::Array(body) = &lazy.proc_.value else {
            return Err(PsError::Typecheck);
        };
        let body = body.clone();
        let len = self.ostack.len();
        let take = len.min(PATTERN_KEEP);
        // The copy of the operands, asked of the heap and charged (a step per
        // 64 of them) before it is made and before anything changes, so a
        // refusal leaves the marking operator's operands where they are
        // (#1505, as `execform`'s copy is).
        self.check_alloc(take.saturating_mul(std::mem::size_of::<Object>()))?;
        self.poll_limits((take / 64 + 1) as u64)?;
        let saved = self.ostack[len - take..].to_vec();
        self.gfx.begin_pattern(&lazy)?;
        let frames = [
            retry.map(|op| Frame::Proc {
                body: PsArray::from_vec(vec![Object::exec(Value::Operator(op))]),
                pc: 0,
            }),
            Some(Frame::Pattern(Box::new(PatternRun {
                lazy,
                keep: len - take,
                saved,
            }))),
        ];
        for frame in frames.into_iter().flatten() {
            if let Err(e) = self.push_frame(frame) {
                // The retry frame, if pushed, is left for the unwind below.
                self.gfx.abort_pattern();
                return Err(e);
            }
        }
        self.push(dict);
        self.push_proc_frame(body)
    }

    /// The `PaintProc` returned: make the tile, remember it with the
    /// pattern, and put the operator's operands back as they were.
    fn finish_pattern(&mut self, run: PatternRun) -> Result<(), PsError> {
        let made = self.gfx.end_pattern();
        // The operands go back whether or not the tile was made (#1477): a
        // limit that refuses it leaves the marking operator's operands as
        // they were, as one met inside the `PaintProc` does (#1505).
        self.put_back_pattern_operands(run.keep, run.saved);
        run.lazy.set_tile(made?);
        Ok(())
    }

    /// The operands a marking operator found when its pattern's `PaintProc`
    /// started, put back over whatever the `PaintProc` left: the stack cut
    /// to `keep` and `saved` on top of it, as `finish_pattern` and a limit's
    /// unwind both do.
    fn put_back_pattern_operands(&mut self, keep: usize, saved: Vec<Object>) {
        self.ostack.truncate(keep);
        self.ostack.extend(saved);
    }

    // --- execform (#1271) ---------------------------------------------

    /// `execstackoverflow` when another open form would pass
    /// [`MAX_FORM_DEPTH`] or the execution stack could not hold its two
    /// frames. Asked before anything is changed: `execform` leaves its
    /// operands where they were, as gs does.
    pub(crate) fn form_room(&self) -> Result<(), PsError> {
        if self.form_depth >= MAX_FORM_DEPTH || self.estack.len() + 2 > EXEC_STACK_LIMIT {
            return Err(PsError::ExecStackOverflow);
        }
        Ok(())
    }

    /// Everything `execform` is about to allocate, asked of the limits once,
    /// before the first of it is made and before anything is changed (a
    /// refused `execform` leaves the form alone too). Asking one by one would
    /// let each see headroom the one before it was about to take (Codex round
    /// 1). The allocations, in the order they are made:
    ///
    /// 1. the `gsave`'s copy of the whole graphics state
    ///    ([`GraphicsState::copy_bytes`]: the path, the `clipsave` stack, the
    ///    dash vector);
    /// 2. the page-sized clip mask of the `/BBox` (its few path segments are
    ///    a constant);
    /// 3. the copy of the top [`FORM_KEEP`] operands, for an error;
    /// 4. the journal's copy of the form dictionary, `snapshot_slots` of
    ///    them, when the form is given its `/Implementation` inside a `save`;
    /// 5. the frame and the second copy of the form on the operand stack,
    ///    which are constants.
    ///
    /// With more than [`FORM_NESTING_FLOOR`] forms open the pixels of all the
    /// open masks are also held to [`crate::pattern::MAX_NESTED_PIXELS`]
    /// (`limitcheck`): a form that paints itself would otherwise reach
    /// gigabytes at a high resolution before [`MAX_FORM_DEPTH`] stopped it.
    /// The first forms are never refused for their size: each holds what any
    /// `rectclip` holds. The steps charged are a step per 16 KiB of state
    /// copied and per 64 operands or journal slots.
    pub(crate) fn form_preflight(&mut self, snapshot_slots: usize) -> Result<(), PsError> {
        self.form_room()?;
        let pixels = u64::from(self.gfx.pixmap.width()) * u64::from(self.gfx.pixmap.height());
        if Self::nested_forms_too_big(self.form_depth + 1, pixels) {
            return Err(PsError::Limitcheck);
        }
        let state = self.gfx.state().copy_bytes();
        let take = self.ostack.len().min(FORM_KEEP);
        let bytes = state
            .saturating_add(usize::try_from(pixels).unwrap_or(usize::MAX))
            .saturating_add(take.saturating_mul(std::mem::size_of::<Object>()))
            .saturating_add(snapshot_slots.saturating_mul(FORM_DICT_SLOT_BYTES));
        self.check_alloc(bytes)?;
        self.poll_limits((state / 16384 + take / 64 + snapshot_slots / 64 + 1) as u64)
    }

    /// Whether `open` forms, each holding a clip mask of `pixels`, are more
    /// than a form is let hold: more than [`FORM_NESTING_FLOOR`] of them and
    /// over [`crate::pattern::MAX_NESTED_PIXELS`] between them.
    pub(crate) fn nested_forms_too_big(open: usize, pixels: u64) -> bool {
        open > FORM_NESTING_FLOOR
            && (open as u64).saturating_mul(pixels) > crate::pattern::MAX_NESTED_PIXELS
    }

    /// Run `paintproc` for `form`, which is on top of the operand stack
    /// with its `gsave`, `concat` and `rectclip` already done (`execform`).
    /// The PaintProc is given the form twice, as gs gives it, and the form
    /// frame below it does the rest when it returns ([`Interp::finish_form`])
    /// or is unwound ([`Interp::abort_form`]).
    ///
    /// A refusal before the frame is on the execution stack undoes the
    /// `gsave` itself; a failure after it is the frame's to clean up.
    pub(crate) fn begin_form(&mut self, form: Object, paintproc: Object) -> Result<(), PsError> {
        let len = self.ostack.len();
        let take = len.min(FORM_KEEP);
        // Room and the operand copy were asked for before anything changed
        // (`execform`); an executable string or file with `noaccess` is
        // refused as `exec` refuses it.
        if paintproc.executable && paintproc.noaccess {
            self.grestore_form();
            return Err(PsError::InvalidAccess);
        }
        let saved = self.ostack[len - take..].to_vec();
        self.estack.push(Frame::Form(Box::new(FormRun {
            saved,
            keep: len - take,
        })));
        self.form_depth += 1;
        self.push(form);
        self.exec_object(paintproc)
    }

    /// The form's own `grestore`: the operator, with its save boundary.
    fn grestore_form(&mut self) {
        self.do_grestore();
    }

    /// Put the operands the form had back, when the PaintProc has left the
    /// stack as deep as the operands under the ones saved.
    fn restore_form_operands(&mut self, run: FormRun) {
        if self.ostack.len() >= run.keep {
            self.ostack.truncate(run.keep);
            self.ostack.extend(run.saved);
        }
    }

    /// The PaintProc returned. gs's clean-up of what it left: scan down from
    /// the top for the first dictionary with an `/Implementation` (the form,
    /// which `execform` gave one), and remove it and everything above it;
    /// with none, remove the top operand. A PaintProc that took the form it
    /// was given leaves the second copy, and that is removed. Then the
    /// `grestore`. A stop in the scan (the limits look at it every
    /// [`FORM_SCAN_CHUNK`] operands, before the chunk is read) or an empty
    /// stack puts the form's operands back first.
    fn finish_form(&mut self, run: FormRun) -> Result<(), PsError> {
        self.form_depth -= 1;
        let cleaned = self.clean_form_stack();
        if cleaned.is_err() {
            self.restore_form_operands(run);
            // The operator that ran last is the PaintProc's, not the one
            // that failed.
            if self.error_command.is_none() {
                self.error_command =
                    Some(Object::exec(Value::Name(crate::name::intern("execform"))));
            }
        }
        self.grestore_form();
        cleaned.and(self.device_restore_result())
    }

    fn clean_form_stack(&mut self) -> Result<(), PsError> {
        self.poll_limits(1)?;
        let mut at = self.ostack.len();
        let mut since = 0;
        while at > 0 {
            if since == FORM_SCAN_CHUNK {
                self.poll_limits((FORM_SCAN_CHUNK / 64) as u64)?;
                since = 0;
            }
            at -= 1;
            since += 1;
            if let Value::Dict(d) = &self.ostack[at].value
                && d.borrow().get("Implementation").is_some()
            {
                self.ostack.truncate(at);
                return Ok(());
            }
        }
        self.ostack.pop().map(drop).ok_or(PsError::StackUnderflow)
    }

    /// A form's frame was unwound (an error, `stop`, `quit` or a limit).
    fn abort_form(&mut self, run: FormRun) {
        self.form_depth -= 1;
        self.restore_form_operands(run);
        self.grestore_form();
    }

    /// The pattern `makepattern` made for `d`, if it made one.
    pub(crate) fn pattern_lazy(&self, d: &Rc<RefCell<Dict>>) -> Option<crate::pattern::PatternRef> {
        self.patterns
            .get(&(Rc::as_ptr(d) as usize))
            .filter(|(weak, _)| weak.as_ptr() == Rc::as_ptr(d) && weak.strong_count() > 0)
            .map(|(_, lazy)| lazy.clone())
    }

    /// Remember `lazy` as the pattern of dictionary `d` (`makepattern`).
    pub(crate) fn remember_pattern(
        &mut self,
        d: &Rc<RefCell<Dict>>,
        lazy: crate::pattern::PatternRef,
    ) {
        // Drop entries whose dictionaries are gone, so a loop of
        // makepatterns keeps only the patterns still reachable. (A weak
        // reference keeps its allocation, so a live entry's address is
        // never another dictionary's.)
        self.patterns.retain(|_, (weak, _)| weak.strong_count() > 0);
        self.patterns
            .insert(Rc::as_ptr(d) as usize, (Rc::downgrade(d), lazy));
    }

    /// Park `post` as a continuation, put `operands` on the operand
    /// stack, and run `proc` above it — the pattern for any operator
    /// that needs a PostScript procedure's result (never recurse).
    pub(crate) fn begin_postop(
        &mut self,
        post: PostOp,
        operands: Vec<Object>,
        proc: &Object,
    ) -> Result<(), PsError> {
        let Value::Array(body) = &proc.value else {
            return Err(PsError::Typecheck);
        };
        if !proc.executable {
            return Err(PsError::Typecheck);
        }
        self.push_frame(Frame::PostOp(post))?;
        for o in operands {
            self.push(o);
        }
        self.push_proc_frame(body.clone())
    }

    /// Start sampling a transfer function's procedures (#1267): park the
    /// run as a continuation on the execution stack. The step loop reaches it
    /// again after each call, so the limits are charged and polled by the
    /// ordinary machine as the procedures run.
    pub(crate) fn begin_transfer(&mut self, run: crate::transfer::Run) -> Result<(), PsError> {
        self.push_frame(Frame::PostOp(PostOp::Transfer(Box::new(run))))
    }

    /// Start sampling a DeviceN tint transform (#1275), parked on the
    /// execution stack like a transfer run. With `retry`, that operator runs
    /// again once the run is done (a shading's space, sampled for `shfill`
    /// or `makepattern`, which find it then).
    pub(crate) fn begin_tint(
        &mut self,
        run: crate::tint::Run,
        retry: Option<crate::object::Operator>,
    ) -> Result<(), PsError> {
        if self.estack.len() + 2 > EXEC_STACK_LIMIT {
            return Err(PsError::ExecStackOverflow);
        }
        if let Some(op) = retry {
            self.push_frame(Frame::Proc {
                body: PsArray::from_vec(vec![Object::exec(Value::Operator(op))]),
                pc: 0,
            })?;
        }
        self.push_frame(Frame::PostOp(PostOp::Tint(Box::new(run))))
    }

    /// Queue `op` to run next, once the operator that is running returns
    /// (`ReusableStreamDecode`, #1739: it reads a procedure source to the end
    /// and needs the interpreter to run the procedure between its reads).
    pub(crate) fn queue_operator(&mut self, op: crate::object::Operator) -> Result<(), PsError> {
        // alloc-checked: one element, as `begin_tint`'s retry frame.
        self.push_frame(Frame::Proc {
            body: PsArray::from_vec(vec![Object::exec(Value::Operator(op))]),
            pc: 0,
        })
    }

    /// Start sampling a CIE-based space's procedures (#1698), parked on the
    /// execution stack like a transfer run.
    pub(crate) fn begin_cie(&mut self, run: crate::cie::Run) -> Result<(), PsError> {
        self.push_frame(Frame::PostOp(PostOp::Cie(Box::new(run))))
    }

    /// Start sampling a CIE-based space for an operator (#1731), which runs
    /// again when the run is done: `retry` (the operator, after any operands
    /// it took) is parked under the run. Both frames are checked for room
    /// first, so neither is pushed without the other.
    pub(crate) fn begin_cie_then(
        &mut self,
        run: crate::cie::Run,
        retry: Vec<Object>,
    ) -> Result<(), PsError> {
        if self.estack.len() + 2 > EXEC_STACK_LIMIT {
            return Err(PsError::ExecStackOverflow);
        }
        self.push_frame(Frame::Proc {
            body: PsArray::from_vec(retry),
            pc: 0,
        })?;
        self.begin_cie(run)
    }

    /// A CIE-based space's sampling run is done: keep the space for reuse and
    /// install it (or the Indexed space over it).
    fn finish_cie(&mut self, run: crate::cie::Run) -> Result<(), PsError> {
        let (space, key, then) = run.finish(&mut || self.poll_limits(0))?;
        if let Some(key) = key {
            self.remember_cie(key, space.clone());
        }
        match then {
            Some(then) => crate::ops::color::install_cie(self, space, then),
            None => Ok(()),
        }
    }

    /// Keep a sampled CIE-based space, dropping the least recently used one
    /// past `cie::CACHE_SIZE`.
    pub(crate) fn remember_cie(&mut self, key: crate::cie::Key, space: Rc<crate::cie::Space>) {
        if self.cie_cache.len() >= crate::cie::CACHE_SIZE {
            self.cie_cache.remove(0);
        }
        self.cie_cache.push((key, space));
    }

    /// Start sampling a screen's spot functions (#1268), parked on the
    /// execution stack like a transfer run.
    pub(crate) fn begin_screen(&mut self, run: crate::screen::Run) -> Result<(), PsError> {
        self.push_frame(Frame::PostOp(PostOp::Screen(Box::new(run))))
    }

    fn push_frame(&mut self, frame: Frame) -> Result<(), PsError> {
        if self.estack.len() >= EXEC_STACK_LIMIT {
            return Err(PsError::ExecStackOverflow);
        }
        self.estack.push(frame);
        Ok(())
    }

    /// `exec` and the conditional operators: run an object with full
    /// executable semantics (procedures run rather than being pushed).
    ///
    /// A name it does not find is the offending command itself, as in
    /// Ghostscript (`/x cvx exec` names `x`), not the operator that ran it
    /// (#1047); an operator it runs names itself (see `run_op`).
    pub(crate) fn exec_object(&mut self, obj: Object) -> Result<(), PsError> {
        self.forget_operands();
        let done = self.execute_resolved(obj, NO_NAME);
        if let Err(PsError::Undefined(n)) = &done
            && self.error_command.is_none()
        {
            self.error_command = Some(Object::exec(Value::Name(crate::name::intern(n))));
        }
        done
    }

    /// Run `file` as program source loaded by `run` under `name`, so an
    /// error in it reports its own file and line (issue #1043).
    pub(crate) fn run_file(
        &mut self,
        file: crate::file::FileHandle,
        name: Rc<str>,
    ) -> Result<(), PsError> {
        let lexer = Lexer::run_file(file, name).with_limits(self.decode_budget.clone());
        self.push_frame(Frame::Scanner(lexer))
    }

    /// The `token` operator on a file: one token scanned in place — the
    /// file's shared position advances exactly past it.
    pub(crate) fn scan_token_from_file(
        &self,
        file: crate::file::FileHandle,
    ) -> Result<Option<Object>, PsError> {
        let mut lexer = Lexer::from_file(file).with_limits(self.decode_budget.clone());
        // A scan of a filter fed by a procedure that runs dry gives back what
        // it took (#1697): the whole token, a `{ ... }` body included.
        lexer.begin_scan();
        let scanned = self.scan_one(&mut lexer);
        lexer.end_scan(&scanned)?;
        Ok(scanned?.map(|(obj, _)| obj))
    }

    /// The `token` operator: scan one token from raw bytes, returning the
    /// object and how many bytes the scanner consumed.
    pub(crate) fn scan_token_from(
        &self,
        bytes: Vec<u8>,
    ) -> Result<Option<(Object, usize)>, PsError> {
        let mut lexer = Lexer::new(bytes).with_limits(self.decode_budget.clone());
        self.scan_one(&mut lexer)
    }

    /// The top-level objects of a scanned binary object sequence (#733).
    /// A sequence decodes to at most one object per 8 bytes, so the memory
    /// limit is asked about that much before anything is built.
    fn decode_sequence(&self, bytes: &[u8]) -> Result<Vec<Object>, PsError> {
        self.check_alloc(bytes.len() / 8 * std::mem::size_of::<Object>())?;
        decode_sequence(bytes, &self.dstack, Some(&self.decode_budget))
    }

    fn scan_one(&self, lexer: &mut Lexer) -> Result<Option<(Object, usize)>, PsError> {
        lexer.binary_tokens = self.object_format != 0;
        let obj = match lexer.next_token()? {
            None => return Ok(None),
            Some(Token::RBrace) => {
                return Err(PsError::Syntax("'}' with no matching '{'".to_string()));
            }
            Some(Token::LBrace) => scan_procedure(lexer, 0, &self.dstack, None)?,
            Some(Token::ImmediateName(n)) => resolve_immediate(&n, &self.dstack)?,
            Some(Token::BinarySeq(bytes)) => Object::procedure(self.decode_sequence(&bytes)?),
            Some(tok) => token_to_object(tok),
        };
        Ok(Some((obj, lexer.pos())))
    }

    pub(crate) fn begin_repeat(&mut self, body: PsArray, count: i64) -> Result<(), PsError> {
        self.push_frame(Frame::Repeat {
            body,
            remaining: count,
        })
    }

    pub(crate) fn begin_loop(&mut self, body: PsArray) -> Result<(), PsError> {
        self.push_frame(Frame::Loop { body })
    }

    pub(crate) fn begin_for(&mut self, body: PsArray, control: ForControl) -> Result<(), PsError> {
        self.push_frame(Frame::For { body, control })
    }

    pub(crate) fn begin_pathforall(
        &mut self,
        elems: Vec<PathForallEl>,
        procs: [Object; 4],
    ) -> Result<(), PsError> {
        self.push_frame(Frame::PathForall {
            elems,
            idx: 0,
            procs: Box::new(procs),
        })
    }

    pub(crate) fn begin_forall(&mut self, body: PsArray, src: ForallSrc) -> Result<(), PsError> {
        self.push_frame(Frame::Forall { body, src })
    }

    /// Plant the boundary for a `stopped` context.
    pub(crate) fn begin_stopped(&mut self) -> Result<(), PsError> {
        self.push_frame(Frame::StopMark)
    }

    /// Queue a show (any of the family) as an execution-stack frame.
    pub(crate) fn begin_show(&mut self, mut ctx: ShowCtx) -> Result<(), PsError> {
        // For a Type 1 glyph's decryption (#1188), checked with no steps:
        // the deadline and the heap cap do not move while the show runs.
        ctx.set_limit_probe(self.limit_probe());
        if self.utf8_text_trace.is_some() {
            self.note_utf8_text(&ctx);
        }
        self.push_frame(Frame::Show(Box::new(ctx)))
    }

    /// Queue an image (image/imagemask/colorimage) frame. `op` is the
    /// operator that began it, for an error the frame raises later: the last
    /// name run is not it when the operator was bound (#1047), and a name
    /// looked up again may by then be something else (#1242).
    pub(crate) fn begin_image(
        &mut self,
        mut ctx: ImageCtx,
        op: crate::object::Operator,
    ) -> Result<(), PsError> {
        ctx.op = Some(op);
        ctx.executing = self.executing_files();
        // For the SVG and PDF recorders (#1188), checked with no steps.
        ctx.probe = self.limit_probe();
        // The SVG and PDF recorders decode the whole image into a buffer of
        // their own, width x height pixels whatever data the source gives
        // (`30000 30000 8 [...] {()} image` is 3.6 GB and 9e8 pixels in one
        // step, #1176), so that buffer is refused against a memory cap
        // before the image starts, as `array` and `string` are.
        let bytes = ctx.recorder_bytes(self.gfx.svg_wanted(), self.gfx.pdf_wanted());
        if bytes > 0 {
            self.check_alloc(bytes)?;
        }
        self.push_frame(Frame::Image(Box::new(ctx)))
    }

    /// Every file being executed, innermost first (the machine's
    /// scanners): what a drain must not read on through (#1603).
    pub(crate) fn executing_files(&self) -> Vec<crate::file::FileHandle> {
        self.estack
            .iter()
            .rev()
            .filter_map(|f| match f {
                Frame::Scanner(lx) => lx.file().cloned(),
                _ => None,
            })
            .collect()
    }

    /// `currentfile`: the topmost *file* being executed. Executable
    /// strings scan through the same machinery but aren't files, per
    /// the PLRM, so they're skipped.
    pub(crate) fn current_file(&self) -> Option<crate::file::FileHandle> {
        self.estack.iter().rev().find_map(|f| match f {
            Frame::Scanner(lx) => lx.file().cloned(),
            _ => None,
        })
    }

    /// Name the main program's file, as the command line gave it, so that
    /// `currentfilename` can return it while that program's own text is
    /// being read (issue #1056). Error reports do not use it: a main-program
    /// line stays a bare number. Persists across runs on this interpreter.
    pub fn set_main_file_name(&mut self, name: Option<&str>) {
        self.main_file_name = name.map(Rc::from);
    }

    /// `currentfilename`: the name of the file whose text is being read,
    /// the one an error report's `Line:` would name. The innermost `run`
    /// file's name as the program gave it, or the main program's name if
    /// the CLI set one. Executable strings, eexec streams and file objects
    /// executed directly are skipped, as for `currentfile`: the answer is
    /// the file around them. `None` outside any named file.
    pub(crate) fn current_file_name(&self) -> Option<Rc<str>> {
        self.estack.iter().rev().find_map(|f| match f {
            Frame::Scanner(lx) => match lx.run_name() {
                Some(name) => Some(Some(name.clone())),
                None if lx.is_main() => Some(self.main_file_name.clone()),
                None => None,
            },
            _ => None,
        })?
    }

    /// `eexec`: run a decrypting view of `file` as program source, with
    /// systemdict pushed for its duration (Type 1 fonts assume it).
    pub(crate) fn begin_eexec(&mut self, file: crate::file::FileHandle) -> Result<(), PsError> {
        // Refused before the filter and lexer are built (#1789).
        self.push_dict_checked(self.dstack[0].clone())?;
        let eexec_file = crate::file::PsFile::filtered_limited(
            file,
            crate::file::Decoder::eexec(),
            self.decode_budget(),
        );
        let mut lexer = Lexer::from_file(eexec_file);
        lexer.pop_systemdict = true;
        self.push_frame(Frame::Scanner(lexer))
    }

    /// setcachedevice/setcharwidth: hand the width to the innermost show
    /// whose glyph procedure is actually running. False if there is none
    /// — the operators are meaningless outside BuildChar.
    pub(crate) fn set_type3_glyph_width(&mut self, w: (f64, f64)) -> bool {
        for frame in self.estack.iter_mut().rev() {
            if let Frame::Show(ctx) = frame
                && ctx.has_pending()
            {
                ctx.set_glyph_width(w);
                return true;
            }
        }
        false
    }

    /// Unwind to (and including) the nearest StopMark. Returns whether a
    /// context existed; with none, the whole program is aborted, which is
    /// what the PLRM's outermost job-server `stopped` would do.
    pub(crate) fn do_stop(&mut self) -> bool {
        // Frames leave here unrecorded (`TailCall`).
        self.tail = None;
        // A CIE-based space sampled for an operator that did not go on
        // (#1731): not taken for a later operator's.
        self.pending_cie = None;
        let mut left_run_file = false;
        while let Some(frame) = self.estack.pop() {
            if matches!(frame, Frame::StopMark) {
                // A `stopped` that abandoned a `run` file resumes in the
                // source under it, which scans no token to say so (#1043).
                if left_run_file {
                    self.restore_scan_location();
                }
                return true;
            }
            if let Frame::Scanner(lexer) = &frame
                && lexer.run_name().is_some()
            {
                left_run_file = true;
            }
            self.cleanup_unwound_frame(frame, false);
        }
        false
    }

    /// `exit`: unwind to (and including) the innermost loop frame.
    /// Stops at a source boundary, a `stopped` boundary, or a show in
    /// progress (a BuildChar/kshow proc can't `exit` the show) — per the
    /// PLRM's `invalidexit`.
    pub(crate) fn exit_loop(&mut self) -> Result<(), PsError> {
        // Frames leave here unrecorded (`TailCall`).
        self.tail = None;
        loop {
            match self.estack.last() {
                // An executable string or file `exit` is inside of is not
                // a boundary: the loop around it ends (#1321).
                Some(Frame::Scanner(lexer)) if lexer.exit_through => {
                    if let Some(frame) = self.estack.pop() {
                        self.cleanup_unwound_frame(frame, false);
                    }
                }
                None
                | Some(
                    Frame::Scanner(_)
                    | Frame::StopMark
                    | Frame::Show(_)
                    | Frame::Image(_)
                    | Frame::PostOp(_)
                    | Frame::Pattern(_)
                    | Frame::Form(_),
                ) => {
                    return Err(PsError::InvalidExit);
                }
                Some(
                    Frame::Repeat { .. }
                    | Frame::Loop { .. }
                    | Frame::For { .. }
                    | Frame::Forall { .. }
                    | Frame::PathForall { .. },
                ) => {
                    self.estack.pop();
                    return Ok(());
                }
                Some(Frame::Proc { .. }) => {
                    self.estack.pop();
                }
                // A profiled call `exit` leaves: close it.
                Some(Frame::ProfReturn) => {
                    self.estack.pop();
                    self.prof_exit();
                }
            }
        }
    }

    /// The table [`resource_category`](Self::resource_category) would
    /// return, or `None` when nothing has made it (a read creates nothing).
    pub(crate) fn existing_resource_category(
        &self,
        category: &Rc<str>,
        global: bool,
    ) -> Option<Rc<RefCell<Dict>>> {
        let table = if global {
            &self.global_resources
        } else {
            &self.resources
        };
        table.get(category).cloned()
    }

    /// The instance dict for a non-Font resource category, created on
    /// first touch: the local-VM one (`restore` rolls it back), or with
    /// `global` the one global VM keeps across a `restore` (#1602).
    pub(crate) fn resource_category(
        &mut self,
        category: &Rc<str>,
        global: bool,
    ) -> Rc<RefCell<Dict>> {
        let table = if global {
            &mut self.global_resources
        } else {
            &mut self.resources
        };
        table
            .entry(category.clone())
            .or_insert_with(|| Rc::new(RefCell::new(Dict::new_held())))
            .clone()
    }

    // --- dictionary-stack access for the dict operators -----------------

    pub(crate) fn current_dict(&self) -> Rc<RefCell<Dict>> {
        // The dict stack never drops below systemdict/userdict.
        self.dstack
            .last()
            .cloned()
            .unwrap_or_else(|| unreachable!("dict stack is never empty"))
    }

    #[doc(hidden)]
    pub fn dict_stack_len(&self) -> usize {
        self.dstack.len()
    }

    pub(crate) fn clear_dict_stack_inner(&mut self) {
        self.dstack.truncate(PERMANENT_DICTS);
    }

    /// `where`: the topmost dictionary defining `key`, if any.
    pub(crate) fn find_defining_dict(
        &self,
        key: &Object,
    ) -> Result<Option<Rc<RefCell<Dict>>>, PsError> {
        for d in self.dstack.iter().rev() {
            if d.borrow().known(key)? {
                return Ok(Some(d.clone()));
            }
        }
        Ok(None)
    }

    pub(crate) fn push_dict(&mut self, dict: Rc<RefCell<Dict>>) {
        self.dstack.push(dict);
    }

    /// `begin`: [`push_dict`](Self::push_dict) unless the dictionary stack
    /// already holds `MaxDictStack` dictionaries, where the PLRM and
    /// Ghostscript raise `dictstackoverflow` (#1789). Nothing is allocated
    /// beyond the one stack slot and the work is constant, so there is no
    /// charge to make; the check is the bound.
    pub(crate) fn push_dict_checked(&mut self, dict: Rc<RefCell<Dict>>) -> Result<(), PsError> {
        if self.dstack.len() >= MAX_DICT_STACK {
            return Err(PsError::DictStackOverflow);
        }
        self.dstack.push(dict);
        Ok(())
    }

    /// `end`: systemdict and userdict are permanent, per the PLRM.
    pub(crate) fn pop_dict(&mut self) -> Result<(), PsError> {
        if self.dstack.len() <= PERMANENT_DICTS {
            return Err(PsError::DictStackUnderflow);
        }
        self.dstack.pop();
        Ok(())
    }

    /// Look a name up through the dictionary stack, top down.
    #[doc(hidden)]
    pub fn load(&self, name: &str) -> Option<Object> {
        self.dstack.iter().rev().find_map(|d| d.borrow().get(name))
    }

    /// The interned fast path for the same walk — what name execution
    /// uses (one integer hash per dictionary probed, no Rc traffic).
    #[inline]
    pub(crate) fn load_id(&self, id: u32) -> Option<Object> {
        self.dstack.iter().rev().find_map(|d| d.borrow().get_id(id))
    }

    /// Define a name in the topmost dictionary (what `def` will do once
    /// control flow lands; already used by tests and available to embedders).
    #[doc(hidden)]
    pub fn define(&mut self, name: &str, obj: Object) {
        if let Some(top) = self.dstack.last().cloned() {
            self.journal_dict(&top);
            top.borrow_mut().put(name.into(), obj);
        }
    }

    /// [`define`](Self::define) for a name that is already interned —
    /// what `def` uses. Going through `&str` would allocate an
    /// `Rc<str>` and re-intern it (a SipHash probe and a free) on every
    /// `def`, which profiled at ~15% of a bound drykit run (#323).
    pub(crate) fn define_name(&mut self, name: &crate::name::PsName, obj: Object) {
        if self.shadow_trace.is_some() {
            let scope = self.dstack.last().and_then(|top| self.shadow_scope_of(top));
            if let Some(scope) = scope {
                self.note_shadow(name, &obj, scope);
            }
            self.note_library_name(name, &obj, scope == Some(crate::lint::ShadowScope::User));
        }
        // With no save open there is nothing to journal, so the top dict
        // is borrowed where it is, without an `Rc` clone (#863).
        if self.save_stack.is_empty() {
            if let Some(top) = self.dstack.last() {
                top.borrow_mut().put_name(name, obj);
            }
            return;
        }
        if let Some(top) = self.dstack.last().cloned() {
            self.journal_dict(&top);
            top.borrow_mut().put_name(name, obj);
        }
    }

    /// `body` was written into (`copy`, `astore`, `putinterval`): the lines
    /// kept for it (#1405) no longer say where its elements were written.
    pub(crate) fn forget_positions(&self, body: &PsArray) {
        self.source_lines.borrow_mut().forget(body);
    }

    /// Have `def` and `store` note every binding of an operator's name to a
    /// plain value, with the line the scanner was on, for the
    /// `[shadowed-operator]` lint (issue #1109): it reports that line, and
    /// the shadows in a dictionary that has since ended. Off by default
    /// (a `def` then costs one extra branch); `--lint` turns it on.
    #[doc(hidden)]
    pub fn trace_operator_shadows(&mut self) {
        self.shadow_trace.get_or_insert_with(Default::default);
    }

    /// Have every show note a string of UTF-8 text it gives a byte-mode
    /// font, for the `[utf8-in-byte-font]` lint (issue #1412). Off by
    /// default (a show then costs one extra branch); `--lint` turns it on.
    /// A host uses [`set_utf8_text_check`](Self::set_utf8_text_check).
    #[doc(hidden)]
    pub fn trace_utf8_text(&mut self) {
        self.utf8_text_trace.get_or_insert_with(Default::default);
    }

    /// Switch the byte-mode-font text check on or off (see
    /// [`set_utf8_text_check`](Self::set_utf8_text_check)); off drops what
    /// was noted.
    pub(crate) fn set_utf8_text_trace(&mut self, on: bool) {
        if on {
            self.trace_utf8_text();
        } else {
            self.utf8_text_trace = None;
        }
    }

    pub(crate) fn utf8_text_trace(&self) -> Option<&crate::lint::Utf8TextTrace> {
        self.utf8_text_trace.as_deref()
    }

    /// Note the string `ctx` is about to show when the current font reads
    /// bytes and the string is well-formed UTF-8 (see
    /// [`crate::font::utf8_in_byte_font`]), with the line the scanner had
    /// reached, which is the line that ran the show when a procedure did.
    #[inline(never)]
    fn note_utf8_text(&mut self, ctx: &ShowCtx) {
        // A kshow proc may switch fonts between characters, so the font at
        // the start does not say how the string is read.
        if ctx.has_kshow_proc() {
            return;
        }
        let Some(fs) = self.gfx.state().font.as_ref() else {
            return;
        };
        let Some(shown) = crate::font::utf8_in_byte_font(fs, ctx.text()) else {
            return;
        };
        let (line, last_file, main_file) = (self.last_line, &self.last_file, &self.main_file_name);
        if let Some(trace) = self.utf8_text_trace.as_mut() {
            trace.note(&shown.font, shown.text, shown.no_glyph, || {
                crate::lint::Utf8Site {
                    line,
                    run_file: line.and(last_file.as_deref()).map(report_name),
                    // A line with no `run` file is the main program's.
                    main_file: line
                        .filter(|_| last_file.is_none())
                        .and(main_file.as_deref())
                        .map(report_name),
                }
            });
        }
    }

    /// Have every scanned source token note the operand-stack depth, for
    /// the line `[stack-leak]` reports (issue #1081). Off by default;
    /// `--lint` turns it on.
    #[doc(hidden)]
    pub fn trace_stack_leaks(&mut self) {
        self.stack_trace
            .get_or_insert_with(|| Box::new(crate::lint::StackTrace::new()));
        self.instrumented = true;
    }

    pub(crate) fn stack_trace(&self) -> Option<&crate::lint::StackTrace> {
        self.stack_trace.as_deref()
    }

    /// The line (and `run` file) of the last source token scanned: what ran
    /// most recently, so the end-of-program stack is attributed to it.
    pub(crate) fn last_scan_at(&self) -> crate::lint::ScanAt<'_> {
        crate::lint::ScanAt {
            line: self.last_line,
            run: self.last_file.as_ref(),
            main: self.main_file_name.as_ref(),
        }
    }

    /// The table of where procedure bodies were written (#1405), which the
    /// `[stack-leak]` finding reads to name an element's own line.
    pub(crate) fn body_lines(&self) -> std::cell::Ref<'_, crate::srcpos::BodyLines> {
        self.source_lines.borrow()
    }

    /// Record what the previous token left, at the next token's boundary:
    /// `last_line` is still the previous token's, and the scanner has not
    /// been advanced past this token yet. The stack here is the result of
    /// everything before it, loops and calls included, since their frames sit
    /// above the scanner and are gone by now.
    #[inline(never)]
    fn note_stack_depth(&mut self) {
        let Interp {
            stack_trace,
            ostack,
            source_lines,
            last_line,
            last_file,
            main_file_name,
            ..
        } = self;
        if let Some(trace) = stack_trace.as_mut() {
            let at = crate::lint::ScanAt {
                line: *last_line,
                run: last_file.as_ref(),
                main: main_file_name.as_ref(),
            };
            // The scanner holds the table only while it registers a body,
            // which is not now; a busy table names no element's line.
            match source_lines.try_borrow() {
                Ok(lines) => trace.note(ostack, at, &lines),
                Err(_) => trace.note(ostack, at, &crate::srcpos::BodyLines::default()),
            }
        }
    }

    /// After a step of a run that traces stack leaks (#1366): note how low
    /// the operand stack has been since the last token boundary, and which
    /// procedure element pushed the item just above that point, so
    /// [`note_stack_depth`](Self::note_stack_depth) can credit what a token
    /// left to the element that left it, not only to the token. With `next`,
    /// the top frame's element is the one about to run: a procedure's at its
    /// `pc`, or, for a loop frame, the first element of its body (a guess the
    /// next sample checks, since the step that starts an iteration runs that
    /// element in the same step).
    ///
    /// Constant work per step, nothing looked up or allocated.
    #[inline(always)]
    fn note_stack_step(&mut self, next: bool) {
        use crate::lint::{Site, TopFrame};
        let Interp {
            stack_trace,
            ostack,
            estack,
            src_gen,
            ..
        } = self;
        let Some(trace) = stack_trace.as_deref_mut() else {
            return;
        };
        trace.step(ostack, |t| {
            let generation = src_gen.get();
            let site = |body: &PsArray, i: usize| {
                let (key, slot) = body.storage_site(i);
                Site {
                    key,
                    slot,
                    generation,
                }
            };
            let top = match estack.last() {
                Some(Frame::Proc { body, pc }) => TopFrame::Proc {
                    key: body.storage_site(0).0,
                    pc: *pc,
                    before: pc.checked_sub(1).map_or(Site::default(), |p| site(body, p)),
                },
                Some(
                    Frame::Repeat { body, .. }
                    | Frame::Loop { body }
                    | Frame::For { body, .. }
                    | Frame::Forall { body, .. },
                ) => TopFrame::Loop {
                    key: body.storage_site(0).0,
                },
                _ => TopFrame::None,
            };
            t.ran(top, estack.len())
        });
        // Nothing reads the element if an item is already found at the low
        // point (the next sample only moves the low point, which needs none).
        if trace.wants_pending() {
            let generation = src_gen.get();
            let site = |body: &PsArray, i: usize| {
                let (key, slot) = body.storage_site(i);
                Site {
                    key,
                    slot,
                    generation,
                }
            };
            let (site, tentative) = match estack.last() {
                Some(Frame::Proc { body, pc }) if next => (site(body, *pc), false),
                Some(
                    Frame::Repeat { body, .. }
                    | Frame::Loop { body }
                    | Frame::For { body, .. }
                    | Frame::Forall { body, .. },
                ) if next && !body.is_empty() => (site(body, 0), true),
                _ => (Site::default(), false),
            };
            trace.set_pending(site, tentative, estack.len());
        }
    }

    pub(crate) fn shadow_trace(&self) -> Option<&crate::lint::ShadowTrace> {
        self.shadow_trace.as_deref()
    }

    /// The operators a program tried to replace in systemdict and was
    /// refused (issue #1337): name and the type of the value, name order.
    pub(crate) fn refused_system_stores(&self) -> Vec<(String, &'static str)> {
        let mut found: Vec<_> = self
            .refused_system_stores
            .values()
            .map(|(n, k)| (n.to_string(), *k))
            .collect();
        found.sort();
        found
    }

    /// The permanent `userdict`: where the Level 2 user-object operators
    /// keep `/UserObjects`, whatever dictionary is open on top of it.
    pub(crate) fn userdict(&self) -> Rc<RefCell<Dict>> {
        self.dstack[2].clone()
    }

    /// Is `dict` the permanent systemdict? A program's writes to it are
    /// refused: Ghostscript's is read-only once initialisation ends
    /// (`systemdict /x 1 put` is `invalidaccess` there; issue #1337).
    #[inline]
    pub(crate) fn is_systemdict(&self, dict: &Rc<RefCell<Dict>>) -> bool {
        self.dstack.first().is_some_and(|s| Rc::ptr_eq(s, dict))
    }

    /// Is systemdict the dictionary a `def` would write to right now (a
    /// program did `systemdict begin`)? One length compare on the usual
    /// path, where only the permanent dictionaries are open.
    #[inline]
    pub(crate) fn def_targets_systemdict(&self) -> bool {
        self.dstack.len() > PERMANENT_DICTS
            && self
                .dstack
                .last()
                .zip(self.dstack.first())
                .is_some_and(|(top, sys)| Rc::ptr_eq(top, sys))
    }

    /// The error for a refused write into systemdict. `binding` is the
    /// key and value being written, when there is one: if it would have
    /// replaced an operator with a plain value, it is kept for the lint.
    #[inline(never)]
    pub(crate) fn refuse_system_write(&mut self, binding: Option<(&Object, &Object)>) -> PsError {
        if let Some((key, value)) = binding
            && let Value::Name(name) = &key.value
            && let Some(builtin) = self.dstack.first().and_then(|d| d.borrow().get(name))
            && let Some(kind) = crate::lint::shadow_kind(&builtin, value)
        {
            self.refused_system_stores
                .insert(name.id(), (name.clone(), kind));
            if self.shadow_trace.is_some() {
                self.note_shadow(name, value, crate::lint::ShadowScope::System);
            }
        }
        PsError::InvalidAccess
    }

    /// The traced scope of `dict`: `userdict` or `systemdict` (see
    /// [`crate::lint::ShadowTrace`]), however it got to be on top of the
    /// dictionary stack (`userdict begin` puts it there twice).
    fn shadow_scope_of(&self, dict: &Rc<RefCell<Dict>>) -> Option<crate::lint::ShadowScope> {
        use crate::lint::ShadowScope;
        if self.dstack.first().is_some_and(|d| Rc::ptr_eq(d, dict)) {
            Some(ShadowScope::System)
        } else if self.dstack.get(2).is_some_and(|d| Rc::ptr_eq(d, dict)) {
            Some(ShadowScope::User)
        } else {
            None
        }
    }

    /// `store`'s half of the shadow trace: `key` is about to be bound to
    /// `value` in `dict`.
    pub(crate) fn note_store_shadow(
        &mut self,
        key: &Object,
        value: &Object,
        dict: &Rc<RefCell<Dict>>,
    ) {
        if self.shadow_trace.is_some()
            && let Value::Name(name) = &key.value
        {
            let scope = self.shadow_scope_of(dict);
            if let Some(scope) = scope {
                self.note_shadow(name, value, scope);
            }
            self.note_library_name(name, value, scope == Some(crate::lint::ShadowScope::User));
        }
    }

    /// `def` and `store`'s half of the library-name trace (#1456): `name` is
    /// being bound to `value`; `in_user` is whether in `userdict`.
    ///
    /// - A library's definition: the innermost source is a `run` file
    ///   (`last_file`) and the name goes into `userdict`; its kind is kept.
    ///   The program's own `def` run while a library loads (a callback) is not
    ///   one.
    /// - While the program runs, a name a library defines: a `def` found to be
    ///   written in the program's own text sets the line; one found to be in a
    ///   library's procedure sets the kind the library has now; any other (a
    ///   callback in tail position, a call through a name) leaves the line
    ///   unknown. Whether the program's binding is in force is not decided
    ///   here but when the finding is made.
    ///
    /// Cold and out of line: only a traced (`--lint`) run gets here, and a name
    /// no library defines costs one probe of the table.
    #[inline(never)]
    fn note_library_name(&mut self, name: &crate::name::PsName, value: &Object, in_user: bool) {
        let id = name.id();
        let Some(mut trace) = self.shadow_trace.take() else {
            return;
        };
        if let Some(file) = &self.last_file {
            match self.def_origin(id) {
                DefOrigin::Program(line) => {
                    if trace.names.contains(id) {
                        trace.names.set_line(id, line);
                    }
                }
                _ => {
                    if in_user {
                        trace
                            .names
                            .library_def(id, file, crate::lint::Kind::of(value));
                    }
                }
            }
        } else if trace.names.contains(id) {
            match self.def_origin(id) {
                DefOrigin::Program(line) => trace.names.set_line(id, line),
                DefOrigin::Library => {
                    trace
                        .names
                        .set_library_kind(id, crate::lint::Kind::of(value));
                }
                DefOrigin::Unknown => trace.names.set_line(id, 0),
            }
        }
        self.shadow_trace = Some(trace);
    }

    /// Whose `def` or `store` of `name_id` is running now, from the frame on top
    /// of the execution stack, at constant cost: the program's text read
    /// directly (the token is the `def`), or the procedure frame on top whose
    /// previous element is a `def` spelling `/name`, found in the table of lines
    /// to be written in the program's text or in a `run` file. A `def` in tail
    /// position, whose frame is gone, a callback and the like are `Unknown`.
    fn def_origin(&self, name_id: u32) -> DefOrigin {
        let Some(frame) = self
            .estack
            .iter()
            .rev()
            .find(|f| !matches!(f, Frame::StopMark | Frame::ProfReturn))
        else {
            return DefOrigin::Unknown;
        };
        match frame {
            Frame::Scanner(lexer) if lexer.token_is_binding() => {
                if lexer.is_main() {
                    lexer
                        .line()
                        .and_then(|l| u32::try_from(l).ok())
                        .map_or(DefOrigin::Unknown, DefOrigin::Program)
                } else {
                    DefOrigin::Library
                }
            }
            Frame::Proc { body, pc } if *pc > 0 => {
                let at = *pc - 1;
                if body
                    .get(at)
                    .is_some_and(|el| crate::lint::is_binding_op(&el))
                    && crate::lint::writes_name(body, at, name_id)
                {
                    match self.source_lines.borrow().line_of(body, at) {
                        Some((line, None)) => DefOrigin::Program(line),
                        Some((_, Some(_))) => DefOrigin::Library,
                        None => DefOrigin::Unknown,
                    }
                } else {
                    DefOrigin::Unknown
                }
            }
            _ => DefOrigin::Unknown,
        }
    }

    /// Record `name` bound to `value` in a dictionary of `scope`, if that
    /// shadows an operator.
    #[inline(never)]
    fn note_shadow(
        &mut self,
        name: &crate::name::PsName,
        value: &Object,
        scope: crate::lint::ShadowScope,
    ) {
        // One probe of systemdict, and a clone only for an operator's name.
        let Some(builtin) = self.dstack.first().and_then(|d| {
            d.borrow()
                .get_id_ref(name.id())
                .filter(|o| matches!(o.value, Value::Operator(_)))
                .cloned()
        }) else {
            return;
        };
        // The trace is lent out of `self` for the call so the location, looked
        // for only when this adds an entry (a loop redefining the name a million
        // times pays for it once), can read the interpreter.
        let Some(mut trace) = self.shadow_trace.take() else {
            return;
        };
        trace.note(name, &builtin, value, scope, || {
            self.shadow_location(name.id(), &self.source_lines.borrow())
        });
        self.shadow_trace = Some(trace);
    }

    /// `when the program reached line N` for the binding being made now: the
    /// line of the `def` (or `store`) itself when it can be found
    /// ([`running_def_site`](Self::running_def_site)), otherwise the line the
    /// scanner had reached, which is the line that ran it when a procedure
    /// did (#1109, #1338). The words stay true either way.
    fn shadow_location(&self, name_id: u32, bodies: &crate::srcpos::BodyLines) -> Option<String> {
        let (line, file) = match self.running_def_site(name_id, bodies) {
            Some((line, file)) => (usize::try_from(line).ok()?, file),
            None => (self.last_line?, self.last_file.clone()),
        };
        let file = file
            .as_deref()
            .map(|f| format!(" ({})", report_name(f)))
            .unwrap_or_default();
        Some(format!("when the program reached line {line}{file}"))
    }

    /// The source line of the `def` or `store` that is binding `name_id`, from
    /// the table the scanner kept (#1338). The interpreter tags no object
    /// with a position, so the running element is found from what the
    /// execution stack still holds, which costs nothing while the program
    /// runs. A procedure frame whose last element runs is gone before it
    /// does, so the frame's *callers* say which body it was:
    ///
    /// - top of the stack is a procedure frame: its element before `pc` is the
    ///   `def`, or the call that is running the body that ends in one;
    /// - a `for`, `repeat`, `loop` or `forall` frame: its body;
    /// - a scanner (the main program or a `run` file): the name of the token
    ///   it is running.
    ///
    /// See [`def_leaves`](Self::def_leaves) for how a call leads to a `def`.
    /// The answer is given only when exactly one `def` is found, and only one
    /// that spells `/name` earlier in its body: a computed name, an `exec` of a
    /// procedure off the stack and the like get `None`, and the caller keeps the
    /// line that ran it.
    #[inline(never)]
    fn running_def_site(
        &self,
        name_id: u32,
        bodies: &crate::srcpos::BodyLines,
    ) -> Option<(u32, Option<Rc<str>>)> {
        let frame = self
            .estack
            .iter()
            .rev()
            .find(|f| !matches!(f, Frame::StopMark | Frame::ProfReturn))?;
        let mut leaves: Vec<(PsArray, usize)> = Vec::new();
        match frame {
            Frame::Proc { body, pc } if *pc > 0 => {
                self.def_leaves(body, *pc - 1, name_id, 0, &mut leaves);
            }
            Frame::Repeat { body, .. }
            | Frame::Loop { body }
            | Frame::For { body, .. }
            | Frame::Forall { body, .. } => self.body_leaves(body, name_id, 0, &mut leaves),
            Frame::Scanner(lexer) => {
                let token = lexer.token_name()?;
                let id = crate::name::intern(&token).id();
                match self.load_id(id) {
                    Some(Object {
                        value: Value::Array(body),
                        executable: true,
                        ..
                    }) => self.body_leaves(&body, name_id, 0, &mut leaves),
                    // `{ ... /name 1 def } if` in the program itself: the
                    // branch is gone, but it is the body written right before
                    // this token. Only a body found there is tied to this
                    // run; `/f load exec` and the like are not (#1338).
                    Some(Object {
                        value: Value::Operator(op),
                        ..
                    }) if matches!(
                        op.name,
                        "if" | "ifelse" | "exec" | "stopped" | "loop" | "repeat" | "for" | "forall"
                    ) =>
                    {
                        let count = if op.name == "ifelse" { 2 } else { 1 };
                        return bodies.before_token(
                            lexer.run_name(),
                            lexer.token_start(),
                            count,
                            name_id,
                            &|from, to| lexer.blank_between(from, to),
                            &|id| self.runs_nothing(id),
                        );
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        let (first, rest) = leaves.split_first()?;
        let (key, at) = first.0.storage_site(first.1);
        if rest.iter().any(|(b, i)| b.storage_site(*i) != (key, at)) {
            return None;
        }
        bodies.line_of(&first.0, first.1)
    }

    /// The `def`s (or `store`s) element `idx` of `body` can be running, added to `out`:
    /// the element itself when it is one; the last element of the procedure it
    /// calls when it is a name bound to a procedure; the procedures just before it
    /// when it is an operator that runs one (`if`, `ifelse`, `exec`, `stopped`,
    /// `for`, ...). Only `def`s in a body that spells `/name_id` count, which is
    /// what keeps the guess about an operator's procedures from being a guess about
    /// a stranger's.
    fn def_leaves(
        &self,
        body: &PsArray,
        idx: usize,
        name_id: u32,
        depth: usize,
        out: &mut Vec<(PsArray, usize)>,
    ) {
        let Some(el) = body.get(idx) else { return };
        if !el.executable || depth > 6 {
            return;
        }
        if crate::lint::is_binding_op(&el) {
            if crate::lint::writes_name(body, idx, name_id) {
                out.push((body.clone(), idx));
            }
            return;
        }
        // What the element runs. An executable procedure literal is only
        // pushed, so it runs nothing (#1338).
        let called = match &el.value {
            Value::Name(n) => self.load_id(n.id()),
            Value::Operator(_) => Some(el.clone()),
            _ => None,
        };
        match called {
            Some(Object {
                value: Value::Array(next),
                executable: true,
                ..
            }) => self.body_leaves(&next, name_id, depth + 1, out),
            // An operator that runs the procedure literal(s) written right
            // before it, which are its operands. Any other body there (one a
            // name or an `exch` hands over) is not tied to this call.
            Some(Object {
                value: Value::Operator(op),
                ..
            }) => {
                let operands = match op.name {
                    "if" | "exec" | "stopped" | "loop" | "repeat" | "for" | "forall" => 1,
                    "ifelse" => 2,
                    _ => return,
                };
                let literals: Vec<PsArray> = (1..=operands)
                    .filter_map(|back| idx.checked_sub(back).and_then(|i| body.get(i)))
                    .filter_map(|lit| match (&lit.value, lit.executable) {
                        (Value::Array(branch), true) => Some(branch.clone()),
                        _ => None,
                    })
                    .collect();
                if literals.len() == operands {
                    for branch in &literals {
                        self.body_leaves(branch, name_id, depth + 1, out);
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether the executable name `id` is an operator that runs no
    /// procedure, file or font code of the program's own: the last element of a
    /// branch that therefore cannot have made a `def` (#1338).
    fn runs_nothing(&self, id: u32) -> bool {
        matches!(
            self.load_id(id),
            Some(Object {
                value: Value::Operator(op),
                ..
            }) if !matches!(
                op.name,
                "if" | "ifelse" | "exec" | "stopped" | "loop" | "repeat" | "for" | "forall"
                    | "pathforall" | "cshow" | "kshow" | "filenameforall" | "resourceforall"
                    | "runandhold" | "image" | "imagemask" | "colorimage" | "run" | "eexec"
                    | "execform" | "show" | "ashow" | "widthshow" | "awidthshow" | "xshow"
                    | "yshow" | "xyshow" | "glyphshow" | "stringwidth" | "charpath"
                    | "showpage" | "copypage" | "setpattern" | "def" | "store"
            )
        )
    }

    /// [`def_leaves`](Self::def_leaves) for the last element of `body`, the one
    /// that runs after the body's frame has gone.
    fn body_leaves(
        &self,
        body: &PsArray,
        name_id: u32,
        depth: usize,
        out: &mut Vec<(PsArray, usize)>,
    ) {
        if let Some(last) = body.len().checked_sub(1) {
            self.def_leaves(body, last, name_id, depth, out);
        }
    }

    /// `def` for any non-name key (integer, real, boolean, string, ...):
    /// the general half of [`define_name`](Self::define_name), kept out of
    /// line so the name-key hot path stays small. `Dict::put_obj` applies
    /// the PLRM key rules (whole reals become integers, strings become
    /// names, null is a typecheck).
    #[inline(never)]
    pub(crate) fn define_key(&mut self, key: &Object, obj: Object) -> Result<(), PsError> {
        if self.def_targets_systemdict() {
            return Err(self.refuse_system_write(Some((key, &obj))));
        }
        if let Some(top) = self.dstack.last().cloned() {
            self.journal_dict(&top);
            top.borrow_mut().put_obj(key, obj)?;
        }
        Ok(())
    }

    /// `load` for a non-name key: the same top-down walk as
    /// [`load_id`](Self::load_id), through the general key lookup.
    #[inline(never)]
    pub(crate) fn load_key(&self, key: &Object) -> Result<Option<Object>, PsError> {
        for d in self.dstack.iter().rev() {
            if let Some(obj) = d.borrow().get_obj(key)? {
                return Ok(Some(obj));
            }
        }
        Ok(None)
    }

    // --- save/restore (design: docs/dev/VM.md) -----------------------------------

    /// Copy-on-write barrier: call *before* mutating an array's contents.
    /// First touch at the current save level snapshots the whole backing
    /// store; later touches are one hash lookup. No-op with no live save.
    pub(crate) fn journal_array(&mut self, a: &PsArray) {
        let Some(rec) = self.save_stack.last_mut() else {
            return;
        };
        let data = a.data_rc();
        if data.born() >= rec.epoch {
            return;
        }
        if rec.seen.insert(Rc::as_ptr(data) as usize) {
            self.journal.push(JEntry::Array {
                data: data.clone(),
                old: data.borrow().clone(),
            });
        }
    }

    /// The dict counterpart of [`journal_array`].
    pub(crate) fn journal_dict(&mut self, d: &Rc<RefCell<Dict>>) {
        // Global VM outlives a `restore` (measured with gs 10.07.1, whichever
        // mode the `save` was made in), so `globaldict` is never rolled back.
        if Rc::ptr_eq(d, &self.globaldict) {
            return;
        }
        let Some(rec) = self.save_stack.last_mut() else {
            return;
        };
        if dict_born(d) >= rec.epoch {
            return;
        }
        if rec.seen.insert(Rc::as_ptr(d) as usize) {
            self.journal.push(JEntry::Dict {
                dict: d.clone(),
                old: d.borrow().clone(),
            });
        }
    }

    /// Slots the next [`journal_array`](Self::journal_array) of `a` would
    /// copy: the whole backing store, whatever view `a` is, or 0 with no
    /// live save or when the store is already journalled at this level. For
    /// an operator to refuse the copy against the limits before it makes it.
    pub(crate) fn array_snapshot_slots(&self, a: &PsArray) -> usize {
        let Some(rec) = self.save_stack.last() else {
            return 0;
        };
        if a.data_rc().born() >= rec.epoch || rec.seen.contains(&(Rc::as_ptr(a.data_rc()) as usize))
        {
            return 0;
        }
        a.storage_len()
    }

    /// The dict counterpart of [`array_snapshot_slots`](Self::array_snapshot_slots):
    /// the table slots the next [`journal_dict`](Self::journal_dict) would
    /// copy (entries plus the empty slots the table keeps).
    pub(crate) fn dict_snapshot_slots(&self, d: &Rc<RefCell<Dict>>) -> usize {
        if Rc::ptr_eq(d, &self.globaldict) {
            return 0;
        }
        let Some(rec) = self.save_stack.last() else {
            return 0;
        };
        if dict_born(d) >= rec.epoch || rec.seen.contains(&(Rc::as_ptr(d) as usize)) {
            return 0;
        }
        let d = d.borrow();
        d.len().saturating_add(d.slot_overhead())
    }

    /// The `gstate` counterpart of [`journal_array`]: `currentgstate`
    /// and `copy` overwrite a gstate object's contents, which `restore`
    /// rolls back, as gs does.
    pub(crate) fn journal_gstate(&mut self, g: &Rc<RefCell<crate::gfx::GraphicsState>>) {
        let Some(rec) = self.save_stack.last_mut() else {
            return;
        };
        if rec.seen.insert(Rc::as_ptr(g) as usize) {
            self.journal.push(JEntry::GState {
                gs: g.clone(),
                old: Box::new(g.borrow().clone()),
            });
        }
    }

    pub(crate) fn do_save(&mut self) -> Object {
        let (gfx_depth, gfx_state) = self.gfx.glyph_snapshot();
        self.gfx.clear_clip_stack();
        let handle = Rc::new(SaveHandle {
            valid: Cell::new(true),
        });
        self.save_stack.push(SaveRecord {
            handle: handle.clone(),
            epoch: crate::object::next_vm_epoch(),
            journal_mark: self.journal.len(),
            embedded_font_count: self.gfx.document_fonts.len(),
            packing: self.packing,
            seen: HashSet::new(),
            gfx_depth,
            gfx_state,
            object_format: self.object_format,
            user_params: self.params.user.clone(),
        });
        Object::lit(Value::Save(handle))
    }

    pub(crate) fn do_restore(&mut self, obj: &Object) -> Result<(), PsError> {
        let Value::Save(h) = &obj.value else {
            return Err(PsError::Typecheck);
        };
        if !h.valid.get() {
            return Err(PsError::InvalidRestore);
        }
        let idx = self
            .save_stack
            .iter()
            .position(|r| Rc::ptr_eq(&r.handle, h))
            .ok_or(PsError::InvalidRestore)?;
        // Restoring this save discards any newer ones; their objects go
        // stale (a later restore on them is invalidrestore, per PLRM).
        for rec in &self.save_stack[idx..] {
            rec.handle.valid.set(false);
        }
        self.save_stack.truncate(idx + 1);
        let rec = self.save_stack.pop().expect("record at idx exists");
        self.gfx.document_fonts.restore(rec.embedded_font_count);
        self.packing = rec.packing;
        while self.journal.len() > rec.journal_mark {
            match self.journal.pop().expect("length checked") {
                // Replacing contents while holding the borrow is safe
                // even for self-referential structures: the displaced
                // objects' Drop skips anything still multiply-owned,
                // and this cell is kept alive by `data`/`dict` itself.
                JEntry::Array { data, old } => *data.borrow_mut() = old,
                JEntry::Dict { dict, old } => dict.borrow_mut().restore_contents(old),
                JEntry::GState { gs, old } => *gs.borrow_mut() = *old,
            }
        }
        self.object_format = rec.object_format;
        self.params.user = rec.user_params;
        // grestoreall to the save point, then drop the saved state —
        // pinned against gs (`save gsave gsave 5 setlinewidth restore`).
        self.gfx
            .restore_glyph_snapshot(rec.gfx_depth, rec.gfx_state);
        self.after_device_change();
        self.device_restore_result()
    }

    /// Release the save `obj` without restoring it (#1762): afterwards VM,
    /// the graphics state stack and the save stack are as they would be had
    /// that save never been taken, and the save is spent (a later restore or
    /// release of it is `invalidrestore`). Its journal entries merge into the
    /// save below: an entry is dropped when that save already holds an older
    /// copy of the container, or the container was made after that save (a
    /// restore of it leaves the container unreachable); with no save below
    /// all of them go. Newer saves keep their own entries. The graphics
    /// boundary the save kept goes with it, so `grestore` and `grestoreall`
    /// stop at the save below, as in a run without it. Returns the released
    /// save's index in the save stack (its `vmstatus` level less one).
    ///
    /// Every check comes first; nothing after them can fail, so an error
    /// changes nothing. The work is one pass over the released level's
    /// entries: host bookkeeping, exempt from the limits like `host_save`,
    /// and it frees more than the `seen` entries it adds to the save below.
    pub(crate) fn do_release(&mut self, obj: &Object) -> Result<usize, PsError> {
        let Value::Save(h) = &obj.value else {
            return Err(PsError::Typecheck);
        };
        if !h.valid.get() {
            return Err(PsError::InvalidRestore);
        }
        let idx = self
            .save_stack
            .iter()
            .position(|r| Rc::ptr_eq(&r.handle, h))
            .ok_or(PsError::InvalidRestore)?;
        let mut rec = self.save_stack.remove(idx);
        rec.handle.valid.set(false);
        // `save` cleared the `clipsave` stack of the level it was taken at;
        // a save never taken would not have. When the next save was taken at
        // the same level, that save's own clear would have taken these
        // entries too, so they go under its snapshot's; otherwise the level
        // is the live one or a `gsave`'s copy (save depths only grow up the
        // stack, so only the next save can share the level).
        match self.save_stack.get_mut(idx) {
            Some(next) if next.gfx_depth == rec.gfx_depth => {
                crate::gfx::Gfx::move_clip_entries_under(&mut rec.gfx_state, &mut next.gfx_state)
            }
            _ => self
                .gfx
                .restore_clip_entries_at(rec.gfx_depth, &mut rec.gfx_state),
        }
        let start = rec.journal_mark;
        let end = self
            .save_stack
            .get(idx)
            .map_or(self.journal.len(), |r| r.journal_mark);
        let mut kept = start;
        if let Some(below) = idx.checked_sub(1).map(|i| &mut self.save_stack[i]) {
            for read in start..end {
                let entry = &self.journal[read];
                let key = entry.key();
                if entry.born() < below.epoch && !below.seen.contains(&key) {
                    below.seen.insert(key);
                    self.journal.swap(kept, read);
                    kept += 1;
                }
            }
        }
        self.journal.drain(kept..end);
        let removed = end - kept;
        for r in &mut self.save_stack[idx..] {
            r.journal_mark -= removed;
        }
        Ok(idx)
    }

    /// `vmstatus`'s save-nesting level.
    pub(crate) fn save_level(&self) -> usize {
        self.save_stack.len()
    }

    /// `grestoreall`: pop to the innermost save's boundary (keeping the
    /// boundary state available for its restore), or to the bottom.
    pub(crate) fn do_grestoreall(&mut self) {
        // A transparency group opened since the save stops it (#1406).
        let save_depth = self.save_stack.last().map(|rec| rec.gfx_depth);
        let in_group = self.gfx.grestore_all_in_group(save_depth);
        match self.save_stack.last() {
            _ if in_group => {}
            Some(rec) => {
                let state = rec.gfx_state.clone();
                let depth = rec.gfx_depth;
                self.gfx.restore_glyph_snapshot(depth, state);
            }
            None => self.gfx.grestore_all_bottom(),
        }
        // gs's grestoreall ends in a fresh gsave level, so no clipsave
        // entries survive it (#494).
        self.gfx.clear_clip_stack();
        self.after_device_change();
    }

    /// `grestore` (#505): at the innermost save's boundary it restores
    /// the save's state without popping; see [`Gfx::grestore_at`].
    pub(crate) fn do_grestore(&mut self) {
        let boundary = self
            .save_stack
            .last()
            .map(|rec| (rec.gfx_depth, &*rec.gfx_state));
        self.gfx.grestore_at(boundary);
        self.after_device_change();
    }

    /// After anything that can install a page device (`setpagedevice`, or
    /// a restore that brings an older one back, #909): a `--bands` run
    /// redefines `/BandBBox` for the new page, so a band-aware program
    /// reads the area its band keeps of the page it now has.
    /// `limitexceeded (memory)` when a restore could not bring its page
    /// device back within `--max-memory` (#909): raised by the operator
    /// that restored, before the program goes on.
    pub(crate) fn device_restore_result(&self) -> Result<(), PsError> {
        if self.gfx.memory_refused() {
            Err(PsError::MemoryExceeded)
        } else {
            Ok(())
        }
    }

    pub(crate) fn after_device_change(&mut self) {
        if !self.gfx.take_device_changed() {
            return;
        }
        let Some((index, count)) = self.gfx.band() else {
            return;
        };
        let (w, h) = (self.gfx.pixmap.width(), self.gfx.pixmap.height());
        let (top, bottom) = crate::gfx::band_rows_of(index, count, h);
        let scale = self.gfx.scale();
        let (llx, lly) = self.gfx.page_origin();
        // The same f32 arithmetic, and the same numbers once printed and
        // scanned, as the `/BandBBox` `pscat --bands` defines first.
        let user_y = |row: u32| lly + (h - row) as f32 / scale;
        let number = |v: f32| {
            let text = format!("{v}");
            match text.parse::<i64>() {
                Ok(i) => Object::int(i),
                Err(_) => Object::real(text.parse().unwrap_or(f64::from(v))),
            }
        };
        let bbox = Object::array(vec![
            number(llx),
            number(user_y(bottom)),
            number(llx + w as f32 / scale),
            number(user_y(top)),
        ]);
        let user = self.dstack[2].clone();
        self.journal_dict(&user);
        // Detached, as the band names were first defined (#868).
        let key = crate::name::detached(|| crate::name::intern("BandBBox"));
        user.borrow_mut().put_name(&key, bbox);
    }

    /// `cliprestore` (#494): this needs the innermost save's snapshot,
    /// the clip a level opened by `save` started with.
    pub(crate) fn do_cliprestore(&mut self) -> Result<(), PsError> {
        let probe = self.limit_probe();
        let boundary = self
            .save_stack
            .last()
            .map(|rec| (rec.gfx_depth, &*rec.gfx_state));
        let work = self.gfx.cliprestore(boundary, &probe)?;
        self.charge_probed_steps(work / 1024);
        Ok(())
    }

    #[doc(hidden)]
    pub fn operand_stack(&self) -> &[Object] {
        &self.ostack
    }

    /// Self-check/lint mode (issue #17): heuristic checks for common
    /// silent-failure mistakes — see `crate::lint` for what's checked
    /// and why `render_checks` exists.
    #[doc(hidden)]
    pub fn lint(&self, render_checks: bool) -> Vec<crate::lint::LintFinding> {
        crate::lint::check(self, render_checks)
    }

    /// [`lint`](Self::lint) plus the program's own `%%Pages:`
    /// declaration (issue #95), which
    /// `crate::lint::scan_declared_pages` reads from the source. A
    /// separate method rather than an extra argument, so `lint`'s
    /// existing public signature keeps working.
    #[doc(hidden)]
    pub fn lint_with_pages(
        &self,
        render_checks: bool,
        declared_pages: &crate::lint::DeclaredPages,
    ) -> Vec<crate::lint::LintFinding> {
        crate::lint::check_with_pages(self, render_checks, declared_pages)
    }

    /// Whether the program ran `quit`. [`run_str`](Self::run_str) returns
    /// `Ok` either way; this tells the two apart.
    pub fn quit_requested(&self) -> bool {
        self.quit_requested
    }

    /// Force every `srand` call to reseed with `seed` instead of its
    /// operand (issue #21's `--sweep-seed`), except one that restores a
    /// value saved with `rrand` (issue #202). `None` (the default)
    /// leaves `srand` and `rrand` alone. Also clears the fired flag, so a caller
    /// re-arming this on a fresh `Interp` starts from a clean read of
    /// [`seed_override_fired`](Self::seed_override_fired).
    ///
    /// The seed also builds the noise table (issue #753), as `seed
    /// noiseseed` would, so art built on the native noise operators
    /// varies with the sweep too. A program that calls `noiseseed`
    /// itself keeps its own table. `None` puts the default table back,
    /// but only while the table is still the override's.
    pub fn set_seed_override(&mut self, seed: Option<i64>) {
        self.seed_override = seed;
        self.seed_override_fired = false;
        match seed {
            Some(s) => {
                self.noise_perm = crate::ops::noise::perm_from_seed(s);
                self.noise_from_override = true;
            }
            None if self.noise_from_override => {
                self.noise_perm = crate::ops::noise::perm_from_seed(0);
                self.noise_from_override = false;
            }
            None => {}
        }
    }

    /// Whether [`set_seed_override`](Self::set_seed_override)'s
    /// override has actually taken effect since it was set: it
    /// intercepted a `srand` call, or a noise operator sampled the table
    /// it built (issue #753). `false` means the source never called
    /// `srand` and never sampled override-seeded noise, so the override
    /// had no effect on this run.
    pub fn seed_override_fired(&self) -> bool {
        self.seed_override_fired
    }

    /// Make dropping this `Interp` skip emptying its dictionaries, as it
    /// did before issue #625. For a process that exits right after the run
    /// (the `pscat` CLI): the OS reclaims the memory, and walking a large
    /// graph first only delays the exit. Not for a long-lived process.
    #[doc(hidden)]
    pub fn leave_dicts_to_process_exit(&mut self) {
        self.keep_dicts_on_drop = true;
    }

    /// The process sends program stdout a timed run left buffered itself,
    /// with [`hand_over_stdout`](crate::hand_over_stdout) at its own flush
    /// points (#1457): dropping this `Interp` then leaves those bytes in the
    /// shared line buffer, as std's stdout buffer outlives an interpreter,
    /// instead of sending them. For the `pscat` CLI, whose sweep frames and
    /// band workers are interpreters that come and go between its flushes.
    /// Without it (a library user), `Drop` sends them, held to the run's
    /// deadline.
    #[doc(hidden)]
    pub fn leave_stdout_to_process(&mut self) {
        self.leave_stdout = true;
    }

    #[doc(hidden)]
    pub fn last_executed_name(&self) -> Option<String> {
        self.last_name
            .map(|id| crate::name::resolve(id).to_string())
    }

    #[doc(hidden)]
    pub fn push(&mut self, obj: Object) {
        self.ostack.push(obj);
    }

    /// Run operator `func`; if it fails, it is the error's offending
    /// command (#1047, #1074): `$error /command` holds the operator and the
    /// report names it, as in Ghostscript, not the procedure it ran in or
    /// the last name looked up. `name` is its name, or empty when the
    /// caller has only the function (a procedure element: a name in the
    /// step slows every step down), and `blame_op` finds it. Costs nothing
    /// on success beyond the check the step loop makes anyway.
    ///
    /// The operand ledger is on while it runs (see `op_low`): if it fails,
    /// the operand stack goes back to what it was before it ran. `op_low`
    /// is put back on both exits, so an operator run from inside another
    /// one (`/add load exec`) leaves the outer one's ledger as it was.
    #[inline(always)]
    pub(crate) fn run_op(
        &mut self,
        func: crate::object::OpFn,
        name: &'static str,
    ) -> Result<(), PsError> {
        let outer = self.op_low;
        self.op_low = self.ostack.len();
        let done = func(self);
        if let Err(e) = done {
            if matches!(e, PsError::NeedInput) {
                return self.op_needs_input(func, name, outer);
            }
            return Err(self.op_failed(e, func, name, outer));
        }
        if self.op_saved != 0 {
            self.ledger_clear();
        }
        self.op_low = outer;
        Ok(())
    }

    /// Empty the ledger: one store, unless it holds copies of objects.
    #[inline(always)]
    fn ledger_clear(&mut self) {
        self.op_saved = 0;
        if !self.op_objs.is_empty() {
            self.ledger_release();
        }
    }

    #[cold]
    #[inline(never)]
    fn ledger_release(&mut self) {
        self.op_objs.clear();
        // A huge `astore` or the like gives its memory back.
        self.op_objs.shrink_to(4 * LEDGER_SLOTS);
    }

    /// Record a number the running operator popped from its caller.
    #[inline(always)]
    fn ledger_number(&mut self, n: Num, executable: bool) {
        let (bits, tag) = match n {
            Num::Int(v) => (v as u64, 0),
            Num::Real(r) => (r.to_bits(), TAG_REAL),
        };
        self.ledger_bits(bits, tag | if executable { TAG_EXEC } else { 0 });
    }

    /// Record a number or boolean as its bits and tag, or, past the slots,
    /// as an object.
    #[inline(always)]
    fn ledger_bits(&mut self, bits: u64, tag: u8) {
        let i = self.op_saved;
        if i < LEDGER_SLOTS {
            self.op_bits[i] = bits;
            self.op_tags[i] = tag;
            self.op_saved = i + 1;
        } else {
            self.ledger_object(&ledger_value(bits, tag));
        }
    }

    /// Record a copy of any other value the running operator popped from
    /// its caller (or of a number past the slots).
    #[inline(never)]
    fn ledger_object(&mut self, o: &Object) {
        let i = self.op_saved;
        if i < LEDGER_SLOTS {
            self.op_tags[i] = TAG_OBJ;
        }
        self.op_objs.push(o.clone());
        self.op_saved = i + 1;
    }

    /// The running operator failed (#1047): drop whatever it pushed and put
    /// its caller's operands back, then blame it.
    #[cold]
    #[inline(never)]
    fn op_failed(
        &mut self,
        e: PsError,
        func: crate::object::OpFn,
        name: &'static str,
        outer: usize,
    ) -> PsError {
        self.restore_operands(outer);
        self.blame_op(e, func, name)
    }

    /// Put the running operator's caller's operands back, as a failure does.
    fn restore_operands(&mut self, outer: usize) {
        self.ostack.truncate(self.op_low);
        // The ledger is topmost first, so it goes back from its end, and
        // the copies come off the end of `op_objs`, which is in the same
        // order. Nothing is allocated: the stack held all of these before.
        for i in (0..self.op_saved).rev() {
            let tag = self.op_tags.get(i).copied().unwrap_or(TAG_OBJ);
            let o = if tag & TAG_OBJ != 0 {
                self.op_objs.pop()
            } else {
                Some(ledger_value(self.op_bits[i], tag))
            };
            self.ostack.extend(o);
        }
        self.op_objs.clear();
        self.op_saved = 0;
        self.op_low = outer.min(self.ostack.len());
    }

    /// The running operator read from a decode filter whose data source is a
    /// procedure that has nothing ready (#1697): its operands go back, the
    /// operator is queued to run again, and the procedure runs first. The
    /// operands stay on the stack while it runs, as gs leaves them.
    #[cold]
    #[inline(never)]
    fn op_needs_input(
        &mut self,
        func: crate::object::OpFn,
        name: &'static str,
        outer: usize,
    ) -> Result<(), PsError> {
        self.restore_operands(outer);
        let op = crate::object::Operator {
            name: if name.is_empty() {
                self.operator_name(func).unwrap_or("")
            } else {
                name
            },
            func,
        };
        match self.begin_feed(Some(op)) {
            Ok(()) => Ok(()),
            Err(e) => Err(self.blame_op(e, func, name)),
        }
    }

    /// Run the data-source procedure a starved filter asked for (taken from
    /// the slot), with `retry`, if any, queued to run again after it.
    /// Nothing but the execution stack holds the state: each step of the
    /// procedure is charged and polled by the ordinary machine, so a
    /// procedure that never returns an empty string stops under the limits.
    fn begin_feed(&mut self, retry: Option<crate::object::Operator>) -> Result<(), PsError> {
        // A request nothing made (a swallowed one left behind) is an error
        // in the read, not a hang.
        let Some(feed) = self.feed_slot.borrow_mut().take() else {
            return Err(PsError::Io);
        };
        if self.estack.len() + 3 > EXEC_STACK_LIMIT {
            return Err(PsError::ExecStackOverflow);
        }
        if let Some(op) = retry {
            // alloc-checked: one element, as `begin_tint`'s retry frame.
            self.push_frame(Frame::Proc {
                body: PsArray::from_vec(vec![Object::exec(Value::Operator(op))]),
                pc: 0,
            })?;
        }
        let depth = self.ostack.len();
        let proc_ = feed.proc_.clone();
        self.begin_postop(
            PostOp::Feed(Box::new(FeedRun { feed, depth })),
            Vec::new(),
            &proc_,
        )
    }

    /// The slot a filter made now asks in for its data-source procedure to
    /// be run (#1697).
    pub(crate) fn feed_slot(&self) -> crate::file::FeedSlot {
        self.feed_slot.clone()
    }

    /// The running operator has set the operand stack as it is to be seen
    /// if it fails (the kernel's fallback puts its caller's operands back
    /// itself): the ledger leaves it as it is (#1047).
    pub(crate) fn keep_operand_stack(&mut self) {
        if self.op_saved != 0 {
            self.ledger_clear();
        }
        self.op_low = usize::MAX;
    }

    /// The running operator gives up the operands it has popped so far:
    /// they are not put back if it fails (#1047). For an operator that
    /// hands its operand on to run (`exec`, `if`: an error there belongs to
    /// what runs, as in Ghostscript, where the object has moved to the
    /// execution stack), and for an `errordict` handler, which consumes its
    /// operand by definition.
    pub(crate) fn forget_operands(&mut self) {
        if self.op_saved != 0 {
            self.ledger_clear();
        }
        self.op_low = self.op_low.min(self.ostack.len());
    }

    /// The failed operator becomes the offending command, unless something
    /// more specific already is: an `errordict` handler's object (#372), or
    /// a name `exec` did not find, or an operator `exec` ran.
    #[cold]
    #[inline(never)]
    fn blame_op(&mut self, e: PsError, func: crate::object::OpFn, name: &'static str) -> PsError {
        if self.error_command.is_none() {
            let name = if name.is_empty() {
                self.operator_name(func)
            } else {
                Some(name)
            };
            if let Some(name) = name {
                self.error_command = Some(Object::exec(Value::Operator(crate::object::Operator {
                    name,
                    func,
                })));
                self.last_name = Some(crate::name::intern(name).id());
            }
        }
        e
    }

    /// The name of operator `func`, which a procedure element just ran and
    /// which failed. The element is still in the procedure on top of the
    /// execution stack unless it was the last one (a tail call drops the
    /// frame before the element runs). Then the last name looked up is
    /// tried (an unbound call), and last systemdict. Functions are
    /// compared by address: a match is that operator, and the rare
    /// function registered under two names gets one of them.
    fn operator_name(&self, func: crate::object::OpFn) -> Option<&'static str> {
        let same = |o: &Object| match &o.value {
            Value::Operator(op) if o.executable && std::ptr::fn_addr_eq(op.func, func) => {
                Some(op.name)
            }
            _ => None,
        };
        if let Some(Frame::Proc { body, pc }) = self.estack.last()
            && *pc > 0
            && let Some(Some(name)) = body.peek(*pc - 1, same)
        {
            return Some(name);
        }
        if let Some(id) = self.last_name
            && let Some(o) = self.load_id(id)
            && let Some(name) = same(&o)
        {
            return Some(name);
        }
        let system = self.systemdict();
        let system = system.borrow();
        system.name_values().find_map(same)
    }

    /// Pop the top operand. Inside an operator, a value from under what
    /// the operator pushed itself is its caller's, and goes to the operand
    /// ledger so that a failure can put it back (#1047).
    #[doc(hidden)]
    #[inline]
    pub fn pop(&mut self) -> Result<Object, PsError> {
        let o = self.ostack.pop().ok_or(PsError::StackUnderflow)?;
        let len = self.ostack.len();
        if len < self.op_low {
            self.op_low = len;
            let exec = if o.executable { TAG_EXEC } else { 0 };
            match o.value {
                Value::Integer(i) => self.ledger_bits(i as u64, exec),
                Value::Real(r) => self.ledger_bits(r.to_bits(), TAG_REAL | exec),
                Value::Boolean(b) => self.ledger_bits(u64::from(b), TAG_BOOL | exec),
                _ => self.ledger_object(&o),
            }
        }
        Ok(o)
    }

    /// Pop the top operand without recording it in the operand ledger
    /// (#1047). Only for an operator that has checked everything that could
    /// fail, so that it cannot fail after this: the hot operators' common
    /// cases (`/x 1 def`, `a 0 get`, `c { } if`) take their operands this
    /// way and leave the ledger alone.
    #[inline(always)]
    pub(crate) fn pop_settled(&mut self) -> Option<Object> {
        self.ostack.pop()
    }

    /// Pop the top operand, which must be a number; a `typecheck` leaves it
    /// on the stack.
    #[inline(always)]
    fn pop_number(&mut self) -> Result<Num, PsError> {
        let top = self.ostack.last().ok_or(PsError::StackUnderflow)?;
        let n = match top.value {
            Value::Integer(i) => Num::Int(i),
            Value::Real(r) => Num::Real(r),
            _ => return Err(PsError::Typecheck),
        };
        let executable = top.executable;
        if let Some(o) = self.ostack.pop() {
            o.drop_inline();
        }
        let len = self.ostack.len();
        if len < self.op_low {
            self.op_low = len;
            self.ledger_number(n, executable);
        }
        Ok(n)
    }

    /// The top two operands, if both are numbers (deeper one first). The
    /// arithmetic and comparison operators' fast path (#863): it looks
    /// without popping, so when it says no, the operator's general path
    /// runs on an untouched stack and fails exactly as it always has.
    #[inline(always)]
    pub(crate) fn top2_nums(&self) -> Option<(Num, Num)> {
        let [.., a, b] = self.ostack.as_slice() else {
            return None;
        };
        Some((a.num()?, b.num()?))
    }

    /// The top operand, if it is a number. The unary number operators'
    /// fast path: they compute from it in place ([`replace_top`]
    /// (Self::replace_top)), so a failure leaves it on the stack (#1047).
    #[inline(always)]
    pub(crate) fn top_num(&self) -> Option<Num> {
        self.ostack.last()?.num()
    }

    /// Replace the top operand, a number `top_num` returned, with the
    /// literal `v`.
    #[inline(always)]
    pub(crate) fn replace_top(&mut self, v: Value) {
        if let Some(a) = self.ostack.last_mut() {
            std::mem::replace(a, Object::lit(v)).drop_inline();
        }
    }

    /// Replace the top two operands with the literal `v`. For the fast
    /// paths above, once `top2_nums` has said both are numbers.
    #[inline(always)]
    pub(crate) fn replace_top2(&mut self, v: Value) {
        if let Some(b) = self.ostack.pop() {
            b.drop_inline();
        }
        if let Some(a) = self.ostack.last_mut() {
            std::mem::replace(a, Object::lit(v)).drop_inline();
        }
    }

    /// Pop a number; a `typecheck` leaves the operand on the stack.
    #[doc(hidden)]
    pub fn pop_num(&mut self) -> Result<Num, PsError> {
        self.pop_number()
    }

    /// Pop an integer; a `typecheck` leaves the operand on the stack.
    #[doc(hidden)]
    pub fn pop_int(&mut self) -> Result<i64, PsError> {
        if let Some(Object {
            value: Value::Real(_),
            ..
        }) = self.ostack.last()
        {
            return Err(PsError::Typecheck);
        }
        match self.pop_number()? {
            Num::Int(i) => Ok(i),
            Num::Real(_) => Err(PsError::Typecheck),
        }
    }

    #[doc(hidden)]
    pub fn pop_f64(&mut self) -> Result<f64, PsError> {
        Ok(self.pop_num()?.to_f64())
    }

    /// Collect what the program prints (`=`, `==`, `stack`, `pstack`,
    /// `print`) in a buffer instead of writing it to stdout, starting
    /// empty. Kept to [`STDOUT_CAPTURE_LIMIT`] bytes plus a note saying
    /// the rest was dropped.
    pub fn capture_stdout(&mut self) {
        self.stdout_capture = Some(Vec::new());
        self.stdout_truncated = false;
    }

    /// Drop what the program writes to stderr from now on: `(%stderr)`
    /// files, `handleerror` and `findfont`'s stand-in notes, which
    /// [`font_warnings`](Self::font_warnings) still collects. For a host
    /// running several copies of one program (`pscat --bands`, #877).
    pub fn quiet_stderr(&mut self) {
        self.quiet_stderr = true;
    }

    /// Program output to stderr, unless [`quiet_stderr`](Self::quiet_stderr)
    /// is on. Under a time limit, a write to a pipe or socket that would
    /// block past it stops with the limit's error (#1457); any other failure
    /// is `ioerror`.
    pub(crate) fn write_stderr(&self, bytes: &[u8], flush: bool) -> Result<(), PsError> {
        use std::io::Write;
        if self.quiet_stderr {
            return Ok(());
        }
        #[cfg(unix)]
        if self.timed_output() {
            let kind = self.fd_kind(2);
            if kind != crate::timed_write::FdKind::Blocking {
                // std's stderr is unbuffered, so a direct write is what it
                // does too, serialised between threads by a lock taken
                // within the deadline.
                return crate::timed_write::stderr_write(kind, bytes, &mut || self.write_look())
                    .map_err(|stop| match stop {
                        crate::timed_write::WriteStop::Limit(e) => e,
                        crate::timed_write::WriteStop::Io(_) => PsError::Io,
                    });
            }
        }
        let mut err = std::io::stderr();
        err.write_all(bytes)
            .and_then(|()| if flush { err.flush() } else { Ok(()) })
            .map_err(|_| PsError::Io)
    }

    /// Whether program output takes the timed path (#1457): a time limit
    /// or a host interrupt flag is set. With neither, a write blocks as it
    /// always did.
    #[cfg(unix)]
    fn timed_output(&self) -> bool {
        self.limits.max_time.is_some() || self.interrupt.is_some()
    }

    /// A run that ends (or an interpreter dropped) with program stdout
    /// still in the line buffer (#1457): under a time limit, record the
    /// deadline its later send is held to. Nothing is sent here, so the
    /// bytes leave where they would without a limit (after an error report,
    /// a `--profile` table, and so on). The deadline is the run's, but at
    /// least `END_GRACE` (50 ms) away, so a run stopped at its limit still
    /// sends its last line to a reader that takes it; past it the bytes are
    /// dropped, and for a `finished` run that is noted for the CLI to report
    /// (see [`end_of_run`](crate::timed_write::end_of_run)). `keep` leaves
    /// a deadline already recorded. Only under a time limit: with an
    /// interrupt flag alone there is no deadline to hold the send to.
    #[cfg(unix)]
    fn stdout_at_end(&self, finished: bool, keep: bool) {
        let Some(max) = self.limits.max_time else {
            return;
        };
        if !crate::timed_write::owned_by(self.host_id) {
            return;
        }
        let used = std::time::Duration::from_millis(self.run_clock.elapsed_ms().max(0) as u64);
        // `Instant + Duration` panics on overflow, so a limit too far off
        // for the clock (`Duration::MAX`, #1661) records no deadline: the
        // later send waits as long as it would with no limit.
        let Some(deadline) = std::time::Instant::now().checked_add(max.saturating_sub(used)) else {
            return;
        };
        crate::timed_write::end_of_run(self.host_id, finished, deadline, keep);
    }

    /// What fd 1 or fd 2 is this run, looked at once per run.
    #[cfg(unix)]
    fn fd_kind(&self, fd: usize) -> crate::timed_write::FdKind {
        let mut kinds = self.fd_kinds.get();
        let slot = &mut kinds[fd - 1];
        if let Some(kind) = *slot {
            return kind;
        }
        let kind = crate::timed_write::classify(fd as libc::c_int);
        *slot = Some(kind);
        self.fd_kinds.set(kinds);
        kind
    }

    /// The look a timed write takes while it waits on its reader: the host's
    /// interrupt flag and the time limit, read as a slice's end reads it.
    /// Not gated on a running program: the end-of-run room check runs after
    /// the program has finished, and is held to the run's deadline too.
    #[cfg(unix)]
    fn write_look(&self) -> Result<(), PsError> {
        if self.interrupted() {
            return Err(PsError::Interrupted);
        }
        if let Some(max) = self.limits.max_time
            && self.run_clock.elapsed_ms() as u128 >= max.as_millis()
        {
            return Err(PsError::TimeExceeded);
        }
        Ok(())
    }

    /// Program stdout on the timed path: through
    /// [`crate::timed_write::line_write`], std's line buffering on a write
    /// that waits no longer than the limit; straight through while another
    /// interpreter owns that buffer.
    ///
    /// std's own stdout buffer is not flushed first: nothing in pscat leaves
    /// bytes there across a run (the CLI writes whole lines or flushes, and
    /// the timed buffer is sent, not moved into std's), and its flush could
    /// not be held to the deadline. An embedder's unflushed `print!` before
    /// a run comes after the program's output.
    #[cfg(unix)]
    fn write_stdout_timed(
        &mut self,
        kind: crate::timed_write::FdKind,
        bytes: &[u8],
        flush: bool,
    ) -> Result<(), PsError> {
        let id = self.host_id;
        let mut look = || self.write_look();
        let written = match crate::timed_write::line_write(id, kind, bytes, flush, &mut look) {
            Ok(crate::timed_write::LineWrite::Done) => Ok(()),
            Ok(crate::timed_write::LineWrite::NotOwner) => {
                crate::timed_write::direct_write(kind, bytes, &mut look)
            }
            Err(e) => Err(e),
        };
        match written {
            Ok(()) => Ok(()),
            Err(crate::timed_write::WriteStop::Limit(e)) => Err(e),
            Err(crate::timed_write::WriteStop::Io(e)) => {
                if e.kind() == std::io::ErrorKind::BrokenPipe {
                    self.stdout_epipe_error = true;
                }
                Err(PsError::Io)
            }
        }
    }

    /// What has been printed since [`Interp::capture_stdout`]; empty when
    /// capture is off.
    pub fn captured_stdout(&self) -> &[u8] {
        self.stdout_capture.as_deref().unwrap_or(&[])
    }

    /// Warn once per character about the characters a Unicode-mode show
    /// found in no face (#1425), on stderr and in
    /// [`font_warnings`](Self::font_warnings) like `findfont`'s notes. At most
    /// [`MISSING_GLYPH_NOTES`] of them, so a string of thousands of
    /// distinct missing characters cannot grow the warnings without bound.
    fn note_missing_glyphs(&mut self, missing: Vec<(u32, String)>) {
        for (cp, font) in missing {
            if self.missing_glyph_notes > MISSING_GLYPH_NOTES
                || !self.font_notes_shown.insert(format!("\0glyph U+{cp:04X}"))
            {
                continue;
            }
            self.missing_glyph_notes += 1;
            let note = if self.missing_glyph_notes > MISSING_GLYPH_NOTES {
                "pscat: warning: more characters had no glyph; they are not reported".to_string()
            } else {
                crate::font::missing_glyph_note(cp, &font)
            };
            #[cfg(not(target_arch = "wasm32"))]
            let _ = self.write_stderr(format!("{note}\n").as_bytes(), false);
            if !self.font_warnings.is_empty() {
                self.font_warnings.push('\n');
            }
            self.font_warnings.push_str(&note);
        }
    }

    /// The one-line notes `findfont` raised for pack faces it replaced
    /// with a built-in one, once per name, and the notes for characters a
    /// Unicode-mode `show` found in no face, once per character (#1425),
    /// newline-joined (the lines the native binary prints on stderr);
    /// empty when there were none.
    pub fn font_warnings(&self) -> &str {
        &self.font_warnings
    }

    /// Program output: to the capture buffer when one is on, else stdout
    /// (flushed when `flush` is set, as `print` does: a prompt with no
    /// newline must still appear). Under a time limit, a write to a pipe or
    /// socket that would block past it stops with the limit's error
    /// (#1457); any other failure is `ioerror`, with a reader that went
    /// away noted for the CLI ([`stdout_epipe_error`](Self::stdout_epipe_error)).
    pub(crate) fn write_stdout(&mut self, bytes: &[u8], flush: bool) -> Result<(), PsError> {
        use std::io::Write;
        let fill = &self.gs_stdio_fill[0];
        fill.set(crate::encode::gs_buffer_fill(
            fill.get(),
            bytes.len(),
            crate::encode::GS_STDIO_BUFFER,
        ));
        let Some(buf) = self.stdout_capture.as_mut() else {
            #[cfg(unix)]
            if self.timed_output() {
                let kind = self.fd_kind(1);
                if kind != crate::timed_write::FdKind::Blocking {
                    return self.write_stdout_timed(kind, bytes, flush);
                }
            }
            // Bytes this interpreter's timed run left in the line buffer go
            // first, as they would from std's buffer, and a failure to send
            // them is this write's (one relaxed load when it owns none).
            #[cfg(unix)]
            if crate::timed_write::owned_by(self.host_id)
                && let Err(e) = crate::timed_write::send_line(Some(self.host_id))
            {
                if e.kind() == std::io::ErrorKind::BrokenPipe {
                    self.stdout_epipe_error = true;
                }
                return Err(PsError::Io);
            }
            let mut out = std::io::stdout();
            let written = out
                .write_all(bytes)
                .and_then(|()| if flush { out.flush() } else { Ok(()) });
            if let Err(e) = &written
                && e.kind() == std::io::ErrorKind::BrokenPipe
            {
                self.stdout_epipe_error = true;
            }
            return written.map_err(|_| PsError::Io);
        };
        if self.stdout_truncated || bytes.is_empty() {
            return Ok(());
        }
        // Until truncation the buffer never exceeds the limit, so a write
        // that finds it exactly full still adds the note below.
        let room = STDOUT_CAPTURE_LIMIT - buf.len();
        if bytes.len() <= room {
            buf.extend_from_slice(bytes);
        } else {
            buf.extend_from_slice(&bytes[..room]);
            buf.extend_from_slice(STDOUT_TRUNCATED);
            self.stdout_truncated = true;
        }
        Ok(())
    }

    /// The pages the program has produced so far, oldest first: one per
    /// `showpage` or `copypage`, plus the canvas as it stands if anything
    /// was painted after the last `showpage` (or if there was none), as
    /// `pscat --png` writes them.
    pub fn pages(&self) -> Vec<crate::Page> {
        let mut pages: Vec<crate::Page> = self
            .gfx
            .pages()
            .iter()
            .cloned()
            .map(|pixmap| crate::Page::new(pixmap, self.gfx.scale()))
            .collect();
        if pages.is_empty() || self.gfx.has_trailing_art() {
            pages.push(crate::Page::new(
                self.gfx.page_pixmap().clone(),
                self.gfx.scale(),
            ));
        }
        pages
    }

    /// Start recording SVG. Call before running the program: only what is
    /// drawn afterwards is recorded. Read the result with
    /// [`svg_pages`](Self::svg_pages).
    pub fn enable_svg(&mut self) {
        self.gfx.enable_svg();
    }

    /// How SVG output writes text set in the standard fonts:
    /// [`SvgText::Text`](crate::SvgText::Text) writes selectable `<text>`
    /// elements instead of glyph outlines (`pscat --svg-text`, #1119).
    /// The default is [`SvgText::Paths`](crate::SvgText::Paths). Call
    /// before running the program; PNG and PDF output are unaffected.
    pub fn set_svg_text(&mut self, mode: crate::SvgText) {
        self.gfx.set_svg_text(mode);
    }

    /// How PDF output writes text: [`PdfText::Text`](crate::PdfText::Text)
    /// writes selectable, searchable text objects in embedded subset fonts
    /// instead of glyph outlines (`pscat --pdf-text`, #1193). The default
    /// is [`PdfText::Paths`](crate::PdfText::Paths). Call before running
    /// the program; PNG and SVG output are unaffected.
    pub fn set_pdf_text(&mut self, mode: crate::PdfText) {
        self.gfx.set_pdf_text(mode);
    }

    /// What the files written from this interpreter record about where they
    /// came from (#1071). By default `pscat X.Y.Z` and an XMP packet (tool
    /// name, IPTC `DigitalSourceType`, #1708) and nothing else: an SVG
    /// carries them in a `<metadata>` element and a generator comment, a PDF
    /// as its `/Producer`. Add an entry of your own (the agent harness, the
    /// model: the interpreter never guesses them) with
    /// [`Metadata::set`](crate::Metadata::set), or pass
    /// [`Metadata::none`](crate::Metadata::none) to write none. It is
    /// applied when [`svg_pages`](Self::svg_pages) or the PDF writers read
    /// the document out, so it may be set at any time before.
    ///
    /// PNG is written from a [`Page`](crate::Page), which does not hold it:
    /// pass [`metadata`](Self::metadata) to
    /// [`Page::to_png_with`](crate::Page::to_png_with).
    ///
    /// ```
    /// let mut interp = pscat::Interp::with_page(20, 20).expect("valid page size");
    /// interp.enable_svg();
    /// let mut meta = pscat::Metadata::default();
    /// meta.set("Model", "some-model").unwrap();
    /// interp.set_metadata(meta);
    /// interp.run_str("0 0 10 10 rectfill showpage")?;
    /// let svg = &interp.svg_pages().expect("svg on")[0];
    /// assert!(svg.contains("some-model") && svg.contains("<metadata>"));
    /// let png = interp.pages()[0].to_png_with(interp.metadata()).expect("PNG");
    /// assert!(png.windows(10).any(|w| w == b"some-model"));
    /// # Ok::<(), pscat::PsError>(())
    /// ```
    pub fn set_metadata(&mut self, metadata: crate::Metadata) {
        self.gfx.set_metadata(metadata);
    }

    /// The metadata [`set_metadata`](Self::set_metadata) holds.
    pub fn metadata(&self) -> &crate::Metadata {
        self.gfx.metadata()
    }

    /// One SVG document per page (as [`pages`](Self::pages) counts them),
    /// or `None` if [`enable_svg`](Self::enable_svg) was not called.
    pub fn svg_pages(&self) -> Option<Vec<String>> {
        self.gfx.svg_pages()
    }

    /// Start recording PDF. Call before running the program. Read the
    /// result with [`pdf_document`](Self::pdf_document).
    pub fn enable_pdf(&mut self) {
        self.gfx.enable_pdf();
    }

    /// The whole document as one PDF file, a page per page, or `None` if
    /// [`enable_pdf`](Self::enable_pdf) was not called.
    pub fn pdf_document(&self) -> Option<Vec<u8>> {
        self.gfx.pdf_document()
    }

    /// [`pdf_document`](Self::pdf_document) under the memory limit (#1107):
    /// with [`Limits::max_memory`] set, the document is refused with
    /// [`PdfWriteError::Memory`](crate::pdf::PdfWriteError::Memory) before
    /// the output, or a buffer made while writing it, would take the heap
    /// past the cap plus [`WRITE_MARGIN`](crate::pdf::WRITE_MARGIN) (a run
    /// that a limit stopped is at its cap, and its page is still written). `None` if
    /// [`enable_pdf`](Self::enable_pdf) was not called. (`pdf_document`
    /// itself is not limited: it cannot report a refusal.) For a file, or
    /// any sink that does not keep the bytes, [`write_pdf`](Self::write_pdf)
    /// holds far less.
    pub fn pdf_document_limited(&self) -> Option<Result<Vec<u8>, crate::pdf::PdfWriteError>> {
        self.gfx.pdf_document_limited()
    }

    /// Write the whole document to `sink` as it is built, under the memory
    /// limit (#1107). The bytes are [`pdf_document`](Self::pdf_document)'s;
    /// the document is never held in memory, so a sink that is a file keeps
    /// the peak at the program's own memory plus the largest compressed page
    /// or image stream. On `Err` the sink holds a partial document to
    /// discard. `None` if [`enable_pdf`](Self::enable_pdf) was not called.
    pub fn write_pdf(
        &self,
        sink: &mut dyn std::io::Write,
    ) -> Option<Result<(), crate::pdf::PdfWriteError>> {
        self.gfx.write_pdf(sink)
    }

    #[doc(hidden)]
    pub fn gfx(&self) -> &Gfx {
        &self.gfx
    }

    #[doc(hidden)]
    pub fn gfx_mut(&mut self) -> &mut Gfx {
        &mut self.gfx
    }
}

/// systemdict holds a strong `Rc` to itself and to `userdict` (the PLRM's
/// `systemdict begin` / `userdict /x get` idiom), and the crate has no cycle
/// collector, so without this the dictionaries, and everything a program
/// stored in them, would outlive every dropped `Interp` (issue #21 found it
/// for the sweep loop; issue #625 for library users, who build one `Interp`
/// per document). Emptying both permanent dictionaries breaks those
/// references, and also a program's own `userdict /me userdict put`.
///
/// This is a `Drop` on `Interp`, not on `Object`: `Object` must stay
/// `Drop`-free (docs/dev/HANDOFF.md, the `PsArray` note). The cost is one
/// teardown of the dictionary graph when an `Interp` goes out of scope.
///
/// An `Object` that a caller took out of the interpreter (`pop`) and that
/// is systemdict or userdict itself (`systemdict` then `pop`) is emptied by
/// this too: it is the same dictionary. The `pscat` CLI opts out with
/// [`leave_dicts_to_process_exit`](Interp::leave_dicts_to_process_exit).
impl Drop for Interp {
    fn drop(&mut self) {
        // Before the early return below: a file kept alive by the leaked
        // dictionary graph would otherwise never be flushed.
        let _ = self.flush_files();
        // Program stdout this interpreter's timed run left in the line
        // buffer (#1457). A run that ended recorded the deadline its send is
        // held to; one dropped mid-run under a time limit records it here.
        // The CLI sends it at its own flush points, as std's buffer would be
        // flushed there, so the bytes are only given up; a library user's is
        // sent now. Another interpreter's bytes are not touched. A failure
        // keeps them for the CLI's last flush to report.
        #[cfg(unix)]
        {
            self.stdout_at_end(false, true);
            if !self.leave_stdout {
                let _ = crate::timed_write::send_line(Some(self.host_id));
            }
            crate::timed_write::release(self.host_id);
        }
        if self.keep_dicts_on_drop {
            return;
        }
        // Take each permanent dictionary's contents out first, so the graph
        // is freed after the `RefMut` is released (a destructor can then
        // never find one still borrowed). A deep chain a program built is
        // freed iteratively by `Drop for Dict`, wherever it hangs from (the
        // operand stack, `begin`, the journal, a resource category...).
        // `try_borrow_mut`: a caller that popped `userdict` and still holds
        // a `borrow()` of it must not turn a drop into a panic (a second
        // panic while unwinding aborts the process). That dictionary is
        // simply left alone, as it was before #625.
        for dict in self
            .dstack
            .iter()
            .take(PERMANENT_DICTS)
            .chain(self.plrm_dicts.all())
        {
            let contents = dict.try_borrow_mut().map(|mut d| std::mem::take(&mut *d));
            drop(contents);
        }
    }
}

impl Default for Interp {
    fn default() -> Self {
        Self::new()
    }
}

/// The `undefined` error for name `id`, out of the name lookup's way.
#[cold]
#[inline(never)]
fn undefined(id: u32) -> PsError {
    PsError::Undefined(crate::name::resolve(id).to_string())
}

fn token_to_object(tok: Token) -> Object {
    match tok {
        Token::Integer(i) => Object::int(i),
        Token::Real(r) => Object::real(r),
        Token::String(bytes) => Object::string(bytes),
        Token::Name(n) => Object::exec(Value::Name(crate::name::intern(&n))),
        Token::LiteralName(n) => Object::lit(Value::Name(crate::name::intern(&n))),
        Token::NumberArray(nums) => Object::array(nums.into_iter().map(token_to_object).collect()),
        // All callers consume brace and immediate-name tokens before
        // converting, so these cannot reach here.
        Token::LBrace | Token::RBrace | Token::ImmediateName(_) | Token::BinarySeq(_) => {
            unreachable!("structural tokens handled by the scanner")
        }
    }
}

/// `//name`: substituted with its current value at scan time — the value
/// is *not* executed, even if it's a procedure.
fn resolve_immediate(name: &str, dicts: &[Rc<RefCell<Dict>>]) -> Result<Object, PsError> {
    for d in dicts.iter().rev() {
        if let Some(v) = d.borrow().get(name) {
            return Ok(v);
        }
    }
    Err(PsError::Undefined(name.to_string()))
}

/// The top-level objects of a scanned binary object sequence (#733).
fn decode_sequence(
    bytes: &[u8],
    dicts: &[Rc<RefCell<Dict>>],
    budget: Option<&crate::limits::DecodeBudget>,
) -> Result<Vec<Object>, PsError> {
    crate::binobj::decode(bytes, budget, &mut |n| resolve_immediate(n, dicts))
}

/// What `scan_procedure` needs to record where the bodies it scans were
/// written (#1405).
struct Positions<'a> {
    table: &'a RefCell<crate::srcpos::BodyLines>,
    /// The name the host gave the main program, if any
    /// ([`Interp::set_main_file_name`]).
    main_name: &'a Option<Rc<str>>,
    /// The lint traces the run: keep what it needs besides the lines.
    lint: bool,
}

/// Collect tokens up to the matching `}` into a procedure object. Called
/// with the opening `{` already consumed.
///
/// `positions` is the table of source lines (#1405): each body scanned from
/// the main program or a `run` file has the line of every element recorded
/// in it. `None` for a body the `token` operator scans, which has none.
fn scan_procedure(
    lexer: &mut Lexer,
    depth: usize,
    dicts: &[Rc<RefCell<Dict>>],
    positions: Option<&Positions>,
) -> Result<Object, PsError> {
    if depth >= PROC_NESTING_LIMIT {
        return Err(PsError::Limitcheck);
    }
    let mut items = Vec::new();
    // Where the `{` that opened this body starts, for the lint's table.
    let opened_at = lexer.token_start();
    // One line per element, only for a source whose lines are known.
    let mut at: Option<crate::srcpos::Lines> = positions
        .and(lexer.line())
        .map(|_| crate::srcpos::Lines::default());
    let line = |lexer: &Lexer| {
        lexer
            .line()
            .map_or(0, |l| u32::try_from(l).unwrap_or(u32::MAX))
    };
    loop {
        match lexer.next_token()? {
            None => {
                return Err(PsError::Syntax(
                    "unterminated procedure: missing '}'".to_string(),
                ));
            }
            Some(Token::RBrace) => break,
            Some(Token::LBrace) => {
                // The line the nested body opens on, read before it is scanned.
                let opened = line(lexer);
                items.push(scan_procedure(lexer, depth + 1, dicts, positions)?);
                if let Some(at) = at.as_mut() {
                    at.push(opened);
                }
                continue;
            }
            Some(Token::ImmediateName(n)) => items.push(resolve_immediate(&n, dicts)?),
            Some(Token::BinarySeq(bytes)) => {
                items.push(Object::procedure(decode_sequence(
                    &bytes,
                    dicts,
                    lexer.decode_budget(),
                )?));
            }
            Some(tok) => items.push(token_to_object(tok)),
        }
        if let Some(at) = at.as_mut() {
            at.push(line(lexer));
        }
    }
    let body = Object::procedure(items);
    if let (Some(p), Some(at), Value::Array(arr)) = (positions, at, &body.value) {
        let run = lexer.run_name();
        let name = run.or(p.main_name.as_ref());
        let span = p.lint.then(|| (opened_at, lexer.pos()));
        p.table.borrow_mut().register(
            arr,
            at,
            name,
            run.is_some(),
            span,
            &|bytes| lexer.check_alloc(bytes),
            &|bytes| lexer.charge_work(bytes),
        )?;
    }
    Ok(body)
}

// #1188's helpers, kept after everything else: the interpreter's hot loop
// above is sensitive to what shares its code unit (an image-arm change in
// `next_item` cost 3% of instructions on a plain arithmetic loop).
impl Interp {
    /// Count `n` steps an operator's own loop did and has already held
    /// against the step limit through its [`LimitProbe`](crate::limits::LimitProbe)
    /// (#1188: `fill`, `flattenpath`), so nothing is checked here. Counted
    /// only while limits are set, as every step is.
    pub(crate) fn charge_probed_steps(&mut self, n: u64) {
        if !self.limits.is_none() {
            self.charge_steps(n);
        }
    }

    /// Whether any limit (steps, time or memory) is set.
    pub(crate) fn limits_set(&self) -> bool {
        !self.limits.is_none()
    }

    /// Heap growth the memory limit still allows, or `None` with no memory
    /// limit: for work that sizes itself to the limit (#1188).
    pub(crate) fn memory_left(&self) -> Option<usize> {
        self.mem_budget().left()
    }

    /// Hand every show and image frame on the stack the limits now in force
    /// (#1188): they keep a snapshot taken when they began, and an embedder
    /// can pause one, change the limits (`set_limits`, `set_memory_base`, a
    /// new program's clock) and resume it.
    fn refresh_frame_probes(&mut self) {
        let probe = self.limit_probe();
        self.gfx.set_group_probe(probe);
        for frame in &mut self.estack {
            match frame {
                Frame::Show(ctx) => ctx.set_limit_probe(probe),
                Frame::Image(ctx) => ctx.probe = probe,
                _ => {}
            }
        }
    }

    /// An error raised while an image frame is on top came from the image's
    /// own step (its recorders' limits, a decode filter), not from its data
    /// procedure, whose frames would be above it: blame the operator that
    /// began the image, not the procedure's last one (#1188).
    #[cold]
    ///
    /// The operator object goes in `$error /command`, as Ghostscript puts
    /// it (#1047), unless an operator in the procedure has already named
    /// itself: then both name that one.
    fn blame_image(&mut self) {
        if self.error_command.is_none()
            && let Some(Frame::Image(ctx)) = self.estack.last()
            && let Some(op) = ctx.op
        {
            self.last_name = Some(crate::name::intern(op.name).id());
            self.error_command = Some(Object::exec(Value::Operator(op)));
        }
    }
}

/// The heap a copied string takes beyond its bytes: the shared cell
/// (`Rc` counts, `RefCell` flag, `Vec` header) `PsString::from_bytes` makes.
const STRING_COPY_OVERHEAD: usize =
    2 * std::mem::size_of::<usize>() + std::mem::size_of::<RefCell<Vec<u8>>>();

/// The operators `execstack` shows for the loop and `stopped` frames, in
/// [`LoopOps`] order. gs shows internal continuations there
/// (`--%repeat_continue--`, `--%stopped_push--`) that have no PostScript
/// name; the operator that made the frame stands in for each (#1468).
const LOOP_OPS: [&str; 6] = ["repeat", "loop", "for", "forall", "pathforall", "stopped"];
type LoopOps = [Object; 6];

/// How many entries `execstack` shows for `frame`, and how many bytes its
/// copy of an executable string's unread text takes (#1468). The one
/// definition of a frame's shape: [`frame_entries`] checks that it wrote
/// exactly this many.
///
/// The frames with no PostScript form show nothing: a show (its glyph
/// procedures and `kshow` procedure run as frames above it, and show), an
/// image (likewise its data procedures), a tint-transform continuation, a
/// pattern's `PaintProc` boundary, the profiler's return marker (it exists
/// only under `--profile`, which must not change what a program sees) and
/// a procedure that has issued its last element, and an executable string
/// with no text left: gs has already removed a string whose last token
/// (with at most the one delimiter that ends it) has been read, so
/// `(countexecstack) cvx exec` counts as the top level, while a string with
/// more after its last token (two spaces, a comment) still shows.
fn frame_shape(frame: &Frame) -> (usize, usize) {
    match frame {
        Frame::Scanner(lx) => match lx.with_unread(<[u8]>::len) {
            None => (1, 0),
            Some(0) => (0, 0),
            Some(n) => (1, n.saturating_add(STRING_COPY_OVERHEAD)),
        },
        Frame::Proc { body, pc } => (usize::from(*pc < body.len()), 0),
        Frame::Repeat { .. } | Frame::Forall { .. } => (3, 0),
        Frame::Loop { .. } => (2, 0),
        Frame::For { .. } | Frame::PathForall { .. } => (5, 0),
        Frame::StopMark => (1, 0),
        Frame::Show(_)
        | Frame::Image(_)
        | Frame::PostOp(_)
        | Frame::Pattern(_)
        | Frame::Form(_)
        | Frame::ProfReturn => (0, 0),
    }
}

/// Hand `put` what `execstack` shows for `frame`, bottom first, in gs
/// 10.07.1's order: a file as itself; an executable string as a new string
/// of its unread text; a procedure as the view of its unexecuted rest; a
/// loop as its control values, its body and the loop operator; `stopped`
/// as the operator. A frame does not keep its procedure's access
/// attributes, so the procedure and array views are read-only (gs gives
/// them the procedure's own, often writable): `execstack` must not hand
/// out write access to a read-only procedure.
fn frame_entries(
    frame: &Frame,
    ops: &LoopOps,
    put: &mut impl FnMut(Object) -> Result<(), PsError>,
) -> Result<(), PsError> {
    let proc = |b: &PsArray| Object::exec(Value::Array(b.clone())).into_readonly();
    // A view of what is left of a sequence a frame walks.
    let rest = |len: usize, at: usize| (at.min(len), len - at.min(len));
    match frame {
        Frame::Scanner(lx) => match lx.file() {
            Some(f) => put(Object::exec(Value::File(f.clone()))),
            None => {
                let text = lx.with_unread(<[u8]>::to_vec).unwrap_or_default();
                if text.is_empty() {
                    return Ok(());
                }
                put(Object::exec(Value::String(PsString::from_bytes(text))))
            }
        },
        Frame::Proc { body, pc } => {
            if *pc >= body.len() {
                return Ok(());
            }
            let (at, len) = rest(body.len(), *pc);
            put(Object::exec(Value::Array(body.interval(at, len)?)).into_readonly())
        }
        Frame::Repeat { body, remaining } => {
            put(Object::int(*remaining))?;
            put(proc(body))?;
            put(ops[0].clone())
        }
        Frame::Loop { body } => {
            put(proc(body))?;
            put(ops[1].clone())
        }
        Frame::For { body, control } => {
            for part in control.parts() {
                put(part)?;
            }
            put(proc(body))?;
            put(ops[2].clone())
        }
        Frame::Forall { body, src } => {
            let source = match src {
                ForallSrc::Array(a, i) => {
                    let (at, len) = rest(a.len(), *i);
                    Object::lit(Value::Array(a.interval(at, len)?)).into_readonly()
                }
                ForallSrc::Str(s, i) => {
                    let (at, len) = rest(s.len(), *i);
                    Object::lit(Value::String(s.interval(at, len)?))
                }
                // gs adds its internal slot index after the body.
                ForallSrc::Pairs(d, _, _) => Object::lit(Value::Dict(d.clone())),
            };
            put(source)?;
            put(proc(body))?;
            put(ops[3].clone())
        }
        // gs shows the four procedures, then its path enumerator, which has
        // no PostScript form.
        Frame::PathForall { procs, .. } => {
            for p in procs.iter() {
                put(p.clone())?;
            }
            put(ops[4].clone())
        }
        // gs: `false 1 --%stopped_push--`, an internal error mask and the
        // continuation.
        Frame::StopMark => put(ops[5].clone()),
        Frame::Show(_)
        | Frame::Image(_)
        | Frame::PostOp(_)
        | Frame::Pattern(_)
        | Frame::Form(_)
        | Frame::ProfReturn => Ok(()),
    }
}

/// `countexecstack`, `execstack` and `dictstack` (#1468).
impl Interp {
    /// The number of entries `execstack` would write, and the bytes its
    /// copies of executable strings take. A step per frame, with the limits
    /// looked at every 1024 frames: a full stack is 10,000 frames.
    pub(crate) fn exec_stack_shape(&mut self) -> Result<(usize, usize), PsError> {
        const POLL_EVERY: usize = 1024;
        let (mut entries, mut bytes) = (0usize, 0usize);
        let frames = self.estack.len();
        for i in 0..frames {
            let (n, b) = frame_shape(&self.estack[i]);
            entries += n;
            bytes = bytes.saturating_add(b);
            if i % POLL_EVERY == POLL_EVERY - 1 {
                self.poll_limits(POLL_EVERY as u64)?;
            }
        }
        self.poll_limits((frames % POLL_EVERY) as u64)?;
        Ok((entries, bytes))
    }

    /// Write the execution stack, bottom first, into the first `entries`
    /// slots of `a` (`entries` from [`exec_stack_shape`](Self::exec_stack_shape),
    /// which `a` has room for). Cannot fail once those checks have passed.
    pub(crate) fn write_exec_stack(&self, a: &PsArray, entries: usize) -> Result<(), PsError> {
        let ops: LoopOps = {
            let system = self.dstack[0].borrow();
            LOOP_OPS.map(|name| system.get(name).unwrap_or_else(|| Object::lit(Value::Null)))
        };
        let mut i = 0;
        for frame in &self.estack {
            let start = i;
            frame_entries(frame, &ops, &mut |o| {
                a.put(i, o)?;
                i += 1;
                Ok(())
            })?;
            debug_assert_eq!(i - start, frame_shape(frame).0, "a frame's shape drifted");
        }
        debug_assert_eq!(i, entries);
        Ok(())
    }

    /// The dictionary stack, bottom first: systemdict, globaldict,
    /// userdict, then what `begin` pushed.
    pub(crate) fn dict_stack(&self) -> &[Rc<RefCell<Dict>>] {
        &self.dstack
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    type WeakDict = (&'static str, std::rc::Weak<RefCell<Dict>>);

    /// Dropping an `Interp` must free its dictionaries (issue #625):
    /// systemdict holds strong `Rc`s to itself and to `userdict`, and a
    /// program can hang more graph off both. `Weak` handles prove it,
    /// rather than reasoning about the cycle: after a plain `drop` none
    /// of them may upgrade. The program touches the places that could
    /// keep a dict alive: user dicts, a restored and a still-open `save`
    /// (journal), a caught error (`$error`, `errordict`), the font
    /// machinery (`FontDirectory`), and `systemdict begin` left open.
    fn weak_dicts_after_program() -> (Interp, Vec<WeakDict>) {
        let mut it = Interp::new();
        it.run_str(
            "userdict /held 3 dict put
             userdict /nested << /a << /b 1 >> >> put
             save userdict /tmp 1 put restore
             save pop userdict /open 2 put
             { 1 0 div } stopped pop
             /Helvetica findfont 12 scalefont setfont 10 10 moveto (hi) show
             systemdict begin
             userdict /held get
             userdict /nested get /a get
             FontDirectory
             errordict
             $error
             statusdict dup /me exch put
             serverdict dup /me exch put
             GlobalFontDirectory dup /me exch put
             1183615869 internaldict dup /me exch put
             statusdict serverdict GlobalFontDirectory 1183615869 internaldict",
        )
        .expect("probe program runs");
        let mut weaks = vec![
            ("systemdict", std::rc::Rc::downgrade(&it.dstack[0])),
            ("globaldict", std::rc::Rc::downgrade(&it.dstack[1])),
            ("userdict", std::rc::Rc::downgrade(&it.dstack[2])),
        ];
        for name in [
            "internaldict",
            "GlobalFontDirectory",
            "serverdict",
            "statusdict",
            "$error",
            "errordict",
            "FontDirectory",
            "nested /a",
            "held",
        ] {
            match it.pop().expect("dict on the operand stack").value {
                Value::Dict(d) => weaks.push((name, std::rc::Rc::downgrade(&d))),
                _ => panic!("{name}: expected a dict on the operand stack"),
            }
        }
        (it, weaks)
    }

    #[test]
    fn dropping_an_interp_frees_its_dictionaries() {
        for _ in 0..20 {
            let (interp, weaks) = weak_dicts_after_program();
            assert!(
                weaks.iter().all(|(_, w)| w.upgrade().is_some()),
                "dicts must stay alive while the Interp does"
            );
            drop(interp);
            for (name, w) in &weaks {
                assert!(w.upgrade().is_none(), "{name} leaked past the Interp");
            }
        }
    }

    /// Freeing the graph must not recurse once per nesting level: a
    /// program can nest as deep as it likes, and a library user's thread
    /// (this test's is 2 MB) would otherwise abort in `drop` (Codex review
    /// of #625). 100000 levels of dict, of array, and of both alternating,
    /// chains in userdict, left on the operand stack, left open by `begin`,
    /// registered with `defineresource`, and held only by the save journal
    /// (a `save` then an overwrite).
    #[test]
    fn dropping_an_interp_with_deeply_nested_dicts_does_not_overflow_the_stack() {
        let mut it = Interp::new();
        it.run_str(
            "0 1 1 100000 { pop 1 dict dup /n 4 -1 roll put } for userdict /dicts 3 -1 roll put
             0 1 1 100000 { pop 1 array dup 0 4 -1 roll put } for userdict /arrays 3 -1 roll put
             0 1 1 100000 { pop 1 dict dup /n 4 -1 roll put 1 array dup 0 4 -1 roll put } for
             userdict /mixed 3 -1 roll put
             0 1 1 100000 { pop 1 dict dup /n 4 -1 roll put } for
             /deep userdict /dicts get /Generic defineresource pop
             userdict /dicts get begin
             0 1 1 100000 { pop 1 dict dup /n 4 -1 roll put } for
             save pop userdict /arrays 0 put userdict /kept 3 -1 roll put",
        )
        .expect("build the chains");
        drop(it);
    }

    /// The same guard covers a chain freed mid-run (issue #631): no
    /// `Interp` drop is involved, only `undef` releasing the last reference.
    #[test]
    fn freeing_a_deeply_nested_dict_chain_mid_run_does_not_overflow_the_stack() {
        let mut it = Interp::new();
        it.run_str(
            "0 1 1 100000 { pop 1 dict dup /n 4 -1 roll put } for userdict /deep 3 -1 roll put
             userdict /deep undef",
        )
        .expect("build and free the chain");
    }

    /// A caller that popped `userdict` and still holds a borrow of it can
    /// drop the `Interp` without a panic (Codex review of #625).
    #[test]
    fn dropping_an_interp_whose_userdict_is_borrowed_does_not_panic() {
        let mut it = Interp::new();
        it.run_str("userdict").expect("push userdict");
        let Value::Dict(user) = it.pop().expect("userdict").value else {
            panic!("userdict is a dict");
        };
        let guard = user.borrow();
        drop(it);
        drop(guard);
    }

    /// A chain can also run through gstates, each holding the current
    /// font's dictionary: font -> /prev gstate -> font -> ... (Codex review
    /// of #625).
    #[test]
    fn dropping_an_interp_with_a_chain_through_gstates_does_not_overflow_the_stack() {
        let mut it = Interp::new();
        it.run_str(
            "/Helvetica findfont 12 scalefont setfont
             1 1 100000 { pop
               currentfont dup length 2 add dict copy
               gstate 1 index /prev 3 -1 roll put
               setfont
             } for
             userdict /last currentfont put
             /Helvetica findfont setfont",
        )
        .expect("build the chain");
        drop(it);
    }

    /// The same through a gstate's colour space: `Separation` keeps its
    /// tint transform and the operand (Codex review of #625). The chain is
    /// in the tint transform: a colorant must be a name or a string (#1639).
    #[test]
    fn dropping_an_interp_with_a_chain_through_a_colour_space_does_not_overflow_the_stack() {
        let mut it = Interp::new();
        it.run_str(
            "userdict /chain 1 dict put
             1 1 100000 { pop
               [/Separation /Foo /DeviceGray
                 [ /pop cvx 0 userdict /chain get /pop cvx ] cvx] setcolorspace
               userdict /chain 1 dict dup /g gstate put put
             } for
             /DeviceGray setcolorspace",
        )
        .expect("build the chain");
        drop(it);
    }

    #[test]
    fn dropping_an_interp_with_no_program_frees_both_permanent_dicts() {
        let interp = Interp::new();
        let (system, global, user) = (
            std::rc::Rc::downgrade(&interp.dstack[0]),
            std::rc::Rc::downgrade(&interp.dstack[1]),
            std::rc::Rc::downgrade(&interp.dstack[2]),
        );
        drop(interp);
        assert!(system.upgrade().is_none(), "systemdict must be freed");
        assert!(global.upgrade().is_none(), "globaldict must be freed");
        assert!(user.upgrade().is_none(), "userdict must be freed");
    }

    #[test]
    fn procedure_is_deferred_and_calls_work_via_names() {
        let mut it = Interp::new();
        it.run_str("{2 mul}").expect("scan proc");
        assert_eq!(it.operand_stack().len(), 1);
        let proc = it.pop().expect("proc on stack");
        assert_eq!(proc.repr(), "{2 mul}");

        it.define("double", proc);
        it.run_str("5 double double").expect("call proc");
        assert_eq!(it.pop().expect("result").repr(), "20");
    }

    #[test]
    fn name_resolution_cycles_are_limitcheck() {
        let mut it = Interp::new();
        it.define("a", Object::exec(Value::Name("b".into())));
        it.define("b", Object::exec(Value::Name("a".into())));
        assert_eq!(it.run_str("a"), Err(PsError::Limitcheck));
    }

    #[test]
    fn deep_brace_nesting_is_limitcheck_not_stack_overflow() {
        let src = "{".repeat(2000);
        let mut it = Interp::new();
        assert_eq!(it.run_str(&src), Err(PsError::Limitcheck));
    }

    #[test]
    fn literal_name_pushes_itself() {
        let mut it = Interp::new();
        it.run_str("/foo").expect("literal name");
        assert_eq!(it.pop().expect("name").repr(), "/foo");
    }

    fn stack_reprs(it: &Interp) -> Vec<String> {
        it.operand_stack().iter().map(Object::repr).collect()
    }

    /// Pops twelve operands (past the ledger's slots), pushes and pops a
    /// value of its own, then fails.
    fn pop_twelve_then_fail(it: &mut Interp) -> Result<(), PsError> {
        for _ in 0..12 {
            it.pop()?;
        }
        it.push(Object::int(-1));
        it.pop()?;
        it.push(Object::int(-2));
        Err(PsError::Rangecheck)
    }

    #[test]
    fn shorten_name_cuts_at_a_character_boundary() {
        assert_eq!(shorten_name("short"), "short");
        let exact = "a".repeat(TRACE_NAME_BYTES);
        assert_eq!(shorten_name(&exact), exact);
        // 255 ASCII bytes then a two-byte character straddling the cut.
        let long = format!("{}é tail", "a".repeat(TRACE_NAME_BYTES - 1));
        let cut = shorten_name(&long);
        assert_eq!(cut, format!("{}...", "a".repeat(TRACE_NAME_BYTES - 1)));
    }

    /// The operand ledger (#1047) puts back operands past its fixed slots
    /// too, of every kind, in order, and drops what the operator pushed.
    #[test]
    fn a_failed_operator_gives_back_more_operands_than_the_ledger_slots() {
        let mut it = Interp::new();
        it.run_str("0 1 2.5 (s) /n [7] true null 8 9 10 11 12")
            .expect("operands");
        let before = stack_reprs(&it);
        let done = it.run_op(pop_twelve_then_fail, "t");
        assert!(matches!(done, Err(PsError::Rangecheck)));
        assert_eq!(stack_reprs(&it), before);
        assert_eq!((it.op_saved, it.op_objs.len(), it.op_low), (0, 0, 0));
    }

    /// An operator run from inside another (`exec` of an operator object)
    /// gives back its own operands; the outer one's are spent.
    #[test]
    fn an_operator_run_by_exec_gives_back_only_its_own_operands() {
        let mut it = Interp::new();
        it.run_str("77 { 1 (a) /add load exec } stopped")
            .expect("program");
        assert_eq!(stack_reprs(&it), ["77", "1", "(a)", "true"]);
        assert_eq!((it.op_saved, it.op_low), (0, 0));
    }

    /// Outside an operator a pop records nothing (a host calling `pop`).
    #[test]
    fn a_pop_outside_an_operator_records_nothing() {
        let mut it = Interp::new();
        it.run_str("1 (a) [2]").expect("operands");
        for _ in 0..3 {
            it.pop().expect("operand");
        }
        assert_eq!((it.op_saved, it.op_objs.len()), (0, 0));
    }

    #[test]
    fn error_report_names_the_line_the_error_happened_on() {
        let mut it = Interp::new();
        // A trailing newline is the case that catches an off-by-one: the
        // token `div` finishes and consumes that newline as its
        // delimiter (see lexer.rs's `eat_token_delimiter`) before `div`
        // actually runs and fails, so a naive "read the file's current
        // line" would report line 2 for an error that happened on line 1.
        let err = it.run_str("1 0 div\n").unwrap_err();
        let report = it.error_report(&err);
        assert!(report.contains("Line: 1"), "report: {report}");
    }

    #[test]
    fn error_report_line_advances_across_newlines() {
        let mut it = Interp::new();
        let err = it.run_str("1 1 add pop\n1 0 div\n").unwrap_err();
        let report = it.error_report(&err);
        assert!(report.contains("Line: 2"), "report: {report}");
    }

    /// A named program run again and again leaves dead bodies behind: their
    /// entries are swept, so the position table stays as big as what is live
    /// (#1405), and an unnamed program's are forgotten with it.
    #[test]
    fn the_position_table_sweeps_dead_bodies_and_forgets_unnamed_programs() {
        let mut it = Interp::new();
        it.set_main_file_name(Some("lib.ps"));
        let src = "/a { 1 pop } def\n/b {\n 2 pop } def\n".repeat(10);
        for _ in 0..4000 {
            it.run_str(&src).expect("runs");
        }
        // 80,000 bodies were scanned; a handful are alive.
        let held = it.source_lines.borrow().len();
        assert!(held <= (1 << 14) + 40, "{held} entries held");
        assert_eq!(it.source_lines.borrow().source_count(), 1);
        // An unnamed program's bodies end with it.
        it.set_main_file_name(None);
        it.run_str("/c { 1 pop } def").expect("runs");
        let with_c = it.source_lines.borrow().len();
        it.run_str("1 pop").expect("runs");
        assert_eq!(it.source_lines.borrow().len(), with_c - 1);
    }

    #[test]
    fn error_report_line_stays_with_the_main_program_across_a_string() {
        let mut it = Interp::new();
        // "exec" is the last token scanned directly from the main
        // program (line 2); the executable string's own "div" isn't
        // main-program source and must not overwrite that with a
        // spurious line of its own (it would always be line 1).
        let err = it.run_str("42 pop\n(1 0 div) cvx exec").unwrap_err();
        let report = it.error_report(&err);
        assert!(report.contains("Line: 2"), "report: {report}");
    }

    #[test]
    fn error_report_lines_a_syntax_error_correctly() {
        // Regression test (Codex review, PR #59): a scan/syntax error
        // propagates out of next_item via `?` before any Action ever
        // runs, so the old Yield-only line sync never saw it — the
        // report kept whatever line the previous good token was on.
        // "1 pop" is line 1; the stray ')' that has no matching '(' is
        // on line 2.
        let mut it = Interp::new();
        let err = it.run_str("1 pop\n)").unwrap_err();
        let report = it.error_report(&err);
        assert!(report.contains("Line: 2"), "report: {report}");
    }

    #[test]
    fn error_report_counts_lone_cr_as_a_line_ending() {
        // Regression test (Codex review, PR #59): the file-level line
        // counter only advanced on '\n', missing old-Mac-style
        // lone-CR line endings (PostScript accepts CR, LF, and CRLF).
        let mut it = Interp::new();
        let err = it.run_str("1 pop\r1 0 div\r").unwrap_err();
        let report = it.error_report(&err);
        assert!(report.contains("Line: 2"), "report: {report}");
    }

    #[test]
    fn error_report_counts_a_crlf_pair_as_one_line_ending() {
        let mut it = Interp::new();
        let err = it.run_str("1 pop\r\n1 0 div\r\n").unwrap_err();
        let report = it.error_report(&err);
        assert!(report.contains("Line: 2"), "report: {report}");
    }

    #[test]
    fn error_report_lines_a_malformed_first_token() {
        // Same gap, worst case: the very first token is malformed, so
        // there's no earlier successfully-scanned token to fall back
        // on at all.
        let mut it = Interp::new();
        let err = it.run_str(")").unwrap_err();
        let report = it.error_report(&err);
        assert!(report.contains("Line: 1"), "report: {report}");
    }

    /// The eexec cipher (Type 1 spec, C1) — the inverse of
    /// `crate::file`'s decoder, duplicated here (as `tests/type1.rs`
    /// already does) rather than shared, since it's ten lines and this
    /// is the only other place that needs to construct an encrypted
    /// stream rather than decode one.
    fn eexec_encrypt(plain: &[u8]) -> Vec<u8> {
        let mut r: u16 = 55665;
        b"XXXX"
            .iter()
            .chain(plain)
            .map(|&p| {
                let c = p ^ (r >> 8) as u8;
                r = (u16::from(c).wrapping_add(r))
                    .wrapping_mul(52845)
                    .wrapping_add(22719);
                c
            })
            .collect()
    }

    #[test]
    fn an_error_inside_eexec_does_not_leave_a_phantom_dict_stack_entry() {
        // Regression test (Codex review round 4, PR #59): begin_eexec
        // pushes systemdict for the encrypted stream's duration,
        // popped when the scanner exhausts normally
        // (Action::PopScannerAndDict) -- but unwind_all (what runs on
        // an unhandled error or quit) used to drop the scanner frame
        // without the matching dict-stack pop, leaving systemdict
        // pushed a second time. Nothing about that is visible from
        // outside the crate except dict_stack_len(), which issue #17's
        // lint mode is now the first real consumer of -- it used to
        // misreport this as a "missing end" dict-leak.
        let mut it = Interp::new();
        let encrypted = eexec_encrypt(b"1 0 div");
        let mut src = b"currentfile eexec ".to_vec();
        src.extend(encrypted);
        it.run_source(&src).expect_err("1 0 div still errors");
        assert_eq!(
            it.dict_stack_len(),
            PERMANENT_DICTS,
            "the permanent dicts only -- eexec's push must not survive an aborted run"
        );
    }

    #[test]
    fn a_caught_stop_inside_eexec_does_not_leave_a_phantom_dict_stack_entry() {
        // Regression test (Codex review round 5, PR #59): round 4 only
        // fixed unwind_all (the abort path); `stop` inside an eexec
        // stream -- or an error caught by an *enclosing* `stopped` --
        // unwinds via do_stop instead, which had the identical gap.
        // Worse than the abort case: execution continues afterward, so
        // a leftover systemdict push doesn't just mislead a diagnostic,
        // it silently redirects the next `def`.
        let mut it = Interp::new();
        // Two things this can't be built from: a `{...}` procedure
        // literal (parsed as an ordinary token stream up front, before
        // `eexec` ever runs, so the raw encrypted bytes would be
        // (mis)scanned as literal source) or an executable *string*
        // (`currentfile` explicitly skips non-file scanners per the
        // PLRM, so it would resolve to whatever real file happens to be
        // running further down the stack instead of this one). A `Value
        // ::File` pushed and executed directly — what `run` builds
        // internally — is a real file frame, so `currentfile` inside it
        // resolves to itself, same as a `run`-loaded program would see.
        //
        // A trailing "\n" in the plaintext, not just "stop": the scanner
        // peeks one byte past a token to consume its delimiter
        // (`eat_token_delimiter`) *before* the token is even returned
        // for execution, so without real plaintext there to satisfy
        // that peek it decodes whatever raw byte follows next using the
        // ongoing cipher stream — garbage, not this test's concern.
        // Real Type 1 fonts avoid this the same way, via trailing zero
        // padding after the encrypted section.
        let encrypted = eexec_encrypt(b"stop\n");
        let mut inner = b"currentfile eexec ".to_vec();
        inner.extend(encrypted);
        it.push(Object::exec(Value::File(crate::file::PsFile::from_bytes(
            inner,
        ))));
        it.run_str("stopped pop /probe 1 def")
            .expect("stopped catches it; overall run succeeds");
        assert_eq!(
            it.dict_stack_len(),
            PERMANENT_DICTS,
            "the permanent dicts only -- eexec's push must not survive a caught stop"
        );
        assert_eq!(
            it.load("probe").expect("defined").repr(),
            "1",
            "def after the stopped block must land in userdict, not a phantom systemdict"
        );
    }

    #[test]
    fn a_program_owned_dict_left_open_by_eexec_survives_the_cleanup() {
        // Regression test (Codex review round 6, PR #59): round 5's fix
        // popped whatever was on top of the dict stack unconditionally,
        // assuming it must be eexec's injected systemdict copy — but
        // PostScript inside the encrypted stream can `end` that copy
        // itself and `begin` a dict of its own (a real Type 1 font's
        // `currentdict end ... Private begin` does exactly this) before
        // stopping. That program-owned dict must not be popped out from
        // under it just because *a* pop_systemdict scanner unwound —
        // only the exact dict `begin_eexec` pushed, by identity, should
        // ever be removed here.
        let mut it = Interp::new();
        let encrypted = eexec_encrypt(b"end 10 dict begin stop\n");
        let mut inner = b"currentfile eexec ".to_vec();
        inner.extend(encrypted);
        it.push(Object::exec(Value::File(crate::file::PsFile::from_bytes(
            inner,
        ))));
        it.run_str("stopped pop")
            .expect("stopped catches it; overall run succeeds");
        assert_eq!(
            it.dict_stack_len(),
            PERMANENT_DICTS + 1,
            "the permanent dicts + the program's own still-open dict, per the PLRM's \
             stopped-doesn't-restore-the-dict-stack rule -- not eexec's copy, which the \
             program's own `end` already removed, and not popped again by cleanup"
        );
    }

    #[test]
    fn eexec_completing_normally_pops_its_injected_dict_by_identity_not_position() {
        // Follow-up to round 6: that fix only landed in
        // cleanup_unwound_frame, the abort/stop path. The far more
        // common path -- an eexec stream simply running out of bytes
        // and completing normally -- goes through
        // Action::PopScannerAndDict instead, which still had the
        // original unconditional "pop whatever's on top" logic. A real
        // Type 1 font's `currentdict end ... Private begin` before
        // falling off the end of its encrypted section would lose its
        // own dict on the single most common eexec path of all.
        // Action::PopScannerAndDict now delegates to
        // cleanup_unwound_frame so both paths share one identity check.
        let mut it = Interp::new();
        let encrypted = eexec_encrypt(b"end 10 dict begin\n");
        let mut src = b"currentfile eexec ".to_vec();
        src.extend(encrypted);
        it.run_source(&src)
            .expect("plain completion, nothing errors");
        assert_eq!(
            it.dict_stack_len(),
            PERMANENT_DICTS + 1,
            "the permanent dicts + the program's own dict left open across eexec's natural \
             end -- not eexec's injected copy, which the program's own `end` already removed"
        );
    }

    // --- #323: procedure fetch without a clone, def without re-intern ---

    fn run_top(src: &str) -> String {
        let mut it = Interp::new();
        it.run_str(src).expect("runs");
        it.pop().expect("a result").repr()
    }

    #[test]
    fn put_into_a_running_procedure_is_seen_by_the_same_run() {
        // Element 10 (`sub`) is replaced by `add` before the fetch
        // reaches it, so the running procedure sees the new element.
        let src = "/p { /p load 10 {add} bind 0 get put 10 3 sub } def p";
        assert_eq!(run_top(src), "13");
        assert_eq!(run_top(&format!("{src} pop p")), "13");
    }

    #[test]
    fn a_procedure_executes_itself_recursively() {
        assert_eq!(run_top("/f { dup 0 gt { 1 sub f } if } def 5 f"), "0");
        assert_eq!(
            run_top("/q { dup 0 gt { 1 sub /q load exec } if } def 7 q"),
            "0"
        );
    }

    #[test]
    fn def_inside_save_is_rolled_back_by_restore() {
        assert_eq!(run_top("/x 1 def save /x 2 def x exch restore x add"), "3");
        assert_eq!(run_top("(k) 5 def k /k load add"), "10");
    }

    #[test]
    fn undefined_name_inside_a_procedure_is_reported_by_name() {
        let mut it = Interp::new();
        let err = it.run_str("/p { 1 nosuchname } def p").unwrap_err();
        assert_eq!(err, PsError::Undefined("nosuchname".to_string()));
        let report = it.error_report(&err);
        assert!(report.contains("OffendingCommand: nosuchname"), "{report}");
    }
    /// The clip masks of open forms (#1271): a page is at most 8000 pixels a
    /// side, so the first four forms are never refused for them, and the
    /// pixel bound is for a form that goes on nesting.
    #[test]
    fn nested_forms_are_held_to_the_pixel_bound_only_past_the_floor() {
        let biggest = 8_000 * 8_000;
        for open in 1..=FORM_NESTING_FLOOR {
            assert!(!Interp::nested_forms_too_big(open, biggest), "{open}");
        }
        assert!(Interp::nested_forms_too_big(
            FORM_NESTING_FLOOR + 1,
            biggest
        ));
        // 600 dpi letter, 33.7 MP: four levels are under the 134 MP bound
        // and a fifth is over it.
        assert!(!Interp::nested_forms_too_big(4, 5_100 * 6_600));
        assert!(Interp::nested_forms_too_big(5, 5_100 * 6_600));
        // 72 dpi: every depth up to the cap fits.
        assert!(!Interp::nested_forms_too_big(MAX_FORM_DEPTH, 612 * 792));
    }

    /// The deadline a limit hands to the loops inside one operator is far
    /// off for a huge `max_time`, not already past (#1661): `as_millis`
    /// cast to `i64` wrapped it to nothing.
    #[test]
    fn a_huge_max_time_puts_the_probe_deadline_beyond_reach() {
        use std::time::Duration;
        let year_ns = 365 * 24 * 3600 * 1_000_000_000_u64;
        for (what, time) in [
            ("Duration::MAX", Duration::MAX),
            ("u64::MAX ms", Duration::from_millis(u64::MAX)),
            ("u64::MAX s", Duration::from_secs(u64::MAX)),
            (
                "i64::MAX + 1 ms",
                Duration::from_millis(i64::MAX as u64 + 1),
            ),
            ("a century", Duration::from_secs(100 * 365 * 24 * 3600)),
        ] {
            let mut it = Interp::new();
            it.set_limits(crate::Limits::none().with_max_time(time))
                .unwrap();
            let deadline = it
                .limit_probe()
                .deadline_ns
                .unwrap_or_else(|| panic!("{what}: no deadline"));
            assert!(deadline > year_ns, "{what}: deadline {deadline} ns");
            assert!(it.limit_probe().check(0).is_ok(), "{what}: already past");
        }
        // A short limit still gives a near deadline.
        let mut it = Interp::new();
        it.set_limits(crate::Limits::none().with_max_time(Duration::from_millis(50)))
            .unwrap();
        let near = crate::clock::Clock::mono_ns() + 10 * 1_000_000_000;
        assert!(it.limit_probe().deadline_ns.unwrap() < near);
    }
}
