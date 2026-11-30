//! Type 42 fonts a program defines (`sfnts`, #1537) under the interpreter's
//! limits. The memory cap counts the whole process's heap, so this is a test
//! binary of its own, and its tests take turns.

use pscat::{Interp, Limits, Object};

use std::sync::Mutex;

/// The cap counts the whole process's heap, so these tests must not overlap.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

/// An interpreter with `/S`, Liberation Sans as an `sfnts` array, and `mk`,
/// which makes a fresh Type 42 dict around it each time it runs.
fn with_sfnts() -> Interp {
    let mut it = Interp::with_page(10, 10).expect("test page");
    let chunks = include_bytes!("../fonts/LiberationSans-Regular.ttf")
        .chunks(8192)
        .map(|part| Object::string(part.to_vec()))
        .collect();
    it.push(Object::array(chunks));
    it.run_str(
        "/S exch def
         /mk { << /FontType 42 /FontMatrix [1 0 0 1 0 0] /Encoding StandardEncoding
                  /CharStrings << /.notdef 0 >> /sfnts S >> } def",
    )
    .expect("setup");
    it
}

/// A `definefont` refused after its face was parsed (here by a null key)
/// keeps nothing: not the face, whose bytes would pile up until the memory
/// cap stops the program, and not an `/FID` in the caller's dict. Its
/// operands are back on the stack, and the same dict defines later.
#[test]
fn a_refused_definefont_leaves_no_face_and_no_fid() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = with_sfnts();
    it.set_limits(Limits::none().with_max_memory(20 * MIB))
        .expect("the allocator is installed");
    it.capture_stdout();
    // A fresh dict each time: once a dict has an FID, definefont does not
    // parse it again. 200 faces of Liberation Sans are about 80 MiB.
    it.run_str(
        "200 { null mk { definefont } stopped not { (accepted) = } if pop pop } repeat
         /D mk def
         null D { definefont } stopped =
         count = 1 index null eq = dup D eq =
         pop pop D /FID known =
         /Probe D definefont /FID get 0 lt =",
    )
    .expect("200 refused definefonts fit under a 20 MiB cap");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()),
        "true\n2\ntrue\ntrue\nfalse\ntrue\n"
    );
    assert!(it.steps_used() > 0);
}
