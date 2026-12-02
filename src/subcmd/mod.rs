//! The tool subcommands: `pscat handwrite`, `pscat typewrite` and
//! `pscat photo-etch` (issue #600), ports of `scripts/handwrite.sh`,
//! `scripts/typewrite.sh` and `scripts/photo_etch.sh`; and `pscat chalk`
//! (issue #555), a front over the `pscat::chalk` driver generator; and
//! `pscat lib` (issue #1056), which installs a library of your own where
//! `(lib/NAME/x.ps) run` finds it, and lists what is installed; and
//! `pscat sheet` (issue #693), a labelled review sheet of several files at
//! several sizes, which composes finished renders rather than driving a library.
//!
//! Each builds a PostScript *driver* (the library's bytes followed by an
//! options dictionary and one call into the library) and renders it
//! through the same headless path as `pscat --png out file.ps`
//! (`run_headless` / `finish_headless`), so the output bytes are those the
//! script produced. The library comes from the resource resolver
//! (`pscat::paths`), i.e. the copy compiled into the binary unless a
//! checkout or `$PSCAT_HOME` says otherwise: nothing here needs a checkout,
//! bash, awk or sed, which is what makes the subcommands (and the MCP
//! server that calls them) work from a bare install, on Windows too.
//!
//! The scripts are thin wrappers over these now. What the scripts spliced
//! into the driver unchecked (`handwrite.sh`'s `--ink`, `--size`, ...) is
//! validated here: a numeric option must be a plain number, and the token
//! the user typed is what lands in the driver (`36` and `36.0` are an
//! integer and a real in PostScript, and the library may care).

use std::process::ExitCode;

use pscat::{Interp, Limits};

use crate::Options;

mod chalk;
mod handwrite;
mod lib_pkg;
mod photo_etch;
mod sheet;
mod typewrite;

/// Run the subcommand named by the first argument, or `None` if it names
/// none (the caller falls through to the flag CLI). A file literally named
/// `handwrite` is reached as `./handwrite`.
///
/// The subcommands take their arguments as text (#1597): one that is not
/// UTF-8 ends the run with the usage status (2) and a message, before the
/// subcommand sees any of them. A file name that is not UTF-8 works with the
/// flag CLI (`pscat FILE.ps`), not with these.
pub(crate) fn dispatch(argv: &[std::ffi::OsString]) -> Option<ExitCode> {
    let first = argv.first()?.to_str()?;
    let run: fn(Args) -> Result<(), Failure> = match first {
        "handwrite" => handwrite::run,
        "typewrite" => typewrite::run,
        "photo-etch" => photo_etch::run,
        "chalk" => chalk::run,
        "sheet" => sheet::run,
        "lib" => lib_pkg::run,
        _ => return None,
    };
    let cmd = first;
    let rest = match crate::text_args(&argv[1..]) {
        Ok(rest) => rest,
        Err(e) => return Some(crate::usage_failure(cmd, e)),
    };
    let args = Args {
        rest: rest.into_iter(),
    };
    Some(match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Done) => ExitCode::SUCCESS,
        Err(Failure::Silent) => ExitCode::FAILURE,
        Err(Failure::Usage(msg, usage)) => {
            eprintln!("pscat {cmd}: {msg}");
            eprintln!();
            eprintln!("{usage}");
            ExitCode::FAILURE
        }
        Err(Failure::Msg(msg)) => {
            eprintln!("pscat {cmd}: {msg}");
            ExitCode::FAILURE
        }
    })
}

/// Why a subcommand stopped.
pub(crate) enum Failure {
    /// `--help` printed its text; not an error.
    Done,
    /// Already reported on stderr (an interpreter error report, a write error).
    Silent,
    /// A bad option or value: the message, then the usage text.
    Usage(String, &'static str),
    /// A runtime problem: the message.
    Msg(String),
}

/// The arguments after the subcommand name.
pub(crate) struct Args {
    rest: std::vec::IntoIter<String>,
}

impl Args {
    pub(crate) fn next(&mut self) -> Option<String> {
        self.rest.next()
    }

    /// The value after `flag`.
    pub(crate) fn value(&mut self, flag: &str) -> Result<String, String> {
        self.rest
            .next()
            .ok_or_else(|| format!("missing value after {flag}"))
    }

    /// Everything not yet consumed.
    pub(crate) fn remaining(&mut self) -> Vec<String> {
        self.rest.by_ref().collect()
    }
}

/// `s` if it is a plain decimal number (`36`, `-15`, `0.55`, `.5`, `1.`):
/// the one shape that is a PostScript number and nothing else, so a value
/// spliced into a driver cannot carry code.
pub(crate) fn number<'a>(flag: &str, s: &'a str) -> Result<&'a str, String> {
    let body = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = match body.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (body, None),
    };
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let ok = digits(int)
        && frac.is_none_or(digits)
        && (!int.is_empty() || frac.is_some_and(|f| !f.is_empty()));
    if ok {
        Ok(s)
    } else {
        Err(format!("{flag} needs a number, got: {s}"))
    }
}

/// `R,G,B`: three numbers, returned as the driver's `a b c`.
pub(crate) fn rgb(flag: &str, s: &str) -> Result<String, String> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("{flag} needs R,G,B, got: {s}"));
    }
    for p in &parts {
        number(flag, p).map_err(|_| format!("{flag} needs R,G,B numbers, got: {s}"))?;
    }
    Ok(parts.join(" "))
}

/// A page dimension in points: `--page`'s own limits (1..8000, whole).
pub(crate) fn page_dim(flag: &str, s: &str) -> Result<u32, String> {
    s.parse::<u32>()
        .ok()
        .filter(|n| (1..=8000).contains(n))
        .ok_or_else(|| format!("{flag} must be a whole number of points, 1..8000, got: {s}"))
}

/// `--max-pixels N`: a whole number, 1..=64000000 (8000 x 8000, the
/// interpreter's own ceiling, so a larger value could never matter).
pub(crate) fn max_pixels(s: &str) -> Result<u64, String> {
    s.parse::<u64>()
        .ok()
        .filter(|n| (1..=64_000_000).contains(n))
        .ok_or_else(|| format!("--max-pixels must be a whole number 1..64000000, got: {s}"))
}

/// `--dpi`, with the flag CLI's own range.
pub(crate) fn dpi(s: &str) -> Result<f32, String> {
    s.parse::<f32>()
        .ok()
        .filter(|d| (9.0..=1200.0).contains(d))
        .ok_or_else(|| format!("invalid --dpi value: {s} (expected 9..1200)"))
}

/// The bytes of a PostScript string literal's contents: `\`, `(` and `)`
/// backslash-escaped, everything else (newlines included) as it is.
/// Octal escapes are deliberately not used for control characters: pscat's
/// lexer reads a raw CR (or CRLF) in a literal as a newline while `\015`
/// stays a CR, so the string would change.
pub(crate) fn ps_escape(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    for &b in bytes {
        if matches!(b, b'\\' | b'(' | b')') {
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}

/// A library's bytes through the resolver, e.g. `lib/handscript.ps`.
pub(crate) fn library(name: &str) -> Result<Vec<u8>, Failure> {
    pscat::paths::open(name)
        .map(|r| r.bytes.into_owned())
        .ok_or_else(|| Failure::Msg(format!("missing library file: {name}")))
}

/// What a subcommand puts on every interpreter it builds: the execution
/// limits (`--max-steps`, `--max-time`, `--max-memory`; issue #701) and the
/// read confinement (`--read-root`, `--confine-reads`; issue #763).
///
/// The limits are **per program run**, as the flag CLI's are: each
/// interpreter a subcommand builds gets the whole budget, and the step
/// count, the clock and the heap baseline start again with the next. A run
/// is not a page, so a multi-page document is one run. `handwrite`,
/// `typewrite` and `photo-etch` run two programs (a measuring pass that
/// sizes the page, then the render) and give each the full limits, so their
/// worst case is about twice `--max-time`; `sheet` runs one program per cell.
#[derive(Clone, Default)]
pub(crate) struct Confine {
    /// `--meta` and `--no-meta` (#1071), for what the render writes.
    pub(crate) meta: MetaFlags,
    /// `Some` confines reads to these directories (none: only the embedded
    /// `lib/`); `None` leaves reads open.
    pub(crate) read_roots: Option<Vec<String>>,
    /// None by default (a bare run is unlimited, as ever).
    pub(crate) limits: Limits,
}

impl Confine {
    /// Put the limits and the read confinement on a fresh `interp`.
    pub(crate) fn apply(&self, interp: &mut Interp) -> Result<(), Failure> {
        // `set_limits` refuses only when the tracking allocator is missing,
        // and this binary declares it.
        interp
            .set_limits(self.limits)
            .map_err(|e| Failure::Msg(e.to_string()))?;
        match &self.read_roots {
            Some(dirs) => interp
                .set_read_roots(dirs)
                .map_err(|e| Failure::Msg(format!("--read-root: {e}"))),
            None => Ok(()),
        }
    }
}

/// `--meta KEY=VALUE` (repeatable) and `--no-meta` (#1071): what the files a
/// subcommand writes record about where they came from.
#[derive(Clone, Default)]
pub(crate) struct MetaFlags {
    meta: pscat::Metadata,
    none: bool,
}

impl MetaFlags {
    /// Take `arg` if it is `--meta` or `--no-meta`. `Ok(false)`: neither.
    pub(crate) fn take(&mut self, arg: &str, args: &mut Args) -> Result<bool, String> {
        match arg {
            "--meta" => {
                let pair = args.value(arg)?;
                self.meta
                    .set_pair(&pair)
                    .map_err(|e| format!("--meta {pair}: {e} (expected KEY=VALUE)"))?;
            }
            "--no-meta" => self.none = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The metadata to write; an error when both flags were given.
    pub(crate) fn resolve(&self) -> Result<pscat::Metadata, String> {
        match (self.none, self.meta.entries().is_empty()) {
            (false, _) => Ok(self.meta.clone()),
            (true, true) => Ok(pscat::Metadata::none()),
            (true, false) => Err("--meta and --no-meta contradict each other; give one".into()),
        }
    }
}

/// Take `arg` as `--max-steps`, `--max-time` or `--max-memory` (the value
/// is the next argument), updating `limits`. `Ok(false)`: not a limit flag.
pub(crate) fn take_limit_flag(
    limits: &mut Limits,
    arg: &str,
    args: &mut Args,
) -> Result<bool, String> {
    if !crate::is_limit_flag(arg) {
        return Ok(false);
    }
    crate::limit_flag(limits, arg, &args.value(arg)?)?;
    Ok(true)
}

/// Run a measuring program (`hs-linecount`, `tw-pageheight`, `et-dims`)
/// headlessly on a fresh default page and return what it printed. A fresh
/// interpreter, as the scripts' separate `pscat --headless` run was: the
/// real render must not inherit its random state. `confine` is its own run:
/// the limits and read roots apply to it as to the render after it.
pub(crate) fn measure(source: &[u8], confine: &Confine) -> Result<String, Failure> {
    let mut interp = Interp::new();
    confine.apply(&mut interp)?;
    interp.capture_stdout();
    if let Err(e) = interp.run_source(source) {
        eprintln!("{}", interp.error_report(&e));
        return Err(Failure::Silent);
    }
    Ok(String::from_utf8_lossy(interp.captured_stdout()).into_owned())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Format {
    Png,
    Svg,
    Pdf,
}

/// The output format a `-o`/`--out` path asks for, from its extension
/// (case-insensitive): `.png`, `.svg` or `.pdf`. Anything else, or no
/// extension, is an error naming the choices, rather than a guess that
/// writes one format's bytes into a file named for another.
pub(crate) fn output_format(out: impl AsRef<std::path::Path>) -> Result<Format, String> {
    let out = out.as_ref();
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => Ok(Format::Png),
        Some("svg") => Ok(Format::Svg),
        Some("pdf") => Ok(Format::Pdf),
        _ => Err(format!(
            "--out must end in .png, .svg, or .pdf, got: {}",
            out.display()
        )),
    }
}

/// Other image and document types a user may mistake an output name for.
/// `check_output_name` refuses them; any other extension is left alone.
const OTHER_KNOWN_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "gif", "webp", "bmp", "tif", "tiff", "ico", "avif", "heic",
    "heif", "ps", "eps",
];

/// For an output that is always one `want` format whatever its name (`--png`,
/// `--svg`, `--pdf`, `handwrite -o`): refuse a name whose extension is a
/// different known image or document type, since a viewer or upload tool
/// trusts the extension (issue #938). A name with no extension, or one nobody
/// knows (`out.dat`), is accepted, so existing scripts keep working. The
/// numbered names of a multi-page run (`out-001.png`) keep the extension, so
/// checking the name the user typed covers them.
pub(crate) fn check_output_name(
    flag: &str,
    out: impl AsRef<std::path::Path>,
    want: Format,
) -> Result<(), String> {
    let out = out.as_ref();
    let known = match output_format(out) {
        Ok(f) if f == want => return Ok(()),
        Ok(_) => true,
        Err(_) => false,
    };
    let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !known && !OTHER_KNOWN_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
        return Ok(());
    }
    let (wants, suffix) = match want {
        Format::Png => ("a PNG", ".png"),
        Format::Svg => ("an SVG", ".svg"),
        Format::Pdf => ("a PDF", ".pdf"),
    };
    Err(format!(
        "{flag} writes {wants}, but {} ends in .{ext}; name it {suffix} (or give it no extension)",
        out.display()
    ))
}

/// Render `source` on a `page`-point canvas at `dpi` and write it to
/// `out`, as `pscat --page WxH --dpi D [--halftone] --png|--svg|--pdf OUT
/// file.ps` does. The file is written even after a PostScript error (a
/// partial canvas), and the run then fails. `confine` puts the read roots
/// (issue #763) and the execution limits (issue #701) on the program, as
/// `pscat --read-root` and `--max-steps` do.
pub(crate) fn render(
    source: &[u8],
    page: (u32, u32),
    dpi: f32,
    halftone: bool,
    format: Format,
    out: &std::path::Path,
    confine: &Confine,
) -> Result<(), Failure> {
    let mut options = Options::new();
    options.page = page;
    options.dpi = dpi;
    options.halftone = halftone;
    let meta = confine.meta.resolve().map_err(Failure::Msg)?;
    options.meta = meta;
    match format {
        Format::Png => options.png = Some(out.to_path_buf()),
        Format::Svg => options.svg = Some(out.to_path_buf()),
        Format::Pdf => options.pdf = Some(out.to_path_buf()),
    }
    let Some(mut interp) = Interp::with_page_scaled(page.0, page.1, dpi / 72.0) else {
        return Err(Failure::Msg(format!(
            "unusable page size {}x{}",
            page.0, page.1
        )));
    };
    confine.apply(&mut interp)?;
    interp.gfx_mut().set_metadata(options.metadata());
    match format {
        Format::Png => {}
        Format::Svg => interp.gfx_mut().enable_svg(),
        Format::Pdf => {
            interp.gfx_mut().enable_pdf();
            let (title, author) = pscat::pdf::scan_document_info(source);
            interp.gfx_mut().set_pdf_info(title, author);
        }
    }
    let ok = crate::run_headless(&mut interp, source, &options);
    match crate::finish_headless(ok, &interp, &options, source) {
        code if code == ExitCode::SUCCESS => Ok(()),
        _ => Err(Failure::Silent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_format_comes_from_the_extension() {
        assert_eq!(output_format("a.png"), Ok(Format::Png));
        assert_eq!(output_format("a.SVG"), Ok(Format::Svg));
        assert_eq!(output_format("dir.d/a.pdf"), Ok(Format::Pdf));
        assert_eq!(output_format("a.PDF"), Ok(Format::Pdf));
        for bad in [
            "a.jpg",
            "png",
            "memo",
            "a.txt",
            "a.png.bak",
            "dir.png/a",
            "",
        ] {
            let e = output_format(bad).unwrap_err();
            assert!(e.contains(".png, .svg, or .pdf"), "{bad:?}: {e}");
            assert!(e.ends_with(&format!("got: {bad}")), "{bad:?}: {e}");
        }
    }

    #[test]
    fn a_fixed_format_output_refuses_only_another_known_type() {
        // The right extension, no extension and an unknown one all pass.
        for ok in [
            "a.png",
            "A.PNG",
            "out",
            "out.dat",
            "dir.jpg/out",
            "a.png.bak",
            "",
        ] {
            assert_eq!(
                check_output_name("--png", ok, Format::Png),
                Ok(()),
                "{ok:?}"
            );
        }
        // Another image or document type is refused, in any case, naming it.
        for bad in [
            "a.jpg", "a.JPG", "a.jpeg", "a.gif", "a.webp", "a.pdf", "a.svg", "a.ps",
        ] {
            let e = check_output_name("--png", bad, Format::Png).unwrap_err();
            let ext = bad.rsplit('.').next().unwrap();
            assert!(e.contains(&format!("ends in .{ext}")), "{bad}: {e}");
            assert!(e.contains("--png writes a PNG"), "{bad}: {e}");
        }
        assert!(check_output_name("--svg", "a.png", Format::Svg).is_err());
        assert!(check_output_name("--pdf", "a.svg", Format::Pdf).is_err());
        assert_eq!(check_output_name("--pdf", "a.pdf", Format::Pdf), Ok(()));
    }

    #[test]
    fn number_accepts_only_plain_decimals() {
        for ok in ["36", "-15", "0.55", ".5", "1.", "0", "-0.5"] {
            assert_eq!(number("--x", ok), Ok(ok), "{ok}");
        }
        for bad in [
            "", "-", ".", "+1", "1e3", "1 2", "1,2", "0x10", "/Name", "1)", "1.2.3", "--1", "1\n",
            "36 def",
        ] {
            assert!(number("--x", bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn rgb_needs_three_numbers_and_cannot_carry_code() {
        assert_eq!(rgb("--ink", "0.13,0.14,0.34").unwrap(), "0.13 0.14 0.34");
        assert_eq!(rgb("--ink", "1,0,.5").unwrap(), "1 0 .5");
        for bad in [
            "1,2",
            "1,2,3,4",
            "1,2,3 ] def (x) =",
            "a,b,c",
            "",
            "1,,2",
            "1 2 3",
        ] {
            assert!(rgb("--ink", bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn max_pixels_keeps_its_range() {
        assert!(max_pixels("0").is_err() && max_pixels("64000001").is_err());
        assert_eq!(max_pixels("64000000"), Ok(64_000_000));
    }

    #[test]
    fn page_dim_and_dpi_keep_the_cli_limits() {
        assert_eq!(page_dim("--width", "612"), Ok(612));
        for bad in ["0", "8001", "-1", "6.5", "x", ""] {
            assert!(page_dim("--width", bad).is_err(), "{bad:?}");
        }
        assert_eq!(dpi("144"), Ok(144.0));
        assert!(dpi("8").is_err() && dpi("1201").is_err() && dpi("x").is_err());
    }

    #[test]
    fn ps_escape_covers_the_three_string_metacharacters() {
        assert_eq!(ps_escape(b"a(b)c\\d\ne"), b"a\\(b\\)c\\\\d\ne");
        assert_eq!(ps_escape(b""), b"");
    }

    #[test]
    fn the_escaped_text_reads_back_as_the_original() {
        let nasty = b"a) (b \\) 100 0 moveto (c\\\n)(".to_vec();
        let mut src = b"(".to_vec();
        src.extend(ps_escape(&nasty));
        src.extend(b") dup length =");
        let mut it = Interp::new();
        it.capture_stdout();
        it.run_source(&src).unwrap();
        assert_eq!(
            String::from_utf8_lossy(it.captured_stdout()).trim(),
            nasty.len().to_string()
        );
    }
}
