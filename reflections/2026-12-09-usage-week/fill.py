import json, glob, os, re
from collections import Counter
from datetime import datetime, timezone
root=os.path.expanduser("~/.claude/projects")
agg={}; files=Counter(); n=Counter()
for path in glob.glob(root+"/*/*/subagents/*.jsonl"):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    try: at=json.load(open(path[:-6]+".meta.json")).get("agentType","?")
    except Exception: continue
    if at not in("investigator","worker","coder"): continue
    names={}; crossed=False; c=agg.setdefault(at,Counter()); n[at]+=1
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        m=r.get("message") or {}
        if r.get("type")=="assistant":
            u=m.get("usage") or {}
            if u.get("input_tokens",0)+u.get("cache_read_input_tokens",0)+u.get("cache_creation_input_tokens",0)>=150000: crossed=True; break
            for p in m.get("content") or []:
                if isinstance(p,dict) and p.get("type")=="tool_use": names[p["id"]]=(p["name"],p.get("input",{}))
        elif r.get("type")=="user" and isinstance(m.get("content"),list):
            for p in m["content"]:
                if not isinstance(p,dict) or p.get("type")!="tool_result": continue
                nm,inp=names.get(p.get("tool_use_id"),("?",{}))
                cont=p.get("content"); 
                if isinstance(cont,list):
                    size=sum(len(x.get("text","")) for x in cont if isinstance(x,dict)); imgs=sum(1 for x in cont if isinstance(x,dict) and x.get("type")=="image")
                else: size=len(str(cont)); imgs=0
                size+=imgs*6000  # ~1.5k tokens per image
                if nm=="Read":
                    fp=inp.get("file_path",""); kind="Read brief/plan/notes" if re.search(r"/(briefs|plans|docs)/|STATUS|AGENTS|CLAUDE|\.md$",fp) else ("Read image" if re.search(r"\.(png|jpe?g)$",fp) else "Read code/other")
                    files[os.path.basename(fp)]+=size if at=="investigator" else 0
                elif nm=="Bash":
                    cmd=inp.get("command","")
                    kind="Bash build/test" if re.search(r"cargo|nextest|make|build|clippy",cmd) else ("Bash log grep/cat/tail" if re.search(r"\b(grep|rg|cat|tail|head|sed|jq|awk)\b",cmd) else ("Bash git" if re.search(r"\bgit\b",cmd) else "Bash other"))
                else: kind=nm
                c[kind]+=size
for at,c in agg.items():
    tot=sum(c.values())
    print(f"\n{at} ({n[at]} runs), tool output before 150k: {tot/1e6:.1f}M chars, ~{tot/4/n[at]/1000:.0f}k tokens per run")
    for k,v in c.most_common(8): print(f"  {k:28} {100*v/tot:5.1f}%")
print("\ninvestigator: largest files read before 150k (chars):")
for k,v in files.most_common(10): print(f"  {k:40} {v/1000:.0f}k")
