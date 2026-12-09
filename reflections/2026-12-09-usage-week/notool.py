import json, glob, os, re
from collections import Counter
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("AUTO =")[0])
root=os.path.expanduser("~/.claude/projects")
cost=Counter(); n=Counter(); ex=[]
for path in glob.glob(root+"/**/*.jsonl",recursive=True):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    who="subagent" if "/subagents/" in path else "lead"
    recs=[]
    for l in open(path,errors="replace"):
        try: recs.append(json.loads(l))
        except Exception: pass
    seen=set()
    for i,r in enumerate(recs):
        if r.get("type")!="assistant" or (r.get("timestamp") or "")<START: continue
        m=r.get("message") or {}; k=(m.get("id"),r.get("requestId")); u=m.get("usage")
        if k in seen or not u or m.get("model","").startswith("<"): continue
        seen.add(k)
        if u.get("output_tokens",0)>=200: continue
        same=[x for x in recs[i:i+6] if x.get("type")=="assistant" and (x.get("message") or {}).get("id")==m.get("id")]
        if any(p.get("type")=="tool_use" for x in same for p in x["message"].get("content") or [] if isinstance(p,dict)): continue
        nxt=next((x for x in recs[i+1:] if x.get("type")=="user"),None)
        s=json.dumps((nxt or {}).get("message",{}).get("content",""))[:400]
        if nxt is None: why="last call of the run"
        elif "task-notification" in s or "task_notification" in s: why="then woken by a background task"
        elif who=="lead" and not nxt.get("isMeta"): why="then the user (or a hook) spoke"
        else: why="other"; ex.append((who,s[:160])) if len(ex)<40 and who=="subagent" else None
        c=weigh(m["model"],u)[0]; cost[(who,why)]+=c; n[(who,why)]+=1
        if False:
            ex.append(" ".join(p.get("text","") for x in same for p in x["message"]["content"] if isinstance(p,dict) and p.get("type")=="text")[:120])
for k,v in cost.most_common(): print(f"  {k[0]:9} {k[1]:34} {n[k]:5} calls {v:5.2f}%")
print("examples:",*ex,sep="\n  ")
