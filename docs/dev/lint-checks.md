# Source lints (allocation sites, test vacuity, notes numbers)

Three small scripts in `scripts/` that read the sources as text and run in CI as one job,
`source-lints` (`.github/workflows/ci.yml`; no Rust build, no `gs`). Each removes a
class of finding that Codex rounds kept repeating (#1526). They share a scanner,
`scripts/rustscan.py`, that blanks out string literals, char literals and comments before it
matches anything, so a `check_alloc` in a comment is not a preflight and a PostScript program in a
raw string cannot confuse the brace matching.

```sh
python3 scripts/check_alloc_sites.py            # allocation ratchet
python3 scripts/check_test_vacuity.py           # vacuous limit tests
python3 scripts/check_notes_numbers.py --base origin/main   # numbers quoted in notes
python3 scripts/test_rustscan.py && python3 scripts/test_check_alloc_sites.py \
  && python3 scripts/test_check_test_vacuity.py && python3 scripts/test_check_notes_numbers.py
```

`source-lints` is not in `required_status_checks` (`SDLC.md`: `test` is the only required one); making
it required is the owner's call.

## 1. Allocation sites: `check_alloc_sites.py`

**The rule.** In `src/ops/**` and `src/gfx.rs` (outside `#[cfg(test)]`), an allocation whose size a
program can choose must be asked of the memory cap first
([first-pass limits checklist](DISPATCH.md#first-pass-limits-checklist-1527), item 1). The script finds
these spellings:

| pattern | name in the report |
|---|---|
| `Vec::with_capacity(`, `String::with_capacity(` (also `VecDeque`, `HashMap`, `HashSet`) | `with_capacity` |
| `vec![x; n]`, unless `n` is a number or a `CONSTANT` | `vec_repeat` |
| `.to_vec()`, unless its receiver is a literal or `env!(...)` | `to_vec` |
| `String::from_utf8_lossy(...).into_owned()` | `lossy_owned` |
| `.collect::<Vec` and `.collect::<String` | `collect` |
| `Rc::new(RefCell::new(Dict::<anything but new()>` (also `PsDict`, `vec!`, `Vec`): an empty `Dict::new()` is constant-size | `rc_dict` |

A site passes when either of these holds:

1. **A preflight sits above it, in the same function, within 20 lines.** The helpers that count
   (`PREFLIGHTS` in the script) are the ones that reach `Interp::check_alloc` (or the probe's
   `check_alloc`, `src/limits.rs`) before the memory is taken:

   | call | what it is |
   |---|---|
   | `check_alloc(bytes)` | `Interp::check_alloc`, `LimitProbe::check_alloc`, a `probe.check_alloc`: the cap's own check |
   | `charge_copy(bytes)` | `Interp::charge_copy`: `check_alloc`, then a step per KiB; for a copy of a string |
   | `charge_alloc(...)` | reserved spelling, none exists today |
   | `charge_made(...)` | `gfx.rs`: charges a path the stroker made, against the heap, before the copies |
   | `charge_snapshot(...)` | `ops/level2.rs`: the journal's first-write copy, through `preflight` |
   | `preflight(...)`, `preflight_write(...)` | `ops/level2.rs` and `ops/control.rs`: `check_alloc` plus `poll_limits` |

   What does **not** count: `poll_limits`, `charge_steps`, `charge_scan`, `charge_probed_steps` (steps
   only, they never refuse an allocation), and `poll_read` (its allocation argument may be 0). A call in a
   comment or a string does not count, nor does one in an earlier function: the window stops at the
   `fn` line. Why 20: of the 16 sites that have a preflight today, 12 are within 5 lines of it, 2 more within
   10, one is 12 lines away and the last 17 (`ops/upath.rs`, a multi-line `check_alloc(` call);
   `python3 scripts/check_alloc_sites.py --stats` prints the sweep.
2. **It carries a note**: `// alloc-checked: <where it was checked, or why it is exempt>` on its line or
   up to three lines above (a statement that wraps). The reason after the colon must not be empty.
   Write where: `// alloc-checked: the caller asked the cap for n * 16 (see foo)`; or why not:
   `// alloc-checked: at most 8 entries, a fixed table`.

Anything else is a failure with the file, line, the text and the fix.

**The baseline.** `scripts/alloc_sites_baseline.txt` grandfathers the sites that were already like
that. A line is `file<TAB>count<TAB>the source line, whitespace collapsed and its comment dropped`. Line
numbers are not in it, so editing around a site does not disturb it. The check fails when

- a line has **more** unchecked sites than the baseline allows (a new site, or a second copy of a
  baselined line), and also
- when it has **fewer** (a baselined site was fixed, or its line was reworded). That one is on purpose:
  an entry left behind would be headroom a later, identical line could slip into silently. Run
  `--update`, and the check is green again with a shorter baseline.

**Updating the baseline.** Prefer a preflight or a note; the baseline is for a site neither fits.

```sh
python3 scripts/check_alloc_sites.py --update     # rewrites scripts/alloc_sites_baseline.txt
git diff scripts/alloc_sites_baseline.txt          # read every added line
```

- **Removing lines needs no reason**: it means a site got its preflight (or was deleted). That is what
  the ratchet is for.
- **Adding or rewording a line needs a reason in the PR body**, one sentence per added line, such as
  "`foo.rs`: copies a 16-byte operand, not program-sized". Without it the baseline would only grow:
  every `--update` would absorb the finding the check exists to raise, and the file would stop meaning
  "sites nobody has looked at yet". A reviewer reads the baseline diff as a list of allocations the
  author chose not to check.
- A reworded baselined line (a renamed variable next to a `.to_vec()`) shows up as one stale entry and
  one new site: run `--update` and say "reworded, unchanged" in the PR.

**What it does not see.** It matches text, not types, so it cannot tell a program-sized `Vec` from a
fixed one: the baseline absorbs the small ones rather than an exemption list growing in the script. It
does not see a `let v: Vec<_> = it.collect()` (no turbofish), `Vec::new()` followed by pushes,
`.clone()` of an array, `format!`, `.resize()`, or allocation in `src/interp.rs` and the other
directories. It checks that a preflight exists above the site, not that its size matches, so an unrelated
small `check_alloc` 15 lines up passes a big allocation. One `// alloc-checked:` note covers any site
in the next three lines. The baseline is keyed by line text: fixing one site while adding another with
identical text in the same file nets to zero. `vec![[0u8; 4]; n]` is not seen. A `#[cfg(test)]` module in
its own file (`mod tests;`) is scanned. Those are the reviewer's.

## 2. Test vacuity: `check_test_vacuity.py`

`Interp::steps_used()` counts only while some `Limits` are set and is 0 otherwise
(`src/interp.rs`). A test that reads it without a limit asserts against 0, so `assert!(used < 40)`
passes whatever the code does. Likewise `memtrack::live_bytes()` reads 0 unless the test binary
installs a `#[global_allocator]`.

**Rule 1 (steps).** Every `#[test]` fn in `tests/*.rs` and in the `#[cfg(test)]` modules of `src/` whose
body, or the body of a helper it calls, mentions `steps_used` must also reach a limit setter:
`with_max_steps`, `with_max_time`, `with_max_memory`, `with_max_interp_memory`, `Limits::untrusted`, or a field write such as
`.max_steps = `. Any of them makes the count run. `set_limits(Limits::none())` is **not** a limit.
Helpers are found by name, transitively: in the same file, in `tests/common/`, and in `src/` only the
helpers inside a `#[cfg(test)]` item (a test that calls shipping code which itself reads
`steps_used` is fine). `HELPERS_THAT_SET_LIMITS` in the script (and `--limit-helper NAME` on the command line, repeatable) is the
allow-list for a helper the name scan cannot see, such as one defined in another test file: a test that
calls a name on it counts as having set a limit. It is empty today.

**Rule 2 (memory).** A test that reaches `live_bytes(` in a file with no `#[global_allocator]` fails.
A counting allocator of your own that forwards to `pscat::TrackingAllocator` is an allocator. A test
that only sets `with_max_memory` is not flagged: `set_limits` returns an error without the allocator
(`LimitsError`), so that test fails loudly instead of passing vacuously.

**An exemption** is a comment, `// vacuity-ok: <why>`, inside the test or on the lines above its
attributes. Use it for a test that asserts the zero on purpose. None is needed today (the one such test,
`no_limits_changes_nothing` in `tests/limits.rs`, sets a limit later in the same function).

**Failure** names the file, the line of the `fn`, the test, and the helper through which the read was
reached. **What it does not see:** a limit written as a struct literal (`Limits { max_steps: Some(1), .. }`), a const or a macro (use
`// vacuity-ok:`), a limit built but never installed, a helper whose name collides with a method of
another type (names are matched bare), a limit set in one branch while another reads (the check is per test,
not per path), a limit set after the read, a limit in a helper in a file the scan cannot follow, a memory
peak asserted against a figure so large it cannot fail, and tests in `tests/*/` subdirectories.

## 3. Numbers in notes: `check_notes_numbers.py`

A paragraph of a `notes/*.md` file that names exactly one `tests/data/*_cases.txt` file and says
"`N` cases" or "`N` programs" (up to two words between, as in "597 gs-measured programs"; commas in `N`
allowed) must have `N` equal to that file's rows: the lines that are neither blank nor `#` comments. A
paragraph is a run of lines that is not split by a blank line, a heading or a list item.

**Which paragraphs.** `--base REF` checks only the paragraphs of notes that the branch added or
touched, `git diff REF...HEAD` plus the working tree. CI passes the pull request's base commit. Why not
every note: a note is dated. "The second slice pinned 597" was true then; a later slice that adds rows
makes it differ from the file, and rewriting it would falsify the record. `--all` audits every note and
`--text FILE...` checks any Markdown (a PR body written to a file), all of it. On the tree today
`--all` finds one: `notes/1264-hit-testing-and-user-paths.md` says 123 programs for
`tests/data/setbbox_builders_cases.txt`, which has 146 rows (and had 146 when the note was written);
CI does not see it until that paragraph is edited.

**Skipped on purpose:** a paragraph that names two data files (which number belongs to which?); a number
that is a delta or a subset (`adds 12 cases`, `12 new cases`, `12 more programs`, `plus 3 cases`, ...); a
data file that does not exist; a paragraph with `<!-- notes-number-ok: <why> -->`, for the case where the
older figure is the point.

**Misreads to know.** A subset or a different noun phrase can read as the file's total ("the first 4
cases of `x_cases.txt`" is skipped, "ran 3 programs through the checker; data in `x_cases.txt`" is not):
add `<!-- notes-number-ok: ... -->`. A note whose name needs quoting in `git diff` (a space or a
non-ASCII letter) is skipped by `--base`, and so is an untracked note or one in a subdirectory of `notes/`.

**Not covered.** `DEVIATIONS` row counts (a `const` array in `tests/*.rs`): no note states one in
digits next to a path today ("21 differ on purpose, listed in `DEVIATIONS`" is a count in words of
a different shape), so it would be a pattern with no hits to test against. JSON fixture files. Counts in a
sentence without the path in the same paragraph. Spelled-out numbers.

## When a check is wrong

A false positive is a bug in the check, not something to exempt around quietly: fix the pattern in the
script and add a passing fixture for it to its `test_*.py`. A genuine exemption goes in the source
(`// alloc-checked:`, `// vacuity-ok:`, `<!-- notes-number-ok: -->`) where the next reader sees it, never
in a list in the script.
