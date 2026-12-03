#!/usr/bin/env python3
"""Prints a hub log as a timeline, one line per mod event.

  timeline.py LOG [--from HH:MM:SS] [--to HH:MM:SS] [--polls]

Poll and held lines are left out unless --polls is given.
"""

import json
import sys


def main(argv):
    path, start, end, polls = argv[0], "", "99", False
    i = 1
    while i < len(argv):
        if argv[i] == "--from":
            start = argv[i + 1]
        elif argv[i] == "--to":
            end = argv[i + 1]
        elif argv[i] == "--polls":
            polls = True
            i -= 1
        i += 2
    for line in open(path, encoding="utf-8"):
        d = json.loads(line)
        if not start <= d["hms"] <= end:
            continue
        b = d.get("body")
        if d.get("kind") == "held-end":
            if polls or d["path"].startswith("/check"):
                print(d["hms"], "held-end", d["transport"], d["path"], d["why"], d["held_s"])
            continue
        if d.get("path") == "/control":
            print(d["hms"], "control", json.dumps(b))
            continue
        if not isinstance(b, dict) or "kind" not in b:
            if polls or not d.get("path", "").startswith("/poll"):
                print(d["hms"], "request", d.get("transport"), d.get("path"), json.dumps(b)[:120])
            continue
        kind = b["kind"]
        if kind.startswith("poll") and not polls:
            continue
        if kind == "session.append":
            m = b["message"]
            extra = f"{m['type']}/{m.get('name')} {json.dumps(m['blocks'])[:110]} door={b['door']}"
        elif kind == "agent.list":
            extra = json.dumps([(a["id"], a["status"], a.get("type"), a.get("parentId")) for a in b["agents"]])
        else:
            skip = ("kind", "session", "mt", "agentId", "usage")
            extra = json.dumps({x: y for x, y in b.items() if x not in skip})[:200]
        print(d["hms"], f"{b['mt'] % 100000:05d}", kind, b.get("agentId", "-"), extra)


if __name__ == "__main__":
    main(sys.argv[1:])
