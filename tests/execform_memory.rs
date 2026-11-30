//! `execform` under the memory limit (#1271). It counts the whole process's
//! heap, so this binary has exactly one test and nothing else allocates
//! alongside it (the same shape as `limits_memory.rs`).
//!
//! Each refusal comes before the thing it refuses is made, and leaves the
//! operands, the graphics state and the `gsave` depth as they were.

use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

use pscat::{Interp, Limits, PsError};

/// `TrackingAllocator` (which `--max-memory` reads) with the highest live
/// total since the last [`Peak::reset`] kept beside it: a refusal "before the
/// allocation" is then a fact about the peak, not about which error came.
struct Peak;

static CUR: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);

impl Peak {
    /// Start measuring from what is live now; returns that.
    fn reset() -> isize {
        let now = CUR.load(Relaxed);
        PEAK.store(now, Relaxed);
        now
    }
    fn grew(&self, by: isize) {
        let now = CUR.fetch_add(by, Relaxed) + by;
        PEAK.fetch_max(now, Relaxed);
    }
}

// SAFETY: every call is passed to `TrackingAllocator`, which passes it to
// the system allocator; the counters only observe.
unsafe impl GlobalAlloc for Peak {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { pscat::TrackingAllocator.alloc(l) };
        if !p.is_null() {
            self.grew(l.size() as isize);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { pscat::TrackingAllocator.alloc_zeroed(l) };
        if !p.is_null() {
            self.grew(l.size() as isize);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { pscat::TrackingAllocator.dealloc(p, l) };
        self.grew(-(l.size() as isize));
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = unsafe { pscat::TrackingAllocator.realloc(p, l, n) };
        if !q.is_null() {
            self.grew(n as isize - l.size() as isize);
        }
        q
    }
}

#[global_allocator]
static ALLOC: Peak = Peak;

const FORM: &str =
    "/F << /FormType 1 /BBox [0 0 10 10] /Matrix [2 0 0 2 0 0] /PaintProc {pop} >> def\n";

/// Whether the form `F` has an `/Implementation`, read with no limit.
fn implementation_known(it: &mut Interp) -> String {
    it.set_limits(Limits::none()).expect("no limit");
    it.capture_stdout();
    it.run_str("F /Implementation known =").expect("known");
    String::from_utf8_lossy(it.captured_stdout())
        .trim()
        .to_string()
}

/// The operand count, the form's x scale and the `gsave` depth, read with
/// no limit.
fn state(it: &mut Interp) -> (usize, i64, usize) {
    it.set_limits(Limits::none()).expect("no limit");
    it.capture_stdout();
    it.run_str("count =only ( ) print matrix currentmatrix 0 get cvi =")
        .expect("the interpreter still runs");
    let out = String::from_utf8_lossy(it.captured_stdout()).into_owned();
    let mut words = out.split_whitespace();
    let count = words.next().and_then(|w| w.parse().ok()).expect("count");
    let sx = words.next().and_then(|w| w.parse().ok()).expect("scale");
    (count, sx, it.gsave_depth())
}

#[test]
fn execform_refuses_what_it_would_allocate_before_it_allocates() {
    assert!(pscat::memtrack::installed());

    // The clip mask: a 3000 x 3000 page's mask is 9 MB, and the limit
    // leaves 1 MB. The form is refused before the `gsave` or the mask.
    let mut it = Interp::with_page(3000, 3000).expect("page");
    it.run_str(FORM).expect("form");
    it.run_str("3 3 scale 7 8").expect("operands");
    it.set_limits(Limits::none().with_max_memory(1 << 20))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("F execform"),
        Err(PsError::MemoryExceeded),
        "clip mask"
    );
    // Operands 7 8 and the form, scale 3, nothing left open, and the form
    // is as it was: a refused `execform` has not given it its
    // `/Implementation`.
    assert_eq!(state(&mut it), (3, 3, 0));
    assert_eq!(implementation_known(&mut it), "false", "clip mask");

    // The copy of the operands the form keeps for an error: 256 operands
    // are 10 KB here, the limit 4 KB. By then the `gsave`, the `concat` and
    // the clip are done, and are undone.
    let mut it = Interp::with_page(20, 20).expect("page");
    it.run_str(FORM).expect("form");
    it.run_str("3 3 scale 300 { 7 }  repeat").expect("operands");
    it.set_limits(Limits::none().with_max_memory(4096))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("F execform"),
        Err(PsError::MemoryExceeded),
        "operand copy"
    );
    assert_eq!(state(&mut it), (301, 3, 0));
    assert_eq!(implementation_known(&mut it), "false", "operand copy");

    // The journal's copy of a big form dictionary, the first write to it in
    // a `save` (the form gets its `/Implementation`).
    let mut it = Interp::with_page(20, 20).expect("page");
    it.run_str(FORM).expect("form");
    it.run_str("1 1 50000 { 20 string cvs cvn 0 F 3 1 roll put } for 3 3 scale")
        .expect("a big form");
    it.set_limits(Limits::none().with_max_memory(1 << 20))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("save pop F execform"),
        Err(PsError::MemoryExceeded),
        "journal"
    );
    let (count, sx, depth) = state(&mut it);
    assert_eq!((sx, depth), (3, 0));
    assert_eq!(count, 1, "the form");
    assert_eq!(implementation_known(&mut it), "false", "journal");

    // The `gsave` copies the whole graphics state, the `clipsave` stack and
    // the dash vector included (Codex round 1): a state that is big only
    // there is refused before the copy, as a big path is. The PaintProc
    // says whether it ran: a call that went on and was stopped later, after
    // the copy, would have run it.
    for (what, build) in [
        ("clipsave stack", "30000 { clipsave } repeat"),
        ("dash vector", "[ 30000 { 1 } repeat ] 0 setdash"),
    ] {
        let mut it = Interp::with_page(20, 20).expect("page");
        it.run_str(
            "/ran false def /F << /FormType 1 /BBox [0 0 10 10] /Matrix [2 0 0 2 0 0] \
             /PaintProc { pop /ran true def } >> def 3 3 scale 7 8",
        )
        .expect("form");
        it.run_str(build).expect(what);
        // The state's copy is hundreds of KB; the limit leaves 64 KB.
        it.set_limits(Limits::none().with_max_memory(64 << 10))
            .expect("the allocator is installed");
        let before = Peak::reset();
        assert_eq!(
            it.run_str("F execform"),
            Err(PsError::MemoryExceeded),
            "{what}"
        );
        // Refused before the copy: the heap never reached the state's copy,
        // hundreds of KB, but for the little the refusal itself takes.
        let peak = PEAK.load(Relaxed) - before;
        assert!(peak < 64 << 10, "{what}: the heap rose by {peak} bytes");
        assert_eq!(state(&mut it), (3, 3, 0), "{what}");
        assert_eq!(implementation_known(&mut it), "false", "{what}");
        it.capture_stdout();
        it.run_str("ran =").expect("ran");
        assert_eq!(
            String::from_utf8_lossy(it.captured_stdout()).trim(),
            "false",
            "{what}: the PaintProc did not run"
        );
    }

    // The same forms fit when there is room.
    let mut it = Interp::with_page(20, 20).expect("page");
    it.run_str(FORM).expect("form");
    it.set_limits(Limits::none().with_max_memory(8 << 20))
        .expect("the allocator is installed");
    it.run_str("300 { 7 } repeat F execform").expect("fits");
}
