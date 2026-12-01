## `languagelevel` and `version` are values (issues #1573, #1574, 2026-11-30)

The #1280 corpus sweep found that Illustrator prologs read `systemdict /languagelevel get 2 ge`
(typecheck: pscat's was an operator) and `version cvr` (syntax error: pscat's was `(0.7.1)`).

**What gs 10.07.1 does** (probed, not assumed):

| name | gs | type | writable |
|---|---|---|---|
| `languagelevel` | 3 | integer value in systemdict | - |
| `version` | `(3010)` | string value, `cvr` gives 3010.0 | read-only |
| `product` | `(GPL Ghostscript)` | string value | read-only |
| `revision` | 10071 | integer value | - |
| `serialnumber` | 42 | **operator** | - |

`-dLanguageLevel=2` changes none of them. pscat now matches that shape: `languagelevel`,
`product`, `version` and `revision` are values in systemdict (`src/ops/level2.rs`), and
`serialnumber` stays an operator. A consequence of values: `bind` no longer substitutes them, so a
bound procedure that keeps `version` as a local variable finds its local (the old guide paragraph
telling people to rename it is gone).

**Values.** `languagelevel` is `LANGUAGE_LEVEL`, still 2 (#1280 flips it to 3 when no `missing`
operator is left: one constant). `version` is derived from it: `(2017)` at level 2, `(3010)` at
level 3, so the two can never disagree. 2017 is the Level 2 convention the issue names (Adobe's
Level 2 interpreters report 2xxx, its Level 3 ones 3xxx); the prologs only test `2012 ge`-style
bounds and `3010.106`.

**pscat's own release** is `revision` (`major*10000 + minor*100 + patch`, unchanged) and
`pscat --version`. The pre-release tag (`-rc.4`) is no longer readable from PostScript; nothing in
`lib/`, `plugin/`, `web/`, `npm/`, `docs/` or the tests read `version` for it except
`tests/level2.rs`. MCP's `get_renderer_info` takes its `pscat_version` from `catalog::capabilities`
(`CARGO_PKG_VERSION`, in Rust), not from the PostScript `version`, so it does not change.

**Tests.** `tests/data/operator_cost_classes.txt` loses four rows (they are no longer operators);
`tests/plrm_operators.rs` probes with `known`, so the PLRM list is unchanged.

**Sweep.** No row reaches `pass`: see `notes/1280-corpus-sweep.md` ("After #1573 and #1574"). The
Tk logos draw the right shapes and differ only in colour (DeviceCMYK); the other three stop at the
next gap (`currenthalftone`, `currentscreen`: #1268).
