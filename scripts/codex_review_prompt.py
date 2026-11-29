#!/usr/bin/env python3
"""Print the standard Codex review prompt for one PR (#1527).

    python3 scripts/codex_review_prompt.py PR --tier src|lib [--round N] [--prior FILE]
                    [--worktree DIR] [--binary FILE] [--gs FILE] [--scratch DIR]

The dispatcher used to write this prompt by hand for every PR. This fills in what is
the same each time: the head sha, the review worktree (`pr_review_prep.sh` makes
SCRATCH/rev-PR), the prebuilt head binary, the gs path, the repo's first-pass limits
checklist (read from docs/dev/DISPATCH.md, between its limits-checklist markers) and
spot-check counts taken from the diff. `--tier src` is for a PR that changes the Rust
interpreter, `--tier lib` for one that changes PostScript libraries. `--round 2`
with `--prior FILE` (the previous round's findings) asks the reviewer to re-run each
earlier repro and look only for new problems in what changed since.

GOTCHA, why the wording is what it is: OpenAI's cybersecurity content filter refused
a review prompt that used words like "adversarial", "hostile" or "bypass the limits"
for this repo's resource-limit checks, though the task was an ordinary code review. The
prompt therefore says "correctness and robustness" and describes limits as budgets.
BLOCKED_WORDS lists what to avoid; this script exits 2 rather than print a prompt that
contains one, and the checklist it copies is held to the same rule. If you edit the
prompt or the checklist, keep to that vocabulary. A diff that contains this file (it
has to name the words once, in this docstring and in BLOCKED_WORDS) may meet the same
filter if it is sent to Codex: review a change to this file with an agent reviewer.

Exit status: 0 prints the prompt, 2 a usage error, a missing input, or a blocked word.
"""
import argparse
import math
import os
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
DISPATCH = os.path.join(REPO, "docs", "dev", "DISPATCH.md")
CHECKLIST_START = "<!-- limits-checklist:start -->"
CHECKLIST_END = "<!-- limits-checklist:end -->"

# Words that tripped OpenAI's cybersecurity content filter (matched as lower-case
# substrings, so "bypassing" and "exploitable" count too).
BLOCKED_WORDS = (
    "adversarial", "hostile", "bypass", "exploit", "attack", "malicious",
    "jailbreak", "exfiltrat", "weaponi", "sandbox escape",
)


def blocked_in(text):
    """The blocked words that occur in text, in BLOCKED_WORDS order."""
    low = text.lower()
    return [w for w in BLOCKED_WORDS if w in low]


def extract_checklist(text):
    """The limits checklist between the two markers, markers excluded and stripped.

    Raises ValueError when the markers are missing or out of order."""
    try:
        a = text.index(CHECKLIST_START) + len(CHECKLIST_START)
        b = text.index(CHECKLIST_END, a)
    except ValueError:
        raise ValueError(f"no {CHECKLIST_START} ... {CHECKLIST_END} block") from None
    block = text[a:b].strip()
    if not block:
        raise ValueError("the limits checklist block is empty")
    return block


def run(cmd, cwd=None):
    """stdout of a command, or raise RuntimeError with its stderr."""
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if r.returncode != 0:
        raise RuntimeError(f"{' '.join(cmd)}: {r.stderr.strip() or 'exit ' + str(r.returncode)}")
    return r.stdout


def parse_worktrees(porcelain):
    """{branch ref: path} from `git worktree list --porcelain`."""
    out, path = {}, None
    for line in porcelain.splitlines():
        if line.startswith("worktree "):
            path = line[len("worktree "):]
        elif line.startswith("branch ") and path:
            out[line[len("branch "):]] = path
    return out


NEW_TEST = re.compile(r"^\+\s*#\[test\]|^\+\s*#\[tokio::test\]|^\+\s*%%SelfTest")
NEW_RUST_FN = re.compile(r"^\+\s*(?:pub(?:\([a-z]+\))?\s+)?(?:unsafe\s+)?fn\s+\w+")
NEW_PS_DEF = re.compile(r"^\+/[A-Za-z][\w.\-]*\s+(?:\{|\[|<<|\d|\()")


def diff_facts(numstat, patch):
    """Counts from `git diff --numstat` and `git diff -U0` text."""
    files = added = deleted = 0
    for line in numstat.splitlines():
        parts = line.split("\t")
        if len(parts) < 3:
            continue
        files += 1
        if parts[0].isdigit():
            added += int(parts[0])
        if parts[1].isdigit():
            deleted += int(parts[1])
    tests = rust_fns = ps_defs = 0
    for line in patch.splitlines():
        if line.startswith("+++"):
            continue
        tests += bool(NEW_TEST.match(line))
        rust_fns += bool(NEW_RUST_FN.match(line))
        ps_defs += bool(NEW_PS_DEF.match(line))
    return {"files": files, "added": added, "deleted": deleted, "tests": tests,
            "rust_fns": rust_fns, "ps_defs": ps_defs}


def spot_checks(facts, tier):
    """How many of the new items the reviewer should run by hand: the square root of the count,
    at least 3 and at most 12 (a big diff is not 12 times the work, but it is not 3 either)."""
    items = facts["rust_fns"] if tier == "src" else facts["ps_defs"]
    return min(12, max(3, math.ceil(math.sqrt(items))))


TIER_TEXT = {
    "src": (
        "This PR changes the Rust interpreter (`src/`). Weigh these most:\n"
        "- Operators and builtins: operand and result types, the order operands are checked in, the "
        "errors raised (`typecheck`, `rangecheck`, `stackunderflow`, `limitcheck`, `invalidaccess`), "
        "and that a failed call leaves the operand stack as it found it.\n"
        "- Interpreter state changed part way through a call: the graphics state stack, the "
        "dictionary stack, the execution stack, VM `save`/`restore` levels. Check every error "
        "path unwinds them, not only the success path.\n"
        "- The limits (step, time and memory budgets): the checklist below.\n"
        "- Anything in the diff that reads or writes caller-supplied lengths, indices or counts: "
        "overflow, off-by-one, empty and one-element inputs, strings with multi-byte content.\n"
        "- Behaviour you can settle by running Ghostscript: PostScript semantics questions are "
        "decided by a `gs` run, quoted in your finding."
    ),
    "lib": (
        "This PR changes PostScript libraries (`lib/*.ps`). Weigh these most:\n"
        "- Stack effects: each procedure leaves exactly what its comment says, on the success path "
        "and when a call inside it raises an error.\n"
        "- State: `gsave`/`grestore` balance, dictionaries pushed with `begin` and popped with "
        "`end` on every path, fonts and graphics state changed inside a loop.\n"
        "- Names that leak into or clobber `userdict` or another library's definitions.\n"
        "- Rendering that must stay identical: a refactor or a speed-up changes no pixel unless "
        "the PR says it does.\n"
        "- Library procedures run under the interpreter's limits: a loop with no bound, or one "
        "that grows a string or array without a cap, is a finding."
    ),
}


def build_prompt(f, tier, checklist, round_no=1, prior=""):
    """The prompt text for facts dict `f` (see gather())."""
    sc = spot_checks(f["diff"], tier)
    items = f["diff"]["rust_fns"] if tier == "src" else f["diff"]["ps_defs"]
    kind = "functions" if tier == "src" else "definitions"
    binary = (f"{f['binary']} (built from the head sha; run it as `{f['binary']} --headless -e '...'` "
              "or `--png out.png file.ps`: without one of those it opens a window)"
              if f["binary"] else "none was built: build one in the review worktree "
              "(`cargo build --release --bin pscat`) before you probe")
    gs = (f"{f['gs']} (Ghostscript, a correctness reference only; never time it)"
          if f["gs"] else "not installed: say so where a finding needs a gs comparison")
    lines = [
        f"Review pull request #{f['pr']} in the pscat repository for correctness and robustness. "
        "This is a read-only code review: do not edit, commit or push anything.",
        "",
        "## What to review",
        f"- PR: #{f['pr']} {f['title']}",
        f"- URL: {f['url']}",
        f"- Base: origin/{f['base']}",
        f"- Head: {f['head_sha']} (branch {f['head_ref']})",
        f"- Review worktree, detached at the head: {f['worktree']}",
        f"- Prebuilt head binary: {binary}",
        f"- gs: {gs}",
        f"- The change: `git diff origin/{f['base']}...{f['head_sha']}`, "
        f"{f['diff']['files']} files, +{f['diff']['added']} -{f['diff']['deleted']} lines, "
        f"{f['diff']['tests']} new tests.",
        "",
        "## Where to look",
        TIER_TEXT[tier],
        "",
        "## Checklist for code that spends a budget",
        "Check the diff against each item; a miss is a finding.",
        "",
        checklist,
        "",
        "## Spot checks",
        (f"The diff adds {items} new {kind}. Pick at least {sc} of them and run each against the "
         if items else f"The diff adds no new {kind}. Pick at least {sc} of the changed ones and run each against the ")
        + "prebuilt binary, through the operator or procedure that reaches it, with an ordinary input and with an "
        "edge input (empty, one element, largest allowed, a value just past a limit). Say which you ran and what "
        "they printed. A finding without a command that shows it is a guess: give the command.",
        "",
    ]
    if round_no > 1:
        lines += [
            f"## Round {round_no}",
            "This is a follow-up review. First re-run the repro from each earlier finding below "
            "against the new head and say, for each, fixed or still failing. Then review only "
            "what changed since the earlier head for new problems.",
            "",
            "Earlier findings:",
            prior.strip() or "(none supplied)",
            "",
        ]
    lines += [
        "## How to report",
        "- One finding per problem, tagged [P1] (wrong output, a crash, data loss), [P2] (a real "
        "defect with a narrow trigger) or [P3] (minor). Give file and line, the command that shows "
        "it, what you expected and what you got.",
        "- Do not report style, naming or formatting; `cargo fmt` and clippy cover them.",
        "- If you find nothing, say \"no findings\" and list what you ran.",
        "",
    ]
    return "\n".join(lines)


def fresh_binary(binary, worktree, head_sha, runner):
    """True when the worktree is at the PR head and the binary is newer than that commit: after an
    agent pushes a fix, an older build must not be offered as the head binary."""
    try:
        if runner(["git", "-C", worktree, "rev-parse", "HEAD"]).strip() != head_sha:
            return False
        commit_time = int(runner(["git", "-C", worktree, "log", "-1", "--format=%ct"]).strip())
        return os.path.getmtime(binary) >= commit_time
    except (RuntimeError, ValueError, OSError):
        return False


def gather(args, runner=run, which=shutil.which):
    """The facts the prompt needs: from gh and git unless a flag gives them."""
    j = runner(["gh", "pr", "view", str(args.pr), "--json",
                "title,url,baseRefName,headRefName,headRefOid",
                "--jq", '[.title,.url,.baseRefName,.headRefName,.headRefOid]|join("\\u001f")'])
    title, url, base, head_ref, head_sha = j.rstrip("\n").split("\x1f")
    scratch = args.scratch or os.environ.get("SCRATCH", "")
    worktree = args.worktree or (os.path.join(scratch, f"rev-{args.pr}") if scratch else "")
    if not worktree:
        raise ValueError("no review worktree: pass --worktree, or set SCRATCH (pr_review_prep.sh makes SCRATCH/rev-PR)")
    binary = args.binary
    if binary is None:  # found, not given: it must be at the head and fresh
        issue_wt = parse_worktrees(runner(["git", "worktree", "list", "--porcelain"], cwd=REPO)).get(
            f"refs/heads/{head_ref}")
        cand = os.path.join(issue_wt, "target", "release", "pscat") if issue_wt else ""
        binary = cand if cand and os.access(cand, os.X_OK) and fresh_binary(cand, issue_wt, head_sha, runner) else ""
    gs = args.gs if args.gs is not None else (which("gs") or "")
    rng = f"origin/{base}...{head_sha}"
    numstat = runner(["git", "diff", "--numstat", rng], cwd=REPO)
    patch = runner(["git", "diff", "-U0", rng], cwd=REPO)
    return {"pr": args.pr, "title": title, "url": url, "base": base, "head_ref": head_ref,
            "head_sha": head_sha, "worktree": worktree, "binary": binary, "gs": gs,
            "diff": diff_facts(numstat, patch)}


def main(argv=None, runner=run, which=shutil.which, out=sys.stdout, dispatch=DISPATCH):
    ap = argparse.ArgumentParser(description="Print the standard Codex review prompt for a PR.")
    ap.add_argument("pr", type=int)
    ap.add_argument("--tier", choices=("src", "lib"), required=True)
    ap.add_argument("--round", type=int, default=1, dest="round_no")
    ap.add_argument("--prior", help="file with the previous round's findings (round 2 and later)")
    ap.add_argument("--worktree")
    ap.add_argument("--binary", help="prebuilt head binary; '' for none (default: the issue worktree's)")
    ap.add_argument("--gs", help="gs path; '' for none (default: gs on PATH)")
    ap.add_argument("--scratch")
    try:
        args = ap.parse_args(argv)
    except SystemExit as e:
        return 2 if e.code else 0
    if args.round_no < 1:
        print("codex_review_prompt: --round must be 1 or more", file=sys.stderr)
        return 2
    try:
        with open(dispatch, encoding="utf-8") as fh:
            checklist = extract_checklist(fh.read())
        prior = ""
        if args.prior:
            with open(args.prior, encoding="utf-8") as fh:
                prior = fh.read()
        facts = gather(args, runner, which)
    except (OSError, ValueError, RuntimeError) as e:
        print(f"codex_review_prompt: {e}", file=sys.stderr)
        return 2
    prompt = build_prompt(facts, args.tier, checklist, args.round_no, prior)
    hits = blocked_in(prompt)
    if hits:
        print("codex_review_prompt: the prompt contains words OpenAI's content filter has refused "
              f"({', '.join(hits)}); reword the source (the PR title, the checklist or --prior) and run again",
              file=sys.stderr)
        return 2
    out.write(prompt)
    return 0


if __name__ == "__main__":
    sys.exit(main())
