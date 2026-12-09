exec(open("an.py").read().split('agg = defaultdict')[0])
import statistics as st
NIGHTS = {("5de599e2","12-02"),("d1f8c437","12-06"),("d1f8c437","12-07"),("d1f8c437","12-08")}
def cls(ts,rs,proj):
    m,_=mode(ts,rs)
    if m=="attended": return "day: user at keyboard"
    loc=P(ts)+timedelta(hours=1); n=(loc-timedelta(hours=12)).strftime("%m-%d")
    if "tandem" in proj and (rs[:8],n) in NIGHTS: return "night: tandem run"
    return "away: other unattended"
def rolecat(at):
    if at=="MAIN": return "lead"
    if at in("worker","coder","chore"): return "build"
    if at.startswith("investigator"): return "investigate"
    if at.startswith("strategist") or at in ("surveyor",): return "plan/survey"
    return "other sub"
C=defaultdict(lambda: defaultdict(float)); K=defaultdict(lambda:[0,0,0,0]); hrs=defaultdict(set); ctx=defaultdict(list); M=defaultdict(lambda: defaultdict(float))
for ts,rs,proj,at,model,pct,cx,out,parts in calls:
    c=cls(ts,rs,proj); r=rolecat(at)
    C[c][r]+=pct; C[c]["TOTAL"]+=pct
    for i in range(4): K[(c,r=="lead")][i]+=parts[i]
    hrs[c].add(ts[:13]); ctx[(c,r=="lead")].append(cx)
    M[c][model.replace("claude-","")]+=pct
for c in C:
    t=C[c]["TOTAL"]; h=len(hrs[c])
    print(f"\n## {c}: {t:.1f}% of week over {h} active hours = {t/h:.2f}%/h")
    print("  roles:", ", ".join(f"{r} {v:.1f} ({v/t*100:.0f}%)" for r,v in sorted(C[c].items(),key=lambda x:-x[1]) if r!="TOTAL"))
    print("  models:", ", ".join(f"{r} {v/t*100:.0f}%" for r,v in sorted(M[c].items(),key=lambda x:-x[1]) if v/t>0.01))
    for lead in (True,False):
        k=K[(c,lead)]; s=sum(k) or 1; cl=ctx[(c,lead)]
        print(f"  {'lead' if lead else 'subs'}: calls {len(cl)}, median ctx {int(st.median(cl))//1000}k; cost split input {k[0]/s*100:.0f}% output {k[1]/s*100:.0f}% cache-write {k[2]/s*100:.0f}% cache-read {k[3]/s*100:.0f}%")
# per human prompt: lead's own cost until the next prompt, attended only
print("\n## interactive turns (lead only, until next prompt or 60 min)")
leadcalls=defaultdict(list)
for ts,rs,proj,at,model,pct,cx,out,parts in calls:
    if at=="MAIN": leadcalls[rs].append((P(ts),pct,cx))
turns=[]
for rs,lst in hs.items():
    pts=[t for t,k in lst if k in("prompt","goal")]
    lc=sorted(leadcalls.get(rs,[]))
    for i,t in enumerate(pts):
        end=min(pts[i+1] if i+1<len(pts) else t+timedelta(hours=1), t+timedelta(minutes=60))
        sel=[(p,cx) for tt,p,cx in lc if t<=tt<end]
        if sel: turns.append((sum(p for p,_ in sel), len(sel), sel[0][1]))
cs=sorted(x[0] for x in turns)
print(f"  prompts {len(turns)}, total {sum(cs):.1f}%, median {st.median(cs):.3f}%, mean {st.mean(cs):.3f}%, p90 {cs[int(.9*len(cs))]:.3f}%, max {cs[-1]:.2f}%")
print(f"  median lead calls per prompt {st.median([x[1] for x in turns])}, median context at prompt {int(st.median([x[2] for x in turns]))//1000}k")
big=[x for x in turns if x[2]>150000]; small=[x for x in turns if x[2]<60000]
print(f"  ctx>150k: {len(big)} prompts, mean {st.mean([x[0] for x in big]):.3f}%; ctx<60k: {len(small)} prompts, mean {st.mean([x[0] for x in small]):.3f}%")
print("\n## per night")
N=defaultdict(lambda: defaultdict(float)); span={}
for ts,rs,proj,at,model,pct,cx,out,parts in calls:
    if cls(ts,rs,proj)!="night: tandem run": continue
    loc=P(ts)+timedelta(hours=1); n=(loc-timedelta(hours=12)).strftime("%m-%d")
    N[n]["total"]+=pct; N[n][rolecat(at)]+=pct
    if "fable" in model: N[n]["fable"]+=pct
    a,b=span.get(n,(loc,loc)); span[n]=(min(a,loc),max(b,loc))
for n,v in sorted(N.items()):
    h=(span[n][1]-span[n][0]).total_seconds()/3600
    print(n, f"{span[n][0]:%H:%M}-{span[n][1]:%H:%M} {h:.1f}h total {v['total']:.1f}% ({v['total']/h:.2f}%/h) fable {v['fable']:.1f}", {k:round(x,1) for k,x in v.items() if k not in('total','fable')})
rows=[]
for ts,rs,proj,at,model,pct,cx,out,parts in calls:
    rows.append((ts[:13]+":00Z", cls(ts,rs,proj).split(":")[0], pct))
agg=defaultdict(float)
for t,c,p in rows: agg[(t,c)]+=p
json.dump([{"hour":t,"kind":c,"pct":round(p,3)} for (t,c),p in sorted(agg.items())], open("hourly.json","w"))
