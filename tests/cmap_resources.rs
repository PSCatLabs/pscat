//! CMap resources and the CIDInit procedure set (#1655, part 1 of
//! `composefont`, #1272). Every expected value was measured against
//! Ghostscript 10.07.1 (`gs -dNOSAFER -dNODISPLAY`); the `*_agree_with_ghostscript`
//! tests run the same cases through gs again when it is installed. The
//! `deviation_*` tests are pscat only, where it differs.
//!
//! Decoding is pinned through the code map a program gets back from
//! `findresource` (`/CodeMap get`), decoded with `pscat::cmap`; gs decodes the
//! same strings through `composefont` and a CIDFontType 1 font whose
//! `BuildGlyph` prints each CID, which pscat cannot run until #1656/#1657.

mod common;
use common::CommandDeadline as _;

use std::path::Path;
use std::process::Command;

use pscat::object::Value;
use pscat::{Interp, Limits, PsError};

fn eval(src: &str) -> Result<Vec<String>, String> {
    let mut it = Interp::with_page(50, 50).expect("test page");
    it.run_str(PRELUDE).expect("prelude");
    match it.run_str(src) {
        Ok(()) => {
            let mut out = Vec::new();
            while let Ok(o) = it.pop() {
                out.push(o.repr());
            }
            out.reverse();
            Ok(out)
        }
        // `Undefined(".TempMaps")` and the like: the error name alone.
        Err(e) => Err(format!("{e:?}")
            .split('(')
            .next()
            .unwrap_or_default()
            .to_lowercase()),
    }
}

fn stack(src: &str) -> Vec<String> {
    eval(src).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// `name { body } mk`: a CMap `name` made the way a CMap file makes one,
/// with `body` between `begincmap` and `endcmap`, then defined. `CS` is a
/// one-byte code space.
const PRELUDE: &str = "\
/mk { /CIDInit /ProcSet findresource begin 12 dict begin begincmap \
  /CIDSystemInfo 3 dict dup begin /Registry (Adobe) def /Ordering (Test) def \
  /Supplement 0 def end def \
  exch /CMapName exch def /CMapType 1 def exec endcmap \
  CMapName currentdict /CMap defineresource pop end end } def \
/CS { 1 begincodespacerange <00> <ff> endcodespacerange } def\n";

/// `source` -> the operand stack, as gs 10.07.1 leaves it.
const PROBES: &[(&str, &[&str])] = &[
    // The built-in CMaps: on disk in gs until loaded, built in here. These
    // come first: gs answers 1 once a case has loaded one (see
    // `deviation_a_loaded_builtin_cmap_still_answers_status_2`).
    ("/Identity-H /CMap resourcestatus", &["2", "-1", "true"]),
    ("/Identity-V /CMap resourcestatus", &["2", "-1", "true"]),
    ("/NoSuchCMap1655 /CMap resourcestatus", &["false"]),
    ("/CIDInit /ProcSet resourcestatus", &["0", "-1", "true"]),
    (
        "/Identity-H /CMap findresource /CMapName get",
        &["/Identity-H"],
    ),
    ("(Identity-H) /CMap findresource /WMode get", &["0"]),
    ("/Identity-V /CMap findresource /WMode get", &["1"]),
    (
        "/Identity-V /CMap findresource /CMapName get",
        &["/Identity-V"],
    ),
    ("/Identity-H /CMap findresource /CMapType get", &["1"]),
    (
        "/Identity-H /CMap findresource /CIDSystemInfo get dup /Registry get exch /Ordering get",
        &["(Adobe)", "(Identity)"],
    ),
    (
        "/Identity-H /CMap findresource /CIDSystemInfo get /Supplement get",
        &["0"],
    ),
    (
        "/Identity-H /CMap findresource /FontMatrices get length",
        &["0"],
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get type",
        &["gs_cmap_adobe1_t"],
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get xcheck",
        &["false"],
    ),
    (
        "/Identity-H /CMap findresource /Identity-H /CMap findresource eq",
        &["true"],
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get dup eq",
        &["true"],
    ),
    // The category itself.
    (
        "/CMap /Category findresource /InstanceType get",
        &["/dicttype"],
    ),
    ("/CMap /Category findresource /Category get", &["/CMap"]),
    // The procedure set's operators.
    (
        "/CIDInit /ProcSet findresource dup /begincmap known exch /endcmap known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource dup /usecmap known exch /begincodespacerange known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource dup /endcodespacerange known exch /begincidrange known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource dup /endcidrange known exch /begincidchar known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource dup /endcidchar known exch /beginnotdefrange known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource dup /endnotdefrange known exch /beginnotdefchar known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource /endnotdefchar known",
        &["true"],
    ),
    ("/begincmap where { pop true } { false } ifelse", &["false"]),
    // A program's own CMap.
    (
        "/U1655a {CS} mk /U1655a /CMap resourcestatus",
        &["0", "-1", "true"],
    ),
    (
        "/U1655b {CS} mk /U1655b /CMap findresource /CodeMap get type",
        &["gs_cmap_adobe1_t"],
    ),
    (
        "/U1655c {CS /WMode 1 def} mk /U1655c /CMap findresource dup /CMapName get exch /WMode get",
        &["/U1655c", "1"],
    ),
    (
        "/U1655d {CS} mk /U1655d /CMap undefineresource /U1655d /CMap resourcestatus",
        &["false"],
    ),
    (
        "save /U1655e {CS} mk restore /U1655e /CMap resourcestatus",
        &["false"],
    ),
    (
        "/U1655f { /Identity-H usecmap } mk /U1655f /CMap findresource /CMapName get",
        &["/U1655f"],
    ),
    (
        "/U1655g { /Identity-V usecmap CS } mk /U1655g /CMap resourcestatus",
        &["0", "-1", "true"],
    ),
    // Odd values gs's checks let through.
    ("/U1655h {CS /WMode 1.0 def} mk 7", &["7"]),
    ("/U1655i {CS /CIDSystemInfo [null] def} mk 7", &["7"]),
    (
        "/U1655j {CS 1 begincodespacerange <00000000> <ffffffff> endcodespacerange \
         1 begincidrange <00000000> <ffffffff> 0 endcidrange} mk 7",
        &["7"],
    ),
    (
        "/U1655k {CS 1 begincidchar <41424344> 1 endcidchar} mk 7",
        &["7"],
    ),
    // The count before a block is not checked, as in gs.
    (
        "/U1655m {CS 5 begincidrange <41> <42> 1 endcidrange 0 begincidchar <43> 9 <44> 8 endcidchar} mk 7",
        &["7"],
    ),
    // gs's DefineResource fills in what a hand-made CMap lacks.
    (
        "/X1655a << >> /CMap defineresource dup /CMapName get exch /CIDSystemInfo get",
        &["/X1655a", "[null]"],
    ),
    (
        "(X1655b) << >> /CMap defineresource /CMapName get",
        &["(X1655b)"],
    ),
    ("/X1655c 5 dict /CMap defineresource length", &["2"]),
    // A dictionary gs cannot write is copied, then filled in (Codex round 2).
    (
        "/X1655e systemdict /CMap defineresource dup systemdict eq exch /CMapName get \
         systemdict /CMapName known",
        &["false", "/X1655e", "false"],
    ),
    // A code space range is not read until `defineresource`.
    (
        "/CIDInit /ProcSet findresource begin 5 dict begin begincmap \
         mark <41> noaccess <42> endcodespacerange count",
        &["0"],
    ),
    (
        "/X1655d << /CMapName /Other /CIDSystemInfo 5 >> /CMap defineresource dup /CMapName get exch /CIDSystemInfo get",
        &["/Other", "5"],
    ),
    // A code map is an opaque value.
    (
        "/Identity-H /CMap findresource /CodeMap get dup cvx exec eq",
        &["true"],
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get cvx xcheck",
        &["true"],
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get dup << exch 1 >> exch get",
        &["1"],
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get stopped",
        &["-gs_cmap_adobe1_t-", "false"],
    ),
    // The block operators: `count begin...` leaves a mark.
    (
        "/CIDInit /ProcSet findresource begin 3 begincidrange counttomark end",
        &["-mark-", "0"],
    ),
];

/// `source` -> the error gs 10.07.1 raises.
const ERRORS: &[(&str, &str)] = &[
    ("/NoSuchCMap1655 /CMap findresource", "undefinedresource"),
    (
        "/U1655 << >> /CMap defineresource pop 5 /CMap findresource",
        "undefinedresource",
    ),
    (
        "/CIDInit /ProcSet findresource begin /NoSuchCMap1655 usecmap",
        "undefinedresource",
    ),
    (
        "/CIDInit /ProcSet findresource begin mark endcidrange",
        "undefined",
    ),
    (
        "/CIDInit /ProcSet findresource begin mark <41> <42> 1 endcidrange",
        "undefined",
    ),
    (
        "/CIDInit /ProcSet findresource begin 5 dict begin begincmap endcmap \
         1 begincidrange <41> <42> 1 endcidrange",
        "undefined",
    ),
    (
        "/CIDInit /ProcSet findresource begin 5 dict begin begincmap endcmap endcmap",
        "undefined",
    ),
    (
        "/CIDInit /ProcSet findresource begin 5 dict begin begincmap endcidrange",
        "unmatchedmark",
    ),
    (
        "/CIDInit /ProcSet findresource begin begincidrange",
        "stackunderflow",
    ),
    // At the `end...` call.
    (
        "/E1655a {CS 1 begincidrange <41> <42> 65536 endcidrange} mk",
        "rangecheck",
    ),
    (
        "/E1655b {CS 1 begincidrange <41> <42> -1 endcidrange} mk",
        "rangecheck",
    ),
    (
        "/E1655c {CS 1 begincidrange 65 <42> 1 endcidrange} mk",
        "typecheck",
    ),
    (
        "/E1655d {CS 1 begincidrange <41> <42> 1.0 endcidrange} mk",
        "typecheck",
    ),
    (
        "/E1655e {CS 1 begincidrange <> <> 1 endcidrange} mk",
        "rangecheck",
    ),
    (
        "/E1655f {CS 1 begincidchar <> 1 endcidchar} mk",
        "rangecheck",
    ),
    (
        "/E1655g {CS 1 begincidchar <41> 65536 endcidchar} mk",
        "rangecheck",
    ),
    (
        "/E1655h {CS 1 begincidchar 65 1 endcidchar} mk",
        "typecheck",
    ),
    (
        "/E1655i {CS 1 begincidrange <41> 66 1 endcidrange} mk",
        "typecheck",
    ),
    (
        "/E1655j {CS 1 begincidchar <41> (x) endcidchar} mk",
        "typecheck",
    ),
    (
        "/E1655k {CS 1 beginnotdefrange <41> <42> 65536 endnotdefrange} mk",
        "rangecheck",
    ),
    (
        "/E1655k2 {CS 1 beginnotdefchar <41> 70000 endnotdefchar} mk",
        "rangecheck",
    ),
    // At `defineresource` (`.buildcmap`).
    ("/E1655l {} mk", "rangecheck"),
    (
        "/E1655m {CS 1 begincidrange <41> <4142> 5 endcidrange} mk",
        "rangecheck",
    ),
    (
        "/E1655n {CS 1 begincidrange <4142> <43> 5 endcidrange} mk",
        "rangecheck",
    ),
    (
        "/E1655o {CS 1 begincidrange <41> <42> endcidrange} mk",
        "rangecheck",
    ),
    (
        "/E1655p {CS 1 begincidrange <41> <42> 1 <43> endcidrange} mk",
        "rangecheck",
    ),
    (
        "/E1655q {1 begincodespacerange <0000000000> <ffffffffff> endcodespacerange} mk",
        "rangecheck",
    ),
    (
        "/E1655r {1 begincodespacerange <00> <ffff> endcodespacerange} mk",
        "rangecheck",
    ),
    (
        "/E1655s {1 begincodespacerange <ff> <00> endcodespacerange} mk",
        "rangecheck",
    ),
    (
        "/E1655t {1 begincodespacerange <> <> endcodespacerange} mk",
        "rangecheck",
    ),
    (
        "/E1655u {1 begincodespacerange <00> endcodespacerange} mk",
        "rangecheck",
    ),
    (
        "/E1655v {1 begincodespacerange 1 2 endcodespacerange} mk",
        "rangecheck",
    ),
    (
        "/E1655w {CS 1 begincidchar <4142434445> 1 endcidchar} mk",
        "rangecheck",
    ),
    (
        "/E1655x {CS 1 begincidrange <4142434445> <4142434445> 1 endcidrange} mk",
        "rangecheck",
    ),
    ("/E1655y {CS /WMode 2 def} mk", "rangecheck"),
    ("/E1655z {CS /WMode (a) def} mk", "typecheck"),
    ("/E1655A {CS /CMapType 2 def} mk", "rangecheck"),
    ("/E1655B {CS /CMapType -1 def} mk", "rangecheck"),
    ("/E1655C {CS /CIDSystemInfo 5 def} mk", "typecheck"),
    ("/E1655D {CS /CIDSystemInfo [5] def} mk", "typecheck"),
    ("/E1655E {CS /CIDSystemInfo 3 dict def} mk", "rangecheck"),
    (
        "/E1655F {CS /CIDSystemInfo << /Registry 1 >> def} mk",
        "rangecheck",
    ),
    (
        "/E1655G {CS /CIDSystemInfo << /Registry 1 /Ordering (b) /Supplement 0 >> def} mk",
        "typecheck",
    ),
    (
        "/E1655H {CS /CIDSystemInfo << /Registry (a) /Ordering (b) /Supplement 1.5 >> def} mk",
        "rangecheck",
    ),
    (
        "/E1655I {CS /CIDSystemInfo << /Registry (a) /Ordering (b) >> def} mk",
        "undefined",
    ),
    ("/E1655J {CS /CMapVersion (a) def} mk", "typecheck"),
    ("/E1655K {CS /CMapName (X) def} mk", "typecheck"),
    ("/E1655L {CS /UIDOffset 1.5 def} mk", "typecheck"),
    ("/E1655M {CS /XUID 5 def} mk", "typecheck"),
    ("/E1655N {CS /XUID [(a)] def} mk", "typecheck"),
    ("/E1655O {CS /XUID [] def} mk", "rangecheck"),
    ("/E1655P {CS /UniqueID -1 def} mk", "rangecheck"),
    ("/E1655Q {CS /UniqueID (a) def} mk", "typecheck"),
    (
        "/E1655R << /CodeMap null >> /CMap defineresource",
        "rangecheck",
    ),
    ("/E1655S 5 /CMap defineresource", "typecheck"),
    // A code's bytes are read at the `end...` call (Codex round 2).
    (
        "/CIDInit /ProcSet findresource begin 5 dict begin begincmap \
         1 begincidchar <41> noaccess 5 endcidchar",
        "invalidaccess",
    ),
    // Two one-byte chars of one code merge into a record `.buildcmap` refuses.
    (
        "/E1655U {CS 1 begincidchar <41> 9 <41> 10 endcidchar} mk",
        "rangecheck",
    ),
    (
        "/E1655V {CS 1 beginnotdefchar <41> 9 <41> 10 endnotdefchar} mk",
        "rangecheck",
    ),
    // A built CMap dictionary is read-only in gs.
    (
        "/CIDInit /ProcSet findresource begin /Identity-H /CMap findresource begin begincmap",
        "invalidaccess",
    ),
    (
        "/W1655 {CS} mk /CIDInit /ProcSet findresource begin /W1655 /CMap findresource begin \
         /Identity-H usecmap",
        "invalidaccess",
    ),
    (
        "/CIDInit /ProcSet findresource begin systemdict begin begincmap",
        "invalidaccess",
    ),
    // A code map has no access attributes.
    (
        "/Identity-H /CMap findresource /CodeMap get rcheck",
        "typecheck",
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get wcheck",
        "typecheck",
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get readonly",
        "typecheck",
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get executeonly",
        "typecheck",
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get noaccess",
        "typecheck",
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get length",
        "typecheck",
    ),
    (
        "/Identity-H /CMap findresource /CodeMap get bind",
        "typecheck",
    ),
    ("/E1655T [1] /CMap defineresource", "typecheck"),
];

/// CMaps for the decode cases: name and the body between `begincmap` and
/// `endcmap`. `D1655c` uses `D1655a`, so the order matters.
const CMAPS: &[(&str, &str)] = &[
    // Two blocks overlap: the later one wins.
    (
        "D1655a",
        "CS 1 begincidrange <41> <45> 100 endcidrange 1 begincidrange <43> <44> 200 endcidrange",
    ),
    (
        "D1655b",
        "CS 1 begincidrange <41> <45> 100 endcidrange 1 begincidchar <43> 7 endcidchar",
    ),
    (
        "D1655b2",
        "CS 1 begincidchar <43> 7 endcidchar 1 begincidrange <41> <45> 100 endcidrange",
    ),
    // The program's own block wins over the CMap it uses.
    (
        "D1655c",
        "/D1655a usecmap 1 begincidrange <41> <41> 900 endcidrange",
    ),
    // One block, merged into one record: its first match wins.
    (
        "D1655d",
        "CS 2 begincidrange <41> <45> 100 <43> <44> 200 endcidrange",
    ),
    (
        "D1655e",
        "2 begincodespacerange <00> <7f> <8000> <ffff> endcodespacerange \
         1 begincidrange <00> <7f> 1 endcidrange 1 begincidrange <8000> <80ff> 500 endcidrange",
    ),
    // The code space is not used to decode.
    (
        "D1655f",
        "1 begincodespacerange <80> <ff> endcodespacerange 1 begincidrange <80> <ff> 1 endcidrange",
    ),
    (
        "D1655g",
        "1 begincodespacerange <8000> <ffff> endcodespacerange 1 begincidrange <8000> <ffff> 1 endcidrange",
    ),
    (
        "D1655h",
        "2 begincodespacerange <00> <7f> <8000> <ffff> endcodespacerange \
         1 begincidrange <00> <7f> 1 endcidrange 1 beginnotdefrange <8000> <80ff> 77 endnotdefrange",
    ),
    (
        "D1655i",
        "1 begincodespacerange <0000> <ffff> endcodespacerange 1 begincidrange <0000> <ffff> 0 endcidrange",
    ),
    // A range whose ends differ in more than the last byte.
    (
        "D1655j",
        "1 begincodespacerange <8140> <9ffc> endcodespacerange 1 begincidrange <8140> <82ff> 1000 endcidrange",
    ),
    (
        "D1655k",
        "CS 1 beginnotdefrange <00> <1f> 5 endnotdefrange 1 beginnotdefchar <20> 9 endnotdefchar",
    ),
    // Only the first notdef block maps a range to one CID.
    (
        "D1655l",
        "CS 1 beginnotdefrange <00> <0f> 5 endnotdefrange 1 beginnotdefrange <10> <1f> 50 endnotdefrange",
    ),
    (
        "D1655m",
        "CS 1 beginnotdefchar <01> 7 endnotdefchar 1 beginnotdefrange <10> <1f> 50 endnotdefrange",
    ),
    // Partial matches.
    (
        "D1655n",
        "1 begincodespacerange <8140> <9ffc> endcodespacerange 1 begincidrange <8140> <81fc> 1 endcidrange",
    ),
    (
        "D1655o",
        "2 begincodespacerange <00> <7f> <8140> <9ffc> endcodespacerange \
         1 begincidrange <8140> <81fc> 1 endcidrange 1 begincidrange <00> <7f> 1000 endcidrange",
    ),
    (
        "D1655p",
        "2 begincodespacerange <00> <7f> <818140> <9ffcfc> endcodespacerange \
         1 begincidrange <818140> <8181fc> 1 endcidrange 1 begincidrange <00> <7f> 1000 endcidrange",
    ),
    (
        "D1655q",
        "3 begincodespacerange <00> <7f> <8000> <8fff> <909090> <9f9f9f> endcodespacerange \
         1 begincidrange <00> <7f> 1000 endcidrange",
    ),
    (
        "D1655r",
        "1 begincodespacerange <00000000> <ffffffff> endcodespacerange \
         1 begincidrange <00000000> <000000ff> 5 endcidrange",
    ),
    // A four-byte range wraps the CID at 32 bits, as gs's C `int` does.
    (
        "D1655s",
        "1 begincodespacerange <00000000> <ffffffff> endcodespacerange \
         1 begincidrange <00000000> <ffffffff> 65535 endcidrange",
    ),
    // Merged chars: the first match wins inside a block.
    (
        "D1655t",
        "1 begincodespacerange <0000> <ffff> endcodespacerange \
         2 begincidchar <4142> 5 <4143> 6 endcidchar 1 begincidchar <4142> 9 <4142> 10 endcidchar",
    ),
];

/// CMap, string (PostScript syntax), the CIDs gs's `show` reaches (a tail
/// too short to be a code is drawn as CID 0).
const DECODES: &[(&str, &str, &[u32])] = &[
    ("D1655a", "(ABCDEF)", &[100, 101, 200, 201, 104, 0]),
    ("D1655b", "(ABCDE)", &[100, 101, 7, 103, 104]),
    ("D1655b2", "(ABCDE)", &[100, 101, 102, 103, 104]),
    ("D1655c", "(ABCDE)", &[900, 101, 200, 201, 104]),
    ("D1655d", "(ABCDEF)", &[100, 101, 102, 103, 104, 0]),
    ("D1655e", "(A\\200)", &[66, 0]),
    ("D1655e", "(\\200)", &[0]),
    ("D1655e", "(\\200AB)", &[565, 67]),
    ("D1655e", "(A\\200AB)", &[66, 565, 67]),
    ("D1655f", "(A\\200B\\201)", &[0, 1, 0, 2]),
    ("D1655g", "(AB\\200\\000CD\\200\\001)", &[0, 1, 0, 2]),
    ("D1655g", "(\\200\\000A)", &[1, 0]),
    ("D1655g", "(\\200\\000AB)", &[1, 0]),
    ("D1655h", "(\\200A)", &[77]),
    ("D1655h", "(\\200)", &[0]),
    ("D1655i", "(\\000A\\000)", &[65, 0]),
    (
        "D1655j",
        "(\\201\\100\\201\\101\\202\\100\\202\\377\\220\\100)",
        &[1000, 1001, 1192, 1383, 0],
    ),
    ("D1655k", "(\\000\\003\\037 !)", &[5, 5, 5, 9, 0]),
    ("D1655l", "(\\003\\020\\022\\037)", &[5, 50, 52, 65]),
    ("D1655m", "(\\001\\020\\022\\037)", &[7, 50, 52, 65]),
    ("D1655n", "(\\201\\020\\201\\100)", &[0, 1]),
    ("D1655n", "(\\201\\020\\100\\201\\100)", &[0, 0, 0]),
    ("D1655n", "(\\020\\201\\100)", &[0, 0]),
    ("D1655o", "(\\201\\020\\201\\100)", &[0, 1]),
    ("D1655o", "(\\240A)", &[0, 1065]),
    ("D1655p", "(\\201\\201\\020AB)", &[0, 1065, 1066]),
    ("D1655p", "(\\201\\020AB)", &[0, 1066]),
    ("D1655p", "(\\240ABC)", &[0, 1065, 1066, 1067]),
    ("D1655q", "(\\240ABC)", &[0, 1065, 1066, 1067]),
    ("D1655q", "(\\220\\020ABC)", &[0, 1016, 1065, 1066, 1067]),
    (
        "D1655q",
        "(\\220\\220\\020ABC)",
        &[0, 0, 1016, 1065, 1066, 1067],
    ),
    ("D1655r", "(\\000\\000\\000A\\000)", &[70, 0]),
    (
        "D1655s",
        "(\\377\\377\\377\\377\\000\\000\\001\\000)",
        &[65534, 65791],
    ),
    ("D1655t", "(ABAC)", &[9, 6]),
    (
        "Identity-H",
        "(\\000A\\001\\002\\377\\377)",
        &[65, 258, 65535],
    ),
    ("Identity-H", "(\\000A\\001)", &[65, 0]),
    (
        "Identity-V",
        "(\\000A\\001\\002\\377\\377)",
        &[65, 258, 65535],
    ),
];

fn cmap_definitions() -> String {
    let mut src = String::from(PRELUDE);
    for (name, body) in CMAPS {
        src.push_str(&format!("/{name} {{ {body} }} mk\n"));
    }
    src
}

/// Decode `string` through CMap `name`'s code map, fetched as a program
/// fetches it, the way gs's `show` reports it (no glyph: CID 0).
fn decode(it: &mut Interp, name: &str, string: &str) -> Vec<u32> {
    it.run_str(&format!("/{name} /CMap findresource /CodeMap get {string}"))
        .expect("lookup");
    let bytes = match it.pop().expect("string").value {
        Value::String(s) => s.to_vec(),
        _ => panic!("not a string"),
    };
    let Value::CMap(map) = it.pop().expect("code map").value else {
        panic!("{name}: CodeMap is not a code map");
    };
    assert!(map.is_built(), "{name}");
    let mut out = Vec::new();
    let mut rest = &bytes[..];
    while !rest.is_empty() {
        let d = map.decode_next(rest);
        assert!(
            d.consumed >= 1 && d.consumed <= rest.len(),
            "{name} {string}"
        );
        assert_eq!(d.font_index, 0);
        out.push(d.cid.unwrap_or(0));
        rest = &rest[d.consumed..];
    }
    out
}

#[test]
fn the_probes_give_the_values_gs_gives() {
    for (src, want) in PROBES {
        assert_eq!(stack(src), s(want), "{src}");
    }
}

#[test]
fn the_errors_are_the_ones_gs_raises() {
    for (src, want) in ERRORS {
        assert_eq!(eval(src), Err(want.to_string()), "{src}");
    }
}

#[test]
fn strings_decode_through_a_cmap_as_gs_decodes_them() {
    let mut it = Interp::with_page(50, 50).expect("test page");
    it.run_str(&cmap_definitions()).expect("the CMaps");
    for (name, string, want) in DECODES {
        assert_eq!(decode(&mut it, name, string), *want, "{name} {string}");
    }
}

/// A refused `end...` call leaves its block and the code map as they were.
#[test]
fn a_refused_block_leaves_the_stack_and_the_map() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /M currentdict /CodeMap get def 1 begincidrange <41> <42> 1 <43> <44> 70000",
    )
    .expect("setup");
    assert_eq!(it.run_str("endcidrange"), Err(PsError::Rangecheck));
    it.run_str("count currentdict /CodeMap get M eq")
        .expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("7".into()));
}

/// A refused `usecmap` (systemdict on top) leaves the open map as it was.
#[test]
fn a_refused_usecmap_leaves_the_map() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /M currentdict /CodeMap get def /D currentdict def",
    )
    .expect("setup");
    assert_eq!(
        it.run_str("systemdict begin /Identity-H usecmap"),
        Err(PsError::InvalidAccess)
    );
    it.run_str("end count D /CodeMap get M eq").expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("1".into()));
}

/// A block's records go in as one, after every check: `restore` takes the
/// map back to what it was at `save`.
#[test]
fn restore_takes_the_code_map_back() {
    let mut it = Interp::new();
    it.run_str(&cmap_definitions()).expect("the CMaps");
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /CMapName /R1655 def CS 1 begincidrange <41> <41> 1 endcidrange \
         save 1 begincidrange <41> <41> 2 endcidrange restore endcmap \
         CMapName currentdict /CMap defineresource pop end end",
    )
    .expect("define");
    assert_eq!(decode(&mut it, "R1655", "(A)"), vec![1]);
}

/// The entries of gs 10.07.1's `Identity-H` and `Identity-V` files. Not in the
/// gs comparison: other gs releases ship other file versions (10.06's says
/// `CMapVersion 10.003`).
#[test]
fn the_identity_cmaps_carry_the_entries_of_gs_10_07_1_s_files() {
    assert_eq!(
        stack("/Identity-H /CMap findresource dup /CMapVersion get exch /XUID get"),
        s(&["10.005", "[1 10 25404 9999]"])
    );
    assert_eq!(
        stack("/Identity-V /CMap findresource /XUID get"),
        s(&["[1 10 25404 9991]"])
    );
}

// ------------------------------------------------------------- deviations

/// pscat only. gs answers status 1 and the size it loaded once a built-in
/// CMap is in VM (`1 131093` for `Identity-H`), and 2 again after
/// `undefineresource`; pscat builds them in and keeps answering 2, and they
/// survive `undefineresource` as in gs (which reloads them).
#[test]
fn deviation_a_loaded_builtin_cmap_still_answers_status_2() {
    assert_eq!(
        stack("/Identity-H /CMap findresource pop /Identity-H /CMap resourcestatus"),
        s(&["2", "-1", "true"])
    );
    assert_eq!(
        stack(
            "/Identity-H /CMap undefineresource /Identity-H /CMap resourcestatus \
             /Identity-H /CMap findresource /CMapName get"
        ),
        s(&["2", "-1", "true", "/Identity-H"])
    );
}

/// pscat only. gs lists the 181 CMaps of its `Resource/CMap`; pscat has
/// `Identity-H` and `Identity-V`, and the program's own.
#[test]
fn deviation_resourceforall_lists_the_two_identity_cmaps() {
    assert_eq!(
        stack("/L1655 {CS} mk [ (*) { dup length string copy } 100 string /CMap resourceforall ]"),
        s(&["[(Identity-H) (Identity-V) (L1655)]"])
    );
}

/// pscat only. gs keeps a CMap's maps in `.CodeMapData`, `.FontIndex` and
/// `.TempMaps` and sets `CodeMap` from `null` at `defineresource`; pscat keeps
/// them in `CodeMap`, there from `begincmap` on.
#[test]
fn deviation_the_code_map_is_there_from_begincmap() {
    assert_eq!(
        stack(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
             currentdict /CodeMap get type currentdict /.CodeMapData known end end"
        ),
        s(&["gs_cmap_adobe1_t", "false"])
    );
}

// ---------------------------------------------------------------- limits

/// A range is kept as its two ends: the widest four-byte range is as cheap to
/// define as a one-code one.
#[test]
fn a_huge_range_costs_what_a_small_one_does() {
    let steps = |range: &str| {
        let mut it = Interp::new();
        it.run_str(PRELUDE).expect("prelude");
        it.set_limits(Limits::none().with_max_steps(1_000_000))
            .expect("no memory limit");
        it.run_str(&format!(
            "/H1655 {{ 1 begincodespacerange <00000000> <ffffffff> endcodespacerange \
             1 begincidrange {range} 0 endcidrange }} mk"
        ))
        .expect("define");
        it.steps_used()
    };
    let small = steps("<00000000> <00000001>");
    let huge = steps("<00000000> <ffffffff>");
    assert!(small > 0);
    assert_eq!(small, huge);
}

/// The items of a block are charged by their number (and their codes by
/// their bytes): a block of 300000 codes stops under a small step limit,
/// leaving the block on the stack and the map unchanged.
#[test]
fn a_huge_block_is_charged() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /M currentdict /CodeMap get def 1 begincidchar 0 1 299999 { pop <41> 1 } for",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_steps(5_000))
        .expect("no memory limit");
    assert_eq!(it.run_str("endcidchar"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("count currentdict /CodeMap get M eq")
        .expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("600001".into()));
}

/// Builds a map of 200000 records (one char each, so nothing merges) in the
/// current dictionary, open for more.
const BIG_MAP: &str = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
    /CMapName /Big1655 def 1 begincodespacerange <0000> <ffff> endcodespacerange \
    0 1 199999 { 2 string dup 0 3 index -8 bitshift 255 and put \
    dup 1 4 -1 roll 255 and put 1 begincidchar exch 1 endcidchar } for";

/// A shared code map is copied before a block changes it, and the copy is
/// charged: a program holding the map makes every block copy it.
#[test]
fn copying_a_shared_code_map_is_charged() {
    let mut it = Interp::new();
    it.run_str(BIG_MAP).expect("a big map");
    it.run_str("/Held currentdict /CodeMap get def")
        .expect("hold it");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("1 begincidchar <41> 1 endcidchar"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("count currentdict /CodeMap get Held eq")
        .expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("3".into()));
}

/// The same block on an unshared map, after the first copy, is cheap.
#[test]
fn a_block_on_an_unshared_map_is_cheap() {
    let mut it = Interp::new();
    it.run_str(BIG_MAP).expect("a big map");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    it.run_str("1 begincidchar <41> 1 endcidchar")
        .expect("cheap");
}

/// Under a `save`, the first block copies the map into the journal: charged.
#[test]
fn the_journal_copy_under_save_is_charged() {
    let mut it = Interp::new();
    it.run_str(BIG_MAP).expect("a big map");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("save 1 begincidchar <41> 1 endcidchar"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
}

/// `endcmap` moves the open blocks into the maps: charged by their size,
/// even for a map nobody shares outside a `save` (Codex round 1 on #1675).
#[test]
fn endcmap_of_a_big_unshared_map_is_charged() {
    let mut it = Interp::new();
    it.run_str(BIG_MAP).expect("a big map");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(it.run_str("endcmap"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    // Still open: a refused `endcmap` closed nothing.
    it.run_str("1 begincidchar <41> 1 endcidchar endcmap")
        .expect("still open");
}

/// `defineresource` checks every element of an `XUID`: the scan is charged
/// (Codex round 1 on #1675).
#[test]
fn a_huge_xuid_is_charged() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X1655 def \
         1 begincodespacerange <00> <ff> endcodespacerange endcmap \
         /XUID 1000000 array def 0 1 999999 { XUID exch 0 put } for",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("CMapName currentdict /CMap defineresource"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("/X1655 /CMap resourcestatus").expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("false".into()));
}

/// `usecmap` copies the parent's maps: charged by their size.
#[test]
fn usecmap_of_a_big_cmap_is_charged() {
    let mut it = Interp::new();
    it.run_str(BIG_MAP).expect("a big map");
    it.run_str("endcmap CMapName currentdict /CMap defineresource pop end end")
        .expect("define");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /Big1655 usecmap"),
        Err(PsError::StepsExceeded)
    );
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("count").expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("1".into()));
}

/// Decoding reports the records it walked, for `show` to charge (#1657):
/// a code no record maps walks them all (here a one-byte tail, shorter than
/// every code of the map).
#[test]
fn decoding_reports_its_work() {
    let mut it = Interp::new();
    it.run_str(BIG_MAP).expect("a big map");
    it.run_str("endcmap CMapName currentdict /CMap defineresource /CodeMap get end end")
        .expect("define");
    let Value::CMap(map) = it.pop().expect("map").value else {
        panic!("not a code map");
    };
    let d = map.decode_next(b"\xff");
    assert_eq!(d.cid, None);
    assert!(d.work >= 200_000, "{}", d.work);
}

// ---------------------------------------------------------------- gs parity

fn harness(cases: &[String]) -> String {
    let mut src = String::from(PRELUDE);
    src.push_str(
        "/T { countdictstack /DS1655 exch def mark exch stopped \
         { $error /errorname get == cleartomark } { ] == } ifelse \
         { countdictstack DS1655 gt { end } { exit } ifelse } loop } def\n",
    );
    for c in cases {
        src.push_str(&format!("{{ false setglobal {c} }} T\n"));
    }
    src
}

/// The gs side of the decode cases: a CIDFontType 1 font whose `BuildGlyph`
/// prints each CID, under `composefont` with each CMap; a line a case.
fn gs_decode_program() -> String {
    let mut src = cmap_definitions();
    src.push_str(
        "/CF1655 20 dict begin /CIDFontName /CF1655 def /CIDFontType 1 def \
         /CIDSystemInfo 3 dict dup begin /Registry (Adobe) def /Ordering (Test) def \
         /Supplement 0 def end def /FontMatrix [0.001 0 0 0.001 0 0] def \
         /FontBBox [0 0 1000 1000] def \
         /BuildGlyph { exch pop =only ( ) print 500 0 setcharwidth } def \
         currentdict end /CIDFont defineresource pop\n\
         /dec { /Cx exch [/CF1655 /CIDFont findresource] composefont 10 scalefont setfont \
         0 0 moveto show () = } def\n",
    );
    for (name, string, _) in DECODES {
        src.push_str(&format!("{string} /{name} dec\n"));
    }
    src
}

/// What one interpreter printed, and whether it exited cleanly.
struct Run {
    stdout: String,
    success: bool,
}

fn run_pscat(dir: &Path, program: &str) -> Run {
    std::fs::write(dir.join("harness.ps"), program).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .args(["--headless"])
        .arg("harness.ps")
        .current_dir(dir)
        .output_deadline()
        .unwrap();
    Run {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        success: out.status.success(),
    }
}

fn run_gs(dir: &Path, program: &str) -> Run {
    std::fs::write(dir.join("harness-gs.ps"), program).unwrap();
    let out = Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dBATCH", "-dNODISPLAY"])
        .arg("harness-gs.ps")
        .current_dir(dir)
        .output()
        .unwrap();
    Run {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        success: out.status.success(),
    }
}

/// The result line of each case, or why the run cannot be compared.
fn result_lines<'a>(who: &str, run: &'a Run, cases: usize) -> Result<Vec<&'a str>, String> {
    if !run.success {
        return Err(format!("{who} did not exit successfully"));
    }
    let lines: Vec<&str> = run.stdout.lines().collect();
    if lines.len() != cases {
        return Err(format!(
            "{who} printed {} lines for {cases} cases:\n{}",
            lines.len(),
            run.stdout
        ));
    }
    Ok(lines)
}

#[test]
fn the_probes_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let mut cases: Vec<String> = PROBES.iter().map(|(src, _)| src.to_string()).collect();
    cases.extend(ERRORS.iter().map(|(src, _)| src.to_string()));
    let dir = common::scratch_dir("cmap-resources-gs");
    let program = harness(&cases);
    let (ours, theirs) = (run_pscat(&dir, &program), run_gs(&dir, &program));
    let a = result_lines("pscat", &ours, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    let b = result_lines("gs", &theirs, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    for (i, (a, b)) in a.into_iter().zip(b).enumerate() {
        assert_eq!(a, b, "{}", cases[i]);
    }
}

#[test]
fn the_decodes_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("cmap-decode-gs");
    let run = run_gs(&dir, &gs_decode_program());
    let lines = result_lines("gs", &run, DECODES.len()).unwrap_or_else(|e| panic!("{e}"));
    for ((name, string, want), line) in DECODES.iter().zip(lines) {
        let got: Vec<u32> = line
            .split_whitespace()
            .map(|w| w.parse().expect("a CID"))
            .collect();
        assert_eq!(got, *want, "{name} {string}");
    }
}
