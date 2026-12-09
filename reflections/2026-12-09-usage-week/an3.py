import json, statistics as st
from collections import defaultdict
from datetime import datetime
d=json.load(open("raw2.json")); runs,calls,tr=d["runs"],d["calls"],d["toolres"]
P=lambda s: datetime.fromisoformat(s.replace("Z","+00:00"))
T=sum(c[3] for c in calls)
# 1. per run
R=defaultdict(lambda:{"pct":0,"n":0,"t0":None,"t1":None,"maxctx":0})
for f,ts,m,p,cx,o,cw,tools in calls:
    r=R[f]; r["pct"]+=p; r["n"]+=1; r["t0"]=r["t0"] or ts; r["t1"]=ts; r["maxctx"]=max(r["maxctx"],cx); r["model"]=m
sub=[(v["pct"],f) for f,v in R.items() if runs[f]["type"]!="MAIN"]
sub.sort(reverse=True)
ps=[p for p,_ in sub]
print(f"1. subagent runs {len(sub)}: median {st.median(ps):.3f}%, top10 = {sum(ps[:10]):.1f}%, top20 = {sum(ps[:20]):.1f}% of {T:.1f}")
for p,f in sub[:15]:
    r=R[f]; i=runs[f]; h=(P(r['t1'])-P(r['t0'])).total_seconds()/3600
    print(f"   {p:5.2f}% {i['type']:18} {r['model'][7:]:12} {h:5.1f}h {r['n']:5} calls maxctx {r['maxctx']//1000}k  {i['proj'][:16]:16} {i['desc'][:55]}")
bytype=defaultdict(list)
for p,f in sub: bytype[(runs[f]["type"],R[f]["model"][7:])].append(p)
for k,v in sorted(bytype.items(),key=lambda kv:-sum(kv[1])):
    if sum(v)>1: print(f"   {k[0]}/{k[1]} n={len(v)} total {sum(v):.1f} med {st.median(v):.2f} mean {st.mean(v):.2f}")
# 2. cache rewrites after gaps
bf=defaultdict(list)
for c in calls: bf[c[0]].append(c)
gapcw=0; gapn=0; cwall=sum(c[6] for c in calls); gaps=defaultdict(float)
for f,lst in bf.items():
    lst.sort(key=lambda c:c[1])
    for a,b in zip(lst,lst[1:]):
        g=(P(b[1])-P(a[1])).total_seconds()
        if g>300 and b[6]>0:
            gapcw+=b[6]; gapn+=1
            gaps["5-15m" if g<900 else "15-60m" if g<3600 else ">1h"]+=b[6]
print(f"\n2. cache writes total {cwall:.1f}%; after a >5 min idle gap in the same agent: {gapcw:.1f}% over {gapn} calls; by gap: "+", ".join(f"{k} {v:.1f}" for k,v in gaps.items()))
# 3. context bands
bands=defaultdict(lambda:[0,0])
for c in calls:
    cx=c[4]; b="<50k" if cx<50e3 else "50-100k" if cx<1e5 else "100-150k" if cx<1.5e5 else "150-200k" if cx<2e5 else "200-300k" if cx<3e5 else ">300k"
    bands[b][0]+=c[3]; bands[b][1]+=1
print("\n3. spend by context size at the call: "+", ".join(f"{b} {bands[b][0]:.1f}% ({bands[b][1]} calls, {bands[b][0]/bands[b][1]*1000:.2f}‰/call)" for b in ["<50k","50-100k","100-150k","150-200k","200-300k",">300k"] if b in bands))
# 4. small-output calls (polling, waiting, one tool step)
for lim in (50,200):
    s=sum(c[3] for c in calls if c[5]<lim); n=sum(1 for c in calls if c[5]<lim)
    print(f"4. calls with <{lim} output tokens: {n} ({n/len(calls)*100:.0f}%), {s:.1f}% of week")
tc=defaultdict(float)
for c in calls:
    if c[5]<200:
        for t in set(c[7]) or {"(no tool)"}: tc[t]+=c[3]/max(1,len(set(c[7])))
print("   by tool called: "+str([(k,round(v,1)) for k,v in sorted(tc.items(),key=lambda kv:-kv[1])[:8]]))
# 5. tool results into context
tot=sum(v[0] for v in tr.values())
print("\n5. tool-result text into context (chars, share, mean per result): "+str([(k,round(v[0]/1e6),round(v[0]/tot*100),v[0]//v[1]) for k,v in sorted(tr.items(),key=lambda kv:-kv[1][0])[:8]]))
