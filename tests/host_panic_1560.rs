//! #1560 through the public API: a panic in a run comes back as
//! `PsError::Panicked`, poisons that interpreter only, and leaves the
//! others on the thread (which share its name table) working, before and
//! after it is dropped. The unit tests in `src/host.rs` drive panics deep
//! inside pscat itself through failpoints that exist only in its own test
//! build; this one needs nothing but a host operator, so it runs against
//! the packaged crate too.

use pscat::{Interp, PsError};

fn page() -> Interp {
    let mut interp = Interp::with_page(16, 16).expect("valid page size");
    interp.capture_stdout();
    interp
}

#[test]
fn a_host_operator_panic_poisons_only_its_interpreter() {
    std::thread::spawn(|| {
        let mut bystander = page();
        bystander.begin_source(b"/n 0 def 1 1 500 { /n exch n add def } for n =");
        assert!(bystander.step_n(50).expect("bystander runs"));

        let mut victim = page();
        victim
            .register_operator("explode", |_| panic!("host bug 1560"))
            .expect("register");
        let err = victim
            .run_str(
                "(kept) print gsave << >> begingroup /fresh-name-1560 10 dict def \
                 fresh-name-1560 begin { explode } stopped end",
            )
            .unwrap_err();
        assert_eq!(err, PsError::Panicked("host bug 1560".into()));
        assert_eq!(err.name(), "panic");
        assert_eq!(victim.poisoned(), Some("host bug 1560"));
        assert_eq!(victim.run_str("1 1 add").unwrap_err(), err);
        victim.begin_source(b"1 1 add");
        assert_eq!(victim.step_n(10).unwrap_err(), err);
        assert_eq!(victim.captured_stdout(), b"kept");

        while bystander.step_n(50).expect("bystander finishes") {}
        assert_eq!(bystander.captured_stdout(), b"125250\n");

        drop(victim);
        bystander
            .run_str("/fresh-name-1560 3 def fresh-name-1560 =")
            .expect("after the drop");
        assert_eq!(bystander.captured_stdout(), b"125250\n3\n");
        let mut fresh = page();
        fresh.run_str("2 3 add =").expect("a new interpreter");
        assert_eq!(fresh.captured_stdout(), b"5\n");
    })
    .join()
    .expect("test thread");
}
