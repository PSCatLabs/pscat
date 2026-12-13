## Object-oriented PostScript, phase 2d: the objects guide and the object-postscript skill (issue #1783, 2026-12-13)

The last slice of phase 2 (`docs/design/oop-postscript.md` section 10, item 4),
documenting `lib/oop.ps` as built by 2a, 2b and 2c (`notes/1780-oop-core.md`,
`notes/1781-oop-traits-protocols.md`, `notes/1782-oop-functional-aspect.md`).
No change to `lib/oop.ps` or the engine.

What landed:

- `docs/guides/objects.md`: classes and fields, messages, `self` and `super`,
  the errors, `oop-sender` and `oop-bound`, `/clone` and `/with`, traits and
  protocols, `/describe`, `oop-doc` and checked mode, `oop-advise` and
  `oop-trace`, the hazards of design section 7.8 as they stand now, the
  cost table and a table of the names. 18 runnable examples.
- `plugin/skills/object-postscript/SKILL.md` beside `functional-postscript`,
  and its `.claude/skills/object-postscript` symlink. Linked from the repo
  README, `docs/guides/README.md`, `docs/guides/agents.md`,
  `docs/guides/when-to-use-pscat.md`, `plugin/README.md` ("Five skills"),
  `site/llms.txt` and `docs/dev/HANDOFF.md`.
- `tests/skill_blocks.rs` runs the guide: every `postscript` block of
  `docs/guides/objects.md` runs on a bare install under `--lint-strict`, and a
  block followed directly by an `output` fence must print exactly that text.
  The skill's blocks were already covered by the existing skill test.

### Decisions

1. **Every example draws.** `--lint-strict` fails a block with no ink
   (`blank-page`), so each example paints something and a printing one also
   writes its lines on the page (`say`, `try`). That reads like pscat code, and
   the alternative, an `oop-` block that ends in a dummy rectangle, would teach
   the wrong habit.
2. **Output is checked, `/describe` is not.** `/describe` prints every message
   of `Object`, so a guide block that compared it would fail whenever `Object`
   gains one; the guide shows a trimmed excerpt in a `text` fence.
3. **Capability tags were already complete.** `lib/oop.ps` carries `% @kind`
   tags on all 20 public names (`classbegin`, `classend`, `send`, `self`,
   `super`, `Object` and the 14 `oop-` names); `pscat --capabilities` lists
   them, and nothing needed adding. Not touched: the library file.
4. **No cloud overlay for the skill.** The skill uses full GitHub URLs, no
   local-only wording and no hosted-server-only tool names, so the shared
   file ships unchanged in the `pscat-cloud` ZIP (`CORE_SKILLS` in
   `scripts/test_build_chatgpt_plugin.py` lists it, and the test checks it).
5. **Release status is stated.** `lib/oop.ps` is on `main` after v0.8.0
   (`git ls-tree v0.8.0 lib/oop.ps` is empty), and the plugin's pinned release
   is 0.7.1, so a plugin user without a newer pscat on PATH does not have it.
   Both the guide and the skill say so and name the `undefinedfilename` error.
   When the next release lands the two sentences should become "0.9.0 and
   later" (or whatever the number is).
6. **Section 7.8 is rewritten as it behaves now**: the operator list is fixed
   (388 names, the same on both interpreters), a removed field is put back and
   raises, `restore` raises a named error on pscat, the Ghostscript depth
   limits are 950/1000 plain, 850 checked and 840 traced. The caveats from the
   three notes are in the guide: the self-send rewrite does not see a `begin`
   in a nested procedure, a setter reached by a self send under a local
   dictionary writes into the dictionary, advice `def` is a field `def`,
   `clone` and `with` are reserved field names and `/clone` is shallow,
   checked mode and tracing skip compiled self sends, `oop-trace` needs
   `aspect.ps`, `fp-callback-stack-effect` applies to a sender, and a class
   cannot be defined under `true setglobal` on Ghostscript.
7. **`oop-sender` and `oop-bound` differ and the guide says so**: `oop-sender`
   takes only a selector name; `oop-bound` takes a name or a block (#1782).

### Not done

- `plugin-chatgpt/skills/pscat-chatgpt-setup/SKILL.md` still names the four
  older skills. It is a setup skill for the desktop ChatGPT plugin (a path
  under `plugin-chatgpt/` is cross-family for review); the list there is
  prose, not a count, and the new skill is installed with the others.
- No render in the guide, so it is not a visible change. The examples draw
  small diagrams; nothing is committed as an image.
- `examples/oop/` is not linked from the guide or the skill (#1788 retires it).
