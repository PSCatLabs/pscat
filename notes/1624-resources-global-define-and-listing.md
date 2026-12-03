## Resources: a global define replaces the local instance; resourceforall in global VM skips local ones (issue #1624, 2026-12-02)

Found by the Codex batch review of #1609, both against gs 10.07.1.

- **`defineresource` in global VM** removes the same key from the local table, as gs does (`true setglobal /k ...
  defineresource` after a local `/k` makes `findresource` give the global instance). Until now the stale local
  entry shadowed it. The removal goes through the save journal, so a `restore` made before the define brings the
  local instance back (probed: local `/k 1`, `save`, global `/k 2`, `restore` gives 1 in local VM and 2 in global VM);
  a local instance made inside that `save` goes with it. It is the mirror of the global `undefineresource`
  (#1602). A key is the same key as a string (`(s)` and `/s`). The journal's copy of the local table is charged
  and decided before the first write (`charge_slots` over `dict_snapshot_slots`), and only when there is a local
  entry to remove.
- **`resourceforall` in global VM** lists the global table and the built-in layer only (gs prints nothing for a
  local-only key); in local VM it lists both, as before.

Tests: eight cases added to the table in `tests/resource_categories.rs`, which pscat and gs both run, and two limits
tests in `tests/resource_categories_limits.rs` (the charge is mutation-checked).

### Deviation left open

Closed by #1636 (`notes/1636-resource-lookups-in-global-vm.md`): `findresource` and `resourcestatus` now
hide a local-only instance in global VM mode, as gs does and as `resourceforall` already did.
