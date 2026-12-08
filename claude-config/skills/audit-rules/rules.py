#!/usr/bin/env python3
"""List a notes file's rules, and search a repo's session logs for signs of their incidents.

    rules.py list <notes.md>
    rules.py search <repo path> --since YYYY-MM-DD [--until YYYY-MM-DD] -e REGEX [-e REGEX ...]
                    [--exclude ID] [--role ROLES] [--max N] [--utc-offset H]

`list` prints one line per rule (a top-level bullet, or a paragraph under a heading): its line span, its bold
name or first words, and the incident tags it cites, `(project, MM-DD: ...` or `(project: ...`.

`search` reads every session of the repo and its worktrees (`~/.claude/projects/<repo path with / and . as ->*`,
subagents included) and prints, per pattern, the matching records after --since: local date and time, session and
agent, role (user, text, tool, result; --role keeps only those named) and a snippet. Patterns are
case-insensitive Python regexes; --exclude leaves out a session or agent, such as the audit's own. The rules
themselves are loaded into every session inside <system-reminder> blocks; those blocks are left out, or every
rule would match its own text. Results of reading the notes files still can match: skip those snippets when
reading.
"""
import argparse
import collections
import datetime
import glob
import json
import os
import re

TAG = re.compile(r"\(([a-z][\w-]*)(?:, (\d{1,2}-\d{2}(?: and \d{1,2}-\d{2})?))?: ")
REMINDER = re.compile(r"<system-reminder>.*?</system-reminder>", re.S)


def list_rules(path):
    lines = open(path).read().split("\n")
    rules, cur, heading = [], None, ""
    for n, line in enumerate(lines, 1):
        if line.startswith("#"):
            heading = line.lstrip("# ").strip()
            cur = None
            continue
        if line.startswith("- ") or (line and not line.startswith(" ") and cur is None):
            cur = {"start": n, "end": n, "text": line, "heading": heading}
            rules.append(cur)
        elif line.strip() and cur is not None:
            cur["end"] = n
            cur["text"] += " " + line.strip()
        elif not line.strip() and cur is not None and not cur["text"].startswith("- "):
            cur = None
    for r in rules:
        text = r["text"].removeprefix("- ")
        m = re.match(r"\*\*(.+?)\*\*", text)
        name = m.group(1) if m else " ".join(text.split()[:8])
        tags = ", ".join(f"{p} {d}".strip() for p, d in TAG.findall(text))
        print(f"{r['start']}-{r['end']}  [{r['heading']}]  {name}  {{{tags or 'no incident'}}}")


def texts(d):
    """Yield (role, text) from one log record."""
    t = d.get("type")
    if t not in ("user", "assistant") or d.get("isMeta"):
        return
    content = d.get("message", {}).get("content")
    if isinstance(content, str):
        yield ("user" if t == "user" else "text"), content
        return
    for c in content or []:
        kind = c.get("type")
        if kind == "text":
            yield ("user" if t == "user" else "text"), c["text"]
        elif kind == "tool_use":
            yield "tool", json.dumps(c.get("input"))
        elif kind == "tool_result":
            r = c.get("content")
            if isinstance(r, list):
                r = "\n".join(x.get("text", "") for x in r if isinstance(x, dict))
            yield "result", str(r or "")


def search(a):
    mangled = re.sub(r"[/.]", "-", os.path.abspath(a.repo))
    base = os.path.expanduser("~/.claude/projects/")
    files = []
    for d in glob.glob(base + glob.escape(mangled) + "*"):
        files += glob.glob(os.path.join(d, "*.jsonl")) + glob.glob(os.path.join(d, "*", "subagents", "*.jsonl"))
    pats = [re.compile(p, re.I) for p in a.e]
    hits = collections.defaultdict(list)
    for f in sorted(files):
        session = f.split("/subagents/")[0].rsplit("/", 1)[-1].removesuffix(".jsonl")
        agent = os.path.basename(f)[len("agent-") : -len(".jsonl")] if "/subagents/" in f else "lead"
        if any(x.startswith(e) for e in a.exclude for x in (session, agent)):
            continue
        for line in open(f, errors="replace"):
            try:
                d = json.loads(line)
            except json.JSONDecodeError:
                continue
            ts = d.get("timestamp")
            if not ts or ts[:10] < a.since or (a.until and ts[:10] > a.until):
                continue
            for role, text in texts(d):
                if a.role and role not in a.role.split(","):
                    continue
                text = REMINDER.sub("", text)
                for p in pats:
                    m = p.search(text)
                    if m:
                        hits[p.pattern].append((ts, session[:8], agent[:8], role, text, m.start()))
    shift = datetime.timedelta(hours=a.utc_offset)
    for p in a.e:
        found = sorted(hits[p])
        sessions = len({(h[1]) for h in found})
        print(f"== {p}: {len(found)} hits in {sessions} sessions")
        for ts, session, agent, role, text, at in found[: a.max]:
            t = datetime.datetime.fromisoformat(ts.replace("Z", "+00:00")) + shift
            snippet = " ".join(text[max(0, at - 150) : at + 250].split())
            print(f"  {t:%m-%d %H:%M} {session}/{agent} {role}: {snippet}")
        if len(found) > a.max:
            print(f"  ... {len(found) - a.max} more")


ap = argparse.ArgumentParser()
sub = ap.add_subparsers(dest="cmd", required=True)
sub.add_parser("list").add_argument("notes")
s = sub.add_parser("search")
s.add_argument("repo")
s.add_argument("--since", required=True)
s.add_argument("--until")
s.add_argument("-e", action="append", required=True)
s.add_argument("--exclude", action="append", default=[], help="a session or agent id (or its start)")
s.add_argument("--role", help="comma-separated: user, text, tool, result")
s.add_argument("--max", type=int, default=15)
s.add_argument("--utc-offset", type=int, default=1)
a = ap.parse_args()
if a.cmd == "list":
    list_rules(a.notes)
else:
    search(a)
