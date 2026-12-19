## Level 3 resource categories and FontSetInit (issue #1740, 2026-12-04)

Eight `missing` rows of `tests/data/level3_features.txt` (#1280): the categories `IdiomSet`, `ControlLanguage`,
`OutputDevice`, `Localization`, `PDL`, `HWOptions`, `FontSet`, and the `FontSetInit` procedure set. All measured on
gs 10.07.1 (`resourcestatus`, `resourceforall`, `findresource`, `defineresource`, `/Category findresource`).

### What gs has

| category | `InstanceType` | instances in gs |
|---|---|---|
| `IdiomSet` | `dicttype` | 2: `PPI_CUtils`, `Pscript5Idiom` (Windows driver idiom sets, from `Resource/IdiomSet`) |
| `ControlLanguage`, `Localization`, `PDL`, `HWOptions` | `dicttype` | none |
| `OutputDevice` | `dicttype` | one per device the build has (354 here), each `<< /PageSize [...] >>`; `currentpagedevice /OutputDevice` is `/nullpage` |
| `FontSet` | none (a copy of `Generic`, `gs_cff.ps`) | none until a CFF is loaded |

Each is `true -1 0` to `/X /Category resourcestatus`, names itself in `/Category`, and gives `undefinedresource`
to `findresource` of an instance nobody defined. `FontSetInit` is a `ProcSet` instance (a dictionary of 14 entries:
`StartData`, `ReadData` and twelve CFF byte-reading helpers `card8 card16 card32 next next2 nextstring offset
offsetproc offsetprocs sid advance subfilefilter`).

### What pscat does

- **The seven categories are listed** (`BUILTIN_CATEGORIES`, now 29 of gs's 36), each with gs's `InstanceType`, and
  take `defineresource` (`typecheck` for a non-dictionary in the six `dicttype` ones; `FontSet` takes anything).
  All seven are **empty**: gs's 354 `OutputDevice` names are the devices of its build and pscat has no device to
  select (no `currentdevice`, no `OutputDevice` page-device key); gs's two `IdiomSet` instances are driver
  files, and pscat does not recognise idioms, so a set would do nothing. `bind` idiom recognition stays undone, as
  the issue allows.
- **`FontSetInit` is a `ProcSet` instance** (`src/ops/fontsetinit.rs`) with `StartData` and `ReadData`. They do
  not load a font set: pscat has no CFF reader (the CFF in `src/pdf_font.rs` is a writer; `ttf-parser`'s `cff`
  module is private) and no Type 2 charstring interpreter, and a `FontType 2` dictionary it cannot draw would
  show as the substitute face. So both read the bytes gs reads (`StartData`: exactly `nbytes` of `currentfile`,
  none for a length of 0 or less; `ReadData`: the file to its end) and stop with `invalidfont`. That keeps the
  scanner in step with the program (a font set in the program text is not run as PostScript), which is what a
  procedure set that `findresource` finds has to promise. A program that tests for the set before using it
  gets the same stop it would get without it, plus the bytes consumed.

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| a CFF font set through `StartData` or `ReadData` | defines each font (FontType 2, `findfont` finds it) and the `FontSet` instance (a dictionary name to font) | `invalidfont`; nothing defined |
| bytes that are not a CFF | `rangecheck` (`.parsecff`) | `invalidfont` (pscat does not look at them) |
| `StartData` with a length of 0 or less | reads nothing, `rangecheck` | reads nothing, `invalidfont` |
| dictionary stack after `StartData` / `ReadData` | both of its dictionaries ended on success | untouched |
| the other twelve procedures of `FontSetInit` | there (byte readers for its parser) | not there: nothing to use them |
| `OutputDevice` and `IdiomSet` instances | 354 and 2 | none |

### Pinned

`tests/resource_categories.rs` (pscat and gs run the same table): 15 new cases for the categories' status,
name, `InstanceType`, emptiness, `undefinedresource`, `defineresource` types, and `FontSetInit`'s members and
operand errors (`typecheck`, `stackunderflow`, `invalidaccess` for an output file). The listed-categories tests
count 29. `tests/fontsetinit.rs`: the consumed bytes against gs (a font set, then the text after it runs once; six
bytes of text a scanner would choke on), a length of 0 or less, end of file inside the length, operands and the
dictionary stack after the stop, `ReadData`'s drain, the step limit (4 MiB under a cap of 1000 stops inside the
call; mutation-checked: without the poll in `file::discard_input` both limit tests fail, and without the length
bound the three consumption tests fail), and the empty `OutputDevice`/`IdiomSet`.

`tests/data/level3_features.txt`: the eight rows are `present`; a new `omitted` row (`FontSet loading`) probes a real
CFF through `ReadData`, which gs loads and pscat stops with `invalidfont`.

### Sweep and the Level 3 flip

`scripts/corpus_sweep.sh` before and after: 35 of 42 (83%), nothing moved from the manifest; none of the 37 fetched
corpus files names `FontSetInit`, `IdiomSet`, `OutputDevice`, `ControlLanguage`, `HWOptions` or `Localization`.

The `FontSet loading` row is `omitted`, so it does not block the `languagelevel` 3 flip (`tests/level3_features.rs`
blocks only `missing` rows). That is a judgement for the owner: a program that tests
`/FontSetInit /ProcSet resourcestatus` and then loads a CFF set stops with `invalidfont` where it used to take its
fallback, and gs would load it. If CFF font sets count as Level 3, change the row to `missing` with the follow-up
issue number.

### Limits

A `currentfile` that is a filter fed by a procedure (#1697) can run dry part way: `StartData` first has its `nbytes` ready (`ops::file::ready`, as `readstring` does) before it takes any, so the retry after the procedure ran finds the same operands and the same bytes (Codex round 1: a 20000-byte payload in 1000-character chunks used to eat the text after it; pinned in `tests/fontsetinit.rs`, mutation-checked).

`file::discard_input` (the loop `flushfile` had, now shared) polls the clock and the step limit every 64 KiB and
once at the end, a step per KiB for a raw file; nothing is allocated. The operands are taken after their types are
checked, so a refused call leaves them (the ledger puts them back after the stop).

### Left

1. **CFF font sets** (the one proposed follow-up: a program that tests for `FontSetInit` and then loads a real CFF
   font set now stops with `invalidfont` where gs loads it): a CFF parser (header, INDEXes, Top/Private DICTs, charsets,
   encodings, FDArray for CID-keyed sets) and a Type 2 charstring interpreter wired to `show`, then
   `StartData`/`ReadData` define the fonts and the `FontSet` instance and `/FontSetInit` gets its helpers. Also opens
   `FontType 2` as a font type (`2 /FontType resourcestatus`, #1613) and OpenType CFF files (`OTTO`, `.otf`), which gs
   routes through the same loader.
2. Deviations, not follow-ups (see the table above): `IdiomSet` instances and `bind` idiom recognition (nothing uses
   them), and `OutputDevice` instances (pscat has no `setdevice`/`currentdevice`).
