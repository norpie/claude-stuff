import json, glob, os, statistics as st
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("AUTO =")[0])
root=os.path.expanduser("~/.claude/projects")
T=150_000
def pt(s): return datetime.fromisoformat(s.replace("Z","+00:00"))
runs=[]
for path in glob.glob(root+"/*/*/subagents/*.jsonl"):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    try: at=json.load(open(path[:-6]+".meta.json")).get("agentType","?")
    except Exception: at="?"
    calls=[]; seen=set()
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if r.get("type")!="assistant": continue
        ts=r.get("timestamp")
        if not ts or ts<START: continue
        m=r.get("message") or {}; u=m.get("usage")
        tools=[p for p in m.get("content") or [] if isinstance(p,dict) and p.get("type")=="tool_use"]
        work=sum(1 for p in tools if p["name"] in("Edit","Write","NotebookEdit"))
        com=sum(1 for p in tools if p["name"]=="Bash" and "git commit" in str(p.get("input",{}).get("command","")))
        key=(m.get("id"),r.get("requestId"))
        if key in seen:
            if calls: calls[-1][3]+=work; calls[-1][4]+=com
            continue
        if not u or m.get("model","").startswith("<"): continue
        seen.add(key)
        ctx=u.get("input_tokens",0)+u.get("cache_read_input_tokens",0)+u.get("cache_creation_input_tokens",0)
        calls.append([pt(ts),ctx,weigh(m["model"],u)[0],work,com])
    if len(calls)<3: continue
    i=next((k for k,c in enumerate(calls) if c[1]>=T),None)
    t0=calls[0][0]
    r=dict(type=at,n=len(calls),cost=sum(c[2] for c in calls),first=calls[0][1],peak=max(c[1] for c in calls),
           dur=(calls[-1][0]-t0).total_seconds()/60,edits=sum(c[3] for c in calls),commits=sum(c[4] for c in calls))
    if i is not None:
        r.update(cross_calls=i,cross_min=(calls[i][0]-t0).total_seconds()/60,
                 cost_after=sum(c[2] for c in calls[i:]),edits_before=sum(c[3] for c in calls[:i]),
                 commits_before=sum(c[4] for c in calls[:i]))
    runs.append(r)
json.dump(runs,open("/tmp/usage-ctx/runs.json","w"),default=str)
tot=sum(r["cost"] for r in runs)
print(f"subagent runs {len(runs)}, cost {tot:.1f}% of week")
def q(v): 
    v=sorted(v); return f"median {st.median(v):.0f}, p25 {v[len(v)//4]:.0f}, p75 {v[3*len(v)//4]:.0f}" if v else "-"
print("first-call context:",q([r["first"]/1000 for r in runs]),"k")
for typ in sorted({r["type"] for r in runs}):
    rs=[r for r in runs if r["type"]==typ]; x=[r for r in rs if "cross_calls" in r]
    if not x: print(f"{typ:20} runs {len(rs):3}, none reach 150k"); continue
    c=sum(r["cost"] for r in rs); ca=sum(r["cost_after"] for r in x)
    e=sum(r["edits"] for r in x); eb=sum(r["edits_before"] for r in x)
    m=sum(r["commits"] for r in x); mb=sum(r["commits_before"] for r in x)
    print(f"{typ:20} runs {len(rs):3}, reach 150k {len(x):3}; to 150k: calls {q([r['cross_calls'] for r in x])}; minutes {q([r['cross_min'] for r in x])}; "
          f"cost after 150k {ca:.1f} of {c:.1f}%; edits before {eb}/{e}, commits before {mb}/{m}")
x=[r for r in runs if "cross_calls" in r]
print("\nall reaching 150k:",len(x),"of",len(runs),
      f"; cost after 150k {sum(r['cost_after'] for r in x):.1f}% of {tot:.1f}%")
print("minutes to 150k:",q([r["cross_min"] for r in x]), "| total run minutes:",q([r["dur"] for r in x]))
print("share of run time before 150k:",q([100*r["cross_min"]/r["dur"] for r in x if r["dur"]>0]),"%")
print("runs with no edit and no commit before 150k:",sum(1 for r in x if r["edits_before"]==0 and r["commits_before"]==0))
