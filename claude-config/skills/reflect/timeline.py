#!/usr/bin/env python3
"""Summarize a Claude Code session and its subagents for a workflow reflection.

    timeline.py <session.jsonl> <out dir> [--utc-offset H]

Writes <out dir>/timeline.txt (user turns, the lead's text, Agent/SendMessage/TaskStop/Monitor calls,
summaries marking compactions) and prints per-agent stats: API turns, output tokens, cache reads, tool counts,
time span, and each agent's last report.
"""
import collections
import datetime
import glob
import json
import os
import sys

args = sys.argv[1:]
offset = 1
if "--utc-offset" in args:
    i = args.index("--utc-offset")
    offset = int(args[i + 1])
    del args[i : i + 2]
session, out = args
os.makedirs(out, exist_ok=True)


def local(ts):
    t = datetime.datetime.fromisoformat(ts.replace("Z", "+00:00")) + datetime.timedelta(hours=offset)
    return t.strftime("%H:%M")


def records(path):
    for line in open(path):
        try:
            yield json.loads(line)
        except json.JSONDecodeError:
            continue


def stats(path):
    seen, tools = set(), collections.Counter()
    turns = output = cache = 0
    first = last = report = None
    for d in records(path):
        ts = d.get("timestamp")
        if ts:
            first = first or ts
            last = ts
        if d.get("type") != "assistant":
            continue
        m = d["message"]
        for c in m.get("content", []):
            if c.get("type") == "tool_use":
                tools[c["name"]] += 1
            elif c.get("type") == "text" and c["text"].strip():
                report = c["text"]
        if m.get("id") in seen:
            continue
        seen.add(m.get("id"))
        u = m.get("usage", {})
        turns += 1
        output += u.get("output_tokens", 0)
        cache += u.get("cache_read_input_tokens", 0)
    span = f"{local(first)}-{local(last)}" if first else "?"
    return turns, output, cache, tools, span, report or ""


compactions = 0
with open(os.path.join(out, "timeline.txt"), "w") as f:
    for d in records(session):
        ts = d.get("timestamp")
        if not ts:
            continue
        t = local(ts)
        if d["type"] == "user":
            c = d["message"]["content"]
            texts = [c] if isinstance(c, str) else [x["text"] for x in c if x.get("type") == "text"]
            for x in texts:
                if "continued from a previous conversation" in x:
                    compactions += 1
                    print(f"[{t}] COMPACTION", file=f)
                elif "<task-notification>" in x:
                    print(f"[{t}] NOTIFICATION", file=f)
                else:
                    print(f"\n[{t}] USER: {x[:1500]}", file=f)
        elif d["type"] == "assistant":
            for c in d["message"].get("content", []):
                if c.get("type") == "text" and c["text"].strip():
                    print(f"[{t}] A: {c['text'][:700]}", file=f)
                elif c.get("type") == "tool_use" and c["name"] in (
                    "Agent", "SendMessage", "TaskStop", "AskUserQuestion", "Monitor"):
                    print(f"[{t}] TOOL {c['name']}: {json.dumps(c['input'])[:1200]}", file=f)

turns, output, cache, tools, span, _ = stats(session)
print(f"lead  {span}  turns {turns}  output {output}  cache reads {cache}  compactions {compactions}")
print(f"      tools {dict(tools.most_common(8))}")
sub = os.path.join(os.path.splitext(session)[0], "subagents")
for path in sorted(glob.glob(os.path.join(sub, "*.jsonl"))):
    meta_path = path[: -len(".jsonl")] + ".meta.json"
    meta = json.load(open(meta_path)) if os.path.exists(meta_path) else {}
    turns, output, cache, tools, span, report = stats(path)
    print(f"\n== {meta.get('description', '?')}  [{meta.get('agentType', '?')}, {meta.get('model', '?')}]"
          f"  {span}  turns {turns}  output {output}  cache reads {cache}")
    print(f"   tools {dict(tools.most_common(6))}")
    print("   last report: " + report[:1200].replace("\n", "\n   "))
