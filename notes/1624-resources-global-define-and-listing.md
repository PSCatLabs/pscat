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

gs also hides local instances from `findresource` and `resourcestatus` in global VM mode (`false setglobal /k ...
defineresource pop true setglobal /k /ProcSet findresource` is `undefinedresource`, `resourcestatus` gives
`false`). pscat's `lookup_instance` still looks at the local table in global mode, so there a local-only key is
listed by nothing but found by `findresource`. Left out of this fix (it feeds `check_instance_type` and every
resource lookup).
