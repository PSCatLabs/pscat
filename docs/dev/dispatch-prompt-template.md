# The standard dispatch prompt (#1527)

What the dispatcher (`docs/dev/DISPATCH.md`) sends an issue agent. `main` is the development branch
(#1547): every PR branches from `origin/main` and targets `main`, which is what the work-issue skill
does unmodified. Copy the block below, fill the `<...>` blanks and send it as the whole message.
Everything the agent needs beyond it is in `.claude/skills/work-issue/` and `docs/dev/DISPATCH.md`.

## The prompt

```text
Work GitHub issue #<N> in the pscat repo (<main checkout path>, GitHub PSCatLabs/pscat) by following the
work-issue skill (.claude/skills/work-issue/SKILL.md) as written: branch from origin/main, open the PR
against main, run review_tier.py and codeowners_check.py with --base origin/main. Read docs/dev/DISPATCH.md,
SDLC.md, AGENTS.md and .claude/skills/work-issue/ (SKILL.md and references/, especially pitfalls.md and
finish.md) first, then the issue in full.

Lane: <the files this agent owns; nobody else edits them meanwhile>.
Expected tier: <agent | cross-family> <; owner decision: <the choice> (only for a real judgement call, never for CODEOWNERS paths alone)>.
<Include one of these lines if it applies:>
<Combined wave review: stop after green CI, the dispatcher runs Codex for the batch (pitfalls.md "Combined wave review").>
<Merge line, keep one: "You merge your own PR into main after review, per SDLC.md." (the default) | "Do not merge: stop at green CI.">

Hard rules: merge nothing unless the Merge line above says you may; never approve the `release`
environment, publish a release or send an announcement email (owner-only, SDLC.md "Who merges"); never
run `gh issue create` (propose follow-ups in the final report); work only in your own worktree; link its
target/ with scripts/worktree_target.sh (CLAUDE.md); never pkill by pattern.

Follow-ups: propose one only for a crash or panic, wrong output on realistic input, or a repeatable
slowdown above 2x. Put everything else in the feature's DEVIATIONS table or its notes file, not in the
backlog (docs/dev/DISPATCH.md "The issue-filing rule").

<If the change touches src/, paste the first-pass limits checklist below.>

Hand back (the work-issue skill's final report, plus): PR URL, head sha (and merge sha if merged),
review tier, evidence (what you ran and what it printed), proposed follow-ups.
```

## The first-pass limits checklist

Paste this into the prompt of any agent that edits `src/`. It is the same list as in
[`DISPATCH.md`](DISPATCH.md) (canonical) and [`work-issue/checklist.md`](work-issue/checklist.md) (the work-issue skill's repo-local checklist); the test
`scripts/test_codex_review_prompt.py` fails if the copies differ.

<!-- limits-checklist:start -->
1. Every allocation goes through the central allocation check (`Interp::check_alloc`) BEFORE it happens, never after the memory is taken.
2. Work is charged in proportion to its size (bytes copied or scanned, items visited: `charge_steps`, `charge_copy`, `charge_scan`), not a flat one step per call.
3. Every loop that can run long polls the clock and the step limit (`poll_limits`), including a loop inside one operator.
4. A final cumulative budget look comes before EVERY return of a limited operation: the successful return, each early return and each error return.
5. A refused or stopped call leaves its operands and the interpreter state unchanged (the operand ledger: take operands through `pop`, `pop_num` and `pop_int`; check before changing `ostack` directly; call `keep_operand_stack` where the code sets the stack by hand).
6. Each test of a limit sets one and asserts `steps_used()` is nonzero, so a charge that went missing fails the test.
7. Mutation-check each new charge: delete it, run its test, see the test fail, put it back.
8. A heap-peak test uses names and strings that are not already interned (a name is stored once: reuse one and the heap grows by nothing, so the test passes for the wrong reason).
9. The repro snippet from each review finding goes into a test (a `tests/*.rs` case or a `%%SelfTest` block) in the same commit as its fix.
<!-- limits-checklist:end -->

## Notes for the dispatcher

- Keep the message short: the skill carries the procedure, this carries only the blanks.
- Review prompts for Codex come from `scripts/codex_review_prompt.py`, which uses
  "correctness and robustness" wording. Do not write a review prompt by hand with words OpenAI's
  cybersecurity filter refuses (the script's header lists them).
- After an agent hands back, `scripts/pr_review_prep.sh`, `scripts/post_round.py` and
  `scripts/pr_merge.sh` do the review and merge steps ("Dispatcher scripts" in `DISPATCH.md`).
