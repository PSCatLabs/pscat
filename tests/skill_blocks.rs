//! The plugin skills' PostScript code blocks run on a bare install
//! (issues #727, #728, #729).
//!
//! The skills (`plugin/skills/**/*.md`, `skills/` is a symlink to it) are
//! what an agent reads before it writes PostScript, and plugin users have
//! no font packs: a starter sketch that asks for `/Palatino-Italic` failed
//! on every bare install until #729. So every fenced block whose info
//! string starts with `postscript` is run through the real `pscat` binary
//! with nothing installed, and the test fails on any of:
//!
//! - a non-zero exit, or a `%%[ Error` line;
//! - the font-pack stand-in note on stderr (`font ... is in the ... font
//!   pack, which is not installed`). Since #728 a pack face no longer
//!   raises an error, so without this check a block that only works with
//!   `pscat fonts install` would pass;
//! - a `--lint-strict` finding (#940): operands left on the stack at the
//!   end (`stack-leak`), or a page with no ink (`blank-page`). A block an
//!   agent copies should leave nothing behind and should draw something.
//!
//! ## Marking a block as partial
//!
//! A block that cannot run on its own (a fragment that needs the caller's
//! path or dict, a signature listing, a file that exists only in the
//! repository) says so in its fence: write ```` ```postscript partial ````.
//! It is shown as a normal PostScript block and is not run. That is also
//! the opt-out for a block that deliberately draws nothing (a bare library
//! load, a listing of operators and their results). A fence with
//! no language, or any other (`sh`, `text`), is never run, so a block that
//! is not PostScript needs no mark. Prefer making a block runnable to
//! marking it: the point is that what the skills show works.
//!
//! ## What "bare" means here
//!
//! `PSCAT_HOME`, `HOME`, `XDG_DATA_HOME` and `APPDATA` point at an empty
//! scratch directory, the working directory is another empty one, and
//! `PSCAT_NO_CHECKOUT=1` hides the checkout's `lib/` and `fonts/catalog/`
//! (a debug-assertion build, which is how tests run, otherwise finds
//! them through the crate root). `lib/` still resolves from the copy
//! compiled into the binary, as it does for a released `pscat`. A
//! sentinel asks for an extras-pack face first and fails the test if it
//! resolves, so a leaky environment cannot make the guard pass without
//! checking anything.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const PSCAT: &str = env!("CARGO_BIN_EXE_pscat");

/// One runnable block: where it came from and its source. `expect` is the
/// text of an ```` ```output ```` fence that follows the block directly (only
/// the objects guide uses them): the exact standard output the block prints.
#[derive(Debug, PartialEq, Eq)]
struct Block {
    file: String,
    line: usize,
    code: String,
    expect: Option<String>,
}

/// What an open fence is: a block to run, an `output` fence that belongs to
/// the block at that index of the result, or anything else.
#[derive(Clone, Copy)]
enum Kind {
    Other,
    Run,
    Expect(usize),
}

/// The runnable `postscript` blocks of one Markdown file. A fence is a
/// line starting (after indentation) with three backticks; its info
/// string's first word is the language, the second may be `partial`.
/// Fences nest inside list items, so a block's own indentation is
/// stripped from its lines. A fence whose language is `output`, directly
/// after a runnable block (blank lines may come between), is that block's
/// expected standard output.
fn blocks_of(file: &str, text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    // (indent, kind, first line, code so far) while inside a fence.
    let mut open: Option<(usize, Kind, usize, String)> = None;
    // The block just closed, while only blank lines have followed it.
    let mut last: Option<usize> = None;
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        match &mut open {
            None => {
                if let Some(info) = trimmed.strip_prefix("```") {
                    let mut words = info.split_whitespace();
                    let lang = words.next().unwrap_or("");
                    let partial = words.any(|w| w == "partial");
                    let kind = match (lang, last) {
                        (l, _) if l.eq_ignore_ascii_case("postscript") && !partial => Kind::Run,
                        ("output", Some(n)) => Kind::Expect(n),
                        _ => Kind::Other,
                    };
                    last = None;
                    open = Some((indent, kind, i + 2, String::new()));
                } else if !trimmed.is_empty() {
                    last = None;
                }
            }
            Some((fence_indent, kind, first, code)) => {
                if trimmed.starts_with("```") {
                    match *kind {
                        Kind::Run => {
                            out.push(Block {
                                file: file.to_string(),
                                line: *first,
                                code: std::mem::take(code),
                                expect: None,
                            });
                            last = Some(out.len() - 1);
                        }
                        Kind::Expect(n) => out[n].expect = Some(std::mem::take(code)),
                        Kind::Other => {}
                    }
                    open = None;
                } else {
                    let strip = indent.min(*fence_indent);
                    code.push_str(&line[strip..]);
                    code.push('\n');
                }
            }
        }
    }
    assert!(open.is_none(), "{file}: a code fence is never closed");
    out
}

fn markdown_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            markdown_under(&p, out);
        } else if p.extension().is_some_and(|e| e == "md") {
            out.push(p);
        }
    }
}

struct Run {
    ok: bool,
    stdout: String,
    stderr: String,
}

/// Run `code` through `pscat --headless -` with no checkout and no font
/// packs. `tag` only names the scratch directories. `strict` adds
/// `--lint-strict`, which prints a verdict line on stderr and fails the run
/// on a stack-leak or blank-page finding.
fn run_bare(tag: &str, code: &str, strict: bool) -> Run {
    let home = common::scratch_dir(&format!("skill-home-{tag}"));
    let work = common::scratch_dir(&format!("skill-work-{tag}"));
    let mut child = Command::new(PSCAT)
        .args(["--headless"])
        .args(strict.then_some("--lint-strict"))
        .arg("-")
        .current_dir(&work)
        .env("PSCAT_HOME", &home)
        .env("HOME", home.join("user"))
        .env("XDG_DATA_HOME", home.join("user/data"))
        .env("APPDATA", home.join("user/appdata"))
        .env("PSCAT_NO_CHECKOUT", "1")
        .env_remove("PSCAT_ROOT")
        .env_remove("PSCAT_LIB")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pscat");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(code.as_bytes())
        .expect("write program");
    let out = common::wait_output(child);
    Run {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn skills_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("plugin/skills")
}

#[test]
fn the_environment_has_no_font_packs() {
    // Bangers is in the extras pack. Bare, it must stand in as Helvetica
    // and say so; if it resolves to the real face, the checkout (or an
    // installed pack) leaked in and the skill-block test below proves
    // nothing. Palatino and Symbol are compiled in (issue #757), so they
    // resolve, silently, even here.
    let r = run_bare(
        "sentinel",
        "/Bangers findfont /FontName get ==\n\
         /Palatino-Roman findfont /FontName get ==\n/Symbol findfont /FontName get ==\n",
        false,
    );
    assert!(r.ok, "{}", r.stderr);
    assert_eq!(
        r.stdout.split_whitespace().collect::<Vec<_>>(),
        [
            "/Helvetica",
            "/texgyrepagella-regular",
            "/StandardSymbolsPS"
        ],
        "stderr: {}",
        r.stderr
    );
    assert_eq!(r.stderr.trim().lines().count(), 1, "{}", r.stderr);
    assert!(
        r.stderr.contains("/Bangers is in the extras font pack"),
        "{}",
        r.stderr
    );
}

/// Run every block through the strict bare run and say, for each that goes
/// wrong, why: a non-zero exit, a lint finding, a PostScript error, a
/// font-pack stand-in, or standard output that differs from the block's
/// `output` fence, or (with `need_fence`) a block that prints with no fence.
/// `tag` names the scratch directories.
fn failures_of(tag: &str, blocks: &[Block], need_fence: bool) -> Vec<String> {
    let mut failures = Vec::new();
    for (n, b) in blocks.iter().enumerate() {
        let r = run_bare(&format!("{tag}{n}"), &b.code, true);
        let mut why = Vec::new();
        if !r.ok {
            why.push("exit status is not 0");
        }
        if r.stderr.contains("pscat: lint: [") {
            why.push(
                "lint finding (stack-leak or blank-page; mark a block that draws nothing partial)",
            );
        }
        if r.stdout.contains("%%[ Error") || r.stderr.contains("%%[ Error") {
            why.push("PostScript error");
        }
        if r.stderr.contains("font pack, which is not installed") {
            why.push(
                "asks for a face from a font pack (use a built-in: Helvetica, Times, Courier)",
            );
        }
        if let Some(expect) = &b.expect
            && r.stdout.trim_end() != expect.trim_end()
        {
            why.push("standard output differs from the block's output fence");
        }
        if need_fence && b.expect.is_none() && !r.stdout.trim().is_empty() {
            why.push("prints, but has no output fence directly after it");
        }
        if !why.is_empty() {
            failures.push(format!(
                "{}:{}: {}\n--- stderr\n{}--- stdout\n{}--- program\n{}",
                b.file,
                b.line,
                why.join("; "),
                r.stderr,
                r.stdout,
                b.code
            ));
        }
    }
    failures
}

#[test]
fn every_skill_postscript_block_runs_on_a_bare_install() {
    let mut files = Vec::new();
    markdown_under(&skills_dir(), &mut files);
    assert!(files.len() >= 5, "found skills: {files:?}");
    let mut blocks = Vec::new();
    for f in &files {
        let rel = f
            .strip_prefix(env!("CARGO_MANIFEST_DIR"))
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        blocks.extend(blocks_of(&rel, &text));
    }
    // The starter sketch and the pscat skill's examples must be in the run,
    // so renaming a fence cannot quietly empty the guard. The pscat skill's
    // advanced sections live in `references/` (#922), which this test reads
    // too, so its runnable example is named by its reference file.
    for must in [
        "plugin/skills/psart/SKILL.md",
        "plugin/skills/pscat/references/extensions.md",
    ] {
        assert!(
            blocks.iter().any(|b| b.file == must),
            "{must} has no runnable postscript block"
        );
    }
    let failures = failures_of("block", &blocks, false);
    assert!(
        failures.is_empty(),
        "{} of {} skill blocks fail on a bare install (mark a fragment ```postscript partial):\n\n{}",
        failures.len(),
        blocks.len(),
        failures.join("\n")
    );
}

/// `docs/guides/objects.md` (#1783): every runnable example runs under the
/// strict lint on a bare install, and prints exactly the `output` fence that
/// follows it. The objects library is compiled in, so no checkout is needed.
#[test]
fn every_objects_guide_block_runs_clean_and_prints_what_it_says() {
    let rel = "docs/guides/objects.md";
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap();
    let blocks = blocks_of(rel, &text);
    assert!(
        blocks.len() >= 15,
        "the objects guide lost blocks: {}",
        blocks.len()
    );
    assert!(
        blocks.iter().filter(|b| b.expect.is_some()).count() >= 10,
        "the objects guide lost its output fences"
    );
    let failures = failures_of("objects", &blocks, true);
    assert!(
        failures.is_empty(),
        "{} of {} objects-guide blocks fail:\n\n{}",
        failures.len(),
        blocks.len(),
        failures.join("\n")
    );
}

/// `docs/guides/canvas.md` (#1825): the same bar as the objects guide. Every
/// runnable example runs under the strict lint on a bare install and prints
/// exactly the `output` fence that follows it.
#[test]
fn every_canvas_guide_block_runs_clean_and_prints_what_it_says() {
    let rel = "docs/guides/canvas.md";
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap();
    let blocks = blocks_of(rel, &text);
    assert!(
        blocks.len() >= 9,
        "the canvas guide lost blocks: {}",
        blocks.len()
    );
    assert!(
        blocks.iter().filter(|b| b.expect.is_some()).count() >= 8,
        "the canvas guide lost its output fences"
    );
    let failures = failures_of("canvas", &blocks, true);
    assert!(
        failures.is_empty(),
        "{} of {} canvas-guide blocks fail:\n\n{}",
        failures.len(),
        blocks.len(),
        failures.join("\n")
    );
}

/// `docs/guides/events.md` (#1826): the same bar again. Every runnable
/// example runs under the strict lint on a bare install and prints exactly
/// the `output` fence that follows it.
#[test]
fn every_events_guide_block_runs_clean_and_prints_what_it_says() {
    let rel = "docs/guides/events.md";
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap();
    let blocks = blocks_of(rel, &text);
    assert!(
        blocks.len() >= 9,
        "the events guide lost blocks: {}",
        blocks.len()
    );
    assert!(
        blocks.iter().filter(|b| b.expect.is_some()).count() >= 9,
        "the events guide lost its output fences"
    );
    let failures = failures_of("events", &blocks, true);
    assert!(
        failures.is_empty(),
        "{} of {} events-guide blocks fail:\n\n{}",
        failures.len(),
        blocks.len(),
        failures.join("\n")
    );
}

/// The pscat skill keeps only the common path in `SKILL.md` and links each
/// advanced section's reference file (#922). A reference file nothing links
/// to is never read, so its examples would be tested but unreachable.
#[test]
fn every_pscat_reference_file_is_linked_from_its_skill() {
    let skill_dir = skills_dir().join("pscat");
    let skill = std::fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
    let mut refs = Vec::new();
    markdown_under(&skill_dir.join("references"), &mut refs);
    assert!(refs.len() >= 5, "pscat references: {refs:?}");
    for r in refs {
        let name = r.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            skill.contains(&format!("(references/{name})")),
            "plugin/skills/pscat/SKILL.md does not link references/{name}"
        );
    }
}

/// The strict lint is really switched on in the fence run: a program that
/// leaves an operand behind, or shows a blank page, must fail it.
#[test]
fn the_fence_run_fails_on_a_stack_leak_and_a_blank_page() {
    let leak = run_bare("lint-leak", "1 2 3\n0 0 10 10 rectfill\nshowpage\n", true);
    assert!(!leak.ok, "{}", leak.stderr);
    assert!(leak.stderr.contains("[stack-leak]"), "{}", leak.stderr);
    let blank = run_bare("lint-blank", "showpage\n", true);
    assert!(!blank.ok, "{}", blank.stderr);
    assert!(blank.stderr.contains("[blank-page]"), "{}", blank.stderr);
    let clean = run_bare("lint-clean", "0 0 10 10 rectfill\nshowpage\n", true);
    assert!(clean.ok, "{}", clean.stderr);
}

#[test]
fn block_extraction_follows_the_fence_rules() {
    let md = "\
intro
```postscript
1 2 add pop
```
```sh
echo not postscript
```
```postscript partial
fragment needing the caller
```
```
untagged
```
- item

  ```PostScript
  indented 1
    deeper
  ```
";
    let got = blocks_of("x.md", md);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!((got[0].line, got[0].code.as_str()), (3, "1 2 add pop\n"));
    assert_eq!(got[1].code, "indented 1\n  deeper\n");
}

/// An `output` fence belongs to the runnable block directly before it, with
/// only blank lines between; anything else in between detaches it.
#[test]
fn an_output_fence_belongs_to_the_block_before_it() {
    let md = "\
```postscript
1 =
```

```output
1
```
```postscript
2 =
```
prose
```output
not attached
```
```postscript partial
3 =
```
```output
not attached either
```
";
    let got = blocks_of("x.md", md);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].expect.as_deref(), Some("1\n"));
    assert_eq!(got[1].expect, None);
}

/// The skill counts a text states: every "<number> skill(s)" phrase, where
/// the number is a digit string or a word from one to twelve. Markdown
/// emphasis and punctuation around the words are ignored, so `**Three
/// skills**` counts. A text that gives no count yields nothing.
fn stated_skill_counts(text: &str) -> Vec<usize> {
    const WORDS: [&str; 12] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
        "twelve",
    ];
    let tokens: Vec<String> = text
        .split_whitespace()
        .map(|t| {
            t.trim_matches(|c: char| !c.is_alphanumeric())
                .to_ascii_lowercase()
        })
        .collect();
    tokens
        .windows(2)
        .filter(|w| w[1] == "skill" || w[1] == "skills")
        .filter_map(|w| {
            w[0].parse::<usize>()
                .ok()
                .or_else(|| WORDS.iter().position(|x| *x == w[0]).map(|i| i + 1))
        })
        .collect()
}

/// Issue #1012: the plugin manifests said "Three skills" for a plugin that
/// ships four. No manifest or listing text may state a skill count other
/// than the number of skills in `plugin/skills/` (a directory holding a
/// `SKILL.md`). Wording without a count is fine; a count must be true.
#[test]
fn manifests_and_listings_state_the_real_skill_count() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let actual = std::fs::read_dir(skills_dir())
        .expect("plugin/skills")
        .filter_map(Result::ok)
        .filter(|e| e.path().join("SKILL.md").is_file())
        .count();
    assert!(actual >= 4, "plugin/skills/ lost skills: {actual}");
    // Each file must exist, so a renamed manifest fails here instead of
    // quietly leaving the scan empty.
    for rel in [
        "plugin/plugin.json",
        "plugin/.claude-plugin/plugin.json",
        ".claude-plugin/marketplace.json",
        ".agents/plugins/marketplace.json",
        "server.json",
        "plugin/README.md",
        "README.md",
    ] {
        let text = std::fs::read_to_string(root.join(rel))
            .unwrap_or_else(|e| panic!("cannot read {rel}: {e}"));
        for n in stated_skill_counts(&text) {
            assert_eq!(
                n, actual,
                "{rel} says {n} skills but plugin/skills/ has {actual}; fix the text or drop the count"
            );
        }
    }
}

/// Issue #1030: `.claude/skills/` is what a Claude Code session in this
/// repo loads, and it holds a symlink to each plugin skill. `functional-postscript`
/// had none, so sessions here never loaded it. Every skill in `plugin/skills/`
/// must have its link, pointing back at that directory. (Unix only: Git for
/// Windows checks a symlink out as a text file.)
#[cfg(unix)]
#[test]
fn claude_skills_mirrors_the_plugin_skills() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut names: Vec<String> = std::fs::read_dir(skills_dir())
        .expect("plugin/skills")
        .filter_map(Result::ok)
        .filter(|e| e.path().join("SKILL.md").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert!(names.len() >= 4, "plugin/skills/ lost skills: {names:?}");
    for name in names {
        let link = root.join(".claude/skills").join(&name);
        let meta = std::fs::symlink_metadata(&link).unwrap_or_else(|_| {
            panic!(".claude/skills/{name} is missing: symlink it to ../../plugin/skills/{name}")
        });
        assert!(
            meta.file_type().is_symlink(),
            ".claude/skills/{name} must be a symlink to ../../plugin/skills/{name}"
        );
        assert_eq!(
            std::fs::canonicalize(&link).unwrap(),
            std::fs::canonicalize(skills_dir().join(&name)).unwrap(),
            ".claude/skills/{name} points somewhere other than plugin/skills/{name}"
        );
    }
}

#[test]
fn the_skill_count_scanner_reads_words_digits_and_emphasis() {
    assert_eq!(stated_skill_counts("- **Three skills**: `pscat`"), [3]);
    assert_eq!(
        stated_skill_counts("ships 4 skills, and one Skill."),
        [4, 1]
    );
    assert_eq!(
        stated_skill_counts("Agent skills plus the pscat-mcp server. The skills in plugin/"),
        Vec::<usize>::new()
    );
}

/// `docs/guides/timeline.md` (#1827): the same bar as the objects and canvas
/// guides. Every runnable example runs under the strict lint on a bare
/// install and prints exactly the `output` fence that follows it.
#[test]
fn every_timeline_guide_block_runs_clean_and_prints_what_it_says() {
    let rel = "docs/guides/timeline.md";
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap();
    let blocks = blocks_of(rel, &text);
    assert!(
        blocks.len() >= 10,
        "the timeline guide lost blocks: {}",
        blocks.len()
    );
    assert!(
        blocks.iter().filter(|b| b.expect.is_some()).count() >= 10,
        "the timeline guide lost its output fences"
    );
    let failures = failures_of("timeline", &blocks, true);
    assert!(
        failures.is_empty(),
        "{} of {} timeline-guide blocks fail:\n\n{}",
        failures.len(),
        blocks.len(),
        failures.join("\n")
    );
}
