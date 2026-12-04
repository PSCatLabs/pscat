## The ReusableStreamDecode filter (#1739, 2026-12-04)

`source [dict] /ReusableStreamDecode filter` (PLRM 3.13.3, a LanguageLevel 3 filter) was `undefined`; gs 10.07.1 has it.
It reads its source to the end when it is made, through the filters its dictionary names, and gives back a file of
the result that can be read again from the start. Its row in `tests/data/level3_features.txt` is `present`.

Behaviour is pinned against gs 10.07.1 in `tests/data/reusable_cases.txt` (250 cases, plus 5 rows of harness directives <!-- notes-number-ok: the file's 255 rows are 250 cases and 5 directives -->, `scripts/gen_reusable_cases.py`,
`tests/reusable_stream.rs`): reads, repositioning, closing, every check the dictionary gets, each filter and chain, every
kind of source and a procedure source's call counts, and the shapes real files use (`currentfile` with inline data,
`cvx exec` of the stream). The limits are in `tests/reusable_stream_limits.rs`.

### What gs does (measured)

gs implements it in PostScript (`Resource/Init/gs_frsd.ps`) over `.rsdparams` (C). What is observable:

- **Operands**: `source dict` or just `source` (the dictionary is optional; PLRM says required). A dictionary alone is a
  `stackunderflow`. Any error leaves `source [dict]` on the stack and the filter name gone.
- **`.rsdparams` runs first, before any filter is made**, in this order. `Filter`: a name or an array, else `typecheck`.
  `DecodeParms`: with a name, its own entry; with an array, an array of the same length (`typecheck` if not an array,
  `rangecheck` if the length differs, both before the elements are looked at); not looked at at all without `Filter`.
  Each element: a name (`typecheck`) ending in `Decode` (`rangecheck`: an encode filter is no use), its `DecodeParms`
  entry a dictionary or null (`typecheck`). Then `Intent` (any number; a non-number is `typecheck`, a number outside 0 to
  2 is swallowed) and `AsyncRead` (a boolean, else `typecheck`). Whether a filter exists (`undefined`) is for the stage.
- **Each stage is `src parms /Name filter`**, null parms an empty dictionary, so each filter's own parameter checks
  apply. A nested `/ReusableStreamDecode` stage runs its own `Filter` chain from its entry in `DecodeParms`, and reads
  what it is given whole before the next stage runs (so a later stage that stops early leaves its source read to the end).
- **`CloseSource` is not looked at when there is a filter** (not even for its type). With no filter it must be a
  boolean (`typecheck`, after the source has been read). It matters only with `AsyncRead true`, below.
- **Without `AsyncRead`** the source is read to its end (a string is copied, a procedure is called until it returns an
  empty string, a closed file is empty and no error) and the result is an in-memory stream. A decode error in the middle
  (`ioerror`) is an error of `filter`: no file; a truncated Flate stream is not an error.
- **The stream**: `setfileposition` past its end is `ioerror` (negative: `rangecheck`); `resetfile` rewinds it to 0;
  `bytesavailable` is the bytes left, -1 once closed; it stays open at its end (`status` true).
- **`AsyncRead true` over a plain file (no filter)**: the file is not read. The stream is a view of it from where it
  is, the file keeps its place and stays open, and with `CloseSource true` it closes with the stream. The source may be another
  reusable stream (a view too), but closing the view does not close it, whatever `CloseSource` says. Over a string,
  a procedure, a filter, or with a filter chain it is as without.

### How it works (`src/ops/reusable.rs`)

`filter` (`src/ops/file.rs`) sends `ReusableStreamDecode` to `reusable_stream_decode`: validate (`params`), take
`source [dict]` without popping them, build the stages (`chain`: one ordinary `filter` call each, so every filter's
own checks apply), then read the top file to its end (`drain`) and replace `source [dict]` with
`PsFile::reusable_stream(bytes)`. The result is a `Kind::Bytes` file with a `Reuse` marker for the four differences
above.

`drain` makes bytes ready a doubling number at a time (`PsFile::bytes_ahead`, as `readstring` does for a procedure
source, #1697), and takes the filter's whole buffer (`PsFile::take_rest`, no
copy; a damage the decoder met after some good bytes is raised there, so truncated output is never a stream).

**A procedure source** needs the interpreter to run the procedure between reads. Then `filter` leaves `source [dict] F`
(F the top of the chain) and queues `collect`, an operator frame (`Interp::queue_operator`); it drains `F`, and a read
that runs dry is `NeedInput`: the interpreter runs the procedure and `collect` again. Nothing is lost between
rounds (the decoded bytes wait in `F`'s buffer) and nothing is read twice.
Call counts match gs for every filter and several piece sizes.

### Limits (`docs/dev/work-issue/checklist.md`, `tests/reusable_stream_limits.rs`)

Every charge is mutation-checked (deleted, a test fails, put back). The `check_alloc(512)` first written per stage
was deleted without a test failing: `poll_limits(1)`, which looks at the heap, stops the same cases at the same size,
so it was taken out rather than kept unproven.

| charge | where | test |
|---|---|---|
| copy of a string source: `charge_copy` | `stream` | `the_copy_of_a_string_or_a_file_is_charged_before_it_is_made` |
| copy of an `AsyncRead` view's file | `stream` | same |
| copy of a plain file's rest | `drain` | same |
| decoded bytes: a step a KiB and the heap looked at every 64 KiB (the filter's `DecodeBudget`, as for any read) | `bytes_ahead` | `an_expanding_filter_is_refused_before_it_buffers` |
| the buffer's growth, asked of the cap before it is decoded (the buffer doubles, so the look every 64 KiB can be a doubling late): `check_alloc(want - have)`, a retry finding the earlier bytes buffered | `drain` | same (12 MiB cap, peak under it), `a_procedure_read_in_pieces_is_read_in_full` |
| a stage: `poll_limits(1)` (a step; the heap is looked at) | `chain` | `every_stage_of_a_long_chain_is_paid_for` |
| more than 1000 stages in the whole chain, nested ones included: `limitcheck` (also bounds the stage list) | `params`, `chain` | same |
| a procedure that never ends | the step loop | `a_procedure_source_that_never_ends_is_stopped` |

A `noaccess` string source is `invalidaccess`, for this filter and (a fix to `decode_source`) for every decode filter,
as in gs.

A chain is limited to 1000 stages in all (`limitcheck`; gs has no limit): a chain is read through recursively, and one a
few thousand deep overflows the native stack, as it does built by hand with `filter` (about 20 000 deep; see below).

### A change beyond the filter

`bytesavailable` of a closed file is -1 for every kind of file now (gs: -1; it was 0 here). `readreals` over a closed file is
unaffected (it is an `ioerror` first).

### Where pscat differs from gs, left

- **After an error from a procedure source's result** (not a string, or an error in the procedure itself) the stack also
  holds the filter being read (`src dict F`, plus whatever the procedure left); gs leaves `src dict`. Pinned as the
  error's name only. A decode error (`ioerror`) in what the procedure supplied leaves `src dict`, as gs does.
- A nested stream whose source is a procedure is read lazily, not whole before the next stage (gs's call counts
  differ there); the same nested stream over any other source is read whole.
- A nested stage's own `AsyncRead`/`CloseSource` (in its `DecodeParms` entry) are not applied: only its `Filter` chain
  is (gs makes it a full stream: a view of a plain file, a `typecheck` for a non-boolean `CloseSource`). Codex round 2.
- `AsyncRead true` over a plain file: gs's view is lazy and its positions are odd (`setfileposition` past the end
  is allowed, `bytesavailable` goes negative). pscat's is a copy of the rest, and behaves as the stream does.
- `CloseSource` that is not a boolean with no filter and a procedure source: gs calls the procedure first, pscat
  checks first (`typecheck` either way).
- gs closes a disk file the filter reads to its end (`status` false); pscat does not close any file at its end.
  Likewise `wcheck` of an input file (gs false, pscat true) and `write` to one (`invalidaccess`, pscat `ioerror`).
  Not about this filter; left.
- A filter chain a few thousand deep overflows the native stack when read, with or without this filter (20 000 stages
  built by hand). Not changed; `ReusableStreamDecode` refuses more than 1000.
- An empty or damaged JPEG: gs's `DCTDecode` over `(not a jpeg)` gives an empty stream, pscat `ioerror` (known, #1697).

### Slim build

Stays in the slim (wasm) build: it is a few hundred lines on top of the filters the build keeps, and a program that
uses it (`ps2write` output, PDF-to-PostScript converters) would otherwise stop with `undefined`. `docs/dev/SLIM_BUILD.md`
says so.
