//! CMap resources and the CIDInit procedure set (#1655, part 1 of
//! `composefont`, #1272). Every expected value was measured against
//! Ghostscript 10.07.1 (`gs -dNOSAFER -dNODISPLAY`); the `*_agree_with_ghostscript`
//! tests run the same cases through gs again when it is installed. The
//! `deviation_*` tests are pscat only, where it differs.
//!
//! `usefont` and the bf operators (#1680) are pinned the same way: `BF_CASES`
//! gives each body's result at the `end...` call and at `defineresource`, as gs
//! 10.07.1 gives them, and `FONT_DECODES` the descendant font and CID of every
//! code, which gs shows through two CIDFonts whose `BuildGlyph` prints `a` or
//! `b` and the CID.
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
    // `usefont` (#1680) defines `.FontIndex` in the current dictionary.
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /.FontIndex load 3 usefont /.FontIndex load end end",
        &["0", "3"],
    ),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin 3 usefont \
         /.FontIndex load end end",
        &["3"],
    ),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         save 3 usefont restore /.FontIndex load end end",
        &["0"],
    ),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         3 usefont 4 usefont /.FontIndex load end end",
        &["4"],
    ),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin /M currentdict def \
         3 usefont begincmap /.FontIndex load M /.FontIndex known end end",
        &["0", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource dup /usefont known exch /beginbfchar known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource dup /endbfchar known exch /beginbfrange known",
        &["true", "true"],
    ),
    (
        "/CIDInit /ProcSet findresource /endbfrange known",
        &["true"],
    ),
    (
        "/Identity-H /CMap findresource /.FontIndex known",
        &["true"],
    ),
    // An array with nothing in it makes no record: no `.FontIndex` needed.
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         currentdict /.FontIndex undef 1 beginbfrange <41> <41> [] endbfrange end end",
        &[],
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
    // `usefont` and the records that carry its font (#1680).
    ("3 usefont", "undefined"),
    (
        "/CIDInit /ProcSet findresource begin systemdict begin 3 usefont",
        "invalidaccess",
    ),
    (
        "/CIDInit /ProcSet findresource begin /Identity-H /CMap findresource begin 3 usefont",
        "invalidaccess",
    ),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         currentdict /.FontIndex undef 1 begincidchar <41> 5 endcidchar",
        "undefined",
    ),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         currentdict /.FontIndex undef 1 beginbfchar <41> <41> endbfchar",
        "undefined",
    ),
    (
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         currentdict /.FontIndex undef 1 beginnotdefrange <41> <41> 5 endnotdefrange",
        "undefined",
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

/// `usefont` and the bf operators (#1680): a body between `begincmap` and
/// `endcmap`, and what gs 10.07.1 does with it: nothing (`ok`) or the error,
/// at the `end...` calls (`begincmap`, the body, `endcmap`) and then at
/// `defineresource` (`CS`, the body, `mk`). A string of zeros stands for a
/// destination only the length of which counts.
const BF_CASES: &[(&str, &str, &str)] = &[
    ("1 beginbfchar <44> <0041> endbfchar", "ok", "ok"),
    ("1 beginbfchar <44> /A endbfchar", "ok", "ok"),
    ("1 beginbfchar <44> <> endbfchar", "ok", "rangecheck"),
    ("1 beginbfchar <44> endbfchar", "ok", "rangecheck"),
    ("1 beginbfchar <44> 5 endbfchar", "typecheck", "typecheck"),
    ("1 beginbfchar 5 <41> endbfchar", "ok", "typecheck"),
    ("1 beginbfchar 5 5 endbfchar", "typecheck", "typecheck"),
    ("1 beginbfchar (D) (A) endbfchar", "ok", "ok"),
    ("1 beginbfchar /D /A endbfchar", "ok", "typecheck"),
    ("1 beginbfchar <44> [1 2] endbfchar", "ok", "rangecheck"),
    ("1 beginbfchar <44> [<41>] endbfchar", "ok", "rangecheck"),
    ("1 beginbfchar <44> 1.5 endbfchar", "typecheck", "typecheck"),
    (
        "1 beginbfchar <44> null endbfchar",
        "typecheck",
        "typecheck",
    ),
    (
        "1 beginbfchar <44> true endbfchar",
        "typecheck",
        "typecheck",
    ),
    ("1 beginbfchar <44> << >> endbfchar", "ok", "typecheck"),
    ("1 beginbfchar <44> (abc) cvx endbfchar", "ok", "ok"),
    ("1 beginbfchar <44> /A cvx endbfchar", "ok", "ok"),
    (
        "1 beginbfchar <4445464748> <41> endbfchar",
        "ok",
        "rangecheck",
    ),
    ("1 beginbfchar <44454647> <41> endbfchar", "ok", "ok"),
    ("1 beginbfchar <44> <41> <45> endbfchar", "ok", "rangecheck"),
    ("1 beginbfchar <44> <41> <45> <42> endbfchar", "ok", "ok"),
    ("1 beginbfchar endbfchar", "ok", "ok"),
    ("1 beginbfrange <44> <46> <0041> endbfrange", "ok", "ok"),
    ("1 beginbfrange <44> <46> /A endbfrange", "ok", "ok"),
    ("1 beginbfrange <44> <46> [/A /B /C] endbfrange", "ok", "ok"),
    (
        "1 beginbfrange <44> <46> [<41> <42>] endbfrange",
        "ok",
        "ok",
    ),
    ("1 beginbfrange <44> <46> [] endbfrange", "ok", "ok"),
    (
        "1 beginbfrange <44> <46> [5] endbfrange",
        "typecheck",
        "typecheck",
    ),
    (
        "1 beginbfrange <44> <46> [/A 5] endbfrange",
        "typecheck",
        "typecheck",
    ),
    ("1 beginbfrange <44> <46> <> endbfrange", "ok", "rangecheck"),
    (
        "1 beginbfrange <44> <46> 5 endbfrange",
        "typecheck",
        "typecheck",
    ),
    ("1 beginbfrange <44> <46> endbfrange", "ok", "rangecheck"),
    ("1 beginbfrange <44> <44> <41> endbfrange", "ok", "ok"),
    ("1 beginbfrange <46> <44> <41> endbfrange", "ok", "ok"),
    ("1 beginbfrange <4444> <4446> <41> endbfrange", "ok", "ok"),
    (
        "1 beginbfrange <444444> <444446> <41> endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44444444> <44444446> <41> endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <4446> <41> endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <4444> <46> <41> endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <> <46> <41> endbfrange",
        "rangecheck",
        "rangecheck",
    ),
    ("1 beginbfrange <44> <> <41> endbfrange", "ok", "rangecheck"),
    (
        "1 beginbfrange 5 <46> <41> endbfrange",
        "typecheck",
        "typecheck",
    ),
    (
        "1 beginbfrange <44> 5 <41> endbfrange",
        "typecheck",
        "typecheck",
    ),
    ("1 beginbfrange 5 5 <41> endbfrange", "ok", "typecheck"),
    ("1 beginbfrange (D) (F) (A) endbfrange", "ok", "ok"),
    (
        "1 beginbfrange <44> <46> <41> <47> endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <46> <41> <47> <48> endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <46> <41> [<47> <48>] <50> <50> <41> endbfrange",
        "typecheck",
        "typecheck",
    ),
    (
        "1 beginbfrange <44> <46> [<41> <42> <43>] <50> <50> <41> endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <ff> <ff> [<41> <42> <43>] endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <fe> <ff> [<41> <42> <43>] endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <44> <46> [<41> <42> <43>] endbfrange",
        "ok",
        "ok",
    ),
    ("1 usefont 1 beginbfchar <44> <41> endbfchar", "ok", "ok"),
    (
        "300 usefont 1 beginbfchar <44> <41> endbfchar",
        "ok",
        "rangecheck",
    ),
    ("300 usefont", "ok", "ok"),
    ("/a usefont", "ok", "ok"),
    (
        "(a) usefont 1 begincidchar <44> 5 endcidchar",
        "ok",
        "typecheck",
    ),
    ("1 usefont", "ok", "ok"),
    (
        "2 usefont 2 usefont 1 begincidchar <44> 5 endcidchar",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 begincidchar <44> 5 endcidchar 1 begincidchar <45> 6 endcidchar",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 begincidchar <44> 5 endcidchar 0 usefont 1 begincidchar <45> 6 endcidchar",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 begincidchar <44> 5 <45> 6 endcidchar",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 begincidrange <44> <45> 5 <46> <47> 7 endcidrange",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 beginnotdefrange <44> <45> 5 endnotdefrange",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 beginnotdefchar <44> 5 endnotdefchar",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 begincidrange <44> <45> 5 endcidrange 0 usefont 1 begincidrange <46> <47> 7 endcidrange",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 begincidrange <44> <45> 5 endcidrange 1 usefont 1 begincidrange <46> <47> 7 endcidrange",
        "ok",
        "ok",
    ),
    (
        "1 usefont 1 begincidrange <44> <45> 5 endcidrange 1.0 usefont 1 begincidrange <46> <47> 7 endcidrange",
        "ok",
        "typecheck",
    ),
    (
        "0 usefont 1 begincidrange <44> <45> 5 endcidrange 0.0 usefont 1 begincidrange <46> <47> 7 endcidrange",
        "ok",
        "typecheck",
    ),
    (
        "1 beginbfchar <44> <41> endbfchar 1 begincidchar <44> 5 endcidchar",
        "ok",
        "ok",
    ),
    ("1 beginbfchar <44> 255 string endbfchar", "ok", "ok"),
    (
        "1 beginbfchar <44> 256 string endbfchar",
        "rangecheck",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <46> 256 string endbfrange",
        "rangecheck",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <46> [256 string] endbfrange",
        "rangecheck",
        "rangecheck",
    ),
    (
        "1 beginbfchar <44> (A) noaccess endbfchar",
        "invalidaccess",
        "invalidaccess",
    ),
    (
        "1 beginbfchar <44> <41> noaccess endbfchar",
        "invalidaccess",
        "invalidaccess",
    ),
    (
        "1 beginbfchar <44> noaccess <41> endbfchar",
        "invalidaccess",
        "invalidaccess",
    ),
    ("1 beginbfchar <44> <41> readonly endbfchar", "ok", "ok"),
    (
        "1 beginbfrange <44> <46> <41> noaccess endbfrange",
        "invalidaccess",
        "invalidaccess",
    ),
    (
        "1 beginbfrange <44> noaccess <46> <41> endbfrange",
        "invalidaccess",
        "invalidaccess",
    ),
    (
        "1 beginbfrange <44> <46> noaccess <41> endbfrange",
        "invalidaccess",
        "invalidaccess",
    ),
    (
        "1 beginbfrange <44> <45> noaccess [<41> <42>] endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <44> <46> [<41> <42>] readonly endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <44> <46> [<41> <42>] cvx endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <44> <46> [<41> <42>] 1 packedarray endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <46> 2 packedarray endbfrange",
        "ok",
        "rangecheck",
    ),
    ("1 beginbfrange <44> 5 [<41> <42>] endbfrange", "ok", "ok"),
    (
        "1 beginbfrange 5 5 [<41> <42>] endbfrange",
        "typecheck",
        "typecheck",
    ),
    ("1 beginbfrange 5 5 [] endbfrange", "ok", "ok"),
    (
        "1 beginbfrange /a /a [<41> <42>] endbfrange",
        "typecheck",
        "typecheck",
    ),
    (
        "1 beginbfrange <> <> [<41> <42>] endbfrange",
        "rangecheck",
        "rangecheck",
    ),
    (
        "1 beginbfrange <> <46> [<41> <42>] endbfrange",
        "rangecheck",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <46> [<41> <> <42>] endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44> <46> [<41> (a) /b] endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <ffff> <ffff> [<41> <42>] endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <4444444444> <4444444444> [<41> <42>] endbfrange",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfrange <44444444> <44444444> [<41> <42>] endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfrange <44444444> <44444444> [<41> <42> <43>] endbfrange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfchar <44> <> endbfchar 1 beginbfchar /D <41> endbfchar",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfchar /D <41> endbfchar 1 beginbfchar <44> <> endbfchar",
        "ok",
        "typecheck",
    ),
    (
        "1 beginbfchar <44> <> endbfchar 1 begincidchar <45> 5 endcidchar 300 usefont",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfchar /D <41> endbfchar 1 begincidchar <45> 5 endcidchar 300 usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "typecheck",
    ),
    (
        "-1 usefont 1 begincidchar <45> 5 endcidchar (a) usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "rangecheck",
    ),
    (
        "(a) usefont 1 begincidchar <45> 5 endcidchar -1 usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "typecheck",
    ),
    (
        "-1 usefont 1 beginnotdefchar <45> 5 endnotdefchar (a) usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 beginnotdefchar <45> 5 endnotdefchar -1 usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "rangecheck",
    ),
    (
        "256 usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "rangecheck",
    ),
    ("255 usefont 1 begincidchar <45> 5 endcidchar", "ok", "ok"),
    (
        "0 usefont 1 beginbfchar <44> <41> endbfchar 1 usefont 1 beginbfchar <44> <41> endbfchar",
        "ok",
        "ok",
    ),
    (
        "1 beginnotdefrange <00> <ff> 3 endnotdefrange 1 beginbfchar <44> <41> endbfchar",
        "ok",
        "ok",
    ),
    (
        "(a) usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "typecheck",
    ),
    (
        "1 begincodespacerange <00> endcodespacerange (a) usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "rangecheck",
    ),
    (
        "(a) usefont 1 begincidchar <45> 5 endcidchar 1 begincodespacerange <00> endcodespacerange",
        "ok",
        "rangecheck",
    ),
    ("1 beginbfchar /D <41> <45> endbfchar", "ok", "rangecheck"),
    ("1 beginbfchar <44> <> <45> endbfchar", "ok", "rangecheck"),
    ("1 beginbfchar /D <41> <45> <> endbfchar", "ok", "typecheck"),
    (
        "1 begincidchar <45> 5 <46> endcidchar (a) usefont 1 begincidchar <45> 5 endcidchar",
        "ok",
        "rangecheck",
    ),
    (
        "(a) usefont 1 begincidchar <45> 5 <46> endcidchar",
        "ok",
        "rangecheck",
    ),
    (
        "(a) usefont 1 begincidchar <45> 5 <4647> 9 endcidchar",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 begincidchar <45464748494a> 5 endcidchar",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 begincidrange <46> <45> 9 endcidrange",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 beginbfrange <46> <45> [<41>] endbfrange",
        "ok",
        "typecheck",
    ),
    (
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincodespacerange <0000> <ffff> endcodespacerange",
        "ok",
        "ok",
    ),
    (
        "1 beginbfchar <44> <> endbfchar 1 begincidchar <45464748494a> 5 endcidchar",
        "ok",
        "rangecheck",
    ),
    (
        "1 begincidchar <45464748494a> 5 endcidchar 1 beginbfchar /D <41> endbfchar",
        "ok",
        "rangecheck",
    ),
    (
        "300 usefont 1 beginbfchar /D <41> endbfchar",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 beginbfchar <44> <> endbfchar",
        "ok",
        "typecheck",
    ),
    (
        "300 usefont 1 beginbfchar <44> << >> endbfchar",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 beginbfchar <4445464748> <41> endbfchar",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 beginbfchar <44> [<41>] endbfchar",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 beginbfrange <4444444444> <4444444445> <41> endbfrange",
        "ok",
        "typecheck",
    ),
    (
        "(a) usefont 1 beginbfrange <44> <4446> <41> endbfrange",
        "ok",
        "typecheck",
    ),
    (
        "300 usefont 1 beginbfchar <44> <41> /D <41> endbfchar",
        "ok",
        "rangecheck",
    ),
    (
        "1 beginbfchar <44> <41> /D <41> endbfchar 300 usefont 1 beginbfchar <44> <41> endbfchar",
        "ok",
        "typecheck",
    ),
    (
        "1 beginbfchar <44> <> /D <41> endbfchar",
        "ok",
        "rangecheck",
    ),
    ("1 beginbfchar /D <41> <44> <> endbfchar", "ok", "typecheck"),
];

/// Name of the case, body, string (PostScript syntax), and for each code gs's
/// `show` reaches the descendant font (`a` is 0, `b` is 1) and the CID it
/// draws (a tail too short to be a code is CID 0). The bf records decode to CID 0 here, where gs draws the
/// glyph a name stands for (no case here uses one).
type FontDecode = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(u8, u32)],
);

const FONT_DECODES: &[FontDecode] = &[
    (
        "bfchar inside a cidrange",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <45> 10 endcidrange 1 beginbfchar <43> <0041> endbfchar",
        "(ABCDEF)",
        &[(0, 10), (0, 11), (0, 0), (0, 13), (0, 14), (0, 0)],
    ),
    (
        "cidrange after a bfchar wins",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 beginbfchar <43> <0041> endbfchar 1 begincidrange <41> <45> 10 endcidrange",
        "(ABCDEF)",
        &[(0, 10), (0, 11), (0, 12), (0, 13), (0, 14), (0, 0)],
    ),
    (
        "bfrange of one byte",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfrange <42> <44> <0041> endbfrange",
        "(ABCDEF)",
        &[(0, 10), (0, 0), (0, 0), (0, 0), (0, 14), (0, 15)],
    ),
    (
        "bfrange with its ends reversed matches nothing",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfrange <44> <42> <0041> endbfrange",
        "(ABCDEF)",
        &[(0, 10), (0, 11), (0, 12), (0, 13), (0, 14), (0, 15)],
    ),
    (
        "a bfrange array shorter than its range",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfrange <42> <45> [<0041> <0042>] endbfrange",
        "(ABCDEF)",
        &[(0, 10), (0, 0), (0, 0), (0, 13), (0, 14), (0, 15)],
    ),
    (
        "a bfrange array longer than its range",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfrange <42> <42> [<0041> <0042> <0043>] endbfrange",
        "(ABCDEF)",
        &[(0, 10), (0, 0), (0, 0), (0, 0), (0, 14), (0, 15)],
    ),
    (
        "a bfrange array of names",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfrange <42> <44> [<0041> <0042> <0043>] endbfrange",
        "(ABCDEF)",
        &[(0, 10), (0, 0), (0, 0), (0, 0), (0, 14), (0, 15)],
    ),
    (
        "a bfrange array counts the last byte up and wraps",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <00> <ff> 100 endcidrange 1 beginbfrange <fe> <ff> [<41> <42> <43>] endbfrange",
        "(\\375\\376\\377\\000\\001)",
        &[(0, 353), (0, 0), (0, 0), (0, 0), (0, 101)],
    ),
    (
        "a bfrange of a single code",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfrange <43> <43> <0041> endbfrange",
        "(ABCDEF)",
        &[(0, 10), (0, 11), (0, 0), (0, 13), (0, 14), (0, 15)],
    ),
    (
        "a bfchar then a cidchar of the same code",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 beginbfchar <43> <0041> endbfchar 1 begincidchar <43> 5 endcidchar",
        "(ABCD)",
        &[(0, 0), (0, 0), (0, 5), (0, 0)],
    ),
    (
        "a bfchar over notdef",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 beginnotdefrange <00> <ff> 7 endnotdefrange 1 beginbfchar <43> <0041> endbfchar",
        "(ABCD)",
        &[(0, 7), (0, 7), (0, 0), (0, 7)],
    ),
    (
        "two bfchars in one block",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 2 beginbfchar <42> <0041> <44> <0041> endbfchar",
        "(ABCDEF)",
        &[(0, 10), (0, 0), (0, 12), (0, 0), (0, 14), (0, 15)],
    ),
    (
        "two-byte bfrange matches three-byte codes",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <00> <ff> 100 endcidrange 1 beginbfrange <0041> <0043> <0041> endbfrange",
        "(\\000\\000A\\000\\000C\\000\\000D\\000A\\000B)",
        &[
            (0, 0),
            (0, 0),
            (0, 100),
            (0, 100),
            (0, 168),
            (0, 100),
            (0, 165),
            (0, 100),
            (0, 166),
        ],
    ),
    (
        "two-byte bfrange prefix and key",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <00> <ff> 100 endcidrange 1 beginbfrange <0141> <0143> <0041> endbfrange",
        "(\\001\\001A\\001\\001C\\001\\001D\\001A\\001B)",
        &[
            (0, 0),
            (0, 0),
            (0, 101),
            (0, 101),
            (0, 168),
            (0, 101),
            (0, 165),
            (0, 101),
            (0, 166),
        ],
    ),
    (
        "a two-byte bfrange with a high end of another size matches nothing",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <00> <ff> 100 endcidrange 1 beginbfrange <0041> <0043> <0041> endbfrange",
        "(AB)",
        &[(0, 165), (0, 166)],
    ),
    (
        "a two-byte bfchar",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfchar <4142> <0041> endbfchar",
        "(ABCABCD)",
        &[(0, 0), (0, 12), (0, 0), (0, 12), (0, 13)],
    ),
    (
        "a two-byte bfchar and a partial match",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfchar <4142> <0041> endbfchar",
        "(AACAB)",
        &[(0, 10), (0, 10), (0, 12), (0, 0)],
    ),
    (
        "a three-byte bfchar",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfchar <414243> <0041> endbfchar",
        "(ABCABDABC)",
        &[(0, 0), (0, 10), (0, 11), (0, 13), (0, 0)],
    ),
    (
        "a four-byte bfchar",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <46> 10 endcidrange 1 beginbfchar <41424344> <0041> endbfchar",
        "(ABCDABCE)",
        &[(0, 0), (0, 10), (0, 11), (0, 12), (0, 14)],
    ),
    (
        "only a two-byte bfchar sets the shortest code",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 beginbfchar <4142> <0041> endbfchar",
        "(ABCDEFG)",
        &[(0, 0), (0, 0), (0, 0), (0, 0)],
    ),
    (
        "only a one-byte bfrange sets the shortest code",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 beginbfrange <41> <43> <0041> endbfrange",
        "(ABCDEFG)",
        &[(0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
    ),
    (
        "only a two-byte bfrange sets the shortest code",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 beginbfrange <0041> <0043> <0041> endbfrange",
        "(ABCDEFGH)",
        &[(0, 0), (0, 0), (0, 0)],
    ),
    (
        "a one-byte cidchar shortens the shortest code",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 beginbfchar <4142> <0041> endbfchar 1 begincidchar <5a> 3 endcidchar",
        "(ABCDEFG)",
        &[(0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
    ),
    (
        "usefont before a cidrange",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 begincidrange <41> <43> 10 endcidrange",
        "(ABCDEF)",
        &[(1, 10), (1, 11), (1, 12), (1, 0), (1, 0), (1, 0)],
    ),
    (
        "usefont between blocks",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 begincidrange <41> <43> 10 endcidrange 1 usefont 1 begincidrange <44> <45> 20 endcidrange 0 usefont 1 begincidchar <46> 30 endcidchar",
        "(ABCDEFG)",
        &[(0, 10), (0, 11), (0, 12), (1, 20), (1, 21), (0, 30), (0, 0)],
    ),
    (
        "usefont for a cidchar",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 begincidchar <41> 10 endcidchar 0 usefont 1 begincidchar <42> 11 endcidchar",
        "(ABC)",
        &[(1, 10), (0, 11), (1, 0)],
    ),
    (
        "usefont for a notdefrange",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 beginnotdefrange <00> <ff> 7 endnotdefrange 0 usefont 1 begincidchar <42> 11 endcidchar",
        "(ABC)",
        &[(1, 7), (0, 11), (1, 7)],
    ),
    (
        "usefont for a bfchar and a bfrange",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 beginbfchar <41> <0041> endbfchar 0 usefont 1 beginbfrange <42> <43> <0041> endbfrange 1 usefont 1 begincidrange <44> <46> 20 endcidrange",
        "(ABCDEFG)",
        &[(1, 0), (0, 0), (0, 0), (1, 20), (1, 21), (1, 22), (1, 0)],
    ),
    (
        "an unmapped code takes the font of the shortest mapping",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 begincidchar <41> 10 endcidchar",
        "(ABC)",
        &[(1, 10), (1, 0), (1, 0)],
    ),
    (
        "an unmapped code takes the earliest font of the shortest",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 begincidchar <41> 10 endcidchar 0 usefont 1 begincidchar <42> 10 endcidchar",
        "(ABC)",
        &[(1, 10), (0, 10), (1, 0)],
    ),
    (
        "usefont inside a CMap it uses",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 begincidrange <41> <43> 10 endcidrange",
        "(ABC)",
        &[(1, 10), (1, 11), (1, 12)],
    ),
    (
        "an overridden usefont in a nested dictionary",
        "1 begincodespacerange <00> <ff> endcodespacerange 1 usefont 1 begincidrange <41> <43> 10 endcidrange 20 dict begin 0 usefont 1 begincidrange <44> <45> 20 endcidrange end 1 begincidrange <46> <46> 30 endcidrange",
        "(ABCDEFG)",
        &[(1, 10), (1, 11), (1, 12), (0, 20), (0, 21), (1, 30), (1, 0)],
    ),
    (
        "usefont defined in a nested dictionary",
        "1 begincodespacerange <00> <ff> endcodespacerange 20 dict begin 1 usefont 1 begincidrange <41> <43> 10 endcidrange end 1 begincidrange <44> <46> 20 endcidrange",
        "(ABCDEFG)",
        &[(1, 10), (1, 11), (1, 12), (0, 20), (0, 21), (0, 22), (1, 0)],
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

/// [`decode`] with the descendant font of each code.
fn decode_fonts(it: &mut Interp, name: &str, string: &str) -> Vec<(u8, u32)> {
    it.run_str(&format!("/{name} /CMap findresource /CodeMap get {string}"))
        .expect("lookup");
    let bytes = match it.pop().expect("string").value {
        Value::String(s) => s.to_vec(),
        _ => panic!("not a string"),
    };
    let Value::CMap(map) = it.pop().expect("code map").value else {
        panic!("{name}: CodeMap is not a code map");
    };
    let mut out = Vec::new();
    let mut rest = &bytes[..];
    while !rest.is_empty() {
        let d = map.decode_next(rest);
        assert!(d.consumed >= 1 && d.consumed <= rest.len(), "{name}");
        out.push((d.font_index, d.cid.unwrap_or(0)));
        rest = &rest[d.consumed..];
    }
    out
}

/// A `BF_CASES` row as a program: the body at the `end...` calls, or built and
/// defined as a resource.
fn bf_program(i: usize, body: &str, define: bool) -> String {
    if define {
        format!("/Q1680n{i} {{ CS {body} }} mk (ok)")
    } else {
        format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap {body} \
             endcmap end end"
        )
    }
}

/// What gs prints for a case: the stack, or the error.
fn gs_shows(result: Result<Vec<String>, String>) -> String {
    match result {
        Ok(stack) => format!("[{}]", stack.join(" ")),
        Err(e) => format!("/{e}"),
    }
}

fn want_bf(result: &str) -> String {
    match result {
        "ok" => String::new(),
        e => format!("/{e}"),
    }
}

#[test]
fn usefont_and_the_bf_operators_refuse_what_gs_refuses() {
    for (i, (body, at_end, at_define)) in BF_CASES.iter().enumerate() {
        let got = gs_shows(eval(&bf_program(i, body, false)));
        let want = if *at_end == "ok" {
            "[]".to_string()
        } else {
            want_bf(at_end)
        };
        assert_eq!(got, want, "at the end... call: {body}");
        let got = gs_shows(eval(&bf_program(i, body, true)));
        let want = if *at_define == "ok" {
            "[(ok)]".to_string()
        } else {
            want_bf(at_define)
        };
        assert_eq!(got, want, "defined: {body}");
    }
}

#[test]
fn strings_decode_to_the_fonts_and_cids_gs_draws() {
    let mut it = Interp::with_page(50, 50).expect("test page");
    it.run_str(PRELUDE).expect("prelude");
    for (i, (what, body, _, _)) in FONT_DECODES.iter().enumerate() {
        it.run_str(&format!("/F1680n{i} {{ CS {body} }} mk"))
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
    }
    for (i, (what, _, string, want)) in FONT_DECODES.iter().enumerate() {
        assert_eq!(
            decode_fonts(&mut it, &format!("F1680n{i}"), string),
            *want,
            "{what}"
        );
    }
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

/// pscat only. gs keeps a CMap's maps in `.CodeMapData` and `.TempMaps` and
/// sets `CodeMap` from `null` at `defineresource`; pscat keeps them in
/// `CodeMap`, there from `begincmap` on.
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

/// pscat only. gs accepts an empty code in `beginbfchar` and `beginbfrange`
/// (`<> <41>`, `<> <>`) and then loops forever in `show`, which takes no bytes
/// of the string for it; pscat raises `rangecheck` at the `end...` call, as
/// it does for an empty code in `begincidchar` and `begincidrange`.
#[test]
fn deviation_an_empty_bf_code_is_refused() {
    for body in [
        "1 beginbfchar <> <41> endbfchar",
        "1 beginbfrange <> <> <41> endbfrange",
        "1 beginbfrange <> <> [<41>] endbfrange",
    ] {
        assert_eq!(
            eval(&format!("/E1680 {{ CS {body} }} mk")),
            Err("rangecheck".into()),
            "{body}"
        );
    }
}

/// pscat only. gs shows a glyph a bf record names (`/A`) by name, to a
/// CIDFont's `BuildGlyph`; pscat keeps no value for a bf record and draws
/// CID 0, which is also what gs draws for a string value.
#[test]
fn deviation_a_bf_glyph_name_decodes_to_cid_0() {
    let mut it = Interp::with_page(50, 50).expect("test page");
    it.run_str(PRELUDE).expect("prelude");
    it.run_str(
        "/G1680 { CS 1 begincidrange <41> <46> 10 endcidrange \
         1 beginbfchar <43> /A endbfchar 1 beginbfrange <44> <45> [/B /C] endbfrange } mk",
    )
    .expect("define");
    let got: Vec<u32> = decode_fonts(&mut it, "G1680", "(ABCDEF)")
        .into_iter()
        .map(|(_, cid)| cid)
        .collect();
    assert_eq!(got, [10, 11, 0, 0, 0, 15]);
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

/// The same for a bf block: it changes the map through the same copy.
#[test]
fn a_bf_block_on_a_shared_map_charges_the_copy() {
    let mut it = Interp::new();
    it.run_str(BIG_MAP).expect("a big map");
    it.run_str("/Held currentdict /CodeMap get def")
        .expect("hold it");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(
        it.run_str("1 beginbfchar <41> <41> endbfchar"),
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

/// `endbfchar` charges the walk to its mark and its groups, as the cid calls
/// do (#1680): a block of 300000 pairs stops under a small step limit,
/// leaving the block on the stack and the map unchanged.
#[test]
fn a_huge_bfchar_block_is_charged() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /M currentdict /CodeMap get def 1 beginbfchar 0 1 299999 { pop <41> <41> } for",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_steps(5_000))
        .expect("no memory limit");
    assert_eq!(it.run_str("endbfchar"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("count currentdict /CodeMap get M eq")
        .expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("600001".into()));
}

/// An array value makes a record for each element, so one operand is as
/// costly as the array is long.
#[test]
fn a_huge_bfrange_array_is_charged() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /M currentdict /CodeMap get def 1 beginbfrange <41> <41> \
         [ 300000 { /A } repeat ]",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_steps(2_000))
        .expect("no memory limit");
    assert_eq!(it.run_str("endbfrange"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
    it.set_limits(Limits::none()).expect("no memory limit");
    it.run_str("count currentdict /CodeMap get M eq")
        .expect("probe");
    assert_eq!(it.pop().map(|o| o.repr()), Ok("true".into()));
    assert_eq!(it.pop().map(|o| o.repr()), Ok("4".into()));
}

/// The code strings are copied, and the copy is charged by its bytes.
#[test]
fn the_codes_of_a_bf_call_are_charged_by_their_bytes() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         /M currentdict /CodeMap get def 1 beginbfchar 4194304 string <41>",
    )
    .expect("setup");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(it.run_str("endbfchar"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
}

/// A code over 4 bytes makes no record, so an array of destinations does not
/// copy it once an element (Codex round 1 on #1748): 4096 destinations of a
/// 4 MiB code are 16 GiB of copying that no step limit would see.
#[test]
fn a_long_bf_code_is_not_copied_for_every_destination() {
    common::within_cpu_budget(
        "bfrange of 4096 destinations over a 4 MiB code",
        std::time::Duration::from_millis(100),
        3,
        || {
            let mut it = Interp::new();
            it.run_str(
                "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
                 1 beginbfrange 4194304 string <> \
                 [ 4096 { <41> } repeat ] endbfrange",
            )
            .expect("the call");
        },
    );
}

/// `usefont` under a `save` journals the current dictionary: charged.
#[test]
fn usefont_under_save_charges_the_journal_copy() {
    let mut it = Interp::new();
    it.run_str(
        "/CIDInit /ProcSet findresource begin 400000 dict begin \
         0 1 299999 { 16 string cvs cvn 0 def } for",
    )
    .expect("a big dictionary");
    it.set_limits(Limits::none().with_max_steps(1_000))
        .expect("no memory limit");
    assert_eq!(it.run_str("save 3 usefont"), Err(PsError::StepsExceeded));
    assert!(it.steps_used() > 0);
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

#[test]
fn usefont_and_the_bf_operators_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let mut cases = Vec::new();
    for (i, (body, _, _)) in BF_CASES.iter().enumerate() {
        cases.push(bf_program(i, body, false));
        cases.push(bf_program(i, body, true));
    }
    let dir = common::scratch_dir("cmap-bf-gs");
    let program = harness(&cases);
    let (ours, theirs) = (run_pscat(&dir, &program), run_gs(&dir, &program));
    let a = result_lines("pscat", &ours, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    let b = result_lines("gs", &theirs, cases.len()).unwrap_or_else(|e| panic!("{e}"));
    for (i, (a, b)) in a.into_iter().zip(b).enumerate() {
        assert_eq!(a, b, "{}", cases[i]);
    }
}

/// The gs side of the font decodes: two CIDFontType 1 fonts, `a` and `b`,
/// whose `BuildGlyph` prints its tag and the CID; a line a case.
fn gs_font_decode_program() -> String {
    let mut src = String::from(PRELUDE);
    src.push_str(
        "/mkf { /nm exch def /tg exch def 20 dict begin /CIDFontName nm def \
         /CIDFontType 1 def /CIDSystemInfo 3 dict dup begin /Registry (Adobe) def \
         /Ordering (Test) def /Supplement 0 def end def \
         /FontMatrix [0.001 0 0 0.001 0 0] def /FontBBox [0 0 1000 1000] def \
         /BuildGlyph [ /exch load /pop load tg /print load /=only load ( ) \
         /print load 500 0 /setcharwidth load ] cvx def \
         currentdict end nm exch /CIDFont defineresource pop } def \
         (a) /CFA1680 mkf (b) /CFB1680 mkf \
         /dec { /Cx exch [/CFA1680 /CIDFont findresource /CFB1680 /CIDFont findresource] \
         composefont 10 scalefont setfont 0 0 moveto show () = } def\n",
    );
    for (i, (_, body, string, _)) in FONT_DECODES.iter().enumerate() {
        src.push_str(&format!(
            "/F1680n{i} {{ CS {body} }} mk {string} /F1680n{i} dec\n"
        ));
    }
    src
}

#[test]
fn the_font_decodes_agree_with_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("cmap-font-decode-gs");
    let run = run_gs(&dir, &gs_font_decode_program());
    let lines = result_lines("gs", &run, FONT_DECODES.len()).unwrap_or_else(|e| panic!("{e}"));
    for ((what, _, _, want), line) in FONT_DECODES.iter().zip(lines) {
        let got: Vec<(u8, u32)> = line
            .split_whitespace()
            .map(|w| {
                let font = u8::from(w.starts_with('b'));
                (font, w[1..].parse().expect("a CID"))
            })
            .collect();
        assert_eq!(got, *want, "{what}");
    }
}

// ------------------------------------------------ pdftops, end to end

/// Pixels of `program` on a `w` x `h` page from gs (`ppmraw`, 72 dpi), top
/// row first.
fn gs_page(program: &str, w: u32, h: u32) -> Vec<u8> {
    let dir = common::scratch_dir("pscat-cmap-pdftops-gs");
    let file = dir.join("t.ps");
    std::fs::write(&file, program).expect("write");
    let out = dir.join("t.ppm");
    let status = Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=ppmraw",
            "-r72",
        ])
        .arg(format!("-g{w}x{h}"))
        .arg(format!("-sOutputFile={}", out.display()))
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run gs");
    assert!(status.success(), "gs rejected the program");
    let ppm = std::fs::read(&out).expect("gs output");
    let _ = std::fs::remove_dir_all(&dir);
    ppm[ppm.len() - (w * h * 3) as usize..].to_vec()
}

/// The box (left, top, right, bottom) of the pixels darker than mid gray, and
/// how many there are.
fn ink(pixel: impl Fn(u32, u32) -> u8, w: u32, h: u32) -> (u32, u32, u32, u32, u32) {
    let (mut l, mut t, mut r, mut b, mut n) = (w, h, 0, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if pixel(x, y) < 128 {
                (l, t, r, b, n) = (l.min(x), t.min(y), r.max(x), b.max(y), n + 1);
            }
        }
    }
    (l, t, r, b, n)
}

/// What `pdftops -level3` writes for a PDF with text is run whole: its
/// prolog defines the `Identity-H` and `Identity-V` CMaps with `0 usefont`
/// (#1680; the end-to-end test of #1731 used to strip those lines), and the
/// page then shows its text. gs and pscat draw the same words in the same
/// place; the faces differ, so the ink is compared as a box, not pixel for
/// pixel.
#[test]
fn a_pdftops_file_with_text_runs_whole_and_draws_where_gs_draws() {
    let have_pdftops = Command::new("pdftops")
        .arg("-v")
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success());
    if !common::gs_available() || !have_pdftops {
        return;
    }
    let dir = common::scratch_dir("pscat-cmap-pdftops");
    let (src, pdf, ps) = (dir.join("t.ps"), dir.join("t.pdf"), dir.join("t_out.ps"));
    std::fs::write(
        &src,
        "%!PS\n/Helvetica findfont 36 scalefont setfont 100 300 moveto (Hello PDF) show showpage\n",
    )
    .expect("write");
    let made = Command::new("gs")
        .args([
            "-q",
            "-dNOSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-sDEVICE=pdfwrite",
        ])
        .arg(format!("-sOutputFile={}", pdf.display()))
        .arg(&src)
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run gs");
    assert!(made.success(), "gs pdfwrite");
    let status = Command::new("pdftops")
        .arg("-level3")
        .args([&pdf, &ps])
        .stdin(std::process::Stdio::null())
        .status_deadline()
        .expect("run pdftops");
    assert!(status.success(), "pdftops");
    let program = std::fs::read_to_string(&ps).expect("pdftops output");
    let _ = std::fs::remove_dir_all(&dir);
    if !program.contains("usefont") {
        eprintln!("pdftops wrote no CMap: skipped");
        return;
    }
    let (w, h) = (612, 792);
    let theirs = gs_page(&program, w, h);
    let mut it = Interp::with_page(w, h).expect("page");
    it.run_str(&program)
        .unwrap_or_else(|e| panic!("{}", it.error_report(&e)));
    let ours = ink(
        |x, y| it.gfx().pixmap.pixel(x, y).map_or(255, |p| p.green()),
        w,
        h,
    );
    let gs = ink(|x, y| theirs[((y * w + x) * 3 + 1) as usize], w, h);
    assert!(gs.4 > 300, "gs drew no text: {gs:?}");
    let near = |a: u32, b: u32, tol: u32| a.abs_diff(b) <= tol;
    assert!(
        near(ours.0, gs.0, 6)
            && near(ours.1, gs.1, 8)
            && near(ours.2, gs.2, 12)
            && near(ours.3, gs.3, 8),
        "ink box (left, top, right, bottom, pixels): pscat {ours:?}, gs {gs:?}"
    );
}
