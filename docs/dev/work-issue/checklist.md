# work-issue: pscat's repo-local checklist

The work-issue skill (`.claude/skills/work-issue/`) is repo-agnostic since #1547: anything that
only makes sense for pscat lives here, and `SDLC.md`'s frontmatter points the skill at it
(`work_issue.references.checklist` and `.limits_checklist` name this file). The skill's own
`pitfalls.md` keeps the general rules; read this file at step 5 (and wherever the skill says "the
repo checklist").

## Step 5 checklist (pscat)

Cheapest first, before the long gate:

1. `cargo fmt --all -- --check` (seconds) before everything else. With it, `python3 scripts/check_test_classes.py` (seconds): a new `tests/*.rs` file must have its line in `tests/test_classes.txt`, or CI's `source-lints` fails. Also `python3 scripts/check_licences.py all` (seconds) when the change adds a tracked binary (a PNG, font or data file): every one must match an entry in `licenses/assets.json`, or CI's `licences` job fails.
2. A new library's first `%%SelfTest` block needs a line in
   `selftest/libraries.txt`. A new top-level artkit name needs an entry in
   `ARTKIT_INTERNAL` in `src/capabilities.rs`. Check with
   `PSCAT_PROFILE=ci ./scripts/selftest.sh` and
   `cargo test --profile ci --test capabilities` (about 30 s together).
3. In a `lib/` file that opts into the `% @kind` catalog, `build.rs` (`find_top_level_defs`)
   only understands `/key value def` at depth 0 where `value` is ONE object (a number, a
   name, a string, or a balanced `{}`/`[]`/`<< >>` group). It panics on `/name N dict def`
   ("`def` with no `/name` two positions back on the depth-0 stack"), which fails every build,
   not just your test (untagged `LEGACY_FILES` such as `lib/etching.ps` still use that
   shape). Use a `<< >>` literal (`/name << /k v >> def`), or a probe-first def whose `def`
   sits at depth 1, as `lib/lettering.ps` and `lib/drykit.ps` do with `where`:
   `/name where { pop } { /name N dict def } ifelse`. Run `cargo build` before the long gate to
   see a panic in seconds.
4. Any `lib/` change that must render byte-identically (a paintkit slice, but equally an artkit,
   hatchkit or other library change, or a refactor): `scripts/identity_check.sh BASE_WORKTREE
   --control FILE` (see its header: one shared binary, one negative control). Default files: those
   that load `lib/paintkit.ps`. For any other lib add `--loader lib/<name>.ps` (repeatable; it also
   picks files that reach the lib through another lib, so `lib/artkit.ps` covers about 63 files in
   ~70 s) or `--files LIST` (tracked paths, one per line). Multi-page output (`page-001.png`, ...)
   is compared page by page. Order matters: rebase LAST (step 5.5), then create the base worktree
   from the rebased branch's base, `git worktree add --detach <path> "$(git -C "$WORKTREE_DIR"
   merge-base HEAD origin/main)"`, then run the check. Pick `<path>` outside the repo and NOT ending
   `-issue-<N>` (step 3 resumes on that suffix); write the exact path down for step 9. Right after
   `git worktree add` run `bash "$WORKTREE_DIR/scripts/worktree_target.sh" link <path> idbase-<N>`
   so the base build lands on the external drive too (#1281); step 9 unlinks it. A rebase after
   the check leaves a stale base: re-create the base and re-run (matrix in "Rebase and merge
   rules"). The control driver may live in `<SCRATCH>`: pass it by absolute path. A pure
   refactor has no new key to use as the control: append a marker (`printf '\n/probe true def\n' >>
   BASE/lib/<name>.ps`, uncommitted, in the base) and let the control draw by `/probe where`. That
   proves each tree loads its own lib; keep the marker out of the branch. The corpus can take
   minutes at gallery resolution: run the check with `run_in_background: true` and a log
   (pitfalls "Long foreground commands"). A `SKIPPED` line (and the closing WARNING) is a file that
   fails identically in both trees (#504: `tw_proto.ps` needs an untracked `twglyphs.ps`): not a
   difference, so do not chase it; an `ERROR` still means a failure that differs between the trees.
   **A change under `src/` (interpreter, operators, rasteriser) is the standard case for the two-binary
   form (#335):** `scripts/identity_check.sh BASE_WORKTREE --base-bin BASE_BIN --head-bin HEAD_BIN
   --control FILE --loader lib/artkit.ps` (or `--files LIST`). The base tree renders with the base
   binary, the head tree with the head binary, so no wrapper that picks a binary by cwd is needed.
   Build the base binary FROM the base worktree, in the background (a cold release build takes
   minutes): `scripts/build_base_bin.sh BASE_WORKTREE "<SCRATCH>/base-pscat-<N>"`; it copies the
   binary out because a shared target dir would let the head build overwrite it. The head binary is
   `cargo build --release --bin pscat` in `$WORKTREE_DIR`. Give both flags or neither, and not with
   a positional BIN. The control must use behaviour only the head binary has (for an operator fix,
   the call that used to raise the error): it must render differently, which proves each tree ran
   its own binary; exit 2 otherwise. Use a lib corpus wide enough to reach the operator
   (`--loader lib/artkit.ps`, about 63 files), since the default paintkit pick is narrow. If the
   change touches both `src/` and `lib/`, the base tree is still the merge-base worktree. List the
   base worktree for step 9's `EXTRA_WORKTREES` (the binary in `<SCRATCH>` dies with the session).
   **An intended visible change (#674):** `--expect-diff LIST` (tracked paths, one per line) lets the listed
   files differ (`EXPECTED` lines) and fails if one of them comes out identical (`UNCHANGED`: the change did
   not take effect). A listed file is compared even if the pick leaves it out; one new in the branch exits 64. Every other file must still be identical. A run
   that needed it is a tier (b) visible change (perceptual-review.md); without it, identical means tier (a).
   Timing guard (not a goal): `scripts/bench_compare.sh BASE_BIN HEAD_BIN FILE [N]` prints CPU
   min/median for base, head and an identical-binary control. It is fine to stop a running bench
   and report a partial sample when the coordinator narrows the scope, or just use a small N.
5. Every pscat probe you run by hand needs `--headless`, or `-e`/`--png`. Without one of
   them pscat opens a window and the call blocks until it is closed:
   `pscat --headless -e '3 4 add ='`, `pscat --png <SCRATCH>/probe-<N>.png file.ps`.
6. Then the full gate in step 5.5.
7. **Light path for a docs-only diff (#674).** The gate choice only: a specimen PNG under `docs/` takes the light
   gate here and is still a visible change at step 8.10. Gallery renders and fonts are outside `docs/`: full gate. Read `light_gate` from `git show origin/main:SDLC.md`
   (the policy in force). If every changed path is in its `paths` and none in its `exclude` (for today's
   values, `docs/*` and `notes/*` excluding `docs/guides/*`, the check is: `git -C "$WORKTREE_DIR" diff --name-only origin/main...HEAD | grep -Ev '^(docs|notes)/' ; git -C "$WORKTREE_DIR" diff --name-only origin/main...HEAD | grep '^docs/guides/'`
   both print nothing), run `light_gate.command` from `SDLC.md` instead of the full gate, and write `quality gate light`
   in the report. CI still runs everything. `docs/guides/` is excluded because tests run its samples
   (`tests/landscape_cookbook.rs`, `tests/headline.rs`). Root Markdown, skills, test data and fonts are not on the
   list either: tests and checkers read some of them (`plugin_check.py`, `check_licences.py`, `tests/data/`).

## First-pass limits checklist (#1527)

Codex rounds on `src/` PRs keep finding the same defects in code that spends the interpreter's step,
time or memory budget. Before you open the PR, check each item below against your diff; each one was
a review finding more than once. Hard rule on a PR that adds or changes an operator, a filter or a
loop in `src/`: the answer to every item is in the PR, not in the next review round. The canonical
copy is in `docs/dev/DISPATCH.md` ("First-pass limits checklist"); `python3 scripts/test_codex_review_prompt.py`
fails when the copies differ.

<!-- limits-checklist:start -->
1. Every allocation goes through the central allocation check (`Interp::check_alloc`) BEFORE it happens, never after the memory is taken.
2. Work is charged in proportion to its size (bytes copied or scanned, items visited: `charge_steps`, `charge_copy`, `charge_scan`), not a flat one step per call.
3. Every loop that can run long polls the clock and the step limit (`poll_limits`), including a loop inside one operator.
4. A final cumulative budget look comes before EVERY return of a limited operation: the successful return, each early return and each error return.
5. A refused or stopped call leaves its operands and the interpreter state unchanged (the operand ledger: take operands through `pop`, `pop_num` and `pop_int`; check before changing `ostack` directly; call `keep_operand_stack` where the code sets the stack by hand).
6. Each test of a limit sets one and asserts `steps_used()` is nonzero, so a charge that went missing fails the test.
7. Mutation-check each new charge: delete it, run its test, see the test fail, put it back.
8. A heap-peak test uses names and strings that are not already interned (a name is stored once: reuse one and the heap grows by nothing, so the test passes for the wrong reason).
9. The repro snippet from each review finding goes into a test (a `tests/*.rs` case or a `%%SelfTest` block) in the same commit as its fix.
<!-- limits-checklist:end -->

When the operator cost-conformance test and the Ghostscript grid pages exist, link them here.

## pscat pitfalls

- **PostScript probe harnesses (executed names, `$error`).** In a hand-written probe, hold each
  callable you want to run later in a 1-element array (`[ { ... } ]`, run it with `0 get exec`),
  so storing and fetching it never executes it by accident; and stringify `$error /command` the
  moment you read it (`$error /command get 64 string cvs`): it is an executable name, and left
  as an object it executes (or errors) the next time it passes through the program flow. This
  is the auto-execution trap.

- **A new `xcheck`-array guard must accept `packedarraytype`** (from #271 / PR #300). Ghostscript's
  `true setpacking` turns `{ ... }` procedures into packed arrays, and `type` then says
  `packedarraytype`, not `arraytype`; a guard that tests `type /arraytype eq` rejects a valid
  procedure there. Accept both (`dup type /arraytype eq 1 index type /packedarraytype eq or`),
  and add a test that runs under a real Ghostscript with `true setpacking`, not only pscat's own
  suite (a guard that has never seen gs's packed arrays passes every pscat test).

- **Timing assertions in tests** measure CPU time, never wall time. The convention and helpers
  are in AGENTS.md ("Code quality bar") and `tests/common/mod.rs`; do not restate the numbers here.
  Pick the shape by the question:
  - An **absolute budget** (a fixed cost with a documented cap, DRYMEDIA.md 6.2: a CI test render takes
    2 s or less): `within_cpu_budget(what, budget, 3, || ...)`, best of 3. It catches a large regression
    (3-8x), not 2x, so use it only where the cap is a requirement, not a tuned guess.
  - A **self-relative bound** (a guard must not walk the path first; no fixed cap exists): time both
    sides with `cpu_time_of` / `thread_cpu_time` in the same run and assert `guarded <= k * baseline`
    (k a few). Best of N for both, N >= 5, so one slow sample cannot fail the suite.
  - Never `Instant` in a test. Add a negative check so the test can fail: the identical assertion with
    the guard disabled (a flag, an env var, the old build) must fail, and for a budget test
    `PSCAT_TEST_BUDGET_SCALE=0.001 cargo test --profile ci --test <file> <name>` must fail (apply
    `scale_budget` to a hand-rolled bound). If the unguarded run passes, the test does not measure the guard.

- **A `src/` change to an operator runs `tests/operator_cost_conformance.rs`** (#1524): work on a
  large operand must be charged against the limits, and a new operator needs a row in
  `tests/data/operator_cost_classes.txt`. Run it alone before the gate (about 15 s:
  `cargo test --profile ci --test operator_cost_conformance`); `docs/dev/OPERATOR_COSTS.md` says how
  to read a failure and classify an operator. Codex's commonest finding on limit PRs is a charge this
  test would have caught.

- **The `@param` unit vocabulary is closed.** A `lib/` `@param` description starts with a unit from
  the list in `tests/capabilities.rs` (`unit_is_known`: `points`, `degrees`, `count`, `0..1`, `ratio`,
  ... and the `fraction of`/`per`/`array of`/`U or V` forms). Check a new parameter's unit against it
  before the gate: `cargo test --profile ci --test capabilities` takes seconds, and the full gate
  fails on it minutes later (`notes/195-units-on-every-param.md`).

- **Tests in a binary that uses `TrackingAllocator` must hold a shared mutex** (#773, from PR
  #813/#820). `TrackingAllocator` is the process-wide memory limit (e.g. `tests/realsio_memory.rs`);
  the tests of one binary run in parallel threads of one process, so one test's limit trips another's
  allocation. Every test there takes the file's lock first (`serial()` in `realsio_memory.rs`,
  tolerating a poisoned lock with `unwrap_or_else(|e| e.into_inner())`). The flake may show only
  on the push-to-main CI run, so a new test in such a binary without the lock can pass the PR and
  break `main`.
- **The claim race tests run with `OLD_REF=6a4cd71`** (#1590). The skill's
  `scripts/test-claim.sh` defaults `OLD_REF` to empty, so a repo that copied the skill skips the
  compatibility tests. pscat still has the #281 scripts at `6a4cd71`: after an edit to `claim.sh` or
  `heartbeat.sh`, run `OLD_REF=6a4cd71 bash .claude/skills/work-issue/scripts/test-claim.sh`.
