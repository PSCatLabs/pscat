//! Machine-readable catalog of agent-usable art capabilities (issue #39).
//!
//! `--capabilities` (CLI) and `describe_art_capabilities` (`pscat-mcp`)
//! both serialize [`payload_json`] — a single list covering fonts, the
//! Type 3 program faces (`lib/fonts/`, plus `lib/handscript.ps`'s
//! `/HandScript` and `lib/hangul.ps`'s `/HangulScript` — two historical
//! outliers that predate the `lib/fonts/` convention), artkit's mood
//! palettes, the page templates (`lib/pagekit.ps`), and artkit's/the
//! style packs'/handscript's/hangul's/the tagged `lib/*.ps` kits' major
//! procedures. It exists so an agent can discover what's
//! *actually installed* in the running `pscat` without embedding
//! prose documentation (which drifts — `psart`'s `SKILL.md` had
//! already fallen behind artkit's paragraph-flow, hyperbolic-geometry,
//! noise/flow, and gradient sections by the time this catalog was
//! built) in its prompt context.
//!
//! ## Design
//!
//! Fonts are enumerated live from [`crate::font::catalog_entries`] —
//! there's no static font list here to drift from what `findfont` can
//! actually reach. Everything else (Type 3 faces, palettes, templates,
//! procedures) is PostScript source, metadata for which comes from one
//! of two places depending on whether its `.ps` file has been migrated
//! to the `% @...` doc-comment tag convention (issue #94):
//!
//! - **Migrated** (any file carrying `% @` tags, e.g.
//!   `lib/paintkit.ps`): `build.rs` parses
//!   `% @kind:`/`% @summary:`/`% @example:`/`% @param:`/`% @internal`/
//!   `% @requires:` tags directly out of the `.ps` source at build
//!   time and generates `GeneratedEntry` rows plus the matching
//!   `*_INTERNAL` constant into `$OUT_DIR/capabilities_generated.rs`
//!   (spliced in below via `include!`) — zero hand-written Rust for a
//!   new tagged procedure in a migrated file. See `build.rs`'s own
//!   module docs for the full tag grammar and the loud-failure
//!   guarantees (a missing tag, or a whole new untagged `lib/*.ps`
//!   file, fails `cargo build`, not just a later test).
//! - **Not yet migrated** (everything else): hand-maintained in
//!   `ENTRIES` below, same as before this issue. What keeps *that*
//!   from silently drifting is `tests/capabilities.rs`, which actually
//!   loads each `.ps` source into a real `Interp` and checks the name
//!   set both ways: every cataloged name must still be defined there,
//!   and every name the file defines must be either cataloged or
//!   listed in one of the `INTERNAL_*` allowlists below (scratch
//!   helpers and internal state, not part of the public API).
//!   **Registering a new capability**: add an `Entry` to the
//!   matching section of `ENTRIES`; if it's a deliberately private
//!   helper instead, add its name to the relevant `INTERNAL_*` list.
//!   Either way `cargo test capabilities` fails until one of those is
//!   done, so a newly added public name in `lib/artkit.ps`/
//!   `lib/styles/*`/`lib/pagekit.ps` can't ship silently uncataloged.
//!
//! Both paths feed the same `catalog()` output and the same
//! `tests/capabilities.rs` cross-check — migrating a file changes
//! *where* its metadata comes from, not what's verified about it.
//!
//! `parameters` is populated for dict-driven APIs: an entry whose
//! calling convention is one options (or content) dict with named
//! keys. That covers the page templates, plus procedures such as the
//! handwriting pairs and artkit's `scatter` (the same shape as a
//! template's content dict), and many more across the migrated files.
//! Their rows come from a migrated file's `% @param:` tags, or from a
//! hand-written [`Param`] list in `ENTRIES` for an unmigrated file.
//! Procedures that take positional PostScript stack arguments have no
//! such structure, so a procedure's calling convention is carried in
//! `example` (the stack-effect comment already written at its
//! definition site) and `parameters` stays empty.
//! `docs/dev/CAPABILITIES.md` has the full rules and a `jq` filter
//! that lists which entries carry `parameters`.
//!
//! Native pscat-extension operators (`gnoise2`, `setalpha`,
//! `.sameclip`, ...; issue #754) are `kind: "operator"` rows in
//! `ENTRIES` with `source: "systemdict"`; see `docs/dev/CAPABILITIES.md`
//! for which operators are deliberately left out.
//!
//! `example` alone isn't enough to actually run something, though — a
//! page template errors `undefined: Palettes` unless `lib/artkit.ps`
//! is loaded first, and that dependency isn't visible from `source`
//! alone (a gap a cross-model review caught on the first PR, #74). Each
//! entry's `load` field carries the exact `run` sequence needed before
//! `example` will work, derived from `(kind, source)` in
//! `load_sequence` rather than duplicated per entry.

use serde_json::{Value, json};

use crate::font;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CapabilityKind {
    Font,
    Type3Face,
    Palette,
    Template,
    Procedure,
    /// A native interpreter operator: pscat's own extension to the PLRM
    /// set, implemented in Rust and bound in `systemdict` (e.g.
    /// `gnoise2`, `setalpha`). Not defined by any `.ps` file, so there
    /// is nothing to `run` (`load` is empty) and `source` is
    /// `systemdict`. Distinct from `Procedure`, a library routine loaded
    /// from a `.ps` source. Added in #754.
    Operator,
    /// A mutable global config variable (e.g. `/spmetal`) — not
    /// executable, just a name bound to a value that other procedures
    /// in the same source read. Distinct from `Procedure` (a fourth
    /// cross-model review finding, PR #74): a consumer enumerating
    /// `kind == "procedure"` and calling every entry would find `/name
    /// exec` on a dial only pushes its value, not runs anything.
    Dial,
}

impl CapabilityKind {
    /// Every kind, in the order the catalog documents them. The `--kind`
    /// filter, its error message and the MCP tool's schema all read this
    /// one list.
    pub const ALL: [CapabilityKind; 7] = [
        CapabilityKind::Font,
        CapabilityKind::Type3Face,
        CapabilityKind::Palette,
        CapabilityKind::Template,
        CapabilityKind::Procedure,
        CapabilityKind::Operator,
        CapabilityKind::Dial,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CapabilityKind::Font => "font",
            CapabilityKind::Type3Face => "type3_face",
            CapabilityKind::Palette => "palette",
            CapabilityKind::Template => "template",
            CapabilityKind::Procedure => "procedure",
            CapabilityKind::Operator => "operator",
            CapabilityKind::Dial => "dial",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Param {
    pub name: &'static str,
    pub description: &'static str,
    pub default: Option<&'static str>,
}

impl Param {
    fn to_json(self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "default": self.default,
        })
    }
}

/// One catalog row, owned so fonts (built at call time from
/// [`font::catalog_entries`]) and the static `ENTRIES` table can
/// share the same output shape.
pub struct Capability {
    pub name: String,
    pub kind: CapabilityKind,
    pub description: String,
    pub parameters: Vec<Param>,
    pub source: String,
    /// The `run` sequence(s) needed to get `source` into scope before
    /// `example` will work — e.g. `(lib/artkit.ps) run
    /// (lib/pagekit.ps) run` for a page template, since loading
    /// `pagekit.ps` alone errors `undefined: Palettes` (a real gap a
    /// cross-model review caught: PR #74). Empty for fonts, which need
    /// no `run` at all.
    pub load: String,
    pub example: String,
    pub availability: String,
}

impl Capability {
    /// The `brief` shape: enough to find an entry, none of the tables.
    fn to_brief_json(&self) -> Value {
        json!({
            "name": self.name,
            "kind": self.kind.as_str(),
            "description": first_sentence(&self.description),
            "source": self.source,
            // `builtin`, `catalog` or `library`, without the long note.
            "availability": self.availability.split(" (").next().unwrap_or(""),
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "kind": self.kind.as_str(),
            "description": self.description,
            "parameters": self.parameters.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
            "source": self.source,
            "load": self.load,
            "example": self.example,
            "availability": self.availability,
        })
    }
}

/// What a caller wants of the catalog (#1079): the whole payload is over
/// 300 KB, and a client that truncates it can lose the entry it came for.
/// The default filter selects everything, in full.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapabilityFilter {
    /// Exact entry names (case-sensitive), any of which matches. Empty
    /// matches every name.
    pub names: Vec<String>,
    /// One kind, as [`CapabilityKind::as_str`] spells it (`procedure`,
    /// `palette`, `type3_face`, ...). `None` matches every kind.
    pub kind: Option<String>,
    /// A library file, as an entry's `source` shows it
    /// (`lib/paintkit.ps`), or just its stem or file name (`paintkit`,
    /// `paintkit.ps`). `systemdict` selects the native operators. `None`
    /// matches every source.
    pub source: Option<String>,
    /// Name, kind, source, availability (`builtin`, `catalog` or
    /// `library`) and the first sentence of the description only: no
    /// `parameters`, `load` or `example`.
    pub brief: bool,
}

impl CapabilityFilter {
    /// True when this filter changes the payload at all.
    pub fn is_active(&self) -> bool {
        !self.names.is_empty() || self.kind.is_some() || self.source.is_some() || self.brief
    }

    fn matches(&self, c: &Capability) -> bool {
        (self.names.is_empty() || self.names.contains(&c.name))
            && self.kind.as_deref().is_none_or(|k| c.kind.as_str() == k)
            && self
                .source
                .as_deref()
                .is_none_or(|want| source_matches(&c.source, want))
    }
}

/// `want` names `source` exactly, by file name (`paintkit.ps`) or by stem
/// (`paintkit`), compared ignoring case.
fn source_matches(source: &str, want: &str) -> bool {
    let (source, want) = (source.to_ascii_lowercase(), want.to_ascii_lowercase());
    let file = source.rsplit('/').next().unwrap_or(&source);
    let stem = file.strip_suffix(".ps").unwrap_or(file);
    source == want || file == want || stem == want
}

/// The description's first sentence, at most [`BRIEF_DESCRIPTION_CHARS`]
/// characters, with `...` when it was cut.
fn first_sentence(text: &str) -> String {
    let end = text.find(". ").map_or(text.len(), |i| i + 1);
    let sentence = text[..end].trim();
    if sentence.chars().count() <= BRIEF_DESCRIPTION_CHARS {
        return sentence.to_string();
    }
    let cut: String = sentence.chars().take(BRIEF_DESCRIPTION_CHARS).collect();
    format!("{}...", cut.trim_end())
}

const BRIEF_DESCRIPTION_CHARS: usize = 110;

/// The `run` sequence needed to get `source` into scope, given `kind`.
/// A page template or style-pack procedure needs `lib/artkit.ps`
/// loaded first (it leans on `Palettes`/`pal`/`tfblock`/etc.); a Type 3
/// face just needs its own file. Fonts and font aliases need no `run`
/// at all (`findfont` resolves them directly).
fn load_sequence(kind: CapabilityKind, source: &str) -> String {
    match kind {
        CapabilityKind::Font => String::new(),
        CapabilityKind::Type3Face if source == TYPEWRITER => {
            "(lib/typewriter_outlines.ps) run (lib/typewriter.ps) run".to_string()
        }
        CapabilityKind::Type3Face => format!("({source}) run"),
        _ => match source {
            s if s == ARTKIT => "(lib/artkit.ps) run".to_string(),
            s if s == PAGEKIT => "(lib/artkit.ps) run (lib/pagekit.ps) run".to_string(),
            s if s == STEAMPUNK => "(lib/artkit.ps) run (lib/styles/steampunk.ps) run".to_string(),
            s if s == PSYCHEDELIC => {
                "(lib/artkit.ps) run (lib/styles/psychedelic.ps) run".to_string()
            }
            s if s == SCIFI => "(lib/artkit.ps) run (lib/styles/scifi.ps) run".to_string(),
            s if s == TOON => "(lib/artkit.ps) run (lib/styles/toon.ps) run".to_string(),
            s if s == HANDSCRIPT => "(lib/handscript.ps) run".to_string(),
            s if s == HANGUL => "(lib/hangul.ps) run".to_string(),
            _ => String::new(),
        },
    }
}

/// The hand-maintained rows: everything except fonts (see module docs
/// for why). `&'static` throughout — no allocation until a [`Capability`]
/// is actually built from one.
struct Entry {
    name: &'static str,
    kind: CapabilityKind,
    description: &'static str,
    parameters: &'static [Param],
    source: &'static str,
    example: &'static str,
    availability: &'static str,
}

impl Entry {
    fn to_capability(&self) -> Capability {
        Capability {
            name: self.name.to_string(),
            kind: self.kind,
            description: self.description.to_string(),
            parameters: self.parameters.to_vec(),
            source: self.source.to_string(),
            load: load_sequence(self.kind, self.source),
            example: self.example.to_string(),
            availability: self.availability.to_string(),
        }
    }
}

const ARTKIT: &str = "lib/artkit.ps";
const PAGEKIT: &str = "lib/pagekit.ps";
const STEAMPUNK: &str = "lib/styles/steampunk.ps";
const PSYCHEDELIC: &str = "lib/styles/psychedelic.ps";
const SCIFI: &str = "lib/styles/scifi.ps";
const TOON: &str = "lib/styles/toon.ps";
const HANDSCRIPT: &str = "lib/handscript.ps";
const HANGUL: &str = "lib/hangul.ps";
const TYPEWRITER: &str = "lib/typewriter.ps";
const SYSTEMDICT: &str = "systemdict"; // source of a native operator (CapabilityKind::Operator)
const BUILTIN: &str = "builtin";
const BUILTIN_FILE: &str =
    "builtin (needs a filesystem: absent on wasm; writing also needs --allow-write)";
const LIB: &str = "library"; // availability: always present once its source is loaded

/// Every top-level name `lib/artkit.ps` defines that is *not* cataloged
/// as a `Procedure` below — internal scratch helpers (`ap-`, `tf-`,
/// `n-` prefixed and friends) plus two dicts (`Palettes`, `TurtleState`)
/// that are data, not procedures. `tests/capabilities.rs` uses this
/// list (plus `ENTRIES`'s artkit procedure names) as the full
/// expected top-level name set for `lib/artkit.ps` alone, and as the
/// baseline to subtract when checking what each style pack adds on
/// top of it.
pub const ARTKIT_INTERNAL: &[&str] = &[
    "alintern",
    "apseg",
    "wkmeasure",
    "wkmaxsegs",
    "wkseg",
    "wkend",
    "gethash",
    "grad2",
    "Grad2",
    "htmax",
    "tflinebreak",
    "tfwordgaps",
    "tfdrawline",
    "FractalGens",
    "nfade",
    "nlerp",
    // The ellipse builders' shared transform wrapper (issue #1053).
    "elrun",
    // The scatter section (issue #48): three helper families under
    // three deliberately distinct prefixes -- sc- (scatter's own
    // loop and option handling), sq- (region capture), si- (scin's
    // containment test) -- plus `scplaced`, which is data a caller
    // reads after a call, not a procedure.
    "scisnum",
    "scgetdef",
    "scodds",
    "scokrange",
    "scbboxok",
    "scedgesok",
    "scregionvet",
    "sccallable",
    "scworkmax",
    "ScatterState",
    "scfree",
    "scwins",
    "scdeposit",
    "sqbounds",
    "sqemit",
    "sqpmerge",
    "sqpcollinear",
    "sqabudget",
    "sqainsert",
    "sqmeasure",
    "sqscanline",
    "sqacrossings",
    "sqline",
    "sqclose",
    "sqmove",
    "siedge",
    "siscan",
    "siinside",
    "Palettes",
    "TurtleState",
];

/// Top-level names `lib/pagekit.ps` defines beyond its five templates:
/// the three shared helpers (`pggetdef`/`pgzfitmax`/`pgframe`).
pub const PAGEKIT_INTERNAL: &[&str] = &["pggetdef", "pgzfitmax", "pgframe"];

// `PAINTKIT_INTERNAL` used to be hand-maintained here, alongside the
// (also since-removed) `lib/paintkit.ps` rows in `ENTRIES` below.
// `lib/paintkit.ps` is now the first file migrated to the `% @...`
// doc-comment tag convention (issue #94) -- `build.rs` parses its
// tags and generates both `PAINTKIT_INTERNAL` and the paintkit rows
// of the catalog into `GENERATED_ENTRIES` (see the `include!` below).

/// Top-level names `lib/handscript.ps` defines beyond `hs-write`/
/// `hs-linecount`: `HandScriptDict` (the `definefont` template dict —
/// the face itself, `/HandScript`, lives in `FontDirectory`, not
/// `userdict`) and `HSLayout` (internal line-wrap state).
pub const HANDSCRIPT_INTERNAL: &[&str] = &["HandScriptDict", "HSLayout"];

/// Top-level names `lib/hangul.ps` defines beyond `hg-write`/
/// `hg-linecount`: `HangulDict` (the `definefont` template dict —
/// `/HangulScript` itself lives in `FontDirectory`) and `HGLayout`
/// (internal line-wrap state).
pub const HANGUL_INTERNAL: &[&str] = &["HangulDict", "HGLayout"];

/// A catalog row produced by `build.rs` from `% @...` doc-comment tags
/// (issue #94), parallel to [`Entry`] but with `load` precomputed by
/// `build.rs` from the source file's `@requires` tag rather than
/// derived at call time by [`load_sequence`] -- a genuinely new
/// per-file `load` chain is a new `@requires` value in the `.ps`
/// source, not a new Rust match arm. Kept as its own type rather than
/// unifying with `Entry` to keep this migration's diff to the
/// hand-written `ENTRIES` table at zero.
struct GeneratedEntry {
    name: &'static str,
    kind: CapabilityKind,
    description: &'static str,
    parameters: &'static [Param],
    source: &'static str,
    load: &'static str,
    example: &'static str,
    availability: &'static str,
}

impl GeneratedEntry {
    fn to_capability(&self) -> Capability {
        Capability {
            name: self.name.to_string(),
            kind: self.kind,
            description: self.description.to_string(),
            parameters: self.parameters.to_vec(),
            source: self.source.to_string(),
            load: self.load.to_string(),
            example: self.example.to_string(),
            availability: self.availability.to_string(),
        }
    }
}

/// One migrated `lib/*.ps` file, as `build.rs` found it -- `source`,
/// its `@requires` chain (the prerequisite `run` sequence, *not*
/// including `source` itself), and its generated `*_INTERNAL` names.
/// Exists so `tests/capabilities.rs` can run one generic cross-check
/// against *every* migrated file without a new hand-written per-file
/// test function each time one migrates -- the exact gap
/// `docs/dev/PS_LIBRARY_COUPLING.md` calls out (a near-duplicate
/// `*_names_match_the_catalog_exactly` test is as easy to forget as
/// the catalog registration itself). [`migrated_files`] returns the
/// full list.
pub struct MigratedFile {
    pub source: &'static str,
    pub requires: &'static str,
    pub internal_names: &'static [&'static str],
}

include!(concat!(env!("OUT_DIR"), "/capabilities_generated.rs"));

/// Every `lib/*.ps` file `build.rs` found tagged with the `% @...`
/// doc-comment convention -- see [`MigratedFile`].
pub fn migrated_files() -> &'static [MigratedFile] {
    MIGRATED_FILES
}

macro_rules! entry {
    ($name:expr, $kind:expr, $desc:expr, $params:expr, $source:expr, $example:expr, $avail:expr) => {
        Entry {
            name: $name,
            kind: $kind,
            description: $desc,
            parameters: $params,
            source: $source,
            example: $example,
            availability: $avail,
        }
    };
}

static ENTRIES: &[Entry] = &[
    // --- Native pscat-extension operators (issue #754) -------------
    // Deliberately NOT cataloged: PLRM operators (the catalog does not
    // cover systemdict; this includes #740's renamefile, deletefile,
    // filenameforall), Ghostscript-compat min/max/.min/.max, and the
    // internal artkit hook .permnoise2. tests/capabilities.rs checks
    // every row here is a real operator in systemdict.
    entry!(
        "kernelimage",
        CapabilityKind::Operator,
        "pscat extension (#742). Like colorimage, but the data is a per-pixel procedure i j -> c1..cn (components 0..1) that pscat compiles and runs on every core, byte for byte as the interpreter would: ray tracers, fractals, image filters, neural networks. Each pixel gets a fresh dict; uncompilable procedures or pixels fall back to the interpreter. docs/guides/kernels.md.",
        &[],
        SYSTEMDICT,
        "width height matrix proc ncomp kernelimage -",
        BUILTIN
    ),
    entry!(
        "kernelarray",
        CapabilityKind::Operator,
        "pscat extension (#1102). Runs a per-cell procedure i j -> v1..vn over a w by h grid, compiled and on every core like kernelimage, and returns the values as numbers: one array of w*h*n, cell (i, j)'s at (j*w + i)*n. Each value is the integer or real the interpreter would leave. For grids a program bakes before it draws (height maps, lookup tables). docs/guides/kernels.md.",
        &[],
        SYSTEMDICT,
        "w h proc n kernelarray array",
        BUILTIN
    ),
    entry!(
        "kernelarrays",
        CapabilityKind::Operator,
        "pscat extension (#1102). kernelarray with the values as n arrays of w*h, one per value the procedure leaves, in order.",
        &[],
        SYSTEMDICT,
        "w h proc n kernelarrays a1 .. an",
        BUILTIN
    ),
    entry!(
        "kernelcompile",
        CapabilityKind::Operator,
        "pscat extension (#742). Would kernelimage (or kernelarray) compile proc? Returns true and the kernel's size, or false and the reason (naming the procedures involved).",
        &[],
        SYSTEMDICT,
        "proc ncomp kernelcompile bool string",
        BUILTIN
    ),
    entry!(
        "currentfilename",
        CapabilityKind::Operator,
        "pscat extension (#1056); Ghostscript has no such operator, so probe with systemdict /currentfilename known. The name of the file being run, exactly as the program or the command line gave it (lib/mylib/main.ps for a library, the path as written for run); the file an error report's Line: names. A procedure called later reports the file running at that moment, so read it at the library file's top level to find sibling files. undefined where no named file runs (-e, stdin, the REPL, an MCP tool call's program).",
        &[],
        SYSTEMDICT,
        "- currentfilename string",
        BUILTIN
    ),
    entry!(
        "noiseseed",
        CapabilityKind::Operator,
        "pscat extension. Seeds the native noise table from an integer; never touches rand. A fresh interpreter behaves as if 0 noiseseed had run. nrseed is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "seed noiseseed -",
        BUILTIN
    ),
    entry!(
        "gnoise2",
        CapabilityKind::Operator,
        "pscat extension. 2D gradient (Perlin) noise, about -0.71..0.71, deterministic and bit-identical on every platform. nrgnoise2 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y gnoise2 n",
        BUILTIN
    ),
    entry!(
        "gnoise3",
        CapabilityKind::Operator,
        "pscat extension. 3D gradient (improved Perlin) noise, about -1..1. nrgnoise3 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y z gnoise3 n",
        BUILTIN
    ),
    entry!(
        "gnoise2d",
        CapabilityKind::Operator,
        "pscat extension. 2D gradient noise plus its analytic gradient. nrgnoise2d is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y gnoise2d n dx dy",
        BUILTIN
    ),
    entry!(
        "vnoise2",
        CapabilityKind::Operator,
        "pscat extension. 2D value noise, in -0.996..0.996. nrvnoise2 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y vnoise2 v",
        BUILTIN
    ),
    entry!(
        "vnoise3",
        CapabilityKind::Operator,
        "pscat extension. 3D value noise. nrvnoise3 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y z vnoise3 v",
        BUILTIN
    ),
    entry!(
        "fbm2",
        CapabilityKind::Operator,
        "pscat extension. Fractal Brownian motion: oct octaves (0..32) of gnoise2, amplitude times gain and frequency times lac per octave. nrfbm2 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y oct gain lac fbm2 v",
        BUILTIN
    ),
    entry!(
        "fbm3",
        CapabilityKind::Operator,
        "pscat extension. Fractal Brownian motion of gnoise3 (oct 0..32). nrfbm3 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y z oct gain lac fbm3 v",
        BUILTIN
    ),
    entry!(
        "vfbm2",
        CapabilityKind::Operator,
        "pscat extension. Fractal Brownian motion of vnoise2 (oct 0..32). nrvfbm2 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y oct gain lac vfbm2 v",
        BUILTIN
    ),
    entry!(
        "vfbm3",
        CapabilityKind::Operator,
        "pscat extension. Fractal Brownian motion of vnoise3 (oct 0..32). nrvfbm3 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y z oct gain lac vfbm3 v",
        BUILTIN
    ),
    entry!(
        "ridged2",
        CapabilityKind::Operator,
        "pscat extension. Ridged multifractal sum of gnoise2: each octave is (1-|n|) squared (oct 0..32). nrridged2 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y oct gain lac ridged2 v",
        BUILTIN
    ),
    entry!(
        "ridged3",
        CapabilityKind::Operator,
        "pscat extension. Ridged multifractal sum of gnoise3 (oct 0..32). nrridged3 is the PostScript twin.",
        &[],
        SYSTEMDICT,
        "x y z oct gain lac ridged3 v",
        BUILTIN
    ),
    entry!(
        "setalpha",
        CapabilityKind::Operator,
        "pscat extension, not PLRM and absent from Ghostscript. Fill/stroke opacity 0..1 (clamped); part of the graphics state. Reaches fill, stroke, text, shfill, image, imagemask and colorimage. Probe with systemdict /setalpha known.",
        &[],
        SYSTEMDICT,
        "a setalpha -",
        BUILTIN
    ),
    entry!(
        "currentalpha",
        CapabilityKind::Operator,
        "pscat extension. The current opacity set by setalpha, as a real.",
        &[],
        SYSTEMDICT,
        "- currentalpha a",
        BUILTIN
    ),
    entry!(
        "setblendmode",
        CapabilityKind::Operator,
        "pscat extension, not PLRM and absent from Ghostscript. Blend mode for fills and strokes: /Normal (default) or /Multiply; any other name is rangecheck. Part of the graphics state.",
        &[],
        SYSTEMDICT,
        "name setblendmode -",
        BUILTIN
    ),
    entry!(
        "currentblendmode",
        CapabilityKind::Operator,
        "pscat extension. The current blend mode name set by setblendmode.",
        &[],
        SYSTEMDICT,
        "- currentblendmode name",
        BUILTIN
    ),
    entry!(
        "begingroup",
        CapabilityKind::Operator,
        "pscat extension, not PLRM; gs has no usable spelling. Opens a transparency group: marks until endgroup draw as one isolated layer, composited with currentalpha times /Alpha and with /Blend (/Normal or /Multiply, else currentblendmode), so overlaps inside a faded group do not darken. Inside, alpha starts at 1 and Normal. A gsave level that grestore stops at. Exported as a PDF transparency group XObject and an SVG <g opacity>. showpage, copypage, erasepage and the end of the program close open groups.",
        &[],
        SYSTEMDICT,
        "<< /Alpha a /Blend name >> begingroup -",
        BUILTIN
    ),
    entry!(
        "endgroup",
        CapabilityKind::Operator,
        "pscat extension. Closes the innermost transparency group opened by begingroup at this level, composites it, and restores the graphics state begingroup had. Does nothing with none open.",
        &[],
        SYSTEMDICT,
        "- endgroup -",
        BUILTIN
    ),
    entry!(
        ".sameclip",
        CapabilityKind::Operator,
        "pscat extension, not PLRM and absent from Ghostscript. True when the clip in force is the very clip the gstate holds (identity, not geometry). drykit probes for it with where.",
        &[],
        SYSTEMDICT,
        "gstate .sameclip bool",
        BUILTIN
    ),
    entry!(
        ".appendovals",
        CapabilityKind::Operator,
        "pscat extension, not PLRM and absent from Ghostscript. Appends many ellipses to the current path in one call, each a moveto, four curvetos and a closepath. values is a flat array: stride 4 rows are cx cy rx ry (axis-aligned), stride 6 rows are cx cy ux uy a b (semi-axis a along the direction ux uy, b across it); kappa places the inner control points (0.5522847 for a circle's best fit). The path is bit for bit the one paintkit's pjoval (stride 4) and drykit's dkoval (stride 6) build, so a library can probe for it with where and keep its procedure as the fallback.",
        &[],
        SYSTEMDICT,
        "values stride kappa .appendovals -",
        BUILTIN
    ),
    entry!(
        "hitregion",
        CapabilityKind::Operator,
        "pscat extension, not PLRM and absent from Ghostscript. Names the current path (a name or string key) as a hit region of the page, in device space with the CTM applied, by the nonzero rule; the path is left for the fill that usually follows. A host asks which names hold a device point with Interp::hit_regions_at (topmost first) or pscat --hit X,Y. The regions belong to the page: erasepage, the next page after showpage and a new page device clear them; restore does not. Not recorded with an empty path, under nulldevice or inside a pattern's PaintProc.",
        &[],
        SYSTEMDICT,
        "key hitregion -",
        BUILTIN
    ),
    entry!(
        "eohitregion",
        CapabilityKind::Operator,
        "pscat extension. hitregion by the even-odd rule, as eofill paints: a hole in the path is not part of the region.",
        &[],
        SYSTEMDICT,
        "key eohitregion -",
        BUILTIN
    ),
    entry!(
        "writereals",
        CapabilityKind::Operator,
        "pscat extension. Saves a numeric array as packed little-endian binary (f64 by default, /f32 optional). With a path it truncates the file and needs --allow-write; with an open output file (array file writereals) it writes at the file's position, so %stdout, append files and setfileposition work, and the bytes count against --max-write-bytes. There is no disk on wasm.",
        &[],
        SYSTEMDICT,
        "array (path)|file [/f32] writereals -",
        BUILTIN_FILE
    ),
    entry!(
        "readreals",
        CapabilityKind::Operator,
        "pscat extension. Loads reals written by writereals (/f64 default or /f32) as an array: (path) n from the start, (path) offset n or (path) offset /all from an element offset, (path) /all to the end, or file n|/all from an open input file's position (which moves past the values). rangecheck if the file is short; limitcheck over the 16M array cap. A path follows the read policy of (path) (r) file; no filesystem on wasm.",
        &[],
        SYSTEMDICT,
        "(path) [offset] n|/all [/f32] readreals array | file n|/all [/f32] readreals array",
        BUILTIN_FILE
    ),
    // --- Type 3 program faces (lib/fonts/, Stages 15 & 18) ---------
    entry!(
        "Neon",
        CapabilityKind::Type3Face,
        "Letters as bent glass tube: each stroke drawn five times, wide-and-dim to thin-and-overdriven, for a pure-overdraw glow. Best on a near-black ground.",
        &[],
        "lib/fonts/neon.ps",
        "/Neon findfont 90 scalefont setfont",
        LIB
    ),
    entry!(
        "Marquee",
        CapabilityKind::Type3Face,
        "Letters as a theater marquee sign: warm incandescent bulbs along every stroke, a few burnt out (rand-driven). Best on a dark ground.",
        &[],
        "lib/fonts/marquee.ps",
        "/Marquee findfont 90 scalefont setfont",
        LIB
    ),
    entry!(
        "Constellation",
        CapabilityKind::Type3Face,
        "Every letter is a constellation: named stars at the skeleton's anchor points, hairline asterism lines, a scatter of field stars (rand-driven). Meant for a midnight ground.",
        &[],
        "lib/fonts/constellation.ps",
        "/Constellation findfont 110 scalefont setfont",
        LIB
    ),
    entry!(
        "Lapidary",
        CapabilityKind::Type3Face,
        "Capitals cut into stone: drop shadow, raised face, incised groove, sunlit arris. Deterministic, no rand. Meant for pale grounds.",
        &[],
        "lib/fonts/lapidary.ps",
        "/Lapidary findfont 90 scalefont setfont",
        LIB
    ),
    entry!(
        "Circuitry",
        CapabilityKind::Type3Face,
        "Letters as copper PCB traces: solder-mask channel, copper trace, specular seam, through-hole pads at terminals, vias along long runs. Best on solder-mask green or midnight-blue.",
        &[],
        "lib/fonts/circuitry.ps",
        "/Circuitry findfont 90 scalefont setfont",
        LIB
    ),
    entry!(
        "Stitchwork",
        CapabilityKind::Type3Face,
        "Letters embroidered in cross-stitch: every stroke walked at even pitch, each stop an X on the +-45deg grid, three thread passes per leg. Lovely on linen, cream, or kraft.",
        &[],
        "lib/fonts/stitchwork.ps",
        "/Stitchwork findfont 90 scalefont setfont",
        LIB
    ),
    entry!(
        "Confetti",
        CapabilityKind::Type3Face,
        "Letters spelled by thrown confetti: tilted paper slips and round dots in party colors, dense at the letterform, feathering outward. Works on light or dark grounds.",
        &[],
        "lib/fonts/confetti.ps",
        "/Confetti findfont 110 scalefont setfont",
        LIB
    ),
    // --- retro screen and printer faces (lib/fonts/, #1426) --------
    entry!(
        "Phosphor",
        CapabilityKind::Type3Face,
        "Video-terminal font: printable ASCII on an 8x16 cell, square pixels in the current colour (green or amber phosphor is one setrgbcolor). 16 scalefont = one unit per pixel. Dials in the font dict (/DotShape /DotSize /ScanGap), varied with pf-variant; /Bitmaps holds each glyph's rows.",
        &[],
        "lib/fonts/phosphor.ps",
        "0.3 1 0.45 setrgbcolor /Phosphor findfont 16 scalefont setfont",
        LIB
    ),
    entry!(
        "Phosphor-Scan",
        CapabilityKind::Type3Face,
        "/Phosphor with the dark gap between CRT scan lines (/ScanGap 0.45).",
        &[],
        "lib/fonts/phosphor.ps",
        "/Phosphor-Scan findfont 32 scalefont setfont",
        LIB
    ),
    entry!(
        "Pinpoint-Draft",
        CapabilityKind::Type3Face,
        "Nine-pin dot-matrix printer font, draft mode: printable ASCII as round dots on 9 pins x 8 columns, in the current colour. 9 scalefont = one unit per dot pitch. /DotSize sets the dot diameter.",
        &[],
        "lib/fonts/pinpoint.ps",
        "0.15 setgray /Pinpoint-Draft findfont 18 scalefont setfont",
        LIB
    ),
    entry!(
        "Pinpoint-NLQ",
        CapabilityKind::Type3Face,
        "/Pinpoint-Draft in near-letter-quality mode: a second pass of smaller dots between neighbouring dots, so strokes print solid.",
        &[],
        "lib/fonts/pinpoint.ps",
        "/Pinpoint-NLQ findfont 18 scalefont setfont",
        LIB
    ),
    entry!(
        "Diode7",
        CapabilityKind::Type3Face,
        "LED sign font seven lamps high (plus one descender row), proportional, round lamps in the current colour. 8 scalefont = one unit per lamp; for a raw grid at 72 dpi use a square /DotSize 1 variant (pf-variant).",
        &[],
        "lib/fonts/diode7.ps",
        "1 0.15 0.1 setrgbcolor /Diode7 findfont 8 scalefont setfont",
        LIB
    ),
    entry!(
        "Diode5",
        CapabilityKind::Type3Face,
        "LED strip font five lamps high: capitals, digits and ASCII punctuation (a-z print as capitals), proportional, round lamps in the current colour. 5 scalefont = one unit per lamp; for a raw 65x5 grid at 72 dpi use a square /DotSize 1 variant (pf-variant).",
        &[],
        "lib/fonts/diode5.ps",
        "/Diode5 findfont 5 scalefont setfont",
        LIB
    ),
    entry!(
        "HandScript",
        CapabilityKind::Type3Face,
        "Dynamic handwriting face: every glyph generated fresh with rand-driven jitter, so repeated characters never render identically. Lowercase Latin only (the font has no caps). Backs the `handwrite` tool and `pscat handwrite`; also directly callable via hs-write/hs-linecount below.",
        &[],
        HANDSCRIPT,
        "/HandScript findfont 36 scalefont setfont",
        LIB
    ),
    entry!(
        "HangulScript",
        CapabilityKind::Type3Face,
        "Procedural jittered-stroke Hangul face: composes each syllable from ~14 atomic jamo stroke shapes at BuildChar time (Unicode-mode Type 3 -- pscat-only, see docs/dev/FONTS.md). Modern Hangul only (U+AC00-U+D7A3); any other codepoint (ASCII letters, spaces, punctuation) gets a half-width advance and draws nothing -- a dedicated Hangul face, not mixed-script. Call via hg-write/hg-linecount below, not plain show, for correct word-wrapping.",
        &[],
        HANGUL,
        "/HangulScript findfont 48 scalefont setfont",
        LIB
    ),
    // The font is a hand-written row (build.rs rejects @kind: Type3Face); the
    // procedures that use it (tw-setup, tw-set, tw-type, tw-linecount,
    // tw-pageheight) are tagged in lib/typewriter.ps itself.
    entry!(
        "Typewriter",
        CapabilityKind::Type3Face,
        "Types like a real machine: Courier Prime outlines redrawn at every strike with a fixed quirk per key (a machine), a carriage-return offset and baseline drift per line, a hand's variation per strike, and ribbon ink (a woven weave of voids, a feathered edge, clogged counters). Printable ASCII only; charpath gives no outline (a Type 3 face). Set it up with tw-setup, type a whole page with tw-type (wrapping, tabs, spacing, underlines, strikeovers, memo header, page numbers), size a page with tw-linecount and tw-pageheight; `pscat typewrite` types a text file. The same /Machine and /Seed give the same page in pscat and Ghostscript.",
        &[],
        TYPEWRITER,
        "72 700 moveto << /Machine 7 /Seed 3 >> tw-setup (Dear Sir,) show",
        LIB
    ),
    // --- Palettes: artkit's eight moods -----------------------------
    entry!(
        "dusk",
        CapabilityKind::Palette,
        "Twilight: deep indigo through plum to a warm amber glow.",
        &[],
        ARTKIT,
        "/dusk palpick",
        LIB
    ),
    entry!(
        "ember",
        CapabilityKind::Palette,
        "Fire embers: near-black through brick red to bright gold.",
        &[],
        ARTKIT,
        "/ember palpick",
        LIB
    ),
    entry!(
        "tide",
        CapabilityKind::Palette,
        "Ocean shallows: deep teal through sea green to pale foam.",
        &[],
        ARTKIT,
        "/tide palpick",
        LIB
    ),
    entry!(
        "meadow",
        CapabilityKind::Palette,
        "Field and flower: olive through grass green to a rose-pink accent.",
        &[],
        ARTKIT,
        "/meadow palpick",
        LIB
    ),
    entry!(
        "carnival",
        CapabilityKind::Palette,
        "Saturated hue wheel (red/gold/blue/green/violet) — no lightness order.",
        &[],
        ARTKIT,
        "/carnival palpick",
        LIB
    ),
    entry!(
        "parchment",
        CapabilityKind::Palette,
        "Aged paper: cream through tan to a dark sepia ink — runs light to dark.",
        &[],
        ARTKIT,
        "/parchment palpick",
        LIB
    ),
    entry!(
        "nocturne",
        CapabilityKind::Palette,
        "Midnight neon: near-black through electric cyan to hot magenta.",
        &[],
        ARTKIT,
        "/nocturne palpick",
        LIB
    ),
    entry!(
        "stone",
        CapabilityKind::Palette,
        "Neutral greys, charcoal to near-white.",
        &[],
        ARTKIT,
        "/stone palpick",
        LIB
    ),
    // --- Palettes: pagekit's two (Stage/issue #18) ------------------
    entry!(
        "vellum",
        CapabilityKind::Palette,
        "Formal cream, dark-to-light (0 ink / 1 body-dark / 2 body / 3 trim / 4 background).",
        &[],
        PAGEKIT,
        "/vellum palpick",
        LIB
    ),
    entry!(
        "marigold",
        CapabilityKind::Palette,
        "Festive warm, dark-to-light (0 ink / 1 body-dark / 2 body / 3 trim / 4 background).",
        &[],
        PAGEKIT,
        "/marigold palpick",
        LIB
    ),
    // --- Palettes: style packs (Stage 20), dark-to-light, role 0..4 -
    entry!(
        "brass",
        CapabilityKind::Palette,
        "Steampunk brass: dark bronze through warm gold highlight.",
        &[],
        STEAMPUNK,
        "/brass palpick",
        LIB
    ),
    entry!(
        "verdigris",
        CapabilityKind::Palette,
        "Steampunk verdigris: dark oxide green through pale patina.",
        &[],
        STEAMPUNK,
        "/verdigris palpick",
        LIB
    ),
    entry!(
        "boiler",
        CapabilityKind::Palette,
        "Steampunk boiler iron: soot black through rust-orange to steam-white.",
        &[],
        STEAMPUNK,
        "/boiler palpick",
        LIB
    ),
    entry!(
        "acid",
        CapabilityKind::Palette,
        "Psychedelic hot pink/orange/yellow.",
        &[],
        PSYCHEDELIC,
        "/acid palpick",
        LIB
    ),
    entry!(
        "blacklight",
        CapabilityKind::Palette,
        "Psychedelic UV-poster purple/magenta.",
        &[],
        PSYCHEDELIC,
        "/blacklight palpick",
        LIB
    ),
    entry!(
        "sherbet",
        CapabilityKind::Palette,
        "Psychedelic soft pink/peach/cream pastels.",
        &[],
        PSYCHEDELIC,
        "/sherbet palpick",
        LIB
    ),
    entry!(
        "void",
        CapabilityKind::Palette,
        "Sci-fi deep space: near-black through cold blue to ice white.",
        &[],
        SCIFI,
        "/void palpick",
        LIB
    ),
    entry!(
        "hologram",
        CapabilityKind::Palette,
        "Sci-fi cyan hologram: dark teal through bright cyan.",
        &[],
        SCIFI,
        "/hologram palpick",
        LIB
    ),
    entry!(
        "synthwave",
        CapabilityKind::Palette,
        "Sci-fi synthwave: deep purple through hot magenta to warm gold.",
        &[],
        SCIFI,
        "/synthwave palpick",
        LIB
    ),
    entry!(
        "saturday",
        CapabilityKind::Palette,
        "Toon Saturday-morning primaries: red/gold/sky blue.",
        &[],
        TOON,
        "/saturday palpick",
        LIB
    ),
    entry!(
        "latenight",
        CapabilityKind::Palette,
        "Toon muted late-night rerun tones.",
        &[],
        TOON,
        "/latenight palpick",
        LIB
    ),
    entry!(
        "pastelpop",
        CapabilityKind::Palette,
        "Toon soft pastel pink/yellow/mint.",
        &[],
        TOON,
        "/pastelpop palpick",
        LIB
    ),
    // --- Templates: lib/pagekit.ps (issue #18) ----------------------
    entry!(
        "pgcard",
        CapabilityKind::Template,
        "Greeting card front panel: rounded tinted panel, centered title, flowed message, signoff bottom-right.",
        &[
            Param {
                name: "Title",
                description: "Card title, centered",
                default: Some("()")
            },
            Param {
                name: "Body",
                description: "Flowed message body",
                default: Some("()")
            },
            Param {
                name: "Signoff",
                description: "Bottom-right signoff line",
                default: Some("()")
            },
            Param {
                name: "Palette",
                description: "Mood palette name to draw with",
                default: Some("/dusk")
            },
        ],
        PAGEKIT,
        "x y w h << /Title (...) /Body (...) /Signoff (...) >> pgcard  leftover",
        LIB
    ),
    entry!(
        "pgletter",
        CapabilityKind::Template,
        "Plain business/personal letter: header rule, date top-right, salutation, flowed body, reserved signature space.",
        &[
            Param {
                name: "Date",
                description: "Date line, top-right",
                default: Some("()")
            },
            Param {
                name: "Salutation",
                description: "Opening line, top-left",
                default: Some("()")
            },
            Param {
                name: "Body",
                description: "Flowed letter body",
                default: Some("()")
            },
            Param {
                name: "Signoff",
                description: "Closing line above the signature space",
                default: Some("()")
            },
            Param {
                name: "Palette",
                description: "Mood palette name to draw with",
                default: Some("/stone")
            },
        ],
        PAGEKIT,
        "x y w h << /Date (...) /Salutation (...) /Body (...) /Signoff (...) >> pgletter  leftover",
        LIB
    ),
    entry!(
        "pgcertificate",
        CapabilityKind::Template,
        "Formal award: cream background inside a double rule, title, \"this certifies that\" caption, fitted awardee name, flowed citation, presenter/date signature line pair.",
        &[
            Param {
                name: "Title",
                description: "Certificate heading",
                default: Some("(Certificate of Achievement)")
            },
            Param {
                name: "Awardee",
                description: "Recipient name, large and fitted",
                default: Some("()")
            },
            Param {
                name: "Body",
                description: "Flowed citation text",
                default: Some("()")
            },
            Param {
                name: "Presenter",
                description: "Left signature-line label",
                default: Some("()")
            },
            Param {
                name: "Date",
                description: "Right signature-line label",
                default: Some("()")
            },
            Param {
                name: "Palette",
                description: "Mood palette name to draw with",
                default: Some("/vellum")
            },
        ],
        PAGEKIT,
        "x y w h << /Title (...) /Awardee (...) /Body (...) /Presenter (...) /Date (...) >> pgcertificate  leftover",
        LIB
    ),
    entry!(
        "pginvitation",
        CapabilityKind::Template,
        "Event invitation: tinted bordered panel, large event title, centered when/where/host block, flowed RSVP-style body.",
        &[
            Param {
                name: "Title",
                description: "Event title",
                default: Some("()")
            },
            Param {
                name: "When",
                description: "Date/time line",
                default: Some("()")
            },
            Param {
                name: "Where",
                description: "Location line",
                default: Some("()")
            },
            Param {
                name: "Host",
                description: "Host line",
                default: Some("()")
            },
            Param {
                name: "Body",
                description: "Flowed RSVP-style body",
                default: Some("()")
            },
            Param {
                name: "Palette",
                description: "Mood palette name to draw with",
                default: Some("/marigold")
            },
        ],
        PAGEKIT,
        "x y w h << /Title (...) /When (...) /Where (...) /Host (...) /Body (...) >> pginvitation  leftover",
        LIB
    ),
    entry!(
        "pgposter",
        CapabilityKind::Template,
        "Bold single-sheet poster: full-bleed tint, headline sized to fit the width, italic tagline, large flowed body, small footer line.",
        &[
            Param {
                name: "Title",
                description: "Headline, sized to fit the width",
                default: Some("()")
            },
            Param {
                name: "Tagline",
                description: "Italic subhead below the title",
                default: Some("()")
            },
            Param {
                name: "Body",
                description: "Large flowed body text",
                default: Some("()")
            },
            Param {
                name: "Footer",
                description: "Small footer line",
                default: Some("()")
            },
            Param {
                name: "Palette",
                description: "Mood palette name to draw with",
                default: Some("/ember")
            },
        ],
        PAGEKIT,
        "x y w h << /Title (...) /Tagline (...) /Body (...) /Footer (...) >> pgposter  leftover",
        LIB
    ),
    // --- Procedures: lib/artkit.ps, random --------------------------
    entry!(
        "chance",
        CapabilityKind::Procedure,
        "Random integer, seeded by srand.",
        &[],
        ARTKIT,
        "n chance -> int  (0..n-1)",
        LIB
    ),
    entry!(
        "jit",
        CapabilityKind::Procedure,
        "Random jitter, seeded by srand. An integer j gives an integer; a real j gives a real.",
        &[],
        ARTKIT,
        "j jit -> int or real  (-j..j)",
        LIB
    ),
    entry!(
        "frnd",
        CapabilityKind::Procedure,
        "Random real, seeded by srand.",
        &[],
        ARTKIT,
        "frnd -> real  (0..1)",
        LIB
    ),
    entry!(
        "oneof",
        CapabilityKind::Procedure,
        "A random element of an array, seeded by srand.",
        &[],
        ARTKIT,
        "arr oneof -> elem",
        LIB
    ),
    // --- Procedures: color -------------------------------------------
    entry!(
        "mix3",
        CapabilityKind::Procedure,
        "Linear interpolation between two [r g b] colors.",
        &[],
        ARTKIT,
        "[rgb] [rgb] t mix3 -> r g b",
        LIB
    ),
    entry!(
        "shade",
        CapabilityKind::Procedure,
        "Darkens (k<1) or lifts toward white (k>1) an [r g b] color.",
        &[],
        ARTKIT,
        "[rgb] k shade -> r g b",
        LIB
    ),
    entry!(
        "pal",
        CapabilityKind::Procedure,
        "The five-color array for a named mood palette.",
        &[],
        ARTKIT,
        "/name pal -> array",
        LIB
    ),
    entry!(
        "palpick",
        CapabilityKind::Procedure,
        "One random color from a named mood palette.",
        &[],
        ARTKIT,
        "/name palpick -> r g b",
        LIB
    ),
    // --- Procedures: turtle -------------------------------------------
    entry!(
        "thome",
        CapabilityKind::Procedure,
        "Sets the turtle's pose and movetos there.",
        &[],
        ARTKIT,
        "x y heading thome -",
        LIB
    ),
    entry!(
        "fd",
        CapabilityKind::Procedure,
        "Moves the turtle forward, drawing into the current path.",
        &[],
        ARTKIT,
        "dist fd -",
        LIB
    ),
    entry!(
        "hop",
        CapabilityKind::Procedure,
        "Moves the turtle forward, pen up.",
        &[],
        ARTKIT,
        "dist hop -",
        LIB
    ),
    entry!(
        "tl",
        CapabilityKind::Procedure,
        "Turns the turtle left, in degrees.",
        &[],
        ARTKIT,
        "ang tl -",
        LIB
    ),
    entry!(
        "tr",
        CapabilityKind::Procedure,
        "Turns the turtle right, in degrees.",
        &[],
        ARTKIT,
        "ang tr -",
        LIB
    ),
    entry!(
        "tpush",
        CapabilityKind::Procedure,
        "Saves the turtle's pose (depth 64).",
        &[],
        ARTKIT,
        "tpush -",
        LIB
    ),
    entry!(
        "tpop",
        CapabilityKind::Procedure,
        "Restores the turtle's pose.",
        &[],
        ARTKIT,
        "tpop -",
        LIB
    ),
    // --- Procedures: L-systems -----------------------------------------
    entry!(
        "lsys",
        CapabilityKind::Procedure,
        "Expands an L-system axiom under a rule dict to a given depth.",
        &[],
        ARTKIT,
        "(axiom) rules depth lsys -> (expanded)",
        LIB
    ),
    entry!(
        "ldraw",
        CapabilityKind::Procedure,
        "Drives the turtle along an expanded L-system string (F draw, f hop, +/- turn, []  push/pop). Needs a prior thome (fd's first lineto has no current point otherwise).",
        &[],
        ARTKIT,
        "x y heading thome  (str) step angle ldraw -",
        LIB
    ),
    // --- Procedures: brushes -------------------------------------------
    entry!(
        "alongpath",
        CapabilityKind::Procedure,
        "Stamps a proc at even arc-length stops along the current path (charpath text included).",
        &[],
        ARTKIT,
        "pitch proc alongpath -",
        LIB
    ),
    entry!(
        "walkpath",
        CapabilityKind::Procedure,
        "Centerline path sampler: like alongpath, but also hands the proc normalized progress, spacing, and start/end flags per stop -- the foundation for pressure-ribbon and other painterly brushes.",
        &[],
        ARTKIT,
        "pitch proc walkpath -",
        LIB
    ),
    entry!(
        "pathtext",
        CapabilityKind::Procedure,
        "Sets a string along the current path, glyph by glyph, rotated to the tangent.",
        &[],
        ARTKIT,
        "(string) pathtext -",
        LIB
    ),
    entry!(
        "ctext",
        CapabilityKind::Procedure,
        "Sets text along a circle starting at a given angle.",
        &[],
        ARTKIT,
        "cx cy r ang (str) ctext -",
        LIB
    ),
    entry!(
        "ctextctr",
        CapabilityKind::Procedure,
        "Centers text at the top of a circle (ctext's common case).",
        &[],
        ARTKIT,
        "cx cy r (str) ctextctr -",
        LIB
    ),
    // --- Procedures: shapes ----------------------------------------------
    entry!(
        "ngon",
        CapabilityKind::Procedure,
        "Appends a regular n-gon to the current path.",
        &[],
        ARTKIT,
        "cx cy r n ngon -",
        LIB
    ),
    entry!(
        "star",
        CapabilityKind::Procedure,
        "Appends an n-pointed star to the current path.",
        &[],
        ARTKIT,
        "cx cy r1 r2 n star -",
        LIB
    ),
    entry!(
        "rrect",
        CapabilityKind::Procedure,
        "Appends a rounded rectangle to the current path.",
        &[],
        ARTKIT,
        "x y w h r rrect -",
        LIB
    ),
    entry!(
        "ellipse",
        CapabilityKind::Procedure,
        "Appends a closed counterclockwise ellipse (a new subpath) to the current path; the CTM is left as it was, so the path survives.",
        &[],
        ARTKIT,
        "cx cy rx ry ellipse -",
        LIB
    ),
    entry!(
        "ellipsen",
        CapabilityKind::Procedure,
        "Appends a closed clockwise ellipse, the reversed winding for cutouts and rings (as arcn is to arc).",
        &[],
        ARTKIT,
        "cx cy rx ry ellipsen -",
        LIB
    ),
    entry!(
        "ellipsearc",
        CapabilityKind::Procedure,
        "Appends a counterclockwise elliptical arc from parametric angle a1 to a2 (degrees), as arc does.",
        &[],
        ARTKIT,
        "cx cy rx ry a1 a2 ellipsearc -",
        LIB
    ),
    entry!(
        "ellipsearcn",
        CapabilityKind::Procedure,
        "Appends a clockwise elliptical arc from parametric angle a1 to a2 (degrees), as arcn does.",
        &[],
        ARTKIT,
        "cx cy rx ry a1 a2 ellipsearcn -",
        LIB
    ),
    entry!(
        "ellipserot",
        CapabilityKind::Procedure,
        "ellipse tilted by rot degrees counterclockwise about its center.",
        &[],
        ARTKIT,
        "cx cy rx ry rot ellipserot -",
        LIB
    ),
    entry!(
        "ellipsenrot",
        CapabilityKind::Procedure,
        "ellipsen tilted by rot degrees counterclockwise about its center.",
        &[],
        ARTKIT,
        "cx cy rx ry rot ellipsenrot -",
        LIB
    ),
    entry!(
        "ellipsearcrot",
        CapabilityKind::Procedure,
        "ellipsearc tilted by rot degrees counterclockwise about its center.",
        &[],
        ARTKIT,
        "cx cy rx ry a1 a2 rot ellipsearcrot -",
        LIB
    ),
    entry!(
        "ellipsearcnrot",
        CapabilityKind::Procedure,
        "ellipsearcn tilted by rot degrees counterclockwise about its center.",
        &[],
        ARTKIT,
        "cx cy rx ry a1 a2 rot ellipsearcnrot -",
        LIB
    ),
    // --- Procedures: text --------------------------------------------------
    entry!(
        "showctr",
        CapabilityKind::Procedure,
        "Shows a string horizontally centered at a point.",
        &[],
        ARTKIT,
        "(s) cx y showctr -",
        LIB
    ),
    entry!(
        "fitfont",
        CapabilityKind::Procedure,
        "Scales currentfont so a string fits a target width (consumes the string).",
        &[],
        ARTKIT,
        "(s) targetwidth fitfont -",
        LIB
    ),
    // --- Procedures: paragraph / flowing text -------------------------
    entry!(
        "tfwrap",
        CapabilityKind::Procedure,
        "Greedy word-wraps a string to a target width under the current font.",
        &[],
        ARTKIT,
        "(str) width tfwrap -> ARRAY",
        LIB
    ),
    entry!(
        "tfflow",
        CapabilityKind::Procedure,
        "General paragraph-flow engine: wraps and draws against a boundsproc ({y -> x0 x1}) until exhausted or out of vertical room.",
        &[],
        ARTKIT,
        "boundsproc y0 ybot leading just (str) tfflow  (leftover) -",
        LIB
    ),
    entry!(
        "tfblock",
        CapabilityKind::Procedure,
        "tfflow's common case: flows a string into a fixed rectangle.",
        &[],
        ARTKIT,
        "x y w h leading just (str) tfblock  (leftover) -",
        LIB
    ),
    entry!(
        "tfcols",
        CapabilityKind::Procedure,
        "Flows a string into multiple columns, carrying leftover from one into the next.",
        &[],
        ARTKIT,
        "x0 y0 colw gap h ncols leading just (str) tfcols  (leftover) -",
        LIB
    ),
    // --- Procedures: layout --------------------------------------------
    entry!(
        "grid",
        CapabilityKind::Procedure,
        "Calls a proc once per cell of a rows x cols grid, with that cell's x y w h.",
        &[],
        ARTKIT,
        "x y w h cols rows {x y w h ...} grid -",
        LIB
    ),
    // --- Procedures: scatter -----------------------------------------------
    entry!(
        "screct",
        CapabilityKind::Procedure,
        "A rectangular region, for scatter to place marks in.",
        &[],
        ARTKIT,
        "x y w h screct -> region",
        LIB
    ),
    entry!(
        "scpath",
        CapabilityKind::Procedure,
        "The current path as a region — flattened and implicitly closed, the way fill sees it. `clippath scpath` captures the clip region instead.",
        &[],
        ARTKIT,
        "newpath ... scpath -> region",
        LIB
    ),
    entry!(
        "scin",
        CapabilityKind::Procedure,
        "Whether a point is inside a region, under the nonzero winding rule (or even-odd, if the region's /Rule says so).",
        &[],
        ARTKIT,
        "x y region scin -> bool",
        LIB
    ),
    entry!(
        "scplaced",
        CapabilityKind::Procedure,
        "How many marks the last scatter actually placed — read after the call, or during /Mark as the 1-based index of the mark being drawn.",
        &[],
        ARTKIT,
        "scplaced -> int",
        LIB
    ),
    entry!(
        "scarea",
        CapabilityKind::Procedure,
        "A region's area: exactly w*h for a rectangle, and for a captured path the area its own /Rule accepts, measured by scanline integration (a stored /Area wins, if one is put there).",
        &[],
        ARTKIT,
        "region scarea -> num",
        LIB
    ),
    entry!(
        "scatter",
        CapabilityKind::Procedure,
        "Places a caller-supplied mark repeatedly across a region — the area-shaped counterpart to alongpath. Fixed-count or density-based, optionally weighted by a caller procedure, with seeded scale and rotation variation and exact minimum spacing. Leaves the number actually placed in `scplaced`.",
        &[
            Param {
                name: "Mark",
                description: "The mark: called as `x y scale angle` per placed mark, and must consume all four",
                default: None
            },
            Param {
                name: "Count",
                description: "How many marks to place; mutually exclusive with /Density",
                default: Some("120")
            },
            Param {
                name: "Density",
                description: "Marks per square unit, resolved against the region's own area",
                default: None
            },
            Param {
                name: "MinSpacing",
                description: "Minimum center-to-center distance between placed marks, enforced by rejection",
                default: Some("0")
            },
            Param {
                name: "Weight",
                description: "Acceptance weight procedure, `x y -> w` in 0..1 — a density field, a falloff, anything computable",
                default: None
            },
            Param {
                name: "Scale",
                description: "[lo hi] scale multiplier range handed to the mark",
                default: Some("[1 1]")
            },
            Param {
                name: "Rotate",
                description: "[lo hi] rotation range in degrees handed to the mark",
                default: Some("[0 0]")
            },
            Param {
                name: "Seed",
                description: "Seeds placement with `srand` and restores the caller's random stream afterwards",
                default: None
            },
            Param {
                name: "Tries",
                description: "Candidate attempts per requested mark, 1..100",
                default: Some("20")
            },
            Param {
                name: "Budget",
                description: "Hard deposit budget, 0..200000; a resolved count above it is rejected before anything is drawn",
                default: Some("20000")
            },
        ],
        ARTKIT,
        "0 0 200 200 screct << /Count 150 /Seed 3 /MinSpacing 8 /Mark { pop pop newpath 2 0 360 arc fill } >> scatter",
        LIB
    ),
    // --- Procedures: tiling ------------------------------------------------
    entry!(
        "lattice",
        CapabilityKind::Procedure,
        "Walks a 2D point lattice from two basis vectors, calling a proc at each point.",
        &[],
        ARTKIT,
        "x0 y0 v1x v1y v2x v2y n1 n2 {x y ...} lattice -",
        LIB
    ),
    entry!(
        "hex",
        CapabilityKind::Procedure,
        "Appends a pointy-top regular hexagon to the current path.",
        &[],
        ARTKIT,
        "cx cy r hex -",
        LIB
    ),
    entry!(
        "tri",
        CapabilityKind::Procedure,
        "Appends an equilateral triangle to the current path.",
        &[],
        ARTKIT,
        "cx cy s up tri -",
        LIB
    ),
    entry!(
        "hexgrid",
        CapabilityKind::Procedure,
        "The hexagonal tessellation, built on lattice.",
        &[],
        ARTKIT,
        "x y w h cols rows {...} hexgrid -",
        LIB
    ),
    entry!(
        "trigrid",
        CapabilityKind::Procedure,
        "The triangular tessellation, built on lattice.",
        &[],
        ARTKIT,
        "x y w h cols rows {...} trigrid -",
        LIB
    ),
    entry!(
        "truchet",
        CapabilityKind::Procedure,
        "Walks a square grid like grid, rotating each cell a random quarter-turn first — one motif reads as a flowing maze.",
        &[],
        ARTKIT,
        "x y w h cols rows {...} truchet -",
        LIB
    ),
    // --- Procedures: fractals ------------------------------------------
    entry!(
        "edgefractal",
        CapabilityKind::Procedure,
        "Koch-style edge replacement, any turn-delta generator, drawn via rlineto.",
        &[],
        ARTKIT,
        "len angle turns scale depth edgefractal -",
        LIB
    ),
    entry!(
        "edgepoly",
        CapabilityKind::Procedure,
        "Walks edgefractal around a closed polygon (vertices clockwise).",
        &[],
        ARTKIT,
        "[verts] turns scale depth edgepoly -",
        LIB
    ),
    entry!(
        "fgen",
        CapabilityKind::Procedure,
        "Retrieves a named fractal-generator preset (/koch, /quadkoch) from FractalGens.",
        &[],
        ARTKIT,
        "/name fgen -> turns scale",
        LIB
    ),
    entry!(
        "gasket",
        CapabilityKind::Procedure,
        "Sierpinski-style triangle area subdivision, iterative (a stack array, not recursion).",
        &[],
        ARTKIT,
        "x1 y1 x2 y2 x3 y3 depth {proc} gasket -",
        LIB
    ),
    entry!(
        "carpet",
        CapabilityKind::Procedure,
        "Sierpinski-style square area subdivision, iterative.",
        &[],
        ARTKIT,
        "x y w h depth {proc} carpet -",
        LIB
    ),
    // --- Procedures: hyperbolic geometry (Poincare disk) ----------------
    entry!(
        "hpoint",
        CapabilityKind::Procedure,
        "Maps a logical unit-disk point to device space.",
        &[],
        ARTKIT,
        "cx cy r x y hpoint -> dx dy",
        LIB
    ),
    entry!(
        "hpolar",
        CapabilityKind::Procedure,
        "Hyperbolic radius + angle to logical Poincare-disk coordinates.",
        &[],
        ARTKIT,
        "hrad theta hpolar -> x y",
        LIB
    ),
    entry!(
        "horthocircle",
        CapabilityKind::Procedure,
        "The geodesic (orthogonal circle, or a diameter line) through two logical points.",
        &[],
        ARTKIT,
        "x1 y1 x2 y2 horthocircle -> a b r isline",
        LIB
    ),
    entry!(
        "hgeo",
        CapabilityKind::Procedure,
        "Appends one hyperbolic geodesic segment between two logical points to the current path.",
        &[],
        ARTKIT,
        "cx cy r x1 y1 x2 y2 hgeo -",
        LIB
    ),
    entry!(
        "hpoly",
        CapabilityKind::Procedure,
        "Appends a closed polygon of geodesic edges to the current path.",
        &[],
        ARTKIT,
        "cx cy r [v0x v0y v1x v1y ...] hpoly -",
        LIB
    ),
    entry!(
        "hreflect",
        CapabilityKind::Procedure,
        "Reflects a logical point across a geodesic (from horthocircle's result).",
        &[],
        ARTKIT,
        "a b r isline x y hreflect -> x' y'",
        LIB
    ),
    entry!(
        "httile",
        CapabilityKind::Procedure,
        "Breadth-first-reflection generator for regular {p,q} hyperbolic tessellations.",
        &[],
        ARTKIT,
        "cx cy r p q depth {gen proc} httile -",
        LIB
    ),
    // --- Procedures: noise / flow fields ---------------------------------
    entry!(
        "noiseinit",
        CapabilityKind::Procedure,
        "Builds the gradient-noise permutation table for the current srand seed. Call once per srand, before noise2.",
        &[],
        ARTKIT,
        "noiseinit -",
        LIB
    ),
    entry!(
        "noise2",
        CapabilityKind::Procedure,
        "2D coherent (Perlin-style) gradient noise, continuous, 0 at integer lattice points. Needs a prior noiseinit (reads its permutation table).",
        &[],
        ARTKIT,
        "noiseinit  x y noise2 -> n  (~[-0.66, 0.66])",
        LIB
    ),
    entry!(
        "curl2",
        CapabilityKind::Procedure,
        "Turns a scalar field proc into a unit flow vector via its normalized perpendicular gradient.",
        &[],
        ARTKIT,
        "x y eps {x y -> n} curl2 -> dx dy",
        LIB
    ),
    entry!(
        "advect",
        CapabilityKind::Procedure,
        "Traces a particle through a flow field proc as lineto's (stops early on a 0 0 field).",
        &[],
        ARTKIT,
        "x y n stepsize {x y -> dx dy} advect -",
        LIB
    ),
    // --- Procedures: gradients (axial/radial shading fills) --------------
    entry!(
        "gradfn",
        CapabilityKind::Procedure,
        "Builds a PLRM FunctionType 3 (stitching) function from a plain [[r g b] ...] color ramp.",
        &[],
        ARTKIT,
        "[[r g b] ...] gradfn -> functiondict",
        LIB
    ),
    entry!(
        "axialsh",
        CapabilityKind::Procedure,
        "Builds an axial (linear) gradient shading dict.",
        &[],
        ARTKIT,
        "x0 y0 x1 y1 [[r g b] ...] axialsh -> shadingdict",
        LIB
    ),
    entry!(
        "radialsh",
        CapabilityKind::Procedure,
        "Builds a radial gradient shading dict.",
        &[],
        ARTKIT,
        "x0 y0 r0 x1 y1 r1 [[r g b] ...] radialsh -> shadingdict",
        LIB
    ),
    entry!(
        "gradfill",
        CapabilityKind::Procedure,
        "Clips to the current path and shfills a shading dict built by axialsh/radialsh.",
        &[],
        ARTKIT,
        "shadingdict gradfill -",
        LIB
    ),
    // --- Procedures: steampunk style pack (Stage 20) --------------------
    entry!(
        "gear",
        CapabilityKind::Procedure,
        "Toothed wheel with a bored hub (fill or clip it).",
        &[],
        STEAMPUNK,
        "cx cy r n gear -",
        LIB
    ),
    entry!(
        "rivet",
        CapabilityKind::Procedure,
        "A domed rivet: rim plus highlight, drawn with the /spmetal palette.",
        &[],
        STEAMPUNK,
        "cx cy r rivet -",
        LIB
    ),
    entry!(
        "pipe",
        CapabilityKind::Procedure,
        "A flanged pipe run between two points, drawn with the /spmetal palette.",
        &[],
        STEAMPUNK,
        "x1 y1 x2 y2 w pipe -",
        LIB
    ),
    entry!(
        "gauge",
        CapabilityKind::Procedure,
        "A pressure-gauge dial face with a needle at a 0..1 fraction, drawn with the /spmetal palette.",
        &[],
        STEAMPUNK,
        "cx cy r frac gauge -",
        LIB
    ),
    entry!(
        "plateframe",
        CapabilityKind::Procedure,
        "A riveted boilerplate border at a given rivet pitch, drawn with the /spmetal palette.",
        &[],
        STEAMPUNK,
        "x y w h pitch plateframe -",
        LIB
    ),
    entry!(
        "spmetal",
        CapabilityKind::Dial,
        "The palette name steampunk's painted stamps draw with.",
        &[],
        STEAMPUNK,
        "/spmetal /verdigris def   (default /brass)",
        LIB
    ),
    // --- Procedures: psychedelic style pack -------------------------------
    entry!(
        "rainbow",
        CapabilityKind::Procedure,
        "Sets the current color from a hue (0..1, full saturation/value).",
        &[],
        PSYCHEDELIC,
        "t rainbow -",
        LIB
    ),
    entry!(
        "rays",
        CapabilityKind::Procedure,
        "Appends an n-wedge filled sunburst to the current path.",
        &[],
        PSYCHEDELIC,
        "cx cy r n rays -",
        LIB
    ),
    entry!(
        "blob",
        CapabilityKind::Procedure,
        "Appends a wobble-edged circle to the current path — nest and cycle colors for a liquid-ring look.",
        &[],
        PSYCHEDELIC,
        "cx cy r amp lobes blob -",
        LIB
    ),
    entry!(
        "spiral",
        CapabilityKind::Procedure,
        "Appends an Archimedean spiral to the current path.",
        &[],
        PSYCHEDELIC,
        "cx cy rmax turns spiral -",
        LIB
    ),
    entry!(
        "wavy",
        CapabilityKind::Procedure,
        "Appends a sine-displaced line between two points to the current path.",
        &[],
        PSYCHEDELIC,
        "x1 y1 x2 y2 amp waves wavy -",
        LIB
    ),
    entry!(
        "kaleido",
        CapabilityKind::Procedure,
        "Runs a proc n times, in user space, swung i*360/n about a center each time.",
        &[],
        PSYCHEDELIC,
        "cx cy n {proc} kaleido -",
        LIB
    ),
    // --- Procedures: scifi style pack --------------------------------------
    entry!(
        "glowstroke",
        CapabilityKind::Procedure,
        "Strokes the current path three times (halo, mid, bright core) — dark grounds only, consumes the path.",
        &[],
        SCIFI,
        "[r g b] w glowstroke -",
        LIB
    ),
    entry!(
        "starfield",
        CapabilityKind::Procedure,
        "Scatters n stars (a few sparkling) across a rectangle.",
        &[],
        SCIFI,
        "x y w h n starfield -",
        LIB
    ),
    entry!(
        "planet",
        CapabilityKind::Procedure,
        "A banded disc with a terminator shadow and rim, drawn with the /sfworld palette.",
        &[],
        SCIFI,
        "cx cy r planet -",
        LIB
    ),
    entry!(
        "planetring",
        CapabilityKind::Procedure,
        "Two elliptical ring strokes around a planet, at a given tilt.",
        &[],
        SCIFI,
        "cx cy r tilt planetring -",
        LIB
    ),
    entry!(
        "hudcorners",
        CapabilityKind::Procedure,
        "Appends four cockpit-HUD corner brackets to the current path (stroke it).",
        &[],
        SCIFI,
        "x y w h len hudcorners -",
        LIB
    ),
    entry!(
        "reticle",
        CapabilityKind::Procedure,
        "Appends a ring plus tick marks and a gapped crosshair to the current path.",
        &[],
        SCIFI,
        "cx cy r reticle -",
        LIB
    ),
    entry!(
        "hexfield",
        CapabilityKind::Procedure,
        "Appends a honeycomb of side-s hexes filling a rectangle to the current path.",
        &[],
        SCIFI,
        "x y w h s hexfield -",
        LIB
    ),
    entry!(
        "gridfloor",
        CapabilityKind::Procedure,
        "Appends a synthwave perspective floor (rays to a vanishing point, bunching horizontals) to the current path — glowstroke it.",
        &[],
        SCIFI,
        "x y w h nv nh gridfloor -",
        LIB
    ),
    entry!(
        "sfworld",
        CapabilityKind::Dial,
        "The palette name the painted planet draws with.",
        &[],
        SCIFI,
        "/sfworld /hologram def   (default /void)",
        LIB
    ),
    // --- Procedures: toon style pack ----------------------------------
    entry!(
        "celfill",
        CapabilityKind::Procedure,
        "Flat-fills the current path and adds a fat ink outline at a given width — the foundation everything else in this pack is built on.",
        &[],
        TOON,
        "[r g b] w celfill -",
        LIB
    ),
    entry!(
        "bubble",
        CapabilityKind::Procedure,
        "A speech bubble with the tail apex at a given point.",
        &[],
        TOON,
        "x y w h r tx ty bubble -",
        LIB
    ),
    entry!(
        "speedlines",
        CapabilityKind::Procedure,
        "Ink action lines in an angular sweep.",
        &[],
        TOON,
        "cx cy r1 r2 n a0 a1 speedlines -",
        LIB
    ),
    entry!(
        "dotfill",
        CapabilityKind::Procedure,
        "Halftone dots (current color) clipped to the current path — the path survives.",
        &[],
        TOON,
        "pitch r dotfill -",
        LIB
    ),
    entry!(
        "eye",
        CapabilityKind::Procedure,
        "A cartoon eyeball looking toward a given angle.",
        &[],
        TOON,
        "cx cy r ang eye -",
        LIB
    ),
    entry!(
        "burst",
        CapabilityKind::Procedure,
        "Appends a jagged POW-style star to the current path (celfill it).",
        &[],
        TOON,
        "cx cy r1 r2 n burst -",
        LIB
    ),
    entry!(
        "dripbox",
        CapabilityKind::Procedure,
        "Appends a rectangle whose bottom edge melts into n round-tipped drips (celfill it, put a title in it).",
        &[],
        TOON,
        "x y w h n dripbox -",
        LIB
    ),
    entry!(
        "tnink",
        CapabilityKind::Dial,
        "The outline color celfill and friends ink with.",
        &[],
        TOON,
        "/tnink [0.20 0.12 0.30] def   (default near-black)",
        LIB
    ),
    // --- Procedures: lib/handscript.ps (Stage 13) -----------------------
    // Unlike everything above, these take one options dict with named,
    // defaulted keys -- genuinely Param-shaped, same as a page
    // template's content dict -- so parameters is populated for real.
    entry!(
        "hs-write",
        CapabilityKind::Procedure,
        "Draws HandScript text, word-wrapped to the column, top-down from the first baseline. Caller does showpage.",
        &[
            Param {
                name: "Text",
                description: "The note to write (lowercase; the font has no caps)",
                default: None
            },
            Param {
                name: "Size",
                description: "Font size, points",
                default: Some("36")
            },
            Param {
                name: "Width",
                description: "Page width the caller will render at, points",
                default: Some("612")
            },
            Param {
                name: "Height",
                description: "Page height the caller will render at, points",
                default: Some("792")
            },
            Param {
                name: "Margin",
                description: "Page margin, points",
                default: Some("54")
            },
            Param {
                name: "Leading",
                description: "Baseline spacing, multiple of Size",
                default: Some("1.5")
            },
            Param {
                name: "Jitter",
                description: "Ink wobble, glyph units (1000/em)",
                default: Some("16")
            },
            Param {
                name: "Pen",
                description: "Stroke width, glyph units",
                default: Some("22")
            },
            Param {
                name: "Ink",
                description: "RGB 0..1",
                default: Some("[0.13 0.14 0.34]")
            },
            Param {
                name: "Paper",
                description: "/plain or /ruled",
                default: Some("/plain")
            },
            Param {
                name: "Seed",
                description: "rand seed; same seed, same page",
                default: Some("1985")
            },
            Param {
                name: "StartWobble",
                description: "Random per-line indent, points",
                default: Some("10")
            },
        ],
        HANDSCRIPT,
        "opts hs-write -",
        LIB
    ),
    entry!(
        "hs-linecount",
        CapabilityKind::Procedure,
        "Pushes the number of lines the same options dict would wrap to under hs-write, drawing nothing -- run headlessly first to auto-size Height.",
        &[
            Param {
                name: "Text",
                description: "The note to write (lowercase; the font has no caps)",
                default: None
            },
            Param {
                name: "Size",
                description: "Font size, points",
                default: Some("36")
            },
            Param {
                name: "Width",
                description: "Page width the caller will render at, points",
                default: Some("612")
            },
            Param {
                name: "Height",
                description: "Page height the caller will render at, points",
                default: Some("792")
            },
            Param {
                name: "Margin",
                description: "Page margin, points",
                default: Some("54")
            },
            Param {
                name: "Leading",
                description: "Baseline spacing, multiple of Size",
                default: Some("1.5")
            },
            Param {
                name: "Jitter",
                description: "Ink wobble, glyph units (1000/em)",
                default: Some("16")
            },
            Param {
                name: "Pen",
                description: "Stroke width, glyph units",
                default: Some("22")
            },
            Param {
                name: "Ink",
                description: "RGB 0..1",
                default: Some("[0.13 0.14 0.34]")
            },
            Param {
                name: "Paper",
                description: "/plain or /ruled",
                default: Some("/plain")
            },
            Param {
                name: "Seed",
                description: "rand seed; same seed, same page",
                default: Some("1985")
            },
            Param {
                name: "StartWobble",
                description: "Random per-line indent, points",
                default: Some("10")
            },
        ],
        HANDSCRIPT,
        "opts hs-linecount -> n",
        LIB
    ),
    // --- Procedures: lib/hangul.ps (issue #6) ----------------------------
    entry!(
        "hg-write",
        CapabilityKind::Procedure,
        "Draws HangulScript text, word-wrapped to the column, top-down from the first baseline. Only modern Hangul syllables render; any ASCII/space/punctuation mixed in advances the cursor but draws nothing (see HangulScript's own description).",
        &[
            Param {
                name: "Text",
                description: "UTF-8 text; only Hangul syllables (U+AC00-U+D7A3) render -- ASCII/spaces/punctuation advance but stay invisible",
                default: None
            },
            Param {
                name: "Size",
                description: "Font size, points",
                default: Some("48")
            },
            Param {
                name: "Width",
                description: "Page width the caller will render at, points",
                default: Some("612")
            },
            Param {
                name: "Height",
                description: "Page height the caller will render at, points",
                default: Some("792")
            },
            Param {
                name: "Margin",
                description: "Page margin, points",
                default: Some("54")
            },
            Param {
                name: "Leading",
                description: "Baseline spacing, multiple of Size",
                default: Some("1.5")
            },
            Param {
                name: "Jitter",
                description: "Ink wobble, glyph units (1000/em)",
                default: Some("12")
            },
            Param {
                name: "Pen",
                description: "Stroke width, glyph units",
                default: Some("24")
            },
            Param {
                name: "Ink",
                description: "RGB 0..1",
                default: Some("[0.1 0.1 0.1]")
            },
            Param {
                name: "Seed",
                description: "rand seed; same seed, same page",
                default: Some("1985")
            },
        ],
        HANGUL,
        "opts hg-write -",
        LIB
    ),
    entry!(
        "hg-linecount",
        CapabilityKind::Procedure,
        "Pushes the line count the same options dict would wrap to under hg-write, drawing nothing.",
        &[
            Param {
                name: "Text",
                description: "UTF-8 text; only Hangul syllables (U+AC00-U+D7A3) render under hg-write -- ASCII/spaces/punctuation advance but stay invisible",
                default: None
            },
            Param {
                name: "Size",
                description: "Font size, points",
                default: Some("48")
            },
            Param {
                name: "Width",
                description: "Page width the caller will render at, points",
                default: Some("612")
            },
            Param {
                name: "Height",
                description: "Page height the caller will render at, points",
                default: Some("792")
            },
            Param {
                name: "Margin",
                description: "Page margin, points",
                default: Some("54")
            },
            Param {
                name: "Leading",
                description: "Baseline spacing, multiple of Size",
                default: Some("1.5")
            },
            Param {
                name: "Jitter",
                description: "Ink wobble, glyph units (1000/em)",
                default: Some("12")
            },
            Param {
                name: "Pen",
                description: "Stroke width, glyph units",
                default: Some("24")
            },
            Param {
                name: "Ink",
                description: "RGB 0..1",
                default: Some("[0.1 0.1 0.1]")
            },
            Param {
                name: "Seed",
                description: "rand seed; same seed, same page",
                default: Some("1985")
            },
        ],
        HANGUL,
        "opts hg-linecount -> n",
        LIB
    ),
];

/// The Type 3 faces a program gets by running a `lib/` file first, as
/// (name, `run` line) pairs, for `pscat fonts list` (#1426). They stay out
/// of `--fonts`, which lists what `findfont` reaches with nothing loaded.
/// `build.rs` takes no `@kind: Type3Face`, so every face is in `ENTRIES`.
pub fn type3_faces() -> Vec<(&'static str, String)> {
    ENTRIES
        .iter()
        .filter(|e| e.kind == CapabilityKind::Type3Face)
        .map(|e| (e.name, load_sequence(e.kind, e.source)))
        .collect()
}

/// Builds the full catalog: `ENTRIES` (hand-maintained, unmigrated
/// files) plus `GENERATED_ENTRIES` (`build.rs`-parsed from `% @...`
/// tags in migrated files, e.g. `lib/paintkit.ps`, issue #94) plus
/// every font `findfont` can currently reach (from
/// [`font::catalog_entries`], so this can't disagree with
/// `--fonts`/`resolve` about what's installed).
pub fn catalog() -> Vec<Capability> {
    let mut caps: Vec<Capability> = ENTRIES.iter().map(Entry::to_capability).collect();
    caps.extend(GENERATED_ENTRIES.iter().map(GeneratedEntry::to_capability));
    for f in font::catalog_entries() {
        let (description, availability) = match f.origin {
            font::FontOrigin::Builtin => (
                "Bundled standard-35 face; resolves identically everywhere, wasm included."
                    .to_string(),
                "builtin",
            ),
            font::FontOrigin::Catalog => (
                "Font-catalog face, loaded from fonts/catalog/ at findfont time.".to_string(),
                "catalog (desktop/bundle only; absent on wasm or an incomplete install)",
            ),
            font::FontOrigin::Alias => {
                let target = f.alias_target.as_deref().unwrap_or("?");
                if font::is_embedded_stem(target) {
                    (
                        format!("findfont alias for the bundled standard-35 face {target}."),
                        "builtin",
                    )
                } else {
                    (
                        format!("findfont alias for the catalog face {target}."),
                        "catalog (desktop/bundle only; absent on wasm or an incomplete install)",
                    )
                }
            }
        };
        caps.push(Capability {
            name: f.name,
            kind: CapabilityKind::Font,
            description,
            parameters: Vec::new(),
            source: "fonts/".to_string(),
            load: String::new(),
            example: "/Name findfont 24 scalefont setfont".to_string(),
            availability: availability.to_string(),
        });
    }
    caps
}

/// A short, deterministic fingerprint of exactly which capabilities
/// are available (name/kind/availability triples — not their prose,
/// which can change without anything actually becoming reachable or
/// unreachable). `pscat_version` alone under-signals drift for the one
/// section built from the filesystem: a font catalog can gain or lose
/// files (a different `PSCAT_ROOT`, or an install updated in place)
/// without the binary's own version changing at all (a cross-model
/// review finding, PR #74). Callers should treat `pscat_version` as a
/// change **or** `catalog_signature` as a change as the re-fetch
/// signal — either one moving means something did.
fn catalog_signature(caps: &[Capability]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for c in caps {
        c.name.hash(&mut hasher);
        c.kind.as_str().hash(&mut hasher);
        c.availability.hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

/// The full catalog as one JSON payload: `pscat_version` and
/// `catalog_signature` (drift detection — see `catalog_signature`)
/// plus the deterministically name-then-kind-sorted capability list
/// (so two dumps of the same release/install diff cleanly regardless
/// of hashmap/readdir iteration order upstream).
pub fn payload_json() -> Value {
    let mut caps = catalog();
    caps.sort_by(|a, b| (&a.name, a.kind.as_str()).cmp(&(&b.name, b.kind.as_str())));
    json!({
        "pscat_version": env!("CARGO_PKG_VERSION"),
        "catalog_signature": catalog_signature(&caps),
        // Installed font packs and whether they are the pinned release
        // (reproducible) or user-selected (issue #599).
        "font_packs": crate::fontpacks::status_json(),
        "capabilities": caps.iter().map(Capability::to_json).collect::<Vec<_>>(),
    })
}

/// [`payload_json`] narrowed by `filter` (#1079). An inactive filter gives
/// exactly `payload_json()`. Otherwise `capabilities` holds only the
/// matching entries (`brief` ones if asked) and the payload gains
/// `matched` and `total` (entries in the whole catalog), plus
/// `unmatched_names` for each requested name nothing carries. The
/// `catalog_signature` is still the whole catalog's, so a client can tell
/// a narrowed answer from a changed catalog.
///
/// # Errors
///
/// An unknown `kind`: the message lists the valid ones.
pub fn payload_json_filtered(filter: &CapabilityFilter) -> Result<Value, String> {
    if let Some(kind) = filter.kind.as_deref()
        && !CapabilityKind::ALL.iter().any(|k| k.as_str() == kind)
    {
        let valid: Vec<&str> = CapabilityKind::ALL.iter().map(|k| k.as_str()).collect();
        return Err(format!(
            "unknown capability kind {kind:?} (expected one of: {})",
            valid.join(", ")
        ));
    }
    if !filter.is_active() {
        return Ok(payload_json());
    }
    let mut caps = catalog();
    caps.sort_by(|a, b| (&a.name, a.kind.as_str()).cmp(&(&b.name, b.kind.as_str())));
    let total = caps.len();
    let signature = catalog_signature(&caps);
    let unmatched: Vec<&String> = filter
        .names
        .iter()
        .filter(|n| !caps.iter().any(|c| c.name == **n))
        .collect();
    let rows: Vec<Value> = caps
        .iter()
        .filter(|c| filter.matches(c))
        .map(|c| {
            if filter.brief {
                c.to_brief_json()
            } else {
                c.to_json()
            }
        })
        .collect();
    let mut payload = json!({
        "pscat_version": env!("CARGO_PKG_VERSION"),
        "catalog_signature": signature,
        "font_packs": crate::fontpacks::status_json(),
        "matched": rows.len(),
        "total": total,
        "capabilities": rows,
    });
    if !unmatched.is_empty() {
        payload["unmatched_names"] = json!(unmatched);
    }
    Ok(payload)
}
