## Record a procedure's device-space paint and replay it (issue #1738, 2026-12-04)

psanim redraws every revealed stroke in full on every frame (psanim#171: chalk-proof
takes 76-78 s as is, 7.7-8.4 s if each stroke were drawn once). 94% of a chalk stroke is
the interpreted catch build (notes/1580). A host-side raster cache cannot stay
byte-identical (psanim#171: 6060 pixels off by up to 6 levels on one frame), because a
composite rounds differently from painting straight onto the canvas, and the 16-bit fill
shadow is lost. So the replay has to go through pscat's own rasteriser, painting the same
device-space marks in the same order.

### Design

**What is recorded.** While a recording is open, every `fill`, `eofill`, `rectfill`,
`stroke` and `rectstroke` (the `Gfx::fill_limited` and `Gfx::stroke_limited_in` entry
points) appends one *op*: the kind (fill and its rule, or stroke), a copy of the graphics
state as it was just before the mark (device-space path, CTM, colour as the device is
driven with it, alpha, blend, transfer, line width, cap, join, miter, dash, ...), and the
**local clip links**: the clip-chain nodes the procedure added on top of the clip in force
when the recording began (the *base* clip), oldest first. The copy's own clip is dropped,
so a recording holds paths, not page-sized masks.

The recording is of marks, not of coverage: replaying sets the graphics state to the op's
copy, puts in place of its clip `current clip + the local links` (each link intersected
exactly as `clip` does it: its coverage times the mask so far, `/255`), and calls the same
`fill_limited` or `stroke_limited` the program's operator called. Everything after that
(the analytic coverage, tiny-skia's pipeline, the 16-bit shadow, the band rows) is the same
code on the same inputs, so the pixels are the pixels a re-run gives. Under the same clip
that is the recorded frame; under a narrower clip it is what the procedure re-run under
that clip paints, because the procedure's own clips are intersected onto the new clip in
the same order a re-run intersects them (the `/255` product is not associative, so the
order matters, and is kept).

Clip masks made during a replay are memoised by link for the replay, so ops sharing a
catch's clip make its mask once, as the program did.

**What a recording refuses** (the recording keeps painting normally: only
`end_paint_recording` fails, with the first reason, so the frame is right either way and
the host just runs the procedure again next time):

- any other painting: glyphs (`show` and friends), images (`image`, `colorimage`,
  `imagemask`, `kernelimage`, a host `draw_page`), `shfill`, a fill or stroke in a pattern
  colour, a pattern's `PaintProc` starting, transparency groups, `erasepage`, `showpage`,
  `copypage`. Caught centrally: every painting entry point calls `Gfx::prepare_paint`
  first, and a call that is not inside a recorded fill or stroke refuses the recording;
- anything that makes the clip something other than "the base clip plus the procedure's
  own clips": `initclip`, `setgstate`, a `cliprestore` of an entry saved before the
  recording (or of the level's starting clip), a `grestore`/`grestoreall`/`restore` out of
  the level the recording began at. Each op's clip is also checked: walking its chain from
  the newest link must reach the base node (or the chain's end, with no base clip);
- reading the clip, which would let the paint depend on it: `clippath`, `.sameclip`;
- a page-device change inside the recording (each op's device must equal the base's);
- a replay inside a recording.

`begin_paint_recording` itself refuses with SVG or PDF output on (the recording is raster
only), inside a pattern capture, or with a recording already open.

**When a recording may be replayed** (else `replay_paint` refuses, painting nothing):

- the canvas is the same size and the page device is equal (`PageDevice`: page size,
  pixels, origin, CMYK model #1717), and painting is on (not `nulldevice`);
- the inherited graphics state matches the one the recording began with, field by field:
  CTM, colour (RGB, CMYK, the ink colour under the ink model, tint, DeviceN components),
  colour-space kind, alpha, blend mode, transfer, black generation, undercolor removal and
  halftone (by identity: the same `settransfer` object), line width, cap, join, miter
  limit, dash, stroke adjust, overprint, flatness, smoothness, the current path, and no
  pattern colour. The ops carry the state the procedure painted with, so a procedure that
  inherits its colour or CTM would paint differently with another; this rule makes that a
  refusal instead of a wrong picture. The clip is the one thing allowed to differ.

`end_paint_recording` also requires the procedure to leave the graphics state as it found
it (the same comparison, the same clip chain, the same `gsave` depth): a replay paints and
changes nothing else, so a procedure that leaves a change behind would leave the rest of
the frame different from a re-run's. Wrap the procedure in `gsave ... grestore`.

What a host still answers for: the procedure must paint the same thing every time it would
run (no clock, frame number or unseeded `rand` deciding the marks), since a recording cannot
see what the procedure read. Operand-stack and dictionary effects are not replayed.

**Where the API lives.** Host methods on `Interp` (`src/host.rs`), with the Gfx half in
`src/paint_record.rs`:

- `begin_paint_recording()`, `end_paint_recording() -> PaintRecording`,
  `replay_paint(&PaintRecording)`;
- `PaintRecording` is a cheap `Clone` (`Rc`), held by the host across frames; it survives a
  host `save`/`restore` because it is not in VM. `op_count()` and `bytes()` describe it.
- Errors: `PaintRecordError` (`Refused(reason)`, `AlreadyRecording`, `NotRecording`,
  `Ps(PsError)`), with `From<PaintRecordError> for PsError` so a host operator can use `?`.

No PostScript operator is added: a host wires begin/end/replay to operators of its own
naming (the guide shows `beginrec`/`endrec`/`replayrec`), as psanim does for everything else.

**Limits.** Each op's copy is held against the memory cap before it is made
(`check_alloc` of the state's `copy_bytes`), and a refused copy refuses the op with
`memoryexceeded` as any other allocation would. A replay charges what the ops it paints
cost when the program painted them (the rasteriser's work, a step per 1024, as the `fill`,
`stroke` and `clip` operators charge), plus a step per op, and each op and each clip mask
looks at the limits before it is made. A recording held by the host stays in the process
heap, which `max_memory` counts.

### Tests and numbers

See the sections below (filled in as the work lands).
