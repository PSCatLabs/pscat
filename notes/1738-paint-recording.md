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
so a recording holds paths and each local clip's own coverage (below), not page-sized
masks.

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
  own clips": `initclip`, a `cliprestore` of an entry saved before the recording (or of
  the level's starting clip), and any graphics state put back from before the recording
  (`setgstate` of an older gstate, a `grestore`/`grestoreall`/`restore` out of the level
  the recording began at, `initgraphics`; found by the stamp, below). Each op's clip is also checked: walking its chain from
  the newest link must reach the base node (or the chain's end, with no base clip);
- reading the clip, which would let the paint depend on it: `clippath`, `.sameclip`
  against a gstate from before the recording;
- a `hitregion` (page state a replay would not reproduce);
- a page-device change inside the recording (each op's device must equal the base's);
- a replay inside a recording.

`begin_paint_recording` itself refuses with SVG or PDF output on (the recording is raster
only), inside a pattern capture, or with a recording already open.

**When a recording may be replayed** (else `replay_paint` refuses, painting nothing):

- the canvas is the same size and the page device is equal (`PageDevice`: page size,
  pixels, origin, CMYK model #1717), and painting is on (not `nulldevice`);
- the inherited graphics state matches the one the recording began with, field by field:
  CTM, colour (RGB, CMYK, the ink colour under the ink model, tint, DeviceN components),
  colour-space kind, alpha, blend mode, transfer (by identity: the same `settransfer`
  object), line width, cap, join, miter limit, dash, stroke adjust, overprint, flatness,
  smoothness, the current path, the current font if the procedure read it, and no
  pattern colour; SVG and PDF output off. The ops carry the state the procedure painted with, so a procedure that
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
`src/gfx/paint_record.rs` (a child module of `gfx`, so it reaches the private state):

- `begin_paint_recording()`, `end_paint_recording() -> PaintRecording`,
  `replay_paint(&PaintRecording)`;
- `PaintRecording` is a cheap `Clone` (`Rc`), held by the host across frames; it survives a
  host `save`/`restore` because it is not in VM. `mark_count()` and `bytes()` describe it.
- Errors: `PaintRecordError` (`AlreadyRecording`, `NotRecording`, `Unrecordable(reason)`,
  `Mismatch(what)`, `Limit(PsError)`), with `From<PaintRecordError> for PsError` (a limit is
  itself, the rest `rangecheck`) so a host operator can use `?`.

No PostScript operator is added: a host wires begin/end/replay to operators of its own
naming (the guide shows `beginrec`/`endrec`/`replayrec`), as psanim does for everything else.

**Limits.** Each op's copy is held against the memory cap before it is made
(`check_alloc` of the state's `copy_bytes`), and a refused copy refuses the op with
`memoryexceeded` as any other allocation would. A replay charges what the ops it paints
cost when the program painted them (the rasteriser's work, a step per 1024, as the `fill`,
`stroke` and `clip` operators charge), plus a step per op, and each op and each clip mask
looks at the limits before it is made. A recording held by the host stays in the process
heap, which `max_memory` counts.

### What changed from the first plan (advisor review)

- **The clip's own coverage is kept.** Sampling a replay showed 90% of it in tiny-skia
  rasterising the catch's clip (thousands of ellipses). A link's coverage does not
  depend on the clip below it, so `clip` keeps it (`LinkCoverage`: each row from its
  first to its last covered pixel) while a recording is open, and the replay multiplies
  it onto the clip in force with `clip`'s own `/255` product. Same bytes as rasterising
  again; the replay went from 8.8x to about 110x cheaper than drawing. It is held to the
  memory cap; refused, the replay rasterises the path instead.
- **A stamp, not a list of operators, finds a state from before the recording.**
  `GraphicsState::rec_stamp` is set when a recording begins and copied with the state,
  so `gsave`, `gstate`, `save` and their restores inside the procedure keep it, and a
  state put back from before (a `grestore` past the recording's level, `setgstate` of
  an older gstate, `restore`, `initgraphics`) arrives without it. drykit's own
  `gstate`/`setgstate` and `.sameclip` use stays inside the recording and is accepted.
  `initclip` (which keeps the stamp) and a `cliprestore` of an entry from before the
  recording are refused by name.
- **Only what a fill or stroke paints with is compared.** Black generation,
  undercolor removal, the halftone and the colour rendering dictionary are not (they
  never reach the raster). The font is compared only if the procedure read it (the show
  machinery, `charpath`, `stringwidth`, `currentfont`, `rootfont`), and then by a weak
  pointer to its dictionary, its id and its matrix: `selectfont` makes a new dictionary
  each time, so a strict compare would have made every frame that selects a font a
  mismatch. A recording keeps no program object alive but the transfer function a mark
  paints through.
- **Only clips made inside the recording count as the procedure's own.** Every clip
  made while recording is noted by its node (`made_clips`, with its kept coverage), and
  a mark's chain must reach the base through those nodes alone. This closes a hole the
  base-is-no-clip case left: a clip saved before the recording and brought back by a
  `cliprestore` one level down would otherwise have passed as local. The walk is charged
  a step a link.
- **A Type 3 glyph's own fills are refused** (`glyph_procs_open`): they reach
  `fill_limited`, not `prepare_paint`'s net, and text is not recorded.
- **The inherited current path must match.** A clip leaves its path current, so the
  host begins and replays after `newpath`; a procedure that read the inherited path
  would otherwise paint differently.
- `end_paint_recording` requires the state to come back as it began (same clip chain,
  same `gsave` depth, same painting state): a replay changes nothing but pixels.

### Codex round 1

- An Indexed (or DeviceN, CIE) space with the same current colour but another palette was
  accepted: a procedure that runs `setcolor` takes its colour from the inherited space.
  Now a procedure that reads the space (`setcolor`, `currentcolor`, `currentcolorspace`)
  needs the very same one at replay (the shared table, `Rc` identity); Separation and
  pattern spaces never match then. One that sets its own colour does not.
- A procedure that left a `clipsave` entry behind passed `end_paint_recording`: the
  level's entries are now compared by identity too.
- Between runs, `begin_paint_recording` and `replay_paint` ran with the interpreter's own
  memory meter parked, so several masks could each pass `max_interp_memory`. Both now run
  inside `contained`, as a run does (which also contains a panic).

### Codex round 2

- A space that marks nothing (an Indexed space over a Separation `/None`) swapped in with
  the same colour value was accepted: whether the inherited colour marks at all is now
  compared always.
- `currentcmykcolor` reads the colour through black generation and undercolor removal: a
  procedure that runs it now needs the same two functions (by identity) at replay.

### Tests

`tests/paint_record.rs` (the procedure recorded on one interpreter and run on another,
then replayed and re-run frame after frame on persistent canvases, compared byte for
byte after every frame):

- a drychalk stroke (`dcchalk`, `dkcatch`'s clips and fills, 16 marks), recorded with no
  clip and replayed unclipped, under whole-pixel and fractional slice rects, a circle and
  a `strokepath` reveal; and recorded under a slice clip and replayed under others and
  under none;
- a paintkit `pkwash` (translucent and Multiply layers through the 16-bit shadow);
- a procedure with its own clips: nested `eoclip` ring, `rectclip`, `clipsave` /
  `cliprestore`, a `gstate` taken and put back, alpha, Multiply, a dashed stroke and
  `rectstroke`, recorded unclipped and under a circle;
- every refusal by its reason, each also checked to paint exactly what the procedure
  paints with no recording; what stays inside the recording is accepted;
- every replay mismatch by name, the clip and the unpainted fields allowed to differ,
  `nulldevice` painting nothing;
- steps charged per mark and for the rasteriser's work, a step limit and the interrupt
  flag stopping a replay; a recording outliving `restore` and `showpage`;
- the speed-up, both sides timed in the same run (CPU, best of 5), asserted at 5x.

`tests/paint_record_memory.rs` (its own binary, `TrackingAllocator`): the base copy, each
mark's copy and each replay clip mask are asked of the cap before they are made.

`src/gfx/paint_record.rs` unit tests: a kept coverage multiplied onto a clip equals
`clip`'s own mask, and the `/255` product does not commute (179, 128, 77 give 26 one way
and 27 the other). A finding on the way: tiny-skia's 4x4 sampler gives coverage in
multiples of 16 (and 255), for which the product happens to commute, so the order only
shows on clips big enough for the polled rasteriser. The replay keeps the order anyway.

Mutation-checked: the per-mark step, the work charge, the three `check_alloc`s (base
copy, mark copy, replay clip mask), the "other painting" and `initclip` refusals, the
end-of-recording stamp check, and the `/255` in the kept coverage's product (changed to
`/256`) each fail a test when removed. `PSCAT_TEST_BUDGET_SCALE=0.001` fails the speed-up
test.

### Numbers

Release-optimised `ci` profile, Apple M4, one 400 pt `dcchalk` stroke on a 720x480
greenboard under a 120-px slice clip (`replaying_a_chalk_stroke_is_much_cheaper_than_drawing_it`):

| | CPU |
|---|---|
| drawing it (`dcchalk`) | 70-71 ms |
| replaying it, before the kept coverage | 10.5 ms (8.8x) |
| replaying it, with the kept coverage | 0.63-0.65 ms (about 110x) |

The recording holds 16 marks in 360 KB (the paths and the kept coverage). psanim's
chalk-proof draws each of its 149 strokes on every frame it spans, so with a recording
per stroke its chalk costs about one drawing per stroke plus a replay per frame: the
floor psanim#171 measured at 9-10x below today's film.

### What is not done

- Glyphs, images, `kernelimage`, `shfill`, pattern colours and transparency groups are
  refused, not recorded. A text reveal or a board with images is run again as before.
- SVG and PDF output are refused (the recording replays raster marks only).
- There is no PostScript operator pair: a host names its own (the guide shows how), so
  nothing is added to systemdict for programs pscat runs on its own.
