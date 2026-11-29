## Source lints: allocation sites, test vacuity, notes numbers (issue #1526, 2026-11-29)

Three scripts that remove findings Codex rounds kept repeating, run by one ubuntu job in CI
(`source-lints`). The how-to is `docs/dev/lint-checks.md`; this is what was measured and decided.

### Measured on the tree at `feature/0.8.0` 5904e4b2

- **Allocation sites** (`src/ops/**`, `src/gfx.rs`, outside `#[cfg(test)]`): 54 sites after dropping the
  constant forms (`vec![0; 16]`, `b"pscat".to_vec()`): 16 have a `check_alloc`-family call above them in
  the same fn, 0 carry a note (the convention is new), 38 are in the baseline (37 entries). By pattern:
  28 `.to_vec()`, 19 `with_capacity`, 4 `vec![x; n]`, 2 `Rc::new(RefCell::new(Dict`, 1
  `from_utf8_lossy(..).into_owned()`, 0 `.collect::<Vec` outside tests. Many baselined sites are
  plainly small (`domain.to_vec()` of two numbers); the baseline absorbs them instead of an
  exemption list in the script. Distance from the preflight to the site: 10 sites within 3 lines, 12
  within 5, 14 within 10, 16 within 20 (the farthest is 17: `ops/upath.rs`).
- **Test vacuity**: 4284 `#[test]` fns in 324 files; 45 of them reach `steps_used`, 9 reach
  `live_bytes`. 0 fail today, so there is no baseline for this check. The first version followed
  helper names into shipping code in `src/` and reported 107: a test calling `begin_source` (which reads
  `steps_used` itself) is not a vacuous test. In `src/` only the helpers inside `#[cfg(test)]` items are
  followed now.
- **Notes numbers**: 26 "N cases/programs" phrases in 495 notes; 3 sit in a paragraph that names exactly
  one `tests/data/*_cases.txt` file, so are compared. 2 are right (`notes/1264`: 597 for
  `upath_region_cases.txt`; `notes/1270`: 632 for `params_cases.txt`), 1 is wrong:
  `notes/1264-hit-testing-and-user-paths.md:280` says 123 programs for `setbbox_builders_cases.txt`,
  which has 146 rows, and had 146 in the commit that added the note's sentence (#1520). It is the
  "says 120, there are 128" kind of finding. Not edited here (another issue's note); it fails the
  moment someone edits that paragraph.

### Decisions

- **Notes check is scoped to changed paragraphs in CI** (`--base`), with `--all` as the audit. Notes
  are dated, and a later slice that adds rows to a data file would otherwise fail CI on the older
  note, which can only be fixed by rewriting history or by an exemption.
- **Baseline fails both ways.** A count above the baseline is a new site; a count below it is a stale
  entry. Otherwise a fixed site leaves headroom an identical new line could use unseen.
- **Memory vacuity is "`live_bytes()` without an allocator"**, not "asserts a peak without a cap":
  `with_max_memory` without the allocator is an error (`LimitsError`), so that test is loud, and a peak
  measured without a cap is a measurement. What passes silently is a heap that reads 0.
- **Not done:** `DEVIATIONS` row counts in notes (no note states one in digits next to a path, so
  there is nothing to test the pattern on), typed `let v: Vec<_> = ....collect()`, `.resize()`,
  `src/interp.rs` allocations, `required_status_checks` (the owner's call).
