import json, glob, os, re, hashlib
from collections import Counter
from datetime import datetime, timezone
root=os.path.expanduser("~/.claude/projects"); START="2026-12-02T23:00:00Z"
tot=dup=0; fileread=0; refile=0; span=Counter()
for path in glob.glob(root+"/**/*.jsonl",recursive=True):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    names={}; seen=set(); files=Counter()
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if (r.get("timestamp") or "")<START: continue
        m=r.get("message") or {}
        if r.get("type")=="assistant":
            for p in m.get("content") or []:
                if isinstance(p,dict) and p.get("type")=="tool_use" and p["name"] in("Bash","Read"): names[p["id"]]=(p["name"],p.get("input",{}))
        elif r.get("type")=="user" and isinstance(m.get("content"),list):
            for p in m["content"]:
                if not(isinstance(p,dict) and p.get("type")=="tool_result" and p.get("tool_use_id") in names): continue
                c=p.get("content"); t="".join(x.get("text","") for x in c if isinstance(x,dict)) if isinstance(c,list) else str(c)
                n=len(t); tot+=n
                nm,inp=names[p["tool_use_id"]]
                cmd=inp.get("command","") if nm=="Bash" else "cat "+inp.get("file_path","")
                cmd=re.sub(r"^(\s*cd\s+\S+\s*(&&|;)\s*)+","",cmd)
                m2=re.match(r"(sed -n \S+|cat|head|tail)\b[^|;&]*?(\S+\.\w+)\s*$",cmd)
                if m2:
                    fileread+=n; f=m2.group(2)
                    if files[f]: refile+=n
                    files[f]+=1
                h=hashlib.md5(t.encode()).digest()
                if n>500 and h in seen: dup+=n
                seen.add(h)
print(f"Bash+Read results {tot/1e6:.1f}M chars; exact repeats within a session {100*dup/tot:.1f}%")
print(f"single-file reads (sed -n/cat/head/tail/Read of one file): {100*fileread/tot:.1f}% of chars; of those, reads of a file already read earlier in the same session {100*refile/fileread:.0f}%")
