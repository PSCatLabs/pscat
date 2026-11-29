#!/usr/bin/env python3
"""Render and post a review-round comment on a PR and its issue (#1527).

    python3 scripts/post_round.py PR --round R --head SHA|current --findings FILE
            [--reviewer Codex|Agent|Fallback] [--confirmation] [--issue N]
            [--verbatim FILE] [--dry-run] [--pr-only | --issue-only]

The work-issue skill (references/codex-review.md) wants every review round on the issue as

    ## Codex review, round <R> (PR <URL>, reviewed head <sha>)
    <details>... the reviewer's output, verbatim ...</details>
    | # | Finding (Codex's words, with its [P#] tag) | Real defect? | Our response |

and the dispatcher posted that by hand on the PR and on each issue. This renders it from a
findings file and posts the same comment on both. The heading is what a resumed
`/work-issue <N>` greps for (`^## (Codex|Agent|Fallback) review, round`) and the `reviewed head`
is what it compares with the PR head, so pass the sha the reviewer actually saw: `--head SHA`.
`--head current` takes the PR's head now (only right when no fix has been pushed since the review).

The findings file is a Markdown table, one row per finding, with a header row naming its
columns (any order, extra columns ignored):

    | # | Severity | Finding | Real defect? | Decision |
    |---|---|---|---|---|
    | 1 | P1 | `foo` leaks the operand when `bar` fails | yes | Fixed in 1a2b3c4: ... |
    | 2 | P3 | wording of an error message | no | Not fixing: matches gs |

`Severity` (also `Tag`, `Priority`) becomes the `[P1]` tag in front of the finding; `Real defect?`
may be left out (the cell then says "see response"); `Decision` may be called `Our response`.
A `|` inside a cell is written `\\|`. A header and no rows means a clean pass: one "no findings"
row. A file that starts with `[` is read as JSON, a list of objects with the same keys
(number, severity, finding, real, decision).

The issue is read from `--issue`, else from the PR body's `Closes #N`, else from the branch
(`feature|fix/<N>-slug`). Exit status: 0 posted (or printed with --dry-run), 2 a usage or input error,
1 a post failed.
"""
import argparse
import json
import os
import re
import subprocess
import sys
import tempfile

ALIASES = {
    "number": ("#", "number", "no", "no.", "n", "id"),
    "severity": ("severity", "sev", "tag", "priority", "level"),
    "finding": ("finding", "findings", "issue", "problem"),
    "real": ("real", "real defect", "real defect?", "defect?", "real?"),
    "decision": ("decision", "response", "our response", "disposition"),
}
REVIEWERS = ("Codex", "Agent", "Fallback")
MAX_VERBATIM = 50000


def split_row(line):
    """Cells of one Markdown table row; `\\|` is a literal bar."""
    line = line.strip()
    if line.startswith("|"):
        line = line[1:]
    if line.endswith("|") and not line.endswith("\\|"):
        line = line[:-1]
    cells, cur, i = [], [], 0
    while i < len(line):
        if line[i] == "\\" and i + 1 < len(line) and line[i + 1] == "|":
            cur.append("|")
            i += 2
            continue
        if line[i] == "|":
            cells.append("".join(cur).strip())
            cur = []
        else:
            cur.append(line[i])
        i += 1
    cells.append("".join(cur).strip())
    return cells


def column_map(header):
    """{field: index} from a header row's cells; ValueError when finding or decision is missing."""
    names = [c.strip().lower() for c in header]
    out = {}
    for field, names_ok in ALIASES.items():
        for i, n in enumerate(names):
            if n in names_ok and i not in out.values():
                out[field] = i
                break
    for need in ("finding", "decision"):
        if need not in out:
            raise ValueError(f"the findings table has no '{need}' column (header: {' | '.join(header)})")
    return out


def parse_findings(text):
    """[{number, severity, finding, real, decision}] from a Markdown table or a JSON list."""
    text = text.strip()
    if text.startswith("["):
        data = json.loads(text)
        rows = []
        for i, d in enumerate(data, 1):
            if not isinstance(d, dict) or not d.get("finding") or not d.get("decision"):
                raise ValueError(f"JSON finding {i} needs 'finding' and 'decision'")
            rows.append({k: "" if d.get(k) is None else str(d[k])
                         for k in ("number", "severity", "finding", "real", "decision")})
        return rows
    table = [ln for ln in text.splitlines() if ln.strip().startswith("|")]
    if not table:
        raise ValueError("no Markdown table (a line starting with |) in the findings file")
    header = split_row(table[0])
    cols = column_map(header)
    rows = []
    for ln in table[1:]:
        cells = split_row(ln)
        if all(re.fullmatch(r":?-{2,}:?", c) or not c for c in cells):
            continue  # the |---|---| separator line
        if len(cells) != len(header):
            raise ValueError(f"a findings row has {len(cells)} cells but the header has {len(header)} "
                             f"(write a literal bar as \\|): {ln.strip()}")
        row = {}
        for field in ALIASES:
            i = cols.get(field)
            row[field] = cells[i] if i is not None and i < len(cells) else ""
        if not row["finding"] or not row["decision"]:
            raise ValueError(f"a findings row needs a finding and a decision: {ln.strip()}")
        rows.append(row)
    return rows


def cell(text):
    """Text safe inside a Markdown table cell."""
    return text.replace("\r", "").replace("\n", "<br>").replace("|", "\\|")


def render(rows, reviewer, round_no, confirmation, url, head, verbatim=""):
    """The comment body."""
    kind = f"round {round_no} confirmation" if confirmation else f"round {round_no}"
    out = [f"## {reviewer} review, {kind} (PR {url}, reviewed head {head})", ""]
    if len(verbatim) > MAX_VERBATIM:  # GitHub caps a comment at 65536 characters
        verbatim = verbatim[:MAX_VERBATIM] + "\n\n[output cut here to fit GitHub's comment size limit]"
    if verbatim.strip():
        out += ["<details><summary>" + reviewer + " output, verbatim</summary>", "",
                verbatim.strip(), "", "</details>", ""]
    out += [f"| # | Finding ({reviewer}'s words, with its [P#] tag) | Real defect? | Our response |",
            "|---|---|---|---|"]
    if not rows:
        out.append("| - | no findings | n/a | nothing to fix |")
    for i, r in enumerate(rows, 1):
        finding = r["finding"]
        sev = r["severity"].strip().strip("[]")
        if sev and not finding.lstrip().startswith("[P"):
            finding = f"[{sev}] {finding}"
        real = r["real"].strip() or "see response"
        out.append(f"| {cell(r['number'].strip() or str(i))} | {cell(finding)} | {cell(real)} | {cell(r['decision'])} |")
    out.append("")
    return "\n".join(out)


def run(cmd):
    return subprocess.run(cmd, capture_output=True, text=True)


def pr_info(pr, runner=run):
    """(url, head sha, head branch, body) of a PR."""
    r = runner(["gh", "pr", "view", str(pr), "--json", "url,headRefOid,headRefName,body"])
    if r.returncode != 0:
        raise RuntimeError(f"gh could not read PR {pr}: {r.stderr.strip()}")
    d = json.loads(r.stdout)
    return d["url"], d["headRefOid"], d["headRefName"], d.get("body") or ""


def issue_number(explicit, body, branch):
    if explicit:
        return explicit
    m = re.search(r"\b(?:closes|fixes|resolves)\s+#(\d+)", body, re.I)
    if m:
        return int(m.group(1))
    m = re.match(r"(?:feature|fix)/(\d+)-", branch)
    return int(m.group(1)) if m else None


def post(kind, number, body, runner=run):
    """Post `body` as a comment; returns the gh result."""
    with tempfile.NamedTemporaryFile("w", suffix=".md", prefix=f"post_round_{kind}_{number}_",
                                     encoding="utf-8", delete=False) as f:
        f.write(body)
    try:
        return runner(["gh", kind, "comment", str(number), "--body-file", f.name])
    finally:
        os.unlink(f.name)


def main(argv=None, runner=run, out=sys.stdout):
    ap = argparse.ArgumentParser(description="Render and post a review-round comment.")
    ap.add_argument("pr", type=int)
    ap.add_argument("--round", type=int, required=True, dest="round_no")
    ap.add_argument("--head", required=True, help="the sha the reviewer saw, or 'current'")
    ap.add_argument("--findings", required=True)
    ap.add_argument("--reviewer", choices=REVIEWERS, default="Codex")
    ap.add_argument("--confirmation", action="store_true")
    ap.add_argument("--issue", type=int)
    ap.add_argument("--verbatim", help="file with the reviewer's output, put in a <details> block")
    ap.add_argument("--dry-run", action="store_true")
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--pr-only", action="store_true")
    g.add_argument("--issue-only", action="store_true")
    try:
        a = ap.parse_args(argv)
    except SystemExit as e:
        return 2 if e.code else 0
    if a.round_no < 1:
        print("post_round: --round must be 1 or more", file=sys.stderr)
        return 2
    if a.head != "current" and not re.fullmatch(r"[0-9a-f]{7,40}", a.head):
        print("post_round: --head must be a hex sha (7-40 chars) or 'current'", file=sys.stderr)
        return 2
    try:
        with open(a.findings, encoding="utf-8") as f:
            rows = parse_findings(f.read())
        verbatim = ""
        if a.verbatim:
            with open(a.verbatim, encoding="utf-8") as f:
                verbatim = f.read()
        url, pr_head, branch, pr_body = pr_info(a.pr, runner)
    except (OSError, ValueError, RuntimeError, json.JSONDecodeError) as e:
        print(f"post_round: {e}", file=sys.stderr)
        return 2
    head = pr_head if a.head == "current" else a.head
    if len(head) < 40:  # the skill records the full sha: expand an abbreviation of the PR head
        if not pr_head.startswith(head):
            print(f"post_round: --head {head} is short and is not the PR head {pr_head[:7]}: pass the full sha",
                  file=sys.stderr)
            return 2
        head = pr_head
    n = issue_number(a.issue, pr_body, branch)
    body = render(rows, a.reviewer, a.round_no, a.confirmation, url, head, verbatim)
    targets = []
    if not a.issue_only:
        targets.append(("pr", a.pr))
    if not a.pr_only:
        if n is None:
            print("post_round: no issue number (use --issue N, or --pr-only)", file=sys.stderr)
            return 2
        targets.append(("issue", n))
    if a.head != "current" and head != pr_head:
        print(f"post_round: note: the PR head is now {pr_head[:7]}, the reviewed head is {head[:7]}", file=out)
    if a.dry_run:
        out.write(body + "\n")
        for kind, num in targets:
            print(f"DRY-RUN: gh {kind} comment {num} --body-file <the comment above>", file=out)
        return 0
    status = 0
    for kind, num in targets:
        r = post(kind, num, body, runner)
        if r.returncode != 0:
            print(f"post_round: posting on {kind} {num} failed: {r.stderr.strip()}", file=sys.stderr)
            status = 1
        else:
            print(f"posted on {kind} {num}", file=out)
    return status


if __name__ == "__main__":
    sys.exit(main())
