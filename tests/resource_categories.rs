//! The `Category` resource category, `resourceforall`, and the built-in
//! resource instances (#1602, #1218). The table below is run by pscat,
//! compared with the lines pinned from Ghostscript 10.07.1, and (when `gs` is
//! installed) run through `gs` too, so it is both the specification and its
//! evidence. What pscat does differently on purpose is in the tests after
//! the table, each with the reason.
//!
//! The Adobe Illustrator 10 and CS6 prologs in the corpus sweep
//! (`notes/1280-corpus-sweep.md`) stopped at `/Generic /Category
//! findresource`; the `Adobe prolog` cases run the lines they use.

use std::process::Command;

mod common;

use common::CommandDeadline as _;
use pscat::Interp;

/// `(name, body, what gs prints)`. Each body runs in a fresh `stopped`
/// with the dictionary stack and the operand stack cleaned up after it. A
/// body that says `CAT` gets a category of its own by that name, made the way
/// the Adobe prologs make one (a copy of `Generic`, defined in `Category`),
/// so the cases do not see each other's instances.
const CASES: &[(&str, &str, &str)] = &[
    (
        "Generic is a category",
        "/Generic /Category resourcestatus b b b",
        "true -1 0",
    ),
    (
        "Category is a category",
        "/Category /Category resourcestatus b b b",
        "true -1 0",
    ),
    (
        "Font is a category",
        "/Font /Category resourcestatus b b b",
        "true -1 0",
    ),
    (
        "ColorSpace is a category",
        "/ColorSpace /Category resourcestatus b b b",
        "true -1 0",
    ),
    (
        "an unknown name is not a category",
        "/NoSuchCategory /Category resourcestatus b",
        "false",
    ),
    (
        "a string key is the same key",
        "(Generic) /Category resourcestatus b b b",
        "true -1 0",
    ),
    (
        "an instance names its category",
        "/Generic /Category findresource /Category get b \
         /Category /Category findresource /Category get b \
         /Font /Category findresource /Category get b",
        "Generic Category Font",
    ),
    (
        "findresource of a category is its own category's instance",
        "/Generic /Category findresource dup /Category get /Category findresource eq b \
         /Generic /Category findresource /Generic /Category findresource eq b \
         /Generic /Category findresource /Font /Category findresource eq b",
        "true true false",
    ),
    (
        "an instance has the PLRM's procedures",
        "/Generic /Category findresource dup /DefineResource known b \
         dup /UndefineResource known b dup /FindResource known b \
         dup /ResourceStatus known b /ResourceForAll known b",
        "true true true true true",
    ),
    (
        "InstanceType names the instances' type",
        "/Category /Category findresource /InstanceType get b \
         /Encoding /Category findresource /InstanceType get b \
         /ShadingType /Category findresource /InstanceType get b \
         /Form /Category findresource /InstanceType get b",
        "dicttype arraytype integertype dicttype",
    ),
    (
        "Generic has no InstanceType",
        "/Generic /Category findresource /InstanceType known b",
        "false",
    ),
    (
        "the procedures run in the dictionary, as the PLRM has findresource do",
        "/Generic /Category findresource begin \
         /K 5 /Generic defineresource pop /K FindResource b /K ResourceStatus b b b end",
        "5 true -1 0",
    ),
    (
        "the procedures' DefineResource and UndefineResource",
        "/Generic /Category findresource begin /K 9 DefineResource b \
         /K UndefineResource /K ResourceStatus b end",
        "9 false",
    ),
    (
        "a copy of Generic defined as a category (the Adobe prolog)",
        "currentglobal true setglobal \
         /CSA /Generic /Category findresource dup length dict copy /Category defineresource pop \
         setglobal \
         /CSA /Category resourcestatus b b b \
         /CSA /Category findresource /Category get b",
        "true -1 0 CSA",
    ),
    (
        "a defined category takes instances",
        "currentglobal true setglobal \
         /CSA /Generic /Category findresource dup length dict copy /Category defineresource pop \
         setglobal \
         /k 5 /CSA defineresource b /k /CSA findresource b /k /CSA resourcestatus b b b \
         /k /CSA undefineresource /k /CSA resourcestatus b",
        "5 5 true -1 0 false",
    ),
    (
        "a defined category is listed",
        "currentglobal true setglobal \
         /CSA /Generic /Category findresource dup length dict copy /Category defineresource pop \
         setglobal \
         0 (CS*) { pop 1 add } 40 string /Category resourceforall b",
        "1",
    ),
    (
        "a category's instance is a dictionary",
        "/NotADict 5 /Category defineresource",
        "!typecheck",
    ),
    (
        "a ProcSet is a dictionary",
        "/NotADict 5 /ProcSet defineresource",
        "!typecheck",
    ),
    (
        "an Encoding is an array",
        "/E1 [1 2] /Encoding defineresource length b /E1 /Encoding findresource length b",
        "2 2",
    ),
    (
        "an Encoding is not a dictionary",
        "/E2 << >> /Encoding defineresource",
        "!typecheck",
    ),
    (
        "a ShadingType instance is an integer",
        "/S1 3 /ShadingType defineresource b",
        "3",
    ),
    (
        "a ShadingType instance is not an array",
        "/S2 [1] /ShadingType defineresource",
        "!typecheck",
    ),
    (
        "Generic takes anything",
        "/G1 3 /Generic defineresource b /G2 (s) /Generic defineresource b",
        "3 s",
    ),
    (
        "StandardEncoding is an Encoding instance",
        "/StandardEncoding /Encoding resourcestatus b b b \
         /StandardEncoding /Encoding findresource StandardEncoding eq b",
        "true -1 0 true",
    ),
    (
        "ISOLatin1Encoding is an Encoding instance",
        "/ISOLatin1Encoding /Encoding resourcestatus b b b \
         /ISOLatin1Encoding /Encoding findresource ISOLatin1Encoding eq b",
        "true -1 0 true",
    ),
    (
        "an encoding nobody defined is not one",
        "/NoSuchEncoding /Encoding resourcestatus b",
        "false",
    ),
    (
        "undefining a built-in instance changes nothing",
        "/StandardEncoding /Encoding undefineresource \
         /StandardEncoding /Encoding resourcestatus b pop pop \
         /Font /Category undefineresource /Font /Category resourcestatus b pop pop",
        "true true",
    ),
    (
        "resourceforall visits each matching key",
        "/k1 1 CAT defineresource pop /k2 2 CAT defineresource pop \
         /n 0 def (k*) { pop /n n 1 add def } 100 string CAT resourceforall n b \
         /n 0 def (k?) { pop /n n 1 add def } 100 string CAT resourceforall n b \
         /n 0 def (k1) { pop /n n 1 add def } 100 string CAT resourceforall n b \
         /n 0 def (x*) { pop /n n 1 add def } 100 string CAT resourceforall n b",
        "2 2 1 0",
    ),
    (
        "resourceforall gives each key as a string, in the scratch string",
        "/k1 1 CAT defineresource pop \
         (k*) { dup type b dup length b } 100 string CAT resourceforall",
        "stringtype 2",
    ),
    (
        "resourceforall template escapes",
        "/k* 1 CAT defineresource pop /kx 1 CAT defineresource pop \
         /n 0 def (k\\\\*) { pop /n n 1 add def } 100 string CAT resourceforall n b",
        "1",
    ),
    (
        "resourceforall keys that are not names or strings come as they are",
        "5 1 CAT defineresource pop (ab) 1 CAT defineresource pop \
         /n 0 def (*) { pop /n n 1 add def } 100 string CAT resourceforall n b",
        "2",
    ),
    (
        "resourceforall passes a number key untouched",
        "5 1 CAT defineresource pop \
         (*) { dup type b b } 100 string CAT resourceforall",
        "integertype 5",
    ),
    (
        "resourceforall exit",
        "/k1 1 CAT defineresource pop /k2 2 CAT defineresource pop \
         /n 0 def (k*) { pop /n n 1 add def exit } 100 string CAT resourceforall n b",
        "1",
    ),
    (
        "resourceforall leaves what the procedure leaves",
        "/k1 1 CAT defineresource pop /k2 2 CAT defineresource pop \
         mark (k*) { pop 7 } 100 string CAT resourceforall counttomark b",
        "2",
    ),
    (
        "resourceforall with a scratch string too short",
        "/longkey 1 CAT defineresource pop (long*) { pop } 3 string CAT resourceforall",
        "!rangecheck",
    ),
    (
        "resourceforall template must be a string",
        "/a { pop } 100 string CAT resourceforall",
        "!typecheck",
    ),
    (
        "a category defined in global VM survives restore",
        "save /rsA mkcat restore /rsA /Category resourcestatus b pop pop",
        "true",
    ),
    (
        "an instance defined in global VM survives restore",
        "/rsB mkcat save currentglobal true setglobal /k 5 /rsB defineresource pop setglobal \
         restore /k /rsB resourcestatus b pop pop",
        "true",
    ),
    (
        "an instance defined in local VM does not",
        "/rsC mkcat save /k 5 /rsC defineresource pop restore /k /rsC resourcestatus b",
        "false",
    ),
    (
        "an undefineresource made in global VM survives restore",
        "/rsD mkcat currentglobal true setglobal /k 5 /rsD defineresource pop setglobal \
         save currentglobal true setglobal /k /rsD undefineresource setglobal restore \
         /k /rsD resourcestatus b",
        "false",
    ),
    (
        "a local write and then a global one: restore keeps the global one",
        "/rsE mkcat save /a 1 /rsE defineresource pop \
         true setglobal /b 2 /rsE defineresource pop false setglobal restore \
         /b /rsE resourcestatus b pop pop /a /rsE resourcestatus b",
        "true false",
    ),
    (
        "the same under two saves",
        "/rsF mkcat save /a 1 /rsF defineresource pop save \
         true setglobal /b 2 /rsF defineresource pop false setglobal restore restore \
         /b /rsF resourcestatus b pop pop",
        "true",
    ),
    (
        "a local undefineresource leaves a global instance",
        "/rsG mkcat currentglobal true setglobal /k 5 /rsG defineresource pop setglobal \
         /k /rsG undefineresource /k /rsG resourcestatus b pop pop",
        "true",
    ),
    (
        "a global undefineresource removes a local instance",
        "/rsH mkcat /k 5 /rsH defineresource pop \
         true setglobal /k /rsH undefineresource false setglobal /k /rsH resourcestatus b",
        "false",
    ),
    (
        "a global define replaces the local instance of the same key",
        "/k 1 CAT defineresource pop true setglobal /k 2 CAT defineresource pop false setglobal \
         /k CAT findresource b",
        "2",
    ),
    (
        "...and a restore made before it brings the local one back",
        "/k 1 CAT defineresource pop save true setglobal /k 2 CAT defineresource pop \
         false setglobal /k CAT findresource b restore /k CAT findresource b",
        "2 1",
    ),
    (
        "...and a local one defined inside that save is gone with it",
        "save /k 1 CAT defineresource pop true setglobal /k 2 CAT defineresource pop \
         false setglobal restore /k CAT findresource b",
        "2",
    ),
    (
        "a string key is the same key as the name",
        "(s) 1 CAT defineresource pop true setglobal /s 2 CAT defineresource pop false setglobal \
         (s) CAT findresource b",
        "2",
    ),
    (
        "a global define of another key leaves the local instance",
        "/a 1 CAT defineresource pop true setglobal /b 2 CAT defineresource pop false setglobal \
         /a CAT findresource b /b CAT findresource b",
        "1 2",
    ),
    (
        "a local define leaves the global instance, which the local one hides",
        "true setglobal /k 2 CAT defineresource pop false setglobal /k 1 CAT defineresource pop \
         /k CAT findresource b 0 (k) { pop 1 add } 20 string CAT resourceforall b",
        "1 1",
    ),
    (
        "resourceforall in global VM skips local instances",
        "/onlylocal 1 CAT defineresource pop true setglobal \
         0 (onlylocal) { pop 1 add } 20 string CAT resourceforall false setglobal b",
        "0",
    ),
    (
        "findresource in global VM does not see a local instance",
        "/k 1 CAT defineresource pop true setglobal \
         { /k CAT findresource b } stopped { (!) print $error /errorname get b } if \
         false setglobal clear",
        "!undefinedresource",
    ),
    (
        "resourcestatus in global VM is false for a local instance, true in local VM",
        "/k 1 CAT defineresource pop true setglobal /k CAT resourcestatus b \
         false setglobal /k CAT resourcestatus b pop pop",
        "false true",
    ),
    (
        "findencoding in global VM does not see a local Encoding instance",
        "/rsEncL [ 1 2 3 ] /Encoding defineresource pop true setglobal \
         { /rsEncL findencoding b } stopped { (!) print $error /errorname get b } if \
         false setglobal clear /rsEncL findencoding length b",
        "!undefinedresource 3",
    ),
    (
        "global VM still finds a global instance and the built-in layer",
        "true setglobal /k 2 CAT defineresource pop /k CAT findresource b \
         /Generic /Category resourcestatus b pop pop /StandardEncoding findencoding length b \
         false setglobal",
        "2 true 256",
    ),
    (
        "a global instance is not hidden by a local one of the same key in global VM",
        "true setglobal /k 2 CAT defineresource pop false setglobal /k 1 CAT defineresource pop \
         true setglobal /k CAT findresource b false setglobal /k CAT findresource b",
        "2 1",
    ),
    (
        "findcolorrendering in global VM does not see a local CRD",
        "/Local.none.none currentcolorrendering dup length dict copy /ColorRendering defineresource pop \
         /Local findcolorrendering b pop true setglobal /Local findcolorrendering b pop false setglobal",
        "true false",
    ),
    (
        "resourceforall lists local and global instances in local VM, global ones in global VM",
        "/a 1 CAT defineresource pop true setglobal /b 2 CAT defineresource pop \
         0 (*) { pop 1 add } 20 string CAT resourceforall false setglobal b \
         0 (*) { pop 1 add } 20 string CAT resourceforall b",
        "1 2",
    ),
    (
        "a number key defined in both tables is listed once",
        "/rsI mkcat 1 5 /rsI defineresource pop true setglobal 1 5 /rsI defineresource pop \
         false setglobal 0 (*) { pop 1 add } 20 string /rsI resourceforall b",
        "1",
    ),
    (
        "resourceforall on Category lists Generic",
        "0 (Generic) { pop 1 add } 40 string /Category resourceforall b",
        "1",
    ),
    (
        "resourceforall on Category lists what resourcestatus finds",
        "/bad 0 def (*) { cvn /Category resourcestatus { pop pop } { /bad bad 1 add def } ifelse } 40 string /Category resourceforall bad b",
        "0",
    ),
    (
        "the Adobe prolog's three categories",
        "currentglobal true setglobal [/CSA /Gradient /Procedure] \
         { /Generic /Category findresource dup length dict copy /Category defineresource pop } forall \
         setglobal \
         /CSA /Category resourcestatus b pop pop /Gradient /Category resourcestatus b pop pop \
         /Procedure /Category resourcestatus b pop pop \
         /Gradient /Category findresource /Category get b",
        "true true true Gradient",
    ),
    (
        "the Adobe prolog's CIDFont, with an InstanceType put on the copy",
        "currentglobal true setglobal /CIDFont /Category resourcestatus \
         { pop pop } \
         { /Generic /Category findresource dup length dict copy dup /InstanceType /dicttype put \
           /CIDFont exch /Category defineresource pop } ifelse \
         setglobal \
         /CIDFont /Category resourcestatus b pop pop \
         /x 5 /CIDFont defineresource",
        "true !typecheck",
    ),
    (
        "the Adobe prolog's resourceforall probe stops cleanly",
        "countdictstack { (*) { pop stop } 128 string /Category resourceforall } stopped b countdictstack sub b",
        "true 0",
    ),
    // The Level 3 categories of PLRM Table A.2 and the FontSetInit procedure
    // set (#1740). gs's `OutputDevice` lists a device per build and `IdiomSet`
    // two Windows idiom sets; pscat's are empty, so no case counts instances
    // there (the tests after the table do).
    (
        "the Level 3 categories are categories",
        "[/IdiomSet /ControlLanguage /OutputDevice /Localization /PDL /HWOptions /FontSet] \
         { /Category resourcestatus b pop pop } forall",
        "true true true true true true true",
    ),
    (
        "a Level 3 category names itself",
        "[/IdiomSet /ControlLanguage /OutputDevice /Localization /PDL /HWOptions /FontSet] \
         { dup /Category findresource /Category get eq b } forall",
        "true true true true true true true",
    ),
    (
        "the Level 3 categories' InstanceType",
        "[/IdiomSet /ControlLanguage /OutputDevice /Localization /PDL /HWOptions] \
         { /Category findresource /InstanceType get b } forall \
         /FontSet /Category findresource /InstanceType known b",
        "dicttype dicttype dicttype dicttype dicttype dicttype false",
    ),
    (
        "four Level 3 categories have no instances",
        "[/ControlLanguage /Localization /PDL /HWOptions /FontSet] \
         { /lc exch def 0 (*) { pop 1 add } 40 string lc resourceforall b } forall",
        "0 0 0 0 0",
    ),
    (
        "an instance nobody defined is undefinedresource",
        "/x /PDL findresource",
        "!undefinedresource",
    ),
    (
        "FontSet is undefinedresource for a missing instance too",
        "/x /FontSet findresource",
        "!undefinedresource",
    ),
    (
        "a dictionary is a PDL, an integer is not",
        "/k 1 dict /PDL defineresource length b /k 5 /PDL defineresource",
        "0 !typecheck",
    ),
    (
        "a FontSet instance may be anything",
        "/k 5 /FontSet defineresource b /k /FontSet findresource b",
        "5 5",
    ),
    (
        "an IdiomSet is defined and found",
        "/k 1 dict /IdiomSet defineresource length b /k /IdiomSet resourcestatus b b b",
        "0 true -1 0",
    ),
    (
        "FontSetInit is a procedure set",
        "/FontSetInit /ProcSet resourcestatus b b b \
         /FontSetInit /ProcSet findresource dup /StartData known b /ReadData known b",
        "true -1 0 true true",
    ),
    (
        "StartData checks its operands",
        "/FontSetInit /ProcSet findresource begin (X) /a StartData",
        "!typecheck",
    ),
    (
        "StartData needs two operands",
        "/FontSetInit /ProcSet findresource begin 5 StartData",
        "!stackunderflow",
    ),
    (
        "ReadData checks its file operand",
        "/FontSetInit /ProcSet findresource begin (X) 5 false false ReadData",
        "!typecheck",
    ),
    (
        "ReadData needs four operands",
        "/FontSetInit /ProcSet findresource begin (X) false ReadData",
        "!stackunderflow",
    ),
    (
        "ReadData does not read an output file",
        "/FontSetInit /ProcSet findresource begin (X) (%stdout) (w) file false false ReadData",
        "!invalidaccess",
    ),
];

/// Plain PostScript, valid in pscat and in gs.
const PRELUDE: &str = "/b { dup type /booleantype eq { 8 string cvs } if \
dup type /integertype eq { 8 string cvs } if \
dup type /nametype eq { 32 string cvs } if \
dup type /stringtype eq { } if \
dup type /arraytype eq { 40 string cvs } if \
print ( ) print } def \
/mkcat { currentglobal exch true setglobal /Generic /Category findresource dup length dict copy \
/Category defineresource pop setglobal } def\n";

fn program() -> String {
    let mut src = String::from(PRELUDE);
    for (i, (name, body, _)) in CASES.iter().enumerate() {
        let (setup, body) = if body.contains("CAT") {
            (
                format!("/c{i} mkcat "),
                body.replace("CAT", &format!("/c{i}")),
            )
        } else {
            (String::new(), (*body).to_string())
        };
        src.push_str(&format!(
            "({name}: ) print {setup}{{ {body} }} stopped \
             {{ (!) print $error /errorname get b }} if clear \
             {{ countdictstack 3 le {{ exit }} if end }} loop (\\n) print\n"
        ));
    }
    src
}

fn tidy(out: &str) -> Vec<String> {
    out.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

fn want() -> Vec<String> {
    CASES
        .iter()
        .map(|(name, _, out)| format!("{name}: {out}").trim_end().to_string())
        .collect()
}

#[test]
fn pscat_prints_the_lines_gs_printed() {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(&program())
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    let got = tidy(&String::from_utf8_lossy(it.captured_stdout()));
    assert_eq!(got, want());
}

#[test]
fn ghostscript_prints_the_pinned_lines() {
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("resource_categories_gs");
    let ps = dir.join("cases.ps");
    std::fs::write(&ps, program()).expect("write ps");
    let out = Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dNODISPLAY", "-dBATCH"])
        .arg(&ps)
        .output_deadline()
        .expect("run gs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "gs failed: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(tidy(&String::from_utf8_lossy(&out.stdout)), want());
}

/// Run `src` in a fresh interpreter, then return what it printed.
fn printed(src: &str) -> String {
    let mut it = Interp::new();
    it.capture_stdout();
    it.run_str(src)
        .unwrap_or_else(|e| panic!("run failed: {}", it.error_report(&e)));
    String::from_utf8_lossy(it.captured_stdout()).into_owned()
}

/// The categories pscat lists (`BUILTIN_CATEGORIES` in `src/ops/level2.rs`).
const LISTED: [&str; 29] = [
    "CIDFont",
    "CMap",
    "Category",
    "ColorRendering",
    "ColorRenderingType",
    "ColorSpace",
    "ColorSpaceFamily",
    "ControlLanguage",
    "Encoding",
    "Filter",
    "Font",
    "FontSet",
    "FontType",
    "Form",
    "FormType",
    "FunctionType",
    "Generic",
    "HWOptions",
    "Halftone",
    "HalftoneType",
    "IdiomSet",
    "ImageType",
    "Localization",
    "OutputDevice",
    "PDL",
    "Pattern",
    "PatternType",
    "ProcSet",
    "ShadingType",
];

/// Per listed category: its status, the `/Category` it names, and its
/// `/InstanceType` or `none`. Plain PostScript, so gs runs it too.
const LISTED_PROGRAM: &str = "/p { 40 string cvs print ( ) print } def \
    [ /CIDFont /CMap /Category /ColorRendering /ColorRenderingType /ColorSpace /ColorSpaceFamily /Encoding /Filter /Font /FontType /Form /FormType \
      /FunctionType /Generic /Halftone /HalftoneType /ImageType /Pattern /PatternType /ProcSet \
      /ShadingType /IdiomSet /ControlLanguage /OutputDevice /Localization /PDL /HWOptions /FontSet ] { dup p dup /Category resourcestatus { pop pop (listed) } { (missing) } ifelse p \
      /Category findresource dup /Category get p \
      dup /InstanceType known { /InstanceType get } { pop /none } ifelse p () = } forall\n";

#[test]
fn every_listed_category_has_gs_s_instance_type_and_names_itself() {
    let got = printed(LISTED_PROGRAM);
    let want: String = [
        ("CIDFont", "dicttype"),
        ("CMap", "dicttype"),
        ("Category", "dicttype"),
        ("ColorRendering", "dicttype"),
        ("ColorRenderingType", "none"),
        ("ColorSpace", "arraytype"),
        ("ColorSpaceFamily", "none"),
        ("Encoding", "arraytype"),
        ("Filter", "none"),
        ("Font", "dicttype"),
        ("FontType", "none"),
        ("Form", "dicttype"),
        ("FormType", "none"),
        ("FunctionType", "integertype"),
        ("Generic", "none"),
        ("Halftone", "dicttype"),
        ("HalftoneType", "none"),
        ("ImageType", "none"),
        ("Pattern", "dicttype"),
        ("PatternType", "none"),
        ("ProcSet", "dicttype"),
        ("ShadingType", "integertype"),
        ("IdiomSet", "dicttype"),
        ("ControlLanguage", "dicttype"),
        ("OutputDevice", "dicttype"),
        ("Localization", "dicttype"),
        ("PDL", "dicttype"),
        ("HWOptions", "dicttype"),
        ("FontSet", "none"),
    ]
    .iter()
    .map(|(n, t)| format!("{n} listed {n} {t} \n"))
    .collect();
    assert_eq!(got, want);
    if !common::gs_available() {
        return;
    }
    let dir = common::scratch_dir("resource_categories_listed_gs");
    let ps = dir.join("listed.ps");
    std::fs::write(&ps, LISTED_PROGRAM).expect("write ps");
    let out = Command::new("gs")
        .args(["-q", "-dNOSAFER", "-dNODISPLAY", "-dBATCH"])
        .arg(&ps)
        .output_deadline()
        .expect("run gs");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&out.stdout), want, "gs disagrees");
}

/// pscat lists 29 of Ghostscript's 36 categories (the doc of
/// `BUILTIN_CATEGORIES` says why), sorted here because gs's order is a hash
/// order and pscat's is the key order.
#[test]
fn resourceforall_on_category_lists_the_listed_categories() {
    let out = printed("/n 0 def (*) { == /n n 1 add def } 40 string /Category resourceforall n =");
    let mut lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.pop(), Some("29"));
    let names: Vec<String> = lines
        .iter()
        .map(|l| l.trim_matches(['(', ')']).to_string())
        .collect();
    assert_eq!(names, LISTED, "sorted, as pscat lists them");
}

#[test]
fn a_category_nobody_defined_still_takes_instances() {
    // Deviation (#1602): gs says `undefined` for every operator on a category
    // that is not in `Category`. pscat has always taken any category name
    // (`tests/level2.rs` uses `/Cat` and `/MyCategory`), and keeps doing so;
    // the name is not added to `Category`.
    let got = printed(
        "/k 5 /Cat defineresource == /k /Cat findresource == \
         /k /Cat resourcestatus pop pop == /Cat /Category resourcestatus == \
         0 (*) { pop 1 add } 20 string /Cat resourceforall ==",
    );
    assert_eq!(got, "5\n5\n0\nfalse\n1\n");
}

#[test]
fn a_local_category_still_checks_the_type_of_a_global_define() {
    // Deviation (#1636): gs cannot make a category in local VM (`invalidaccess`,
    // since `Category`'s table is global), pscat can. Like any local instance
    // it is hidden from `resourcestatus` and `findresource` in global VM, but
    // `defineresource`'s type check still finds it there, so a global define
    // into it is checked as in local VM.
    let got = printed(
        "/Generic /Category findresource dup length dict copy dup /InstanceType /arraytype put \
         /LocalCat exch /Category defineresource pop \
         true setglobal \
         { /k 1 /LocalCat defineresource pop } stopped { $error /errorname get == } if \
         /LocalCat /Category resourcestatus == \
         /k [ 1 ] /LocalCat defineresource pop false setglobal /k /LocalCat findresource ==",
    );
    assert_eq!(got, "/typecheck\nfalse\n[1]\n");
}

#[test]
fn an_undefined_instance_of_category_is_undefinedresource() {
    // gs 10.07.1 says `undefined` here (its `Category` category's
    // FindResource); the PLRM's error for a missing instance is
    // `undefinedresource`, which every other category gives in both.
    let mut it = Interp::new();
    assert_eq!(
        it.run_str("/NoSuchCategory /Category findresource"),
        Err(pscat::PsError::UndefinedResource)
    );
}

#[test]
fn resourceforall_checks_its_operand_types_before_it_looks() {
    // gs only trips over a non-procedure or non-string scratch when it has a
    // key to hand over (a category with no instances says nothing), so these
    // are pscat's, as `filenameforall`'s are.
    for (src, what) in [
        ("(*) 5 100 string /NoInstances resourceforall", "procedure"),
        ("(*) { pop } 100 /NoInstances resourceforall", "scratch"),
        (
            "/a { pop } 100 string /NoInstances resourceforall",
            "template",
        ),
        (
            "(*) { pop } 100 string (Generic) resourceforall",
            "category",
        ),
    ] {
        let mut it = Interp::new();
        assert_eq!(
            it.run_str(src),
            Err(pscat::PsError::Typecheck),
            "a {what} that is the wrong type"
        );
    }
}

#[test]
fn a_refused_resourceforall_leaves_its_operands() {
    let mut it = Interp::new();
    assert_eq!(
        it.run_str("(*) 5 100 string /Category resourceforall"),
        Err(pscat::PsError::Typecheck)
    );
    it.capture_stdout();
    it.run_str("count =").expect("count");
    assert_eq!(String::from_utf8_lossy(it.captured_stdout()).trim(), "4");
}

#[test]
fn an_overridden_procedure_in_a_copy_is_not_called_by_findresource() {
    // Deviation (#1602): the PLRM has `findresource` call the category's
    // `FindResource`; pscat's operators do not, so a category defined from a
    // copy of `Generic` with its own `FindResource` is found the usual way.
    let got = printed(
        "currentglobal true setglobal \
         /Mine /Generic /Category findresource dup length dict copy \
           dup /FindResource { pop (mine) } put /Category defineresource pop setglobal \
         /k 5 /Mine defineresource pop /k /Mine findresource ==",
    );
    assert_eq!(got.trim(), "5");
}

#[test]
fn removing_a_category_leaves_its_instances_for_a_redefinition() {
    // Deviation (#1602): the category is gone (`resourcestatus` false), its
    // instances stay stored, unreachable by name until it is defined again.
    let got = printed(
        "/mk { currentglobal exch true setglobal /Generic /Category findresource dup length dict copy \
         /Category defineresource pop setglobal } def \
         /Mine mk /k 5 /Mine defineresource pop \
         true setglobal /Mine /Category undefineresource false setglobal \
         /Mine /Category resourcestatus == \
         /Mine mk /Mine /Category resourcestatus pop pop == /k /Mine resourcestatus pop pop ==",
    );
    assert_eq!(got, "false\n0\n0\n");
}

#[test]
fn defining_a_category_stamps_the_dictionary_with_its_name() {
    let got = printed(
        "/d << /Category /Generic >> def \
         /Named d /Category defineresource pop d /Category get ==",
    );
    assert_eq!(got.trim(), "/Named");
}

#[test]
fn a_category_key_must_be_a_name_or_a_string() {
    let mut it = Interp::new();
    assert_eq!(
        it.run_str("5 << >> /Category defineresource"),
        Err(pscat::PsError::Typecheck)
    );
}

#[test]
fn a_non_utf8_string_key_is_listed_by_its_text() {
    // Deviation (#1602, all dictionaries): gs keeps a string key's bytes
    // (`<e9>` lists as one byte, and `<e9>*` matches it). pscat's dictionaries
    // key a string by its text, lossy above 127, so it lists as U+FFFD (three
    // bytes) and two such keys are one key.
    let got = printed(
        "<e9> 1 /Generic defineresource pop <e8> 2 /Generic defineresource pop \
         (*) { length == } 100 string /Generic resourceforall",
    );
    assert_eq!(got, "3\n");
}

#[test]
fn a_failing_procedure_in_the_dictionary_leaves_the_callers_operands() {
    // The procedures push the dictionary's own category before they hand over
    // to the operator; a refusal must not leave it behind. The count is what
    // the caller had plus the `true` of `stopped`.
    for (category, call, count) in [
        ("Generic", "/Nope FindResource", "2"),
        ("Generic", "(*) 5 100 string ResourceForAll", "4"),
        ("ProcSet", "/k 5 DefineResource", "3"),
    ] {
        let got = printed(&format!(
            "clear /{category} /Category findresource begin {{ {call} }} stopped end count =",
        ));
        assert_eq!(got.trim(), count, "{call}");
    }
}

#[test]
fn a_built_in_implementation_dictionary_cannot_be_redefined_as_another_category() {
    // gs: `invalidaccess` (its dictionaries are read-only). pscat models no
    // dictionary access, so it refuses the one thing that would rename a
    // category's own dictionary; a copy is the way, as the Adobe prologs do.
    let mut it = Interp::new();
    assert_eq!(
        it.run_str("/Foo /Generic /Category findresource /Category defineresource"),
        Err(pscat::PsError::InvalidAccess)
    );
    it.capture_stdout();
    it.run_str("clear /Generic /Category findresource /Category get ==")
        .expect("the dictionary is as it was");
    assert_eq!(
        String::from_utf8_lossy(it.captured_stdout()).trim(),
        "/Generic"
    );
}

#[test]
fn a_global_category_made_under_a_save_is_listed_after_restore_with_an_empty_dictionary() {
    // The documented one-VM limitation (notes/1602, "a dictionary made and
    // filled under a `save` in global VM"): gs keeps the dictionary whole.
    // This pins pscat's behaviour so a VM-model fix shows up as a deliberate
    // change here.
    let got = printed(
        "save currentglobal true setglobal \
         /CSA /Generic /Category findresource dup length dict copy /Category defineresource pop \
         setglobal restore \
         /CSA /Category resourcestatus { pop pop (listed) = } if \
         /CSA /Category findresource length =",
    );
    assert_eq!(got, "listed\n0\n");
}
