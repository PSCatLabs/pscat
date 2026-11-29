## Source lints: allocation sites, test vacuity, notes numbers (issue #1526, 2026-11-29)

Three scripts that remove findings Codex rounds kept repeating, run by one ubuntu job in CI
(`source-lints`). The how-to is `docs/dev/lint-checks.md`; this is what was measured and decided.

### Measured on the tree at `feature/0.8.0` 5904e4b2

- **Allocation sites** (`src/ops/**`, `src/gfx.rs`, outside `#[cfg(test)]`): 52 sites after dropping the
  constant forms (`vec![0; 16]`, `b"pscat".to_vec()`, an empty `Dict::new()`): 16 have a
  `check_alloc`-family call above them in the same fn, 0 carry a note (the convention is new), 36 are in
  the baseline (35 entries). By pattern: 28 `.to_vec()`, 19 `with_capacity`, 4 `vec![x; n]`, 1
  `from_utf8_lossy(..).into_owned()`, 0 `.collect::<Vec` outside tests, 0 `rc_dict` (both raw hits were
  `Dict::new()`, empty, so the pattern now skips it). Distance from the preflight to the site: 10 sites
  within 3 lines, 12 within 5, 14 within 10, 16 within 20 (the farthest is 17: `ops/upath.rs`).
  The 36 baselined sites, read one by one, are three kinds:
  - **Bounded by construction, a false positive of the pattern** (about 10): `corners.to_vec()` and
    `domain.to_vec()` (four numbers), `convert.rs` `from_utf8_lossy(&out)` (at most 64 digits),
    `image.rs` `default_decode` (`ncomp * 2`, `ncomp` at most 4), `params.rs:393` (a static table),
    `realsio.rs:189` (at most `CHUNK`), `level2.rs:60` `packedarray` (`n` is checked against the operand
    stack's depth on the line above; `9999999999 packedarray` is a `stackunderflow`), the `gfx.rs` ramp
    and polygon copies.
  - **A copy of an operand that already exists** (about 20): `pop_ps_string(it)?.to_vec()` in
    `file`, `renamefile`, `deletefile`, `filenameforall`, `show` and its variants, `setdash`'s
    `Vec::with_capacity(a.len())`, `pdfmark` (its `string` helper charges `self.bytes(len)` on the line above,
    a budget the script does not know), `realsio.rs:195`. Each is at most as large as the string or array
    it copies, so a program cannot ask for more than it already holds; they are the sites a future
    `charge_copy` would cover, and exactly what the baseline is for.
  - **Sized by image dimensions** (3): `gfx.rs` `place_raster`, `vec![0u8; row_bytes * h]` and the
    two `Vec::with_capacity(w * h ..)` of the PDF recorder. The function's doc says "the caller has
    charged the work" (#1407), so they are covered one level up: the pattern cannot see a caller.
    Annotate them `// alloc-checked: charged by the caller, #1407` when `src/gfx.rs` is next edited.
- **Test vacuity**: 4284 `#[test]` fns in 324 files; 45 of them reach `steps_used`, 9 reach
  `live_bytes`. 0 fail today, so there is no baseline for this check. The first version followed
  helper names into shipping code in `src/` and reported 107 false positives: a test calling `begin_source` (which reads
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
