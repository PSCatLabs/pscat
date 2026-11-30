//! What #1477 left unchecked under `--max-memory`, `--max-steps` and the
//! clock (#1505): the first fill's coverage mask in a tile's cell, the
//! coverage mask every first fill makes on a page, the stencil's version of
//! it for `imagemask` with a pattern, and the recoloured copy of an
//! uncoloured pattern's period. Each is asked of the limits before it is
//! made, and a refusal leaves the page, the SVG, the PDF and the operands as
//! they were.
//!
//! The cap counts the whole process's heap, so this binary has one test and
//! nothing else allocates alongside it (the shape of
//! `pattern_use_image_memory.rs`).

use pscat::{Interp, Limits, PsError};

use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The tracking allocator, plus the highest live byte count seen since
/// `peak_growth` last reset it, noted by every allocation itself.
struct Peak;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// Allocations of exactly the operand copy's size (256 operands),
/// counted so a test can tell whether one was made.
static COPIES: AtomicUsize = AtomicUsize::new(0);
const COPY_BYTES: usize = 256 * std::mem::size_of::<pscat::Object>();

fn grew(n: usize) {
    if n == COPY_BYTES {
        COPIES.fetch_add(1, Relaxed);
    }
    let live = LIVE.fetch_add(n, Relaxed) + n;
    PEAK.fetch_max(live, Relaxed);
}

unsafe impl GlobalAlloc for Peak {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        grew(l.size());
        unsafe { pscat::TrackingAllocator.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        grew(l.size());
        unsafe { pscat::TrackingAllocator.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        unsafe { pscat::TrackingAllocator.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        LIVE.fetch_sub(l.size(), Relaxed);
        grew(new);
        unsafe { pscat::TrackingAllocator.realloc(p, l, new) }
    }
}

#[global_allocator]
static ALLOC: Peak = Peak;

const MIB: usize = 1 << 20;

/// Run `f` and report the most the heap grew past where it started, as every
/// allocation saw it.
fn peak_growth<R>(f: impl FnOnce() -> R) -> (usize, R) {
    let base = LIVE.load(Relaxed);
    PEAK.store(base, Relaxed);
    let r = f();
    (PEAK.load(Relaxed).saturating_sub(base), r)
}

/// What went wrong so far. The checks below are soft, so one run shows
/// every one that fails, not the first.
static FAILED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            FAILED.lock().unwrap().push(format!($($msg)+));
        }
    };
}

macro_rules! check_eq {
    ($left:expr, $right:expr, $($msg:tt)+) => {
        let (left, right) = (&$left, &$right);
        if left != right {
            FAILED
                .lock()
                .unwrap()
                .push(format!("{}: {left:?} is not {right:?}", format!($($msg)+)));
        }
    };
}

/// What a run left.
struct Ran {
    peak: usize,
    r: Result<(), PsError>,
    steps: u64,
    /// The error report when the run stopped, else empty.
    report: String,
    svg: String,
    pdf: Vec<u8>,
    px: Vec<u8>,
    depth: usize,
}

/// `setup` runs with no limit (it is not measured), then `prog` runs under
/// `limits`, on a `page` pt square page recording SVG and PDF.
fn run(page: u32, setup: &str, prog: &str, limits: Limits) -> Ran {
    let mut it = Interp::with_page(page, page).expect("page");
    it.gfx_mut().enable_svg();
    it.gfx_mut().enable_pdf();
    it.run_source(setup.as_bytes()).expect("setup");
    it.set_limits(limits).expect("the allocator is installed");
    let (peak, r) = peak_growth(|| it.run_source(prog.as_bytes()));
    // Every run here is under a limit, so every run counts steps: a charge
    // that is missing shows in the step tests; a count of zero here would
    // mean the limits were not looking.
    if format!("{limits:?}") != format!("{:?}", Limits::none()) {
        check!(it.steps_used() > 0, "steps are counted under a limit");
    }
    let report = r
        .as_ref()
        .err()
        .map(|e| it.error_report(e))
        .unwrap_or_default();
    Ran {
        peak,
        r,
        steps: it.steps_used(),
        report,
        svg: it.gfx().svg_pages().expect("svg on").concat(),
        pdf: it.gfx().pdf_document().unwrap_or_default(),
        px: it.gfx().pixmap.data().to_vec(),
        depth: it.operand_stack().len(),
    }
}

fn capped(cap: usize) -> Limits {
    Limits::none().with_max_memory(cap)
}

/// The definition of a tile of `cell` pt (a PaintProc of `body`), step
/// `step`, as `/tile`.
fn tile_def(paint_type: u32, cell: u32, step: u32, body: &str) -> String {
    format!(
        "<< /PatternType 1 /PaintType {paint_type} /TilingType 1 /BBox [0 0 {cell} {cell}] \
         /XStep {step} /YStep {step} /PaintProc {{ pop {body} }} >> matrix makepattern \
         /tile exch def "
    )
}

/// [`tile_def`] and a mark that uses it.
fn tile(paint_type: u32, cell: u32, step: u32, body: &str, mark: &str) -> String {
    format!("{}{mark}", tile_def(paint_type, cell, step, body))
}

/// Every refusal below must be a clean one: the page, the SVG and the PDF as
/// they were, and the operands the refused operator found still there.
fn assert_as_it_was(ran: &Ran, quiet: &Ran, what: &str, operands: usize) {
    check!(ran.svg == quiet.svg, "{what}: the SVG is as it was");
    check!(ran.pdf == quiet.pdf, "{what}: the PDF is as it was");
    check!(ran.px == quiet.px, "{what}: the page is as it was");
    check_eq!(ran.depth, operands, "{what}: the operands the call found");
}

#[test]
fn what_a_tile_and_a_fill_make_answers_to_the_limits() {
    assert!(pscat::memtrack::installed());
    let margin = MIB / 2;

    // The helper sees a copy made and freed at once, which a sampler on a
    // timer can miss.
    let (peak, ()) = peak_growth(|| drop(std::hint::black_box(vec![1u8; 8 * MIB])));
    check!(peak >= 8 * MIB, "the peak saw an 8 MiB copy: {peak}");

    // 1. The first fill's coverage mask in a tile's cell. A 2000 x 2000 cell
    // (step 16) holds its capture canvas (16 MiB), the clip mask (4 MiB) and
    // the first fill's coverage mask (4 MiB): 24 MiB, which a 32 MiB cap
    // holds, leaving 8 MiB. A PaintProc that takes 12 MB for itself before
    // its first fill must be refused where it asks, not after the mask took
    // the room it was counting on.
    let greedy = tile(
        1,
        2000,
        16,
        "12000000 string /big exch def 0 0 1 1 rectfill",
        "tile setpattern 0 0 100 100 rectfill",
    );
    let polite = tile(
        1,
        2000,
        16,
        "0 0 1 1 rectfill",
        "tile setpattern 0 0 100 100 rectfill",
    );
    // Warm up, so the names and tables a first run makes are not in a peak.
    for prog in [&greedy, &polite] {
        check_eq!(run(1000, "", prog, Limits::none()).r, Ok(()), "with room");
    }
    let ran = run(1000, "", &polite, capped(32 * MIB));
    check_eq!(ran.r, Ok(()), "the cell fits a 32 MiB cap");
    let ran = run(1000, "", &greedy, capped(32 * MIB));
    check_eq!(ran.r, Err(PsError::MemoryExceeded), "12 MB more does not");
    // Refused where the PaintProc asks for it: the mask's room is held, not
    // left for the fill to find gone.
    check!(
        ran.report.contains("OffendingCommand: string"),
        "refused at the string, not at the fill: {}",
        ran.report
    );
    check!(
        ran.peak <= 32 * MIB + margin,
        "the heap grew {:.2} MiB past its start under a 32 MiB cap",
        ran.peak as f64 / MIB as f64
    );

    // 2. The coverage mask the first fill on a page makes is a byte a pixel,
    // asked of the cap before it is made. A 4000 x 4000 page's is 16 MB; a
    // refused fill leaves the page, the SVG and the PDF as they were.
    let triangle = "newpath 0 0 moveto 100 0 lineto 100 100 lineto closepath fill";
    let quiet = run(4000, "", "", Limits::none());
    let painted = run(4000, "", triangle, Limits::none());
    check_eq!(painted.r, Ok(()), "the run");
    check!(painted.px != quiet.px, "the fill paints");
    let ran = run(4000, "", triangle, capped(12 * MIB));
    check_eq!(
        ran.r,
        Err(PsError::MemoryExceeded),
        "a 16 MB mask is not in 12 MiB"
    );
    check!(
        ran.peak <= 12 * MIB + margin,
        "the heap grew {:.2} MiB past its start under a 12 MiB cap",
        ran.peak as f64 / MIB as f64
    );
    assert_as_it_was(&ran, &quiet, "fill", 0);
    check_eq!(
        run(4000, "", triangle, capped(20 * MIB)).r,
        Ok(()),
        "it fits when there is room"
    );

    // 3. `imagemask` with a pattern makes the same mask for its stencil. The
    // SVG and PDF recorders take the stencil before the raster is painted, so
    // a refusal has to come before they do: a check made when the mask is
    // made would leave the mark in both and out of the page. (The tile is
    // made, and the mask is not, by a stroke in the setup.)
    let setup = format!(
        "{} tile setpattern 0 0 moveto 1 1 lineto stroke",
        tile_def(1, 4, 4, "0 0 1 1 rectfill")
    );
    let stencil = "gsave 100 100 scale 8 8 true [8 0 0 -8 0 8] {<ff00ff00ff00ff00>} imagemask \
         grestore";
    let quiet = run(4000, &setup, "", Limits::none());
    let painted = run(4000, &setup, stencil, Limits::none());
    check_eq!(painted.r, Ok(()), "the run");
    check!(painted.px != quiet.px, "the stencil paints");
    check!(painted.svg != quiet.svg, "the stencil is recorded");
    let ran = run(4000, &setup, stencil, capped(12 * MIB));
    check_eq!(
        ran.r,
        Err(PsError::MemoryExceeded),
        "a 16 MB mask is not in 12 MiB"
    );
    check!(
        ran.peak <= 12 * MIB + margin,
        "the heap grew {:.2} MiB past its start under a 12 MiB cap",
        ran.peak as f64 / MIB as f64
    );
    // An image's operands are taken when its frame starts, as they are for
    // every limit that stops one (a shading layer's, a data source's).
    assert_as_it_was(&ran, &quiet, "imagemask", 0);

    // 4. An uncoloured pattern paints from a recoloured copy of its period,
    // made at the first mark in each colour: a step of 3000 pt makes a
    // 3000 x 3000 period (36 MB). The setup's stroke made the copy in grey;
    // the mark in blue makes another, 34.3 MiB, which a smaller cap refuses.
    let setup = format!(
        "{} [/Pattern /DeviceRGB] setcolorspace 0.9 0.9 0.9 tile setcolor \
         0 0 moveto 1 1 lineto stroke",
        tile_def(2, 100, 3000, "0 0 50 50 rectfill")
    );
    let blue = "0.2 0.4 0.8 tile setcolor 0 0 100 100 rectfill";
    let quiet = run(1000, &setup, "", Limits::none());
    let made = run(1000, &setup, blue, Limits::none());
    check_eq!(made.r, Ok(()), "the run");
    check!(made.px != quiet.px, "the pattern paints");
    let (mut refused, mut fitted) = (0, 0);
    for cap_mib in (12..=44).step_by(4) {
        let cap = cap_mib * MIB;
        let ran = run(1000, &setup, blue, capped(cap));
        check!(
            ran.peak <= cap + margin,
            "cap {cap_mib} MiB: the heap grew {:.2} MiB past its start",
            ran.peak as f64 / MIB as f64
        );
        match ran.r {
            Ok(()) => {
                fitted += 1;
                check!(ran.px == made.px, "cap {cap_mib} MiB: paints as it does");
            }
            Err(PsError::MemoryExceeded) => {
                refused += 1;
                // The operands of `rectfill`.
                assert_as_it_was(&ran, &quiet, &format!("cap {cap_mib} MiB"), 4);
            }
            Err(e) => check!(false, "cap {cap_mib} MiB: {e:?}"),
        }
    }
    check!(
        refused > 0 && fitted > 0,
        "the ladder crosses the copy's size"
    );

    // 5. The copy is work, a step per KiB of its pixels, charged to the mark
    // and held to the step limit before it is made.
    let coloured_setup = format!(
        "{} tile setpattern 0 0 moveto 1 1 lineto stroke",
        tile_def(1, 100, 3000, "0 0 50 50 rectfill")
    );
    let big = Limits::none().with_max_steps(1 << 40);
    let plain = run(1000, &coloured_setup, "0 0 100 100 rectfill", big);
    let tinted = run(1000, &setup, blue, big);
    check!(plain.steps > 0, "steps are counted under a limit");
    let copy = 3000 * 3000 / 1024;
    check!(
        tinted.steps >= plain.steps + copy * 9 / 10,
        "the copy costs its pixels: {} steps against {} for a coloured one",
        tinted.steps,
        plain.steps
    );
    let ran = run(
        1000,
        &setup,
        blue,
        Limits::none().with_max_steps(plain.steps + copy / 2),
    );
    check_eq!(
        ran.r,
        Err(PsError::StepsExceeded),
        "a budget between refuses it"
    );
    assert_as_it_was(&ran, &quiet, "steps", 4);
    // Refused before the copy is made, not after: no 34 MiB copy in the heap.
    check!(
        ran.peak < 4 * MIB,
        "the copy was made before the steps refused it: {:.2} MiB",
        ran.peak as f64 / MIB as f64
    );
    // The copy's work and the mark's own are one budget: the fewest steps
    // that finish a fill, a stroke or a stencil of a path of 20000 segments or
    // a 128 x 128 image, and one fewer stops it before it paints, though the
    // copy alone would fit (it was asked for its own steps first).
    let walk = "newpath 0 0 moveto 1 1 20000 { dup 37 mul 997 mod exch 53 mul 991 mod lineto } for";
    let marks = [
        ("fill", format!("0.2 0.4 0.8 tile setcolor {walk} fill")),
        ("stroke", format!("0.2 0.4 0.8 tile setcolor {walk} stroke")),
        (
            "imagemask",
            "0.2 0.4 0.8 tile setcolor gsave 1000 1000 scale 128 128 false \
             [128 0 0 -128 0 128] { 2048 string } imagemask grestore"
                .to_string(),
        ),
    ];
    for (what, whole) in &marks {
        let all = run(1000, &setup, whole, big);
        check_eq!(all.r, Ok(()), "{what} runs");
        check!(all.px != quiet.px, "the {what} paints");
        check!(
            all.steps > tinted.steps,
            "{what}: the mark's own work is counted too: {} against {}",
            all.steps,
            tinted.steps
        );
        let (mut lo, mut hi) = (plain.steps, all.steps + 64);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let ok = run(1000, &setup, whole, Limits::none().with_max_steps(mid)).r == Ok(());
            if ok {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let ran = run(1000, &setup, whole, Limits::none().with_max_steps(lo - 1));
        check_eq!(
            ran.r,
            Err(PsError::StepsExceeded),
            "{what}: one step short of {lo}"
        );
        assert_as_it_was(&ran, &quiet, &format!("{what}, one step short"), 0);
    }

    // 6. The copy of the operands a `PaintProc` start keeps (the top 256, 40
    // bytes each, 10 KiB) is asked of the cap before it is made and before the
    // `PaintProc` runs. Under a stack 256 deep, a string that leaves the heap
    // less room than the copy refuses the mark at its gate: the `PaintProc`
    // never runs (it would define `ranit`) and every operand is still there.
    // Sizes of the string from 40 KB under the cap to the cap cross the room
    // the gate needs.
    let cap = 2 * MIB;
    let (mut at_gate, mut later, mut fitted) = (0, 0, 0);
    for size in (cap - 40_000..=cap).step_by(256) {
        let mut it = Interp::with_page(50, 50).expect("page");
        it.run_source(
            b"<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 4 4] /XStep 4 /YStep 4 \
              /PaintProc { pop /ranit true def } >> matrix makepattern setpattern",
        )
        .expect("setup");
        it.set_limits(capped(cap))
            .expect("the allocator is installed");
        // The stack and the string first, then the mark alone, so the count
        // starts after the operand stack grew to its 256 slots (a block of the
        // copy's own size).
        let filled = it.run_source(
            format!("1 1 256 {{ }} for {size} string /big exch def 0 0 0 0").as_bytes(),
        );
        if filled.is_err() {
            later += 1;
            continue;
        }
        COPIES.store(0, Relaxed);
        let r = it.run_source(b"rectfill");
        let copies = COPIES.load(Relaxed);
        let depth = it.operand_stack().len();
        let gate = r
            .as_ref()
            .err()
            .is_some_and(|e| it.error_report(e).contains("OffendingCommand: rectfill"));
        it.set_limits(Limits::none()).expect("none");
        it.run_source(b"/ranit where { pop true } { false } ifelse")
            .expect("probe");
        let ran = it.operand_stack().last().map(|o| o.repr()) == Some("true".into());
        match r {
            Ok(()) => {
                fitted += 1;
                check!(
                    copies >= 1,
                    "size {size}: the counter sees the copy a start makes"
                );
            }
            Err(PsError::MemoryExceeded) if !ran && gate => {
                at_gate += 1;
                check_eq!(copies, 0, "size {size}: the operand copy was not made");
                check_eq!(depth, 256 + 4, "size {size}: every operand is still there");
            }
            Err(PsError::MemoryExceeded) => later += 1,
            Err(e) => check!(false, "size {size}: {e:?}"),
        }
    }
    // 10 KiB of room in steps of 256 bytes is 40 sizes; the copy's ask is what
    // refuses most of them at the gate, the cell's own few hundred bytes only
    // the last two.
    check!(
        at_gate >= 30,
        "{at_gate} sizes refused at the gate, {later} later"
    );
    check!(
        fitted > 0 && at_gate > 0,
        "the ladder crosses the copy's room: {fitted} fit, {at_gate} refused at the gate, {later} later"
    );

    let failed = FAILED.lock().unwrap();
    assert!(
        failed.is_empty(),
        "{} checks failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
