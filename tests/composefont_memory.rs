//! A Type 0 font's text under the limits (#1657). The first CID glyph of a
//! face shown with text wanted (the page's recorded text, PDF text) reads the
//! face's whole `cmap` backwards, to know which character the glyph draws;
//! that map is asked of the memory cap before it is made and the code points
//! read are counted as work. The map stays for the process, as the face does,
//! so this binary has exactly one test (the shape of
//! `cidfont_resources_memory.rs`).

use pscat::{Interp, Limits, PsError};

#[global_allocator]
static ALLOC: pscat::TrackingAllocator = pscat::TrackingAllocator;

const SETUP: &str = "/K /Identity-H [/NotoSansKR-Regular /CIDFont findresource] composefont \
                     20 scalefont setfont";

#[test]
fn the_glyph_to_character_map_is_refused_before_it_is_made_past_a_limit() {
    assert!(pscat::memtrack::installed());
    let mut it = Interp::with_page(200, 50).expect("page");
    it.set_text_recording(true);
    it.run_str(SETUP).expect("the font");

    // About 16 bytes a glyph of the face's 20,000-odd: past a 200 KB cap.
    it.set_limits(Limits::none().with_max_memory(200 << 10))
        .expect("the allocator is installed");
    assert_eq!(
        it.run_str("10 10 moveto <51A8> show"),
        Err(PsError::MemoryExceeded)
    );
    assert!(it.shown_text().expect("read").is_empty());

    // Room for it: made, and the code points it read charged as work.
    let mut it = Interp::with_page(200, 50).expect("page");
    it.set_text_recording(true);
    it.run_str(SETUP).expect("the font");
    it.set_limits(
        Limits::none()
            .with_max_memory(256 << 20)
            .with_max_steps(10_000_000),
    )
    .expect("the allocator is installed");
    it.run_str("10 10 moveto <51A8> show")
        .expect("within the limit");
    let first = it.steps_used();
    let shown = it.shown_text().expect("read");
    assert_eq!(shown[0].text, "한");

    // Made once: the next show reads no `cmap` (each run counts its own
    // steps).
    it.run_str("10 10 moveto <51A8> show").expect("again");
    let again = it.steps_used();
    assert!(
        first > again + 10,
        "the map's read was not charged: {first} steps the first time, {again} after"
    );
}
