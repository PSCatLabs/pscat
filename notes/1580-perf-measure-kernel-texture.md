## drykit and paintkit hot paths measured, a kernel layer prototyped, performance docs written (issue #1580, 2026-12-01)

The owner asked whether drykit and paintkit could learn from the fractal clouds work (compiled
kernels, SIMD). This note measures where their time goes, prototypes one kernel layer, measures
`--bands`, and lists the follow-ups. The guide written from it is
[`docs/guides/performance.md`](../docs/guides/performance.md). The library authors' section is
[`docs/dev/LIB_PERFORMANCE.md`](../docs/dev/LIB_PERFORMANCE.md). Short references were added to the
psart and pscat skills. No library file changed. Every workload, the prototype and the two scripts
are in [`docs/dev/design/drymedia/prototypes/perf1580/`](../docs/dev/design/drymedia/prototypes/perf1580/).

**The short answer.** Kernels help the one drykit layer that is already a per-pixel function, the
board's haze field: byte-identical and 27 to 29% off a board. But chalk's time is somewhere else.
**94% of a chalk stroke is building its catch.** The catch is a clip path of thousands of knuckle
ellipses, emitted one `curveto` at a time by interpreted code. `kernelimage` cannot take that
over: it paints colour, and it cannot make a clip. psanim's chalk film has a bigger lever than
either of these. It redraws every stroke whole, once for each frame the stroke spans, so the
film draws its chalk about 10 times over.

### Method

- **Build and machine.** pscat at `44495aeb` (main), `cargo build --release`, on an Apple M4 laptop
  with 10 cores. Ghostscript was 10.07.1.
- **CPU time** is the child's user plus system seconds, best of 3 (`bench.py`). The prototype rows
  are best of 7, interleaved. Other agents' jobs had the load average at 4 to 42, so
  rows under about 20 ms are noise-limited. Wall time is quoted only for `--bands` and kernels,
  where using more cores is the point.
- **Time split.** macOS `sample` at 1 ms, run over a whole render, and split by `split.py`. Each
  sample is charged to the outermost frame on its stack that falls in one of these buckets: PNG
  output, image or kernel, compositing (groups, layers, blur, and tiny-skia's blend pipeline), raster
  (fill, stroke and clip coverage), path construction, gsave and colour state. Anything left under
  `pscat::interp` is *interpreter*: dispatch, name lookup, the arithmetic and dict operators,
  `Value` clone and drop, and allocation. Short paintkit workloads were looped (`/REPEAT`) to get
  enough samples.
- **Procedure split.** `pscat --profile` gives inclusive and exclusive time per named procedure.
- **gs** ran the same files at the same size, as information only (AGENTS.md: gs is a correctness
  reference, not a target).
- **psanim** was built from a read-only clone of `PSCatLabs/psanim` at `71c8736`, against this tree
  (`cargo build --release -p psanim-cli --config 'paths=[...]'`). It used `psanim bench --count N`
  and `psanim render`.

### Workloads and numbers

| workload | file (prelude) | pscat CPU | gs CPU | interp | path | raster | composite | image | output |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| #283 proxy, core, 144 dpi | `surface_cost.ps` (`/MODE 6 /TOUCH 0.82 /PEN 36 /GRAIN 0.4 /LEVELS 2`) | 15.5 s | 6.3 s | 90% | 2% | 7% | 1% | 0 | 1% |
| #283 proxy, ghost, 144 dpi | same, `/LEVELS 1` | 5.7 s | 2.5 s | | | | | | |
| libraries loaded, nothing drawn | `libs.ps` | 0.02 s | 0.04 s | | | | | | |
| chalk-proof's board (`dcboard`, ghost writing) | `board_only.ps` | 0.65-0.70 s | 0.30 s | 86% | 2% | 4% | 1% | 2% | 6% |
| chalk-proof's poster: board plus all 149 strokes, once | `chalkproof_poster.ps` | 5.5-5.9 s | 2.8 s | 90% | 2% | 7% | 0 | 0 | 1% |
| a board alone (720x480) | `grow_frame.ps` (`/FRAMES 0`) | 0.22 s | | | | | | | |
| one 400 pt `dcchalk` stroke (plus that board) | `grow_frame.ps` (`/FRAMES 1`) | 0.39 s | 0.19 s | | | | | | |
| 25 growing frames, `/From 0 /To k/25` | `grow_frame.ps` (`/FRAMES 25`) | 2.05 s | 0.96 s | 91% | 2% | 6% | 1% | 0 | 1% |
| 25 frames of the whole stroke, clipped to a slice (chalk-proof's way) | `grow_clip.ps` (`/FRAMES 25`) | 3.5-3.7 s | 1.7 s | 91% | 2% | 7% | 1% | 0 | 0 |
| the drawing surface alone | `drystrokes.ps` (`/MEDIUM 0`) | 0.02 s | | | | | | | |
| one 400 pt `dkstroke`, `/Width 3` | `drystrokes.ps` (`/MEDIUM 1`) | 0.16 s | | | | | | | |
| one 400 pt `dycrayon`, `/Width 6` | `drystrokes.ps` (`/MEDIUM 2`) | 0.26 s | | | | | | | |
| one 400 pt `dhstroke /Medium /compressed` | `drystrokes.ps` (`/MEDIUM 3`) | 0.23 s | | | | | | | |
| `pkdry`, a 600 pt stroke, default | `pkdry.ps` | 0.05 s | 0.04 s | 96% | 1% | 2% | 0 | 0 | 0 |
| `pkdry /Bristles 100` | `pkdry.ps` (`/BRISTLES 100`) | 0.23 s | 0.10 s | 95% | 2% | 3% | 0 | 0 | 0 |
| `pkwash`, most of a 720x480 page | `pkwash.ps` | 0.02 s | 0.04 s | 82% | 1% | 13% | 4% | 0 | 0 |
| `pkpaper`, a whole 720x480 page | `pkpaper.ps` | 0.02 s | 0.04 s | 69% | 7% | 23% | 1% | 0 | 0 |
| `pkcanvas`, then `pkdry /Touch 0.6` (a catch) | `pkcanvas_dry.ps` | 0.15 s | 0.11 s | 92% | 1% | 6% | 2% | 0 | 0 |

The paintkit baseline (`paintkit_libs.ps`: load and fill the page) is 0.01 s. Subtract it from the
paintkit rows. Each chalk row includes its own board.

The stroke rows (`grow_*`, `drystrokes`) are from one interleaved run, taken from its one round where
CPU and wall time agreed (an uncontended round). Under heavy load, CPU time on this machine rose by up
to 1.7x, so this note compares numbers within a run, not across runs. The #283 proxy printed its
cell counts again, 827978 (core) and 427464 (ghost), exactly #283's. The issue names `--stats`; pscat
has no such flag, and `--profile` / `--profile-ops` were used instead.

**psanim films** (1280x720, one thread):

| film | what was run | result | split |
|---|---|---|---|
| chalk-proof (1110 frames, persistent) | `psanim bench --count 1110 -j 1` (no output) | frames: mean 52 ms, median 12 ms, p95 243 ms, max 739 ms; 57.5 s in all; load 0.7 s (an earlier run under heavy load read 101 ms a frame) | |
| chalk-proof | `psanim render -o dir/` (PNGs) | 133 s wall, 121 s user | interp 57%, raster 5%, composite 1%, **PNG output 37%** |
| huzzah (particles: fireworks and confetti, 360 frames, pure) | `psanim bench`; `render --from 6.5 --to 9.5 -j 1` sampled | median 32 ms a frame, max 92 ms; 4.3x on 10 threads | interp 4%, raster 21%, **composite 28%** (glow blur, groups), **PNG output 46%** |

**"About 10 minutes" did not reproduce.** psanim's input on the issue says chalk-proof takes about
10 minutes. On current main it takes 57.5 s to draw without output, which matches psanim's own
`docs/benchmarks.md` (57.9 s), and 133 s to render to PNGs on a loaded machine. The 10 minutes may have included video
encoding, an older pscat, or a heavier draft of the film. The figures here are what the
psanim `main` source does today.

### Where the time goes

- **Everything chalk is interpreter time.** Interpretation is 86 to 96% of every chalk and stroke
  workload (69% and 82% for the 10 ms `pkpaper` and `pkwash`), and rasterising is 2 to 7% (13 to 23% for those two). That is what #283 found, after #323 and #307. The
  interpreter time is the libraries' own PostScript, not a slow operator.
- **In a chalk stroke, the catch is almost everything.** In the poster, `dcchalk` takes 5.74 s and
  `dkcatch` 5.39 s of it (94%). Within the catch:
  - `dkemit` takes 2.65 s exclusive. It runs once per catch, loops over the recorded cells, reads
    each cell's height and hash, and sizes its knuckle.
  - `dkcell` takes 1.48 s over 1.1 million calls. It is the swept-band walk's per-cell nearest-segment
    bookkeeping, done in a dict.
  - `dkoval` takes 1.06 s over 574,000 calls. Each call is one ellipse appended as four `curveto`s.
  - The ink (`dkZink`) is 0.10 s.

  `pkcanvas` with a `/Touch` stroke is the same pattern in paintkit: `pjcatch` is 111 ms of 157.
- **Per pixel and pure (kernel candidates).**
  - drychalk's haze field (`dcbuildfield`, 0.27 s of a 0.65 s board): a value-noise field with
    swipes, smudges and wipes, sampled on a grid and bilinear between grid points. It is prototyped
    below.
  - The knuckle parameters in `dkemit`: height (`pjheight`), centre jitter (`pjhash`) and size. Each
    is a pure function of the cell, but they feed geometry (an ellipse path), not pixels. They are
    a `kernelarray` candidate only together with a native way to append many ellipses to a path
    (follow-up 2).
- **Geometry, or ordered state (not kernel candidates).**
  - `dcgrain` (0.20 s): its specks come from one sequential random stream, `dcrand`.
  - `pkpaper`'s flecks: a scatter from the caller's or the seeded `rand`. At 10 ms per page it is
    not worth moving.
  - `pkdry`'s bristle ribbons (`pkribbon`: 204 ms of 284 at `/Bristles 100`).
  - The catch's swept-band walk.
  - The chalk ink.
- **Cost is set by stroke length and catch cells, not pixels.** The board rises from 0.65 s to
  0.82-0.93 s from 72 to 144 dpi. The proxy at 144 dpi is the #283 figure. #1414 found the same
  for paint.
- **gs is 2 to 2.5x faster on chalk and level on paint.** Chalk is dominated by interpreted
  arithmetic and dict traffic, where gs's interpreter is faster. Paint at these sizes is near the
  noise floor for both.
- **The #283 proxy dropped further after #283's re-measure.** The core went from 15.9-16.1 s to
  15.5 s, and the ghost from 9.3 s to 5.7 s. Core plus ghost is now 21.2 s, against DRYMEDIA 6.2's
  30 s budget.

### The chalk film: growing strokes

chalk-proof's 149 strokes cost 5.5-5.9 s drawn once each. The film spends 57.5 s drawing them,
**about 10 times the chalk**, because of how it draws a stroke that spans several frames:

- each frame draws that stroke **whole** with `dcchalk`;
- the stroke is clipped to `trimpath strokepath` of the part written in that frame;
- the clip does not shorten the catch or the ink, so each frame pays for the whole stroke.

`grow_clip.ps` measures this form on one 400 pt stroke. 25 frames cost 3.3-3.5 s over the board,
about 20 times the whole stroke (0.17 s). The `/From 0 /To t` form (`grow_frame.ps`) costs 1.8 s,
about 11 times: each frame pays only for the part drawn so far, and the lengths drawn over 25 frames
add up to 13 strokes. Both are far above drawing the stroke once.

PNG encoding is the other 37% of a chalk-proof render, and 46% of huzzah's. That is psanim's
writer, not pscat.

### Step 2: the board's haze field as compiled kernels

`dcfield_kernel.ps` replaces drychalk's internal `dcbuildfield` and `dcpaintfield` when it is run
after `lib/drychalk.ps`. Both are called by name, so `dcboard` runs the replacements.

- **The coarse grid.** One `kernelarray` of `dcfieldK` gives the field at every grid point.
  `dcfieldK` is `dcfield` with its one non-kernel operator written out: each swipe, smudge or wipe
  record is 10 numbers, so `0 6 getinterval aload pop` becomes `aload pop pop pop pop pop`, which
  leaves the same 6 numbers. The grid is then split into the row arrays that `dcfieldat` (the
  grain's reader) expects.
- **The fine samples.** A second `kernelarray` computes them, with the library's bilinear
  expression term for term. They are summed in raster order for `dcFmean`, exactly as the library
  sums them.
- **The paint.** A `kernelimage` makes each byte the library's way, `round(g + d f)`, and passes it
  as v/255. `kernelimage` turns that back into v, since `floor(v/255*255 + 0.5) = v` for an
  integer v.

**Pixels: byte-identical.** `identity.sh` renders seven boards with both versions and compares the
PNGs. The boards are green and slate, with and without ghost writing, at seeds 3 to 17, at hazes
0.2 to 0.8, at 72, 144 and 216 dpi, and one rotated and translated. All seven are identical. The
runs use `/strict .kernelmode`, so a fallback to the interpreter would be an error, and
`.kernelstats` reports 5 or 8 compiled kernel calls with 0 partial and 0 interpreted. The
replacement `dcpaintfield` also runs inside the wipe and reswipe clips.

**Time** (`dcboard` on 1280x720, CPU best of 7, interleaved):

| | library | kernels | kernels, `PSCAT_KERNEL_THREADS=1` |
|---|---:|---:|---:|
| 72 dpi | 0.65 s | 0.46 s (-29%) | |
| 144 dpi | 0.82 s | 0.60 s (-27%) | 0.58 s |

The kernels themselves take about 3 to 5 ms. The rest of the board is ghost writing (chalk, through
the catch), grain specks and streaks. One thread is as fast as ten here, since the grids are small
(about 15,000 coarse points and 22,000 to 89,000 samples).

**What it is worth.** About 0.2 s once per board. chalk-proof draws its board once, on frame 0, so
the gain is about 0.35% of the film. Adopting it in drychalk is a small change: write out the getinterval
in `dcfield`, and add the two kernel passes. It should wait for #1419 to land in `lib/drykit.ps` and
`lib/drychalk.ps`, and it needs a guard for interpreters without kernels (`lib/kernel.ps`'s shim,
or the current code when `kernelarray` is not defined). That is follow-up 4.

So the premise holds for the board and fails for strokes: chalk strokes have no per-pixel texture
layer to move. Their texture is the catch's geometry.

### Step 3: `--bands`

The poster was run with `--bands 4`. With a nonzero `PAD`, its `item` skips a stroke whose bounding
box, grown by `PAD` points, misses `/BandBBox`. Seeding is per stroke, so a skip moves nothing
else. With `PAD` 20, 40 and 80 the stitched PNG is byte-identical to the plain render.

| | CPU | wall |
|---|---:|---:|
| plain | 5.5-5.9 s | 5.5-5.9 s |
| `--bands 4` (8 bands), no skipping | 53-55 s | 13.5-13.9 s |
| `--bands 4` (8 bands), skipping, `PAD 40` | 23.5 s | 7.0 s |
| `--bands 4 --band-rows 180` (4 bands), skipping, `PAD 40` | 15.1 s | 4.5 s |

Bands do not pay for drykit:

- every band pays the setup again: the libraries, `mkalign`'s layout, and the board, which is also
  the chalk's surface and cannot be skipped;
- a stroke that crosses a band edge is drawn whole in each band it touches, since the catch is cut
  by stroke length, not by area;
- even with four tall bands and stroke skipping, the wall time is only 1.2x better than a plain
  render, for 2.7x the CPU (best of 3; an earlier run under heavier load was level).

A library-level version would skip a `dkZdraw` chunk whose reach box misses the band: about
30 lines in `lib/drykit.ps`. It would gain nothing on chalk-proof-sized boards. Bands stay the
tool for `kernelimage` and `colorimage` work, which skip rows natively.

### Costs of common operations (`micro.ps`)

Nanoseconds per call, from loops of a million calls, best of 3, on the loaded machine. Read them
as orders of magnitude.

| operation | ns |
|---|---:|
| `1 2 add pop`, a name lookup, `rand`, `setrgbcolor`, `setalpha` | 15-40 each |
| calling a bound procedure / an unbound one | 30-50 / 55-70 |
| a bound procedure that `def`s its argument | 85-95 |
| `4 dict begin end` | 60-110 |
| `<< /a 1 /b 2 >>` | 175-325 |
| `gsave grestore` | 35-60 a pair (10 nested pairs: 62 a pair) |
| `moveto lineto newpath` | 60-125 |
| a 1 pt `rectfill` | 425-930 |
| a 2 pt disc, `arc fill` | 1,200-2,400 |
| the same disc, `stroke` | 2,700-5,600 |
| `gsave` + `rectclip` + small fill + `grestore` | 2,700-4,800 |
| the same with a circle `clip` | 5,100-7,700 |

The ranges span the two runs (one at a load average near 30, one near 4).

What it says for library code:

- **Painting dominates per mark.** A fill, stroke or clip on a tiny shape costs microseconds,
  against tens of nanoseconds for the PostScript around it.
- **Clipping is the most expensive.** A clip costs several fills, and strokes cost more than fills.
- **A `<< >>` literal or `N dict begin ... end` per mark costs as much as a dozen arithmetic
  operators.**
- **Nested `gsave`s are cheap.** Depth adds little per pair, so deep nesting is not a cost to chase.
  Clip churn is.
- **`rand` is as cheap as `add`.** A `rand` in a hot loop matters for determinism, not speed.

### Follow-ups (not done here; ranked by expected gain)

1. **psanim, chalk-proof: draw each stroke once, not once per frame.** About 6 to 10x on the film's
   drawing: 57.5 s down to roughly 6 to 10 s plus compositing. There are two ways to do it:
   - render a stroke whole, once, into a layer, and reveal it each frame through the
     `trimpath strokepath` clip;
   - or draw `/From L0 /To L1` pieces. These are cheap, but #1419 measured them 2 to 4% light
     at about 300 pieces a stroke and 8 to 15% light at 1500, so this needs care.

   This is a psanim-side change.
2. **A native path builder for many ellipses, plus the knuckle parameters as a `kernelarray`.**
   `dkemit`'s per-cell arithmetic and `dkoval` are 3.7 s of the poster's 5.9 s. A `kernelarray`
   over the recorded cells could give centre, axes and orientation per knuckle. A pscat operator
   that appends an ellipse per row of such an array to the current path would replace about
   574,000 interpreted `dkoval` calls. Expected gain: about 1.5 to 2x on every chalk, crayon and
   charcoal stroke, byte-identical if the operator emits the same four `curveto`s. Same for
   `pjcatch`. This needs a new operator in `src/`.
3. **A kernel-built clip mask (a "kernel clip").** A per-pixel coverage function would become the
   current clip, taking the catch out of geometry entirely. At 72 dpi a stroke's band is a few
   hundred thousand pixels with 4 to 9 cells to test each, milliseconds compiled. Expected gain: 5
   to 15x on strokes. The anti-aliased edge would differ from the path clip, so it would take a
   tolerance and a perceptual review, not byte identity. It is the larger, riskier version of 2.
4. **Adopt the haze-field kernels in drychalk** (after #1419). Byte-identical, -27 to -29% on
   `dcboard`, about 0.2 s once per board.
5. **psanim: faster PNG frames.** Encoding is 37 to 46% of a render to PNGs. A faster deflate level
   for intermediate frames, or piping raw frames to the encoder, is psanim's change. It is the
   particle films' biggest lever: in huzzah, pscat's interpreter is 4%.
6. **Interpreter: name-keyed dict writes.** SipHash (`core::hash::sip`) and `hashbrown::insert` under
   `def` are about 4% of the chalk film, and `def` is the most common operator in drykit's inner
   loops. A cheaper hasher for name keys is perhaps a few percent across all library code. The gain
   is small but general.
7. **#1044 (array-at-a-time operators)** would not pay for drykit or paintkit. No workload here has
   a dense multi-pass array computation, and the per-cell parts that are pure are covered by
   `kernelarray`. **#1100 (wider SIMD on x86)** would help only the haze-field kernels, which
   already take milliseconds.
8. **drykit and `--bands`:** not worth doing (step 3).
