import json, glob, os, sys, bisect
from datetime import datetime, timezone, timedelta
START = "2026-12-02T23:00:00Z"
PRICE = [("claude-fable-5-2",8.0),("claude-fable-5-1",10.0),("claude-opus-5-5",4.0),("claude-sonnet-5-5",2.0),("claude-haiku-5-5",0.1),("fable",10.0),("opus",5.0),("sonnet",3.0),("haiku",1.0)]
FACTOR = {"fable":1.951488475735083}
SCALE = 0.0235306943993269
def price(m):
    for k,p in PRICE:
        if k in m: return p
    return 5.0
def weigh(m,u):
    cc = u.get("cache_creation") or {}
    w5 = cc.get("ephemeral_5m_input_tokens"); w1 = cc.get("ephemeral_1h_input_tokens")
    if w5 is None and w1 is None: w5, w1 = u.get("cache_creation_input_tokens",0), 0
    t = u.get("input_tokens",0)+5*u.get("output_tokens",0)+1.25*(w5 or 0)+2*(w1 or 0)+0.1*u.get("cache_read_input_tokens",0)
    f = FACTOR["fable"] if "fable" in m else 1.0
    k=price(m)*f/1e6*SCALE
    return [t*k, u.get('input_tokens',0)*k, 5*u.get('output_tokens',0)*k, (1.25*(w5 or 0)+2*(w1 or 0))*k, 0.1*u.get('cache_read_input_tokens',0)*k]

AUTO = ("<", "This session is being continued", "The self-compact plugin", "A session-scoped Stop hook", "Continue where you left off", "[Request interrupted")
def text_of(c):
    if isinstance(c,str): return c
    if isinstance(c,list):
        if any(p.get("type")=="tool_result" for p in c if isinstance(p,dict)): return None
        return " ".join(p.get("text","") for p in c if isinstance(p,dict) and p.get("type")=="text")
    return None

root = os.path.expanduser("~/.claude/projects")
calls = []   # (ts, root_session, project_dir, agent_type, model, pct, ctx, out)
humans = {}  # root_session -> list of (ts, kind) kind: 'prompt' | 'goal'
seen = set()
for path in glob.glob(root+"/**/*.jsonl", recursive=True):
    if os.path.getmtime(path) < datetime(2026,12,2,23,tzinfo=timezone.utc).timestamp(): continue
    rel = os.path.relpath(path, root).split(os.sep)
    proj = rel[0]
    if "subagents" in rel:
        rs = rel[1]
        meta = path[:-6]+".meta.json"
        try: at = json.load(open(meta)).get("agentType","?")
        except Exception: at = "?"
        # nested: subagents of subagents keep the outer root
    else:
        rs = rel[1][:-6]; at = "MAIN"
    for line in open(path, errors="replace"):
        try: r = json.loads(line)
        except Exception: continue
        ts = r.get("timestamp")
        if not ts or ts < START: continue
        t = r.get("type")
        if t == "assistant":
            m = r.get("message") or {}
            u = m.get("usage"); mid = m.get("id")
            if not u or not mid or m.get("model","").startswith("<"): continue
            key = (mid, r.get("requestId"))
            if key in seen: continue
            seen.add(key)
            ctx = u.get("input_tokens",0)+u.get("cache_read_input_tokens",0)+u.get("cache_creation_input_tokens",0)
            w=weigh(m["model"],u); calls.append((ts, rs, proj, at, m.get("model"), w[0], ctx, u.get("output_tokens",0), w[1:]))
        elif t == "user" and at == "MAIN" and not r.get("isMeta") and not r.get("toolUseResult"):
            s = text_of((r.get("message") or {}).get("content"))
            if not s: continue
            s = s.strip()
            if "<command-name>/goal</command-name>" in s:
                humans.setdefault(rs,[]).append((ts,"goal"))
            elif s.startswith("<command-name>"):
                humans.setdefault(rs,[]).append((ts,"cmd"))
            elif s.startswith("The user answered") or not s.startswith(AUTO):
                humans.setdefault(rs,[]).append((ts,"prompt"))
json.dump({"calls":calls,"humans":humans}, open("/tmp/usage-week/raw.json","w"))
print(len(calls), sum(c[5] for c in calls), sum(len(v) for v in humans.values()))
