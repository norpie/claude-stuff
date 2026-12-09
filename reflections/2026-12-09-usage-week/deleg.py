import json, glob, os, re, statistics as st
from collections import defaultdict
from datetime import datetime, timezone
exec(open("/tmp/usage-week/scan.py").read().split("AUTO =")[0])
root=os.path.expanduser("~/.claude/projects")
info={}
for path in glob.glob(root+"/**/subagents/*.jsonl",recursive=True):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    try: meta=json.load(open(path[:-6]+".meta.json"))
    except Exception: continue
    aid=os.path.basename(path)[6:-6]
    cost=0; seen=set(); code_edits=0; t0=None
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if r.get("type")!="assistant": continue
        ts=r.get("timestamp")
        if not ts or ts<START: continue
        t0=t0 or ts
        m=r.get("message") or {}
        for p in m.get("content") or []:
            if isinstance(p,dict) and p.get("type")=="tool_use" and p["name"] in("Edit","Write"):
                fp=p.get("input",{}).get("file_path","")
                if not re.search(r"\.(md|txt|json)$",fp): code_edits+=1
        u=m.get("usage"); k=(m.get("id"),r.get("requestId"))
        if not u or k in seen or m.get("model","").startswith("<"): continue
        seen.add(k); cost+=weigh(m["model"],u)[0]
    info[aid]=dict(type=meta.get("agentType"),parent=meta.get("parentAgentId"),cost=cost,code_edits=code_edits,
                   proj=path.split("/projects/")[1].split("/")[0].replace("-home-norpie-repos-",""),t0=t0,desc=meta.get("description",""))
kids=defaultdict(list)
for a,i in info.items():
    if i["parent"]: kids[i["parent"]].append(i)
w=[(a,i) for a,i in info.items() if i["type"]=="worker" and i["t0"]]
deleg=[(a,i) for a,i in w if any(k["type"]=="coder" for k in kids[a])]
solo=[(a,i) for a,i in w if a not in dict(deleg)]
def s(g,label):
    c=[i["cost"] for _,i in g]; ce=[i["code_edits"] for _,i in g]
    kc=sum(k["cost"] for a,_ in g for k in kids[a] if k["type"]=="coder")
    print(f"{label}: {len(g)} runs, worker cost {sum(c):.1f}% (median {st.median(c):.3f}), coder cost {kc:.1f}%, worker's own code edits median {st.median(ce)}, total {sum(ce)}")
s(deleg,"workers that used a coder"); s(solo,"workers that didn't")
ke=sum(k["code_edits"] for a,_ in deleg for k in kids[a] if k["type"]=="coder"); print("coder code edits under delegating workers:",ke)
print("cost per code edit: delegating %.4f, solo %.4f" % ((sum(i["cost"] for _,i in deleg)+sum(k["cost"] for a,_ in deleg for k in kids[a] if k["type"]=="coder"))/(ke+sum(i["code_edits"] for _,i in deleg)), sum(i["cost"] for _,i in solo)/sum(i["code_edits"] for _,i in solo)))
print("\nsolo workers by project:",{p:round(sum(i['cost'] for _,i in solo if i['proj']==p),1) for p in sorted({i['proj'] for _,i in solo})})
print("\nlargest solo workers by own code edits:")
for a,i in sorted(solo,key=lambda x:-x[1]["code_edits"])[:15]:
    print(f"  {i['t0'][5:16]} {i['cost']:.2f}% edits {i['code_edits']:3} {i['proj'][:22]:22} {i['desc'][:55]}")
