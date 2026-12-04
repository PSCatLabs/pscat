# The pscat MCP server in full

Read this when the pscat MCP tools are connected and you need a job, a limit,
`bands`, `svg_text`, `gpu_preview`, or the registration command. Back to [SKILL.md](../SKILL.md).

`pscat-mcp` (installed beside `pscat`) serves ten tools over stdio:
`render_postscript` (source → PNG images inline, or SVG text, or a PDF
written to `out_path`; adds a `Lint:` block when the page looks wrong),
`eval_postscript` (what the program printed, or the error with the
offending command and line), `handwrite` (see
[handwriting-chalk.md](handwriting-chalk.md)), `chalkboard_math` (LaTeX → a
chalkboard PNG; same file), `review_sheet` (the review sheet in
[sheets.md](sheets.md), from inline programs: byte for byte what
`pscat sheet` writes) and `describe_art_capabilities`, plus render jobs for
anything slow.

## Asking `describe_art_capabilities` for less

With no arguments it returns every entry in full, over 300,000 characters, and a
client may truncate that. Ask for the part you need:

- `{"kind": "procedure", "brief": true}` (or `"source": "paintkit"`) lists names
  with one-line descriptions, a few tens of kilobytes at most;
- `{"names": ["pkwash", "pkpaper"]}` returns those entries in full, with every
  parameter, its unit and default, and the `load` line; names no entry has come
  back in `unmatched_names`;
- `kind` is one of `font`, `type3_face`, `palette`, `template`, `procedure`,
  `operator`, `dial`; `names` takes at most 256 names; `source` is a library file (`paintkit` or `lib/paintkit.ps`)
  or `systemdict` for native operators.

A narrowed answer adds `matched` and `total` and keeps the whole catalog's
`catalog_signature`. The same filters work on the command line, after
`--capabilities`: `--name`, `--kind`, `--source`, `--brief`.

## Time limits and render jobs

Each call has a time limit (60 s by default; whoever registers the server raises it with
`pscat-mcp --timeout SECS`, and the client's own tool timeout must allow it too). A render
that may take longer goes through **`start_render`** (same arguments as `render_postscript`,
returns a `job_id` at once), then **`render_status`** (`queued`, `running`, `done`, `failed`,
`cancelled`, with `pages_done`) until it is finished, then **`render_result`** (exactly what
`render_postscript` returns); **`cancel_render`** stops one. A job may run an hour by default
(`--job-timeout`), two at once (`--max-jobs`). Raise `--max-steps` (or `0`) too, or the step
limit stops a long render first.

## Bands

Both render tools take **`bands`** (1 to the server's `--max-bands`, default 4):
`pscat --bands N`, worth it only for a program that reads `/BandBBox` (see
[bands-profile.md](bands-profile.md)). PNG only; the `Lint:` block covers band 0 and the
stitched page, and a job's `pages_done` stays 0 until it ends. The step and time limits
apply to each band; the call's or job's wall-clock limit to the whole render.

## Provenance metadata

Files from both render tools, `handwrite`, `chalkboard_math` and `review_sheet` say `pscat X.Y.Z` (a PNG
`Software` text chunk and XMP packet, an SVG `<metadata>` element with the XMP packet and a comment, a PDF `/Producer`), with no timestamp or
user name. There is no per-call argument for more yet; to record a harness and a model (`--meta
Generator=... --meta Model=...`) render with the `pscat` command instead (a `pscat` older than the release that includes #1071
answers `unknown option: --meta`; drop the flags then).

## SVG text

Both render tools take **`svg_text: true`** (`pscat --svg-text`) with `format: "svg"`: text set in
Helvetica, Times or Courier (and their variants) is written as selectable, searchable SVG `<text>`
instead of one outline per glyph, a much smaller file (three short lines: about 52 KB as outlines).
Other fonts stay outlines, and the text then looks as the viewer's own font does, not pscat's.
Without it the SVG is unchanged. It is ignored for `png` and `pdf` (not an error); a non-boolean is
`invalid_argument`.

## GPU preview

Both render tools take **`gpu_preview: true`** (`pscat --gpu-preview`): compiled
`kernelimage` procedures run on the GPU in 32-bit floats, a fast approximate preview of a
heavy kernel piece (Mandelbulb: about 0.8 s against 8 s on an M4). Not the CPU's exact
pixels, so leave it off for the final render. A server whose `pscat` was built without the
`gpu` cargo feature refuses it with a `gpu_unavailable` error (the tool description says
which build you have). The call's limits still hold: the time and step limits are checked
before each GPU dispatch (65536 pixels) and stop the render with `limit_exceeded` and the
partial page, and a dispatch still running at the wall-clock limit is killed (`timeout`).
GPU loop trips are capped at 2^20 per pixel instead of counted as steps, so a runaway loop
that the CPU would stop with `limit_exceeded` gives a capped, often blank image on the GPU:
if a preview comes back blank or flat, render once without `gpu_preview`. A `Warnings:`
line names the GPU that ran, or says the kernel fell back to the CPU.

## Showing the render to the user

The PNG a render tool returns is for you, the model; the user usually cannot see
it (the `pscat` skill's "Show the result to the user" has the per-host details).
A render without `out_path` leaves no file anywhere, so the tool reply has no path
to hand over. Pass `out_path` on the render you mean to show: the reply then ends
with `wrote <absolute path>`, which is the PNG to send. `handwrite`,
`chalkboard_math`, `review_sheet`, and `render_result` for a job started with an
`out_path` do the same. The server's instructions and these tools' descriptions say so too.

## Reading your own files and libraries

Programs read files only in the server's working directory, the pscat data
directories (`$PSCAT_HOME` and the per-user one, whose `lib/` is on the `lib/`
search order) and each `--allow-read DIR`; the built-in `lib/` is always
available. `--allow-read` is a flag of the server's command line with no
environment variable, so another plugin's directory is not readable unless
whoever registered the server adds it; copy the files into the project instead.
`PSCAT_LIB` is read like any other path: outside these roots it is not found.

## Limits, `out_path` and registering

The interpreter stops a runaway program itself, with a `limit_exceeded` error whose
`limit` field says `steps`, `time` or `memory` (a render still returns the partial page);
`stopped` cannot catch it.

`out_path` must be inside the server's output root (the server's instructions name it;
`--out-root DIR`, which the plugin takes from `out-root = DIR` in
`~/.config/pscat/plugin.conf`), end in the output format's extension (`.png`, `.svg`,
`.pdf`) and not sit in a dot-directory such as `.git/`, and large inline images are
refused: lower `dpi` or pass `out_path`. A workspace outside the root: save there, then
`cp` the file; never decode an inline image.

Register it with `claude mcp add pscat -- pscat-mcp` (Claude Code) or
`codex mcp add pscat -- pscat-mcp` (Codex).
