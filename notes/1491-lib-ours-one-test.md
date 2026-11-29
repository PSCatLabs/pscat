# 1491: one meaning of "ours" for `pscat lib install`, `list`, `remove`

Found in Codex round 1 on #1489 (#1356): `install` decided a package directory
was its own with `dest.join(".pscat-lib").is_file()`, which follows a link, so
a symlinked marker counted as ours for a replace while `list` (which reads the
marker with the checked opener) said "not made by pscat lib install".

Auditing the four places that decide it turned up more than the one link case:

| where | test before | disagreement |
|---|---|---|
| `install` (replace) | `is_file()` (follows links) | accepted a symlinked marker, and any text |
| `remove` | `symlink_metadata().is_file()` | accepted any text, any size |
| `list` | bounded read + install's text | the strict one |
| stage sweep | `is_real_file(MARKER)` | accepted any text; deleted the directory |

Now all four call `package_source(dir)` in `src/subcmd/lib_pkg.rs`: the marker
is opened with `open_regular` (no link in the last component, regular file on
the handle, `O_NONBLOCK`), read up to `MARKER_MAX_BYTES`, and must start with
the line install writes. `remove --force` is unchanged (an explicit owner
override of a real directory); a link or file named NAME is still never
removed.

Failure atomicity, found on the way (a refused operation changes nothing):

* the stale-stage sweep ran before the "not made by pscat lib install"
  refusal, so a refused install deleted other directories. It now runs after
  the swap succeeded;
* `lib/` (and `$PSCAT_HOME`) was created before the overlap refusal and left
  behind by any later failure. `missing_dirs` records what was missing and a
  failed install `remove_dir`s it again, innermost first, never recursively;
* `install` could write a marker longer than `MARKER_MAX_BYTES` (a very long
  Windows path), which no command would then read back. `marker_text` refuses
  that before anything is made. It cannot be hit on Unix (`PATH_MAX`), so it is
  pinned by a unit test with a synthetic path.

Tests (`tests/lib_pkg.rs`): `verdicts` runs list, install and remove against
the same setup and asserts the three agree and that a refusal leaves a
byte-for-byte snapshot of the install tree unchanged. States: genuine, empty,
prose, prefix only, not UTF-8, over the cap, a link to a file with the right
text (the issue), dangling link, link to a directory, `/dev/zero`, FIFO, a
directory named `.pscat-lib`, and a linked `lib/NAME`. Windows: a junction as
`lib/NAME` (no privilege needed) and a file-symlink marker (skipped without the
symlink privilege).

Not changed: `list` still omits a `lib/NAME` that is a link or a file (install
and remove name it and refuse).
