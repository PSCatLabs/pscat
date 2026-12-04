## A decode filter's data source can be a procedure (#1697, 2026-12-03)

PLRM 3.13.1: a decode filter's source is a file, a string or a procedure; the filter calls the procedure when it runs
out of data, and an empty string ends the data. `{ ... } 0 () /SubFileDecode filter` was a `typecheck`. Ghostscript's
`ps2write` (`pdf2ps`) builds its PDF stream reader that way: `MakeStreamReader` is defined in every `ps2write` file's
prolog, and `RunDelayedStream`, an embedded TrueType font's `sfnts`, a function's `FunctionToProc14` (which executes
the stream: `//MakeStreamReader exec cvx exec`) and an image's `/File` call it. So `notes/1603-subfiledecode.md`'s
"only under `PDFR_DEBUG`" was wrong about the path; only the debug prints sit under it.

Every decode filter takes a procedure now: `ASCIIHexDecode`, `ASCII85Decode`, `RunLengthDecode`, `LZWDecode`,
`FlateDecode` (and their predictors), `DCTDecode`, `CCITTFaxDecode`, `SubFileDecode`. 504 cases are pinned against gs
10.07.1 (`tests/data/proc_source_cases.txt`, `scripts/gen_proc_source_cases.py`, `tests/proc_source.rs`): the bytes
each filter yields and **how many times the procedure was called**, for every filter, several piece sizes, a source cut
short at many points, filters over filters over a procedure, tokens and executed programs cut anywhere, `readline`,
`readhexstring`, `flushfile`, `closefile`. They all agree.

### What gs does (measured)

- **It calls the procedure only when a read has no byte to give.** A `readstring` of 2048 bytes from pieces of 100 calls
  it 21 times (`ceil(want / piece)`), whatever the filter; a read of one byte calls it once. There is no read-ahead
  through the procedure, unlike a file source (#1576's 2048-byte fill), so a procedure that reads `currentfile`
  keeps its place.
- **The result must be one string above the operands**: nothing, two objects or a non-string is a `typecheck` at the
  read (so the 42 in `{ 42 }` stays on the stack for the error). Through `readstring` gs's continuation takes the wrong
  operand after the first call and says `rangecheck` for a count other than one; that is an accident of gs, not pinned.
- **The operands stay on the stack while the procedure runs** (`f s readstring`: the procedure sees both).
  `token` is the exception: gs takes its file off. pscat leaves it (one deeper); not pinned.
- A read after an error calls the procedure again; after `()` it never does (`read` is `false`).
- A procedure that reads its own filter recurses until `execstackoverflow`; pscat does the same (no guard needed:
  nothing recurses in Rust).
- A string source's bytes are a snapshot; a procedure's are whatever it returns each time.

### How it works

A filter's read path (`PsFile::read_byte`, `read_into`, `with_input`, `bytes_ahead`, `peek_byte`, every decoder's
`pull`) has no interpreter to call. The procedure is a `Kind::Proc` source layer (`src/file.rs`, `ProcFeed`) holding the
string it was last given. A read that finds it empty records the request in the interpreter's `feed_slot` and returns
`PsError::NeedInput`, an internal signal. The interpreter (`src/interp.rs`) runs the procedure through its own step
machine, as `begin_tint` and `realize_pattern` run theirs:

- an **operator** (`run_op`) that returns `NeedInput` has its operands put back, and the interpreter pushes a retry
  frame (the same operator), a `PostOp::Feed` continuation and the procedure. The continuation checks the result (one
  string, else `typecheck`), asks the heap for it and counts the copy (`charge_copy`: a step per KiB), hands it to the
  source (an empty string is the end, for good) and pops; the operator then runs again;
- a **frame step** (`recover`: an image's data read in `ImageCtx::fill`, a `Frame::Scanner` over an executing filter)
  gets the continuation and the procedure above the frame, which steps again.

Nothing is recursive in Rust: the procedure's steps are charged and polled by the ordinary loop, so a procedure that
never returns `()` stops under `--max-steps`, `--max-time` and the memory cap, and `stopped` never sees the signal
(`recover` and `run_op` take it before `blame_op`, `$error` or a host can). A filter made by `filter` over a
procedure has `PsFile::starves` set, down a chain, which is how the readers know to take care.

**Every reader must be restartable.** A read that returns `NeedInput` has taken nothing it cannot take again:

- `readstring` makes its bytes ready first (`ready`: `bytes_ahead(len)`, asked of the memory cap, which calls the
  procedure exactly as often as gs does) and then takes them, so nothing is lost and the cost is linear;
- `read`, `peek` and `flushfile` need nothing: the data is in the filter's buffer or not read yet;
- `readline` and `readhexstring` keep what they took and give it back (`PsFile::put_back`, the front of the filter's
  own output buffer) when they run dry, and start over: charged (`charge_scan`) as work done again;
- the **lexer** (`token`, `cvx exec` of a filter) logs the bytes of the token it is scanning, and a `{ ... }` body
  from its `{`, and gives them back when it runs dry (`begin_scan`/`end_scan`); the leading blanks and comments are
  outside the scan, and a comment cut short resumes by state. `end_scan` charges the rescan (`charge_work`);
- the decoders: ASCIIHex, LZW, Flate, SubFile and the predictors keep their state per byte or take their input whole
  (`with_input`), so they resume as they are; ASCII85 (the `>` after a `~`) and RunLength (a control byte and its data)
  make their unit ready before taking any (`bytes_ahead`); the JPEG scan (`JpegScan`) is a state machine over a buffer
  that keeps its place; CCITT decodes a row again from its start (`Snapshot` of the bit reader, `taken`/`at` replay of
  the bytes the row took, kept only for a procedure source). A read that is not restartable and cannot be made so
  (`eexec`, a mesh `DataSource`, a threshold-screen file, `pdfmark` data, `readreals`) raises `ioerror` (`PsError::without_feed`),
  never runs the operator over a file that has lost bytes.

### Limits (`docs/dev/work-issue/checklist.md`, `tests/proc_source_limits.rs`)

Every new charge is mutation-checked (deleted, the test fails, put back):

| charge | where | test |
|---|---|---|
| the string handed over: `charge_copy` | `Action::Feed` | `the_strings_a_procedure_hands_over_are_charged_by_size` |
| the buffered read: `check_alloc` of the growth still to come (a retry finds the earlier pieces buffered) | `ready` | `a_read_asks_the_memory_cap_before_it_buffers`, `a_read_made_ready_in_pieces_asks_only_for_what_is_still_to_come` |
| bytes a line or hex read gives back: `charge_scan`, log growth `check_alloc` | `read_taken` | `bytes_taken_again_...`, `the_log_of_a_body_or_a_line_...` |
| bytes a scan gives back: `charge_work`; the log's growth through `put` | `Lexer::end_scan`, `bump` | same |
| JPEG scan: the buffer's growth `check_alloc` (its bytes are counted already, as pieces or by the filter below) | `JpegScan::run` | `a_jpeg_scan_that_never_ends_is_stopped` |
| CCITT row bytes kept: growth `check_alloc`; the `fetched` work counter kept across restarts | `FaxState::fetch`, `pull` | `a_ccitt_row_cut_by_the_source_is_kept_under_the_limits`, `ccitt_attempts_that_started_over_are_charged_whatever_their_length` |

A procedure that never ends is stopped by the step, time and memory caps (`a_procedure_that_never_ends_stops_...`).

A reader that starts over costs the bytes it took, again, per call of the procedure: a token, a line, a CCITT row of
`n` bytes in pieces of one byte is quadratic (the cost is charged, so a cap stops it; none is needed for a real stream,
whose pieces are KiB). `readstring`, `read`, `flushfile`, the image fill and the decoders other than CCITT are linear.

### Where pscat differs from gs, left

- `token`: the file operand stays on the operand stack while the procedure runs (gs takes it off).
- A `typecheck` from the procedure's result (or a limit) in the middle of a `readstring`: gs has already put the
  string's first bytes into the string; pscat has not taken any (they stay in the filter, so the next read gets them).
- `eexec`, mesh `DataSource`s, threshold files, `pdfmark` data and `readreals` over a procedure-fed filter are `ioerror`.
- `ASCII85Decode` cut right after its `~` is `ioerror` in gs and the end of the data in pscat, for any source
  (`~` then end of data); not about procedures, left (the generator avoids it).
- DCT pixels differ from gs's (a different decoder, listed under #1685); the cases compare a DCT filter's
  length and call count, and `a_procedure_source_gives_the_bytes_a_string_source_does` its bytes against a string's.
- An empty JPEG is `ioerror` in pscat and nothing in gs, for any source.

### Sweep

A `ps2write` file of a PDF with embedded TrueType text now renders in full (side by side with gs at 1:1): it stopped at
`filter` before. See `notes/1280-corpus-sweep.md`.
