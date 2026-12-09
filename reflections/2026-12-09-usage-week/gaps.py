import json, glob, os, re
from collections import Counter, defaultdict
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("AUTO =")[0])
root=os.path.expanduser("~/.claude/projects")
def pt(s): return datetime.fromisoformat(s.replace("Z","+00:00"))
day=defaultdict(Counter); kinds=Counter(); kcost=Counter(); dur=Counter(); totday=Counter()
for path in glob.glob(root+"/**/subagents/*.jsonl",recursive=True):
    recs=[]
    for l in open(path,errors="replace"):
        try: recs.append(json.loads(l))
        except Exception: pass
    last=None; lastk=None; pending=None; seen=set()
    for r in recs:
        ts=r.get("timestamp")
        if not ts: continue
        m=r.get("message") or {}
        if r.get("type")=="assistant":
            k=(m.get("id"),r.get("requestId")); u=m.get("usage")
            for p in m.get("content") or []:
                if isinstance(p,dict) and p.get("type")=="tool_use": pending=(p["name"],str(p.get("input",{}).get("command",""))[:80],pt(ts))
            if k in seen or not u or m.get("model","").startswith("<"): continue
            seen.add(k); t=pt(ts); d=ts[:10]; w=weigh(m["model"],u); totday[d]+=w[0]
            if last and (t-last).total_seconds()>300:
                gap=(t-last).total_seconds()/60
                cw=w[3]
                day[d]["gaps"]+=1; day[d]["cost"]+=cw
                kind=lastk or "?"
                kinds[kind]+=1; kcost[kind]+=cw
                dur[kind]+=gap
            last=t; lastk=None
        elif r.get("type")=="user":
            c=m.get("content")
            if isinstance(c,list) and any(isinstance(p,dict) and p.get("type")=="tool_result" for p in c):
                if pending and last and (pt(ts)-last).total_seconds()>300:
                    lastk="tool ran >5 min: "+pending[0]+(": "+("build/test" if re.search("cargo|nix|nextest|make|gradle",pending[1]) else ("lock/wait" if re.search("lock|until|sleep",pending[1]) else "other")) if pending[0]=="Bash" else "")
                elif pending: lastk=lastk or None
            else:
                s=json.dumps(c)[:300]
                if last and (pt(ts)-last).total_seconds()>300 and lastk is None:
                    lastk="turn ended, woken by "+("task notice" if "NOTIFICATION" in s or "task-notification" in s else ("a message" if "sent a message" in s else "other"))
print("subagents, by day: gaps over 5 min, cache rewrite after them (% of week), and share of the day's subagent spend")
for d in sorted(day):
    if d<"2026-11-25": continue
    print(f"  {d} {day[d]['gaps']:4} gaps  {day[d]['cost']:5.2f}%  {100*day[d]['cost']/totday[d]:4.1f}% of {totday[d]:5.1f}")
print("by cause (gaps, rewrite % of week, mean gap minutes):")
for k,v in kcost.most_common(): print(f"  {k:40} {kinds[k]:5} {v:5.2f}  {dur[k]/kinds[k]:5.1f}")
