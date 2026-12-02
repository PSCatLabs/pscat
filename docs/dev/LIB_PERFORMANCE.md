# Keeping `lib/` fast

For anyone changing the PostScript libraries (`lib/*.ps`). The user-facing guide is
[`docs/guides/performance.md`](../guides/performance.md). This page covers the rules for library
code and how to show that an optimisation changed nothing it shouldn't. The measurements behind it
are in [`notes/1580-perf-measure-kernel-texture.md`](../../notes/1580-perf-measure-kernel-texture.md).

## Rules

- **`} bind def`** for every procedure in `artkit`, `paintkit`, `drykit`, `drychalk` and
  `drycharcoal` (AGENTS.md; `tests/libbind.rs` enforces it). Tunables and procedures meant to be
  overridden stay names: `bind` only replaces operators, so `dkbudget` and other library names stay
  late-bound.
- **`//name` only for helpers nobody overrides.** `//pjheight exec` saves a lookup per call, but an
  `//` reference is fixed at load time. A prototype or a test that redefines the helper is
  silently ignored. Leave a hook (`dcbuildfield`, `dcpaintfield`) as a plain name.
- **No per-mark dictionaries or option lookups.** Read options once, at the top of a preset, into
  names. A `<< >>` per mark costs as much as a dozen operators.
- **Clip once per group, not per mark.** A clip costs several fills.
- **Keep pure per-cell work pure.** A height, hash or field that depends only on the cell can later
  move into a `kernelarray`. A function that reads a running `rand` stream or a memo dict cannot
  move without a rewrite.
- **Count objects executed, not `def`s.** In pscat a `def` costs about one operator (#1604). What
  costs is every name, number and operator the loop runs, so a stack-carried rewrite pays only when
  it also drops the pushes and lookups around the `def`s, and terms hoisted out of an inner loop
  pay most. `roll` and `index` cost too: a stack-carried `pjheight` memo hit gained nothing.
- **Avoid `getinterval`, strings and dicts inside a per-cell function** you may want to compile. They
  are not in the kernel subset ([kernels guide](../guides/kernels.md#what-compiles)). `aload pop pop`
  gives the same numbers as `0 n getinterval aload pop` when the array's length m is known: `aload`
  then m - n `pop`s.

## Where library time goes

- **The interpreter.** Interpreting library PostScript is 69 to 96% of every drykit and paintkit
  workload measured (86 to 96% for strokes). Rasterising is 2 to 23%.
- **Chalk.** 94% of a chalk stroke is `dkcatch`:
  - the swept-band walk (`dkcell`, a dict lookup per cell visited and a dict write per new cell);
  - the per-cell arithmetic in `dkemit` (a compiled `kernelarray` under pscat since #1608);
  - one ellipse path per knuckle (`dkoval`; under pscat one `.appendovals` call per catch since
    #1587).
- **Paint.** `pjcatch` is the same cost in paintkit: 70% of a `/Touch` stroke on a `pkcanvas`.

A change that does not touch those paths will not move a chalk render. The notes list the
follow-ups that would: a native multi-ellipse path builder, and a kernel-built clip mask.

**Many ellipses in one call: `.appendovals`** (#1587). `values stride kappa .appendovals -`
appends one ellipse per row of a flat number array, each a moveto, four curvetos and a closepath,
bit for bit the path paintkit's `pjoval` (stride 4: `cx cy rx ry`) or drykit's `dkoval` (stride 6:
`cx cy ux uy a b`) builds with the same kappa. Collect the rows between `[` and `]` in the loop that
used to call the procedure, then make one call. It is pscat-only: probe for it with
`systemdict /.appendovals known` and keep the procedure as the fallback for Ghostscript and the
kernel shim. `dkcatch` and `pjcatch` do this: chalk-proof's poster runs 1.18x fewer instructions
(1.13x CPU), drykit strokes 1.06 to 1.20x, a `pkcanvas` catch 1.08x. The per-cell arithmetic and
the band walk around it stay (`notes/1587-native-multi-ellipse-path-builder.md`).
#1604 then put `dkemit`'s knuckle values and `dkcell`'s per-cell values on the stack and hoisted the
band walk's column terms: 1.11x more on the poster and drykit strokes, byte-identical. More than half
of what `dkemit` spends is now paintkit's `pjheight`, `pjmottle` and `pjhash`
(`notes/1604-dkemit-dkcell-stack-carried.md`).
#1608 then compiled those: under pscat `dkemit` computes every cell's knuckle with one
`kernelarray` (`dkkrow`, reading `pjhpure`, a memo-less copy of `pjheight` that reads no
dictionary) and gathers the passing rows for `.appendovals`. Byte-identical, 1.51x fewer
instructions on the poster, 1.5 to 1.8x on drykit strokes, 1.2x on a `dcchalk` stroke with its board, 1.3x on growing frames; Ghostscript and the
shim keep the interpreted loop (`notes/1608-dkemit-knuckles-kernelarray.md`).

**A per-pixel field as kernels: drychalk's board** (#1588). `dcbuildfield` builds the board's haze
field with two `kernelarray`s (the coarse grid, then the bilinear samples) and `dcpaintfield` paints
it with a `kernelimage`, when both are native (`systemdict /kernelarray known`; the shim defines
them outside `systemdict`, so Ghostscript and the shim run the interpreted passes, kept as the
fallback). It is byte-identical, about 30% fewer instructions on `dcboard` (61% fewer on a board with the maximum swipes, smudges and wipes)
(`notes/1588-drychalk-haze-field-kernels.md`). To make `dcfield` compile its one `getinterval` was
written as `aload pop` and `pop`s, valid because every record is 10 numbers.
`tests/drychalk.rs` checks both paths against each other and `.kernelstats`.

## Measuring a library change

1. **Workloads.** Use
   [`docs/dev/design/drymedia/prototypes/perf1580/`](design/drymedia/prototypes/perf1580/): a full
   board, a growing stroke, one stroke per paintkit preset, and, one directory up, the #283 proxy
   (`surface_cost.ps`). Add your own beside them if none exercises the path you changed.
2. **CPU time, best of N, interleaved.** For two library trees, `perf1580/bench.py` gives the best of
   N CPU times per workload. For two binaries, use `scripts/bench_compare.sh` (it adds an
   identical-binary control as the noise floor). With other agents on the machine, a gap under
   about 5% is noise.
3. **Where it went.** Run `pscat --profile`, and `--profile-ops` for operator time. For the
   interpreter's own split, use `sample` (macOS) and `perf1580/split.py`.
4. **Same pixels.**
   - An optimisation must render byte-identically unless the issue says otherwise:
     `scripts/identity_check.sh BASE_WORKTREE --loader lib/<name>.ps` (header: the base tree, the
     control).
   - A kernel rewrite also needs `/strict .kernelmode` (a fallback is an error) and `.kernelstats`
     (compiled, partly interpreted, interpreted).
   - `perf1580/identity.sh` is the pattern for a prototype loaded on top of the library.
   - A change that cannot be byte-identical needs a stated tolerance and a perceptual review
     (`docs/dev/work-issue/visible-change.md`).
5. **Write it down.** Put the numbers, the method, the load average and the commit in the issue's
   `notes/` file.

Performance is below correctness and output quality in this repo's goals (AGENTS.md). Never trade a
render's look for speed without the issue asking for it.
