import json, bisect
from collections import defaultdict
from datetime import datetime, timedelta
d = json.load(open("/tmp/usage-week/raw.json"))
calls, humans = d["calls"], d["humans"]
P = lambda s: datetime.fromisoformat(s.replace("Z","+00:00"))
allh = sorted(P(t) for v in humans.values() for t,k in v)
hs = {rs: sorted((P(t),k) for t,k in v) for rs,v in humans.items()}
W = timedelta(minutes=30)
goals = {}
for rs,lst in hs.items():
    for i,(t,k) in enumerate(lst):
        if k!="goal": continue
        end = datetime.max.replace(tzinfo=t.tzinfo); prev=t
        for t2,k2 in lst[i+1:]:
            if t2-prev >= timedelta(minutes=60): end=t2; break
            prev=t2
        goals.setdefault(rs,[]).append((t,end)); print("goal",rs[:8],t,end)
def mode(ts, rs):
    t = P(ts)
    lst = hs.get(rs, [])
    last = None
    for x in lst:
        if x[0] <= t: last = x
        else: break
    i = bisect.bisect_right(allh, t)
    present = i>0 and t-allh[i-1] <= W
    if present: return "attended", present
    for g0,g1 in goals.get(rs,[]):
        if g0 <= t < g1: return "goal", present
    return "unattended", present
agg = defaultdict(float); role = defaultdict(float); hour = defaultdict(float); ctxs = defaultdict(list); projm = defaultdict(float); calln=defaultdict(int)
for ts,rs,proj,at,model,pct,ctx,out,parts in calls:
    m,pres = mode(ts,rs)
    agg[m]+=pct; calln[m]+=1
    r = "lead" if at=="MAIN" else at
    role[(m,r)]+=pct
    projm[(m,proj.replace("-home-norpie-repos-",""))]+=pct
    ctxs[(m,"lead" if at=="MAIN" else "sub")].append(ctx)
    loc = P(ts)+timedelta(hours=1)
    hour[(loc.strftime("%m-%d"), loc.hour)]+=pct
tot=sum(agg.values())
print("MODE  pct  share calls"); [print(f"{k:11} {v:6.2f} {v/tot*100:5.1f}% {calln[k]}") for k,v in sorted(agg.items(),key=lambda x:-x[1])]
print("\nMODE x ROLE")
for (m,r),v in sorted(role.items(), key=lambda x:-x[1]):
    if v>0.2: print(f"{m:11} {r:20} {v:6.2f}")
print("\nMODE x PROJECT")
for (m,p),v in sorted(projm.items(), key=lambda x:-x[1]):
    if v>0.3: print(f"{m:11} {p:40} {v:6.2f}")
import statistics as st
print("\nmedian/mean context per call")
for k,v in sorted(ctxs.items()): print(k, len(v), int(st.median(v)), int(st.mean(v)))
json.dump({f"{a} {b:02d}":v for (a,b),v in sorted(hour.items())}, open("/tmp/usage-week/hour.json","w"))
print("\nUNATTENDED/GOAL spend by root session and local night")
by=defaultdict(float); rng={}
for ts,rs,proj,at,model,pct,ctx,out,parts in calls:
    m,_=mode(ts,rs)
    if m=="attended": continue
    loc=P(ts)+timedelta(hours=1)
    k=(m,proj.replace("-home-norpie-repos-",""),rs[:8],(loc-timedelta(hours=12)).strftime("%m-%d"))
    by[k]+=pct; a,b=rng.get(k,(loc,loc)); rng[k]=(min(a,loc),max(b,loc))
for k,v in sorted(by.items(),key=lambda x:-x[1]):
    if v>0.4: print(k, round(v,2), rng[k][0].strftime("%d %H:%M"), "->", rng[k][1].strftime("%d %H:%M"))
print("\nmodel share by mode")
mm=defaultdict(float)
for ts,rs,proj,at,model,pct,ctx,out,parts in calls: mm[(mode(ts,rs)[0],model)]+=pct
for k,v in sorted(mm.items(),key=lambda x:-x[1]):
    if v>0.2: print(k, round(v,2))
