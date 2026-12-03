//! The fifteen `Encoding` resources of Ghostscript 10.07.1 (#1658): each name
//! `findencoding` and `findresource` find, each array element by element, and
//! what `resourceforall` lists. `tests/data/gs_encodings.txt` is the dump of
//! every array from gs (one gs process per name; its header says how), so a
//! run without gs still compares pscat with gs's values, and
//! `ghostscript_agrees_with_the_pinned_dump` reads them from a live gs again
//! when it is installed. What pscat does differently on purpose is in the
//! `deviation_*` tests, each with the reason.

mod common;

use std::collections::BTreeMap;
use std::process::Command;

use common::CommandDeadline as _;
use pscat::{Interp, Limits, PsError};

/// gs's `resourceforall` lists these fifteen (a hash order, here sorted).
const NAMES: [&str; 15] = [
    ".GS_extended_SymbolEncoding",
    "CEEncoding",
    "DingbatsEncoding",
    "ExpertEncoding",
    "ExpertSubsetEncoding",
    "ISOLatin1Encoding",
    "MacExpertEncoding",
    "MacRomanEncoding",
    "MacRomanEncodingForTrueType",
    "NotDefEncoding",
    "PDFDocEncoding",
    "StandardEncoding",
    "SymbolEncoding",
    "WinAnsiEncoding",
    "Wingdings",
];

/// Per name, what gs says of the instance: its length, its type, `xcheck`
/// and `wcheck`. Every one is read-only; seven are packed arrays. (gs's
/// `gcheck` is true for all of them; pscat's is false for every composite
/// object, as it was before this, so it is left out.)
const ATTRS: [(&str, &str); 15] = [
    (".GS_extended_SymbolEncoding", "256 arraytype false false"),
    ("CEEncoding", "256 arraytype false false"),
    ("DingbatsEncoding", "256 packedarraytype false false"),
    ("ExpertEncoding", "256 arraytype false false"),
    ("ExpertSubsetEncoding", "256 arraytype false false"),
    ("ISOLatin1Encoding", "256 arraytype false false"),
    ("MacExpertEncoding", "256 packedarraytype false false"),
    ("MacRomanEncoding", "256 packedarraytype false false"),
    (
        "MacRomanEncodingForTrueType",
        "256 packedarraytype false false",
    ),
    ("NotDefEncoding", "256 arraytype false false"),
    ("PDFDocEncoding", "256 packedarraytype false false"),
    ("StandardEncoding", "256 arraytype false false"),
    ("SymbolEncoding", "256 packedarraytype false false"),
    ("WinAnsiEncoding", "256 packedarraytype false false"),
    ("Wingdings", "256 arraytype false false"),
];

/// Plain PostScript, valid in pscat and in gs: `name` is the resource's name
/// as a string. Prints the length, the type and the two access tests.
fn attrs_program(name: &str) -> String {
    format!(
        "({name}) cvn /Encoding findresource dup length =only ( ) print \
         dup type =only ( ) print dup xcheck =only ( ) print wcheck = quit\n"
    )
}

/// Plain PostScript, valid in pscat and in gs: one line per code, `<name>
/// <code> <glyph>`, in the format of `tests/data/gs_encodings.txt`.
fn dump_program(name: &str) -> String {
    format!(
        "/nm ({name}) def /i 0 def nm cvn /Encoding findresource \
         {{ nm print ( ) print i =only ( ) print 64 string cvs print (\\n) print \
         /i i 1 add def }} forall quit\n"
    )
}

/// The `resourceforall` listing, one name a line, sorted by the caller.
const LIST_PROGRAM: &str = "(*) { = } 100 string /Encoding resourceforall quit\n";

fn pscat_prints(src: &str) -> String {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

/// A gs of its own for `src`: one `findresource` a process, as gs drops back
/// to local VM after a caught error.
fn gs_prints(src: &str) -> String {
    let dir = common::scratch_dir("encoding_resources_gs");
    let ps = dir.join("probe.ps");
    std::fs::write(&ps, src).expect("write ps");
    let out = Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dNODISPLAY", "-dBATCH"])
        .arg(&ps)
        .output_deadline()
        .expect("run gs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "gs failed on {src}: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The dump, name to its 256 glyphs.
fn pinned() -> BTreeMap<String, Vec<String>> {
    let text = include_str!("data/gs_encodings.txt");
    let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut parts = line.split(' ');
        let (name, code, glyph) = (
            parts.next().expect("name"),
            parts.next().expect("code"),
            parts.next().expect("glyph"),
        );
        let glyphs = by_name.entry(name.to_string()).or_default();
        assert_eq!(code, glyphs.len().to_string(), "{name}: codes in order");
        glyphs.push(glyph.to_string());
    }
    by_name
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

fn dump_lines(name: &str, glyphs: &[String]) -> Vec<String> {
    glyphs
        .iter()
        .enumerate()
        .map(|(code, g)| format!("{name} {code} {g}"))
        .collect()
}

/// The code `ISOLatin1Encoding` names differently in pscat; see
/// `deviation_isolatin1_hyphen_is_a_hyphen`.
const ISO_LATIN1_DEVIATION: usize = 45;

#[test]
fn the_dump_covers_every_name_in_full() {
    let dump = pinned();
    assert_eq!(dump.keys().map(String::as_str).collect::<Vec<_>>(), NAMES);
    for (name, glyphs) in &dump {
        assert_eq!(glyphs.len(), 256, "{name}");
    }
    // The dump is not all `.notdef`: it has Latin glyphs where gs has them.
    assert_eq!(dump["WinAnsiEncoding"][65], "A");
    assert_eq!(dump["MacRomanEncoding"][0o200], "Adieresis");
    assert_eq!(dump["PDFDocEncoding"][0o200], "bullet");
    assert!(dump["NotDefEncoding"].iter().all(|g| g == ".notdef"));
    assert_eq!(dump["Wingdings"][0o41], "pencil");
}

macro_rules! encoding_matches_gs {
    ($test:ident, $name:expr) => {
        #[test]
        fn $test() {
            let dump = pinned();
            let want = dump_lines($name, &dump[$name]);
            let mut got = lines(&pscat_prints(&dump_program($name)));
            if $name == "ISOLatin1Encoding" {
                // pscat's differs at one code, by design; the rest is gs's.
                assert_eq!(
                    got[ISO_LATIN1_DEVIATION], "ISOLatin1Encoding 45 hyphen",
                    "the deviation is where it was"
                );
                got[ISO_LATIN1_DEVIATION] = want[ISO_LATIN1_DEVIATION].clone();
            }
            assert_eq!(got.len(), 256, "{}", $name);
            for (g, w) in got.iter().zip(&want) {
                assert_eq!(g, w);
            }
        }
    };
}

encoding_matches_gs!(win_ansi_encoding_matches_gs, "WinAnsiEncoding");
encoding_matches_gs!(iso_latin1_encoding_matches_gs, "ISOLatin1Encoding");
encoding_matches_gs!(symbol_encoding_matches_gs, "SymbolEncoding");
encoding_matches_gs!(mac_expert_encoding_matches_gs, "MacExpertEncoding");
encoding_matches_gs!(pdf_doc_encoding_matches_gs, "PDFDocEncoding");
encoding_matches_gs!(standard_encoding_matches_gs, "StandardEncoding");
encoding_matches_gs!(
    mac_roman_encoding_for_true_type_matches_gs,
    "MacRomanEncodingForTrueType"
);
encoding_matches_gs!(
    gs_extended_symbol_encoding_matches_gs,
    ".GS_extended_SymbolEncoding"
);
encoding_matches_gs!(dingbats_encoding_matches_gs, "DingbatsEncoding");
encoding_matches_gs!(mac_roman_encoding_matches_gs, "MacRomanEncoding");
encoding_matches_gs!(wingdings_matches_gs, "Wingdings");
encoding_matches_gs!(expert_subset_encoding_matches_gs, "ExpertSubsetEncoding");
encoding_matches_gs!(expert_encoding_matches_gs, "ExpertEncoding");
encoding_matches_gs!(not_def_encoding_matches_gs, "NotDefEncoding");
encoding_matches_gs!(ce_encoding_matches_gs, "CEEncoding");

#[test]
fn the_instances_have_the_length_type_and_access_gs_gives() {
    for (name, want) in ATTRS {
        // `type` never says `packedarraytype` in pscat (it tracks packing and
        // changes nothing by it), so the seven packed arrays are `arraytype`.
        let mut want = want.replace("packedarraytype", "arraytype");
        if matches!(name, "StandardEncoding" | "ISOLatin1Encoding") {
            // Deviation: the two systemdict arrays have always been writable
            // in pscat (`wcheck` true); gs's are read-only. Making them
            // read-only would break a program that edits one in place.
            want = want.replace("false false", "false true");
        }
        assert_eq!(pscat_prints(&attrs_program(name)).trim(), want, "{name}");
    }
}

#[test]
fn findencoding_is_findresource_and_gives_the_same_array_each_time() {
    for name in NAMES {
        let src = format!(
            "/{name} findencoding /{name} /Encoding findresource eq \
             /{name} findencoding /{name} findencoding eq and \
             ({name}) findencoding /{name} findencoding eq and ="
        );
        assert_eq!(pscat_prints(&src).trim(), "true", "{name}");
    }
    // The two the interpreter has always had are the systemdict arrays.
    assert_eq!(
        pscat_prints(
            "/StandardEncoding findencoding StandardEncoding eq \
             /ISOLatin1Encoding findencoding ISOLatin1Encoding eq and ="
        )
        .trim(),
        "true"
    );
}

#[test]
fn resourcestatus_says_every_name_is_there() {
    for name in NAMES {
        let src = format!("/{name} /Encoding resourcestatus {{ pop = }} {{ (missing) = }} ifelse");
        // gs says 2 (on disk) for five of them; see
        // `deviation_the_file_backed_encodings_are_always_loaded`.
        assert_eq!(pscat_prints(&src).trim(), "0", "{name}");
    }
}

#[test]
fn a_name_gs_does_not_have_is_still_undefined() {
    for name in ["Helvetica", "CMapEncoding", "winansiencoding", "WinAnsi"] {
        let mut it = Interp::new();
        assert_eq!(
            it.run_str(&format!("/{name} findencoding")),
            Err(PsError::UndefinedResource),
            "{name}"
        );
    }
}

#[test]
fn resourceforall_lists_the_fifteen_encodings() {
    let mut got = lines(&pscat_prints(LIST_PROGRAM));
    got.sort();
    assert_eq!(got, NAMES);
    // A template picks out the names it matches, as gs does.
    let mac = pscat_prints("(Mac*) { = } 100 string /Encoding resourceforall quit\n");
    let mut mac = lines(&mac);
    mac.sort();
    assert_eq!(
        mac,
        [
            "MacExpertEncoding",
            "MacRomanEncoding",
            "MacRomanEncodingForTrueType"
        ]
    );
    // A program's own instance joins the list and a built-in one is not
    // listed twice.
    let mine = pscat_prints(
        "/Mine1658 [ 256 { /.notdef } repeat ] /Encoding defineresource pop \
         /WinAnsiEncoding [ 256 { /.notdef } repeat ] /Encoding defineresource pop \
         0 (*) { pop 1 add } 100 string /Encoding resourceforall = quit\n",
    );
    assert_eq!(mine.trim(), "16");
}

#[test]
fn undefineresource_leaves_every_built_in_encoding() {
    for name in NAMES {
        let src = format!("/{name} /Encoding undefineresource /{name} findencoding length = quit");
        assert_eq!(pscat_prints(&src).trim(), "256", "{name}");
    }
}

/// The ten Encoding resources gs defines in its own initialisation files. The
/// other five are read from its `Resource/Encoding` directory, which a gs
/// built or packaged without its resources lacks.
const CORE: [&str; 10] = [
    ".GS_extended_SymbolEncoding",
    "DingbatsEncoding",
    "ISOLatin1Encoding",
    "MacExpertEncoding",
    "MacRomanEncoding",
    "MacRomanEncodingForTrueType",
    "PDFDocEncoding",
    "StandardEncoding",
    "SymbolEncoding",
    "WinAnsiEncoding",
];

/// gs's `resourceforall` and every array, read from a live gs, one process
/// for each `findresource`. The listing is a set: gs's order is a hash order.
/// The dump is of 10.07.1 with its stock `Resource` tree; any other gs must
/// have the ten core names and, for each name it lists, the same array.
#[test]
fn ghostscript_agrees_with_the_pinned_dump() {
    if !common::gs_available() {
        return;
    }
    let version = Command::new("gs")
        .arg("--version")
        .output_deadline()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let mut listed = lines(&gs_prints(LIST_PROGRAM));
    listed.sort();
    if version == "10.07.1" {
        assert_eq!(listed, NAMES, "gs's resourceforall listing");
    }
    for name in CORE {
        assert!(
            listed.iter().any(|l| l == name),
            "gs lists {name}: {listed:?}"
        );
    }
    let dump = pinned();
    for name in NAMES.iter().filter(|n| listed.iter().any(|l| l == *n)) {
        let live = lines(&gs_prints(&dump_program(name)));
        assert_eq!(live, dump_lines(name, &dump[*name]), "{name}: gs's array");
    }
    for (name, want) in ATTRS.iter().filter(|(n, _)| listed.iter().any(|l| l == n)) {
        assert_eq!(
            gs_prints(&attrs_program(name)).trim(),
            *want,
            "{name}: gs's attributes"
        );
    }
}

/// gs's own `ISOLatin1Encoding` has `minus` at 8#055 (the PLRM's table does
/// too, Appendix E), pscat's `hyphen`. Changing it would change what every
/// program that re-encodes a font with `ISOLatin1Encoding` draws for a
/// hyphen (the examples and the font guide use that idiom), so it is left, and the
/// difference is pinned.
#[test]
fn deviation_isolatin1_hyphen_is_a_hyphen() {
    let dump = pinned();
    assert_eq!(dump["ISOLatin1Encoding"][ISO_LATIN1_DEVIATION], "minus");
    assert_eq!(
        pscat_prints("/ISOLatin1Encoding findencoding 45 get ="),
        "hyphen\n"
    );
    assert_eq!(pscat_prints("ISOLatin1Encoding 45 get ="), "hyphen\n");
}

/// gs has `SymbolEncoding` and `DingbatsEncoding` in systemdict as well;
/// pscat leaves the two out of it (each `Interp` would carry two more
/// 256-slot arrays) and has them as resources only.
#[test]
fn deviation_symbol_and_dingbats_are_not_in_systemdict() {
    for name in ["SymbolEncoding", "DingbatsEncoding"] {
        assert_eq!(
            pscat_prints(&format!("systemdict /{name} known =")).trim(),
            "false",
            "{name}"
        );
    }
}

/// gs reads `Wingdings`, `ExpertSubsetEncoding`, `ExpertEncoding`,
/// `NotDefEncoding` and `CEEncoding` from its `Resource/Encoding` directory:
/// `resourcestatus` says 2 (on disk) until one is found, then 1. pscat holds
/// the five like the rest, so the status is 0, as for `StandardEncoding`.
#[test]
fn deviation_the_file_backed_encodings_are_always_loaded() {
    for name in [
        "Wingdings",
        "ExpertSubsetEncoding",
        "ExpertEncoding",
        "NotDefEncoding",
        "CEEncoding",
    ] {
        let src = format!("/{name} /Encoding resourcestatus {{ pop = }} {{ (missing) = }} ifelse");
        assert_eq!(pscat_prints(&src).trim(), "0", "{name}: gs says 2");
    }
}

/// The 13 arrays made on first use are asked of the limits before they are
/// made: a step limit that cannot pay for them refuses the lookup, leaves the
/// operand where it was and the layer unmade, and a run with room finds them.
#[test]
fn the_built_in_layer_is_charged_before_it_is_made() {
    let mut it = Interp::new();
    it.set_limits(Limits::none().with_max_steps(20))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("/WinAnsiEncoding findencoding"),
        Err(PsError::StepsExceeded)
    );
    assert_eq!(
        it.pop().map(|o| o.repr()),
        Ok("/WinAnsiEncoding".into()),
        "the refused call keeps its operand"
    );
    assert!(it.steps_used() > 20, "the layer was charged");
    it.set_limits(Limits::none().with_max_steps(1_000_000))
        .expect("no memory limit");
    it.run_str("/WinAnsiEncoding findencoding length")
        .expect("with room it finds it");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("256".into()));
    // A run counts its own steps. The first lookup paid for the layer (a step
    // per 64 slots of the thirteen arrays, 52), a second pays only for itself.
    let first = it.steps_used();
    it.run_str("/MacRomanEncoding findencoding pop")
        .expect("found");
    assert!(
        first >= it.steps_used() + 50,
        "the layer is charged once: {first} then {}",
        it.steps_used()
    );
}
