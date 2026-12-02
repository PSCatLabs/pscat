## The CLI reads its arguments as bytes (issue #1597, 2026-12-01)

`pscat` panicked on any command-line argument that was not UTF-8
(`env::args()`), a crash on realistic input: a Latin-1 file name on Linux, or
`pscat $'\xff'`. It now reads `args_os()`.

- **Flag CLI.** The input file, `--png`, `--svg`, `--pdf`, `--spool`,
  `--selftest`, `--selftest-list`, `--contact-sheet`, `--allow-write` and
  `--read-root` are `PathBuf`s end to end (the write and read roots, the PNG,
  SVG and PDF writers, and the numbered names of a multi-page run keep the
  bytes). `-` as a whole argument is stdin, compared as a string, so `-/` is
  still a file. `--bands` runs no longer refuse a root that is not UTF-8.
- **Text flags.** Every other flag's value (`-e`, `--define`, `--call`,
  `--dpi`, `--page`, `--sweep`, `--clock`, `--capabilities` filters,
  `--profile-json`'s path, ...) is text: a value that is not UTF-8 is a usage
  error naming the flag, status 2, and no panic. So is an option name that is
  not UTF-8. Older usage errors keep status 1.
- **`-e`.** A program given with `-e` is text (it is a string, not bytes), so
  `-e` with non-UTF-8 bytes is refused. A program that needs bytes is a file.
- **Subcommands, `fonts`, `mcp`.** They take text: the whole argument list is
  checked before the subcommand runs, and one that is not UTF-8 ends the run
  with status 2 and a message. `pscat handwrite|typewrite|photo-etch|chalk|sheet
  |lib FILE` therefore still cannot open a file whose name is not UTF-8 (the
  flag CLI can).
- **`currentfilename`.** The interpreter keeps a file name as text
  (`Interp::set_main_file_name(&str)`), so for a file whose name is not UTF-8
  it answers with replacement characters; the file itself is opened by its bytes.
- **Tests.** `tests/non_utf8_args.rs` (Unix): a non-UTF-8 file name that exists
  renders to PNG, SVG, PDF and a numbered page set; a non-UTF-8 flag value, a
  non-UTF-8 `--define` and every subcommand give status 2. APFS refuses such
  a file name, so the render test returns early on macOS (a failure on Linux,
  where it must run); the usage-error tests and `parse_args` unit tests need no
  such file and run everywhere.
