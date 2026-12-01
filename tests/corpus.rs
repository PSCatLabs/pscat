//! Found-file corpus, round 2 (Stage 8): classic PostScript art from
//! the Ghostscript examples collection, rendered by pscat and by gs
//! and block-compared like tests/golden.rs.
//!
//! The files are **downloaded on first run** into tests/corpus/
//! (gitignored — they're AGPL-distributed, so we fetch rather than
//! vendor) and cached; without network and without a cached copy the
//! affected file is skipped with a note, same philosophy as skipping
//! golden when gs is absent.
//!
//! Per-file status lives in the EXPECT table — flip an entry to Pass
//! when a gap closes. Files marked Pass are hard assertions; Known
//! failures print their current error so drift is visible.
//!
//! **The sweep (#1280).** `corpus_sweep_matches_ghostscript` runs the
//! manifest `tests/data/corpus_sweep.tsv`: real-world EPS and PS files from
//! other projects, each pinned by sha256 and tagged with its licence. A file
//! whose licence lets us check it in lives in `tests/corpus_sweep/`; the rest
//! (AGPL, or unclear) are fetched from a pinned commit into `tests/corpus/sweep/`
//! and are never committed. The manifest holds each file's expected class
//! (see [`Class`]); `PSCAT_CORPUS_REPORT=<file>` writes what each file did
//! instead of asserting, and `scripts/corpus_sweep.sh` turns that into the
//! pass rate recorded in `notes/1280-corpus-sweep.md`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use pscat::Interp;
use sha2::{Digest, Sha256};
use tiny_skia::Pixmap;

mod common;

const SIZE: u32 = 500;
const BLOCK: u32 = 10;
/// A sweep file whose mean block difference is under this, with no stray ink,
/// counts as a pass for the manifest's purposes even when it lands just over
/// the pass line (a different gs antialiases text a little differently).
const NEAR_MEAN: f64 = 10.0;
/// The sweep tries every alignment of the two pages within this many pixels.
const SHIFT: u32 = 3;
const BASE: &str = "https://raw.githubusercontent.com/ArtifexSoftware/ghostpdl/master/examples";

#[derive(PartialEq)]
enum Expect {
    /// Renders and matches gs within the golden tolerances.
    Pass,
    /// Runs to completion but rendering differs from gs (reason).
    RunsDiffers(&'static str),
}

// waterfal.ps is deliberately absent: it reads gs's QUIET
// command-line define, a gs-environment dependency, not a language
// gap. Everything below is plain PostScript.
const EXPECT: &[(&str, Expect)] = &[
    ("tiger.eps", Expect::Pass),
    ("golfer.eps", Expect::Pass),
    ("escher.ps", Expect::Pass),
    ("colorcir.ps", Expect::Pass),
    ("doretree.ps", Expect::Pass),
    // Both run to completion and render structurally right, but their
    // art is rand-driven and rand sequences are implementation-
    // specific (same reason type3_ransom sits outside the golden
    // suite) — pixel comparison with gs is meaningless.
    ("snowflak.ps", Expect::RunsDiffers("rand-driven art")),
    ("vasarely.ps", Expect::RunsDiffers("rand-driven art")),
];

fn fetch(name: &str) -> Option<Vec<u8>> {
    let dir = std::path::Path::new("tests/corpus");
    let path = dir.join(name);
    if let Ok(data) = std::fs::read(&path) {
        return Some(data);
    }
    let _ = std::fs::create_dir_all(dir);
    let ok = Command::new("curl")
        .args(["-sf", "-m", "20", "-o"])
        .arg(&path)
        .arg(format!("{BASE}/{name}"))
        .status()
        .is_ok_and(|s| s.success());
    if ok { std::fs::read(&path).ok() } else { None }
}

fn render_pscat(src: &[u8]) -> Result<Pixmap, String> {
    let mut it = Interp::with_page(SIZE, SIZE).expect("page");
    it.run_source(src).map_err(|e| it.error_report(&e))?;
    Ok(it.gfx().pixmap.clone())
}

fn render_gs(name: &str) -> Pixmap {
    let out = common::scratch_dir("pscat_corpus").join(format!("{}.png", name.replace('.', "_")));
    let status = Command::new("gs")
        .args([
            "-q",
            "-dNOPAUSE",
            "-dBATCH",
            "-sDEVICE=png16m",
            // We antialias; gs's png16m doesn't by default. These files
            // are edge-dense enough that AA policy would swamp the
            // geometry/color signal the comparison is after.
            "-dGraphicsAlphaBits=4",
            "-dTextAlphaBits=4",
            &format!("-g{SIZE}x{SIZE}"),
            "-r72",
            &format!("-o{}", out.display()),
            &format!("tests/corpus/{name}"),
        ])
        .status()
        .expect("run gs");
    assert!(status.success(), "gs failed on {name}");
    let data = std::fs::read(&out).expect("read gs output");
    let _ = std::fs::remove_file(&out);
    Pixmap::decode_png(&data).expect("decode gs png")
}

/// Average colour of each `BLOCK` x `BLOCK` cell of the `w` x `h` pixels
/// (both multiples of `BLOCK`) whose top-left corner is `(x0, y0)`.
fn downsample(pm: &Pixmap, (x0, y0): (u32, u32), w: u32, h: u32) -> Vec<[f64; 3]> {
    let stride = pm.width();
    let (bw, bh) = (w / BLOCK, h / BLOCK);
    let mut cells = vec![[0f64; 3]; (bw * bh) as usize];
    let data = pm.data();
    for y in 0..h {
        for x in 0..w {
            let i = (((y0 + y) * stride + x0 + x) * 4) as usize;
            let cell = &mut cells[((y / BLOCK) * bw + x / BLOCK) as usize];
            cell[0] += f64::from(data[i]);
            cell[1] += f64::from(data[i + 1]);
            cell[2] += f64::from(data[i + 2]);
        }
    }
    let n = f64::from(BLOCK * BLOCK);
    for c in &mut cells {
        c[0] /= n;
        c[1] /= n;
        c[2] /= n;
    }
    cells
}

/// Block-wise difference of two `w` x `h` windows, one into each render: the
/// number of cells inked in one render only, and the mean absolute colour
/// difference per channel.
fn block_diff(
    ours: (&Pixmap, (u32, u32)),
    theirs: (&Pixmap, (u32, u32)),
    w: u32,
    h: u32,
) -> (usize, f64) {
    let (a, b) = (
        downsample(ours.0, ours.1, w, h),
        downsample(theirs.0, theirs.1, w, h),
    );
    let mut total = 0f64;
    let mut flipped = 0;
    for (ca, cb) in a.iter().zip(&b) {
        let (la, lb) = ((ca[0] + ca[1] + ca[2]) / 3.0, (cb[0] + cb[1] + cb[2]) / 3.0);
        // Found art is denser than our hand-made examples; use the
        // text-width ink bands from golden.rs.
        if (la < 200.0 && lb > 253.0) || (lb < 200.0 && la > 253.0) {
            flipped += 1;
        }
        for ch in 0..3 {
            total += (ca[ch] - cb[ch]).abs();
        }
    }
    (flipped, total / (a.len() * 3) as f64)
}

fn compare(name: &str, ours: &Pixmap, theirs: &Pixmap) -> Result<(), String> {
    let (flipped, mean) = block_diff(
        (ours, (0, 0)),
        (theirs, (0, 0)),
        ours.width(),
        ours.height(),
    );
    if flipped > 0 {
        return Err(format!(
            "{name}: {flipped} block(s) inked in one render only"
        ));
    }
    if mean >= 8.0 {
        return Err(format!("{name}: mean block diff {mean:.2}"));
    }
    Ok(())
}

#[test]
fn corpus_round2_matches_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let mut failures = Vec::new();
    for (name, expect) in EXPECT {
        let Some(src) = fetch(name) else {
            eprintln!("corpus: {name} unavailable (offline?) — skipped");
            continue;
        };
        // Every listed file must at least run — RunsDiffers only
        // waives the pixel comparison, never an interpreter error.
        let ours = match render_pscat(&src) {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        let result = compare(name, &ours, &render_gs(name));
        match (expect, result) {
            (Expect::Pass, Ok(())) => eprintln!("corpus: {name} PASS"),
            (Expect::Pass, Err(e)) => failures.push(e),
            (Expect::RunsDiffers(why), Err(e)) => {
                eprintln!("corpus: {name} known-differs ({why}): {e}");
            }
            (Expect::RunsDiffers(why), Ok(())) => {
                failures.push(format!(
                    "{name}: marked RunsDiffers({why}) but now matches — promote to Pass"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ---------------------------------------------------------------------
// The sweep (#1280)
// ---------------------------------------------------------------------

const MANIFEST: &str = "tests/data/corpus_sweep.tsv";
const VENDORED_DIR: &str = "tests/corpus_sweep";
const FETCHED_DIR: &str = "tests/corpus/sweep";

/// Licences whose terms let a file be checked in here. Anything else (AGPL,
/// the ImageMagick licence, a licence nobody wrote down) is fetch-only.
const CHECKIN_LICENCES: &[&str] = &["Apache-2.0", "LicenseRef-Matplotlib", "MIT-CMU", "TCL"];
/// The other licences the manifest may name; a new one is a decision to review.
const FETCH_ONLY_LICENCES: &[&str] = &["AGPL-3.0", "ImageMagick"];

/// What one file did, in the order the pass rate counts them.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Class {
    /// pscat and gs both render it and the block comparison agrees.
    Pass,
    /// Both render it and the comparison does not agree (or the page sizes do not).
    Differs,
    /// pscat stopped with a PostScript error (or panicked: that is a bug).
    Error,
    /// pscat hit the time limit.
    Timeout,
    /// gs could not render it (or drew a blank page), so there is no reference.
    /// Not counted in the pass rate.
    NoRef,
}

impl Class {
    fn parse(s: &str) -> Option<Class> {
        Some(match s {
            "pass" => Class::Pass,
            "differs" => Class::Differs,
            "error" => Class::Error,
            "timeout" => Class::Timeout,
            "noref" => Class::NoRef,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Class::Pass => "pass",
            Class::Differs => "differs",
            Class::Error => "error",
            Class::Timeout => "timeout",
            Class::NoRef => "noref",
        }
    }
}

struct Entry {
    name: String,
    vendored: bool,
    expect: Class,
    licence: String,
    sha256: String,
    source: String,
    /// Why a file is not `pass`: the gap issue, or the reason it differs.
    note: String,
}

impl Entry {
    fn path(&self) -> PathBuf {
        let dir = if self.vendored {
            VENDORED_DIR
        } else {
            FETCHED_DIR
        };
        Path::new(dir).join(&self.name)
    }
}

/// `name  where  expect  licence  sha256  source  note`, tab-separated; blank
/// lines and `#` lines are comments.
fn manifest() -> Vec<Entry> {
    let text = std::fs::read_to_string(MANIFEST).expect("read the sweep manifest");
    let mut entries = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(
            f.len(),
            7,
            "{MANIFEST}:{}: want 7 tab-separated fields",
            n + 1
        );
        entries.push(Entry {
            name: f[0].to_string(),
            vendored: match f[1] {
                "vendored" => true,
                "fetch" => false,
                other => panic!("{MANIFEST}:{}: `{other}` is not vendored or fetch", n + 1),
            },
            expect: Class::parse(f[2])
                .unwrap_or_else(|| panic!("{MANIFEST}:{}: unknown class `{}`", n + 1, f[2])),
            licence: f[3].to_string(),
            sha256: f[4].to_string(),
            source: f[5].to_string(),
            note: f[6].to_string(),
        });
    }
    entries
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The `licenses/assets.json` entries as path -> licence.
fn recorded_licences() -> BTreeMap<String, String> {
    let json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string("licenses/assets.json").expect("read assets.json"),
    )
    .expect("parse assets.json");
    let mut map = BTreeMap::new();
    for e in json["entries"].as_array().expect("entries") {
        for p in e["paths"].as_array().expect("paths") {
            map.insert(
                p.as_str().expect("path").to_string(),
                e["license"].as_str().expect("license").to_string(),
            );
        }
    }
    map
}

/// No gs needed: the manifest is well formed, every vendored file is the one
/// it names and has a recorded permissive licence, and nothing unlisted sits in
/// the vendored directory.
#[test]
fn corpus_manifest_is_consistent() {
    let entries = manifest();
    assert!(!entries.is_empty(), "the sweep manifest is empty");
    let recorded = recorded_licences();
    let mut seen = std::collections::BTreeSet::new();
    let mut problems = Vec::new();
    for e in &entries {
        let ctx = &e.name;
        if !seen.insert(e.name.clone()) {
            problems.push(format!("{ctx}: listed twice"));
        }
        if e.name.is_empty()
            || !e
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            problems.push(format!("{ctx}: a name is letters, digits and `._-` only"));
        }
        if e.sha256.len() != 64 || !e.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            problems.push(format!("{ctx}: sha256 is not 64 hex digits"));
        }
        // A pinned commit (40 hex digits), never a branch name: a branch moves.
        let pinned = e
            .source
            .strip_prefix("https://raw.githubusercontent.com/")
            .and_then(|rest| rest.split('/').nth(2))
            .is_some_and(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        if !pinned {
            problems.push(format!(
                "{ctx}: source must be a raw.githubusercontent.com URL at a 40-hex commit"
            ));
        }
        let checkin = CHECKIN_LICENCES.contains(&e.licence.as_str());
        if !checkin && !FETCH_ONLY_LICENCES.contains(&e.licence.as_str()) {
            problems.push(format!(
                "{ctx}: unknown licence `{}`; decide check-in or fetch-only and list it",
                e.licence
            ));
        }
        if e.vendored && !checkin {
            problems.push(format!(
                "{ctx}: licence {} does not allow checking the file in",
                e.licence
            ));
        }
        if e.expect != Class::Pass && e.note.trim().is_empty() {
            problems.push(format!(
                "{ctx}: a `{}` file needs a note (gap issue or reason)",
                e.expect.name()
            ));
        }
        if e.vendored {
            let path = e.path();
            match std::fs::read(&path) {
                Ok(bytes) if sha256_hex(&bytes) == e.sha256 => {}
                Ok(_) => problems.push(format!(
                    "{ctx}: {} does not match its sha256",
                    path.display()
                )),
                Err(err) => problems.push(format!("{ctx}: cannot read {}: {err}", path.display())),
            }
            match recorded.get(&path.to_string_lossy().replace('\\', "/")) {
                Some(l) if *l == e.licence => {}
                Some(l) => problems.push(format!(
                    "{ctx}: assets.json says {l}, the manifest {}",
                    e.licence
                )),
                None => problems.push(format!(
                    "{ctx}: no entry in licenses/assets.json lists {}",
                    path.display()
                )),
            }
        }
    }
    if let Ok(dir) = std::fs::read_dir(VENDORED_DIR) {
        for f in dir.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if f.path().is_file() && !seen.contains(&name) {
                problems.push(format!("{VENDORED_DIR}/{name}: not in the manifest"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The file's bytes, from the vendored directory or the fetch cache, fetching
/// a missing one from its pinned URL. `None`: not available (offline). A file
/// that is there but is not the pinned one is an error.
fn sweep_file(e: &Entry) -> Result<Option<Vec<u8>>, String> {
    let path = e.path();
    if !path.exists() && !e.vendored {
        // One failed fetch means no network (or a dead URL): do not pay a
        // timeout for each of the other files.
        static GAVE_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if GAVE_UP.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(None);
        }
        let _ = std::fs::create_dir_all(FETCHED_DIR);
        let status = Command::new("curl")
            .args(["-sfL", "--connect-timeout", "10", "-m", "60", "-o"])
            .arg(&path)
            .arg(&e.source)
            .status();
        let ok = status.as_ref().is_ok_and(|s| s.success());
        // curl exit 22 is an HTTP error (a dead pinned URL): that is the
        // manifest's fault and fails. Anything else is taken as no network.
        if status.as_ref().is_ok_and(|s| s.code() == Some(22)) {
            let _ = std::fs::remove_file(&path);
            return Err(format!(
                "{}: the pinned URL answered an HTTP error: {}",
                e.name, e.source
            ));
        }
        if !ok {
            eprintln!(
                "corpus sweep: cannot fetch {}; skipping the files not cached",
                e.source
            );
            GAVE_UP.store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = std::fs::remove_file(&path);
            return Ok(None);
        }
    }
    let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    if sha256_hex(&bytes) != e.sha256 {
        return Err(format!(
            "{}: sha256 {} is not the pinned {} (delete the file to fetch it again)",
            e.name,
            sha256_hex(&bytes),
            e.sha256
        ));
    }
    Ok(Some(bytes))
}

/// `%%BoundingBox:` width and height in points, when the file has numbers there.
/// Of the PostScript section of a DOS EPS file, past its binary header.
fn bounding_box(src: &[u8]) -> Option<(f64, f64)> {
    let src = pscat::dos_eps::postscript_or_all(src);
    let text = String::from_utf8_lossy(&src[..src.len().min(1 << 20)]);
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("%%BoundingBox:"))?;
    let n: Vec<f64> = line
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    (n.len() == 4).then(|| (n[2] - n[0], n[3] - n[1]))
}

/// Does the header say EPSF? A DOS EPS file has a 30-byte binary header and a
/// preview first, so its PostScript section is the one read (#1267: its four
/// Photoshop files were compared against gs without `-dEPSCrop`, a page of
/// 612x792 against pscat's bounding box).
fn is_epsf(src: &[u8]) -> bool {
    let src = pscat::dos_eps::postscript_or_all(src);
    let head = String::from_utf8_lossy(&src[..src.len().min(4096)]);
    head.lines()
        .any(|l| l.contains("%!PS-Adobe") && l.contains("EPSF"))
}

/// The page-1 PNG a renderer wrote for `stem` (`x.png`, or `x-001.png` of several).
fn first_page(stem: &Path) -> Option<PathBuf> {
    let one = stem.to_path_buf();
    if one.exists() {
        return Some(one);
    }
    let mut name = stem.file_stem()?.to_os_string();
    name.push("-001.png");
    let many = stem.with_file_name(name);
    many.exists().then_some(many)
}

fn is_blank(pm: &Pixmap) -> bool {
    pm.data()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[0] > 250 && p[1] > 250 && p[2] > 250)
}

fn load_png(path: Option<PathBuf>) -> Option<Pixmap> {
    Pixmap::decode_png(&std::fs::read(path?).ok()?).ok()
}

/// What the file did in pscat and gs, a detail line for the report, and the
/// mean block difference when both rendered.
fn run_one(name: &str, src: &[u8], path: &Path) -> (Class, String, Option<f64>) {
    use common::CommandDeadline as _;
    let work = common::scratch_dir("pscat_corpus_sweep");
    let epsf = is_epsf(src);
    // A whole number of device pixels per point, so pscat's page is the box
    // exactly and gs's (which rounds the hi-res box) is within a pixel or two.
    let scale = match bounding_box(src) {
        Some((w, h)) if epsf && w.max(h) >= 1.0 => {
            (500.0 / w.max(h)).round().clamp(1.0, 8.0) as u32
        }
        _ => 1,
    };
    let dpi = 72 * scale;
    let stem = name.replace('.', "_");

    let ours_png = work.join(format!("{stem}-pscat.png"));
    let run = Command::new(env!("CARGO_BIN_EXE_pscat"))
        .arg("--max-time")
        .arg(
            common::scale_budget(Duration::from_secs(30))
                .as_secs()
                .to_string(),
        )
        .args(["--dpi", &dpi.to_string(), "--png"])
        .arg(&ours_png)
        .arg(path)
        .output_within(common::scale_budget(Duration::from_secs(300)))
        .expect("run pscat");
    let log = String::from_utf8_lossy(&run.stderr).into_owned();
    // (what, is a time-limit stop)
    let pscat_error = if log.contains("panicked") {
        Some(("PANIC".to_string(), false))
    } else {
        log.lines().find_map(|l| {
            let rest = l.trim().strip_prefix("%%[ Error: ")?;
            let (err, tail) = rest.split_once("; OffendingCommand: ")?;
            let op = tail.split(';').next().unwrap_or("").trim();
            // A binary header run as code names garbage: keep the report text.
            let op: String = op
                .chars()
                .map(|c| if c.is_ascii_graphic() { c } else { '?' })
                .collect();
            Some((format!("{err} {op}"), err.starts_with("limitexceeded")))
        })
    };

    let gs_stem = work.join(format!("{stem}-gs.png"));
    let mut gs = Command::new("gs");
    gs.args([
        "-q",
        "-dNOPAUSE",
        "-dBATCH",
        "-sDEVICE=png16m",
        "-dGraphicsAlphaBits=4",
        "-dTextAlphaBits=4",
        // gs's default paper is A4 on some builds (the Linux CI one), letter
        // on others; pscat's is letter.
        "-sPAPERSIZE=letter",
    ]);
    if epsf {
        gs.arg("-dEPSCrop");
    }
    // `%03d` so a multi-page file writes page 1 beside the others.
    gs.arg(format!("-r{dpi}"))
        .arg(format!(
            "-sOutputFile={}-%03d.png",
            gs_stem.with_extension("").display()
        ))
        .arg(path);
    let gs_run = gs
        .output_within(common::scale_budget(Duration::from_secs(300)))
        .expect("run gs");
    let theirs = load_png(first_page(&gs_stem));

    if let Some((what, timed_out)) = &pscat_error {
        // The gap is pscat's only if gs renders the file.
        return match theirs {
            Some(t) if !is_blank(&t) => (
                if *timed_out {
                    Class::Timeout
                } else {
                    Class::Error
                },
                what.clone(),
                None,
            ),
            _ => (
                Class::NoRef,
                format!("gs has no page ({what} in pscat)"),
                None,
            ),
        };
    }
    if !run.status.success() {
        // No PostScript error line: pscat refused the input outright (a DOS EPS
        // header that lies, #1572). As above, the gap is pscat's only if gs
        // renders the file.
        let detail = format!("pscat exit {:?}", run.status.code());
        return match theirs {
            Some(t) if !is_blank(&t) => (Class::Error, detail, None),
            _ => (Class::NoRef, format!("gs has no page ({detail})"), None),
        };
    }
    let Some(theirs) = theirs else {
        let why = String::from_utf8_lossy(&gs_run.stderr);
        let why = why.lines().next().unwrap_or("no page");
        return (Class::NoRef, format!("gs: {why}"), None);
    };
    if is_blank(&theirs) {
        return (Class::NoRef, "gs drew a blank page".to_string(), None);
    }
    let ours = load_png(first_page(&ours_png)).expect("pscat wrote no page");
    let (dw, dh) = (
        ours.width().abs_diff(theirs.width()),
        ours.height().abs_diff(theirs.height()),
    );
    let _ = std::fs::remove_dir_all(&work);
    if dw > SHIFT || dh > SHIFT {
        return (
            Class::Differs,
            format!(
                "page {}x{} vs gs {}x{}",
                ours.width(),
                ours.height(),
                theirs.width(),
                theirs.height()
            ),
            None,
        );
    }
    // gs rounds the hi-res box and pscat the integer one, so the two pages can
    // sit a pixel or two apart; compare at the best of the nearby alignments.
    let w = ours.width().min(theirs.width()).saturating_sub(2 * SHIFT) / BLOCK * BLOCK;
    let h = ours.height().min(theirs.height()).saturating_sub(2 * SHIFT) / BLOCK * BLOCK;
    if w == 0 || h == 0 {
        return (
            Class::Differs,
            "page smaller than one block".to_string(),
            None,
        );
    }
    let mut best: Option<(usize, f64)> = None;
    for dy in 0..=2 * SHIFT {
        for dx in 0..=2 * SHIFT {
            let d = block_diff((&ours, (dx, dy)), (&theirs, (SHIFT, SHIFT)), w, h);
            if best.is_none_or(|b| d.1 < b.1) {
                best = Some(d);
            }
        }
    }
    let (flipped, mean) = best.expect("at least one alignment");
    let cells = ((w / BLOCK) * (h / BLOCK)) as usize;
    // A block or two can still flip along an edge (antialiasing); more than
    // that is a missing or extra mark.
    let flip_limit = 2.max(cells / 200);
    if flipped > flip_limit || mean >= 8.0 {
        // Only a mean a little over the line (no extra or missing marks) is
        // "near": its class can flip with the gs version, so the manifest's
        // `pass` still holds for it.
        let near = flipped <= flip_limit && mean < NEAR_MEAN;
        return (
            Class::Differs,
            format!("{flipped} blocks inked in one render only, mean {mean:.2}"),
            near.then_some(mean),
        );
    }
    (Class::Pass, format!("mean {mean:.2}"), Some(mean))
}

/// Run every file in the manifest against gs. The manifest's class for each is
/// asserted, except under `PSCAT_CORPUS_REPORT=<file>`, which writes
/// `name  class  expected  detail` lines and asserts nothing, so a sweep over a
/// changed interpreter (or a new gs) shows what moved.
#[test]
fn corpus_sweep_matches_ghostscript() {
    if !common::gs_available() {
        return;
    }
    let report_path = std::env::var_os("PSCAT_CORPUS_REPORT").filter(|v| !v.is_empty());
    let mut failures = Vec::new();
    let mut report = String::new();
    let (mut counted, mut passed, mut unavailable) = (0usize, 0usize, 0usize);
    for e in manifest() {
        let src = match sweep_file(&e) {
            Ok(Some(b)) => b,
            Ok(None) => {
                eprintln!("corpus sweep: {} unavailable (offline?) -- skipped", e.name);
                unavailable += 1;
                continue;
            }
            Err(msg) => {
                failures.push(msg);
                continue;
            }
        };
        let (class, detail, mean) = run_one(&e.name, &src, &e.path());
        report.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            e.name,
            class.name(),
            e.expect.name(),
            detail
        ));
        eprintln!(
            "corpus sweep: {} {} (expected {}): {}",
            e.name,
            class.name(),
            e.expect.name(),
            detail
        );
        if class != Class::NoRef {
            counted += 1;
            passed += usize::from(class == Class::Pass);
        }
        if report_path.is_some() {
            continue;
        }
        match (e.expect, class) {
            (want, got) if want == got => {
                // An error stays the error the note names (a changed error is a changed gap).
                if got == Class::Error {
                    let mut words = detail.split_whitespace();
                    let err = words.next().unwrap_or("");
                    // The offending operator too when it is a plain name (not a
                    // binary header or data run as code), so a different gap
                    // that raises the same error is noticed.
                    let op = words
                        .last()
                        .filter(|w| w.bytes().all(|b| b.is_ascii_alphanumeric()));
                    if !e.note.contains(err) || op.is_some_and(|op| !e.note.contains(op)) {
                        failures.push(format!(
                            "{}: pscat now fails with `{detail}`, the note says `{}`",
                            e.name, e.note
                        ));
                    }
                }
            }
            // gs differs between machines; a file with no reference is not asserted.
            (Class::NoRef, _) | (_, Class::NoRef) => {}
            // Near the line either answer is acceptable; only a clear pass of a
            // `differs` file is a promotion to record.
            (Class::Differs, Class::Pass) if mean.is_some_and(|m| m >= 4.0) => {}
            (Class::Pass, Class::Differs) if mean.is_some() => {}
            (want, got) => failures.push(format!(
                "{}: expected {}, got {} ({detail}); update {MANIFEST} (and the note)",
                e.name,
                want.name(),
                got.name()
            )),
        }
    }
    eprintln!(
        "corpus sweep: {passed}/{counted} pass ({:.0}%), {unavailable} unavailable",
        if counted == 0 {
            0.0
        } else {
            100.0 * passed as f64 / counted as f64
        }
    );
    if let Some(path) = report_path {
        std::fs::write(path, report).expect("write the report");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
