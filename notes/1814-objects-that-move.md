## Objects guide and skill: a section on objects that move (issue #1814, 2026-12-14)

Phase 0.1 of the NeWS-on-pscat roadmap (`docs/design/news-on-pscat.md`
section 8, parent epic #1813). Docs and skill text only; `lib/oop.ps` and
`examples/oop_psanim/` are untouched.

What landed:

- `docs/guides/objects.md`: a section "Objects that move" (before "What stays
  hazardous") with the actor pattern (`/step`, `/draw`, a cast as a list; one
  runnable example, then `cast.ps` and `desk.ps`), "Three ways a host treats
  state", "Names to keep out of your objects" and "A field that holds a
  procedure". Three new runnable blocks, two with `output` fences, all run on
  pscat under `--lint-strict` (`tests/skill_blocks.rs`) and on Ghostscript
  (10.07.1).
  The intro and "Where next" point at it.
- `plugin/skills/object-postscript/SKILL.md`: a short "Objects that move"
  section (one block) and two bullets in "Mistakes to avoid". The
  `.claude/skills/` copy is a symlink and the ChatGPT cloud ZIP ships the same
  file, so no other copy needed editing.

### Decisions

1. **The three ways follow the design note, not the issue's parenthetical.**
   The issue lists "fresh each frame, stateful in order, replayed from a seed".
   Section 1 of the design note has a pure movie, a stateful movie and the
   `/redraw` convention. The guide keeps the note's rows (the `/redraw`
   convention is "fresh each frame" for objects, since a call is rolled back)
   and adds the third item of the issue as a row: a host with no interpreter
   between calls (`psanim frame`, each `psanim mcp` call) replays the setup and
   every tick from zero, so `/step` must be deterministic (fixed `dt`, `srand`,
   no clock, nothing changed in `/draw`). The note's section 1 says this under
   gap 5 and design point 6.
2. **The `oop-reserve` text is one sentence per file with a comment marker**
   (`<!-- oop-reserve (#1815) ... -->`), away from "Names and checks", so #1815
   replaces it in one hunk.
3. **Nothing here was run in psanim.** The psanim facts (`step`/`scene`,
   `--read-root .`, the word list, `psanim api <word>`) are from the design
   note and the sketches' headers, which were checked with psanim 0.2.0 at
   `61a8413` on pscat 0.8.0; `psanim` is not installed on this machine.
4. **A procedure field has two traps, both found by running it.** A name
   bound with `def` to a procedure runs when named (`/p ... def p xcheck`
   runs `p`), so the example keeps the fetched procedure on the stack. And an
   action runs inside the method, so a `def` in it is a field `def`
   (`oop: undeclared field ... defined in a method of Button`): the example's
   action uses `store`.
5. **Agent review round 1 nitpicks taken:** `clone`, `new` and `init` are
   refused only as field names (a method named `/init` is the normal hook), and
   `store` needs the global to exist already; both are now stated that way.
