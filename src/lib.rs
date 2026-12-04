//! pscat: a PostScript interpreter that renders to PNG, SVG and PDF.
//!
//! This is the library behind the `pscat` command-line tool. It runs
//! PostScript programs (Level 1 plus the commonly used Level 2/3 operators)
//! on a raster page and hands back the rendered pages. The PostScript
//! libraries under `lib/` (`lib/artkit.ps`, `lib/graph.ps`, ...) are compiled
//! in, so `(lib/artkit.ps) run` works from any program with no files on disk.
//!
//! # Rendering a program to PNG
//!
//! ```
//! use pscat::Interp;
//!
//! // A 200x100-point page at 72 dpi: 200x100 pixels.
//! let mut interp = Interp::with_page(200, 100).expect("valid page size");
//! interp.run_str(
//!     "0.2 0.4 0.9 setrgbcolor
//!      20 20 160 60 rectfill
//!      showpage",
//! )?;
//! let pages = interp.pages();
//! assert_eq!(pages.len(), 1);
//! let png: Vec<u8> = pages[0].to_png().expect("PNG encoding");
//! assert_eq!(&png[1..4], b"PNG");
//! # Ok::<(), pscat::PsError>(())
//! ```
//!
//! Errors come back as a [`PsError`] named after the PLRM error
//! (`undefined`, `typecheck`, ...); [`Interp::error_report`] formats one as
//! a LaserWriter-style report naming the offending command and line:
//!
//! ```
//! let mut interp = pscat::Interp::new();
//! let err = interp.run_str("1 2 nosuchop").unwrap_err();
//! assert_eq!(err.name(), "undefined");
//! assert!(interp.error_report(&err).contains("nosuchop"));
//! ```
//!
//! SVG and PDF output are opt-in, because they record every drawing
//! operation as it happens: call [`Interp::enable_svg`] or
//! [`Interp::enable_pdf`] before running the program, then read
//! [`Interp::svg_pages`] or [`Interp::pdf_document`].
//! [`Interp::set_svg_text`] with [`SvgText::Text`] makes SVG output write
//! text set in the standard fonts as `<text>` rather than glyph outlines;
//! [`Interp::set_pdf_text`] with [`PdfText::Text`] makes PDF output write
//! text objects in embedded subset fonts.
//!
//! # Running a program you do not trust
//!
//! Nothing limits a program by default. [`Interp::set_limits`] takes a
//! [`Limits`] that stops one with [`PsError::StepsExceeded`] (or `TimeExceeded`, `MemoryExceeded`) after too many
//! steps, too long, or too much memory; a program cannot catch that error
//! with `stopped`. See the [`limits`] module for what each limit can and cannot
//! stop.
//!
//! # Checking syntax without running a program
//!
//! [`syntax::check_syntax`] tokenizes a program with the interpreter's own
//! scanner and balances its braces, executing nothing, and reports the token
//! count or the first syntax error with its byte offset and line:
//!
//! ```
//! let summary = pscat::syntax::check_syntax(b"/box { 10 10 rectfill } def")?;
//! assert_eq!(summary.tokens, 7);
//! let err = pscat::syntax::check_syntax(b"1 2 add (oops").unwrap_err();
//! assert_eq!((err.line, err.offset), (1, 8));
//! # Ok::<(), pscat::syntax::SyntaxError>(())
//! ```
//!
//! # Pages, halftone, review sheets, chalkboards, handwriting and the catalog
//!
//! A [`Page`] is pscat's own raster type (the crate does not expose its
//! rasterizer's types), and the building blocks of `pscat`'s other outputs
//! take and return it, so a server that runs each program in its own worker
//! can put them together itself:
//!
//! - [`Interp::page`] and [`Interp::page_count`] read the pages one at a
//!   time, and [`Interp::into_last_page`] takes the last one out without a
//!   copy. [`Page::halftone`] screens a page as `pscat --halftone` does;
//!   [`Page::to_png`] encodes it. [`Interp::set_transparent_background`] and
//!   [`Interp::set_pdf_info_from_dsc`] set the output up as `pscat
//!   --transparent` and `pscat --pdf` do.
//! - [`sheet`] lays out and draws a labelled review sheet (`pscat sheet`)
//!   around cells the caller renders.
//! - [`chalkboard`] turns LaTeX and a board config into the PostScript
//!   program `pscat chalk` runs, and explains its TeX errors.
//! - [`handwriting`] turns text and a few options into the PostScript
//!   programs `pscat handwrite` runs (one to measure the note, one to write
//!   it), and sizes the page between them.
//! - [`catalog::capabilities`] is the art catalog `pscat --capabilities`
//!   prints.
//!
//! ```
//! let mut interp = pscat::Interp::with_page(100, 100).expect("valid page size");
//! interp.run_str("0.4 setgray 10 10 80 80 rectfill showpage")?;
//! for i in 0..interp.page_count() {
//!     let png = interp.page(i).expect("in range").halftone().to_png().expect("PNG");
//!     assert_eq!(&png[1..4], b"PNG");
//! }
//! # Ok::<(), pscat::PsError>(())
//! ```
//!
//! # Extending the interpreter from a host application
//!
//! The [`host`] module is for an application that does more than run a
//! program and read its pages: [`Interp::register_operator`] adds operators
//! backed by Rust closures, [`host::Value`] moves data across the operand
//! stack, [`Interp::current_path`] and [`Interp::set_current_path`] expose
//! the current path, [`Interp::swap_canvas`] exchanges the raster a program
//! paints on, [`Interp::error_details`] reports an error as data, and
//! [`Interp::set_interrupt`] stops a running program from another thread.
//! Together with `save`/`restore` they let one interpreter render many
//! frames of a program as a pure function of host state:
//!
//! ```
//! use std::{cell::Cell, rc::Rc};
//! let clock = Rc::new(Cell::new(0.0));
//! let mut interp = pscat::Interp::with_page(64, 64).expect("valid page size");
//! let c = clock.clone();
//! interp.register_operator("now", move |i| { i.push_real(c.get()); Ok(()) })?;
//! interp.run_str("/scene { 32 32 translate now 90 mul rotate -20 -5 40 10 rectfill } def
//!                 /checkpoint save def")?;
//! let mut frames = Vec::new();
//! for k in 0..4 {
//!     clock.set(f64::from(k) / 4.0);
//!     // Roll the VM back, start a clean page, draw the frame.
//!     interp.run_str("checkpoint restore /checkpoint save def erasepage initgraphics scene")?;
//!     frames.push(interp.canvas_premultiplied_rgba8().to_vec());
//! }
//! assert_ne!(frames[0], frames[1]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Threads
//!
//! An [`Interp`] is neither `Send` nor `Sync`: PostScript objects share
//! storage through `Rc`. Create one interpreter per thread; they are
//! independent and cheap to make.
//!
//! # Features
//!
//! - `window` (default): the live window behind `pscat file.ps`,
//!   `--interactive` and `--spool`, through `winit` and `softbuffer`. It is a
//!   command-line feature with no library API. Library users should turn it
//!   off, which keeps both crates out of the dependency graph:
//!
//!   ```toml
//!   [dependencies]
//!   pscat = { version = "0.6", default-features = false }
//!   ```
//!
//! # Supported API and stability
//!
//! The supported API is what this documentation shows: [`Interp`], [`Page`],
//! [`PsError`], [`Limits`], [`syntax::check_syntax`], and the [`host`], [`sheet`],
//! [`chalkboard`], [`handwriting`] and [`catalog`] modules. The crate has
//! other public modules that the `pscat` and `pscat-mcp` binaries, the
//! browser build and the test suite use; they are hidden from the documentation and can change in any
//! release. Before 1.0, a minor version (0.6 to 0.7) may break the supported
//! API and a patch version does not.

#![deny(missing_docs)]

// The supported surface: documented, and checked by `missing_docs`.
pub mod catalog;
pub mod chalkboard;
pub mod dos_eps;
pub mod error;
pub mod handwriting;
pub mod host;
pub mod interp;
pub(crate) mod kernel;
pub use kernel::{GPU_CHUNK_PIXELS, GPU_LOOP_CAP, set_gpu_preview};
pub mod limits;
pub mod memtrack;
pub mod metadata;
pub mod page;
pub mod syntax;
pub(crate) mod virtual_files;
// `sheet`, `chalkboard` and `catalog` are facades over the hidden
// `contact_sheet`, `chalk` and `capabilities` modules (issue #1098): they
// take and return `Page`, never a tiny-skia type, so tiny-skia stays a
// private dependency.
pub mod sheet;

// Everything below is public only so the binaries, the wasm build and the
// integration tests can reach it. `#[doc(hidden)]` keeps it out of the docs
// and out of cargo-semver-checks' view of the API (issue #565).
#[doc(hidden)]
pub mod bbox;
pub(crate) mod binobj;
#[doc(hidden)]
pub mod capabilities;
#[doc(hidden)]
#[cfg(not(feature = "slim"))]
pub mod ccitt;
#[doc(hidden)]
pub mod chalk;
pub(crate) mod clock;
#[doc(hidden)]
pub mod cmap;
#[doc(hidden)]
pub mod cmyk;
#[doc(hidden)]
pub mod contact_sheet;
pub(crate) mod coverage;
#[doc(hidden)]
pub mod decode_predict;
pub(crate) mod deep;
pub(crate) mod encode;
#[doc(hidden)]
pub mod encodings;
pub(crate) mod failpoint;
#[doc(hidden)]
pub mod file;
#[doc(hidden)]
pub mod filenames;
#[doc(hidden)]
pub mod fmath;
#[doc(hidden)]
pub mod font;
#[doc(hidden)]
pub mod fontpacks;
#[doc(hidden)]
pub mod fuzzing;
#[doc(hidden)]
pub mod gfx;
pub(crate) mod guard;
#[doc(hidden)]
pub mod halftone;
pub(crate) mod image;
pub(crate) mod jpeg_color;
#[doc(hidden)]
pub mod lexer;
// Compiled into `build.rs` for the `slim` build (#1715); here only for its tests.
#[cfg(test)]
mod lib_comments;
#[doc(hidden)]
pub mod lint;
#[doc(hidden)]
pub mod name;
pub(crate) mod numstring;
#[doc(hidden)]
pub mod object;
#[doc(hidden)]
pub mod ops;
#[doc(hidden)]
pub mod paths;
pub(crate) mod pattern;
#[doc(hidden)]
pub mod pdf;
pub(crate) mod pdf_font;
#[doc(hidden)]
pub mod png;
#[doc(hidden)]
pub mod profile;
#[doc(hidden)]
pub mod read_roots;
#[doc(hidden)]
pub mod repl;
pub(crate) mod srcpos;
// Reads library files off disk to run their `%%SelfTest` blocks —
// a developer/CI tool, not something the wasm playground can host.
pub(crate) mod cie;
pub(crate) mod colorrendering;
pub(crate) mod mesh;
pub(crate) mod screen;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod selftest;
pub(crate) mod shading;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod spool;
#[doc(hidden)]
pub mod svg;
pub(crate) mod textrun;
pub(crate) mod tint;
pub(crate) mod transfer;
// A stdout/stderr write the run's deadline can stop (#1457): `poll(2)`.
#[cfg(unix)]
pub(crate) mod timed_write;
pub(crate) mod type1;
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod wasm;
// The C ABI by handle (#1562): off by default, so no build that does not ask
// for it exports `pscat_*` symbols. Its documentation is `include/pscat.h`
// and `docs/guides/c-api.md`, not rustdoc.
#[cfg(all(feature = "capi", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod capi;
#[cfg(all(feature = "window", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod window;
// Without the `window` feature the CLI still names `window::run_windowed`
// and friends; this stand-in returns an error from each (issue #565).
#[cfg(all(not(feature = "window"), not(target_arch = "wasm32")))]
#[doc(hidden)]
#[path = "window_stub.rs"]
pub mod window;
#[doc(hidden)]
pub mod write_roots;

pub use error::PsError;
pub use interp::Interp;

/// Send program stdout a timed run left in its line buffer (#1457), as a
/// flush of std's stdout would, before writing to stdout yourself: the CLI
/// calls it ahead of its own output, its prompts and its last flush, so the
/// two keep the order they have without a time limit. A write that fails
/// keeps the bytes and returns the error (a reader that went away is
/// `BrokenPipe`), so a later call fails again, as std's flush does. Waits
/// for the reader like a plain write; `Ok` off unix and when nothing is held.
#[doc(hidden)]
pub fn hand_over_stdout() -> std::io::Result<()> {
    #[cfg(unix)]
    return timed_write::send_line(None);
    #[cfg(not(unix))]
    Ok(())
}

/// How many panics this process has contained at an `Interp` boundary
/// (#1560): each came back to its caller as `PsError::Panicked`. The CLI
/// exits with a crash's status (101) when this is nonzero, so a pscat bug
/// still fails a script that runs it. An interpreter pscat runs for itself
/// and whose failure it absorbs (the handwriting glyph discovery, #1668) is
/// not counted.
#[doc(hidden)]
pub fn contained_panics() -> u64 {
    host::contained_panics()
}

/// Whether program stdout a finished timed run left buffered was dropped
/// because its time limit passed before stdout took it (#1457). The run
/// itself succeeded, so the CLI reports the limit when it exits.
#[doc(hidden)]
pub fn stdout_dropped_at_limit() -> bool {
    #[cfg(unix)]
    return timed_write::stdout_dropped_at_limit();
    #[cfg(not(unix))]
    false
}

/// Write what a timed run left in its stdout line buffer, for a thread
/// about to `process::exit` while the interpreter may be blocked (#1457):
/// no lock is waited on, and the write waits for room at most one polling
/// interval (10 ms); what stdout has not taken by then is dropped.
#[doc(hidden)]
pub fn drain_stdout_now() {
    #[cfg(unix)]
    timed_write::drain_now();
}
pub use limits::{Limit, Limits, LimitsError};
pub use memtrack::TrackingAllocator;
pub use metadata::{Metadata, MetadataError};
#[doc(hidden)]
pub use object::{Object, Value};
pub use page::Page;
pub use pdf::PdfText;
pub use svg::SvgText;
