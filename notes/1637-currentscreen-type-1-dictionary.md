## currentscreen gives the type 1 halftone dictionary, and the setscreen edge cases (issue #1637, 2026-12-03)

Follow-up of #1623 (PR #1631). Probed on gs 10.07.1; the sources are `gs_dps2.ps` (`.fixcurrenthalftonescreen`,
`.fixsethalftonescreen`, the `setscreen` and `setcolorscreen` wrappers) and `sethalftone`, a PostScript procedure there.

### currentscreen and currentcolorscreen after sethalftone

For a halftone a program installed with `sethalftone`, gs does not keep a screen. It reads the dictionary when asked:

- `/HalftoneType` is looked up (missing: `undefined`) and compared with `1 eq`, so a real 1.0 passes. Then
  `currentscreen` is `/Frequency /Angle <dictionary>`, the values as they are now (any type; a key removed since is
  `undefined`, and nothing is pushed). Any other type gives `60.0 0.0 <dictionary>`.
- `currentcolorscreen` is that triple four times.
- The dictionary is the program's own, so `currentscreen setscreen` reinstalls it: `currenthalftone` is still `eq` to it
  and extra keys (`/HalftoneName`) are kept. Before, the third value was the spot function and the idiom installed a
  fresh dictionary.

`setscreen` and `setcolorscreen` with a procedure are unchanged: the numbers and the procedure as given.
The #1268 notes and the comment on `sethalftone_type_1_reads_back_the_very_dictionary` said the spot function; both
are corrected (the `Halftone` no longer carries four screens for a `sethalftone`).

### A dictionary with too few operands under it

`setscreen` and `setcolorscreen` look at the top operand first. For a dictionary:

- A type 1 dictionary needs the two numbers under it before anything else (gs `5 index`): with fewer than two it is a
  `stackunderflow` and nothing changes (not the stack, not the dictionary). That is the same for `setcolorscreen`.
- Any other dictionary is validated first (its own `rangecheck`, `typecheck` or `undefined`, the operands left as they
  were, even with none under it), installed, and then gs takes what is on the stack and fails when it runs out: the
  screen is in force, the stack is empty and the error is `stackunderflow`. A type 1 dictionary with two to ten operands
  under it for `setcolorscreen` does the same after it has written `/Frequency` and `/Angle`.

`Run` carries how many operands there were to take and says so when it finishes (`Step::Done(_, short)`).

### A spot function that goes below its own operands

gs runs `sethalftone` as PostScript, so a spot function finds more under x and y than the dictionary: the saved VM mode
(`currentglobal`: `false`, or `true` after `true setglobal`) above the dictionary, and for the dictionary forms of `setscreen` and `setcolorscreen` the dictionary again
(`count` after two pops is 6 for `8 9 1 2 <dict> sethalftone`, 7 for `setscreen`, 16 for a `setcolorscreen` with 13
operands). pscat now pushes the same operands (one or two, charged with the run), so a function that counts or pops past
its own sees the same stack. On an error or a `stop` the stack is cut back to its depth with the dictionary on it if the
function left it deeper, and left as it is if the function ate its way below that (the dictionary is not put back; the
#1623 code put it back, and gave `freq angle dict` where gs gives what was under). `{pop pop pop pop stop}` on
`8 9 1 2 <dict> sethalftone` leaves `8 9 1 2`, five pops `8 9 1`; for `setscreen` the same one pop later.

The result check is the gs order, probed with the `sethalftone` and `setscreen` forms: the top must be a number
(`typecheck`) in range (`rangecheck`); then more than one result is a `typecheck`, and a function that took what is
under its operands and left a number is a `stackunderflow` that empties the stack (`{pop pop pop 0.5}`). So
`{pop pop pop 1.5}` and `{pop pop 0 1.5}` are `rangecheck`s, as in gs (both were `typecheck`s).

### Limits

No loop or charge is new. The two operands pushed for a spot function are asked of the memory cap with the run (in the
first ask of `set_screen_dict` too, so a refusal never leaves `/Frequency` and `/Angle` written) before anything is
pushed, and taken off again if the frame cannot be pushed (`execstackoverflow`).

### Deviations

None found for the cases above: `tests/screens.rs`'s gs comparison pins them all. A `/TransferFunction` is still not
called (#1268), and gs's own state under a transfer function's operands is not copied.

