## The Category resource category and resourceforall (issues #1602 and #1218, 2026-12-01)

The Illustrator 10 and CS6 prologs stopped at `/Generic /Category findresource` (`undefinedresource`).
`Category` is the resource category that lists the categories, so it also needed `resourceforall`
(the same prolog lists a category with `(*) { pop stop } 128 string /Category resourceforall`), which
was #1218's first item. `src/ops/level2.rs` has all of it; the reference is Ghostscript 10.07.1, run
for run in `tests/resource_categories.rs` (50 cases in one table, run by pscat and by `gs`, and the tests beside it).

**What it does.**

- **`Category` instances are the categories' implementation dictionaries** (PLRM 3.9.2): `/Category`
  (the name), `/InstanceType` where gs has one (`dicttype`, `arraytype`, `integertype`; `Generic` has
  none) and the five procedures `DefineResource`, `UndefineResource`, `FindResource`, `ResourceStatus`,
  `ResourceForAll`. gs's dictionaries also carry sixteen internal `.`-names and a map machinery; those
  are not modelled. The procedures are operators that read the category from the dictionary they run
  in (the PLRM has `findresource` `begin` it) and call the real operator, so
  `/Generic /Category findresource begin /K 5 /Generic defineresource pop /K FindResource end` is `5`,
  as in gs.
- **`defineresource` into `Category`** makes a category: a copy of `Generic`'s dictionary is what the
  Adobe prologs define (`[/CSA /Gradient /Procedure] { /Generic /Category findresource dup length dict
  copy /Category defineresource pop } forall`, and `CIDFont` with an `/InstanceType` put on the copy).
  The dictionary is stamped with its name (`/Category /CSA`), as gs shows. The new category then takes
  instances, is found by `resourcestatus` and listed by `resourceforall`.
- **`InstanceType` is enforced** by `defineresource` from the category's own dictionary: `typecheck` for
  a non-dictionary `Form`, `ProcSet`, `Pattern` or `Category`, a non-array `Encoding` or `ColorSpace`, a
  non-integer `ShadingType` or `FunctionType` (all pinned against gs). `Form`'s check (#1271) is now this
  one. A category with no `InstanceType` (`Generic`, a copy of it) takes anything.
- **A built-in layer** (`builtin_instances`) sits behind the program's own definitions: the 20 listed
  categories in `Category`, `DefaultColorRendering` in `ColorRendering` (#1269), and `StandardEncoding` and `ISOLatin1Encoding` in `Encoding` (the very arrays
  of systemdict: `findresource` is `eq` to them). `undefineresource` removes only the program's own, so
  `/Font /Category undefineresource` leaves `Font` there, as in gs.
- **`resourceforall`** (`template proc scratch category resourceforall`) is built on `filenameforall`'s
  pattern: it snapshots the matching keys, then runs `forall` over
  `{ scratch copy proc exec }`, so `exit` and `stop` work and a key longer than `scratch` is `rangecheck`.
  The template is `filenameforall`'s (`*`, `?`, `\`). A name or string key is passed as a substring of
  `scratch`; any other key (an integer key of a `Form`, say) is passed as it is, only for the template
  `*` (gs's behaviour, probed for `*`, `?` and literal templates). Keys come sorted (gs's order is a
  hash order the PLRM leaves open). `Font` lists `FontDirectory` and `font::catalog_entries()` (the names
  `findfont` loads without a stand-in: the standard 35, catalog faces, installed pack faces and their
  aliases), and `tests/font_packs.rs` checks that every name it lists answers `true` to `resourcestatus`.
- **Two instance tables, as gs's `.LocalInstances` and `.Instances`.** A `defineresource` or
  `undefineresource` made after `true setglobal` goes to a global table that `restore` does not roll back;
  one made in local VM goes to the local table, which is journaled as before. `findresource`,
  `resourcestatus` and `resourceforall` read local, then global, then the built-in layer in local VM, and global then the built-in layer in global VM (#1624, #1636). Pinned against gs:
  a global category, instance and undefine survive `restore`; a global write after a local one in the same
  category survives it too (one save, and two); and a local `undefineresource` leaves a global instance.
  pscat has one VM (`ops/vm.rs`), so the `setglobal` flag decides which table; nothing else about VM is modelled.

**The categories pscat lists: 20 of gs's 36.** A category is listed when pscat has the object family it
names, or is the mechanism (`Category`, `Generic`): `Category Generic Font Encoding Form FormType Pattern
PatternType ProcSet ColorSpace ColorSpaceFamily ColorRendering ColorRenderingType Halftone HalftoneType ShadingType FunctionType ImageType
FontType Filter`. The 16 left out belong to machinery pscat does not have: composite fonts (`CIDFont CMap
CIDMap CIDDecoding SubstCID FMapType Decoding`, #1272) and the device and environment categories (`OutputDevice IODevice Emulator
PDL ControlLanguage HWOptions Localization IdiomSet FontSet`). Listing `CIDFont` or `CMap` would send the
Adobe prolog down its native CID path (`/CMap /Category resourcestatus`, line 5060) for a machinery pscat
cannot serve. Left out, the prolog defines `CIDFont` itself (line 5638, which the cases above run) and
takes its own `ct_Category` fallback; its `ct_UseNativeCapability?` is `systemdict /composefont known`,
false here until #1272. A program that needs one defines it.

### Deviations from gs

| | gs 10.07.1 | pscat |
|---|---|---|
| a category not in `Category` (`/x 1 /Nope defineresource`, `findresource`, `resourcestatus`, `resourceforall`) | `undefined` | accepted, as before (`tests/level2.rs` uses `/Cat` and `/MyCategory`); the name is not added to `Category`. A follow-up can make it strict |
| `findresource` of a missing instance of `Category` | `undefined` (its `FindResource`) | `undefinedresource`, the PLRM's error, as for every other category |
| instance dictionaries | read-only, global, with the map machinery (15 to 20 keys) | writable (pscat models no dictionary access, #1189), 6 to 7 keys |
| an overridden `FindResource` etc. in a copy | `findresource` calls it | not called: the operators are native and do not dispatch through the dictionary |
| `undefineresource` of a category | as for any instance (the current VM's table) | the same; its instances stay stored, unreachable until it is defined again |
| a string key with bytes above 127 (`<e9>`) | kept as bytes: lists as one byte, `<e9>*` matches | pscat's dictionaries key a string by its text, lossy above 127 (every dictionary: `<< <e9> 1 <e8> 2 >> length` is 1), so it lists as U+FFFD (3 bytes) and two such keys are one |
| `resourceforall` operand types | checked as it iterates (a category with nothing in it never looks) | checked first, as `filenameforall` |
| keys of any kind | order by hash | strings sorted, other keys after them in definition order |
| a dictionary made and filled under a `save` in global VM (a category's dictionary, a global `Form`) | kept whole across `restore` | the table keeps the entry, but `restore` reverts the dictionary's contents to what they were when it first changed: pscat has one VM and journals every write to a dictionary made after the `save` (#1146). A dictionary made before the `save`, or a program that never `restore`s, is unaffected |
| `defineresource` into `Category` in local VM | `invalidaccess` | accepted (the Adobe idiom sets global VM first, which works in both); such a local category is hidden from `findresource` and `resourcestatus` in global VM like any local instance, but still type-checks a global define (`notes/1636-resource-lookups-in-global-vm.md`) |
| a key too long for `scratch` | the stack keeps the key as a name after the `rangecheck` | the key as a string |
| a template ending in a lone `\` | matches everything | matches nothing, as `filenameforall` does |
| a face `findfont` has loaded | status 1 with the file size | `0 -1` (#1218's item 3, unchanged and low value) |
| the `*Type` categories (`FormType`, `HalftoneType`, `ColorRenderingType`, ...) | listed, with integer instances (`1 /FormType resourcestatus` is true; `ColorRenderingType` lists 1 and 101) | listed, with no instances: `1 /HalftoneType resourcestatus` is `false` |
| `/sRGB /ColorSpace`, the encodings and CMaps gs ships | instances | none: the built-in layer holds only the two encodings of #1218 |

### Sweep

Pass rate before and after, gs 10.07.1 (`scripts/corpus_sweep.sh`): **28 of 42 (67%) before and after** (33 of 49,
67%, with round 2's seven; main at #1269 and #1575). The four Illustrator files do not pass yet. Before #1269
landed each stopped `undefined` at `currentblackgeneration` (`ds` reads it and `currentundercolorremoval`), as the
issue expected; with #1269 merged they run past it and stop at `undefined SubFileDecode` (#1603:
`currentfile exch 0 exch /SubFileDecode filter`), which I had predicted by stubbing #1269's four operators in a
scratch copy.

### Limits checklist

1. `check_alloc` before allocation: the template copy is `charge_copy`d before it is made; the snapshot of
   a dictionary's entries is `charge_slots`d (which asks the cap for the copy first); each key's text is
   `check_alloc`ed before it is copied into the set; the result list is `check_alloc`ed before its strings
   are made. `font::catalog_entries()` reads the install's fonts and can only be charged after it returns
   (its size is the install's, not the program's: about 4 ms a call on a checkout with its catalog and
   packs); that is the one allocation not asked first.
2. Work is charged by size: eight steps an entry of the snapshot (`poll_limits(8)`, whatever its key; keys are sorted once, not set-inserted; its slots,
   two an entry, are asked of the cap by `charge_slots`), one step per name examined plus the
   template times the name over 8192 (a run of `*`s backtracks), a step per KiB of template.
3. The matching loop calls `poll_limits` for every name, and the matcher itself every million steps
   (`filenames::glob_match_polled`).
4. The final look is `poll_limits(0)` before the loop is set up.
5. Every refusal comes before a change: the operands are taken through `pop`, the ledger puts them back
   (`a_refused_resourceforall_leaves_its_operands`, and the memory test's four operands).
6. `tests/resource_categories_limits.rs` sets a limit in each test and asserts `steps_used()`.
7. Mutation checks, run: deleting `charge_slots` fails `the_charge_is_for_the_instances_not_the_loop`;
   deleting the per-name `poll_limits` fails `a_long_template_is_charged_by_the_entry` and
   `listing_fonts_is_charged_a_step_per_name`; deleting the template `charge_copy` fails
   `a_huge_template_is_charged_before_it_is_copied`; making the match's own poll a no-op fails
   `one_long_match_cannot_outrun_the_time_limit` (3.4 s of CPU for a 50 ms limit; the blank-context review found
   it). Two are not separately observable and are said so:
   the last `check_alloc` of the key list (the loop's `poll_limits` looks at the heap just before it, and
   the snapshot's `charge_slots` before that) and the final `poll_limits(0)`.
8. `tests/resource_categories_memory.rs` (one test, the tracking allocator) uses integer keys, which
   intern nothing.
9. `tests/operator_cost_conformance.rs` found the template copy (`S@3`, 6 ms a call for 16 MiB) in the
   first run; `resourceforall` is `linear` in `operator_cost_classes.txt`, except a 16 MiB name as the category
   (`N@0`), converted uncharged as in `findresource` and its siblings (an `exempt (known gap)` row, about 8 ms a call).

### Not done, proposed

- Strict categories: `undefined` for a category not in `Category` (gs, PLRM), once `tests/level2.rs`'s
  ad hoc categories are declared. A behaviour change, so a ticket of its own.
- #1218's item 3 (status 1 and the size for a loaded face) and gs's built-in instances for `ColorSpace`
  (`sRGB`, `DefaultGray`, ...), `Filter`, `ProcSet` and the others.
- The 16 categories left out, with their machinery (#1272 composite fonts, the device categories).
