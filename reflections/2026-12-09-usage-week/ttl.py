import json, glob, os
from collections import Counter
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("AUTO =")[0])
root=os.path.expanduser("~/.claude/projects")
def pt(s): return datetime.fromisoformat(s.replace("Z","+00:00"))
W=Counter(); G=Counter(); runs_pay=Counter(); runs=Counter(); save=Counter()
for path in glob.glob(root+"/**/subagents/*.jsonl",recursive=True):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    try: at=json.load(open(path[:-6]+".meta.json")).get("agentType","?")
    except Exception: continue
    last=None; seen=set(); w=g=0
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if r.get("type")!="assistant" or (r.get("timestamp") or "")<START: continue
        m=r.get("message") or {}; k=(m.get("id"),r.get("requestId")); u=m.get("usage")
        if k in seen or not u or m.get("model","").startswith("<"): continue
        seen.add(k); t=pt(r["timestamp"]); cw=weigh(m["model"],u)[3]; w+=cw
        if last and 300<(t-last).total_seconds()<3600: g+=cw
        last=t
    W[at]+=w; G[at]+=g; runs[at]+=1
    if w and g/w>0.375: runs_pay[at]+=1; save[at]+=1.25*w-(2*(w-g)/1.25*1.25*0+2*(w-g)/1.25)  # placeholder
for at in sorted(W,key=lambda a:-W[a]):
    if W[at]<0.05: continue
    # cost in 'write units': 5m = W ; 1h ~ (W-G)*2/1.25 (+ small reads)
    one_h=(W[at]-G[at])*2/1.25
    print(f"{at:18} runs {runs[at]:3}  writes {W[at]:5.2f}%  after-gap rewrites {G[at]:4.2f}% ({100*G[at]/W[at]:4.1f}%)  at 1h: {one_h:5.2f}%  runs where 1h pays {runs_pay[at]}")
