## setscreen and setcolorscreen accept a halftone dictionary (issue #1623, 2026-12-02)

Found by the Codex batch review of #1599. `setscreen` and `setcolorscreen` raised `typecheck` for a halftone
dictionary where the procedure goes, so the PLRM 3 save/restore idiom `currentscreen setscreen` failed after any
`sethalftone` of a type other than 1 (`currentscreen` then gives `60.0 0.0 <dict>`).

What gs does (`gs_dps2.ps`, 10.07.1, probed), and what pscat now does:

- The top operand is looked at first. A dictionary there is installed as by `sethalftone`, and the other operands
  (two for `setscreen`, eleven for `setcolorscreen`) are ignored: `/x /y <type 3> setscreen` and a frequency under
  the 0.1 floor are fine. A dictionary anywhere else is still a `typecheck`.
- A type 1 dictionary (`1 eq`, so a real 1.0 as well) first gets the two numbers before it as `/Frequency` and
  `/Angle` (as given, an integer stays an integer; the dictionary's own two lose), and `/AccurateScreens` with the
  user parameter's value (`false` unless set). That is a write into the program's own dictionary, made before the
  dictionary is validated, so a refused dictionary stays written (gs: `/x /y <type 1> setscreen` leaves
  `/Frequency /x`). It goes through the save journal, so `restore` undoes it. `currenthalftone` is the very
  dictionary.
- Errors leave `freq angle dict` (twelve operands for `setcolorscreen`), also when a spot function fails or leaves
  the wrong number of results (exactly one, as `sethalftone`): `Run` now carries how many operands go with the
  dictionary when the screen is installed.

Limits: the journal's copy of the dictionary is charged (`charge_slots`) and the run asked of the memory cap before
the first write, so a limit refusal changes nothing.

### Deviations

| | gs | pscat |
|---|---|---|
| a dictionary with too few operands under it (`<dict> setscreen`) | installs it, eats what is there, `stackunderflow` | `stackunderflow`, operands and screen untouched |
| a spot function that pops past the dictionary and `stop`s | leaves two operands | leaves `freq angle dict` |
| `currentscreen` after a type 1 dictionary is installed | the dictionary as the third value | the spot function (the #1268 behaviour; the same for `sethalftone`) |
| a read-only dictionary | a copy is written and installed | dictionaries have no access model, so it is written in place |
