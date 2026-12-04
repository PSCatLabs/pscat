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

/// A cell with at least this much ink (mean of `255 - luminance` over its pixels;
/// a one-pixel line across a cell is 25, a letter's cell 40 to 80) holds a mark.
const MARK_INK: f64 = 12.0;
/// Two renders' cells whose ink differs by more than this (about a fifth of the
/// cell covered in one and not in the other) disagree about a mark.
const OFF_INK: f64 = 45.0;
/// A pixel with at least this much ink (`255 - luminance`; a quarter covered, so
/// the core of a stroke and not its antialiased fringe) is part of a mark.
const CORE_INK: u8 = 64;
/// A pixel with less ink than this is blank.
const BLANK_INK: u8 = 16;

/// One render with the maps the sparse check reads: the ink at every pixel
/// (`255 - luminance`) and the most ink within `SHIFT` pixels of it.
struct Render<'a> {
    pm: &'a Pixmap,
    ink: Vec<u8>,
    near: Vec<u8>,
}

impl<'a> Render<'a> {
    fn new(pm: &'a Pixmap) -> Self {
        let (w, h) = (pm.width() as usize, pm.height() as usize);
        let ink: Vec<u8> = pm
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 255 - ((u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3) as u8)
            .collect();
        // A maximum filter over a square, as a row pass and a column pass.
        let r = SHIFT as usize;
        let mut rows = vec![0u8; ink.len()];
        for y in 0..h {
            for x in 0..w {
                rows[y * w + x] = ink[y * w + x.saturating_sub(r)..y * w + (x + r + 1).min(w)]
                    .iter()
                    .copied()
                    .max()
                    .unwrap_or(0);
            }
        }
        let mut near = vec![0u8; ink.len()];
        for y in 0..h {
            for x in 0..w {
                near[y * w + x] = (y.saturating_sub(r)..(y + r + 1).min(h))
                    .map(|yy| rows[yy * w + x])
                    .max()
                    .unwrap_or(0);
            }
        }
        Render { pm, ink, near }
    }
}

/// What `block_diff` found.
#[derive(Clone, Copy, Debug)]
struct Diff {
    /// Cells inked in one render only (dark in one, white in the other).
    flipped: usize,
    /// Mean absolute colour difference per channel.
    mean: f64,
    /// Marks one render has and the other has nothing near: pixels with core ink
    /// (`CORE_INK`) in one render and blank (`BLANK_INK`) everywhere within `SHIFT`
    /// pixels of them in the other. A glyph a little off (another font, another
    /// antialiasing) stays inside that distance, so these are missing or extra
    /// marks and not drift. Needs no cell to be dark, so it sees a few letters.
    isolated: usize,
    /// Pixels with core ink in `theirs`, which `isolated` is a fraction of.
    core: usize,
    /// Cells whose ink the two renders disagree on by more than `OFF_INK`: a
    /// missing or extra mark touching other ink, which `isolated` cannot see.
    off: usize,
    /// Cells with a mark in either render.
    marked: usize,
}

impl Diff {
    /// The most `isolated` pixels, and then the most `off` cells, that are
    /// antialiasing and not content. Over the sweep's `pass` files `isolated` is at
    /// most 0 and `off` at most 6 (a hatch pattern, of 534 marked cells); with all
    /// glyphs removed from the renders the two-letter label of `matplotlib_useafm`
    /// alone gives 5 and the rest of the text rows far more (`notes/1615-*`).
    fn sparse_limits(&self) -> (usize, usize) {
        (2 + self.core / 50_000, 3 + self.marked / 25)
    }
    /// Does one render have content the other lacks (`isolated`), or disagree on
    /// more ink than antialiasing explains (`off`)?
    fn sparse_differs(&self) -> bool {
        let (isolated, off) = self.sparse_limits();
        self.isolated > isolated || self.off > off
    }
    fn sparse_detail(&self) -> String {
        let (isolated, off) = self.sparse_limits();
        format!(
            "{} isolated mark pixels (limit {isolated}), {} cells off by more than {OFF_INK} ink (limit {off}), of {} marked cells",
            self.isolated, self.off, self.marked
        )
    }
}

/// Comparison of two `w` x `h` windows, one into each render. The mean block
/// difference catches colour and shape; `isolated` and `off` catch the sparse
/// marks (text, hairlines) that a mean over mostly white cells cannot (#1615).
fn block_diff(ours: (&Render, (u32, u32)), theirs: (&Render, (u32, u32)), w: u32, h: u32) -> Diff {
    let (a, b) = (
        downsample(ours.0.pm, ours.1, w, h),
        downsample(theirs.0.pm, theirs.1, w, h),
    );
    let ink = |c: &[f64; 3]| 255.0 - (c[0] + c[1] + c[2]) / 3.0;
    let mut total = 0f64;
    let mut d = Diff {
        flipped: 0,
        mean: 0.0,
        isolated: 0,
        core: 0,
        off: 0,
        marked: 0,
    };
    for (ca, cb) in a.iter().zip(&b) {
        let (la, lb) = ((ca[0] + ca[1] + ca[2]) / 3.0, (cb[0] + cb[1] + cb[2]) / 3.0);
        // Found art is denser than our hand-made examples; use the
        // text-width ink bands from golden.rs.
        if (la < 200.0 && lb > 253.0) || (lb < 200.0 && la > 253.0) {
            d.flipped += 1;
        }
        for ch in 0..3 {
            total += (ca[ch] - cb[ch]).abs();
        }
        let (ia, ib) = (ink(ca), ink(cb));
        d.off += usize::from((ia - ib).abs() > OFF_INK);
        d.marked += usize::from(ia.max(ib) >= MARK_INK);
    }
    d.mean = total / (a.len() * 3) as f64;
    let ((ra, (ax, ay)), (rb, (bx, by))) = (ours, theirs);
    let (aw, bw) = (ra.pm.width() as usize, rb.pm.width() as usize);
    for y in 0..h as usize {
        let ao = (y + ay as usize) * aw + ax as usize;
        let bo = (y + by as usize) * bw + bx as usize;
        for x in 0..w as usize {
            let (ia, na) = (ra.ink[ao + x], ra.near[ao + x]);
            let (ib, nb) = (rb.ink[bo + x], rb.near[bo + x]);
            d.isolated += usize::from(
                (ia >= CORE_INK && nb < BLANK_INK) || (ib >= CORE_INK && na < BLANK_INK),
            );
            d.core += usize::from(ib >= CORE_INK);
        }
    }
    d
}

fn compare(name: &str, ours: &Pixmap, theirs: &Pixmap) -> Result<(), String> {
    let d = block_diff(
        (&Render::new(ours), (0, 0)),
        (&Render::new(theirs), (0, 0)),
        ours.width(),
        ours.height(),
    );
    if d.flipped > 0 {
        return Err(format!(
            "{name}: {} block(s) inked in one render only",
            d.flipped
        ));
    }
    if d.mean >= 8.0 {
        return Err(format!("{name}: mean block diff {:.2}", d.mean));
    }
    if d.sparse_differs() {
        return Err(format!("{name}: {}", d.sparse_detail()));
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

/// A white `n` x `n` page with a line of fake text: `words` dashes of glyph-like
/// strokes (a `bar` x 6 px bar, at two thirds of full ink) from `(x, y)`, 5 px apart.
fn text_page(n: u32, lines: &[(u32, u32)], words: u32, bar: u32) -> Pixmap {
    let mut pm = Pixmap::new(n, n).expect("pixmap");
    pm.fill(tiny_skia::Color::WHITE);
    let stride = n as usize;
    let data = pm.data_mut();
    for &(x, y) in lines {
        for k in 0..words {
            for dy in 0..6 {
                for dx in 0..bar {
                    let i = ((y + dy) as usize * stride + (x + k * 5 + dx) as usize) * 4;
                    data[i..i + 3].copy_from_slice(&[80, 80, 80]);
                }
            }
        }
    }
    pm
}

/// The sparse check (no gs needed): missing or extra marks fail it where the mean
/// block difference is far under its line, and drift, a changed glyph weight or
/// a hairline off by a pixel do not.
#[test]
fn sparse_check_sees_missing_marks_and_not_drift() {
    let n = 200;
    // Three lines of text, placed so each fills a row of cells.
    let lines = [(23, 23), (23, 123), (23, 153)];
    let (w, h) = (n - 2 * SHIFT, n - 2 * SHIFT);
    let (w, h) = (w / BLOCK * BLOCK, h / BLOCK * BLOCK);
    let diff = |a: &Pixmap, b: &Pixmap| {
        block_diff(
            (&Render::new(a), (SHIFT, SHIFT)),
            (&Render::new(b), (SHIFT, SHIFT)),
            w,
            h,
        )
    };
    let full = text_page(n, &lines, 12, 3);

    // The same page: nothing differs.
    let same = diff(&full, &text_page(n, &lines, 12, 3));
    assert_eq!((same.isolated, same.off), (0, 0));
    assert!(!same.sparse_differs());

    // The text drawn 2 px to the right (another font's metrics): drift, not a finding.
    let drift = diff(
        &full,
        &text_page(n, &[(25, 23), (25, 123), (25, 153)], 12, 3),
    );
    assert!(!drift.sparse_differs(), "{drift:?}");

    // A two-glyph label missing from a white page: the mean is near zero, and a cell
    // grid would not see it (each cell holds a few pixels' ink); the pixels do.
    let blank = text_page(n, &[], 0, 3);
    let label = diff(&text_page(n, &[(23, 23)], 2, 3), &blank);
    assert!(label.mean < 1.0 && label.sparse_differs(), "{label:?}");

    // A line of text missing, and the same with the extra line in the other page.
    let missing = diff(&full, &text_page(n, &lines[..2], 12, 3));
    assert!(missing.mean < 8.0, "{missing:?}");
    assert!(missing.sparse_differs(), "{missing:?}");
    assert!(missing.isolated > missing.sparse_limits().0, "{missing:?}");
    assert!(diff(&text_page(n, &lines[..2], 12, 3), &full).sparse_differs());

    // Text missing where a rule runs through it, so every glyph pixel has ink
    // within reach and none is isolated: the cells' ink difference sees it. The
    // strokes are thick here (four fifths of each cell); a smaller type's cells
    // carry less ink than `OFF_INK`, and then only a gap around the word shows.
    let mut with_rule = text_page(n, &lines, 12, 4);
    let mut rule_only = text_page(n, &[], 0, 4);
    for pm in [&mut with_rule, &mut rule_only] {
        let data = pm.data_mut();
        for x in 10..190usize {
            for &(_, y) in &lines {
                for y in y as usize + 2..y as usize + 4 {
                    let i = (y * n as usize + x) * 4;
                    data[i..i + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
    }
    let beside = diff(&with_rule, &rule_only);
    assert_eq!(beside.isolated, 0, "{beside:?}");
    assert!(beside.off > beside.sparse_limits().1, "{beside:?}");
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
    let mut pscat = Command::new(env!("CARGO_BIN_EXE_pscat"));
    // `PSCAT_CORPUS_CMYK=ink` (#1717) renders with that DeviceCMYK model, to
    // see what it would move; the manifest's classes are for the default.
    if let Ok(model) = std::env::var("PSCAT_CORPUS_CMYK") {
        pscat.args(["--cmyk", &model]);
    }
    let run = pscat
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
    // The alignment with the least mean difference decides the mean and the flips;
    // the sparse counts are each the fewest over the alignments (a missing mark
    // is missing at every one of them, a misregistered edge is not).
    let (ro, rt) = (Render::new(&ours), Render::new(&theirs));
    let mut best: Option<Diff> = None;
    let (mut isolated, mut off) = (usize::MAX, usize::MAX);
    for dy in 0..=2 * SHIFT {
        for dx in 0..=2 * SHIFT {
            let d = block_diff((&ro, (dx, dy)), (&rt, (SHIFT, SHIFT)), w, h);
            isolated = isolated.min(d.isolated);
            off = off.min(d.off);
            if best.is_none_or(|b| d.mean < b.mean) {
                best = Some(d);
            }
        }
    }
    let mut d = best.expect("at least one alignment");
    (d.isolated, d.off) = (isolated, off);
    let (flipped, mean) = (d.flipped, d.mean);
    let cells = ((w / BLOCK) * (h / BLOCK)) as usize;
    // A block or two can still flip along an edge (antialiasing); more than
    // that is a missing or extra mark.
    let flip_limit = 2.max(cells / 200);
    if flipped > flip_limit || mean >= 8.0 {
        // Only a mean a little over the line (no extra or missing marks) is
        // "near": its class can flip with the gs version, so the manifest's
        // `pass` still holds for it.
        let near = flipped <= flip_limit && mean < NEAR_MEAN && !d.sparse_differs();
        return (
            Class::Differs,
            format!("{flipped} blocks inked in one render only, mean {mean:.2}"),
            near.then_some(mean),
        );
    }
    // The mean can pass a page with its text missing (#1615): the sparse marks
    // are checked on their own. No mean is returned, so a `pass` row fails.
    if d.sparse_differs() {
        return (
            Class::Differs,
            format!("mean {mean:.2}, but {}", d.sparse_detail()),
            None,
        );
    }
    let (iso_max, off_max) = d.sparse_limits();
    (
        Class::Pass,
        format!(
            "mean {mean:.2}, isolated {}/{iso_max}, off {}/{off_max} of {} marked",
            d.isolated, d.off, d.marked
        ),
        Some(mean),
    )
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
