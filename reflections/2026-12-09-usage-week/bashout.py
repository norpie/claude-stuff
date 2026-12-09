import json, glob, os, re
from collections import Counter, defaultdict
from datetime import datetime, timezone
root=os.path.expanduser("~/.claude/projects")
START="2026-12-02T23:00:00Z"
by=Counter(); cnt=Counter(); sizes=[]; ex=defaultdict(list); byproj=Counter()
def kind(c):
    c=re.sub(r"^(\s*cd\s+\S+\s*(&&|;)\s*)+","",c.strip())
    first=re.split(r"[|;&]",c)[0]
    if re.search(r"nextest|cargo test|pytest|npm test|go test",c): return "tests"
    if re.search(r"cargo (build|clippy|check|run)|nix (build|develop)|make\b|ninja|cmake|gradle|apk",c): return "build/run"
    if re.search(r"^git (log|show|diff)",c): return "git log/show/diff"
    if c.startswith("git"): return "git other"
    if re.search(r"adb|screencap|uiautomator",c): return "adb"
    if re.search(r"python3?\b",c): return "python"
    if re.search(r"journalctl|dmesg",c): return "journal/dmesg"
    w=re.findall(r"\b(rg|grep|cat|sed|head|tail|jq|awk|ls|find|wc)\b",first)
    if w: return w[0]
    return first.split()[0] if first.split() else "?"
for path in glob.glob(root+"/**/*.jsonl",recursive=True):
    if os.path.getmtime(path)<datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    proj=path.split("/projects/")[1].split("/")[0].replace("-home-norpie-repos-","")
    names={}
    for l in open(path,errors="replace"):
        try: r=json.loads(l)
        except Exception: continue
        if (r.get("timestamp") or "")<START: continue
        m=r.get("message") or {}
        if r.get("type")=="assistant":
            for p in m.get("content") or []:
                if isinstance(p,dict) and p.get("type")=="tool_use" and p["name"]=="Bash": names[p["id"]]=p.get("input",{}).get("command","")
        elif r.get("type")=="user" and isinstance(m.get("content"),list):
            for p in m["content"]:
                if isinstance(p,dict) and p.get("type")=="tool_result" and p.get("tool_use_id") in names:
                    c=p.get("content"); n=sum(len(x.get("text","")) for x in c if isinstance(x,dict)) if isinstance(c,list) else len(str(c))
                    k=kind(names[p["tool_use_id"]]); by[k]+=n; cnt[k]+=1; sizes.append(n); byproj[proj]+=n
                    if n>15000: ex[k].append((n,names[p["tool_use_id"]][:110].replace("\n"," "),proj))
tot=sum(by.values())
print(f"Bash results: {len(sizes)} calls, {tot/1e6:.1f}M chars")
s=sorted(sizes,reverse=True)
for lim in (5000,15000,29000):
    big=[x for x in sizes if x>lim]; print(f"  results over {lim}: {len(big)} calls ({100*len(big)/len(sizes):.1f}%), {100*sum(big)/tot:.0f}% of chars")
print("by kind (share of chars, calls, mean):")
for k,v in by.most_common(14): print(f"  {k:20} {100*v/tot:5.1f}%  {cnt[k]:6}  {v//cnt[k]:6}")
print("by project:",{k:f"{100*v/tot:.0f}%" for k,v in byproj.most_common(6)})
print("examples over 15k:")
for k in [k for k,_ in by.most_common(6)]:
    for n,c,p in sorted(ex[k],reverse=True)[:2]: print(f"  {k:12} {n:6} {p[:14]:14} {c}")
