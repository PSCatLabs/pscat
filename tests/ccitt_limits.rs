//! `CCITTFaxDecode` against the execution limits (#1277). A few bytes of
//! CCITT data can be a very long image (a Group 4 row of 10 million white
//! pixels is one bit), and a file of zero fill is as long as it is read, so
//! the decoder charges what it decodes and what it reads and asks the memory
//! cap for its rows before it makes them. The memory limit counts the whole
//! process's heap, so this is a test binary of its own with one test, as
//! `tests/cvs_limits.rs`.

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const MIB: usize = 1 << 20;

fn limited(l: Limits) -> Interp {
    let mut it = Interp::new();
    it.set_limits(l).expect("the allocator is installed");
    it
}

#[test]
fn ccitt_fax_decode_is_charged_and_asked_of_the_memory_cap() {
    assert!(pscat::memtrack::installed());

    // 1. A string of zeros is read bit by bit as the fill before an EOL: the
    //    reading is the work, charged a step per KiB. The copy of the 16 MiB
    //    string takes 16384 steps and the scan of it as many more, so a cap
    //    of 25000 stops the scan and not the copy.
    let zeros = "16777216 string";
    let src = format!(
        "{zeros} << /K 0 /Columns 100 >> /CCITTFaxDecode filter /f exch def \
         /b 4096 string def {{ f b readstring not {{ exit }} if pop }} loop"
    );
    let mut it = limited(Limits::none().with_max_steps(25_000));
    assert_eq!(it.run_str(&src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    // With room for both it ends, having read the lot: no rows, no error.
    let mut it = limited(Limits::none().with_max_steps(1_000_000));
    assert_eq!(it.run_str(&src), Ok(()));
    assert!(
        it.steps_used() > 30_000,
        "the scan was charged: {}",
        it.steps_used()
    );

    // 2. A Group 4 stream of 8000 white rows of 10 million pixels (1000
    //    bytes of V0 codes) is 10 GB: the rows are charged as they are made.
    let src = "/s 1000 string def 0 1 999 { s exch 255 put } for \
         s << /K -1 /Columns 10000000 >> /CCITTFaxDecode filter /f exch def \
         /b 1048576 string def { f b readstring not { exit } if pop } loop";
    let mut it = limited(Limits::none().with_max_steps(100_000));
    assert_eq!(it.run_str(src), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);

    // 3. The memory cap is asked for the lines of a wide row before the
    //    filter is made: 54 million columns hold 440 MB of changes.
    let src = "(\\377) << /K -1 /Columns 54613333 >> /CCITTFaxDecode filter pop";
    let mut it = limited(Limits::none().with_max_memory(100 * MIB));
    assert_eq!(it.run_str(src), Err(PsError::MemoryExceeded));
    // A filter made before the limit is set is held to it when it first
    // reads (#1187): the cap meets the lines on the first pull.
    let mut it = Interp::new();
    it.run_str("(\\377) << /K -1 /Columns 54613333 >> /CCITTFaxDecode filter /f exch def")
        .expect("no limit yet");
    it.set_limits(Limits::none().with_max_memory(100 * MIB))
        .expect("the allocator is installed");
    assert_eq!(it.run_str("f read pop"), Err(PsError::MemoryExceeded));
    // A page-sized row passes under the same cap.
    let src =
        "(\\377) << /K -1 /Columns 20000 >> /CCITTFaxDecode filter 4096 string readstring pop pop";
    let mut it = limited(Limits::none().with_max_memory(100 * MIB));
    assert_eq!(it.run_str(src), Ok(()));
}
