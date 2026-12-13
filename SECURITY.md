# Security policy

pscat runs PostScript, which is a programming language. A `.ps` file is a
program, and running one is running code, even though pscat is built so that
the code cannot do much outside its own page. This file says what that
program can and cannot do **today**, where pscat has no limit yet, and how to
report a problem. Every claim was checked against the code, and the "Checked
with" notes name how. The undefined and refused operators, the file reads and
writes, the read and write roots, the resource-limit figures, the limit flags
and the MCP behaviours below were also reproduced by running a build (a `ci`-
or `release`-profile build, October 2026); they are measurements, not
guarantees.

## Reporting a vulnerability

Please do not open a public issue with the details.

1. On the repository's **Security** tab, use **Report a vulnerability**
   (GitHub private vulnerability reporting), if the button is there. The owner
   is enabling it; it was off when this file was written.
2. If it is not there, open a public issue titled `Security contact request`
   with **no details**: say only that you have a security report. The
   maintainer will reply with a private way to send it.

Include the pscat version (the release, or the commit hash if you built from source), your platform, a
minimal PostScript program or command that shows it, and what you expected.
This is a one-person project: expect an acknowledgement within about a week,
not an SLA. Fixes are made in the open once a report is understood, and the
reporter is credited unless they ask not to be.

### Supported versions

Security fixes go to `main` and to the latest release. Nothing older is
patched. Before 1.0, a fix may change behaviour in a minor release
([`docs/STABILITY.md`](docs/STABILITY.md)).

## What counts as a vulnerability

pscat's job is to run a PostScript program you chose. So these are **not**
vulnerabilities on their own:

- A program that runs forever, uses all your memory, or fills the disk with
  output, where no limit was asked for. The command line and the library
  apply none unless you pass one (`--max-steps`, `--max-time`,
  `--max-memory`; for files, `--allow-write` brings a 1 GiB write cap of its
  own, `--max-write-bytes`), and "Limits that cannot be enforced" lists what a limit
  cannot stop even when it is on. Reports of a *new* way to exhaust resources
  there are welcome as bugs, not as security reports.
- A program that reads a file the pscat process can read, on the command line
  and in the library, where reads are open unless you confine them (see
  below). The MCP server does confine them.
- A program that writes a file inside a directory you named with
  `--allow-write`. That is what the flag is for.

These are:

- A program that **writes, deletes or renames** a file outside the directories
  `--allow-write` named, from inside the interpreter. With no `--allow-write`
  (the default, and always under the MCP server) that is any file on disk.
- A program that starts a process, opens a network connection or reads the
  environment, from inside the interpreter. None of these operators exist
  today, so any way to get one is a bug.
- A way for a program that runs under **read roots** (`--read-root`,
  `--confine-reads`, and every MCP call) to read, or list with
  `filenameforall`, a file outside them.
- A way for a program to get **past a limit that is set**: catching a limit
  error with `stopped`, or growing memory, steps or time without bound
  between the checks described in "Limits that exist". The MCP server sets
  them by default, so there this is a vulnerability.
- A crash, hang or memory-safety fault in the parser, the font loaders (Type 1,
  TrueType/OpenType), the image decoders (JPEG, Flate, LZW and the rest) or the
  PDF/SVG writers from a *crafted file* that should have been an ordinary
  PostScript error.
- A way for the MCP server to write outside what its documentation promises
  (the `out_path` files and a private scratch directory per call, described
  below), or to run a command the caller did not ask for.
- A way for a page on the website's playground or `web/` demo to run script in
  the visitor's page.

## The threat model

**Treat a `.ps` file from a stranger like a shell script from a stranger:
only run it where you would be happy to run that script.** pscat is not a
sandbox. It has no process isolation and no seccomp or similar. It has resource limits
you can turn on (the CLI and library: off by default; the MCP server: on by
default), file access you can narrow (reads: open by default on the command
line and in the library, confined under the MCP server; writes: off unless you
name a directory), and a small operator set with no process, network or
environment access. The
sections below separate what the operators allow from what the process around
them allows.

### What PostScript can and cannot do today

Checked with: `src/ops/file.rs`, `src/ops/realsio.rs`, `src/file.rs`,
`src/write_roots.rs`, `src/read_roots.rs`, `src/filenames.rs`, the operator
tables in `src/ops/`, and each line below run through `pscat --headless -` (a
`release` profile build of this commit).

**Reads files, by default anywhere the pscat process can read.**

- `(path) (r) file` opens any readable file. `(path) run` executes one as
  PostScript, and `(path) n readreals` reads `n` numbers from one
  ("Writes files", below). By default absolute paths and `..` are not
  restricted. A relative path is tried against the current directory first,
  then against pscat's own install directory (`lib/`, fonts).
- The bytes come back to the program, which can print them: `(/etc/hosts) (r)
  file 100 string readstring pop print` prints the first lines of
  `/etc/hosts`. So **a PostScript program can disclose the contents of any file
  you can read**, to wherever the output goes. That is your terminal for the
  CLI, and **the tool result sent back to the model** for the MCP
  `eval_postscript` tool. Under the MCP server that is narrowed to the read
  roots below, but not to nothing.
- `(template) proc scratch filenameforall` lists file names, which is
  disclosure too. It lists regular files only (directories are not yielded),
  in every place a relative name would be looked up, and an absolute template
  such as `(/etc/*)` lists that directory. `*` and `?` match within the last
  path component only, and a wildcard in a directory part matches nothing
  (`/` separates directories on every platform, Windows included; `\` is the
  escape character everywhere, so `C:\dir\*.ps` names nothing, and
  `C:/dir/*.ps` is the form that works).
  `(path) status` still answers `false` for any name and so does not say
  whether a file exists.
- `run` on a file that is not PostScript fails with an error that names the
  first token it could not execute. That also discloses a little of the file.
- Reads are whole-file, before the program sees a byte. With no limit set, a
  huge file, a FIFO or a device node such as `/dev/zero` stalls the run and
  grows memory without end (`(/dev/zero) (r) file` reached about 1 GB in 3
  seconds). With a limit set, the read looks at the limits as the bytes arrive
  and stops with `limitexceeded` (see "Whole-file reads and the limits").
  A relative name is the exception for the places the search order tries
  (`$PSCAT_HOME`, the current directory and the rest): one that is a FIFO,
  device, socket or directory there is skipped without being read, and so is a
  `lib/` file over 64 MiB, so a hostile workspace cannot stall `(lib/artkit.ps)
  run` by putting a FIFO at that name (issue #1177).

**Confining reads: read roots.** `--read-root DIR` (repeatable) on the command
line, `--confine-reads` (the same with no directory: only the copy of `lib/`
compiled into pscat), and `Interp::set_read_roots` in the library. They are
**off by default**, so the CLI and the library read anywhere, as above. Under
them (`src/read_roots.rs`, used by `file`, `run`, `readreals` and
`filenameforall`; `pscat handwrite` takes both flags too):

- A `..` component anywhere in a name or a `filenameforall` template is
  `invalidfileaccess`, before any lookup.
- Every file the search order tries is resolved first (a symlink is followed to
  where it really points) and is read only if it lies inside a root; the
  resolved path is what is read. So a symlink inside a root that points out
  is refused too.
- An absolute name outside the roots is `invalidfileaccess` whether or not the
  file exists, so the error does not say what exists there. A place in the
  search order that is outside the roots (pscat's install directory, say) is
  skipped as if it had no file, so `(lib/artkit.ps) run` still finds the copy
  compiled into pscat.
- `filenameforall` lists only directories inside the roots and yields only
  names that would open, so outside them it yields nothing and raises no error.
- The roots decide *where*, not *what*. Inside a root a FIFO or a hard link
  somebody else made is read as it would be without roots (except that a
  relative name's search-order candidate that is not a regular file is skipped) (under the
  execution limits, "Whole-file reads and the limits"). `/dev/zero` is outside
  every root unless one names `/dev`, and a symlink to it inside a root
  resolves outside and is refused.
- Fonts are not read by path: `findfont` matches a name against the file stems
  in the font directories and never joins a program's string into a path, so
  roots do not gate it.
- The check and the read are not atomic. A *different* local process that can
  already write inside a root could swap a directory for a symlink in between.

**Writes files, only inside write roots, which are empty by default.**
`--allow-write DIR` (repeatable) on the command line and `Interp::set_write_roots`
in the library name the directories a program may write. With none, every disk
path is `invalidfileaccess`: `(path) (w) file`, `(a) file`, `renamefile`,
`deletefile` and `writereals` all fail the same way. The flag works for a run,
`-i`, the REPL and the live window, and is refused with `--spool` (spooled jobs
never write). `pscat-mcp` never sets a write root ("The MCP server").

- `file` takes `r`, `w` (truncate or create) and `a` (append or create). `r+`,
  `w+`, `a+` and anything else are `invalidfileaccess`. `(%stdout)` and
  `(%stderr)` are the only names that need no root: they are the run's own
  standard output (the stream `print` writes to) and standard error. Any other `%device` name (`%pipe%`, `%stdin`, `%lineedit`) is
  `undefinedfilename`.
- The operators are `write`, `writestring`, `writehexstring`, `flush`,
  `flushfile`, `closefile`, `fileposition`, `setfileposition`, `resetfile`,
  `renamefile`, `deletefile` and, for numbers,
  `array (path) [/f32] writereals` and `(path) n [/f32] readreals` (packed
  little-endian binary, `/f64` by default; `readreals` also takes `/all`, an
  element offset, and an open input file, and `writereals` an open output
  file). `writereals` to a path opens the file as `(path) (w) file` does, so
  every check below applies, and it checks every element before it opens the
  file, so a bad array never truncates the target. To a file object it writes
  through that file, so the file's own checks and the write-bytes cap apply.
  `getenv` and `putenv` are **not defined**.
- The path check (`src/write_roots.rs`; the one place that decides) works on
  the name as the program gave it: a relative name is relative to the current
  directory only, never the search order for reads, so it cannot reach pscat's
  install directory. It refuses:
  - any `..` component, even one that would stay inside;
  - a path that, resolved in full (an existing file through its symlinks, a
    new file through its parent directory), is not strictly inside a root. A
    root itself is never a file;
  - a name ending in `/` or `/.`, an existing target that is not a regular file
    (a directory, FIFO or device), a symlink that points nowhere (opening it
    would create its target, wherever that is), and on Unix an existing file
    with more than one hard link (another of its names may be outside the
    roots);
  - a name that is not valid UTF-8, and a NUL.
  A new file is created with `O_EXCL`, which never follows a final-component
  symlink, and an existing one is checked again just before it is opened.
- `renamefile` and `deletefile` act on the directory entry: only the parent
  directory is resolved, so deleting a symlink that sits inside a root removes
  the link and never what it points to. Both names must be inside a root, and
  directories are refused at either end, so only files are renamed or removed.
- No operator makes a symlink or a hard link, so any link a program could abuse
  was already inside a root. As with the read roots, a *different* local
  process that can already write inside a root could swap a directory for a
  symlink between the check and the open. `std` has no `openat`, so this is
  accepted rather than closed. The bands of a `--bands` render are threads of
  one process running the same program, so they are held to a stricter rule
  (#1045): a process-wide lock covers each check-and-open, `renamefile` and
  `deletefile`, and one band cannot swap an entry under another.
- **Bytes written are capped (#762).** `--max-write-bytes N` (`N` bytes, or
  with a `k`, `m` or `g` suffix; `0` for no cap) and
  `Interp::set_max_write_bytes` count the bytes a program hands to `write`,
  `writestring`, `writehexstring` and `writereals`. The command line applies
  **1 GiB when `--allow-write` is given** unless the flag says otherwise; the
  library applies none until the embedder sets one. A write that would pass the
  cap writes nothing and raises `limitcheck`; `writereals` checks its whole
  size before it opens (and so truncates) the file (under `--bands` another band
  can spend the budget between that check and the write, so the file may be
  truncated and partly written before the `limitcheck`). Unlike `--max-steps`,
  `--max-time` and `--max-memory`, which end the run with an error `stopped`
  cannot catch, this one is an ordinary, catchable `limitcheck`: a program that
  catches it can only fail to write more, so the disk is still safe, and the
  step and time limits still bound the loop. The count is for the interpreter's
  whole life (the CLI runs one program; the bands of a `--bands` render
  share one count, #1045, and each band runs the whole program, so a program
  that writes in every band spends the budget that many times over), is of
  bytes handed over and not of
  disk used (overwriting a file after `setfileposition` counts again, and an
  `(a)` or `(w)` of an existing file does not count what was already in it), and
  does not count `%stdout` or `%stderr`.
- **At most 64 disk files can be open for writing at once (#762);** one more
  `file` is `limitcheck` (and truncates nothing). A file nothing refers to any
  more is closed by the interpreter, so the cap is on files open at once.
- **Disk writes are buffered (#762):** 64 KiB per file, written out by
  `flushfile`, `closefile`, `flush`, `showpage`, `quit`, by any read of a file
  by name (so a program reads back what it wrote), and when the file goes away.
  Every exit path of `pscat` (run, `-e`, `--png`, each `--sweep` frame, the
  REPL, `-i` and the window) flushes the files a program left open, on an error exit too, and a failure
  then exits non-zero (that includes a file the program dropped unclosed
  whose last bytes could not be written); dropping an `Interp` is the last
  resort, and cannot report anything. A failed write
  stays on the file, and its next write or `closefile` is `ioerror`
  (`resetfile` clears it). What can still lose buffered bytes is the process
  ending in no way the interpreter sees: `SIGKILL`, a crash, power loss, or
  `--exit-with-parent` firing. **A limit that stops a long write leaves the
  file as short as it got** (it was truncated when it was opened), and a stop
  by `--max-steps`, `--max-time` or `--max-memory` still writes out what was
  buffered at that point. A program given a write root can fill that disk
  within the byte cap and the steps and time it is allowed.
- `fileposition`, `setfileposition` and `resetfile` work on a disk file being
  written, on a file read with `(r)` (including `currentfile`) and give `ioerror`
  for `%stdout`, `%stderr`, a decode filter or a closed file (`resetfile` on a
  closed one does nothing). A position outside `0..=length` is `rangecheck`,
  so a seek never leaves a hole in a file (a sparse file would dodge the byte
  cap); a file opened with `(a)` still writes at its end. `setfileposition` on
  an input file recounts its lines from the start, which is one step for work
  proportional to the file's length, so a loop that rewinds `currentfile` in a
  very large source costs more than the step count says ("Limits that cannot be
  enforced" applies: the time limit is read between steps).
- `(path) n readreals` (and the `offset` and `/all` forms) follows the *read*
  policy (read roots, whole-file read, the limits), with two limits of its own:
  it refuses before it reads when the array would pass the memory limit, and a
  count (or an `/all` result) over the 16,777,216-element array cap is
  `limitcheck`. A file shorter than the values asked for is `rangecheck`.
  `file n readreals` takes the values from the bytes the file already holds
  (read under the same policy when it was opened) and obeys the same two limits.

**Cannot do the rest of what a shell does.**

- `%pipe%`, `%stdin`, `setpagedevice`, `getenv`, `putenv`, and any operator that
  starts a process or opens a socket are **not defined** (or, for the device
  names, `undefinedfilename`).
- The interpreter has no network code of its own, and no PostScript operator
  opens a connection. (The live window talks to the windowing system through
  `winit`, as any GUI does.) Two things in the pscat program start other
  programs, neither reachable from PostScript: the MCP server (`pscat-mcp`, or
  `pscat mcp`; `src/mcp_server.rs`) runs `pscat` children, and **`pscat fonts
  install`**, a command you run yourself, runs `curl` (HTTPS only, redirects
  included) to download font packs, and checks every byte against a SHA-256
  chain before it installs anything (`src/fontpacks/install.rs`). The other
  `Command::new` calls in the repository are in benchmarks and tests.
- Font names are matched against the font catalog's file *stems*
  (`src/font.rs`, `catalog_fid`); a name from a program is never joined into a
  path. The standard 35 faces are compiled into the binary and are found the
  same way (#757), so a bare install needs no font files, and no font is read
  from a path a program names.

**Output files are chosen by the person running pscat, not by the program.**
`--png`, `--svg`, `--pdf` and `--contact-sheet` write where the command line
says. PostScript cannot change that. (`quit` ends the run; it does not write.)
A program that is given `--allow-write` can write other files, but still not
the rendered output.

**`--spool DIR` runs every `.ps` or `.eps` file that lands in `DIR`.** Only
point it at a directory that people you trust can write to. A spooled program
reads anywhere the process can (the read-root flags are refused with `--spool`)
and writes no file (`--allow-write` is refused too).

**`pscat-mcp` is different. See the MCP section.**

**In the browser** (`web/pscat.js`, the website playground), pscat is a
WebAssembly module with no filesystem: `file` and `run` read no disk file,
because `std::fs` is unavailable on `wasm32-unknown-unknown`, and the search
order's disk places and the font catalog are compiled out. The one thing they
find is the copy of `lib/` compiled into the module (`(lib/artkit.ps) run`,
and `filenameforall` lists those names), which is public library code, and
the standard 35 faces. Every disk write is `invalidfileaccess` (there are no
write roots to name), and `(%stdout)` writes land in the captured output. A
program can draw and print into the page's own output box; the playground sets text with `textContent` and stepped
execution means a runaway loop does not freeze the tab. The `run()` helper in
`web/pscat.js` runs to completion in one call and *will* block the tab on an
infinite loop, so a page that accepts untrusted programs should use `begin()`
and `step()` (as `web/index.html` and `site/playground.html` do). Captured
output is cut off at 64 KiB.

### Limits that exist

| Limit | Value | Where |
|---|---|---|
| Elements in one `string` or `array` | 16,777,216 (above that: `limitcheck`) | `src/ops/data.rs` |
| Execution stack depth | 10,000 (`execstackoverflow`) | `src/interp.rs` |
| Dictionary stack depth (`begin`, `eexec`) | 500, permanent dictionaries included (`dictstackoverflow`, #1789) | `src/interp.rs` |
| Procedure `{ }` nesting while scanning | 500 (`limitcheck`) | `src/interp.rs` |
| Name-resolution cycles | detected, `limitcheck` | `src/interp.rs` |
| Canvas size | at most 8000 x 8000 device pixels (about 256 MB), `--page` 1..8000 points, `--dpi` 9..1200; a `setpagedevice` page too (#909), and `--max-pixels N` caps it lower | `src/main.rs`, `src/interp.rs`, `src/ops/pagedevice.rs` |
| Canvas, sheet or board size under the MCP server | at most 40,000,000 device pixels by default (`--max-pixels`, at most 64,000,000) | `src/mcp_server.rs` |
| Captured output (browser, `capture_stdout`) | 64 KiB | `src/interp.rs` |
| Interpreter steps per program (opt in: `--max-steps N`, `Limits::max_steps`) | none by default; MCP 25,000,000,000; the site's playground 500,000 per frame, set before each `step()` (`Pscat.maxSteps`, #1210); the npm `Renderer` none, opt in per program with `maxSteps` or per frame with `frameMaxSteps` (#1223) | `src/interp.rs`, `src/wasm.rs` |
| Wall-clock time per program (opt in: `--max-time SECS`, `Limits::max_time`) | none by default; MCP `--timeout` less a quarter, at most 5 s (55 s); a render job `--job-timeout` less the same margin (3600 s default) | `src/interp.rs` |
| Heap growth per run (opt in: `--max-memory MIB`, `Limits::max_memory`) | none by default; MCP 1024 MiB | `src/interp.rs`, `src/memtrack.rs` |
| One interpreter's own heap growth (library only, opt in: `Limits::max_interp_memory`, #1567) | none by default | `src/interp.rs`, `src/limits.rs`, `src/memtrack.rs` |

A tail call such as `/f { f } def f` does not grow the execution stack, so the
stack limit does not stop it.

**The execution limits (issue #604).** Three caps, off by default on the
command line and in the library, and on by default in the MCP server:

- **Steps.** `--max-steps N`, or `Limits::max_steps` with
  `Interp::set_limits`. A step is one object executed, and each loop
  iteration also counts as one. The heaviest gallery piece (`alpine_lake.ps`
  at 144 dpi) takes 2.3 billion; the MCP default is 25 billion, about ten
  times that. At the interpreter's speed (about 60 million steps a second on
  the machine it was measured on) that is minutes, so under the MCP
  defaults the clock stops a runaway first; the step cap is the bound that
  does not depend on machine speed.
- **Time.** `--max-time SECS`, or `Limits::max_time`. Measured from the start
  of the program on the real clock. The MCP server passes its `--timeout` less a
  quarter of it, at most 5 s (55 s of the default 60 s), so the interpreter
  stops first and the render keeps its partial page; the server kills the
  child at the full `--timeout`. It stops work still to do: a program that
  has run its last object succeeds even if that object took it past the
  limit (#1736). The step and memory limits still fail a program that
  finishes over them.
- **Memory.** `--max-memory MIB`, or `Limits::max_memory`. Counts **heap
  bytes the process has gained** since the limit was set, from a counting
  global allocator (`pscat::TrackingAllocator`, installed by the `pscat`
  binary; a library user installs it too, and `set_limits` refuses a memory
  limit without it rather than ignoring it). It covers everything that
  reaches the heap: arrays, strings, dictionaries, the operand, dictionary
  and graphics-state stacks, paths, recorded SVG and PDF output. It is the
  process's heap, not the resident set and not one interpreter's share, so
  another thread's allocations count too. The MCP default is 1024 MiB; the
  heaviest gallery piece peaked at 0.4 GiB resident, canvas included.
  A library host that runs many interpreters in one process can give each
  its own budget instead, `Limits::max_interp_memory` (#1567): it counts the
  heap allocated less the heap freed on the interpreter's thread while that
  interpreter runs (exact, from a per-thread total the allocator already
  keeps), so one heavy program stops without the others. What the host
  allocates between runs, and what other threads hold only while they work
  for it (the shading kernel's workers), is not counted; memory handed over
  from another thread (a FIFO read's chunks, the kernel workers' merged
  lists) is. `max_memory` stays as the process-wide backstop, and either
  cap stops a program with `limitexceeded (memory)`. The CLI and the MCP
  server use the process-wide one only.
  Writing the PDF is held to it too (#1107): the file is written as it is
  built, so beside the recorded program only one compressed page or image
  stream is alive, and a document whose stream (or, for a library caller
  that wants a `Vec`, whose bytes) would pass the cap plus a fixed 16 MiB
  (`pdf::WRITE_MARGIN`: a run a limit stopped is already at its cap, and its
  page is still written) is refused before the allocation with
  `limitexceeded (memory)`; the CLI builds the document in an unnamed temporary file and copies it to the destination only when complete, so a refusal never opens the destination. (Where the temp directory is memory-backed, as on Cloud Run, the PDF briefly exists twice during the copy.) A
  (The writer's room is the cap plus that margin: a run stopped because the
  recorded page text itself filled the cap can have a packed page larger than
  the margin, and then its partial PDF is refused where it used to be
  written; a run stopped by anything else still writes its page.) A
  library caller gets that from `Interp::write_pdf` and
  `Interp::pdf_document_limited`; `Interp::pdf_document` keeps its signature
  and is not limited, as it cannot report a refusal.

A program stopped by a limit gets the error `limitexceeded (steps)`,
`(time)` or `(memory)` (`PsError::StepsExceeded`, `TimeExceeded` or `MemoryExceeded` in the library; `%%[ Error:
limitexceeded (steps); ... ]%%` on stderr and a non-zero exit from the CLI;
`kind: limit_exceeded` with a `limit` field from the MCP server). **`stopped`
cannot catch it**, so a program cannot loop around the limit, and it is
never written to `$error`. The page drawn so far is kept and written, as
after any other error. The limits apply to one program: the step count and
the clock restart with each `begin_source`/`run_str`; the memory cap counts
growth from `set_limits`.

Checked with: `tests/limits.rs`, `tests/limits_memory.rs`, `tests/cli.rs` and
`tests/mcp.rs`, and each of these run against a `release` build with
`--max-memory 256`, which stopped every one of them before the process
passed about 250 MB resident: `{ 1 } loop`, `{ gsave } loop`,
`0 0 moveto { 1 1 rlineto } loop`, and (refused before allocating)
`/d 1 dict def { 16000000 array /k 1 index def } loop` and
`/a 16000000 array def { a aload pop } loop`.

**Whole-file reads and the limits (issue #702).** `file` and `run` read the
whole file before the program sees a byte. When any limit is set, that read is
done in 64 KiB chunks and the limits are looked at after each one:

- **Time and memory** are checked as for any step. A regular file bigger than
  the memory cap is refused from its length before a byte is read, and the
  buffer's growth is checked before it is made. `(/dev/zero) (r) file pop`
  stops with `limitexceeded (memory)` at the cap (about 100 MB resident under
  `--max-memory 100`), or `(time)` first, where only a time limit is set.
- **Steps.** A kilobyte read counts as one step, so `--max-steps N` also bounds
  a read, to about N KiB. Nothing else about the step count changes.
- **FIFOs, terminals, sockets and other devices** can block in the open or in
  the read, so they are read on a helper thread while the interpreter waits
  10 ms at a time and looks at the limits between waits. A FIFO that nobody
  writes to ends in `limitexceeded (time)` at the time limit. Each read the
  limit cut short leaves that one helper thread behind (it exits on its next
  chunk, or stays blocked in the kernel until the process ends). The CLI and
  the MCP child exit and reclaim it; a long-lived program that embeds the
  library and reads a stalled FIFO under a limit over and over leaks a thread
  per read.
- **With no limit set nothing changes**: the read is the plain `std::fs::read`.
  With only `--max-steps` set (no time or memory cap), a FIFO with no writer
  still blocks for good, because no bytes arrive to be charged; set a time limit
  too. With only a time limit, `/dev/zero` is read as fast as the machine allows
  (about 1 GB a second) until the clock stops it, so set a memory cap as well,
  as the MCP defaults do. (Under the MCP server the read roots refuse
  `/dev/zero` before any of this: it is outside every root.)
- **`readreals` and `filenameforall` follow the same rules.** `readreals` is a
  whole-file read, charged as above, and refuses before it reads when the array
  it would build passes the memory cap. `filenameforall` charges one step per
  directory entry it looks at and checks the bytes of each name it keeps, so
  listing a huge directory stops on a limit. `writereals` polls the limits once
  per 8,192 elements it writes (64 KiB as `/f64`, 32 KiB as `/f32`).

Checked with: `tests/limits.rs` (`file_reads`), `tests/limits_memory.rs`,
`tests/cli.rs` and `tests/mcp.rs`.

### Limits that cannot be enforced

These are the gaps. A hostile program can still use all of them, with or
without the limits above:

- **One long operator runs to completion, unless it is one of the few that
  look for themselves.** The limits are read between interpreter steps (and
  every 1024 loop iterations inside one). `array`, `string` and `aload`, the
  operators that can ask for hundreds of megabytes in a step, check a memory
  limit before allocating, and a whole-file read looks at the limits as it goes
  ("Whole-file reads and the limits", above). Issue #1176 audited the
  operators whose one call can do far more work than its operands or its
  allocation suggest (the list and the verdicts are in
  `notes/1176-single-operator-limits.md`). These are now linear or look at the
  limits as they go:
  - `search` is linear (`memchr::memmem`). Before, a 16 MiB string searched for
    an 8 MiB pattern took about 20 minutes in one call.
  - `bind` binds each procedure once per call, where a procedure that holds
    itself twice was 2^100 visits. It also looks at the limits inside its
    walk, counting each name lookup as one unit of work per dictionary on the
    stack, and charges a step per 1024 units.
  - `arc`/`arcn` turn a huge angle gap in one step, where `1e20 0 arc` never
    ended. As gs does, they refuse a positive angle of about 2^31 degrees or
    more with `limitcheck` (gs refuses a little below it too). They also
    refuse an angle of -2^53 degrees or below, which gs draws. They look at
    the limits every 4096 segments of a huge sweep, the step cap included (a
    step per 1024 segments).
  - `flushfile` on a decode filter looks at the limits every 64 KiB it
    discards, a step per KiB.
  - `shfill` refuses a shading whose function dicts, counting every reference
    to a shared one, pass 4096 (`limitcheck`). Before, thirty levels of a
    stitching function that names the level below twice took 2^30 parses.
    Painting is not bounded by this: the cost is pixels × stops, below.
  - With an SVG or PDF output, `image`, `imagemask` and `colorimage` check
    the buffer the recorder builds against a memory limit before they start:
    RGBA for SVG; for PDF, a mask's packed bits, or RGB for a colour image.

  Issue #1188 closed more of them:
  - `fill`/`eofill`/`rectfill` look at the limits, the memory cap included, as the
    rasteriser flattens the path and lays its edges into bands, a step per
    1024 units of work. With limits on, each edge is laid only into the
    bands it reaches (100,000 curves took 5 s at 300 dpi in one `fill`; now
    2.9 s, and they stop at the limit). Before any of it is painted, the
    whole work is checked against the step limit.
  - `flattenpath` looks at them every 4096 chords, a step per 1024 chords,
    and keeps the current path when a limit stops it.
  - A Type 1 glyph decrypts only the subroutines it calls, once each, and
    `callsubr` no longer copies one (a font with 64 MB of Subrs took 25 s
    for 200 glyphs). It looks at the time and memory limits before each
    subroutine it decrypts, since one slice is 512 glyphs.
  - The SVG and PDF image recorders, and a stenciled image's composite,
    look at the time and memory limits once a row. The composite is
    counted at its expanded size against a memory cap before it starts.
  - `bind` looks names up by interned id (an 8 MB name under 2,000
    dictionaries took 4 s).
  - `shfill` hands the raster a ramp of more than 1024 stops resampled to
    1024 (4095 legs at 300 dpi took 5 s, now 0.6 s).
  - `kernelimage`/`kernelarray` order their retired pixels in linear time
    and look at the limits while building the list for the interpreter;
    under a memory cap, once the list would not fit, the interpreter does
    the whole image instead. With any limit set the list is held to 256 MiB
    (about 2.4 million pixels) even with no memory cap (#1235: 64 million
    retired pixels were 1.3 GB under only `--max-time`).
  - `shfill` with a `/BBox` paints in strips under the limits when its box is
    big (#1235), as one with no box does.
  - `cliprestore` that remakes a clip for another page size looks at the
    limits too (#1235), and a limited `fill` or `clip` of very many edges
    lays them into a page-sized accumulator as it flattens them instead of
    keeping them: 100,000 curves clipped at 300 dpi peak at 160 MiB, not 830.

  These are still known to run long inside one call (decode filters look
  at the limits themselves since #1187, below):
  - a Type 1 glyph still decrypts each subroutine it calls in full, once,
    so the overshoot is one subroutine's decryption.

  For a hosted service the answer to anything that gets through is the outer
  kill: the MCP server kills its child at `--timeout`, and anything else
  should run the process under `ulimit`, a container's limits or `timeout`.
- **A GPU dispatch runs to completion** (`--gpu-preview`, MCP `gpu_preview`,
  a build with the `gpu` feature, #1065). The time and step limits are read
  before each dispatch of 65536 pixels. A dispatch is charged only the
  kernel's straight-line size per pixel in steps, not its loop trips: those
  are capped at 2^20 per pixel instead. So one dispatch's work is bounded,
  but not by `--max-steps`, and it can run past `--max-time`; the outer
  kill covers it.
- **Memory is looked at once per slice**, so a program can pass its cap by
  what 512 steps (when a time or memory limit is set) can allocate before the
  next look. With a 256 MiB cap, an operand-stack, graphics-state-stack and
  path-growth loop each stopped at about the cap (peak resident 217 to 243
  MB), so for those the overshoot is small; an operator that allocates a lot
  per step and is not one of the three that check first could overshoot more.
- **A spike that is freed again inside one slice is not seen.** Memory is
  read between slices, so only what is still allocated then counts; a program
  that allocates and drops it again within 512 steps passes. Measured: a
  100,000-element procedure literal that is scanned and then `pop`ped (4 MB)
  runs clean under `--max-memory 1`; kept with `def`, it fails.
- **A step limit is counted per slice, and a slice that overruns is reported
  (#1213).** Objects are held to the cap (the inner loop is given no more
  steps than the program has left). Every slice charges what it ran when it
  ends, whether it ended in more work, a finish or an error, and loop
  iterations are charged with it, so a program that finishes or fails past the
  cap fails with `limitexceeded (steps)` (an error it hit on the way is
  replaced by the cap, the cause) and `9 {} repeat 1 2 3` is stopped under
  `--max-steps 10`. A finishing program may still run up to one slice (4096
  steps, 512 with a time or memory limit) before the limit is raised, as a
  program that does not finish may. An operator that looks at the limits from
  inside (`flattenpath`, `fill`, a whole-file read) is held to the steps left
  now, counting the objects its own slice has run; a decode filter is held to
  the figure at the start of the slice, and the end-of-slice check reports
  what that left. The count is not kept at all when no limit is set. It costs
  the inner loop nothing: the steps a slice has run are `slice_budget -
  slice_left`, which the loop keeps anyway (returning an executed count from
  the loop cost 1.9% in instructions retired on `fillkit.ps`).
- **No limit on output volume from `=` and `print`**, nor on writes to
  `%stdout` and `%stderr` (printing, and counted the same): on the command
  line a program can print as much as it likes with them, bounded only by
  the steps and time it is allowed. The MCP server caps each child stream
  at 4 MiB. `==`, `pstack` and `stack` are bounded (#745): `==` and
  `pstack` print an operand to a nesting depth of 32, 1024 array elements,
  4 KiB per string or name and 16 KiB in all; `stack` cuts each string or
  name at 4 KiB; `pstack` and `stack` stop after 32 KiB for the whole
  stack. `... truncated` marks every cut.
- **Bytes written to a write root are capped, but only roughly (#762).** The
  memory limit counts the heap, not the disk, so `--max-write-bytes` counts
  them: 1 GiB by default with `--allow-write`, `0` to lift it, none in the
  library until `Interp::set_max_write_bytes`. What it does not bound: it is
  one program's total, so a person who runs pscat in a loop writes 1 GiB a
  run; it counts bytes handed over, not disk used (rewriting counts again, and
  `renamefile` and `deletefile` give nothing back); it is a catchable
  `limitcheck`, not a stop; and nothing caps the *number* of files a program
  creates one after another (64 at once), each of which costs an inode. One
  `string` or `array` holds at most 16,777,216 elements, so one `writereals`
  writes at most 128 MiB (`/f64`) and one `writestring` at most 16 MiB. Name
  only a directory you would let a program fill up to the cap, and put a quota
  or a separate volume under it if the program is a stranger's.
- **No cap on total decoded bytes from filters** (`FlateDecode`,
  `LZWDecode`, `RunLengthDecode`, ...) as such. They decode as the program
  reads, so what a program keeps counts against the memory limit and what it
  pulls and discards costs steps and time. A few KB of FlateDecode can expand
  to gigabytes (before #1187 a decoder bug cut such streams short, which
  capped them by accident), and one operator can drain it: `image` reading to
  the end of its data, `readhexstring` or the scanner skipping whitespace,
  `flushfile`. So every filter looks at the limits as it decodes (#1187):
  the decoded bytes count a step per KiB, checked against the step cap as
  they are counted, and every 64 KiB of output it checks the time and the
  heap. A read refuses to grow its buffer past the
  memory cap, and so does the scanner for the token it is reading (#1209: a
  string, hex string, ASCII85 string, name or binary sequence is checked before each
  doubling of its buffer, so a token read from a bomb stops at the cap, not at
  up to three times it), and DCTDecode checks the image size from the JPEG header
  against it before decoding. The run stops inside the operator with
  `limitexceeded`. With no limits set, a decompression bomb now runs to its
  end, as it does in Ghostscript.
- **No time limit in the browser build**, which has no clock: the `wasm32`
  module reads time as 0. A step cap is the only limit it can enforce, and
  it is off until the page sets it (`ps_set_max_steps`, `Pscat.maxSteps`,
  #1210). Every page runs in slices (`begin` and `step` in `web/pscat.js`)
  so a runaway loop does not freeze the tab, but one operator draining a
  decompression bomb is a single step, and only a step cap stops it:
  decoded data counts a step per KiB (#1187). A cap on the whole program
  does not do it, since the program steps a few thousand a frame and a
  drain runs only about 90,000 KiB (steps) a second, so a cap that lets the
  heaviest gallery piece finish (84 million steps) is hours of drain. The
  site's playground therefore re-arms a per-frame cap of 500,000 steps
  before each `step()`: about 500 MiB of decoded data, some six seconds,
  where the heaviest frame of any piece or example charges 5,306
  (`site/playground.html`, `notes/1210-playground-step-limit.md`). The CLI,
  the npm package and `Pscat` itself keep no cap by default; the npm `Renderer` takes
  one as `maxSteps` (the whole program) or `frameMaxSteps` (each `frames()`
  frame) and reads the count as `stepsUsed` (#1223).
- **`--spool` and the tool subcommands take the limits (#701), one budget per
  program run.** Every `--spool` job, `pscat sheet` cell, `--sweep` frame and
  `--bands` band (steps and time; the bands share `--max-memory` and
  `--max-write-bytes`) is its own
  run with the whole of `--max-steps` and `--max-time`; a page is not a run, so a multi-page program is one. `pscat
  handwrite`, `typewrite` and `photo-etch` run two programs (a measuring pass,
  then the render) and give each the full limits, so their worst case is about
  twice `--max-time`; `pscat chalk` is one run. A spool job or a window run is
  paced by the window (`steps_per_frame` per frame), so a time limit counts
  that pace as well as compute. The MCP `handwrite` tool passes the same
  `--max-steps`, `--max-time` and `--max-memory` as every other tool, so
  `--timeout`'s kill is only the backstop for it.
- The memory limit needs the counting allocator, so a library user who has
  not installed it gets only steps and time (and an error if they ask for
  memory).

### Fuzzing

The scanner, the whole interpreter, the font loaders, the decode filters and
the image operators are fuzzed with
[cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) (`fuzz/`). Eight targets:

| Target | What it feeds |
|---|---|
| `lexer` | the scanner, token by token |
| `check_syntax` | the public `pscat::syntax::check_syntax` on raw bytes (the lexer's seeds): it must return `Ok` or `Err`, never panic |
| `interp` | the whole interpreter, under tight limits |
| `truetype` | a font file (TrueType, OpenType/CFF, a `.ttc` collection, a variable font) through the loader `findfont` and `addFont` use, then a sample of glyph outlines and widths |
| `type1_charstring` | one decrypted Type 1 charstring plus its subroutines and `seac` components |
| `type1_font` | a complete Type 1 font program (`eexec`, `RD`, `definefont`), then text shown in every font it defined |
| `filters` | ASCIIHex, ASCII85, RunLength, eexec, Flate, LZW and DCT (JPEG), alone and chained |
| `image` | a PostScript program (the `selftest/drivers/image_*.ps` programs are the seeds), or a recipe that builds `image`, `imagemask`, `colorimage` (interleaved and one source per component), the dictionary forms, `/MultipleDataSources` and `ImageType 3` calls at 1 to 16 bits, in every colour space, from strings, procedures, inline data or any decode filter |

A seed corpus is committed (`fuzz/seeds/`) and replayed by `cargo test`
(`tests/fuzz_corpus.rs`), as is every crash once fixed
(`fuzz/regressions/`). The replay runs every input under a thirty-second
deadline, so a hang fails the test instead of stalling CI, and checks that a
`/dev/zero` seed and a FIFO nobody writes to end on a limit. The `fuzz`
workflow (`.github/workflows/fuzz.yml`) runs every target for ten minutes
each every week, and on request; a crash opens an issue and uploads the
input.

What fuzzing found so far, all fixed and kept as regression inputs:
`9223372036854775807 packedarray` aborted with `capacity overflow`; a crafted
progressive JPEG tripped an `assert!` in `zune-jpeg`'s NEON upsampler on
aarch64 (a release-mode panic; the DCT filter now turns it into an
`ioerror`); and three `ttf-parser` panics that exist only with debug
assertions or overflow checks on (a `.ttc` header and a `GSUB`
FeatureVariations count too large for the file, and a `u16` region index that
overflows in `HVAR`), which release builds compile out. pscat now refuses the
font or treats the width as missing instead of panicking, where it calls the
parser (`font::parse_face`, the advance-width lookup). Reading the code for
the targets turned up two more, fixed with unit tests: a Type 1 font whose 30
subroutines each call the next twice runs 2^30 operators inside the call-depth
limit (42 seconds for one glyph; a glyph now has an operator budget), and an
LZW stream that never sends a clear code grew its table without end, about 4
KB for every 12-bit code (the table is now capped at the 4096 codes a 12-bit
code can name). The first local runs were seven minutes per target; that is a
smoke test, not a clean bill. Two things the fuzzing does not report on
purpose: leaks (a program that puts a dictionary into itself builds a
reference cycle that is never freed; LeakSanitizer is switched off, and that
is the program's own doing, not memory unsafety) and the `ttf-parser` and
`zune-jpeg` panics above while pscat is catching them (the targets let those
through; a panic in pscat's own code, or in a dependency call pscat does not
guard, still fails the run). The harness names no write root and no read root,
so a mutated program's disk writes are all refused, and what the write-root
and read-root checks do on a hostile name is covered by their unit tests
(`src/write_roots.rs`, `src/read_roots.rs`) and `tests/`, not by fuzzing.

What is **not** fuzzed yet: the PDF and SVG writers; `readreals` (it takes a
file path, and its parser is `from_le_bytes` over exact-size chunks, so the
hostile surface is the whole-file read that `interp` and the replay tests
already cover); the `ImageType 3` `InterleaveType` 1 and 2 forms (not
implemented); the `.pfb` Type 1 container (not read). A reader for PDF files
does not exist yet, so there is no target for it. The dependencies
(`tiny-skia`, `ttf-parser`, `zune-jpeg`, `flate2`, `winit`, `softbuffer`) have
their own fuzzing and are not audited here, though the targets above do run
them on hostile input. The interpreter's own code contains
no `unsafe` apart from the WebAssembly export functions in `src/wasm.rs` and
the counting allocator in `src/memtrack.rs`, which forwards every call to the
system allocator and adds two atomic counters.

Stopping a runaway run that a limit cannot reach is still the caller's job:
use your shell's `ulimit`, a container's memory and CPU limits, or `timeout`.

### The MCP server (`pscat-mcp`)

`pscat-mcp` serves ten tools over stdio to whatever agent or client launched
it: `render_postscript`, `handwrite`, `chalkboard_math`, `review_sheet`,
`describe_art_capabilities` and `eval_postscript`, and the four job tools
`start_render`, `render_status`, `render_result` and `cancel_render`. It runs each call as a
child process (`pscat`, and `pscat handwrite` for `handwrite`; for
`chalkboard_math` the server writes the PostScript itself and runs it in a
`pscat` child; for `review_sheet` one `pscat` child per cell) as the same user, with the same
environment and working directory as the server. Checked with:
`src/mcp_server.rs`, `tests/mcp.rs` (which tests every bound below),
`scripts/mcp_inspector_check.sh`, and Claude Code and Codex sessions against
an installed build (October 2026, #568).

- **`out_path` writes are confined to one output root.** The root is the
  directory given with `--out-root DIR` when the server is registered, or
  else the server's working directory (Claude Code starts it in the
  project directory). If that working directory is the filesystem root,
  `out_path` is switched off. The pscat plugin's launcher always passes
  `--out-root` (#910): the user's `output_dir` plugin option (Claude Code),
  `out-root` in `~/.config/pscat/plugin.conf`, the project, the working
  directory, or pscat's per-user `renders/` directory. It never passes `/` or
  a directory inside the installed plugin; Codex starts a plugin's server
  inside the plugin. No environment variable names the root. A relative `out_path` starts at the root; an
  absolute one must land inside it. Refused: any `..` component, a directory
  that does not exist (the server creates none), a directory that resolves
  outside the root through a symlink, and an existing target that is not a
  regular file (a symlink, a directory, a device). Least privilege on top of
  that (#627): the file name must end in the extension of the output format
  (`.png`, `.svg` or `.pdf`, compared without regard to case; `handwrite` makes `.png`), so a render cannot
  be written as `Makefile`, `.envrc` or a git hook, and no directory below
  the root may start with a dot (`.git/`, `.claude/`, `.github/`), judged on
  the resolved path so a symlink to one is refused too. Both refusals are
  `out_path_refused` and name the `required_extension`. The bytes are written to a new temp file in the target's
  directory (`create_new`, which never opens an existing file or link) and
  renamed over the target, so an existing **regular file inside the root is
  replaced, but only one that already has the render's extension** (the name
  must end in it, so nothing else can be targeted), and a symlink swapped in after the check is replaced rather than
  followed. The directory is checked again just before the temp file is
  created and before the rename; a process that can already write inside the
  root and swaps a directory for a symlink at exactly that moment can still
  redirect the write (std has no `openat`, and the race needs local write
  access the tools themselves never give). A multi-page render writes `name-001.ext`, `name-002.ext`, ...
  beside it under the same rules. The bytes are a PNG, SVG or PDF, but an SVG
  or PDF contains text the PostScript program chose. Renders without
  `out_path` go to a private temp directory that is deleted after the call.
- **`pscat-mcp` never writes from PostScript (#740).** It gives no child a
  write root: `--allow-write` is never passed, and no tool argument or server
  flag can add one. In a child, `(path) (w) file`, `renamefile`, `deletefile`
  and `writereals` on any disk path are `invalidfileaccess`. What the server
  itself writes is the `out_path` files above, and each call's private scratch
  directory (where a render without `out_path` goes), removed after the call;
  both are paths the server chose, never ones the PostScript program named. `(%stdout)` and
  `(%stderr)` work, since they are the child's own streams, which the server
  captures: stdout is the tool's text result (or `eval_postscript`'s output),
  capped at 4 MiB like any child stream, and stderr comes back as a bounded
  `Warnings:` item after a successful render (at most 8 distinct lines of 300
  characters, #752) or whole in the error after a failure; `eval_postscript`
  does not return it on success. A program can therefore put any text
  in front of the model, as it always could by printing. It can also write a
  line `pscat: progress pages=N` to `%stderr` to set its own job's
  `pages_done` while it runs: that counter is only a status display, nothing
  is decided by it, and the line is removed from the stderr returned.
- **Programs read files only inside the read roots (#763).**
  `eval_postscript`, `render_postscript`, `review_sheet`, `start_render` and
  `handwrite` run arbitrary PostScript (or, for `handwrite`, trusted library
  code), and every child that runs a program gets `--confine-reads` and one
  `--read-root` per root
  ("Confining reads: read roots", above, has the rules). The roots are:
  - the server's **working directory** (Claude Code and Codex start it in the
    project directory), unless it is the filesystem root;
  - `$PSCAT_HOME` and the per-user pscat data directory, when they exist (and
    are not the filesystem root);
  - each `--allow-read DIR` the person who registered the server named
    (repeatable; a bad one stops the server at startup). `--allow-read /`
    is taken as asked.
  No tool argument can add a root, and an empty list still confines: every
  child gets `--confine-reads` first, so it can read nothing on disk but the
  copy of `lib/` compiled into pscat. `/dev/zero`, `/etc/hosts` and `../` names
  are `invalidfileaccess`, `filenameforall` outside the roots yields nothing,
  and a symlink inside a root that points out is refused. The model can still
  read **every file inside the roots**, and the working directory is often a
  whole project, so a `.env` or a key file there is readable, and a client
  that starts servers in your home directory makes all of it readable
  (`~/.ssh` included; only `/` is excluded); start the server in a directory
  that holds nothing you would mind it reading, and add other
  directories deliberately with `--allow-read DIR`.
  `PSCAT_LIB` is honoured only when it lies inside a root, and a `lib/` in the
  working directory or under `PSCAT_HOME` replaces the compiled-in copy.
  There is no `PSCAT_MCP_*` environment variable for `--allow-read` or
  `--out-root` (#740, #756): those variables set only numeric limits, and
  none adds a read root or moves the output root. (`$PSCAT_HOME`, above,
  is an existing environment input to the roots.)
  The interpreter's step, time and memory limits (below) bound what a
  program does with its reads, not what it may read; the roots do that.
- **Every call is bounded in time and memory held by the server.** Each cap
  below is a flag, and also an environment variable (`PSCAT_MCP_TIMEOUT`,
  `PSCAT_MCP_MAX_STEPS`, ... #756; a flag overrides its variable), so whoever
  sets the server's environment, a trusted project's committed
  `.claude/settings.json` `env` included, can raise a cap or turn the step
  and memory limits off. The
  interpreter's own limits are on in the child (#604): a step limit
  (`--max-steps`, default 25 billion), a heap-growth limit (`--max-memory`
  in MiB, default 1024) and a time limit of `--timeout` less a margin (a quarter, at most 5 s);
  past one the call fails with `limit_exceeded` and a `limit` field
  (`steps`, `time` or `memory`), and `render_postscript` still returns the
  partial page. `0` turns the step or memory limit off. A wall-clock limit per
  call (`--timeout`, 60 s by default and up to 86400; the MCP client's own tool-call
  timeout may also need raising, see the agents guide) kills the child and returns a `timeout`
  tool error, the backstop for a program the limits cannot reach ("Limits
  that cannot be enforced"). Each child stream (stdout, stderr) is kept
  up to 4 MiB; past that the child is killed and the call fails with
  `output_too_large`. `source` and `text` are capped (`--max-input-bytes`,
  default 1 MiB, `input_too_large`), and a request line far over that cap is
  discarded without being buffered. Inline images are capped
  (`--max-image-bytes`, default 3,750,000 bytes per call, and 20 pages); a
  bigger render is refused inline, though a file asked for with `out_path` is
  still written. The child's heap growth is limited by `--max-memory`
  (default 1024 MiB); a whole-file read of a FIFO inside a root is stopped by
  those limits too (see "Whole-file reads and the limits"; `/dev/zero` is
  outside every root).
- **`chalkboard_math` takes LaTeX, never PostScript, and has two caps of its
  own (#688), both server flags (#711).** The server turns the LaTeX into a program with the
  `pscat::chalk` generator (#555), in-process and without file or
  environment access: the TeX goes in as an escaped string literal and every
  other value is checked and printed by Rust, so the input cannot add
  PostScript. The program runs in a `pscat` child under the limits above,
  like `render_postscript`. Checked before anything runs:
  - `latex` is at most **4096 bytes** by default, `--max-latex-bytes`
    (`input_too_large`, with `limit` and `size`), on top of `--max-input-bytes`. A ten-row derivation is about
    1 KB; 4 KB (about 40 rows) rendered in 25 s on the machine it was
    measured on with the default board, inside the default time limit. A
    long formula on a large board can take longer; the time limit then stops
    it with `limit_exceeded`.
  - The board is at most **40,000,000 device pixels** by default,
    `--max-pixels` (width and height in points times dpi/72), and 8000 a side
    (`output_too_large`, with
    `limit_pixels`, `pixels`, `width_px`, `height_px`). The interpreter
    already refuses more than 8000 pixels a side (64 million), so this cap
    bounds memory and render time with headroom rather than preventing an
    out-of-memory: the canvas (4 bytes a pixel, 256 MB at 64 million) is
    allocated before `--max-memory` starts counting; the rest of a board's
    memory is counted. 40 million covers an 8K screen (7680 x
    4320) or an A2 poster at 300 dpi; a 1920 x 1200 pt board at 300 dpi (40
    million) peaked at 0.63 GB resident under the default limits, and a
    36-million-pixel board took 8 s. A board that big is a PNG of several
    MB, over the inline image cap: ask for it with `out_path`.
  - SVG and PDF boards are written only to `out_path`: a board is tens of
    thousands of grain marks, 9 to 20 MB of SVG, too big to return inline.
  A TeX error comes back as `latex_error` with a stable `code`
  (`unsupported_command`, `unsupported_character`, `missing_argument`, ...)
  and the `token` it named, in one line, never a PostScript stack dump.
- **`review_sheet` runs every cell in its own child, under the same limits,
  and reads no file by name (#708).** `pscat sheet` runs its programs
  in-process, one run per cell, under the limits it takes since #701, but
  those would be per cell of one process and the server wants one shared
  `--timeout` budget, so the server does not call it: each program goes in inline (`source`, never a path, so the tool opens
  no file the caller named) and each cell is rendered by a `pscat` child with
  `--max-steps`, `--max-time` and `--max-memory`, as `render_postscript` does;
  the server only composes the finished pictures, in-process, with the
  `pscat::contact_sheet` layout and label code (pure drawing, no files). All
  the cells share the one `--timeout`: each child gets what is left of it,
  and the call fails with `timeout` when under a tenth of a second remains. A cell that
  stops at a limit is drawn as far as it got and named in the text beside the
  sheet. Caps, checked before any program runs, all `output_too_large`:
  - at most **32 cells** (`limit_cells`), each a child process;
  - the cells at most **`--max-pixels`** (default 40,000,000) in all
    (`limit_pixels`, `pixels`), before any enlargement, and a cell at most
    8000 pixels on a side even enlarged;
  - the sheet at most **`--max-pixels`** (`limit_pixels`, `width_px`,
    `height_px`) and 8000 a side (`limit_side_px`): the sheet is 4 bytes a
    pixel in the server, allocated before `--max-memory` counts, as for
    `chalkboard_math`;
  - the sources together at most `--max-input-bytes`, and a label or a
    caption (#1339) at most 200 characters (the text is drawn in the server
    process, so its length is bounded). A sweep (#1339) multiplies the cells:
    its values count toward the 32, at most 32 values a list, each at most 40
    characters, a parameter name an identifier (it reaches the child as one
    argument, never as program text), and `captions` exactly one per value. A
    matted cell counts its 10 px pad toward the 8000 side; The inline image is capped by `--max-image-bytes`; ask for a
    big sheet with `out_path`, which follows the rules above (`.png` only).
- **Calls run side by side, and can be cancelled** (#622). Each tool call
  but the job tools runs on its own thread, at most 4 at once (more are
  refused with `busy`), so a runaway program no longer delays `ping` or other
  calls, and `notifications/cancelled` kills that call's child.
- **Render jobs are bounded too** (#741). `start_render` runs
  `render_postscript` in the background under `--job-timeout` (default 3600
  s, up to 86400) instead of `--timeout`, with the same step, memory, pixel,
  output and `out_path` rules; at most `--max-jobs` (default 2) run at once,
  at most 16 are kept, and a finished one's result (in the server's memory, up
  to the inline caps) is dropped after `--job-ttl` (default 3600 s). No job
  outlives a clean shutdown: when stdin closes, every job is cancelled and its
  child killed and reaped, and the calls already asked for finish (each within
  `--timeout`) and answer, before the server exits. A server killed outright
  cannot do that; on Unix each child (of a call or a job) is started with
  `--exit-with-parent PID` and stops itself, from a thread of its own that
  looks twice a second, within about half a second of the server's death, even
  when the program is stuck inside one long operator. On Windows the flag is
  accepted and does nothing: an orphaned child runs on until its own time
  limit (`--timeout`, or `--job-timeout` for a job, less the margin), which
  for a job, by default, nearly an hour of CPU. A job's child is started with
  `--progress`, which prints `pscat: progress pages=N` to its stderr after each
  slice in which a page was finished; the server reads those lines for
  `render_status` and removes them from the stderr it returns. A render's
  `bands` argument (#843) runs one child on that many threads, capped by
  `--max-bands` (default 4, at most 64), so the most render threads at once is
  (`--max-jobs` + 4 calls) x `--max-bands`; the step and time limits apply to
  each band and the memory limit to all of them together. That budget leaves
  out each running band's fresh interpreter, canvas included, as a plain
  render's leaves out its own, so a banded render can hold up to `bands`
  canvases (each up to `--max-pixels` x 4 bytes) beyond it. Job ids are
  sequential, which is fine for one local client and not for a shared server:
  a hosted one (#689) would need unguessable ids.
- **Bad input gets a bounded, structured answer, and stdout stays clean.**
  Malformed JSON, invalid UTF-8, batches and non-object messages get JSON-RPC
  errors (-32700, -32600) and the session continues; an unknown tool is
  -32602; a bad argument (wrong type, out of range) is a tool error with
  `structuredContent.error.kind` `invalid_argument`. Only JSON-RPC is written
  to stdout: child output is captured through pipes and diagnostics go to
  stderr.
- **Protocol.** Only the revisions in the server's supported list (2025-11-25
  and 2025-06-18) are ever answered; see
  [the agents guide](docs/guides/agents.md#protocol).
- **Page size is bounded** because the server checks `width` and `height`
  (1..8000) and `dpi` (9..1200), and the CLI refuses a canvas over 8000 x 8000
  device pixels. Under that ceiling (64 million pixels, a canvas of 256 MB
  allocated before `--max-memory` counts) every tool that allocates a canvas
  shares one cap, `--max-pixels` (#711, default 40,000,000, at most
  64,000,000), and answers `output_too_large` with `limit_pixels`, `pixels`,
  `width_px` and `height_px`: `render_postscript` before the child starts (the
  page its arguments or the source's bounding box give), and again in the
  child for a page the program's `setpagedevice /PageSize` asks for (#909: the
  server passes `pscat --max-pixels`, the operator refuses a larger page with
  `configurationerror` before allocating it, and the server answers
  `output_too_large`), `handwrite`
  after the note's height is sized from its text and before it is drawn (the
  server passes `pscat handwrite --max-pixels`, and refuses a width over 8000
  pixels itself), `chalkboard_math` and `review_sheet` as above. An operator
  who raises `--max-pixels` should raise `--max-memory` with it.
- **`handwrite`'s options are validated before they reach PostScript.**
  `pscat handwrite` accepts only plain decimal numbers for the numeric
  options (and exactly three for `ink`), `plain` or `ruled` for `paper`, and
  escapes `text` as a PostScript string; the server checks types and ranges
  first and passes `text` after `--`, so it is always text.
- `handwrite` runs `pscat handwrite`, found next to the server like the other
  tools' `pscat` (the same file, so it cannot run a different binary), and needs
  no checkout, no `scripts/` directory, no shell, and no `PSCAT_ROOT`. It
  never starts a build. It does read the PostScript library through the
  resource resolver, so a `lib/` directory under `PSCAT_HOME` or in the
  server's working directory (both read roots), or named by `PSCAT_LIB` when
  that lies inside a root, is used in place of the copy compiled into `pscat`;
  those variables and that directory are trusted the same way they are for
  `render_postscript`.
- The server speaks only over stdin and stdout. It opens no port.

If you register `pscat-mcp` with an agent, assume the agent can read any file
inside its read roots (the working directory, which is often a whole project,
the pscat data directories, and each `--allow-read` directory) and receive the
contents, can write rendered images inside the output root, and can write
nothing else. Run it somewhere that is acceptable.

### Other tools

`scripts/*.sh` and `scripts/*.py` are developer tools. They run `pscat` and
other programs on your files and are not a security boundary. The website is
static pages plus the WebAssembly demo above, and has no server-side code.

## Reporting a limit that is missing

A missing limit from the lists above is a known gap, not a secret. If you want
one prioritised, say so on the issues linked here.
