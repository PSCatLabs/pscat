//! LaTeX to a chalkboard (issue #555): the driver generator behind
//! `pscat chalk`, shared with anything else that wants a board (the MCP
//! `chalkboard_math` tool, a browser demo).
//!
//! It takes raw LaTeX, as a user types it (single backslashes, `\\` row
//! breaks, an `align` wrapper or `$...$` around it), and a [`Config`], and
//! writes one self-contained PostScript program ([`driver`]) that:
//!
//! 1. loads `lib/mathkit.ps` and lays the formula out with `mkalign` in a
//!    measuring pass (its ink thrown away), so a formula outside mathkit's
//!    subset fails here, before the board costs anything;
//! 2. shrinks the writing size until the block fits the board inside the
//!    margins and above the ledge, and centres it (or sets it at the left);
//! 3. dresses the board with drychalk's `dcboard` (or, with no board, sets
//!    a bare surface over a transparent page);
//! 4. writes the lines with `mkalign`, each inked with `dcchalk`.
//!
//! Same LaTeX, same config (the seed is part of it): byte-identical output.
//! Nothing the caller passes reaches the program unchecked: the TeX is a
//! PostScript string literal with `\`, `(` and `)` escaped, every number is
//! validated and printed by Rust, every name comes from a fixed list.
//!
//! [`render`] runs the driver and returns PNG, SVG or PDF bytes; a TeX
//! error comes back as a [`ChalkError::Latex`] naming the command or
//! character, never a PostScript error report. Pure: no files, no
//! environment, so it builds for wasm too.

use std::fmt;

use serde_json::{Map, Value};

use crate::{Interp, Limits, PsError};

/// The chalk colours drychalk's `dcchalkcolor` knows.
pub const CHALK_COLORS: [&str; 6] = ["white", "yellow", "pink", "blue", "green", "orange"];

/// What [`render`] produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// A PNG at the config's dpi.
    Png,
    /// An SVG document.
    Svg,
    /// A one-page PDF.
    Pdf,
}

/// Where the block of lines sits across the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Centred between the margins.
    Center,
    /// Against the left margin.
    Left,
}

/// The board's tone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Near-black slate.
    Slate,
    /// Dark green board.
    Greenboard,
    /// A board of this colour (three numbers 0..1).
    Rgb([f64; 3]),
}

/// The board dressing (`dcboard`'s keys). `None` in [`Config::board`] is
/// chalk alone on a transparent page.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    /// The board's tone.
    pub tone: Tone,
    /// The dust film over the board, 0 (freshly washed) to 1.
    pub haze: f64,
    /// How much of an earlier lecture's erased writing still shows, 0 (none) to 1.
    pub ghosting: f64,
    /// Eraser swipe arcs, 0..40.
    pub swipes: u32,
    /// Finger or cloth wipes, 0..20.
    pub wipes: u32,
    /// Lighter smears of dust, 0..20.
    pub smudges: u32,
    /// Height in points of the dusty band along the bottom edge.
    pub ledge: f64,
}

impl Default for Board {
    fn default() -> Self {
        Board {
            tone: Tone::Slate,
            haze: 0.4,
            ghosting: 0.4,
            swipes: 6,
            wipes: 2,
            smudges: 3,
            ledge: 18.0,
        }
    }
}

/// Everything about a board but the LaTeX. [`Config::default`] is the
/// documented defaults; [`Config::from_json`] reads the JSON schema (every
/// key optional, unknown keys refused).
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    // layout
    /// The em size of the writing in points, before any shrink to fit.
    pub size: f64,
    /// How far the layout departs from clean TeX (mathkit's `/Irregular`): 0 clean.
    pub irregular: f64,
    /// The baselines' tilt in degrees; `None` lets mathkit pick a small one.
    pub slope: Option<f64>,
    /// Each glyph's wobble as a fraction of the size; `None` is mathkit's 0.016.
    pub jitter: Option<f64>,
    /// Where the block sits across the board.
    pub align: Align,
    /// Clear space in points between the writing and the board's edges.
    pub margin: f64,
    /// Page width in points.
    pub width: u32,
    /// Page height in points.
    pub height: u32,
    /// Resolution of a PNG.
    pub dpi: f32,
    // chalk
    /// One of [`CHALK_COLORS`].
    pub color: &'static str,
    /// How far the brightest deposit reads from the board toward the chalk, 0..1.
    pub strength: f64,
    /// How hard the stick presses (drychalk's `/Touch`), 0..1; `None` is 0.68
    /// on a board and 0.34 without one, where the marks have no grey levels
    /// and only a lighter touch shows the grain.
    pub pressure: Option<f64>,
    /// The stick's tilt in degrees: 0 writes with the tip, toward 90 on its side.
    pub tilt: f64,
    /// Loose dust beside each stroke, 0..1.
    pub dust: f64,
    /// How freehand the strokes are (drychalk's `/Hand`, issue #1111), 0..1: 0
    /// follows every path exactly, 1 lets a long stroke drift and overshoot as
    /// a hand does. Not the top-level `hand` key, which names the lettering face.
    pub hand: f64,
    /// Stroke width in points; `None` is 0.048 of the fitted size.
    pub stroke_width: Option<f64>,
    // board
    /// The board, or `None` for chalk on a transparent page.
    pub board: Option<Board>,
    /// The seed for the layout, the chalk and the board.
    pub seed: i64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            size: 64.0,
            irregular: 1.0,
            slope: None,
            jitter: None,
            align: Align::Center,
            margin: 40.0,
            width: 800,
            height: 400,
            dpi: 144.0,
            color: "white",
            strength: 0.55,
            pressure: None,
            tilt: 0.0,
            dust: 0.5,
            hand: 0.0,
            stroke_width: None,
            board: Some(Board::default()),
            seed: 1,
        }
    }
}

/// The largest seed magnitude: mathkit adds 101 per line and the chalk
/// 1000 per line to it, and both must stay inside a 32-bit integer.
pub const MAX_SEED: i64 = 1_000_000_000;

/// Why a board could not be made.
///
/// `#[non_exhaustive]`: PSCatLabs/pscat-mcp matches on this hidden enum, so a
/// new variant (like `Problems`, #1080) must not break its build again.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ChalkError {
    /// A config key or value is wrong (the message names it).
    Config(String),
    /// There is no formula: the input is empty once comments, wrappers
    /// and blank rows are gone.
    Empty,
    /// The TeX is outside mathkit's subset or malformed. `kind` is
    /// mathkit's error without its `mk-` prefix (`unsupported-command`,
    /// `unsupported-character`, `missing-argument`, ...), `token` what it
    /// named (`\aleph`, `@`; empty if nothing).
    Latex {
        /// mathkit's error name, without `mk-`.
        kind: String,
        /// The command, character or environment it named.
        token: String,
    },
    /// Every unsupported character or command (and the delimiter problems)
    /// found in one pass, each with where it is in the input (issue #1080).
    /// Never empty. [`ChalkError::code`] and the first problem's token are
    /// those of the first one, so a caller that reads only the first error
    /// still works.
    Problems(Vec<Problem>),
    /// The PostScript run failed for another reason: the interpreter's
    /// error report (a bug, not bad input).
    Render(String),
}

/// One problem in the LaTeX, and where it is (issue #1080).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// mathkit's error name without `mk-`, or this module's delimiter
    /// error (`unsupported-command`, `unsupported-character`,
    /// `unclosed-math-delimiter`, ...).
    pub kind: String,
    /// What it named, as written in the input: `\aleph`, `\"`, `ö`.
    pub token: String,
    /// The line of the input it is on, counted from 1.
    pub line: usize,
    /// Its column on that line, in characters, counted from 1.
    pub column: usize,
    /// Its byte offset into the input.
    pub offset: usize,
}

impl Problem {
    /// The problem as one line, without where it is.
    pub fn message(&self) -> String {
        let (core, hint) = latex_parts(&self.kind, &self.token);
        format!("{core}{hint}")
    }

    /// A stable code for tools, as [`ChalkError::code`].
    pub fn code(&self) -> String {
        self.kind.replace('-', "_")
    }
}

/// The most problems [`ChalkError::Problems`] prints; the rest are counted.
const MAX_SHOWN: usize = 20;

impl ChalkError {
    /// A stable code for tools: `config`, `empty`, `render`, or the
    /// LaTeX error's kind with `-` as `_` (`unsupported_command`, ...).
    pub fn code(&self) -> String {
        match self {
            ChalkError::Config(_) => "config".into(),
            ChalkError::Empty => "empty".into(),
            ChalkError::Latex { kind, .. } => kind.replace('-', "_"),
            ChalkError::Problems(ps) => ps.first().map_or_else(|| "latex".into(), Problem::code),
            ChalkError::Render(_) => "render".into(),
        }
    }
}

impl fmt::Display for ChalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChalkError::Config(m) => write!(f, "config: {m}"),
            ChalkError::Empty => write!(f, "no formula given"),
            ChalkError::Latex { kind, token } => {
                let (core, hint) = latex_parts(kind, token);
                write!(f, "{core}{hint}")?;
                if kind == "unsupported-command" {
                    write!(f, "{SUBSET_HINT}")?;
                }
                Ok(())
            }
            ChalkError::Problems(ps) => match ps.as_slice() {
                [] => write!(f, "LaTeX error"),
                [p] => {
                    let (core, hint) = latex_parts(&p.kind, &p.token);
                    write!(f, "{core} at {}:{}{hint}", p.line, p.column)?;
                    if p.kind == "unsupported-command" {
                        write!(f, "{SUBSET_HINT}")?;
                    }
                    Ok(())
                }
                many => {
                    write!(f, "{} problems in the LaTeX (line:column):", many.len())?;
                    for p in many.iter().take(MAX_SHOWN) {
                        write!(f, "\n  {}:{}  {}", p.line, p.column, p.message())?;
                    }
                    if many.len() > MAX_SHOWN {
                        write!(f, "\n  ... and {} more", many.len() - MAX_SHOWN)?;
                    }
                    if many.iter().any(|p| p.kind == "unsupported-command") {
                        write!(f, "\n{}", SUBSET_HINT.trim_start())?;
                    }
                    Ok(())
                }
            },
            ChalkError::Render(r) => write!(f, "render failed: {r}"),
        }
    }
}

/// Said after an unsupported command.
const SUBSET_HINT: &str = " (`pscat chalk --help` lists the supported subset)";

/// What a mathkit error (or a delimiter error of this module) says, on one
/// line and without where it is: the statement, and what to do about it when
/// there is something to say (as ` (write oe for it)`, or empty).
fn latex_parts(kind: &str, token: &str) -> (String, String) {
    let plain = |m: String| (m, String::new());
    match kind {
        "unsupported-command" => {
            let hint = match token {
                "\\\"" => " (accents are not drawn: write the plain letter, oe for \\\"o)",
                "\\'" | "\\`" | "\\^" | "\\~" | "\\=" | "\\." => {
                    " (accents are not drawn: write the plain letter)"
                }
                _ => "",
            };
            (format!("unsupported LaTeX command {token}"), hint.into())
        }
        "unsupported-character" => {
            let mut m = format!("unsupported character: {token}");
            let mut hint = String::new();
            // name an invisible or non-ASCII one by its code point
            let c = token.chars().next();
            if let Some(c) = c.filter(|c| !c.is_ascii_graphic()) {
                m.push_str(&format!(" (U+{:04X})", c as u32));
                match translit(c) {
                    Some(t) => hint = format!(" (write {t} for it)"),
                    None if is_latin_letter(c) => hint = " (write the plain letter)".into(),
                    None => {}
                }
            } else if c == Some('`') {
                hint = " (TeX's `` opening quote is not drawn: leave it out)".into();
            }
            (m, hint)
        }
        "unsupported-environment" => plain(format!("unsupported environment: \\begin{{{token}}}")),
        "unsupported-delimiter" => plain(format!("unsupported delimiter: {token}")),
        "missing-argument" => plain(format!("{token} is missing an argument")),
        "bare-word-needs-a-backslash" => plain(format!(
            "the word {token} needs a backslash (\\{token}) or \\text{{{token}}}"
        )),
        "unclosed-math-delimiter" => {
            let m = format!(
                "math delimiter {token} is never closed: end it with {}",
                closer(token)
            );
            let hint = if token == "$" {
                " (LaTeX also stops with \"Missing $ inserted\")"
            } else {
                ""
            };
            (m, hint.into())
        }
        "unmatched-math-delimiter" => plain(format!(
            "math delimiter {token} closes nothing: each \\( needs a \\) and each \\[ a \\], in order"
        )),
        "text-outside-math" => plain(format!(
            "text outside the math delimiters ({token}...): a board sets only the formula, so put words inside one pair as \\text{{...}} (\\(x \\text{{ where }} y\\)), or move them out"
        )),
        _ => {
            let what = kind.replace('-', " ");
            plain(if token.is_empty() {
                format!("LaTeX error: {what}")
            } else {
                format!("LaTeX error: {what}: {token}")
            })
        }
    }
}

/// An ASCII spelling for a letter the board hand does not draw, for the
/// ones that have a customary one.
fn translit(c: char) -> Option<&'static str> {
    Some(match c {
        'ä' => "ae",
        'ö' => "oe",
        'ü' => "ue",
        'Ä' => "Ae",
        'Ö' => "Oe",
        'Ü' => "Ue",
        'ß' => "ss",
        'æ' => "ae",
        'Æ' => "AE",
        'œ' => "oe",
        'Œ' => "OE",
        'ø' => "o",
        'Ø' => "O",
        'å' => "a",
        'Å' => "A",
        _ => return None,
    })
}

/// A letter of Latin-1 or Latin Extended-A/B (an accented letter, as far as
/// a board is concerned).
fn is_latin_letter(c: char) -> bool {
    c.is_alphabetic() && ('\u{c0}'..='\u{24f}').contains(&c)
}

impl std::error::Error for ChalkError {}

/// The closing delimiter for an opening one.
fn closer(open: &str) -> &'static str {
    MATH_DELIMS
        .iter()
        .find(|d| d.0 == open)
        .map_or("its closer", |d| d.1)
}

/// A mathkit error (`undefined` naming `mk-<kind>:<token>`) as a
/// [`ChalkError::Latex`]; `None` for any other error.
pub fn explain(err: &PsError) -> Option<ChalkError> {
    let PsError::Undefined(name) = err else {
        return None;
    };
    let rest = name.strip_prefix("mk-")?;
    let (kind, token) = rest.split_once(':').unwrap_or((rest, ""));
    Some(ChalkError::Latex {
        kind: kind.to_string(),
        token: token.to_string(),
    })
}

// ------------------------------------------------------------------ config

fn bad(msg: impl Into<String>) -> ChalkError {
    ChalkError::Config(msg.into())
}

fn num(key: &str, v: &Value, lo: f64, hi: f64) -> Result<f64, ChalkError> {
    match v.as_f64() {
        Some(x) if x.is_finite() && x >= lo && x <= hi => Ok(x),
        _ => Err(bad(format!(
            "{key} must be a number from {lo} to {hi}, got {v}"
        ))),
    }
}

/// A number strictly above `lo`.
fn positive(key: &str, v: &Value, hi: f64) -> Result<f64, ChalkError> {
    match v.as_f64() {
        Some(x) if x.is_finite() && x > 0.0 && x <= hi => Ok(x),
        _ => Err(bad(format!(
            "{key} must be a number above 0, at most {hi}, got {v}"
        ))),
    }
}

fn int(key: &str, v: &Value, lo: i64, hi: i64) -> Result<i64, ChalkError> {
    match v.as_i64() {
        Some(x) if (lo..=hi).contains(&x) => Ok(x),
        _ => Err(bad(format!(
            "{key} must be a whole number from {lo} to {hi}, got {v}"
        ))),
    }
}

fn group<'a>(
    key: &str,
    v: &'a Value,
    known: &[&str],
) -> Result<&'a Map<String, Value>, ChalkError> {
    let map = v
        .as_object()
        .ok_or_else(|| bad(format!("{key} must be an object, got {v}")))?;
    for k in map.keys() {
        if !known.contains(&k.as_str()) {
            return Err(bad(format!(
                "unknown key {key}.{k} (known: {})",
                known.join(", ")
            )));
        }
    }
    Ok(map)
}

/// The chalk colour named `s`, as the `'static` name.
pub fn chalk_color(s: &str) -> Option<&'static str> {
    CHALK_COLORS.iter().copied().find(|c| *c == s)
}

impl Config {
    /// Read a config from JSON text (see [`Config::from_value`]).
    pub fn from_json(text: &str) -> Result<Config, ChalkError> {
        let v: Value =
            serde_json::from_str(text).map_err(|e| bad(format!("not valid JSON: {e}")))?;
        Config::from_value(&v)
    }

    /// Read a config from a JSON value: an object with the optional groups
    /// `layout`, `chalk` and `board` (or `"board": false`) and the optional
    /// keys `seed` and `hand`. Every key is optional; a missing one keeps
    /// [`Config::default`]'s value; an unknown one is an error.
    pub fn from_value(v: &Value) -> Result<Config, ChalkError> {
        let mut c = Config::default();
        c.apply(v)?;
        Ok(c)
    }

    /// Lay the keys in `v` over this config (the same schema as
    /// [`Config::from_value`]).
    pub fn apply(&mut self, v: &Value) -> Result<(), ChalkError> {
        let top = group("config", v, &["layout", "chalk", "board", "seed", "hand"]).map_err(
            |e| match e {
                ChalkError::Config(m) => bad(m.replace("unknown key config.", "unknown key ")),
                e => e,
            },
        )?;
        if let Some(l) = top.get("layout") {
            let l = group(
                "layout",
                l,
                &[
                    "size",
                    "irregular",
                    "slope",
                    "jitter",
                    "align",
                    "margin",
                    "width",
                    "height",
                    "dpi",
                ],
            )?;
            for (k, v) in l {
                let key = format!("layout.{k}");
                match k.as_str() {
                    "size" => self.size = positive(&key, v, 1000.0)?,
                    "irregular" => self.irregular = num(&key, v, 0.0, 5.0)?,
                    "slope" => self.slope = Some(num(&key, v, -45.0, 45.0)?),
                    "jitter" => self.jitter = Some(num(&key, v, 0.0, 0.5)?),
                    "align" => {
                        self.align = match v.as_str() {
                            Some("center" | "centre") => Align::Center,
                            Some("left") => Align::Left,
                            _ => {
                                return Err(bad(format!(
                                    "{key} must be \"center\" or \"left\", got {v}"
                                )));
                            }
                        }
                    }
                    "margin" => self.margin = num(&key, v, 0.0, 4000.0)?,
                    "width" => self.width = int(&key, v, 1, 8000)? as u32,
                    "height" => self.height = int(&key, v, 1, 8000)? as u32,
                    "dpi" => self.dpi = num(&key, v, 9.0, 1200.0)? as f32,
                    _ => unreachable!(),
                }
            }
        }
        if let Some(ch) = top.get("chalk") {
            let ch = group(
                "chalk",
                ch,
                &[
                    "color", "strength", "pressure", "tilt", "dust", "hand", "width",
                ],
            )?;
            for (k, v) in ch {
                let key = format!("chalk.{k}");
                match k.as_str() {
                    "color" => {
                        self.color = v.as_str().and_then(chalk_color).ok_or_else(|| {
                            bad(format!(
                                "{key} must be one of {}, got {v}",
                                CHALK_COLORS.join(", ")
                            ))
                        })?
                    }
                    "strength" => self.strength = num(&key, v, 0.0, 1.0)?,
                    "pressure" => self.pressure = Some(num(&key, v, 0.0, 1.0)?),
                    "tilt" => self.tilt = num(&key, v, 0.0, 90.0)?,
                    "dust" => self.dust = num(&key, v, 0.0, 1.0)?,
                    "hand" => self.hand = num(&key, v, 0.0, 1.0)?,
                    "width" => self.stroke_width = Some(positive(&key, v, 100.0)?),
                    _ => unreachable!(),
                }
            }
        }
        if let Some(b) = top.get("board") {
            match b {
                Value::Bool(false) => self.board = None,
                Value::Bool(true) => {
                    if self.board.is_none() {
                        self.board = Some(Board::default());
                    }
                }
                _ => {
                    let b = group(
                        "board",
                        b,
                        &[
                            "tone", "haze", "ghosting", "swipes", "wipes", "smudges", "ledge",
                        ],
                    )?;
                    let mut board = self.board.clone().unwrap_or_default();
                    for (k, v) in b {
                        let key = format!("board.{k}");
                        match k.as_str() {
                            "tone" => board.tone = tone(&key, v)?,
                            "haze" => board.haze = num(&key, v, 0.0, 1.0)?,
                            "ghosting" => {
                                board.ghosting = match v {
                                    Value::Bool(true) => Board::default().ghosting,
                                    Value::Bool(false) => 0.0,
                                    _ => num(&key, v, 0.0, 1.0)?,
                                }
                            }
                            "swipes" => board.swipes = int(&key, v, 0, 40)? as u32,
                            "wipes" => board.wipes = int(&key, v, 0, 20)? as u32,
                            "smudges" => board.smudges = int(&key, v, 0, 20)? as u32,
                            "ledge" => board.ledge = num(&key, v, 0.0, 4000.0)?,
                            _ => unreachable!(),
                        }
                    }
                    self.board = Some(board);
                }
            }
        }
        if let Some(s) = top.get("seed") {
            self.seed = int("seed", s, -MAX_SEED, MAX_SEED)?;
        }
        if let Some(h) = top.get("hand") {
            // Reserved until configurable hands land: only the one there is.
            if h.as_str() != Some("strokeglyphs") {
                return Err(bad(format!(
                    "hand: only \"strokeglyphs\" is available, got {h}"
                )));
            }
        }
        Ok(())
    }

    /// The page and margins leave room to write in.
    /// Every field is in its documented range (a `Config` built or edited
    /// in Rust skips `apply`'s checks), and the page and margins leave
    /// room to write in. The same validators as the JSON reader, so a
    /// non-finite number is refused too.
    pub fn check(&self) -> Result<(), ChalkError> {
        positive("layout.size", &Value::from(self.size), 1000.0)?;
        num("layout.irregular", &Value::from(self.irregular), 0.0, 5.0)?;
        if let Some(v) = self.slope {
            num("layout.slope", &Value::from(v), -45.0, 45.0)?;
        }
        if let Some(v) = self.jitter {
            num("layout.jitter", &Value::from(v), 0.0, 0.5)?;
        }
        num("layout.margin", &Value::from(self.margin), 0.0, 4000.0)?;
        int("layout.width", &Value::from(self.width), 1, 8000)?;
        int("layout.height", &Value::from(self.height), 1, 8000)?;
        num("layout.dpi", &Value::from(self.dpi), 9.0, 1200.0)?;
        if chalk_color(self.color).is_none() {
            return Err(bad(format!(
                "chalk.color must be one of {}, got {:?}",
                CHALK_COLORS.join(", "),
                self.color
            )));
        }
        num("chalk.strength", &Value::from(self.strength), 0.0, 1.0)?;
        if let Some(v) = self.pressure {
            num("chalk.pressure", &Value::from(v), 0.0, 1.0)?;
        }
        num("chalk.tilt", &Value::from(self.tilt), 0.0, 90.0)?;
        num("chalk.dust", &Value::from(self.dust), 0.0, 1.0)?;
        num("chalk.hand", &Value::from(self.hand), 0.0, 1.0)?;
        if let Some(v) = self.stroke_width {
            positive("chalk.width", &Value::from(v), 100.0)?;
        }
        if let Some(b) = &self.board {
            if let Tone::Rgb(rgb) = b.tone {
                for c in rgb {
                    num("board.tone", &Value::from(c), 0.0, 1.0)?;
                }
            }
            num("board.haze", &Value::from(b.haze), 0.0, 1.0)?;
            num("board.ghosting", &Value::from(b.ghosting), 0.0, 1.0)?;
            int("board.swipes", &Value::from(b.swipes), 0, 40)?;
            int("board.wipes", &Value::from(b.wipes), 0, 20)?;
            int("board.smudges", &Value::from(b.smudges), 0, 20)?;
            num("board.ledge", &Value::from(b.ledge), 0.0, 4000.0)?;
        }
        int("seed", &Value::from(self.seed), -MAX_SEED, MAX_SEED)?;
        let (aw, ah) = self.writing_box_size();
        if aw <= 0.0 || ah <= 0.0 {
            return Err(bad(format!(
                "a {}x{} page with margin {} and ledge {} leaves no room to write",
                self.width,
                self.height,
                self.margin,
                self.ledge()
            )));
        }
        Ok(())
    }

    fn ledge(&self) -> f64 {
        self.board.as_ref().map_or(0.0, |b| b.ledge)
    }

    fn writing_box_size(&self) -> (f64, f64) {
        (
            f64::from(self.width) - 2.0 * self.margin,
            f64::from(self.height) - 2.0 * self.margin - self.ledge(),
        )
    }
}

fn tone(key: &str, v: &Value) -> Result<Tone, ChalkError> {
    match v {
        Value::String(s) if s == "slate" => Ok(Tone::Slate),
        Value::String(s) if s == "greenboard" => Ok(Tone::Greenboard),
        Value::Array(a) if a.len() == 3 => {
            let mut rgb = [0.0; 3];
            for (i, x) in a.iter().enumerate() {
                rgb[i] = num(key, x, 0.0, 1.0)?;
            }
            Ok(Tone::Rgb(rgb))
        }
        _ => Err(bad(format!(
            "{key} must be \"slate\", \"greenboard\" or [r, g, b] (0..1), got {v}"
        ))),
    }
}

// -------------------------------------------------------------------- TeX

/// Environments that only wrap a display (and may hold `\\` rows and `&`
/// columns): stripped when they enclose the whole input.
const WRAPPERS: [&str; 16] = [
    "equation",
    "equation*",
    "align",
    "align*",
    "aligned",
    "gather",
    "gather*",
    "gathered",
    "split",
    "multline",
    "multline*",
    "flalign",
    "flalign*",
    "displaymath",
    "math",
    "eqnarray*",
];

/// Labels and numbering marks, meaningless on a board: dropped.
const DROPPED: [&str; 3] = ["\\nonumber", "\\notag", "\\label"];

/// The LaTeX as the lines of a display: comments, newlines, display
/// wrappers (`$...$`, `\[...\]`, `\(...\)`, one pair or several; an
/// `align`/`gather`/... environment around the whole) and labels removed, split at top-level `\\` row breaks (not
/// those inside braces or inside an environment such as `pmatrix` or
/// `cases`). A `*` or a `[length]` after a row break goes at both levels.
/// Blank rows are dropped; none left is [`ChalkError::Empty`].
pub fn lines(latex: &str) -> Result<Vec<String>, ChalkError> {
    layout(latex).map(|(rows, _)| rows.into_iter().map(|r| r.s).collect())
}

/// Text and, for each of its bytes, where in the input it came from, so a
/// problem mathkit finds in a row (a byte offset into the row) can be put
/// back at its line and column in what the caller wrote (issue #1080).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Src {
    s: String,
    /// `at[i]` is the byte offset in the input of the character that byte `i`
    /// of `s` came from; a space put in for a deleted delimiter takes the
    /// offset of the delimiter.
    at: Vec<usize>,
}

impl Src {
    #[cfg(test)]
    fn new(text: &str) -> Src {
        Src {
            s: text.to_string(),
            at: (0..text.len()).collect(),
        }
    }

    fn push(&mut self, c: char, from: usize) {
        self.s.push(c);
        self.at.extend(std::iter::repeat_n(from, c.len_utf8()));
    }

    /// Append bytes `a..b` of `src`, keeping where each came from.
    fn push_from(&mut self, src: &Src, a: usize, b: usize) {
        self.s.push_str(&src.s[a..b]);
        self.at.extend_from_slice(&src.at[a..b]);
    }

    fn sub(&self, a: usize, b: usize) -> Src {
        let mut out = Src::default();
        out.push_from(self, a, b);
        out
    }

    fn trim(&self) -> Src {
        let front = self.s.len() - self.s.trim_start().len();
        self.sub(front, front + self.s.trim().len())
    }

    /// The input offset of byte `k`; one past the last character for the end.
    fn origin(&self, k: usize) -> usize {
        self.at
            .get(k)
            .copied()
            .or_else(|| self.at.last().map(|o| o + 1))
            .unwrap_or(0)
    }
}

impl Problem {
    /// A problem at byte `offset` of `origin`, as a line and a column.
    fn at(origin: &str, offset: usize, kind: &str, token: &str) -> Problem {
        let mut offset = offset.min(origin.len());
        // one past a multi-byte last character is not a character boundary
        while !origin.is_char_boundary(offset) {
            offset += 1;
        }
        let before = origin.get(..offset).unwrap_or("");
        let line = 1 + before.matches('\n').count();
        let column = 1 + before.rsplit('\n').next().map_or(0, |l| l.chars().count());
        Problem {
            kind: kind.to_string(),
            token: token.to_string(),
            line,
            column,
            offset,
        }
    }
}

/// How the rows of a display sit against each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowAlign {
    /// On the first `&` or relation of each row: `align`, and whatever has
    /// no wrapper of its own.
    Relation,
    /// Each row centred on its own width: `gather`, as LaTeX sets it.
    Center,
}

/// [`lines`], and how its rows align. The innermost stripped environment
/// that sets rows decides (`equation` only holds a display): `gather`,
/// `gather*` and `gathered` centre each row, as LaTeX does; every other
/// wrapper, or none, aligns the rows on their relations.
fn layout(latex: &str) -> Result<(Vec<Src>, RowAlign), ChalkError> {
    let mut row_align = RowAlign::Relation;
    let comments = strip_comments(latex);
    let mut s = Src::default();
    for (i, c) in comments.s.char_indices() {
        // pasted LaTeX: a BOM and zero-width characters go, and every kind
        // of space (newlines, tabs, NBSP, thin spaces) is a plain space,
        // which mathkit ignores as TeX does
        if matches!(c, '\u{feff}' | '\u{200b}'..='\u{200d}' | '\u{2060}') {
            continue;
        }
        s.push(if c.is_whitespace() { ' ' } else { c }, comments.at[i]);
    }
    s = drop_labels(&s);
    loop {
        let t = s.trim();
        let inner = match unwrap_math(&t, latex)? {
            Some(i) => Some(i),
            None => strip_env(&t.s).map(|(name, from, to)| {
                if !matches!(name, "equation" | "equation*" | "displaymath" | "math") {
                    row_align = if matches!(name, "gather" | "gather*" | "gathered") {
                        RowAlign::Center
                    } else {
                        RowAlign::Relation
                    };
                }
                t.sub(from, to)
            }),
        };
        match inner {
            Some(i) => s = i,
            None => {
                s = t;
                break;
            }
        }
    }
    let rows: Vec<Src> = split_rows(&s)
        .iter()
        .map(|r| drop_row_break_options(&r.trim()))
        .filter(|r| !r.s.is_empty())
        .collect();
    if rows.is_empty() {
        return Err(ChalkError::Empty);
    }
    Ok((rows, row_align))
}

/// `%` to the end of the line goes; `\%` (and the `%` of `\\%`'s row
/// break followed by a comment) is judged by pairing each backslash with
/// the character after it.
fn strip_comments(text: &str) -> Src {
    let mut out = Src::default();
    let mut it = text.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '\\' => {
                out.push(c, i);
                if let Some((j, n)) = it.next() {
                    out.push(n, j);
                }
            }
            '%' => {
                for (j, n) in it.by_ref() {
                    if n == '\n' {
                        out.push('\n', j);
                        break;
                    }
                }
            }
            _ => out.push(c, i),
        }
    }
    out
}

/// `\label{...}`, `\nonumber` and `\notag` removed (only as whole control
/// words: `\notagain` stays).
fn drop_labels(src: &Src) -> Src {
    let s = src.s.as_str();
    let b = s.as_bytes();
    let mut out = Src::default();
    let mut i = 0;
    'scan: while i < b.len() {
        if b[i] == b'\\' {
            for word in DROPPED {
                let w = word.as_bytes();
                let end = i + w.len();
                if b[i..].starts_with(w) && !b.get(end).is_some_and(u8::is_ascii_alphabetic) {
                    let mut j = end;
                    if word == "\\label" {
                        while b.get(j) == Some(&b' ') {
                            j += 1;
                        }
                        if b.get(j) == Some(&b'{') {
                            let mut depth = 0;
                            while j < b.len() {
                                match b[j] {
                                    b'{' => depth += 1,
                                    b'}' => {
                                        depth -= 1;
                                        if depth == 0 {
                                            j += 1;
                                            break;
                                        }
                                    }
                                    _ => {}
                                }
                                j += 1;
                            }
                        }
                    }
                    out.push(' ', src.at[i]);
                    i = j;
                    continue 'scan;
                }
            }
            // keep the backslash and the character after it together, so
            // `\\label` (a row break, then the letters) is not a label
            let ch_len = s[i + 1..].chars().next().map_or(0, char::len_utf8);
            out.push_from(src, i, i + 1 + ch_len);
            i += 1 + ch_len;
            continue;
        }
        let ch = s[i..].chars().next().expect("in bounds");
        out.push_from(src, i, i + ch.len_utf8());
        i += ch.len_utf8();
    }
    out
}

/// The opening and closing math delimiters, longest opener first.
const MATH_DELIMS: [(&str, &str); 4] = [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)"), ("$", "$")];

/// A delimiter problem (`kind` without `mk-`) at byte `at` of `t`, with its
/// place in the `origin` text.
fn delim_error(origin: &str, t: &Src, kind: &str, token: &str, at: usize) -> ChalkError {
    ChalkError::Problems(vec![Problem::at(origin, t.origin(at), kind, token)])
}

/// `\left`, `\right` and the `\big` family (`\big`, `\Big`, `\bigg`,
/// `\Bigg`, each with an `l`, `r` or `m` form) name a fence, so a `\(` or
/// `\]` right after one is a (mathkit-unsupported) delimiter, not a math
/// pair (issue #718).
fn is_fence(word: &str) -> bool {
    let size = word.strip_suffix(['l', 'r', 'm']).unwrap_or(word);
    matches!(word, "left" | "right") || matches!(size, "big" | "Big" | "bigg" | "Bigg")
}

/// The length of the control word (`\alpha`) or backslash-and-one-character
/// (`\\`, `\$`, `\(`) at the start of `rest`, which begins with a backslash.
fn escape_len(rest: &str) -> usize {
    let word = rest[1..]
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .count();
    if word > 0 {
        1 + word
    } else {
        1 + rest[1..].chars().next().map_or(0, char::len_utf8)
    }
}

/// Whether `t` has an unescaped `$`, or a `\(`, `\)`, `\[` or `\]` that is
/// not right after a fence (`\left`, `\bigl`, ...): a backslash one is never
/// valid mathkit input, and LaTeX takes an unpaired `$` for an error
/// ("Missing $ inserted"), so each is a delimiter. (`\\(` is a row break and
/// `(`; `\$` is an escaped dollar.)
fn has_delim(t: &str) -> bool {
    let mut rest = t;
    let mut after_fence = false;
    while let Some(c) = rest.chars().next() {
        if c == '$' {
            return true;
        }
        if c != '\\' {
            after_fence &= c == ' ';
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if !after_fence
            && ["\\(", "\\)", "\\[", "\\]"]
                .iter()
                .any(|d| rest.starts_with(d))
        {
            return true;
        }
        let len = escape_len(rest);
        after_fence = is_fence(&rest[1..len]);
        rest = &rest[len..];
    }
    false
}

/// The input with its math delimiters (`$$..$$`, `$..$`, `\[..\]`,
/// `\(..\)`, one or several pairs, nested or side by side) replaced by
/// spaces; `None` when it has none to remove. Each backslash is paired with
/// the character after it, so `\\(`, `\$` and `\right)` are not
/// delimiters, nor is a `\(` right after a fence (`\left`, `\bigl`, ...:
/// mathkit names that one). Any other unescaped `$` is a delimiter: LaTeX
/// treats an unpaired one as an error ("Missing $ inserted"), so `a $ b` and
/// `x = 5$` are an unclosed `$` (issue #718), not a dollar sign mathkit
/// ignores. Pieces between pairs are joined (`\(a\) + \(b\)` is `a + b`),
/// but a letter outside any pair and any `{...}` group is an error: TeX sets
/// it as text, which a board does not (`\text{and}` is fine). The pairs are
/// judged first, so a stray delimiter is named before the words around it.
fn unwrap_math(t: &Src, origin: &str) -> Result<Option<Src>, ChalkError> {
    if !has_delim(&t.s) {
        return Ok(None);
    }
    let mut out = Src::default();
    // the open pairs, innermost last: a `MATH_DELIMS` index and where it began
    let mut open: Vec<(usize, usize)> = Vec::new();
    // the depth of `{` groups outside every pair
    let mut braces = 0usize;
    // the first word outside every pair, reported once the pairs are known good
    let mut stray: Option<ChalkError> = None;
    let mut after_fence = false;
    let mut rest = t.s.as_str();
    while let Some(c) = rest.chars().next() {
        let at = t.s.len() - rest.len();
        let fenced = after_fence;
        after_fence &= c == ' ';
        if c == '\\' {
            // a control word or a backslash and one character; a delimiter
            // unless right after `\left`/`\right`
            let len = escape_len(rest);
            let word = &rest[..len];
            if !fenced
                && matches!(word, "\\)" | "\\]")
                && open.last().is_none_or(|&(i, _)| MATH_DELIMS[i].1 != word)
            {
                return Err(delim_error(origin, t, "unmatched-math-delimiter", word, at));
            }
            if fenced || !matches!(word, "\\(" | "\\[" | "\\)" | "\\]") {
                after_fence = is_fence(&word[1..]);
                out.push_from(t, at, at + len);
                rest = &rest[len..];
                continue;
            }
        }
        let closes = open
            .last()
            .map(|&(i, _)| MATH_DELIMS[i].1)
            .filter(|cl| rest.starts_with(cl));
        if let Some(cl) = closes {
            open.pop();
            out.push(' ', t.origin(at));
            rest = &rest[cl.len()..];
            continue;
        }
        if let Some(i) = MATH_DELIMS.iter().position(|d| rest.starts_with(d.0)) {
            open.push((i, at));
            out.push(' ', t.origin(at));
            rest = &rest[MATH_DELIMS[i].0.len()..];
            continue;
        }
        if open.is_empty() {
            match c {
                '{' => braces += 1,
                '}' => braces = braces.saturating_sub(1),
                _ if braces == 0 && c.is_ascii_alphabetic() && stray.is_none() => {
                    let word = rest.chars().take_while(char::is_ascii_alphabetic).count();
                    stray = Some(delim_error(
                        origin,
                        t,
                        "text-outside-math",
                        &rest[..word],
                        at,
                    ));
                }
                _ => {}
            }
        }
        out.push_from(t, at, at + c.len_utf8());
        rest = &rest[c.len_utf8()..];
    }
    if let Some(&(i, at)) = open.last() {
        return Err(delim_error(
            origin,
            t,
            "unclosed-math-delimiter",
            MATH_DELIMS[i].0,
            at,
        ));
    }
    stray.map_or(Ok(Some(out)), Err)
}

/// The control word starting at byte `i` (just after a backslash), if any.
fn word_at(b: &[u8], i: usize) -> &[u8] {
    let mut j = i;
    while j < b.len() && b[j].is_ascii_alphabetic() {
        j += 1;
    }
    &b[i..j]
}

/// The `{name}` after `\begin` or `\end` whose word ends at byte `i`:
/// the name and the byte after the closing brace.
fn env_name(s: &str, i: usize) -> Option<(&str, usize)> {
    let rest = &s[i..];
    let trimmed = rest.trim_start_matches(' ');
    let start = i + (rest.len() - trimmed.len());
    let inner = trimmed.strip_prefix('{')?;
    let close = inner.find('}')?;
    Some((&inner[..close], start + 1 + close + 1))
}

/// The name and the byte range of the inside of a wrapper environment, when its `\begin`
/// opens the input and its matching `\end` closes it.
fn strip_env(t: &str) -> Option<(&str, usize, usize)> {
    let b = t.as_bytes();
    if !t.starts_with("\\begin") || word_at(b, 1) != b"begin" {
        return None;
    }
    let (name, body_start) = env_name(t, 6)?;
    if !WRAPPERS.contains(&name) {
        return None;
    }
    // find the \end that closes this \begin
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            let w = word_at(b, i + 1);
            if w == b"begin" {
                depth += 1;
            } else if w == b"end" {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let (end_name, after) = env_name(t, i + 4)?;
                    if end_name == name && t[after..].trim().is_empty() {
                        return Some((name, body_start, i));
                    }
                    return None;
                }
            }
            i += 1 + w.len().max(1);
            continue;
        }
        i += 1;
    }
    None
}

/// Split at `\\` (and `\\*`, `\\[2pt]`) outside braces and environments.
fn split_rows(src: &Src) -> Vec<Src> {
    let s = src.s.as_str();
    let b = s.as_bytes();
    let mut rows = Vec::new();
    let mut start = 0;
    let mut braces = 0i32;
    let mut envs = 0i32;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'{' => braces += 1,
            b'}' => braces -= 1,
            b'\\' => {
                if b.get(i + 1) == Some(&b'\\') {
                    if braces == 0 && envs == 0 {
                        rows.push(src.sub(start, i));
                        let j = row_break_options_end(s, i + 2);
                        start = j;
                        i = j;
                        continue;
                    }
                    i += 2;
                    continue;
                }
                let w = word_at(b, i + 1);
                if w == b"begin" {
                    envs += 1;
                } else if w == b"end" {
                    envs -= 1;
                }
                // a control symbol (`\{`, `\}`, `\,`) is two bytes and never
                // a brace; a multi-byte character after it is skipped whole
                let step = if w.is_empty() {
                    s[i + 1..].chars().next().map_or(0, char::len_utf8)
                } else {
                    w.len()
                };
                i += 1 + step;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    rows.push(src.sub(start, s.len()));
    rows
}

/// Where the options of a `\\` row break end, given `j` just past the two
/// backslashes: a `*`, then TeX's `[2pt]` row spacing. A bracket that holds
/// no length is the next row's content (`\\ [x,y] = 0`, a commutator), where
/// LaTeX would stop with an error, so it is left where it is.
fn row_break_options_end(s: &str, mut j: usize) -> usize {
    let b = s.as_bytes();
    if b.get(j) == Some(&b'*') {
        j += 1;
    }
    let k = j + s[j..].len() - s[j..].trim_start().len();
    if b.get(k) == Some(&b'[')
        && let Some(close) = s[k..].find(']')
        && is_tex_glue(&s[k + 1..k + close])
    {
        j = k + close + 1;
    }
    j
}

/// A row with the options dropped from the `\\` breaks left in it, those
/// inside `pmatrix`, `cases` or `\substack{}` that mathkit splits itself
/// (issue #950): `\\[2pt]` and `\\*` become `\\`, as at the top level. The
/// spacing is not honoured there either; mathkit spaces the rows by their
/// content.
fn drop_row_break_options(src: &Src) -> Src {
    let row = src.s.as_str();
    let b = row.as_bytes();
    let mut out = Src::default();
    let mut last = 0;
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        if b[i + 1] == b'\\' {
            let j = row_break_options_end(row, i + 2);
            out.push_from(src, last, i + 2);
            last = j;
            i = j;
            continue;
        }
        // a control word or symbol: its first byte is never a break (a
        // multi-byte character's later bytes are never a backslash)
        i += 2;
    }
    out.push_from(src, last, row.len());
    out
}

/// TeX's units of length (TeXbook p. 57).
const TEX_UNITS: [&str; 11] = [
    "pt", "pc", "in", "bp", "cm", "mm", "dd", "cc", "sp", "em", "ex",
];

/// Whether `name` (a control word, no backslash) is a TeX or LaTeX length
/// register: plain TeX's and LaTeX's are named for what they measure
/// (`\baselineskip`, `\abovedisplayskip`, `\arraycolsep`, `\textheight`,
/// `\linewidth`, `\parindent`, `\medskipamount`, `\unitlength`, `\fboxrule`,
/// `\lineskiplimit`), and `\jot` and `\fill` are the two common exceptions. No mathkit command is named so, so `\pi`
/// or `\alpha` in a bracket stays content.
fn is_length_register(name: &str) -> bool {
    const ENDS: [&str; 10] = [
        "skip", "sep", "width", "height", "depth", "indent", "amount", "length", "rule", "limit",
    ];
    name.chars().all(|c| c.is_ascii_alphabetic())
        && (matches!(name, "jot" | "fill") || ENDS.iter().any(|e| name.ends_with(e)))
}

/// Whether `t` (the inside of a `[...]`) reads as a TeX length: a signed
/// number and a unit (`2pt`, `-1.5 em`, `3,5mm`, `2truept`), or an optional
/// factor and a length register (`\baselineskip`, `0.5\jot`). Anything else,
/// `x,y` or `\pi` among them, is not.
fn is_tex_length(t: &str) -> bool {
    let t = t.trim();
    let t = t.strip_prefix(['+', '-']).unwrap_or(t).trim_start();
    let digits = t
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(t.len());
    let (num, rest) = t.split_at(digits);
    let has_num = num.chars().any(|c| c.is_ascii_digit());
    if !num.is_empty() && !has_num {
        return false;
    }
    let rest = rest.trim_start();
    if let Some(reg) = rest.strip_prefix('\\') {
        // `\dimen0`, `\skip12`: TeX's numbered registers
        let reg = reg.trim_end();
        let name = reg
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end();
        return if name.len() < reg.len() {
            matches!(name, "dimen" | "skip")
        } else {
            is_length_register(reg)
        };
    }
    let unit = rest.to_ascii_lowercase();
    let unit = unit.strip_prefix("true").unwrap_or(&unit).trim_start();
    has_num && TEX_UNITS.contains(&unit.trim_end())
}

/// Whether `t` is a length with optional `plus` and `minus` parts
/// (`2pt plus 1pt minus 0.5pt`, `0pt plus 1fil`), TeX's glue, or an e-TeX
/// `\dimexpr`/`\glueexpr` expression.
fn is_tex_glue(t: &str) -> bool {
    // an e-TeX expression is spacing whatever it holds
    let head = t.trim_start();
    let head = head.strip_prefix(['+', '-']).unwrap_or(head).trim_start();
    if head.starts_with("\\dimexpr") || head.starts_with("\\glueexpr") {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    let cut = |key: &str| lower.find(key).unwrap_or(lower.len());
    let (plus, minus) = (cut("plus"), cut("minus"));
    let stretch = |from: usize, key: &str, to: usize| {
        from == lower.len() || from > to || {
            let part = &lower[from + key.len()..to];
            is_tex_length(part) || is_fil(part)
        }
    };
    is_tex_length(&lower[..plus.min(minus)])
        && (plus == lower.len() || plus < minus)
        && stretch(plus, "plus", minus)
        && stretch(minus, "minus", lower.len())
}

/// `1fil`, `-2 fill`, `fill`: TeX's infinite stretch (lowercase input).
fn is_fil(t: &str) -> bool {
    let t = t.trim();
    let t = t.strip_prefix(['+', '-']).unwrap_or(t);
    let t = t.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ',');
    matches!(t.trim(), "fil" | "fill" | "filll")
}

/// A PostScript string literal holding `bytes`: `\`, `(` and `)` escaped,
/// everything else as it is.
fn ps_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    out.push('(');
    for c in text.chars() {
        if matches!(c, '\\' | '(' | ')') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push(')');
    out
}

/// A number as PostScript reads it: plain decimal, never an exponent.
fn n(x: f64) -> String {
    let x = if x == 0.0 { 0.0 } else { x }; // no "-0"
    let s = format!("{x}");
    debug_assert!(!s.contains(['e', 'E', 'N', 'i']), "{s}");
    s
}

// ----------------------------------------------------------------- driver

/// A generated program and the page it is meant for.
#[derive(Clone, Debug, PartialEq)]
pub struct Driver {
    /// The PostScript program.
    pub source: String,
    /// Page width in points.
    pub width: u32,
    /// Page height in points.
    pub height: u32,
    /// Resolution of a PNG.
    pub dpi: f32,
    /// The page background is transparent (no board).
    pub transparent: bool,
    /// The input and its rows, to put a problem mathkit reports back at its
    /// line and column (see [`Driver::explain`]).
    locator: Locator,
}

/// The LaTeX a [`Driver`] was made from, and the rows it was cut into.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Locator {
    text: String,
    rows: Vec<Src>,
}

/// What the generated program prints for each problem its check pass finds.
pub(crate) const PROBLEM_TAG: &str = "CKPROBLEM";

impl Driver {
    /// The problems the program printed (`printed` is its standard output),
    /// each at its place in the input, in the order found. Empty when it
    /// printed none.
    pub fn problems(&self, printed: &[u8]) -> Vec<Problem> {
        let text = String::from_utf8_lossy(printed);
        let mut found: Vec<Problem> = Vec::new();
        for line in text.lines() {
            let Some(rest) = line
                .strip_prefix(PROBLEM_TAG)
                .and_then(|r| r.strip_prefix('\t'))
            else {
                continue;
            };
            // row, start, end, kind, token (the token may be empty)
            let mut f = rest.splitn(5, '\t');
            let (Some(row), Some(start), Some(end), Some(kind)) = (
                f.next().and_then(|v| v.parse::<usize>().ok()),
                f.next().and_then(|v| v.parse::<usize>().ok()),
                f.next().and_then(|v| v.parse::<usize>().ok()),
                f.next(),
            ) else {
                continue;
            };
            let Some(src) = self.locator.rows.get(row) else {
                continue;
            };
            // the offending source itself, when mathkit gave a range
            let named = src.s.get(start..end).filter(|t| !t.is_empty());
            let token = named.unwrap_or_else(|| f.next().unwrap_or(""));
            // an error raised after it read its token (an unsupported
            // delimiter) names the end of it: point at its start
            let start = match named {
                None if !token.is_empty()
                    && src.s.get(..start).is_some_and(|h| h.ends_with(token)) =>
                {
                    start - token.len()
                }
                _ => start,
            };
            let problem = Problem::at(&self.locator.text, src.origin(start), kind, token);
            // a run of one unsupported character (TeX's ``) is one problem
            match found.last_mut() {
                Some(prev)
                    if kind == "unsupported-character"
                        && prev.kind == kind
                        && prev.line == problem.line
                        && prev.offset + prev.token.len() == problem.offset
                        && prev.token.chars().all(|c| token.starts_with(c)) =>
                {
                    prev.token.push_str(token);
                }
                _ => found.push(problem),
            }
        }
        found
    }

    /// A failed run of [`Driver::source`] as the error to give the user:
    /// every problem the check pass printed, each with its line and column,
    /// else what [`explain`] makes of `err`; `None` when `err` is not a TeX
    /// error. `printed` is the program's standard output.
    pub fn explain(&self, printed: &[u8], err: &PsError) -> Option<ChalkError> {
        let first = explain(err)?;
        let found = self.problems(printed);
        Some(if found.is_empty() {
            first
        } else {
            ChalkError::Problems(found)
        })
    }
}

/// Erased writing for the board's ghosting: a few formulas from an
/// earlier lecture, picked and placed from the seed.
const GHOSTS: [&str; 8] = [
    r"\int_0^1 f(x)\,dx",
    r"a^2 + b^2 = c^2",
    r"\sum_{k=1}^{n} k = \frac{n(n+1)}{2}",
    r"\nabla \cdot \vec{E} = \frac{\rho}{\varepsilon_0}",
    r"F = ma",
    r"e^{i\pi} + 1 = 0",
    r"\lim_{x \to 0} \frac{\sin x}{x} = 1",
    r"\det(A - \lambda I) = 0",
];

/// A small deterministic generator for placing the ghosts (never the
/// PostScript `rand`): 0.0..1.0.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

const COLORS_RGB: [(&str, [f64; 3]); 6] = [
    ("white", [0.95, 0.95, 0.92]),
    ("yellow", [0.99, 0.91, 0.45]),
    ("pink", [0.98, 0.62, 0.74]),
    ("blue", [0.55, 0.78, 0.99]),
    ("green", [0.66, 0.92, 0.58]),
    ("orange", [1.00, 0.70, 0.40]),
];

/// The PostScript program that writes `latex` on a board as `cfg` says.
pub fn driver(latex: &str, cfg: &Config) -> Result<Driver, ChalkError> {
    cfg.check()?;
    let (rows, row_align) = layout(latex)?;
    let (w, h) = (f64::from(cfg.width), f64::from(cfg.height));
    let (aw, ah) = cfg.writing_box_size();
    let bx = cfg.margin;
    let by = cfg.margin + cfg.ledge();
    let seed = cfg.seed;

    let mut p = String::new();
    p.push_str("%!PS-Adobe-3.0\n%%Title: Chalkboard\n%%Creator: pscat chalk\n");
    p.push_str(&format!(
        "%%BoundingBox: 0 0 {} {}\n",
        cfg.width, cfg.height
    ));
    p.push_str("%%EndComments\n\n");
    p.push_str("% Generated by `pscat chalk` (src/chalk.rs). The TeX subset is mathkit's.\n");
    p.push_str("(lib/handscript.ps) run\n(lib/strokeglyphs.ps) run\n(lib/mathkit.ps) run\n\n");
    p.push_str("/ckdict 80 dict def\nckdict begin\n");
    p.push_str("/cklines [\n");
    for r in &rows {
        p.push_str("  ");
        p.push_str(&ps_string(&r.s));
        p.push('\n');
    }
    p.push_str("] def\n");
    p.push_str(&format!("/cksize {} def\n", n(cfg.size)));
    let mut opts = format!("/Size cksize /Seed {seed} /Irregular {}", n(cfg.irregular));
    // a single row is centred by the block already: leave its layout alone
    if row_align == RowAlign::Center && rows.len() > 1 {
        opts.push_str(" /LineAlign /center");
    }
    if let Some(s) = cfg.slope {
        opts.push_str(&format!(" /Slope {}", n(s)));
    }
    if let Some(j) = cfg.jitter {
        opts.push_str(&format!(" /Jitter {}", n(j)));
    }
    p.push_str(&format!("/ckopts {{ << {opts} >> }} bind def\n"));
    p.push_str(&format!(
        "/ckaw {} def /ckah {} def /ckbx {} def /ckby {} def\n",
        n(aw),
        n(ah),
        n(bx),
        n(by)
    ));
    // The check pass (issue #1080): every row parsed, every unsupported
    // character or command collected with its place, so one run reports them
    // all. Each is printed for `Driver::problems`; the first then stops the
    // program with the error mathkit would have raised alone, which is all an
    // older caller reads.
    p.push_str(
        r#"
/ckcheck {
  cklines ckopts mkproblems
  dup length 0 gt {
    dup {
      /ckr exch def
      (CKPROBLEM) print
      0 1 2 { (\t) print ckr exch get 20 string cvs print } for
      (\t) print ckr 3 get print (\t) print ckr 4 get print (\n) print
    } forall
    0 get dup 3 get (mk-) exch mkcat (:) mkcat exch 4 get mkcat cvn cvx exec
  } { pop } ifelse
} bind def
ckcheck
"#,
    );
    // The measuring pass: the lines laid out at 0 0, their ink thrown
    // away, and the union of the records' boxes kept. A TeX error stops
    // the program here, before the board.
    p.push_str(
        "\
% - -> -   ckx0 cky0 ckx1 cky1: the block's box with its first baseline at 0 0
/ckmeasure {
  gsave newpath
  cklines 0 0 ckopts dup /Ink { pop newpath } put mkalign
  grestore
  /ckx0 1e9 def /cky0 1e9 def /ckx1 -1e9 def /cky1 -1e9 def
  {
    /BBox get aload pop
    dup cky1 gt { /cky1 exch def } { pop } ifelse
    dup ckx1 gt { /ckx1 exch def } { pop } ifelse
    dup cky0 lt { /cky0 exch def } { pop } ifelse
    dup ckx0 lt { /ckx0 exch def } { pop } ifelse
  } forall
  /ckbw ckx1 ckx0 sub 1 max def /ckbh cky1 cky0 sub 1 max def
} bind def
/ckscale { ckaw ckbw div ckah ckbh div 2 copy gt { exch } if pop } bind def
ckmeasure
% shrink until it fits (the layout is close to linear in the size)
4 { ckscale 1 ge { exit } if /cksize cksize ckscale 0.99 mul mul def ckmeasure } repeat
",
    );
    match cfg.align {
        Align::Center => p.push_str("/ckox ckbx ckaw ckbw sub 2 div add ckx0 sub def\n"),
        Align::Left => p.push_str("/ckox ckbx ckx0 sub def\n"),
    }
    p.push_str("/ckoy ckby ckah ckbh sub 2 div add cky0 sub def\n");
    match cfg.stroke_width {
        Some(sw) => p.push_str(&format!("/ckw {} def\n", n(sw))),
        None => p.push_str("/ckw cksize 0.048 mul def\n"),
    }
    p.push_str("end\n\n");
    p.push_str(
        "(lib/artkit.ps) run\n(lib/paintkit.ps) run\n(lib/drykit.ps) run\n(lib/drychalk.ps) run\n\n",
    );
    p.push_str("ckdict begin\n");

    let rgb = COLORS_RGB
        .iter()
        .find(|(c, _)| *c == cfg.color)
        .map(|(_, v)| *v)
        .expect("validated colour");
    let mut under = String::new();
    match &cfg.board {
        Some(b) => {
            let mut bo = String::new();
            match b.tone {
                Tone::Slate => bo.push_str("/Surface /slate"),
                Tone::Greenboard => bo.push_str("/Surface /greenboard"),
                Tone::Rgb([r, g, bl]) => bo.push_str(&format!(
                    "/Surface /greenboard /Ground [{} {} {}]",
                    n(r),
                    n(g),
                    n(bl)
                )),
            }
            bo.push_str(&format!(
                " /Seed {seed} /Haze {} /Swipes {} /Wipes {} /Smudges {} /Ledge {}",
                n(b.haze),
                b.swipes,
                b.wipes,
                b.smudges,
                n(b.ledge)
            ));
            if b.ghosting > 0.0 {
                // placed now, clear of the measured writing, as plain
                // numbers: /Ghost only draws them
                p.push_str(&ghost_placement(cfg, w, h));
                bo.push_str(&format!(
                    "\n   /Erased {} /Ghost {{ ckghostdraw }}",
                    n(1.0 - b.ghosting)
                ));
            }
            p.push_str(&format!("0 0 {} {} << {bo} >> dcboard\n", n(w), n(h)));
        }
        None => {
            // No board: a bare surface for the chalk to catch on, and the
            // chalk blended against its own colour, so every mark is the
            // stick's colour and the gaps between are transparent.
            p.push_str(&format!("<< /Surface /slate /Seed {seed} >> dksurface\n"));
            // /Firm: with no board the marks have no grey levels, so a
            // stroke that tires and thins over its length (the radical's
            // bar) or is small (a superscript) breaks into gaps (#713)
            under = format!(
                " /Firm 1 /Under [{} {} {}]",
                n(rgb[0]),
                n(rgb[1]),
                n(rgb[2])
            );
        }
    }
    p.push_str(&format!("/{} dcchalkcolor\n", cfg.color));
    // /Hand only when asked for: a board without it is byte for byte what it was
    let under = if cfg.hand > 0.0 {
        format!(" /Hand {}{under}", n(cfg.hand))
    } else {
        under
    };
    p.push_str(&format!(
        "/ckink {{ 1000 mul {seed} add << /Seed 3 -1 roll /Width ckw /Touch {} /Strength {} /Tilt {} /Dust {}{under} >> dcchalk }} bind def\n",
        n(cfg
            .pressure
            .unwrap_or(if cfg.board.is_some() { 0.68 } else { 0.34 })),
        n(cfg.strength),
        n(cfg.tilt),
        n(cfg.dust)
    ));
    p.push_str("newpath cklines ckox ckoy ckopts dup /Ink /ckink load put mkalign pop\n");
    p.push_str("end\nshowpage\n");

    Ok(Driver {
        source: p,
        width: cfg.width,
        height: cfg.height,
        dpi: cfg.dpi,
        transparent: cfg.board.is_none(),
        locator: Locator {
            text: latex.to_string(),
            rows,
        },
    })
}

/// The PostScript that places the board's ghost writing (issue #698): two
/// or three formulas from [`GHOSTS`], at sizes and places picked from the
/// seed, each kept clear of the writing's measured box.
///
/// Rust only draws the dice; the writing's box exists only once the driver's
/// measuring pass has run (`ckx0`..`cky1`, `ckox`, `ckoy`), so the placing is
/// PostScript. The free board around that box (inflated by a margin) is four
/// regions, top, bottom, left and right; each ghost tries its regions in its
/// own order, at its size and then at smaller ones, takes the first it
/// fits in (and that no earlier ghost occupies), and is dropped when none
/// does: a crowded board has fewer ghosts, never one against the maths.
/// The ghost's box is its real path's (`pathbbox`, tilt and all), padded for
/// the chalk's width and dust. Leaves `ckghostdraw` for the `/Ghost`.
fn ghost_placement(cfg: &Config, w: f64, h: f64) -> String {
    let mut rng = Lcg(cfg.seed as u64 ^ 0x9e37_79b9_7f4a_7c15);
    rng.next();
    let count = 2 + (rng.next() * 2.0) as usize;
    let first = (rng.next() * GHOSTS.len() as f64) as usize;
    let mut out = String::new();
    out.push_str(&format!(
        "/ckgw {} def /ckgh {} def /ckgl {} def\n",
        n(w),
        n(h),
        n(cfg.ledge())
    ));
    out.push_str("/ckgspecs [\n");
    for k in 0..count {
        let tex = GHOSTS[(first + k * 3) % GHOSTS.len()];
        let size = (cfg.size * (0.6 + 0.3 * rng.next())).max(8.0);
        // the top and the bottom of the board first, in turns, where the
        // centred formula seldom is; the sides only when those are full
        let (u, v, flip) = (rng.next(), rng.next(), rng.next() < 0.5);
        let order = match (k % 2 == 0, flip) {
            (true, false) => "[0 1 2 3]",
            (true, true) => "[0 1 3 2]",
            (false, false) => "[1 0 2 3]",
            (false, true) => "[1 0 3 2]",
        };
        let gseed = cfg.seed.rem_euclid(MAX_SEED) + 7 * k as i64 + 9001;
        out.push_str(&format!(
            "  [{} {} {gseed} {} {} {order}]\n",
            ps_string(tex),
            n(size),
            n(u),
            n(v)
        ));
    }
    out.push_str("] def\n");
    out.push_str(GHOST_PLACER);
    out
}

/// The placing half of [`ghost_placement`], in `ckdict` after the measuring
/// pass (and ahead of the writing, which it measures along its path). Each spec is `[tex size seed u v [regions]]`; `ckgplaced` ends as
/// `[tex x y size seed]` for the ghosts that found room.
const GHOST_PLACER: &str = "\
% the writing's box, inflated: ghosts keep outside it, by 0.6 of the
% writing size above and below and 0.9 beside it (a ghost just past the end
% of a row reads as the row going on). The box is that of
% the strokes actually drawn (tilt included): the path the writing is inked
% along. Writing with no ink (a bare space) falls back to the line boxes.
/ckgm cksize 0.6 mul def /ckgmx cksize 0.9 mul def
gsave newpath cklines ckox ckoy ckopts mkalign pop
{ pathbbox } stopped {
  ckox ckx0 add ckoy cky0 add ckox ckx1 add ckoy cky1 add
} if
grestore
/ckgfy1 exch ckgm add def /ckgfx1 exch ckgmx add def
/ckgfy0 exch ckgm sub def /ckgfx0 exch ckgmx sub def
/ckgov ckgw 0.06 mul def /ckglo ckgl cksize 0.1 mul add def
% free regions [x0 y0 x1 y1]: top, bottom, left, right (the top and the
% bottom may hang a little off the sides, as erased writing does)
/ckgreg [
  [ ckgov neg ckgfy1 ckgw ckgov add ckgh ]
  [ ckgov neg ckglo ckgw ckgov add ckgfy0 ]
  [ ckgov neg ckglo ckgfx0 ckgh ]
  [ ckgfx1 ckglo ckgw ckgov add ckgh ]
] def
/ckgbox [ ] def
/ckgplaced [
  ckgspecs {
    /ckgs exch def
    /ckgdone false def
    [ 1 0.82 0.66 0.52 ] {
      ckgdone { pop exit } if
      ckgs 1 get mul round 6 max /ckgsz exch def
      gsave newpath
      ckgs 0 get 0 0 << /Size ckgsz /Seed ckgs 2 get /Irregular 1.3 >> mkpath
      pathbbox grestore
      /ckgby1 exch def /ckgbx1 exch def /ckgby0 exch def /ckgbx0 exch def
      % the box, padded for the chalk's width and dust
      /ckgp ckgsz 0.08 mul 3 add def
      /ckgbw ckgbx1 ckgbx0 sub ckgp 2 mul add def
      /ckgbh ckgby1 ckgby0 sub ckgp 2 mul add def
      ckgs 5 get {
        ckgdone { pop exit } if
        ckgreg exch get aload pop
        /ckgry1 exch def /ckgrx1 exch def /ckgry0 exch def /ckgrx0 exch def
        ckgrx1 ckgrx0 sub ckgbw ge ckgry1 ckgry0 sub ckgbh ge and {
          /ckgx ckgrx0 ckgrx1 ckgrx0 sub ckgbw sub ckgs 3 get mul add def
          /ckgy ckgry0 ckgry1 ckgry0 sub ckgbh sub ckgs 4 get mul add def
          true ckgbox {
            aload pop /ckgoy1 exch def /ckgox1 exch def /ckgoy0 exch def /ckgox0 exch def
            ckgox1 ckgx le ckgox0 ckgx ckgbw add ge or
            ckgoy1 ckgy le or ckgoy0 ckgy ckgbh add ge or
            not { pop false } if
          } forall
          {
            [ ckgs 0 get ckgx ckgbx0 sub ckgp add ckgy ckgby0 sub ckgp add ckgsz ckgs 2 get ]
            /ckgbox [ ckgbox aload pop [ ckgx ckgy ckgx ckgbw add ckgy ckgbh add ] ] def
            /ckgdone true def
          } if
        } if
      } forall
    } forall
  } forall
] def
/ckghostdraw {
  ckgplaced {
    aload pop /ckgsd exch def /ckgsz exch def
    << /Size ckgsz /Seed ckgsd /Irregular 1.3 >> mkpath
  } forall
} bind def
";

/// Render `latex` on a board as `cfg` says, as PNG, SVG or PDF bytes.
pub fn render(latex: &str, cfg: &Config, format: Format) -> Result<Vec<u8>, ChalkError> {
    let d = driver(latex, cfg)?;
    run(&d, format)
}

/// [`render`] under `limits` (issue #701): the whole board is one program
/// run, so the limits cover it as they cover one `pscat` render. A program
/// that passes one comes back as [`ChalkError::Render`] carrying the
/// interpreter's `limitexceeded (steps|time|memory)` report.
pub fn render_with_limits(
    latex: &str,
    cfg: &Config,
    format: Format,
    limits: Limits,
) -> Result<Vec<u8>, ChalkError> {
    let d = driver(latex, cfg)?;
    run_with_limits(&d, format, limits)
}

/// [`render_with_limits`] recording `meta` in the file instead of the default
/// `pscat X.Y.Z` (#1071): [`Metadata::none`](crate::Metadata::none) for no
/// metadata, or entries of the host's own.
pub fn render_with_metadata(
    latex: &str,
    cfg: &Config,
    format: Format,
    limits: Limits,
    meta: &crate::Metadata,
) -> Result<Vec<u8>, ChalkError> {
    let d = driver(latex, cfg)?;
    run_with_metadata(&d, format, limits, meta)
}

/// Run a generated program and return the page in `format`.
pub fn run(d: &Driver, format: Format) -> Result<Vec<u8>, ChalkError> {
    run_with_limits(d, format, Limits::none())
}

/// [`run`] under `limits` (issue #701).
pub fn run_with_limits(d: &Driver, format: Format, limits: Limits) -> Result<Vec<u8>, ChalkError> {
    run_with_metadata(d, format, limits, &crate::Metadata::default())
}

/// [`run_with_limits`] recording `meta` (#1071).
pub fn run_with_metadata(
    d: &Driver,
    format: Format,
    limits: Limits,
    meta: &crate::Metadata,
) -> Result<Vec<u8>, ChalkError> {
    let mut interp =
        Interp::with_page_scaled(d.width, d.height, d.dpi / 72.0).ok_or_else(|| {
            ChalkError::Config(format!("unusable page size {}x{}", d.width, d.height))
        })?;
    interp.set_metadata(meta.clone());
    match format {
        Format::Png => {}
        Format::Svg => interp.enable_svg(),
        Format::Pdf => {
            interp.enable_pdf();
            let (title, author) = crate::pdf::scan_document_info(d.source.as_bytes());
            interp.gfx_mut().set_pdf_info(title, author);
        }
    }
    if d.transparent {
        interp.gfx_mut().set_transparent_background();
    }
    interp
        .set_limits(limits)
        .map_err(|e| ChalkError::Config(e.to_string()))?;
    // Nothing the program prints may reach the caller's stdout: an MCP
    // server speaks JSON-RPC on it.
    interp.capture_stdout();
    if let Err(e) = interp.run_source(d.source.as_bytes()) {
        return Err(d
            .explain(interp.captured_stdout(), &e)
            .unwrap_or_else(|| ChalkError::Render(interp.error_report(&e))));
    }
    let missing = || ChalkError::Render("the program produced no page".into());
    match format {
        Format::Png => interp
            .pages()
            .first()
            .ok_or_else(missing)?
            .to_png_with(meta)
            .map_err(|e| ChalkError::Render(format!("PNG encoding: {e}"))),
        Format::Svg => interp
            .svg_pages()
            .and_then(|p| p.into_iter().next())
            .map(String::into_bytes)
            .ok_or_else(missing),
        // Under the memory limit too (#1107): a refusal reads as the
        // limit error a run that passed it reports.
        Format::Pdf => match interp.pdf_document_limited() {
            Some(Ok(doc)) => Ok(doc),
            Some(Err(crate::pdf::PdfWriteError::Memory)) => Err(ChalkError::Render(
                interp.error_report(&crate::PsError::MemoryExceeded),
            )),
            Some(Err(e)) => Err(ChalkError::Render(format!("PDF output: {e}"))),
            None => Err(missing()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(s: &str) -> Vec<String> {
        lines(s).unwrap()
    }

    #[test]
    fn rows_split_only_at_top_level_breaks() {
        assert_eq!(l(r"a &= b \\ c &= d"), ["a &= b", "c &= d"]);
        assert_eq!(l(r"a \\* b \\[2pt] c\\"), ["a", "b", "c"]);
        // a bracket after `\\` is spacing only when it holds a length (#936)
        assert_eq!(l(r"a \\ [x,y] = 0"), ["a", "[x,y] = 0"]);
        assert_eq!(
            l(r"i\hbar \\ [\hat{x},\hat{p}] = i\hbar"),
            [r"i\hbar", r"[\hat{x},\hat{p}] = i\hbar"]
        );
        assert_eq!(l(r"a \\ [\pi] = 0"), ["a", r"[\pi] = 0"]);
        assert_eq!(l(r"a \\[1] b"), ["a", "[1] b"]);
        assert_eq!(l("a \\\\\n[2pt] b"), ["a", "b"]);
        assert_eq!(l(r"a \\*[ -1.5 em ] b \\ [3,5mm] c"), ["a", "b", "c"]);
        assert_eq!(l(r"a \\[0.5\baselineskip] b \\[\jot] c"), ["a", "b", "c"]);
        assert_eq!(l(r"a \\[2truept] b"), ["a", "b"]);
        assert_eq!(
            l(r"a \\[\abovedisplayskip] b \\[0.1\textheight] c \\[-\arraycolsep] d"),
            ["a", "b", "c", "d"]
        );
        assert_eq!(
            l(r"a \\[\unitlength] b \\[2\fboxrule] c \\[\lineskiplimit] d"),
            ["a", "b", "c", "d"]
        );
        assert_eq!(
            l(r"a \\[\dimexpr 2pt+1pt\relax] b \\[\dimen0] c \\[0.5\skip12] d"),
            ["a", "b", "c", "d"]
        );
        assert_eq!(l(r"a \\[-\dimexpr 2pt+1pt\relax] b"), ["a", "b"]);
        assert_eq!(l(r"a \\ [x_0] = 1"), ["a", "[x_0] = 1"]);
        assert_eq!(
            l(r"a \\ [\alpha, \beta] = 0"),
            ["a", r"[\alpha, \beta] = 0"]
        );
        assert_eq!(
            l(r"a \\[2pt plus 1pt minus .5pt] b \\[0pt plus 1fil] c"),
            ["a", "b", "c"]
        );
        assert_eq!(l(r"a \\[2pt plus x] b"), ["a", "[2pt plus x] b"]);
        // inside display delimiters too
        assert_eq!(l(r"\[ a \\ [x,y] \]"), ["a", "[x,y]"]);
        assert_eq!(
            l(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix} = M"),
            [r"\begin{pmatrix} a & b \\ c & d \end{pmatrix} = M"]
        );
        assert_eq!(
            l(r"f = \begin{cases} 1 \\ 0 \end{cases} \\ g = 2"),
            [r"f = \begin{cases} 1 \\ 0 \end{cases}", "g = 2"]
        );
        assert_eq!(
            l(r"\sum_{\substack{i<m \\ j<n}} a"),
            [r"\sum_{\substack{i<m \\ j<n}} a"]
        );
        // escaped braces are not grouping
        assert_eq!(l(r"\{ a \\ b \}"), [r"\{ a", r"b \}"]);
    }

    #[test]
    fn row_spacing_inside_matrices_goes_too() {
        // the same rule as at the top level (issue #950)
        assert_eq!(
            l(r"\begin{pmatrix} a & b \\[4pt] c & d \end{pmatrix}"),
            [r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}"]
        );
        assert_eq!(
            l(r"f = \begin{cases} 1 \\*[0.5\baselineskip] 0 \\* 2 \end{cases} \\[2pt] g"),
            [r"f = \begin{cases} 1 \\ 0 \\ 2 \end{cases}", "g"]
        );
        assert_eq!(
            l(r"\sum_{\substack{i<m \\ [2pt] j<n}} a"),
            [r"\sum_{\substack{i<m \\ j<n}} a"]
        );
        // a bracket that holds no length is the next row's content
        assert_eq!(
            l(r"\begin{bmatrix} a \\ [x,y] \\[1] \\[\pi] \end{bmatrix}"),
            [r"\begin{bmatrix} a \\ [x,y] \\[1] \\[\pi] \end{bmatrix}"]
        );
        // an unclosed bracket, a control word, a row break at the very end
        assert_eq!(
            l(r"\begin{vmatrix} a \\[2pt \end{vmatrix}"),
            [r"\begin{vmatrix} a \\[2pt \end{vmatrix}"]
        );
        let drop = |s: &str| drop_row_break_options(&Src::new(s)).s;
        assert_eq!(drop(r"\alpha\\[2pt]"), r"\alpha\\");
        assert_eq!(drop(r"é\\[2pt]ü \,"), r"é\\ü \,");
        assert_eq!(drop("\\"), "\\");
    }

    #[test]
    fn wrappers_comments_and_labels_go() {
        assert_eq!(l("$x^2$"), ["x^2"]);
        assert_eq!(l("$$x^2$$"), ["x^2"]);
        assert_eq!(l(r"\[ x^2 \]"), ["x^2"]);
        assert_eq!(
            l("\\begin{align*}\n a &= b \\label{eq:1} \\\\\n c &= d \\notag\n\\end{align*}"),
            ["a &= b", "c &= d"]
        );
        assert_eq!(l("x % a comment\n+ y"), ["x  + y"]);
        assert_eq!(l(r"50\% = \frac12"), [r"50\% = \frac12"]);
        // a nested environment is not a wrapper, nor one that doesn't close the input
        assert_eq!(
            l(r"\left\{ \begin{aligned} a \\ b \end{aligned} \right."),
            [r"\left\{ \begin{aligned} a \\ b \end{aligned} \right."]
        );
        assert_eq!(
            l(r"\begin{aligned} a \end{aligned} + \begin{aligned} b \end{aligned}"),
            [r"\begin{aligned} a \end{aligned} + \begin{aligned} b \end{aligned}"]
        );
        assert_eq!(lines("  % only a comment\n \\\\ "), Err(ChalkError::Empty));
        // pasted text: a BOM, zero-width and non-breaking spaces
        assert_eq!(l("\u{feff}x\u{a0}=\u{2009}1\u{200b}"), ["x = 1"]);
        assert_eq!(lines(""), Err(ChalkError::Empty));
    }

    #[test]
    fn gather_rows_centre_and_everything_else_aligns() {
        let a = |s: &str| layout(s).unwrap().1;
        let gather = "a = b \\\\ ccc + d = e";
        for env in ["gather", "gather*", "gathered"] {
            assert_eq!(
                a(&format!("\\begin{{{env}}} {gather} \\end{{{env}}}")),
                RowAlign::Center
            );
        }
        // equation only holds a display; math delimiters go first
        assert_eq!(
            a(&format!(
                "\\begin{{equation}}\\begin{{gathered}} {gather} \\end{{gathered}}\\end{{equation}}"
            )),
            RowAlign::Center
        );
        assert_eq!(
            a(&format!(
                "$$\\begin{{gathered}} {gather} \\end{{gathered}}$$"
            )),
            RowAlign::Center
        );
        // the innermost environment that sets rows decides
        assert_eq!(
            a(&format!(
                "\\begin{{gather}}\\begin{{aligned}} {gather} \\end{{aligned}}\\end{{gather}}"
            )),
            RowAlign::Relation
        );
        assert_eq!(
            a(&format!(
                "\\begin{{aligned}}\\begin{{gathered}} {gather} \\end{{gathered}}\\end{{aligned}}"
            )),
            RowAlign::Center
        );
        // align, aligned, split, none, and a gather that does not wrap the input
        for tex in [
            format!("\\begin{{align*}} {gather} \\end{{align*}}"),
            format!("\\begin{{aligned}} {gather} \\end{{aligned}}"),
            format!("\\begin{{split}} {gather} \\end{{split}}"),
            format!("\\begin{{equation}} {gather} \\end{{equation}}"),
            gather.to_string(),
            r"\begin{gather} a \end{gather} + b \\ c".to_string(),
        ] {
            assert_eq!(a(&tex), RowAlign::Relation, "{tex}");
        }
    }

    #[test]
    fn the_escaped_literals_are_not_delimiters_comments_or_columns() {
        // issue #1160: \$ \% \& \# \_ are characters, not the delimiter,
        // comment, alignment or subscript mark each is bare
        assert_eq!(l(r"50\% of \$5"), [r"50\% of \$5"]);
        assert_eq!(l(r"R\&D"), [r"R\&D"]);
        assert_eq!(l(r"a\_b \#1"), [r"a\_b \#1"]);
        assert_eq!(l(r"$\$5$"), [r"\$5"]);
        assert_eq!(l(r"\(50\%\)"), [r"50\%"]);
        // a real comment still goes
        assert_eq!(l("50\\% % tail"), [r"50\%"]);
        assert_eq!(l("a \\\\ b\\% % note"), ["a", r"b\%"]);
        // no alignment column from \&: one row of three atoms
        assert_eq!(l(r"x \& y \\ z"), [r"x \& y", "z"]);
    }

    #[test]
    fn several_math_pairs_are_joined_and_bad_ones_named() {
        // the issue's input, in each delimiter form
        assert_eq!(l(r"\(a\) + \(b\)"), ["a  +  b"]);
        assert_eq!(l(r"\[a\] \[b\]"), ["a   b"]);
        assert_eq!(l("$a$ + $b$"), ["a  +  b"]);
        assert_eq!(l("$$a$$ + $$b$$"), ["a  +  b"]);
        // adjacent pairs stay apart: `\alpha` + `b`, not `\alphab`
        assert_eq!(l(r"\(\alpha\)\(b\)"), [r"\alpha  b"]);
        // single pairs and nesting come out as before
        assert_eq!(l(r"\(a\)"), ["a"]);
        assert_eq!(l("$$x$$"), ["x"]);
        assert_eq!(l(r"\[ \(x\) \]"), ["x"]);
        assert_eq!(l(r"\[ x \\ y \]"), ["x", "y"]);
        // not delimiters: a row break then a bracket, `\right)`, an escaped dollar
        assert_eq!(l(r"\( a \\ (b) \)"), ["a", "(b)"]);
        assert_eq!(l(r"\[ \left( a \right) \]"), [r"\left( a \right)"]);
        assert_eq!(l(r"\( a \$ \)"), [r"a \$"]);
        // plain input with no delimiter is left alone
        assert_eq!(l(r"a \\(b)"), ["a", "(b)"]);
        assert_eq!(l(r"a \$ b"), [r"a \$ b"]);
        let e = |s: &str| lines(s).unwrap_err();
        let msg = |s: &str| e(s).to_string();
        assert_eq!(e(r"\(a\) + \(b").code(), "unclosed_math_delimiter");
        assert_eq!(
            msg(r"\(a\) + \(b"),
            r"math delimiter \( is never closed: end it with \) at 1:9"
        );
        assert_eq!(e("$a$ + $b").code(), "unclosed_math_delimiter");
        assert_eq!(e(r"1 + 2\)").code(), "unmatched_math_delimiter");
        assert_eq!(e(r"\(a\]").code(), "unmatched_math_delimiter");
        assert_eq!(e(r"\(x\) where \(y\)").code(), "text_outside_math");
        assert!(msg(r"\(x\) where \(y\)").starts_with("text outside the math delimiters (w"));
        // `\left\(` is mathkit's to name, not a pair; `\text{..}` outside a pair is fine
        assert_eq!(l(r"\left\( b \right\)"), [r"\left\( b \right\)"]);
        assert_eq!(l(r"a \left\( b"), [r"a \left\( b"]);
        assert_eq!(l(r"\(a\) \text{and} \(b\)"), [r"a  \text{and}  b"]);
        assert_eq!(l(r"\(x\) = α"), ["x  = α"]);
        // control words outside a pair are math, not text
        assert_eq!(l(r"\(a\) \quad \(b\)"), [r"a  \quad  b"]);
        assert_eq!(msg("$$a$$ $b").lines().count(), 1);

        // a bare `$` in plain input is an unclosed delimiter, as in LaTeX
        // (issue #718): it used to be dropped without a word
        for tex in ["a $ b", "x = 5$", "$ a", "a $$ b", "a + $b"] {
            assert_eq!(e(tex).code(), "unclosed_math_delimiter", "{tex}");
        }
        assert_eq!(
            msg("x = 5$"),
            r#"math delimiter $ is never closed: end it with $ at 1:6 (LaTeX also stops with "Missing $ inserted")"#
        );
        // a pair in the middle leaves the words around it outside it
        assert_eq!(e("a $x$ b").code(), "text_outside_math");
        // the pairs are judged before the words: the stray `$` is named
        assert_eq!(e(r"\(x\) where $").code(), "unclosed_math_delimiter");
        // the message names the whole word and says how to write it
        assert_eq!(
            msg(r"\(x\) where \(y\)"),
            r"text outside the math delimiters (where...): a board sets only the formula, so put words inside one pair as \text{...} (\(x \text{ where } y\)), or move them out at 1:7"
        );
        // the \big family fences a delimiter like \left and \right
        for fence in [
            "big", "bigl", "bigr", "bigm", "Big", "Bigl", "bigg", "biggr", "Bigg", "Biggm",
        ] {
            let tex = format!(r"\{fence}\( b \{fence}\)");
            assert_eq!(l(&tex), std::slice::from_ref(&tex), "{tex}");
        }
        assert_eq!(l(r"\bigl\lbrace a"), [r"\bigl\lbrace a"]);
    }

    #[test]
    fn the_string_literal_escapes_the_three_metacharacters() {
        assert_eq!(ps_string(r"\frac{(a)}{b}"), r"(\\frac{\(a\)}{b})");
        assert_eq!(ps_string("α"), "(α)");
    }

    #[test]
    fn numbers_print_plain() {
        assert_eq!(n(56.0), "56");
        assert_eq!(n(0.048), "0.048");
        assert_eq!(n(-0.0), "0");
        assert_eq!(n(1e-7), "0.0000001");
    }

    #[test]
    fn config_reads_every_group_and_refuses_unknown_keys() {
        let c = Config::from_json(
            r#"{"layout": {"size": 40, "irregular": 0, "align": "left", "width": 600},
                "chalk": {"color": "yellow", "tilt": 30, "width": 2},
                "board": {"tone": [0.1, 0.2, 0.15], "ghosting": false, "swipes": 0},
                "seed": 7, "hand": "strokeglyphs"}"#,
        )
        .unwrap();
        assert_eq!(c.size, 40.0);
        assert_eq!(c.align, Align::Left);
        assert_eq!(c.color, "yellow");
        assert_eq!(c.stroke_width, Some(2.0));
        let b = c.board.unwrap();
        assert_eq!(b.tone, Tone::Rgb([0.1, 0.2, 0.15]));
        assert_eq!((b.ghosting, b.swipes, b.haze), (0.0, 0, 0.4));
        assert_eq!(c.seed, 7);
        assert!(
            Config::from_json(r#"{"board": false}"#)
                .unwrap()
                .board
                .is_none()
        );
        for (bad, says) in [
            (r#"{"colour": "red"}"#, "unknown key colour"),
            (r#"{"layout": {"sise": 3}}"#, "unknown key layout.sise"),
            (
                r#"{"chalk": {"color": "mauve"}}"#,
                "chalk.color must be one of",
            ),
            (
                r#"{"layout": {"size": 0}}"#,
                "layout.size must be a number above 0",
            ),
            (r#"{"layout": {"size": "big"}}"#, "layout.size"),
            (
                r#"{"board": {"swipes": 2.5}}"#,
                "board.swipes must be a whole number",
            ),
            (r#"{"board": {"tone": "chalk"}}"#, "board.tone must be"),
            (r#"{"seed": 1e12}"#, "seed must be a whole number"),
            (r#"{"hand": "cursive"}"#, "only \"strokeglyphs\""),
            (r#"{"layout": {"align": "right"}}"#, "layout.align"),
            ("[1]", "config must be an object"),
            ("{", "not valid JSON"),
        ] {
            let e = Config::from_json(bad).unwrap_err().to_string();
            assert!(e.contains(says), "{bad}: {e}");
        }
    }

    #[test]
    fn a_config_built_in_rust_is_checked_too() {
        for (cfg, says) in [
            (
                Config {
                    color: "red",
                    ..Config::default()
                },
                "chalk.color",
            ),
            (
                Config {
                    size: f64::NAN,
                    ..Config::default()
                },
                "layout.size",
            ),
            (
                Config {
                    tilt: f64::INFINITY,
                    ..Config::default()
                },
                "chalk.tilt",
            ),
            (
                Config {
                    hand: 1.5,
                    ..Config::default()
                },
                "chalk.hand",
            ),
            (
                Config {
                    seed: i64::MAX,
                    ..Config::default()
                },
                "seed",
            ),
            (
                Config {
                    board: Some(Board {
                        tone: Tone::Rgb([0.0, 2.0, 0.0]),
                        ..Board::default()
                    }),
                    ..Config::default()
                },
                "board.tone",
            ),
        ] {
            let e = driver("x", &cfg).unwrap_err().to_string();
            assert!(e.contains(says), "{says}: {e}");
        }
        assert!(Config::default().check().is_ok());
    }

    #[test]
    fn a_page_with_no_room_is_refused() {
        let c = Config::from_json(r#"{"layout": {"width": 60, "margin": 40}}"#).unwrap();
        let e = driver("x", &c).unwrap_err().to_string();
        assert!(e.contains("leaves no room"), "{e}");
    }

    /// Where a row's byte came from, through every stage that rewrites the
    /// input (issue #1080): comments, wrappers, labels, delimiters, row
    /// breaks and their options, and non-ASCII spaces.
    #[test]
    fn a_problem_is_put_back_at_its_line_and_column_in_the_input() {
        let place = |tex: &str, row: usize, needle: &str| {
            let (rows, _) = layout(tex).unwrap();
            let k = rows[row].s.find(needle).expect("needle in the row");
            let p = Problem::at(tex, rows[row].origin(k), "x", needle);
            (p.line, p.column, p.offset)
        };
        // plain, and after a comment line with the same word in it
        assert_eq!(place(r"a \aleph", 0, r"\aleph"), (1, 3, 2));
        assert_eq!(place("% \\aleph ö\na \\aleph", 0, r"\aleph"), (2, 3, 14));
        // wrappers, a label, row breaks with options, a non-ASCII space
        let tex = "\\begin{align}\n  a &= b \\label{l}\\\\[2pt]\n  c\u{a0}&= \\beth\n\\end{align}";
        assert_eq!(place(tex, 0, "a &= b"), (2, 3, tex.find("a &= b").unwrap()));
        assert_eq!(place(tex, 1, r"\beth"), (3, 8, tex.find(r"\beth").unwrap()));
        // delimiters replaced by spaces, a multi-byte character before it
        assert_eq!(place(r"\(é\) + \(\gamma \foo\)", 0, r"\foo"), (1, 18, 18));
        // columns count characters, offsets bytes
        let p = Problem::at("é é\nü ☃", 9, "x", "☃");
        assert_eq!((p.line, p.column), (2, 3));
        // a problem past the end is at the end
        let (rows, _) = layout("ab").unwrap();
        assert_eq!(rows[0].origin(9), 2);
        // also when the row ends in a multi-byte character
        for (tex, line, column) in [("a \\\n x^{α", 2, 6), ("☃", 1, 2)] {
            let (rows, _) = layout(tex).unwrap();
            let end = rows.last().unwrap();
            let p = Problem::at(tex, end.origin(end.s.len()), "x", "");
            assert_eq!(
                (p.line, p.column, p.offset),
                (line, column, tex.len()),
                "{tex:?}"
            );
        }
    }

    #[test]
    fn the_hints_say_what_to_write_instead() {
        let say = |kind: &str, token: &str| Problem::at("", 0, kind, token).message();
        assert_eq!(
            say("unsupported-character", "ö"),
            "unsupported character: ö (U+00F6) (write oe for it)"
        );
        assert!(say("unsupported-character", "é").ends_with("(write the plain letter)"));
        assert_eq!(
            say("unsupported-character", "日"),
            "unsupported character: 日 (U+65E5)"
        );
        assert!(say("unsupported-command", "\\\"").contains("accents are not drawn"));
        assert!(say("unsupported-character", "`").contains("opening quote"));
    }

    #[test]
    fn a_delimiter_problem_carries_its_place() {
        let at = |tex: &str| match lines(tex).unwrap_err() {
            ChalkError::Problems(p) => (p[0].kind.clone(), p[0].line, p[0].column),
            e => panic!("{e:?}"),
        };
        assert_eq!(at("a\n  x = 5$"), ("unclosed-math-delimiter".into(), 2, 8));
        assert_eq!(at(r"\(a\) where"), ("text-outside-math".into(), 1, 7));
        assert_eq!(at("1 +\n2\\)"), ("unmatched-math-delimiter".into(), 2, 2));
    }

    #[test]
    fn problems_read_back_from_the_programs_output() {
        let d = driver("a \\aleph \\\\\nb ☃", &Config::default()).unwrap();
        let out = "CKPROBLEM\t0\t2\t8\tunsupported-command\t\\aleph\nstray line\n\
                   CKPROBLEM\t1\t2\t5\tunsupported-character\t\n\
                   CKPROBLEM\t0\t9\t9\tmissing-closing-brace\t\n";
        let ps = d.problems(out.as_bytes());
        assert_eq!(ps.len(), 3, "{ps:?}");
        // the offending text is cut from the input, not taken from the print
        assert_eq!(
            (&ps[0].token[..], ps[0].line, ps[0].column),
            (r"\aleph", 1, 3)
        );
        // rows are the input's lines here: one row each
        assert_eq!((&ps[1].token[..], ps[1].line, ps[1].column), ("☃", 2, 3));
        let e = ChalkError::Problems(ps.clone());
        assert_eq!(e.code(), "unsupported_command");
        let shown = e.to_string();
        assert!(
            shown.starts_with("3 problems in the LaTeX (line:column):\n  1:3  "),
            "{shown}"
        );
        assert!(
            shown.contains("\n  2:3  unsupported character: ☃ (U+2603)\n"),
            "{shown}"
        );
        // one problem is one line; none printed is mathkit's own error
        let one = ChalkError::Problems(ps[..1].to_vec()).to_string();
        assert!(
            one.starts_with(r"unsupported LaTeX command \aleph at 1:3 ("),
            "{one}"
        );
        assert_eq!(one.lines().count(), 1);
        let err = PsError::Undefined(r"mk-unsupported-command:\aleph".into());
        assert_eq!(d.explain(b"", &err), explain(&err));
        assert_eq!(d.explain(out.as_bytes(), &err), Some(e));
        assert_eq!(d.explain(out.as_bytes(), &PsError::Typecheck), None);
    }

    #[test]
    fn mathkit_errors_become_named_latex_errors() {
        let e = explain(&PsError::Undefined(r"mk-unsupported-command:\aleph".into())).unwrap();
        assert_eq!(e.code(), "unsupported_command");
        assert!(
            e.to_string()
                .starts_with(r"unsupported LaTeX command \aleph")
        );
        let e = explain(&PsError::Undefined("mk-unsupported-character:@".into())).unwrap();
        assert_eq!(e.to_string(), "unsupported character: @");
        let e = explain(&PsError::Undefined("mk-missing-closing-brace".into())).unwrap();
        assert_eq!(e.to_string(), "LaTeX error: missing closing brace");
        let e = explain(&PsError::Undefined(
            "mk-unsupported-character:\u{2603}".into(),
        ))
        .unwrap();
        assert_eq!(e.to_string(), "unsupported character: \u{2603} (U+2603)");
        assert!(explain(&PsError::Undefined("foo".into())).is_none());
        assert!(explain(&PsError::Typecheck).is_none());
    }

    #[test]
    fn chalk_hand_is_asked_for_and_left_out_otherwise() {
        let plain = driver(r"\frac{1}{2}", &Config::default()).unwrap().source;
        assert!(!plain.contains("/Hand"), "{plain}");
        let mut c = Config::default();
        c.apply(&serde_json::json!({"chalk": {"hand": 0.5}}))
            .unwrap();
        assert_eq!(c.hand, 0.5);
        let by_hand = driver(r"\frac{1}{2}", &c).unwrap().source;
        assert!(
            by_hand.contains(" /Dust 0.5 /Hand 0.5 >> dcchalk"),
            "{by_hand}"
        );
        // an explicit zero is the default: the very same program
        c.apply(&serde_json::json!({"chalk": {"hand": 0}})).unwrap();
        assert_eq!(driver(r"\frac{1}{2}", &c).unwrap().source, plain);
        // the top-level `hand` stays the reserved lettering face
        for bad in [
            r#"{"chalk": {"hand": 1.5}}"#,
            r#"{"chalk": {"hand": "wild"}}"#,
        ] {
            let e = Config::from_json(bad).unwrap_err().to_string();
            assert!(e.contains("chalk.hand"), "{e}");
        }
    }

    #[test]
    fn the_driver_is_deterministic_and_carries_no_raw_input() {
        let c = Config::default();
        let tex = r"x) showpage (\frac{1}{2}";
        let a = driver(tex, &c).unwrap();
        assert_eq!(a, driver(tex, &c).unwrap());
        assert!(
            a.source.contains(r"(x\) showpage \(\\frac{1}{2})"),
            "{}",
            a.source
        );
    }
}
