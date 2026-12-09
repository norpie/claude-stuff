import json, glob, os, re
from collections import Counter
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("AUTO =")[0])
root=os.path.expanduser("~/.claude/projects")
band=Counter(); bandn=Counter(); tot=0; post=[]; pre=[]; sess=[]
B=[(0,60),(60,100),(100,150),(150,200),(200,300),(300,400),(400,600)]
for path in glob.glob(root+"/*/*.jsonl"):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    seen=set(); prev=None; comp=0; cost=0; peak=0; just=False; kinds=Counter()
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if (r.get("timestamp") or "")<START: continue
        if r.get("type")=="system" and r.get("subtype")=="compact_boundary":
            comp+=1; just=True; md=r.get("compactMetadata") or {}; kinds[md.get("trigger","?")]+=1
            if md.get("preTokens"): pre.append(md["preTokens"])
            continue
        if r.get("type")!="assistant": continue
        m=r.get("message") or {}; k=(m.get("id"),r.get("requestId")); u=m.get("usage")
        if k in seen or not u or m.get("model","").startswith("<"): continue
        seen.add(k)
        ctx=u.get("input_tokens",0)+u.get("cache_read_input_tokens",0)+u.get("cache_creation_input_tokens",0)
        if just: post.append(ctx); just=False
        c=weigh(m["model"],u)[0]; tot+=c; cost+=c; peak=max(peak,ctx)
        for lo,hi in B:
            if lo*1000<=ctx<hi*1000: band[(lo,hi)]+=c; bandn[(lo,hi)]+=1
    if cost>0.05: sess.append((cost,comp,dict(kinds),peak,path.split("/projects/")[1][:60]))
print(f"lead sessions: {tot:.1f}% of week")
for b in B:
    if bandn[b]: print(f"  {b[0]:3}-{b[1]:3}k: {band[b]:5.2f}%  {bandn[b]:5} calls  {1000*band[b]/bandn[b]:.2f}‰ per call")
import statistics as st
if pre: print("compaction triggered at (k): median",st.median(pre)//1000,"range",min(pre)//1000,"-",max(pre)//1000)
if post: print("context after compaction (k): median",st.median(post)//1000,"p25",sorted(post)[len(post)//4]//1000,"p75",sorted(post)[3*len(post)//4]//1000)
print("top sessions (cost, compactions by trigger, peak k):")
for s in sorted(sess,reverse=True)[:8]: print(f"  {s[0]:.2f}% {s[1]:2} {s[2]} {s[3]//1000}k {s[4]}")
