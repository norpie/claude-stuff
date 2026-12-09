import json, glob, os
from collections import defaultdict
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("root = os.path")[0])  # prices/weigh
root = os.path.expanduser("~/.claude/projects")
runs = {}     # file -> info
calls = []    # (file, ts, model, pct, ctx, out_tokens, cw_pct, tools)
toolres = defaultdict(lambda: [0,0])  # tool -> [chars, count]
seen=set()
for path in glob.glob(root+"/**/*.jsonl", recursive=True):
    if os.path.getmtime(path) < datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    rel = os.path.relpath(path, root).split(os.sep)
    meta = {}
    if "subagents" in rel:
        try: meta = json.load(open(path[:-6]+".meta.json"))
        except Exception: pass
    runs[path] = {"proj":rel[0].replace("-home-norpie-repos-",""), "type":meta.get("agentType","MAIN" if "subagents" not in rel else "?"), "desc":meta.get("description",""), "finished":meta.get("finished")}
    names = {}
    for line in open(path, errors="replace"):
        try: r = json.loads(line)
        except Exception: continue
        ts = r.get("timestamp")
        if not ts or ts < START: continue
        m = r.get("message") or {}
        if r.get("type")=="assistant":
            tools=[]
            for p in m.get("content") or []:
                if isinstance(p,dict) and p.get("type")=="tool_use":
                    names[p["id"]]=p["name"]; tools.append(p["name"])
            u=m.get("usage"); mid=m.get("id")
            if not u or not mid or m.get("model","").startswith("<"): continue
            key=(mid,r.get("requestId"))
            if key in seen:
                if tools and calls and calls[-1][0]==path: calls[-1][7].extend(tools)
                continue
            seen.add(key)
            w=weigh(m["model"],u)
            ctx=u.get("input_tokens",0)+u.get("cache_read_input_tokens",0)+u.get("cache_creation_input_tokens",0)
            calls.append([path, ts, m["model"], w[0], ctx, u.get("output_tokens",0), w[3], tools])
        elif r.get("type")=="user" and isinstance(m.get("content"),list):
            for p in m["content"]:
                if isinstance(p,dict) and p.get("type")=="tool_result":
                    c=p.get("content"); n=len(c) if isinstance(c,str) else len(json.dumps(c))
                    t=names.get(p.get("tool_use_id"),"?"); toolres[t][0]+=n; toolres[t][1]+=1
json.dump({"runs":runs,"calls":calls,"toolres":toolres}, open("/tmp/usage-week/raw2.json","w"))
print(len(calls), round(sum(c[3] for c in calls),2))
