import json, glob, os, statistics as st
from datetime import datetime, timezone
root=os.path.expanduser("~/.claude/projects")
res={}
for path in glob.glob(root+"/*/*/subagents/*.jsonl"):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    try: at=json.load(open(path[:-6]+".meta.json")).get("agentType","?")
    except Exception: continue
    if at not in("investigator","worker","coder"): continue
    out=0; seen=set(); first=None; ctx=0
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if r.get("type")!="assistant": continue
        m=r.get("message") or {}; u=m.get("usage") or {}
        k=(m.get("id"),r.get("requestId"))
        if k in seen or not u: continue
        seen.add(k)
        ctx=u.get("input_tokens",0)+u.get("cache_read_input_tokens",0)+u.get("cache_creation_input_tokens",0)
        if first is None: first=ctx
        if ctx>=150000: break
        out+=u.get("output_tokens",0)
    if ctx>=150000: res.setdefault(at,[]).append((first,out,ctx))
for at,v in res.items():
    print(at,len(v),"runs: first ctx median",st.median(x[0] for x in v)//1000,"k; output tokens before 150k median",st.median(x[1] for x in v)//1000,"k")
