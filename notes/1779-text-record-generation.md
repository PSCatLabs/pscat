## Text record: a generation counter (issue #1779, 2026-12-19)

psanim's `check` stores ranges of `Interp::shown_text()` that a motion moved. A
clear of the record it cannot see (a `grestore`/`restore` that puts back another
page device, through `sync_device` -> `install_device`) followed by enough text to
regrow the record past a stored range made it map the wrong strings.

**What shipped.** `Interp::shown_text_generation() -> u64`, a pure read beside
`shown_text_count`. The counter lives on `Gfx` (`shown_text_generation`), not in
the log, so turning recording off and on does not start it over. It is bumped in
`Gfx::clear_shown_text`, which every clear of the record goes through (`erase`,
the erase `showpage` arms, `install_device` and so every restore path,
`redraw`'s start, the host's `clear_shown_text`), and when
`set_text_recording(false)` drops the record. No restore-path code changed: the
bump rides on the clear `install_device` already made (relevant to the #1762
journalling merge).

**Semantics.** Equality only. A value is not repeated while the `Interp` lives,
but one logical clear can advance it by more than one (`redraw` clears twice),
and a clear of an empty record, or with recording off, bumps it too (a host that
stored a range is told conservatively). It is per `Interp`: a new one starts at
0. It does not change when text is added, or on a `restore` or `grestore` that
keeps the page device.

**Tests.** `tests/shown_text_generation_1779.rs`: each clear bumps it (erasepage,
setpagedevice, host clear, redraw, the erase after showpage, grestore, restore
and setgstate to another device, on a resizable and on a fixed page, recording
off); nothing bumps it where the record survives (adding text, same-device
restore, erasepage under nulldevice, a refused setpagedevice, reading).
Mutation-checked: deleting the bump in `clear_shown_text` fails 10 of them,
deleting the one in `set_text_recording` fails the toggle test.

**DEVIATIONS / deferred.** Not added to `--text-json`, the C interface or the
wasm module: psanim embeds the Rust API, and a JSON key would need the
memory-limit accounting of `shown_text_json_bytes` and a change to every
consumer's expected keys. A host that wants it there can ask.

**Limits checklist.** n.a.: no allocation, loop or charge (a `u64` add with
`wrapping_add`, as `paints` does).
