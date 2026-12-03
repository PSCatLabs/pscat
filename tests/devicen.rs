//! The `DeviceN` colour space (#1275): `setcolorspace`, `setcolor`,
//! `currentcolor`, images, shadings and Indexed bases; and Separation's
//! `/All` and `/None` colorants and images, which share its tint function
//! (#1638). Expectations are
//! Ghostscript 10.07.1's (`-dNODISPLAY`, and `ppmraw` at 72 dpi for pixels),
//! pinned by hand in the comments and re-checked against a real gs by
//! `ghostscript_gives_the_same_answers` and `ghostscript_paints_the_same`;
//! where pscat differs on purpose the test says so and
//! `notes/1275-devicen.md` lists it.

use pscat::{Interp, Limits, PsError};

mod common;
use common::CommandDeadline as _;

fn run(src: &str) -> Interp {
    let mut it = Interp::with_page(100, 100).expect("test page");
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    it
}

fn eval(src: &str) -> Vec<String> {
    run(src).operand_stack().iter().map(|o| o.repr()).collect()
}

/// The error a program stops with, and what it leaves on the operand stack.
fn fails(src: &str) -> (PsError, Vec<String>) {
    let mut it = Interp::with_page(100, 100).expect("test page");
    let e = it.run_str(src).expect_err("expected an error");
    let stack = it.operand_stack().iter().map(|o| o.repr()).collect();
    (e, stack)
}

/// A calculator-function space over RGB: `(a+b)/2`, half that, and `a/4`.
const DN2: &str = "[/DeviceN [/A /B] /DeviceRGB {add 2 div dup 0.5 mul 1 index 0.25 mul}]";

/// The same transform with a store in it, so it is sampled; `cnt` counts
/// its calls.
const DN2S: &str = "/cnt 0 def [/DeviceN [/A /B] /DeviceRGB {/cnt cnt 1 add store add 2 div dup 0.5 mul 1 index 0.25 mul}]";

// ------------------------------------------------------------- the space

#[test]
fn the_space_reads_back_and_starts_at_full_tint() {
    assert_eq!(
        eval(&format!("{DN2} dup setcolorspace currentcolorspace eq")),
        ["true"]
    );
    // gs: every component 1.0; its colour from the function, not a call.
    assert_eq!(
        eval(&format!("{DN2} setcolorspace currentcolor currentrgbcolor")),
        ["1.0", "1.0", "1.0", "0.5", "0.25"]
    );
}

#[test]
fn setcolor_takes_n_clamped_numbers_and_runs_the_procedure() {
    assert_eq!(
        eval(&format!(
            "{DN2} setcolorspace 0.5 0.25 setcolor currentcolor currentrgbcolor"
        )),
        ["0.5", "0.25", "0.375", "0.1875", "0.09375"]
    );
    assert_eq!(
        eval(&format!("{DN2} setcolorspace 1.5 -2 setcolor currentcolor")),
        ["1.0", "0.0"]
    );
    assert_eq!(
        eval(&format!("{DN2} setcolorspace 3 4 5 setcolor currentcolor")),
        ["3", "1.0", "1.0"]
    );
    // Checked before any is taken.
    assert_eq!(
        fails(&format!("{DN2} setcolorspace 3 setcolor")),
        (PsError::StackUnderflow, vec!["3".to_string()])
    );
    assert_eq!(
        fails(&format!("{DN2} setcolorspace (a) 0.5 setcolor")).0,
        PsError::Typecheck
    );
    // gs: setcolor runs the procedure itself (a calculator function too), so
    // a procedure that leaves too few results is a stackunderflow there.
    assert_eq!(
        fails("[/DeviceN [/A /B] /DeviceRGB {pop 0.5 gt {0.1 0.2 0.3} if}] setcolorspace 0.2 0.2 setcolor").0,
        PsError::StackUnderflow
    );
}

#[test]
fn the_space_is_checked_in_gss_order() {
    let cases: &[(&str, PsError)] = &[
        ("[/DeviceN [/A] /DeviceGray]", PsError::Rangecheck),
        ("[/DeviceN [] /DeviceGray {}]", PsError::Typecheck),
        ("[/DeviceN /A /DeviceGray {}]", PsError::Typecheck),
        ("[/DeviceN [1] /DeviceGray {}]", PsError::Typecheck),
        ("[/DeviceN [/A] /Foo {}]", PsError::Undefined("Foo".into())),
        ("[/DeviceN [/A] [] {}]", PsError::Rangecheck),
        (
            "[/DeviceN [/A] [/Separation /S /DeviceGray {}] {}]",
            PsError::Rangecheck,
        ),
        (
            "[/DeviceN [/A] [/Indexed /DeviceGray 1 <00ff>] {}]",
            PsError::Typecheck,
        ),
        ("[/DeviceN [/A] /Pattern {}]", PsError::Typecheck),
        ("[/DeviceN [/A] /DeviceGray [1]]", PsError::Typecheck),
        // The tint transform is looked at before the alternate.
        ("[/DeviceN [/A] /Foo [1]]", PsError::Typecheck),
        // The alternate before the attributes.
        (
            "[/DeviceN [/A] /Foo {} 5]",
            PsError::Undefined("Foo".into()),
        ),
        ("[/DeviceN [/A] /DeviceGray {} 5]", PsError::Typecheck),
        (
            "[/DeviceN [/A] /DeviceGray {} << /Subtype 5 >>]",
            PsError::Typecheck,
        ),
        (
            "[/DeviceN [/A] /DeviceGray {} << /Colorants 5 >>]",
            PsError::Typecheck,
        ),
        (
            "[/DeviceN [/A] /DeviceGray {} << /Colorants << /A [/Foo] >> >>]",
            PsError::Undefined("Foo".into()),
        ),
        (
            "[/DeviceN [/A] /DeviceGray {} << /Process << /ColorSpace /DeviceCMYK >> >>]",
            PsError::Undefined("Components".into()),
        ),
    ];
    for (space, want) in cases {
        let (e, stack) = fails(&format!("{space} setcolorspace"));
        assert_eq!(&e, want, "{space}");
        // The operand stays.
        assert_eq!(stack.len(), 1, "{space}");
    }
    // Accepted: a string colorant, the array form of the alternate, a
    // sixth element, a full NChannel dictionary.
    for space in [
        "[/DeviceN [(A)] /DeviceGray {}]",
        "[/DeviceN [/A] [/DeviceRGB 1] {dup dup}]",
        "[/DeviceN [/A] /DeviceGray {} << >> 7]",
        "[/DeviceN [/A] /DeviceGray {} << /Subtype /NChannel /Colorants << /A [/Separation /A /DeviceRGB {pop 1 0 0}] >> \
         /Process << /ColorSpace /DeviceCMYK /Components [/Cyan /Magenta /Yellow /Black] >> >>]",
    ] {
        assert_eq!(
            eval(&format!("{space} setcolorspace currentcolor")),
            ["1.0"],
            "{space}"
        );
    }
}

#[test]
fn colorants_are_limited_to_64_and_a_sampled_procedure_to_16() {
    let names = |n: usize| {
        (0..n)
            .map(|i| format!("/N{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    // A calculator function takes 64 inputs.
    assert_eq!(
        eval(&format!(
            "[/DeviceN [{}] /DeviceGray {{63 {{pop}} repeat}}] setcolorspace count",
            names(64)
        )),
        ["0"]
    );
    assert_eq!(
        fails(&format!(
            "[/DeviceN [{}] /DeviceGray {{}}] setcolorspace",
            names(65)
        ))
        .0,
        PsError::Limitcheck
    );
    // gs samples at most 16 inputs.
    assert_eq!(
        fails(&format!(
            "[/DeviceN [{}] /DeviceGray {{/x pop 16 {{pop}} repeat}}] setcolorspace",
            names(17)
        ))
        .0,
        PsError::Rangecheck
    );
}

// ------------------------------------------------------------- sampling

#[test]
fn a_procedure_that_is_not_a_calculator_function_is_sampled_on_gss_grid() {
    // gs 10.07.1 calls it this many times at setcolorspace: 36 x 36 points
    // for two inputs and three outputs; once more for each setcolor.
    assert_eq!(eval(&format!("{DN2S} setcolorspace cnt")), ["1296"]);
    assert_eq!(
        eval(&format!("{DN2S} setcolorspace 0.5 0.5 setcolor cnt")),
        ["1297"]
    );
    // A calculator function is not called at all.
    assert_eq!(eval(&format!("/cnt 0 def {DN2} setcolorspace cnt")), ["0"]);
    // The initial colour comes from the samples: 16-bit fractions of the
    // 32-bit results (gs prints them as 0.300007641 0.6 0.899992347).
    assert_eq!(
        eval(
            "[/DeviceN [/A /B] /DeviceRGB {/x pop pop pop 0.3 0.6 0.9}] setcolorspace currentrgbcolor"
        ),
        ["0.30000764", "0.6", "0.89999235"]
    );
}

#[test]
fn a_space_equal_to_the_one_in_force_is_not_sampled_again() {
    assert_eq!(
        eval(&format!(
            "{DN2S} setcolorspace cnt /cnt 0 store {DN2S} setcolorspace cnt"
        )),
        ["1296", "0"]
    );
    // The colour is still reset.
    assert_eq!(
        eval(&format!(
            "{DN2S} setcolorspace 0.2 0.3 setcolor {DN2S} setcolorspace currentcolor"
        )),
        ["1.0", "1.0"]
    );
}

#[test]
fn a_deep_procedure_is_compared_without_deep_recursion() {
    // Two equal tint transforms holding a procedure nested 100 000 deep,
    // built apart: comparing them for the same-space skip stops at a depth
    // cap (so the second is sampled again) instead of recursing that deep.
    assert_eq!(
        eval(
            "/mk { {} 100000 { [ exch ] cvx } repeat } def \
             /sp { [/DeviceN [/A] /DeviceGray [mk /pop cvx /pop cvx 0] cvx] } def \
             sp setcolorspace sp setcolorspace currentgray"
        ),
        ["0.0"]
    );
}

#[test]
fn a_space_changed_in_place_is_sampled_again() {
    // Codex round 1 on #1618: the same array, changed with put and set
    // again, is a new space, not the one in force.
    assert_eq!(
        eval(
            "/cs [/DeviceN [/A] /DeviceGray {/foo 0 def pop 0.25}] def cs setcolorspace \
             cs 1 [/A /B] put cs 3 {/foo 0 def pop pop 0.25} put cs setcolorspace currentcolor"
        ),
        ["1.0", "1.0"]
    );
    assert_eq!(
        eval(
            "/cs [/DeviceN [/A] /DeviceGray {/foo 0 def pop 0.25}] def cs setcolorspace \
             cs 3 get 4 0.75 put cs setcolorspace currentgray"
        ),
        ["0.7499962"]
    );
}

#[test]
fn a_sampled_indexed_conversion_is_charged() {
    // Codex round 1 on #1618: 4096 entries over an eight-input sampled
    // function read 256 corners each, a million steps charged before the
    // sampling run starts, past a 10 000-step cap.
    let lookup = "00".repeat(4096 * 8);
    let mut it = run(&format!(
        "/s [/Indexed [/DeviceN [/A /B /C /D /E /F /G /H] /DeviceGray {{/x pop 7 {{pop}} repeat}}] \
         4095 <{lookup}>] def"
    ));
    it.set_limits(Limits::none().with_max_steps(10_000))
        .expect("no memory limit");
    let err = it
        .run_str("s setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

#[test]
fn a_sampling_call_takes_its_top_results_and_drops_the_rest() {
    // gs: extras dropped, results clamped, an error in the procedure stops
    // setcolorspace with the operand still on the stack.
    assert_eq!(
        eval(
            "7 [/DeviceN [/A /B] /DeviceRGB {/x pop pop pop 0.1 0.2 0.3 0.4}] setcolorspace currentrgbcolor"
        ),
        ["7", "0.2", "0.30000764", "0.4"]
    );
    assert_eq!(
        eval(
            "7 [/DeviceN [/A /B] /DeviceRGB {/x pop pop pop 2 -1 0.5}] setcolorspace currentrgbcolor"
        ),
        ["7", "1.0", "0.0", "0.5000076"]
    );
    let (e, stack) = fails("[/DeviceN [/A /B] /DeviceRGB {/x pop pop pop foo}] setcolorspace");
    assert_eq!(e, PsError::Undefined("foo".into()));
    assert_eq!(stack.len(), 1);
    // And nothing was installed.
    assert_eq!(
        eval(
            "{ [/DeviceN [/A /B] /DeviceRGB {/x pop pop pop foo}] setcolorspace } stopped pop pop currentcolorspace 0 get"
        ),
        ["/DeviceGray"]
    );
}

// ------------------------------------------------------ special colorants

#[test]
fn all_and_none_colorants_paint_as_gs_paints_them() {
    // gs png16m: [/All] paints 1 - tint gray whatever the procedure; a space
    // of /None colorants paints through the procedure; neither calls it at
    // setcolor.
    let it = run(
        "[/DeviceN [/All] /DeviceRGB {pop 1 0 0}] setcolorspace 0.2 setcolor 0 0 10 10 rectfill \
                  [/DeviceN [/None /None] /DeviceRGB {pop pop 0 1 0}] setcolorspace 0.3 0.4 setcolor 20 0 10 10 rectfill",
    );
    let page = it.gfx();
    let px = |x: u32| {
        let p = page.pixmap.pixel(x, 95).expect("pixel");
        (p.red(), p.green(), p.blue())
    };
    assert_eq!(px(5), (204, 204, 204));
    assert_eq!(px(25), (0, 255, 0));
    assert_eq!(
        eval(
            "/cnt 0 def [/DeviceN [/None] /DeviceRGB {/cnt cnt 1 add store pop 1 0 0}] setcolorspace 0.2 setcolor cnt"
        ),
        ["512"]
    );
}

// ---------------------------------------------------------------- Indexed

#[test]
fn an_indexed_space_over_devicen_converts_its_entries_once() {
    assert_eq!(
        eval(&format!(
            "[/Indexed {DN2} 2 <00ff 8080 ff40>] setcolorspace 2 setcolor currentcolor currentrgbcolor"
        )),
        ["2", "0.6254902", "0.3127451", "0.15637255"]
    );
    // Sampled: the base is sampled at setcolorspace, setcolor calls nothing.
    assert_eq!(
        eval(&format!(
            "[/Indexed {DN2S} 2 <00ff 8080 ff40>] setcolorspace 2 setcolor cnt"
        )),
        ["1296"]
    );
    assert_eq!(
        fails(&format!("[/Indexed {DN2} 2 <00ff 8080 ff>] setcolorspace")).0,
        PsError::Rangecheck
    );
}

// ------------------------------------------------------------- shadings

#[test]
fn a_shading_samples_its_procedure_once_and_runs_again() {
    let shading = "<< /ShadingType 2 /ColorSpace SPACE /Coords [0 0 100 0] \
        /Function << /FunctionType 2 /Domain [0 1] /C0 [0 1] /C1 [1 0] /N 1 >> >>";
    let space = DN2S.trim_start_matches("/cnt 0 def ");
    let sh = shading.replace("SPACE", space);
    assert_eq!(
        eval(&format!("/cnt 0 def 7 {sh} shfill cnt")),
        ["7", "1296"]
    );
    assert_eq!(
        eval(&format!(
            "/cnt 0 def << /PatternType 2 /Shading {sh} >> matrix makepattern type cnt"
        )),
        ["dicttype", "1296"]
    );
    // An error in the procedure leaves shfill's operand, under the failed
    // call's two inputs.
    let bad = shading.replace("SPACE", "[/DeviceN [/A /B] /DeviceRGB {/x pop foo}]");
    let (e, stack) = fails(&format!("{bad} shfill"));
    assert_eq!(e, PsError::Undefined("foo".into()));
    assert_eq!(stack[1..], ["0.0", "0.0"]);
    assert!(stack[0].contains("dict"), "{stack:?}");
}

#[test]
fn a_function_or_mesh_shading_takes_at_most_four_components() {
    let five = "[/DeviceN [/A /B /C /D /E] /DeviceGray {add add add add 5 div}]";
    // An axial shading holds any number.
    run(&format!(
        "<< /ShadingType 2 /ColorSpace {five} /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0 0] /C1 [1 1 1 1 1] /N 1 >> >> shfill"
    ));
    // A function-based one is refused (gs takes it).
    assert_eq!(
        fails(&format!(
            "<< /ShadingType 1 /ColorSpace {five} \
             /Function << /FunctionType 2 /Domain [0 1 0 1] /C0 [0 0 0 0 0] /C1 [1 1 1 1 1] /N 1 >> >> shfill"
        ))
        .0,
        PsError::Rangecheck
    );
}

// ---------------------------------------------------------------- limits

#[test]
fn a_step_limit_stops_a_sampling_run_and_charges_it() {
    let mut it = Interp::with_page(100, 100).expect("page");
    it.set_limits(Limits::none().with_max_steps(5_000))
        .expect("no memory limit");
    // 1296 calls of a procedure of a dozen steps: far past 5000 steps.
    let err = it
        .run_str(&format!("{DN2S} setcolorspace"))
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no limits");
    it.run_str("currentcolorspace 0 get").expect("readback");
    assert_eq!(
        it.operand_stack().last().expect("space").repr(),
        "/DeviceGray"
    );
}

#[test]
fn an_indexed_conversion_and_a_long_procedure_are_charged() {
    // 4096 entries through a calculator function of 30-odd operations each:
    // about 120 000 steps, past a 20 000-step cap. The space is built
    // before the cap is set, so only setcolorspace is measured.
    let lookup = "00ff".repeat(4096);
    let space = "[/DeviceN [/A /B] /DeviceRGB {2 copy add 3 1 roll 2 copy mul 3 1 roll \
                 2 copy sub abs 3 1 roll 2 copy exch sub abs 3 1 roll pop pop add add 4 div dup dup}]";
    let mut it = run(&format!("/s [/Indexed {space} 4095 <{lookup}>] def"));
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    let err = it
        .run_str("s setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);

    // Reading a procedure of 200 000 elements to see if it is a calculator
    // function is charged a step per 64 of them.
    let mut it = run(
        "/p [ 100000 { 0 /pop cvx } repeat ] cvx def /s [/DeviceN [/A] /DeviceGray /p load] def",
    );
    it.set_limits(Limits::none().with_max_steps(2_000))
        .expect("no memory limit");
    let err = it
        .run_str("s setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

#[test]
fn an_images_calculator_operations_are_charged() {
    // 4096 distinct cells through a calculator function of about 400
    // operations each (a repeat loop): some 1.6 million steps, charged when
    // the image is done, past a 200 000-step cap.
    let data: String = (0..4096)
        .map(|i| format!("{:02x}{:02x}", i % 256, i / 16))
        .collect();
    let mut it = run(&format!(
        "/s [/DeviceN [/A /B] /DeviceRGB {{200 {{dup pop}} repeat add 2 div dup dup}}] def \
         /d <{data}> def"
    ));
    it.set_limits(Limits::none().with_max_steps(200_000))
        .expect("no memory limit");
    let err = it
        .run_str(
            "s setcolorspace 64 64 scale << /ImageType 1 /Width 64 /Height 64 \
             /BitsPerComponent 8 /Decode [0 1 0 1] /ImageMatrix [64 0 0 64 0 0] \
             /DataSource d >> image 1 pop",
        )
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

#[test]
fn an_image_converts_only_the_cells_its_data_reached() {
    // An image that says it is 2^31 x 2^31 with four bytes of data: the
    // table is the two cells the data reached, not 2^62 (which overflowed
    // a capacity, review round 2).
    run(
        "[/DeviceN [/Cyan /Spot] /DeviceRGB {pop pop 0 0 0}] setcolorspace 100 100 scale \
         << /ImageType 1 /Width 2147483647 /Height 2147483647 /BitsPerComponent 8 \
         /Decode [0 1 0 1] /ImageMatrix [2147483647 0 0 2147483647 0 0] /DataSource <00000000> >> image",
    );
    // 8000 x 8000 declared, four bytes given, a 1000-operation tint
    // transform: three conversions, well inside 100 000 steps (64 million
    // cells' worth of work before).
    let mut it = run("/s [/DeviceN [/A /B] /DeviceGray {pop 0 1000 {1 add} repeat pop 0.5}] def");
    it.set_limits(Limits::none().with_max_steps(100_000))
        .expect("no memory limit");
    it.run_str(
        "s setcolorspace 100 100 scale << /ImageType 1 /Width 8000 /Height 8000 \
         /BitsPerComponent 8 /Decode [0 1 0 1] /ImageMatrix [8000 0 0 8000 0 0] \
         /DataSource <00000000> >> image",
    )
    .expect("converts only what the data reached");
    // Under nulldevice nothing is painted, so nothing is converted.
    it.run_str(
        "gsave nulldevice s setcolorspace << /ImageType 1 /Width 64 /Height 64 \
         /BitsPerComponent 8 /Decode [0 1 0 1] /ImageMatrix [64 0 0 64 0 0] \
         /DataSource 8192 string >> image grestore",
    )
    .expect("nothing converted under nulldevice");
}

#[test]
fn an_axial_shadings_calculator_operations_are_charged() {
    // Codex round 2 on #1618: the stops of an axial shading run the
    // calculator function exactly, each a few hundred operations, charged
    // before anything is painted (under nulldevice too).
    let mut it = run(
        "/sh << /ShadingType 2 /ColorSpace [/DeviceN [/A] /DeviceGray {250 {dup mul} repeat}] \
         /Coords [0 0 100 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 2 >> >> def",
    );
    it.set_limits(Limits::none().with_max_steps(5_000))
        .expect("no memory limit");
    let err = it
        .run_str("gsave nulldevice sh shfill grestore")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

#[test]
fn a_fan_of_nested_colorant_spaces_is_refused_not_walked() {
    // A /Colorants dictionary of 100 DeviceN spaces, each with one of 100,
    // three deep: a million spaces to check. gs walks them all (for
    // minutes at 400); pscat stops at 65 536 names and entries.
    let (e, stack) = fails(
        "/K 100 def /names [ 64 { /A } repeat ] def \
         /X3 [/DeviceN names /DeviceGray {}] def \
         /mk { /el exch def /d K dict def 0 1 K 1 sub { 10 string cvs cvn d exch el put } for \
           [/DeviceN names /DeviceGray {} << /Colorants d >>] } def \
         /X2 X3 mk def /X1 X2 mk def /X0 X1 mk def X0 setcolorspace",
    );
    assert_eq!(e, PsError::Limitcheck);
    assert_eq!(stack.len(), 1);
}

#[test]
fn a_shading_that_colours_each_pixel_samples_a_calculator_function_and_charges_it() {
    // A function-based shading over a calculator function of about 1000
    // operations: sampled once (2500 points over gray), a step an operation,
    // past a 100 000-step cap, not run once a device pixel unseen.
    let mut it = run(
        "/sh << /ShadingType 1 /ColorSpace [/DeviceN [/A /B] /DeviceGray \
           {pop 0 1000 {1 add} repeat pop 0.5}] \
           /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1 0 1] /Size [2 2] \
           /BitsPerSample 8 /DataSource <00ff ffff 0000 ff00> >> >> def",
    );
    it.set_limits(Limits::none().with_max_steps(100_000))
        .expect("no memory limit");
    let err = it.run_str("sh shfill").expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // Without a cap it paints the function's gray.
    let it = run(
        "<< /ShadingType 1 /Matrix [100 0 0 100 0 0] /ColorSpace [/DeviceN [/A /B] /DeviceGray {pop pop 0.5}] \
         /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1 0 1] /Size [2 2] \
           /BitsPerSample 8 /DataSource <00ff ffff 0000 ff00> >> >> shfill",
    );
    let p = it.gfx().pixmap.pixel(50, 50).expect("pixel");
    assert_eq!((p.red(), p.green(), p.blue()), (128, 128, 128));
}

// ------------------------------------------------------------ Separation

/// A Separation space over RGB whose tint transform is a calculator function.
const SEP_CALC: &str = "[/Separation /Spot /DeviceRGB {dup 0.5 mul exch dup mul 1 exch sub 0.3}]";

/// The same transform with a store in it, so it is sampled; `cnt` counts
/// its calls.
const SEP_SAMPLED: &str = "/cnt 0 def [/Separation /Spot /DeviceRGB \
                           {/cnt cnt 1 add store dup 0.5 mul exch dup mul 1 exch sub 0.3}]";

/// A one-row 64-sample Separation image, 20 points high.
fn sep_image(data: &str) -> String {
    format!(
        "gsave 64 20 scale << /ImageType 1 /Width 64 /Height 1 /BitsPerComponent 8 \
         /Decode [0 1] /ImageMatrix [64 0 0 1 0 0] /DataSource <{data}> >> image grestore"
    )
}

#[test]
fn separation_all_and_none_do_not_call_the_procedure_in_setcolor() {
    // gs: setcolor in an /All or /None space calls nothing (a spot colorant
    // calls the procedure once); /All paints 1 - tint gray. gs samples the
    // procedure at setcolorspace (512 calls); pscat calls it for neither
    // colorant there (notes/1638-separation-all-none.md).
    for (name, rgb) in [
        ("/All", ["0.5", "0.5", "0.5"]),
        ("(All)", ["0.5", "0.5", "0.5"]),
        ("/None", ["0.0", "0.0", "0.0"]),
        ("(None)", ["0.0", "0.0", "0.0"]),
    ] {
        let mut want = vec!["0".to_string(), "0.5".to_string()];
        want.extend(rgb.iter().map(|s| s.to_string()));
        assert_eq!(
            eval(&format!(
                "/cnt 0 def [/Separation {name} /DeviceRGB {{/cnt cnt 1 add store pop 1 0 1}}] \
                 setcolorspace 0.5 setcolor cnt currentcolor currentrgbcolor"
            )),
            want,
            "{name}"
        );
    }
    // The initial colour is tint 1: black for /All.
    assert_eq!(
        eval("[/Separation /All /DeviceCMYK {dup dup dup}] setcolorspace currentgray"),
        ["0.0"]
    );
    // A spot colorant runs the procedure in setcolor, as before.
    assert_eq!(
        eval(&format!(
            "{SEP_SAMPLED} setcolorspace /cnt 0 store 0.5 setcolor cnt"
        )),
        ["1"]
    );
}

#[test]
fn separation_none_marks_nothing_and_all_paints_gray() {
    // gs png16m: a /None colour leaves the page as it was under every
    // marking operator; /All paints 1 - tint gray.
    // The glyphs are shown in red first, so the /None show finds them cached.
    let it = run(
        "/T3 << /FontType 3 /FontMatrix [0.01 0 0 0.01 0 0] /FontBBox [0 0 100 100] \
         /Encoding [ /a 255 { /.notdef } repeat ] /BuildChar { pop 100 0 0 0 100 100 \
         setcachedevice 0 0 100 100 rectfill } >> definefont pop \
         1 0 0 setrgbcolor 0 0 100 100 rectfill \
         /Helvetica 30 selectfont 40 0 moveto (W) show /T3 20 selectfont 80 80 moveto <00> show \
         [/Separation /None /DeviceRGB {pop 0 0 1}] setcolorspace 0.5 setcolor \
         0 0 10 10 rectfill 20 0 10 10 rectstroke 0 0 moveto 100 100 lineto 4 setlinewidth stroke \
         /Helvetica 30 selectfont 40 0 moveto (W) show /T3 20 selectfont 80 80 moveto <00> show \
         0 60 moveto 30 0 rlineto 0 10 rlineto closepath eofill \
         { 50 70 60 80 setbbox 50 70 moveto 60 70 lineto 60 80 lineto closepath } dup ufill ustroke \
         gsave 70 0 translate 20 20 scale 2 1 false [2 0 0 1 0 0] {<00>} imagemask grestore \
         gsave 0 20 translate 20 20 scale << /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 \
         /Decode [0 1] /ImageMatrix [2 0 0 1 0 0] /DataSource <00ff> >> image grestore \
         [/Separation /All /DeviceRGB {pop 0 0 1}] setcolorspace 0.25 setcolor 0 50 10 10 rectfill",
    );
    let page = &it.gfx().pixmap;
    for y in 0..100 {
        for x in 0..100 {
            let p = page.pixel(x, y).expect("pixel");
            let want = if (0..10).contains(&x) && (40..50).contains(&y) {
                (191, 191, 191)
            } else {
                (255, 0, 0)
            };
            assert_eq!((p.red(), p.green(), p.blue()), want, "pixel {x},{y}");
        }
    }
    // A page whose only marks are /None ones comes out blank.
    let it = run(
        "[/Separation /None /DeviceRGB {pop 0 0 1}] setcolorspace 0 0 100 100 rectfill showpage",
    );
    let page = it.gfx().pages().last().expect("a page");
    assert!(
        (0..100).all(
            |y| (0..100).all(|x| page.pixel(x, y).expect("pixel").red() == 255
                && page.pixel(x, y).expect("pixel").blue() == 255)
        ),
        "a /None fill marked the page"
    );
}

#[test]
fn a_separation_image_samples_its_procedure_and_runs_again() {
    // The procedure is sampled on gs's 512-point grid, once an image (gs
    // samples it once at setcolorspace), and the image painted after; the
    // operand-form image stays DeviceGray and calls nothing. A calculator
    // function is never called.
    let data = "00ff";
    let img = format!(
        "<< /ImageType 1 /Width 2 /Height 1 /BitsPerComponent 8 /Decode [0 1] \
         /ImageMatrix [2 0 0 1 0 0] /DataSource <{data}> >> image"
    );
    assert_eq!(
        eval(&format!(
            "{SEP_SAMPLED} setcolorspace /cnt 0 store {img} cnt {img} cnt \
             2 1 8 [2 0 0 1 0 0] <{data}> image cnt count"
        )),
        ["512", "1024", "1024", "3"]
    );
    assert_eq!(
        eval(&format!(
            "/cnt 0 def /K {{/cnt cnt 1 add store}} def {SEP_CALC} setcolorspace {img} cnt count"
        )),
        ["0", "1"]
    );
    // An error in the procedure (here at a tint below the 1.0 setcolorspace
    // runs it at) stops `image` with its dictionary on the stack.
    let (e, stack) = fails(&format!(
        "[/Separation /S /DeviceRGB {{0.5 lt {{(a) (b) (c)}} {{0 0 0}} ifelse /x pop}}]          setcolorspace {img}"
    ));
    assert_eq!(e, PsError::Typecheck);
    assert_eq!(stack.first().map(String::as_str), Some("-dict-"));
}

#[test]
fn a_separation_images_calculator_operations_are_charged() {
    // 4096 cells through a calculator function of about 400 operations each
    // (a repeat loop): some 1.6 million steps, past a 200 000-step cap.
    let data: String = (0..4096).map(|i| format!("{:02x}", i % 256)).collect();
    let mut it = run(&format!(
        "[/Separation /S /DeviceRGB {{200 {{dup pop}} repeat dup dup}}] setcolorspace \
         /d <{data}> def"
    ));
    it.set_limits(Limits::none().with_max_steps(200_000))
        .expect("no memory limit");
    let err = it
        .run_str(
            "64 64 scale << /ImageType 1 /Width 64 /Height 64 /BitsPerComponent 8 \
             /Decode [0 1] /ImageMatrix [64 0 0 64 0 0] /DataSource d >> image 1 pop",
        )
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

#[test]
fn a_step_limit_stops_a_separation_images_sampling_run() {
    let mut it = run(&format!("{SEP_SAMPLED} setcolorspace"));
    it.set_limits(Limits::none().with_max_steps(2_000))
        .expect("no memory limit");
    // 512 calls of a procedure of a dozen steps: past 2000 steps.
    let err = it
        .run_str(&sep_image("00ff"))
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

// ------------------------------------------------------- gs, where installed

/// One program per line of `tests/data/devicen_cases.txt`, run by gs and by
/// pscat: each prints the verdict and the top of the operand stack (numbers
/// to four places for a real, a dictionary as `<dict>`, an array as its
/// length), so the two outputs are compared line for line.
#[test]
fn ghostscript_gives_the_same_answers() {
    if !common::gs_available() {
        return;
    }
    let data = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/devicen_cases.txt"
    ))
    .expect("cases");
    let cases: Vec<&str> = data
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(cases.len() > 150, "{} cases", cases.len());
    let mut program = String::from(
        "/PO { dup type /integertype eq { =only } { dup type /realtype eq \
         { 10000 mul round cvi =only (r) print } { dup type /nametype eq { =only } \
         { dup type /booleantype eq { =only } { dup type /stringtype eq { print } \
         { dup type /dicttype eq { pop (<dict>) print } \
         { dup type /arraytype eq 1 index type /packedarraytype eq or \
         { dup xcheck { (P) } { (A) } ifelse print length =only } { pop (_) print } ifelse } \
         ifelse } ifelse } ifelse } ifelse } ifelse } ifelse } def\n\
         /T { gsave stopped { (ERR ) print $error /errorname get 64 string cvs print \
         ( ostack=) print count =only } { (ok ) print count =only } ifelse \
         ( | ) print count 8 gt { count 8 sub { pop } repeat } if \
         count array astore { PO ( ) print } forall () = clear grestore } def\n\
         /RGB { currentrgbcolor } def\n\
         /cnt 0 def /K { /cnt cnt 1 add store } def\n\
         /dn2 { [/DeviceN [/A /B] /DeviceRGB {add 2 div dup 0.5 mul 1 index 0.25 mul}] } def\n\
         /dn2s { [/DeviceN [/A /B] /DeviceRGB {K add 2 div dup 0.5 mul 1 index 0.25 mul}] } def\n\
         /sp1 { [/Separation /Foo /DeviceRGB {dup 0.5 mul exch dup 0.25 mul exch 0.8 mul}] } def\n\
         /sp1s { [/Separation /Foo /DeviceRGB {K dup 0.5 mul exch dup 0.25 mul exch 0.8 mul}] } def\n",
    );
    for case in &cases {
        program.push_str(&format!("{{ /cnt 0 store {case} }} T\n"));
    }
    let dir = common::scratch_dir("pscat-devicen-gs");
    let file = dir.join("cases.ps");
    std::fs::write(&file, &program).expect("write");
    let gs = std::process::Command::new("gs")
        .args(["-q", "-dNODISPLAY", "-dBATCH", "-dNOSAFER"])
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .output_deadline()
        .expect("run gs");
    let ours = std::process::Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(["--headless"])
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .output_deadline()
        .expect("run pscat");
    let gs_lines = String::from_utf8_lossy(&gs.stdout).to_string();
    let our_lines = String::from_utf8_lossy(&ours.stdout).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    let (g, o): (Vec<_>, Vec<_>) = (gs_lines.lines().collect(), our_lines.lines().collect());
    assert_eq!(
        g.len(),
        o.len(),
        "gs:\n{}\npscat:\n{}",
        &gs_lines[..gs_lines.len().min(2000)],
        &our_lines[..our_lines.len().min(2000)]
    );
    // Every case that differs, so one run on another gs names them all.
    let differ: Vec<String> = cases
        .iter()
        .enumerate()
        .filter(|(i, _)| g[*i] != o[*i])
        .map(|(i, case)| format!("case {i}: {case}\n  gs:    {}\n  pscat: {}", g[i], o[i]))
        .collect();
    assert!(
        differ.is_empty(),
        "{} cases differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

/// Pixels of `program` on a `w` x `h` page from gs (`ppmraw`, 72 dpi), top
/// row first.
fn gs_pixels(program: &str, w: u32, h: u32) -> Vec<u8> {
    let dir = common::scratch_dir("pscat-devicen-pixels");
    let file = dir.join("t.ps");
    std::fs::write(&file, program).expect("write");
    let out = dir.join("t.ppm");
    let status = std::process::Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=ppmraw",
            "-r72",
            &format!("-g{w}x{h}"),
        ])
        .arg(format!("-sOutputFile={}", out.display()))
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run gs");
    assert!(status.success(), "gs rejected the program");
    let ppm = std::fs::read(&out).expect("gs output");
    let _ = std::fs::remove_dir_all(&dir);
    let len = (w * h * 3) as usize;
    ppm[ppm.len() - len..].to_vec()
}

/// A 64 x 20 image row of `n`-component samples, `bytes` per sample.
fn image_row(n: usize, data: &str) -> String {
    let decode = vec!["0 1"; n].join(" ");
    format!(
        "gsave 64 20 scale << /ImageType 1 /Width 64 /Height 1 /BitsPerComponent 8 \
         /Decode [{decode}] /ImageMatrix [64 0 0 1 0 0] /DataSource <{data}> >> image grestore"
    )
}

#[test]
fn ghostscript_paints_the_same() {
    if !common::gs_available() {
        return;
    }
    let ramp2: String = (0..64)
        .map(|i| format!("{:02x}{:02x}", i * 4, 255 - i * 4))
        .collect();
    let ramp3: String = (0..64)
        .map(|i| format!("{:02x}{:02x}{:02x}", i * 4, 255 - i * 4, (i * 12) % 256))
        .collect();
    let ramp4: String = (0..64)
        .map(|i| {
            format!(
                "{:02x}{:02x}{:02x}{:02x}",
                i * 4,
                255 - i * 4,
                (i * 12) % 256,
                (i * 28) % 256
            )
        })
        .collect();
    let indices: String = (0..64).map(|i| format!("{:02x}", i % 4)).collect();
    let calc = "[/DeviceN [/Cyan /Spot] /DeviceRGB \
                {2 copy mul 1 exch sub 3 1 roll 0.8 mul 1 exch sub exch 1 exch sub exch 3 -1 roll}]";
    let sampled = "[/DeviceN [/Cyan /Spot] /DeviceRGB \
                {2 copy mul 1 exch sub 3 1 roll 0.8 mul 1 exch sub exch 1 exch sub exch 3 -1 roll /x pop}]";
    let d3 = "[/DeviceN [/A /B /C] /DeviceRGB {3 copy add add 3 div 4 1 roll mul 1 exch sub}]";
    let d4 = "[/DeviceN [/A /B /C /D] /DeviceRGB \
              {4 copy add add add 4 div 5 1 roll mul mul mul 1 exch sub 1 index 0.5 mul}]";
    let swatches = "0 1 7 { /i exch def i 8 div 0.125 add i 2 mod 0.6 mul 0.2 add setcolor \
                    i 8 mul 0 8 20 rectfill } for";
    let axial = |space: &str| {
        format!(
            "<< /ShadingType 2 /ColorSpace {space} /Coords [0 0 64 0] \
             /Function << /FunctionType 2 /Domain [0 1] /C0 [0 1] /C1 [1 0] /N 1 >> >> shfill"
        )
    };
    // (what, program, tolerance). Fills and images agree to a level; gs's
    // shadings are its own smooth approximation (as for a device space).
    let cases: Vec<(&str, String, u8)> = vec![
        ("calculator fills", format!("{calc} setcolorspace {swatches}"), 1),
        ("sampled fills", format!("{sampled} setcolorspace {swatches}"), 1),
        ("calculator image", format!("{calc} setcolorspace {}", image_row(2, &ramp2)), 1),
        ("sampled image", format!("{sampled} setcolorspace {}", image_row(2, &ramp2)), 2),
        ("three-component image", format!("{d3} setcolorspace {}", image_row(3, &ramp3)), 1),
        ("four-component image", format!("{d4} setcolorspace {}", image_row(4, &ramp4)), 1),
        (
            "indexed image and fills",
            format!(
                "[/Indexed [/DeviceN [/A /B] /DeviceRGB {{2 copy mul 3 1 roll}}] 3 <00ff 8080 ff40 2020>] \
                 setcolorspace {} 0 1 3 {{ dup setcolor 16 mul 0 16 10 rectfill }} for",
                image_row(1, &indices).replace("[0 1]", "[0 255]")
            ),
            0,
        ),
        ("calculator axial", axial(calc), 4),
        ("sampled axial", axial(sampled), 4),
        (
            "all and none",
            "[/DeviceN [/All] /DeviceRGB {pop 1 0 0}] setcolorspace 0.3 setcolor 0 0 32 20 rectfill \
             [/DeviceN [/None /B] /DeviceRGB {0 3 1 roll}] setcolorspace 0.3 0.4 setcolor 32 0 32 20 rectfill"
                .to_string(),
            1,
        ),
    ];
    for (what, body, tolerance) in cases {
        let (w, h) = (64, 20);
        let gs = gs_pixels(&format!("%!PS\n{body}\nshowpage\n"), w, h);
        let mut it = Interp::with_page(w, h).expect("page");
        it.run_str(&format!("{body}\nshowpage\n"))
            .unwrap_or_else(|e| panic!("pscat failed: {}", it.error_report(&e)));
        let page = it.gfx().pages().last().expect("a page");
        let mut worst = 0u8;
        for y in 0..h {
            for x in 0..w {
                let p = page.pixel(x, y).expect("pixel");
                let at = ((y * w + x) * 3) as usize;
                for (c, v) in [p.red(), p.green(), p.blue()].into_iter().enumerate() {
                    worst = worst.max(v.abs_diff(gs[at + c]));
                }
            }
        }
        assert!(worst <= tolerance, "{what}: off by {worst}");
    }
}

#[test]
fn ghostscript_paints_separations_the_same() {
    if !common::gs_available() {
        return;
    }
    let ramp: String = (0..64).map(|i| format!("{:02x}", i * 4)).collect();
    let nibbles: String = (0..64).map(|i| format!("{:x}", i % 16)).collect();
    let sampled = "[/Separation /Spot /DeviceRGB {dup 0.5 mul exch dup mul 1 exch sub 0.3 /x pop}]";
    let gray = "[/Separation /Spot /DeviceGray {dup mul 1 exch sub /x pop}]";
    let ground = "1 0 0 setrgbcolor 0 0 64 40 rectfill";
    // (what, program, tolerance) on a 64 x 40 red page.
    let cases: Vec<(&str, String, u8)> = vec![
        (
            "calculator image",
            format!("{SEP_CALC} setcolorspace {}", sep_image(&ramp)),
            1,
        ),
        (
            "sampled image",
            format!("{sampled} setcolorspace {}", sep_image(&ramp)),
            1,
        ),
        (
            "sampled image over gray",
            format!("{gray} setcolorspace {}", sep_image(&ramp)),
            1,
        ),
        (
            "inverted decode",
            format!(
                "{SEP_CALC} setcolorspace {}",
                sep_image(&ramp).replace("[0 1]", "[1 0]")
            ),
            1,
        ),
        (
            "four-bit image",
            format!(
                "{sampled} setcolorspace {}",
                sep_image(&nibbles).replace("/BitsPerComponent 8", "/BitsPerComponent 4")
            ),
            1,
        ),
        (
            "Illustrator's registration colour",
            format!(
                "[/Separation /All /DeviceCMYK {{dup dup dup}}] setcolorspace {} \
                 0.3 setcolor 0 20 64 20 rectfill",
                sep_image(&ramp)
            ),
            1,
        ),
        (
            "all fills",
            "[/Separation /All /DeviceRGB {pop 0 0 1}] setcolorspace 0 0 10 40 rectfill \
             0.25 setcolor 10 0 10 40 rectfill 0.5 setcolor 20 0 10 40 rectfill \
             1 setcolor 30 0 10 40 rectfill 0 setcolor 40 0 10 40 rectfill"
                .to_string(),
            1,
        ),
        (
            "none marks nothing",
            format!(
                "[/Separation (None) /DeviceRGB {{pop 0 0 1}}] setcolorspace {} 0.5 setcolor \
                 0 0 10 10 rectfill 20 0 10 10 rectstroke 30 0 10 10 rectclip 30 0 moveto \
                 /Helvetica 20 selectfont (W) show initclip \
                 gsave 40 0 translate 20 20 scale 2 1 false [2 0 0 1 0 0] {{<00>}} imagemask grestore",
                sep_image(&ramp)
            ),
            0,
        ),
        (
            "spot fills as before",
            format!(
                "{SEP_CALC} setcolorspace 0.3 setcolor 0 0 30 40 rectfill \
                 {sampled} setcolorspace 0.7 setcolor 30 0 30 40 rectfill"
            ),
            1,
        ),
        (
            "the operand-form image is gray",
            format!(
                "{sampled} setcolorspace gsave 64 20 scale 64 1 8 [64 0 0 1 0 0] <{ramp}> image grestore"
            ),
            1,
        ),
    ];
    for (what, body, tolerance) in cases {
        let (w, h) = (64, 40);
        let gs = gs_pixels(&format!("%!PS\n{ground} {body}\nshowpage\n"), w, h);
        let mut it = Interp::with_page(w, h).expect("page");
        it.run_str(&format!("{ground} {body}\nshowpage\n"))
            .unwrap_or_else(|e| panic!("pscat failed: {}", it.error_report(&e)));
        let page = it.gfx().pages().last().expect("a page");
        let mut worst = 0u8;
        for y in 0..h {
            for x in 0..w {
                let p = page.pixel(x, y).expect("pixel");
                let at = ((y * w + x) * 3) as usize;
                for (c, v) in [p.red(), p.green(), p.blue()].into_iter().enumerate() {
                    worst = worst.max(v.abs_diff(gs[at + c]));
                }
            }
        }
        assert!(worst <= tolerance, "{what}: off by {worst}");
    }
}

// ------------------------------------------- Indexed and Pattern bases (#1639)

/// A Separation space over RGB whose tint transform is a calculator function
/// that reads one input: `(0.8t, 0.3t, 0.5t)`.
const SEP_LINEAR: &str =
    "[/Separation /Foo /DeviceRGB {dup 0.8 mul exch dup 0.3 mul exch 0.5 mul}]";

/// The same transform with a store in it, so it is sampled.
const SEP_LINEAR_S: &str = "[/Separation /Foo /DeviceRGB \
                            {/cnt cnt 1 add store dup 0.8 mul exch dup 0.3 mul exch 0.5 mul}]";

/// An uncoloured 8-point tile that fills its whole cell.
const PAT: &str = "<< /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 8 8] /XStep 8 \
                   /YStep 8 /PaintProc { pop 0 0 8 8 rectfill } >> matrix makepattern";

/// The page pixel at PostScript point `(x, y)` on the 100-point test page.
fn rgb_at(it: &Interp, x: u32, y: u32) -> (u8, u8, u8) {
    let p = it.gfx().pixmap.pixel(x, 99 - y).expect("pixel");
    (p.red(), p.green(), p.blue())
}

#[test]
fn an_indexed_space_over_a_separation_converts_its_entries_once() {
    // Index 2 is byte 0xaa = 2/3 of the tint, through (0.8t, 0.3t, 0.5t).
    assert_eq!(
        eval(&format!(
            "[/Indexed {SEP_LINEAR} 3 <00 55 aa ff>] setcolorspace 2 setcolor \
             currentcolor currentrgbcolor"
        )),
        ["2", "0.53333336", "0.2", "0.33333334"]
    );
    // Sampled: the base is sampled at setcolorspace (gs: 512 calls), and
    // setcolor calls nothing.
    assert_eq!(
        eval(&format!(
            "/cnt 0 def [/Indexed {SEP_LINEAR_S} 3 <00 55 aa ff>] setcolorspace cnt 2 setcolor cnt"
        )),
        ["512", "512"]
    );
    // ... every time, with no same-space shortcut.
    assert_eq!(
        eval(&format!(
            "/cnt 0 def [/Indexed {SEP_LINEAR_S} 1 <00 ff>] setcolorspace \
             [/Indexed {SEP_LINEAR_S} 1 <00 ff>] setcolorspace cnt"
        )),
        ["1024"]
    );
    // `/All` entries are 1 - tint gray; `/None` ones black. gs samples the
    // procedure for both at setcolorspace (512 calls); pscat calls it for
    // neither (notes/1639-indexed-separation-pattern-devicen.md).
    assert_eq!(
        eval(
            "/cnt 0 def [/Indexed [/Separation /All /DeviceRGB {/cnt cnt 1 add store pop 1 0 1}] \
             3 <00 55 aa ff>] setcolorspace 1 setcolor cnt currentcolor currentrgbcolor"
        ),
        ["0", "1", "0.6666666", "0.6666666", "0.6666666"]
    );
    assert_eq!(
        eval(
            "[/Indexed [/Separation (None) /DeviceRGB {pop 1 0 1}] 3 <00 55 aa ff>] setcolorspace \
             1 setcolor currentcolor currentrgbcolor"
        ),
        ["1", "0.0", "0.0", "0.0"]
    );
    // Checked in gs's order: the hival, the lookup, then the base, then the
    // lookup's length.
    for (src, want) in [
        (
            "[/Indexed [/Separation /Foo /Bogus {}] -1 <00>]",
            PsError::Rangecheck,
        ),
        (
            "[/Indexed [/Separation /Foo /Bogus {}] /x <00>]",
            PsError::Typecheck,
        ),
        (
            "[/Indexed [/Separation /Foo /Bogus {}] 1 <00>]",
            PsError::Undefined("Bogus".into()),
        ),
        (
            "[/Indexed [/Separation /Foo /DeviceRGB {}] 3 <00 55 aa>]",
            PsError::Rangecheck,
        ),
        (
            "[/Indexed [/Separation /Foo /DeviceRGB] 3 <00 55 aa ff>]",
            PsError::Rangecheck,
        ),
        (
            "[/Indexed [/Separation 5 /DeviceRGB {}] 3 <00 55 aa ff>]",
            PsError::Typecheck,
        ),
        (
            "[/Indexed [/Separation /Foo /DeviceRGB 5] 3 <00 55 aa ff>]",
            PsError::Typecheck,
        ),
        (
            "[/Indexed [/Separation /Foo [] {}] 3 <00 55 aa ff>]",
            PsError::Rangecheck,
        ),
        (
            "[/Indexed [/Separation /Foo [/Separation /B /DeviceRGB {}] {}] 3 <00 55 aa ff>]",
            PsError::Rangecheck,
        ),
        (
            "[/Indexed [/Separation /Foo [/Indexed /DeviceRGB 1 <000000ffffff>] {}] 3 <00 55 aa ff>]",
            PsError::Typecheck,
        ),
    ] {
        let (e, stack) = fails(&format!("{src} setcolorspace"));
        assert_eq!(e, want, "{src}");
        assert_eq!(stack.len(), 1, "{src}: the operand stays: {stack:?}");
    }
}

#[test]
fn an_indexed_space_over_a_separation_that_marks_nothing_marks_nothing() {
    // A /None base: fills, strokes, text, image masks and images leave the
    // page alone (gs-pinned by `ghostscript_paints_indexed_and_pattern_bases_the_same`).
    let it = run("1 0 0 setrgbcolor 0 0 100 100 rectfill \
         [/Indexed [/Separation /None /DeviceRGB {pop 0 1 0}] 3 <00 55 aa ff>] setcolorspace 2 setcolor \
         0 0 20 20 rectfill 30 0 20 20 rectstroke /Helvetica 20 selectfont 60 2 moveto (W) show \
         gsave 80 0 translate 20 20 scale << /ImageType 1 /Width 4 /Height 1 /BitsPerComponent 8 \
         /Decode [0 255] /ImageMatrix [4 0 0 1 0 0] /DataSource <00010203> >> image grestore");
    for y in (0..100).step_by(7) {
        for x in (0..100).step_by(7) {
            assert_eq!(rgb_at(&it, x, y), (255, 0, 0), "({x}, {y})");
        }
    }
}

#[test]
fn indexed_over_a_separation_is_charged_against_the_step_limit() {
    // A sampled base: 512 calls past a 2000-step cap.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("/cnt 0 def").expect("define");
    it.set_limits(Limits::none().with_max_steps(2_000))
        .expect("no memory limit");
    let err = it
        .run_str(&format!(
            "[/Indexed {SEP_LINEAR_S} 255 <{}>] setcolorspace",
            "00".repeat(256)
        ))
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // 4096 entries through a calculator function of 30-odd operations.
    let lookup = "ff".repeat(4096);
    let sep = "[/Separation /Foo /DeviceRGB {dup dup 0.5 mul exch 0.5 mul 0.25 add exch dup mul \
               3 1 roll 2 copy mul 3 1 roll 2 copy add 3 1 roll 2 copy sub abs 3 1 roll pop pop pop \
               dup 0.5 mul exch dup mul 1 exch sub 0.3}]";
    let mut it = run(&format!("/s [/Indexed {sep} 4095 <{lookup}>] def"));
    it.set_limits(Limits::none().with_max_steps(20_000))
        .expect("no memory limit");
    let err = it
        .run_str("s setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // `/All` and `/None` read no function but still convert every entry.
    for colorant in ["/All", "/None"] {
        let mut it = run(&format!(
            "/s [/Indexed [/Separation {colorant} /DeviceRGB {{pop 0 0 0}}] 4095 <{lookup}>] def"
        ));
        it.set_limits(Limits::none().with_max_steps(20))
            .expect("no memory limit");
        let err = it
            .run_str("s setcolorspace")
            .expect_err("over the step limit");
        assert_eq!(err, PsError::StepsExceeded, "{colorant}");
        assert!(it.steps_used() > 0);
        it.set_limits(Limits::none()).expect("no limits");
        it.run_str("currentcolorspace 0 get").expect("readback");
        assert_eq!(
            it.operand_stack().last().expect("space").repr(),
            "/DeviceGray",
            "{colorant}: nothing installed"
        );
    }
}

#[test]
fn a_pattern_space_over_devicen_takes_its_components_through_the_function() {
    // (0.2 + 0.8) / 2 = 0.5, half that, and a quarter of it: 0.5 0.25 0.125.
    let it = run(&format!(
        "[/Pattern {DN2}] setcolorspace {PAT} /p exch def 0.2 0.8 p setcolor \
         currentcolor 0 0 32 32 rectfill"
    ));
    let stack: Vec<String> = it.operand_stack().iter().map(|o| o.repr()).collect();
    assert_eq!(&stack[..2], ["0.2", "0.8"], "{stack:?}");
    assert_eq!(stack.len(), 3, "the pattern follows the components");
    assert_eq!(rgb_at(&it, 4, 4), (128, 64, 32));
    // The space reads back as given, and setcolor on a coloured pattern
    // takes none of them.
    assert_eq!(
        eval(&format!(
            "[/Pattern {DN2}] setcolorspace currentcolorspace 1 get 1 get"
        )),
        ["[/A /B]"]
    );
    let it = run(&format!(
        "[/Pattern {DN2}] setcolorspace << /PatternType 1 /PaintType 1 /TilingType 1 \
         /BBox [0 0 8 8] /XStep 8 /YStep 8 /PaintProc {{ pop 0 1 0 setrgbcolor 0 0 8 8 rectfill }} >> \
         matrix makepattern setcolor 0 0 32 32 rectfill"
    ));
    assert_eq!(rgb_at(&it, 4, 4), (0, 255, 0));
    // setpattern in a DeviceN space makes it the pattern's base (gs).
    let it = run(&format!(
        "{DN2} setcolorspace {PAT} /p exch def 0.2 0.8 p setpattern currentcolorspace 0 32 32 32 rectfill"
    ));
    assert_eq!(rgb_at(&it, 4, 36), (128, 64, 32));
    assert_eq!(
        eval(&format!(
            "{DN2} setcolorspace 0.2 0.8 {PAT} setpattern currentcolorspace 0 get"
        )),
        ["/Pattern"]
    );
}

#[test]
fn a_pattern_over_devicen_checks_and_calls_what_gs_does() {
    // Sampled at setcolorspace, every time (gs: 1296 calls), never in
    // setcolor.
    assert_eq!(
        eval(&format!(
            "{DN2S} /b exch def [/Pattern b] setcolorspace cnt [/Pattern b] setcolorspace cnt \
             {PAT} 0.2 0.8 3 -1 roll setcolor cnt"
        )),
        ["1296", "2592", "2592"]
    );
    // setcolor checks every operand before it takes any.
    let (e, stack) = fails(&format!(
        "[/Pattern {DN2}] setcolorspace {PAT} /p exch def (a) 0.8 p setcolor"
    ));
    assert_eq!(e, PsError::Typecheck);
    assert_eq!(stack.len(), 3, "{stack:?}");
    let (e, stack) = fails(&format!(
        "[/Pattern {DN2}] setcolorspace {PAT} /p exch def 0.8 p setcolor"
    ));
    assert_eq!(e, PsError::StackUnderflow);
    assert_eq!(stack.len(), 2, "{stack:?}");
    // Components are clamped to 0..1.
    let it = run(&format!(
        "[/Pattern {DN2}] setcolorspace {PAT} /p exch def 5 7 p setcolor 0 0 8 8 rectfill"
    ));
    assert_eq!(rgb_at(&it, 4, 4), (255, 128, 64));
    // A space with more than four colorants takes all of them, and the
    // alternate says how it paints: three colorants over gray are gray.
    let it = run(&format!(
        "[/Pattern [/DeviceN [/A /B /C /D /E] /DeviceRGB {{pop pop pop pop 0.5 0.25 0.75}}]] \
         setcolorspace {PAT} /p exch def 0 0 0 0 1 p setcolor 0 0 8 8 rectfill \
         [/Pattern [/DeviceN [/A /B /C] /DeviceGray {{pop pop pop 0.5}}]] setcolorspace \
         0 0 0 p setcolor 8 0 8 8 rectfill"
    ));
    assert_eq!(rgb_at(&it, 4, 4), (128, 64, 191));
    assert_eq!(rgb_at(&it, 12, 4), (128, 128, 128));
    // The base is checked as setcolorspace checks it.
    for (base, want) in [
        ("[/DeviceN [/A] /DeviceRGB]", PsError::Rangecheck),
        ("[/DeviceN [/A] /Foo {}]", PsError::Undefined("Foo".into())),
        ("[/DeviceN [] /DeviceRGB {}]", PsError::Typecheck),
        ("[/DeviceN [/A] /DeviceRGB 5]", PsError::Typecheck),
        ("[/Separation /A /DeviceRGB]", PsError::Rangecheck),
        ("[/Separation 5 /DeviceRGB {}]", PsError::Typecheck),
        ("[/Pattern]", PsError::Typecheck),
    ] {
        let (e, stack) = fails(&format!("[/Pattern {base}] setcolorspace"));
        assert_eq!(e, want, "{base}");
        assert_eq!(stack.len(), 1, "{base}: the operand stays: {stack:?}");
    }
}

#[test]
fn a_pattern_over_a_separation_paints_through_its_function() {
    // Spot: (0.8t, 0.3t, 0.5t) at 0.5, from a calculator function and from a
    // sampled procedure (512 calls at setcolorspace, none in setcolor).
    let it = run(&format!(
        "[/Pattern {SEP_LINEAR}] setcolorspace {PAT} /p exch def 0.5 p setcolor 0 0 8 8 rectfill"
    ));
    assert_eq!(rgb_at(&it, 4, 4), (102, 38, 64));
    assert_eq!(
        eval(&format!(
            "/cnt 0 def [/Pattern {SEP_LINEAR_S}] setcolorspace cnt {PAT} 0.5 exch setcolor cnt"
        )),
        ["512", "512"]
    );
    // `/All` is 1 - tint gray, `/None` black, neither calls the procedure
    // (gs raises `unregistered` at the first mark in a /None base).
    let it = run(&format!(
        "/cnt 0 def [/Pattern [/Separation /All /DeviceRGB {{/cnt cnt 1 add store pop 1 0 0}}]] \
         setcolorspace {PAT} /p exch def 0.3 p setcolor 0 0 8 8 rectfill \
         [/Pattern [/Separation /None /DeviceRGB {{pop 1 0 0}}]] setcolorspace \
         0.3 p setcolor 8 0 8 8 rectfill cnt"
    ));
    assert_eq!(it.operand_stack()[0].repr(), "0");
    assert_eq!(rgb_at(&it, 4, 4), (179, 179, 179));
    assert_eq!(rgb_at(&it, 12, 4), (0, 0, 0));
    // The tint reads back as set in a /None base, too (Codex round 1 on #1659).
    assert_eq!(
        eval(&format!(
            "[/Pattern [/Separation /None /DeviceRGB {{pop 1 0 0}}]] setcolorspace \
             {PAT} 0.4 exch setcolor currentcolor pop"
        )),
        ["0.4"]
    );
}

#[test]
fn a_patterns_calculator_operations_are_charged() {
    // About 900 calculator operations a colour, 1000 colours: far past a
    // 100 000-step cap. The space is made before the cap is set.
    let space = "[/DeviceN [/A] /DeviceRGB {pop 0 300 {1 add 0.5 mul} repeat dup dup}]";
    let mut it = run(&format!(
        "[/Pattern {space}] setcolorspace {PAT} /p exch def"
    ));
    it.set_limits(Limits::none().with_max_steps(100_000))
        .expect("no memory limit");
    let err = it
        .run_str("1000 { 0.5 p setcolor } repeat")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // A refused setcolor leaves its operands and the colour as they were.
    let mut it = run(&format!(
        "[/Pattern {space}] setcolorspace {PAT} /p exch def 0.3 p setcolor"
    ));
    it.run_str("clear").expect("clear");
    it.set_limits(Limits::none().with_max_steps(300))
        .expect("no memory limit");
    let err = it
        .run_str("0.5 p setcolor")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no limits");
    assert_eq!(
        it.operand_stack().len(),
        2,
        "the components and the pattern stay"
    );
    it.run_str("currentcolor pop").expect("readback");
    assert_eq!(
        it.operand_stack().last().expect("component").repr(),
        "0.3",
        "the colour was not changed"
    );
    // Reading a procedure of 200 000 elements to see if it is a calculator
    // function is charged a step per 64 of them, here too.
    let mut it = run(
        "/p [ 100000 { 0 /pop cvx } repeat ] cvx def /s [/Pattern [/DeviceN [/A] /DeviceGray /p load]] def",
    );
    it.set_limits(Limits::none().with_max_steps(2_000))
        .expect("no memory limit");
    let err = it
        .run_str("s setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // The names and attribute entries read checking the base are charged, a
    // step per 64: a 3000-entry `/Colorants` dictionary is 47 steps.
    let mut it = run(
        "/cs 3000 dict def 0 1 2999 { 20 string cvs cvn cs exch /DeviceRGB put } for \
         /s [/Pattern [/DeviceN [/A] /DeviceRGB {pop 0 0 0} << /Colorants cs >>]] def",
    );
    it.set_limits(Limits::none().with_max_steps(30))
        .expect("no memory limit");
    let err = it
        .run_str("s setcolorspace")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // A sampling run stops at the cap too.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("/cnt 0 def").expect("define");
    it.set_limits(Limits::none().with_max_steps(5_000))
        .expect("no memory limit");
    let err = it
        .run_str(&format!("[/Pattern {DN2S}] setcolorspace"))
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

/// `cases` (what, program, tolerance) painted on a `w` x `h` page over `ground`
/// by gs and by pscat, pixel for pixel.
fn assert_paints_like_gs<S: AsRef<str>>(cases: Vec<(S, String, u8)>, w: u32, h: u32, ground: &str) {
    for (what, body, tolerance) in cases {
        let what = what.as_ref();
        let gs = gs_pixels(&format!("%!PS\n{ground} {body}\nshowpage\n"), w, h);
        let mut it = Interp::with_page(w, h).expect("page");
        it.run_str(&format!("{ground} {body}\nshowpage\n"))
            .unwrap_or_else(|e| panic!("pscat failed for {what}: {}", it.error_report(&e)));
        let page = it.gfx().pages().last().expect("a page");
        let mut worst = 0u8;
        for y in 0..h {
            for x in 0..w {
                let p = page.pixel(x, y).expect("pixel");
                let at = ((y * w + x) * 3) as usize;
                for (c, v) in [p.red(), p.green(), p.blue()].into_iter().enumerate() {
                    worst = worst.max(v.abs_diff(gs[at + c]));
                }
            }
        }
        assert!(worst <= tolerance, "{what}: off by {worst}");
    }
}

/// A four-sample, 20-point-high Indexed image row at the origin.
const INDEX_ROW: &str = "gsave 20 20 scale << /ImageType 1 /Width 4 /Height 1 /BitsPerComponent 8 \
                         /Decode [0 255] /ImageMatrix [4 0 0 1 0 0] /DataSource <00010203> >> image grestore";

#[test]
fn ghostscript_paints_indexed_and_pattern_bases_the_same() {
    if !common::gs_available() {
        return;
    }
    let sampled =
        "[/Separation /Foo /DeviceRGB {dup 0.8 mul exch dup 0.3 mul exch 0.5 mul /x pop}]";
    let all = "[/Separation /All /DeviceRGB {pop 0 1 0}]";
    let none = "[/Separation (None) /DeviceRGB {pop 0 1 0}]";
    let index = |base: &str| format!("[/Indexed {base} 3 <00 55 aa ff>] setcolorspace");
    let fills = "1 setcolor 0 0 20 20 rectfill 2 setcolor 20 0 20 20 rectfill \
                 3 setcolor 40 0 20 20 rectfill";
    let image_at = |x: u32| format!("gsave {x} 20 translate {INDEX_ROW} grestore");
    let dn_calc = "[/DeviceN [/A /B] /DeviceRGB {2 copy mul 3 1 roll}]";
    let dn_sampled = "[/DeviceN [/A /B] /DeviceRGB {2 copy mul 3 1 roll /x pop}]";
    let tile = |base: &str, comps: &str| {
        format!(
            "[/Pattern {base}] setcolorspace {PAT} /p exch def {comps} p setcolor 0 40 64 20 rectfill"
        )
    };
    let cases: Vec<(&str, String, u8)> = vec![
        (
            "calculator fills and image",
            format!("{} {fills} {}", index(SEP_LINEAR), image_at(60)),
            1,
        ),
        (
            "sampled fills and image",
            format!("{} {fills} {}", index(sampled), image_at(60)),
            1,
        ),
        (
            "all fills and image",
            format!("{} {fills} {}", index(all), image_at(60)),
            1,
        ),
        (
            "none marks nothing, whatever the operator",
            format!(
                "{} 2 setcolor 0 0 20 20 rectfill 30 0 20 20 rectstroke /Helvetica 20 selectfont \
                 60 2 moveto (W) show {} gsave 80 60 translate 20 20 scale 2 1 false \
                 [2 0 0 1 0 0] {{<00>}} imagemask grestore",
                index(none),
                image_at(60),
            ),
            0,
        ),
        (
            "pattern over a calculator DeviceN",
            tile(dn_calc, "0.7 0.4"),
            1,
        ),
        (
            "pattern over a sampled DeviceN",
            tile(dn_sampled, "0.7 0.4"),
            1,
        ),
        (
            "pattern over a calculator Separation",
            tile(SEP_LINEAR, "0.6"),
            1,
        ),
        ("pattern over a sampled Separation", tile(sampled, "0.6"), 1),
        ("pattern over /All", tile(all, "0.3"), 1),
    ];
    assert_paints_like_gs(cases, 100, 100, "1 0 0 setrgbcolor 0 0 100 100 rectfill");
}

// ------------------------------- shadings over a Separation space (#1654)

/// An axial shading over `space`: a one-input ramp, 0 at the left and 1 at
/// the right of the 100-point page.
fn sep_axial(space: &str) -> String {
    format!(
        "<< /ShadingType 2 /ColorSpace {space} /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >>"
    )
}

#[test]
fn a_shading_over_a_separation_paints_through_its_function() {
    // The ramp's colour at tint t is (0.8t, 0.3t, 0.5t): the same shading
    // over RGB, with a function of that shape, paints the same pixels.
    let it = run(&format!("{} shfill", sep_axial(SEP_LINEAR)));
    let rgb = run(
        "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [0.8 0.3 0.5] /N 1 >> >> shfill",
    );
    for x in [0, 25, 50, 75, 99] {
        let (a, b) = (rgb_at(&it, x, 50), rgb_at(&rgb, x, 50));
        for (u, v) in [(a.0, b.0), (a.1, b.1), (a.2, b.2)] {
            assert!(u.abs_diff(v) <= 1, "x={x}: {a:?} against {b:?}");
        }
    }
    assert_eq!(rgb_at(&it, 50, 50), (103, 39, 64));
    // `/All` shades 1 - tint gray; `/None` black over any ground, whatever
    // the alternate (a CMYK zero would be white).
    let it = run(&format!(
        "/cs [/Separation /All /DeviceRGB {{pop 0 1 0}}] def {} shfill",
        sep_axial("cs")
    ));
    assert_eq!(rgb_at(&it, 50, 50), (126, 126, 126));
    assert_eq!(rgb_at(&it, 0, 50), (254, 254, 254));
    for alt in [
        "/DeviceRGB {pop 0 1 0}",
        "/DeviceCMYK {pop 0 0 0 0}",
        "/DeviceGray {pop 1}",
    ] {
        let it = run(&format!(
            "1 0 0 setrgbcolor 0 0 100 100 rectfill {} shfill",
            sep_axial(&format!("[/Separation /None {alt}]"))
        ));
        assert_eq!(rgb_at(&it, 50, 50), (0, 0, 0), "{alt}");
    }
    // All four kinds of shading take the space, and so does a pattern.
    for body in [
        "<< /ShadingType 3 /ColorSpace SP /Coords [50 50 0 50 50 40] /Extend [true true] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> shfill",
        "<< /ShadingType 1 /ColorSpace SP /Matrix [100 0 0 100 0 0] \
         /Function << /FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [2 2] \
         /BitsPerSample 8 /DataSource <00 ff ff 00> >> >> shfill",
        "<< /ShadingType 4 /ColorSpace SP /BitsPerCoordinate 8 /BitsPerComponent 8 /BitsPerFlag 8 \
         /Decode [0 100 0 100 0 1] /DataSource <00000000 00ff00ff 0000ffff> >> shfill",
        "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace SP /Coords [0 0 100 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> >> matrix makepattern \
         setpattern 0 0 100 100 rectfill",
    ] {
        for space in [
            SEP_LINEAR,
            "[/Separation /All /DeviceRGB {pop 0 1 0}]",
            "[/Separation (None) /DeviceRGB {pop 0 1 0}]",
        ] {
            let it = run(&body.replace("SP", space));
            let p = rgb_at(&it, 30, 30);
            assert!(p != (255, 255, 255), "{body}\n{space}: left the page white");
        }
    }
}

#[test]
fn a_shading_over_a_separation_samples_its_procedure_like_devicen() {
    let sh = sep_axial(SEP_LINEAR_S);
    assert_eq!(eval(&format!("/cnt 0 def 7 {sh} shfill cnt")), ["7", "512"]);
    assert_eq!(
        eval(&format!(
            "/cnt 0 def << /PatternType 2 /Shading {sh} >> matrix makepattern type cnt"
        )),
        ["dicttype", "512"]
    );
    // `/All` and `/None` call nothing (gs samples the procedure: 512 calls).
    for colorant in ["/All", "(None)"] {
        assert_eq!(
            eval(&format!(
                "/cnt 0 def {} shfill cnt",
                sep_axial(&format!(
                    "[/Separation {colorant} /DeviceRGB {{/cnt cnt 1 add store pop 0 1 0}}]"
                ))
            )),
            ["0"],
            "{colorant}"
        );
    }
    // A bad space is checked in gs's order and leaves the operand.
    for (space, want) in [
        ("[/Separation /Foo /DeviceRGB]", PsError::Rangecheck),
        (
            "[/Separation /Foo /Bogus {}]",
            PsError::Undefined("Bogus".into()),
        ),
        ("[/Separation 5 /DeviceRGB {}]", PsError::Typecheck),
        ("[/Separation /Foo /DeviceRGB 5]", PsError::Typecheck),
        (
            "[/Separation /Foo [/Separation /B /DeviceRGB {}] {}]",
            PsError::Rangecheck,
        ),
    ] {
        let (e, stack) = fails(&format!("{} shfill", sep_axial(space)));
        assert_eq!(e, want, "{space}");
        assert_eq!(stack.len(), 1, "{space}: the dictionary stays: {stack:?}");
    }
}

#[test]
fn a_shading_over_a_separation_is_charged_against_the_step_limit() {
    // The sampling run: 512 calls past a 2000-step cap.
    let mut it = Interp::with_page(100, 100).expect("page");
    it.run_str("/cnt 0 def").expect("define");
    it.set_limits(Limits::none().with_max_steps(2_000))
        .expect("no memory limit");
    let err = it
        .run_str(&format!("{} shfill", sep_axial(SEP_LINEAR_S)))
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
    // An axial shading's calculator operations, charged before it paints.
    let mut it = run(&format!(
        "/sh {} def",
        sep_axial("[/Separation /Foo /DeviceGray {250 {dup mul} repeat}]")
    ));
    it.set_limits(Limits::none().with_max_steps(5_000))
        .expect("no memory limit");
    let err = it
        .run_str("gsave nulldevice sh shfill grestore")
        .expect_err("over the step limit");
    assert_eq!(err, PsError::StepsExceeded);
    assert!(it.steps_used() > 0);
}

#[test]
fn ghostscript_paints_shadings_over_separations_the_same() {
    if !common::gs_available() {
        return;
    }
    // gs shades with its own smooth approximation, so a shading is never
    // within a level of the exact ramp, whatever the space: the same
    // shadings over DeviceRGB measure 2 (axial), 5 (radial), 10 (function
    // based), 6 (mesh) and 2 (a pattern) off gs on this page.
    let sampled =
        "[/Separation /Foo /DeviceRGB {dup 0.8 mul exch dup 0.3 mul exch 0.5 mul /x pop}]";
    let all = "[/Separation /All /DeviceRGB {pop 0 1 0}]";
    let none = "[/Separation (None) /DeviceRGB {pop 0 1 0}]";
    let ramp = "/Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>";
    let axial = |sp: &str| {
        format!("<< /ShadingType 2 /ColorSpace {sp} /Coords [0 0 64 0] {ramp} >> shfill")
    };
    let radial = |sp: &str| {
        format!(
            "<< /ShadingType 3 /ColorSpace {sp} /Coords [32 20 0 32 20 30] /Extend [true true] {ramp} >> shfill"
        )
    };
    let function = |sp: &str| {
        format!(
            "<< /ShadingType 1 /ColorSpace {sp} /Matrix [64 0 0 40 0 0] /Function << /FunctionType 0 \
             /Domain [0 1 0 1] /Range [0 1] /Size [2 2] /BitsPerSample 8 /DataSource <00 ff ff 00> >> >> shfill"
        )
    };
    let mesh = |sp: &str| {
        format!(
            "<< /ShadingType 4 /ColorSpace {sp} /BitsPerCoordinate 8 /BitsPerComponent 8 /BitsPerFlag 8 \
             /Decode [0 64 0 40 0 1] /DataSource <00000000 00ff00ff 0000ffff 00ff00ff 00ffff00 0000ffff> >> shfill"
        )
    };
    let pattern = |sp: &str| {
        format!(
            "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace {sp} /Coords [0 0 64 0] {ramp} >> >> \
             matrix makepattern setpattern 0 0 64 40 rectfill"
        )
    };
    let mut cases: Vec<(String, String, u8)> = Vec::new();
    for (what, sp) in [
        ("calculator", SEP_LINEAR),
        ("sampled", sampled),
        ("/All", all),
    ] {
        cases.push((format!("axial, {what}"), axial(sp), 3));
        cases.push((format!("radial, {what}"), radial(sp), 6));
        cases.push((format!("function-based, {what}"), function(sp), 11));
        cases.push((format!("mesh, {what}"), mesh(sp), 7));
        cases.push((format!("pattern, {what}"), pattern(sp), 3));
    }
    // `/None`: black. gs fills the axial and mesh shadings and a pattern so;
    // it refuses a radial one (`rangecheck`) and speckles a function-based
    // one with a dark blue.
    cases.push(("axial, /None".into(), axial(none), 0));
    cases.push(("mesh, /None".into(), mesh(none), 0));
    cases.push(("pattern, /None".into(), pattern(none), 0));
    assert_paints_like_gs(cases, 64, 40, "1 0 0 setrgbcolor 0 0 64 40 rectfill");
}

// ------------------------------------------------------ PDF and SVG output

/// The page as PNG, SVG and PDF.
fn three_outputs(src: &str, w: u32, h: u32) -> (tiny_skia::Pixmap, String, Vec<u8>) {
    let mut it = Interp::with_page(w, h).expect("page");
    it.gfx_mut().enable_svg();
    it.gfx_mut().enable_pdf();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    let svg = it.gfx().svg_pages().expect("svg on").remove(0);
    let pdf = it.gfx().pdf_document().expect("pdf on");
    (it.gfx().pixmap.clone(), svg, pdf)
}

/// hayro, an independent PDF rasteriser, on our PDF, over white.
fn hayro_pixels(pdf: &[u8]) -> tiny_skia::Pixmap {
    let doc = hayro::Pdf::new(std::sync::Arc::new(pdf.to_vec())).expect("parse PDF");
    let pages = doc.pages();
    let pm = hayro::render(
        &pages[0],
        &hayro::InterpreterSettings::default(),
        &hayro::RenderSettings {
            x_scale: 1.0,
            y_scale: 1.0,
            ..Default::default()
        },
    );
    let (w, h) = (u32::from(pm.width()), u32::from(pm.height()));
    let bytes = pm.take_u8();
    let mut out = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    for (dst, src) in out.data_mut().chunks_mut(4).zip(bytes.chunks(4)) {
        for c in 0..3 {
            dst[c] = (u16::from(src[c]) + 255 - u16::from(src[3])) as u8;
        }
        dst[3] = 255;
    }
    out
}

/// resvg on our SVG (vector content only: resvg is built without raster
/// decoding), over white, at 1 px per point.
fn resvg_pixels(svg: &str, w: u32, h: u32) -> tiny_skia::Pixmap {
    let options = resvg::usvg::Options {
        dpi: 72.0,
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &options).expect("parse SVG");
    let mut pm = resvg::tiny_skia::Pixmap::new(w, h).expect("pixmap");
    pm.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pm.as_mut(),
    );
    let mut out = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    out.data_mut().copy_from_slice(pm.data());
    out
}

/// Largest per-channel difference over the rows `y0..y1` (top row 0).
fn worst_in_rows(a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap, y0: u32, y1: u32) -> u8 {
    let mut worst = 0u8;
    for y in y0..y1 {
        for x in 0..a.width() {
            let (p, q) = (
                a.pixel(x, y).expect("pixel").demultiply(),
                b.pixel(x, y).expect("pixel").demultiply(),
            );
            for (u, v) in [
                (p.red(), q.red()),
                (p.green(), q.green()),
                (p.blue(), q.blue()),
            ] {
                worst = worst.max(u.abs_diff(v));
            }
        }
    }
    worst
}

#[test]
fn pdf_and_svg_paint_what_the_page_paints() {
    // Three- and four-component images (where a DeviceN sample could be
    // taken for RGB or CMYK), an Indexed image over DeviceN, and an axial
    // shading, top to bottom in 20-point bands.
    let ramp3: String = (0..64)
        .map(|i| format!("{:02x}{:02x}{:02x}", i * 4, 255 - i * 4, (i * 12) % 256))
        .collect();
    let ramp4: String = (0..64)
        .map(|i| {
            format!(
                "{:02x}{:02x}{:02x}{:02x}",
                i * 4,
                255 - i * 4,
                (i * 12) % 256,
                (i * 28) % 256
            )
        })
        .collect();
    let indices: String = (0..64).map(|i| format!("{:02x}", i % 4)).collect();
    let src = format!(
        "gsave 0 60 translate [/DeviceN [/A /B /C] /DeviceRGB {{3 copy add add 3 div 4 1 roll mul 1 exch sub}}] \
         setcolorspace {} grestore \
         gsave 0 40 translate [/DeviceN [/A /B /C /D] /DeviceRGB \
         {{4 copy add add add 4 div 5 1 roll mul mul mul 1 exch sub 1 index 0.5 mul}}] setcolorspace {} grestore \
         gsave 0 20 translate [/Indexed [/DeviceN [/A /B] /DeviceRGB {{2 copy mul 3 1 roll}}] 3 \
         <00ff 8080 ff40 2020>] setcolorspace {} grestore \
         << /ShadingType 2 /ColorSpace [/DeviceN [/A /B] /DeviceRGB {{2 copy mul 3 1 roll}}] \
         /Coords [0 0 64 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0 1] /C1 [1 0] /N 1 >> >> \
         gsave 0 0 64 20 rectclip shfill grestore showpage",
        image_row(3, &ramp3),
        image_row(4, &ramp4),
        image_row(1, &indices).replace("[0 1]", "[0 255]"),
    );
    let (png, svg, pdf) = three_outputs(&src, 64, 80);
    let theirs = hayro_pixels(&pdf);
    for (what, y0, tolerance) in [
        ("three-component image", 0, 1),
        ("four-component image", 20, 1),
        ("indexed image", 40, 1),
        ("axial shading", 60, 4),
    ] {
        let worst = worst_in_rows(&png, &theirs, y0 + 2, y0 + 18);
        assert!(worst <= tolerance, "PDF {what}: off by {worst}");
    }
    let theirs = resvg_pixels(&svg, 64, 80);
    let worst = worst_in_rows(&png, &theirs, 62, 78);
    assert!(worst <= 4, "SVG axial shading: off by {worst}");
}

#[test]
fn pdf_and_svg_paint_separations_as_the_page_does() {
    // A /None mark over a red band, a sampled and a calculator Separation
    // image, and Illustrator's registration colour set after a CMYK colour,
    // bottom to top in 20-point bands.
    let ramp: String = (0..64).map(|i| format!("{:02x}", i * 4)).collect();
    let src = format!(
        "gsave 0 40 translate {SEP_CALC} setcolorspace {} grestore \
         gsave 0 20 translate [/Separation /Spot /DeviceRGB {{dup 0.5 mul exch dup mul 1 exch sub 0.3 /x pop}}] \
         setcolorspace {} grestore \
         1 0 0 setrgbcolor 0 0 64 20 rectfill \
         [/Separation /None /DeviceRGB {{pop 0 0 1}}] setcolorspace 0.5 setcolor 0 0 32 20 rectfill \
         /Helvetica 20 selectfont 32 2 moveto (W) show {} \
         0.1 0.2 0.3 0.4 setcmykcolor [/Separation /All /DeviceCMYK {{dup dup dup}}] setcolorspace \
         0.3 setcolor 0 60 64 20 rectfill showpage",
        sep_image(&ramp),
        sep_image(&ramp),
        sep_image(&ramp),
    );
    let (png, svg, pdf) = three_outputs(&src, 64, 80);
    let p = png.pixel(10, 10).expect("pixel");
    assert_eq!(
        (p.red(), p.green(), p.blue()),
        (179, 179, 179),
        "/All after CMYK"
    );
    let theirs = hayro_pixels(&pdf);
    for (what, y0) in [
        ("all after CMYK", 0),
        ("calculator image", 20),
        ("sampled image", 40),
        ("none marks", 60),
    ] {
        let worst = worst_in_rows(&png, &theirs, y0 + 2, y0 + 18);
        assert!(worst <= 1, "PDF {what}: off by {worst}");
    }
    // resvg draws no raster images: the /All and /None bands, and two images
    // only.
    let theirs = resvg_pixels(&svg, 64, 80);
    for (what, y0) in [("all after CMYK", 0), ("none marks", 60)] {
        let worst = worst_in_rows(&png, &theirs, y0 + 2, y0 + 18);
        assert_eq!(worst, 0, "SVG {what}: off by {worst}");
    }
    assert_eq!(svg.matches("<image").count(), 2, "{svg}");
}

#[test]
fn pdf_and_svg_paint_indexed_and_pattern_bases_as_the_page_does() {
    // Bottom to top in 20-point bands on a 100-point page: fills in an Indexed
    // space over a calculator Separation, an Indexed image over a sampled one,
    // /None marks over a red band, a pattern over DeviceN and one over a
    // Separation.
    let src = format!(
        "[/Indexed {SEP_LINEAR} 3 <00 55 aa ff>] setcolorspace 1 setcolor 0 0 30 20 rectfill \
         2 setcolor 30 0 30 20 rectfill 3 setcolor 60 0 30 20 rectfill \
         gsave 0 20 translate [/Indexed [/Separation /Foo /DeviceRGB {{dup 0.8 mul exch dup 0.3 mul exch 0.5 mul /x pop}}] \
         3 <00 55 aa ff>] setcolorspace 100 20 scale << /ImageType 1 /Width 4 /Height 1 /BitsPerComponent 8 \
         /Decode [0 255] /ImageMatrix [4 0 0 1 0 0] /DataSource <00010203> >> image grestore \
         1 0 0 setrgbcolor 0 40 100 20 rectfill \
         [/Indexed [/Separation /None /DeviceRGB {{pop 0 0 1}}] 3 <00 55 aa ff>] setcolorspace 2 setcolor \
         0 40 50 20 rectfill /Helvetica 20 selectfont 50 42 moveto (W) show \
         [/Pattern {DN2}] setcolorspace {PAT} /p exch def 0.7 0.4 p setcolor 0 60 50 20 rectfill \
         [/Pattern {SEP_LINEAR}] setcolorspace 0.6 p setcolor 50 60 50 20 rectfill \
         [/Pattern [/Separation /All /DeviceRGB {{pop 0 1 0}}]] setcolorspace 0.3 p setcolor 0 80 100 20 rectfill \
         showpage"
    );
    let (png, svg, pdf) = three_outputs(&src, 100, 100);
    let theirs = hayro_pixels(&pdf);
    for (what, y0, tolerance) in [
        ("indexed fills", 80, 1),
        ("indexed image", 60, 1),
        ("none marks", 40, 0),
        ("pattern over DeviceN and Separation", 20, 1),
        ("pattern over /All", 0, 1),
    ] {
        let worst = worst_in_rows(&png, &theirs, y0 + 2, y0 + 18);
        assert!(worst <= tolerance, "PDF {what}: off by {worst}");
    }
    // resvg draws no raster images: the vector bands only.
    let theirs = resvg_pixels(&svg, 100, 100);
    for (what, y0, tolerance) in [
        ("indexed fills", 80, 1),
        ("none marks", 40, 0),
        ("pattern over DeviceN and Separation", 20, 1),
        ("pattern over /All", 0, 1),
    ] {
        let worst = worst_in_rows(&png, &theirs, y0 + 2, y0 + 18);
        assert!(worst <= tolerance, "SVG {what}: off by {worst}");
    }
}

#[test]
fn pdf_and_svg_paint_shadings_over_separations_as_the_page_does() {
    // Bottom to top in 20-point bands on a 100-point page: an axial shading
    // over a spot Separation, a radial one over `/All`, an axial one over
    // `/None` on a red ground, a mesh over a spot Separation and a shading
    // pattern over a sampled one.
    let ramp = "/Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>";
    let sampled =
        "[/Separation /Foo /DeviceRGB {dup 0.8 mul exch dup 0.3 mul exch 0.5 mul /x pop}]";
    let src = format!(
        "gsave 0 0 100 20 rectclip << /ShadingType 2 /ColorSpace {SEP_LINEAR} /Coords [0 0 100 0] {ramp} >> shfill grestore \
         gsave 0 20 100 20 rectclip << /ShadingType 3 /ColorSpace [/Separation /All /DeviceRGB {{pop 0 1 0}}] \
         /Coords [50 30 0 50 30 50] /Extend [true true] {ramp} >> shfill grestore \
         1 0 0 setrgbcolor 0 40 100 20 rectfill \
         gsave 0 40 100 20 rectclip << /ShadingType 2 /ColorSpace [/Separation /None /DeviceCMYK {{pop 0 0 0 0}}] \
         /Coords [0 0 100 0] {ramp} >> shfill grestore \
         gsave 0 60 100 20 rectclip << /ShadingType 4 /ColorSpace {SEP_LINEAR} /BitsPerCoordinate 8 \
         /BitsPerComponent 8 /BitsPerFlag 8 /Decode [0 100 60 80 0 1] \
         /DataSource <00000000 00ff00ff 0000ffff 00ff00ff 00ffff00 0000ffff> >> shfill grestore \
         << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace {sampled} /Coords [0 0 100 0] {ramp} >> >> \
         matrix makepattern setpattern 0 80 100 20 rectfill showpage"
    );
    let (png, svg, pdf) = three_outputs(&src, 100, 100);
    // hayro draws no mesh shading, so the mesh band is left to gs reading the
    // PDF back (measured: within 4 levels of the page).
    let theirs = hayro_pixels(&pdf);
    for (what, y0, tolerance) in [
        ("axial", 80, 4),
        ("radial /All", 60, 4),
        ("/None", 40, 0),
        ("pattern", 0, 4),
    ] {
        let worst = worst_in_rows(&png, &theirs, y0 + 2, y0 + 18);
        assert!(worst <= tolerance, "PDF {what}: off by {worst}");
    }
    let theirs = resvg_pixels(&svg, 100, 100);
    for (what, y0, tolerance) in [
        ("axial", 80, 4),
        ("radial /All", 60, 4),
        ("/None", 40, 0),
        ("pattern", 0, 4),
    ] {
        let worst = worst_in_rows(&png, &theirs, y0 + 2, y0 + 18);
        assert!(worst <= tolerance, "SVG {what}: off by {worst}");
    }
}
