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

/// `/S` as 257 copies of one 65534-byte string: 16 MiB and a little more of
/// sfnts that take one string's worth of heap. Made before any limit is set.
fn with_big_sfnts(copies: usize) -> Interp {
    let mut it = with_sfnts();
    it.run_str(&format!(
        "/big 65534 string def /S [ {copies} {{ big }} repeat ] def /D mk def"
    ))
    .expect("setup");
    it
}

/// The sfnts copy asks the memory cap first: one that would pass it is
/// refused before it is made, uncatchably, not attempted and then refused as
/// a face.
#[test]
fn the_sfnts_copy_is_held_to_the_memory_cap() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // 200 copies: about 12.5 MiB, under the 16 MiB per-face limit.
    let mut it = with_big_sfnts(200);
    it.set_limits(Limits::none().with_max_memory(4 * MIB))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("/Big D { definefont } stopped"),
        Err(pscat::PsError::MemoryExceeded)
    );
    assert!(it.steps_used() > 0);
}

/// One face's sfnts is at most 16 MiB: past it is `limitcheck`, found while
/// the lengths are summed, before any copy (so a memory cap far below it is
/// never asked).
#[test]
fn an_sfnts_over_16_mib_is_a_limitcheck() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = with_big_sfnts(257);
    it.set_limits(Limits::none().with_max_memory(4 * MIB))
        .expect("the allocator is installed");
    it.capture_stdout();
    it.run_str("/Big D { definefont } stopped = $error /errorname get = D /FID known = clear")
        .expect("a limitcheck is catchable");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()),
        "true\nlimitcheck\nfalse\n"
    );
    assert!(it.steps_used() > 0);
}

/// Liberation Sans wrapped in a one-face `ttcf` collection header, its table
/// offsets moved past the header: a collection the face parser would read.
fn as_collection(face: &[u8]) -> Vec<u8> {
    const HEADER: u32 = 16;
    let mut out = b"ttcf\0\x01\0\0\0\0\0\x01".to_vec();
    out.extend_from_slice(&HEADER.to_be_bytes());
    let mut face = face.to_vec();
    let tables = usize::from(u16::from_be_bytes([face[4], face[5]]));
    for t in 0..tables {
        let at = 12 + 16 * t + 8;
        let offset = u32::from_be_bytes(face[at..at + 4].try_into().unwrap());
        face[at..at + 4].copy_from_slice(&(offset + HEADER).to_be_bytes());
    }
    out.extend_from_slice(&face);
    out
}

/// A Type 42 sfnts holds one face, never a collection: a `ttcf` is
/// `invalidfont`, as a missing or unreadable sfnts is.
#[test]
fn an_sfnts_collection_is_invalidfont() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let collection = as_collection(include_bytes!("../fonts/LiberationSans-Regular.ttf"));
    let mut it = with_sfnts();
    it.push(Object::array(
        collection
            .chunks(8192)
            .map(|part| Object::string(part.to_vec()))
            .collect(),
    ));
    it.run_str("/S exch def").expect("setup");
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("limits");
    it.capture_stdout();
    it.run_str("/C mk { definefont } stopped = $error /errorname get = clear")
        .expect("invalidfont is catchable");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()),
        "true\ninvalidfont\n"
    );
    assert!(it.steps_used() > 0);
}

/// A CharStrings entry past the face's glyph count is `invalidfont` at
/// `show`, never a glyph id handed to the outline or PDF code. (Ghostscript
/// 10.07.1 draws nothing and advances the pen instead.)
#[test]
fn a_glyph_index_past_the_face_is_invalidfont() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut it = with_sfnts();
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("limits");
    it.capture_stdout();
    // Liberation Sans has 2620 glyphs: 2619 is its last, 2620 is past it.
    it.run_str(
        "/D mk def D /CharStrings << /.notdef 0 /A 2620 /B 2619 >> put
         /Idx D definefont 20 scalefont setfont 10 10 moveto
         { (B) show } stopped =
         { (A) show } stopped = $error /errorname get =",
    )
    .expect("invalidfont is catchable");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()),
        "false\ntrue\ninvalidfont\n"
    );
    assert!(it.steps_used() > 0);
}
