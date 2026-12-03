## Resources: findresource and resourcestatus ignore local instances in global VM (issue #1636, 2026-12-02)

Follow-up of #1624, measured on gs 10.07.1 (`gs_res.ps`: `.GetInstance` reads `.Instances` alone when
`currentglobal` is true, `.LocalInstances` first otherwise).

- **`lookup_instance`** (`src/ops/level2.rs`) looks at the local table only in local VM mode: local, then
  global, then the built-in layer there; global, then the built-in layer in global VM mode. A key defined only
  in local VM is `undefinedresource` to `findresource` and false to `resourcestatus` after `true setglobal`,
  which makes the two agree with `resourceforall` (#1624). The operators that go through the same lookup follow:
  `findencoding` (`key /Encoding findresource`, #1272) and `findcolorrendering` (gs's is a PostScript
  procedure over `resourcestatus`, so it has the same rule; measured). The built-in layer (the listed
  categories, `StandardEncoding`, `ISOLatin1Encoding`, `DefaultColorRendering`) and a global instance stay
  visible in both modes. `Font` is unchanged (`FontDirectory`, not a table).
- **`check_instance_type`** keeps looking at both tables for the `Category` lookup. gs cannot make a category
  in local VM (`invalidaccess`: `Category`'s table is global), so a local category has no gs behaviour to follow;
  pscat allows one and still type-checks a global define into it. Pinned by a pscat-only test.

Tests: six cases added to the table in `tests/resource_categories.rs` (pscat and gs both run it), and
`a_local_category_still_checks_the_type_of_a_global_define`. Five of the six table cases fail on the previous lookup
(mutation-checked); "global VM still finds a global instance and the built-in layer" is a guard that passes on both.

### Left open: gs leaves local VM after a caught error

gs 10.07.1 sets the allocation mode back to local when `findresource` raises `undefinedresource` inside
`stopped` (`true setglobal { /x /ProcSet findresource } stopped pop currentglobal =` prints `false`), so a probe
that goes on after the error is in local VM. pscat leaves the mode as the program set it, as it does for every
error. The table's cases end with `false setglobal`, so the difference is not tested. Not changed here.
