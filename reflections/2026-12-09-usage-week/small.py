import json, glob, os, re
from collections import Counter
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("AUTO =")[0])
root=os.path.expanduser("~/.claude/projects")
def kind(c):
    c=re.sub(r"^(\s*cd\s+\S+\s*(&&|;)\s*)+","",c.strip())
    if re.search(r"workflow-lock|flock|until |sleep|while ",c): return "wait/lock"
    if re.search(r"nextest|cargo test|pytest",c): return "tests"
    if re.search(r"cargo |nix |make\b|gradle",c): return "build/run"
    if c.startswith("git"): return "git "+(c.split()[1] if len(c.split())>1 else "")
    w=re.match(r"(\w[\w.-]*)",c); return w.group(1) if w else "?"
tot=0; small=Counter(); smallcost=Counter(); allc=0; ncalls=0; nsmall=0
runs_len=Counter(); bytype=Counter(); bytype_all=Counter()
for path in glob.glob(root+"/**/*.jsonl",recursive=True):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    at="lead"
    if "/subagents/" in path:
        try: at=json.load(open(path[:-6]+".meta.json")).get("agentType","?")
        except Exception: at="?"
    seen={}; order=[]
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if r.get("type")!="assistant" or (r.get("timestamp") or "")<START: continue
        m=r.get("message") or {}; k=(m.get("id"),r.get("requestId"))
        tools=[p for p in m.get("content") or [] if isinstance(p,dict) and p.get("type")=="tool_use"]
        if k in seen: seen[k][1].extend(tools); continue
        u=m.get("usage")
        if not u or m.get("model","").startswith("<"): continue
        seen[k]=[u,tools,m["model"]]; order.append(k)
    streak=0
    for k in order:
        u,tools,model=seen[k]; c=weigh(model,u)[0]; tot+=c; ncalls+=1; bytype_all[at]+=c
        if u.get("output_tokens",0)<200:
            nsmall+=1; bytype[at]+=c
            if len(tools)==1 and tools[0]["name"]=="Bash": lab="Bash: "+kind(tools[0]["input"].get("command",""))
            elif len(tools)==1: lab=tools[0]["name"]
            elif tools: lab="several tools"
            else: lab="no tool (text/end)"
            small[lab]+=1; smallcost[lab]+=c
            streak+=1
        else:
            if streak: runs_len[min(streak,10)]+=streak
            streak=0
    if streak: runs_len[min(streak,10)]+=streak
sc=sum(smallcost.values())
print(f"calls {ncalls}, under 200 output tokens {nsmall} ({100*nsmall/ncalls:.0f}%), cost {sc:.1f}% of {tot:.1f}% in logs")
print("small calls by what they did (calls, % of week):")
for k,v in smallcost.most_common(18): print(f"  {k:28} {small[k]:6} {v:5.2f}")
print("small-call cost by agent type:",{k:f"{v:.1f} of {bytype_all[k]:.1f}" for k,v in bytype.most_common(7)})
t=sum(runs_len.values()); print("small calls by length of the streak they sit in:",{k:f"{100*v/t:.0f}%" for k,v in sorted(runs_len.items())})
