// A session's repo, as a page to swipe to from the chat: the log with its branch lanes and the
// uncommitted changes (#git/<hub>/<session>[/a/<agent>]), a commit (#gc/.../<oid>) and a file's diff
// (#gd/.../<source>/<oid or ->/<path>[/<old path>]). The Rust side (src/git.rs, src/hubs.rs) lays
// out the lanes and splits the diffs; this draws them.
"use strict";

const Git = (() => {
  const ROW_H = 52;
  const MAX_LANE = 14;
  const LANE_SHARE = 0.3; // of the screen's width, at the log's widest
  const PULL_AT = 70;
  const SWIPE_MIN = 80;
  const EDGE = 24; // Android's back gesture lives here
  const SVG = "http://www.w3.org/2000/svg";

  const enc = encodeURIComponent;
  const dec = (x) => (x == null ? null : decodeURIComponent(x));

  // ---- routes ----

  function base(prefix, k) {
    let r = `#${prefix}/${enc(k.hub_id)}/${enc(k.session_id)}`;
    if (k.agent_id) r += `/a/${enc(k.agent_id)}`;
    return r;
  }
  const logRoute = (k) => base("git", k);
  const commitRoute = (k, oid) => `${base("gc", k)}/${enc(oid)}`;
  function diffRoute(k, source, oid, path, oldPath) {
    let r = `${base("gd", k)}/${enc(source)}/${enc(oid || "-")}/${enc(path)}`;
    if (oldPath) r += `/${enc(oldPath)}`;
    return r;
  }

  function parse(hash) {
    const m = /^#(git|gc|gd)\/(.*)$/.exec(hash);
    if (!m) return null;
    const parts = m[2].split("/");
    if (parts.length < 2) return null;
    const key = { hub_id: dec(parts[0]), session_id: dec(parts[1]), agent_id: null };
    let rest = parts.slice(2);
    if (rest[0] === "a") {
      if (rest.length < 2) return null;
      key.agent_id = dec(rest[1]);
      rest = rest.slice(2);
    }
    if (m[1] === "git") return rest.length === 0 ? { screen: "log", key } : null;
    if (m[1] === "gc") return rest.length === 1 ? { screen: "commit", key, oid: dec(rest[0]) } : null;
    if (rest.length < 3 || rest.length > 4) return null;
    const source = dec(rest[0]);
    if (!["commit", "staged", "unstaged", "untracked"].includes(source)) return null;
    const oid = dec(rest[1]);
    return { screen: "diff", key, source, oid: oid === "-" ? null : oid, path: dec(rest[2]), old_path: rest[3] ? dec(rest[3]) : null };
  }

  // ---- helpers ----

  const hubOf = (id) => board.hubs.find((x) => x.hub_id === id);
  const hubHas = (id) => { const x = hubOf(id); return !!(x && x.features && x.features.includes("git")); };
  const machineOf = (id) => { const x = hubOf(id); return x ? x.machine : "the machine"; };
  const sessionOf = (k) => board.sessions.find((s) => s.hub_id === k.hub_id && s.session_id === k.session_id);

  function refusal(reason, machine) {
    switch (reason) {
      case "no_repo": return "Not a git repository";
      case "no_folder": return "No folder known for this agent";
      case "unknown_session": return "The hub doesn't know this session";
      case "unknown_agent": return "The hub doesn't know this agent";
      case "no_git": return `git isn't installed on ${machine}`;
      case "timeout": return "git took too long";
      case "too_large": return "Too large to show";
      case "unknown_commit": return "Commit not found";
      case "not_found": return "File not found";
      case "git_failed": return "git failed";
      case "bad_request": return "Bad request";
      default: return String(reason);
    }
  }

  const superseded = (e) => /superseded/.test(String(e));

  function age(ms) {
    const s = Math.max(0, (Date.now() - ms) / 1000);
    if (s < 60) return "now";
    if (s < 3600) return `${Math.round(s / 60)}m`;
    if (s < 86400) return `${Math.round(s / 3600)}h`;
    if (s < 86400 * 60) return `${Math.round(s / 86400)}d`;
    return new Date(ms).toLocaleDateString([], { day: "numeric", month: "short", year: "2-digit" });
  }

  const short = (oid) => (oid || "").slice(0, 8);
  const args = (k) => ({ hubId: k.hub_id, sessionId: k.session_id, agentId: k.agent_id || null });
  const sameKey = (a, b) => !!a && !!b && a.hub_id === b.hub_id && a.session_id === b.session_id && (a.agent_id || null) === (b.agent_id || null);

  function svgEl(tag, attrs) {
    const el = document.createElementNS(SVG, tag);
    for (const [k, v] of Object.entries(attrs || {})) el.setAttribute(k, String(v));
    return el;
  }

  // "project · machine" with the agent's type for an agent.
  function where(k) {
    const s = sessionOf(k);
    const parts = [];
    if (s) {
      parts.push(s.project);
      if (k.agent_id) {
        const a = Agents.find(s.tree, k.agent_id);
        if (a) parts.push(a.agent_type);
      }
      parts.push(s.machine);
    } else {
      parts.push(machineOf(k.hub_id));
    }
    return parts.join(" · ");
  }

  function labels(refs) {
    return (refs || []).map((r) => h("span", { class: `g-ref ${r.kind}${r.current ? " current" : ""}` }, r.name));
  }

  function fileLine(f, open) {
    const name = f.old_path ? `${f.old_path} → ${f.path}` : f.path;
    const figs = [];
    if (f.binary) figs.push(h("span", { class: "g-tag" }, "binary"));
    else if (f.additions != null || f.deletions != null) {
      figs.push(h("span", { class: "g-add" }, `+${f.additions || 0}`), h("span", { class: "g-del" }, `−${f.deletions || 0}`));
    }
    return h("button", { class: "g-file", onclick: open },
      h("span", { class: `g-st st-${f.status}` }, f.status),
      h("span", { class: "g-path" }, name),
      h("span", { class: "g-figs" }, ...figs));
  }

  // ---- the swipe ----

  function sideways(target, root) {
    for (let el = target; el && el !== root && el.nodeType === 1; el = el.parentElement) {
      if (el.scrollWidth > el.clientWidth) {
        const ox = getComputedStyle(el).overflowX;
        if (ox === "auto" || ox === "scroll") return true;
      }
    }
    return false;
  }

  // A horizontal swipe on `el` toward `dir` (-1 left, 1 right): `move` follows the finger, and past a
  // quarter of the width (at least SWIPE_MIN px) with little vertical travel `commit` runs. Passive
  // touch events, so vertical scrolling is left alone.
  function swipe(el, dir, move, enabled, commit) {
    let t = null;
    const settle = (animate) => {
      move.style.transition = animate ? "transform .18s ease-out" : "none";
      move.style.transform = "";
    };
    el.addEventListener("touchstart", (e) => {
      t = null;
      if (e.touches.length !== 1 || !enabled()) return;
      const p = e.touches[0];
      if (p.clientX < EDGE || p.clientX > window.innerWidth - EDGE) return;
      if (sideways(e.target, el)) return;
      t = { x: p.clientX, y: p.clientY, on: false, dx: 0, dy: 0 };
    }, { passive: true });
    el.addEventListener("touchmove", (e) => {
      if (!t) return;
      const p = e.touches[0];
      t.dx = p.clientX - t.x;
      t.dy = p.clientY - t.y;
      if (!t.on) {
        if (Math.abs(t.dx) > 10 && Math.abs(t.dx) > 2 * Math.abs(t.dy)) t.on = true;
        else if (Math.abs(t.dy) > 10) { t = null; return; }
        else return;
      }
      move.style.transition = "none";
      move.style.transform = dir * t.dx > 0 ? `translateX(${t.dx}px)` : "";
    }, { passive: true });
    const end = (e) => {
      if (!t) return;
      const done = t;
      t = null;
      if (!done.on) return;
      const far = dir * done.dx >= Math.max(SWIPE_MIN, window.innerWidth * 0.25) && Math.abs(done.dy) < Math.abs(done.dx) / 2;
      if (e.type === "touchend" && far) { settle(false); commit(); } else settle(true);
    };
    el.addEventListener("touchend", end, { passive: true });
    el.addEventListener("touchcancel", end, { passive: true });
  }

  // ---- state ----

  let openedFromChat = false;
  let current = null; // the parsed hash of the screen showing
  let shownHash = "";

  const L = { key: null, rows: [], more: false, loading: false, head: null, machine: "", folder: null, reason: null, error: null,
    status: null, gen: 0, scroll: 0, reload: true, drawn: 0, drawnMax: 0, drawnSp: 0, loadedOnce: false };

  // ---- the log ----

  function palette(i) { return `var(--g${i % 8})`; }

  function rowSvg(row, sp, width, isHead) {
    const x = (c) => c * sp + sp / 2;
    const mid = ROW_H / 2;
    const svg = svgEl("svg", { class: "g-graph", width, height: ROW_H, viewBox: `0 0 ${width} ${ROW_H}`, "aria-hidden": "true" });
    const line = (x1, y1, x2, y2, color) => {
      const d = x1 === x2 ? `M${x1} ${y1}L${x2} ${y2}`
        : `M${x1} ${y1}C${x1} ${(y1 + y2) / 2} ${x2} ${(y1 + y2) / 2} ${x2} ${y2}`;
      const p = svgEl("path", { d, fill: "none", "stroke-width": 2, "stroke-linecap": "round" });
      p.style.stroke = palette(color);
      svg.append(p);
    };
    for (const s of row.up) line(x(s.from), 0, x(s.to), mid, s.color);
    for (const s of row.down) line(x(s.from), mid, x(s.to), ROW_H, s.color);
    const node = svgEl("circle", { cx: x(row.col), cy: mid, r: isHead ? 4.5 : 4 });
    if (isHead) {
      node.setAttribute("class", "g-head");
      node.setAttribute("stroke-width", 2.2);
      node.style.stroke = palette(row.color);
    } else {
      node.style.fill = palette(row.color);
    }
    svg.append(node);
    return svg;
  }

  function logRow(row, sp, width) {
    const k = L.key;
    const isHead = !!(L.head && L.head.oid && L.head.oid === row.oid);
    return h("button", { class: "g-row", onclick: () => { location.hash = commitRoute(k, row.oid); } },
      rowSvg(row, sp, width, isHead),
      h("div", { class: "g-main" },
        h("div", { class: "g-l1" },
          ...labels(row.refs),
          h("span", { class: "g-subject" }, row.subject)),
        h("div", { class: "g-l2" },
          h("span", { class: "g-oid" }, row.short),
          h("span", { class: "g-by" }, row.author),
          h("span", { class: "g-age" }, age(row.time_ms)))));
  }

  function statusCard() {
    const st = L.status;
    if (!st) return null;
    const k = L.key;
    if (st.reason) return L.reason ? null : h("div", { class: "g-refusal" }, refusal(st.reason, L.machine || machineOf(k.hub_id)));
    const head = [];
    head.push(h("span", { class: "g-branch" }, st.branch || `detached ${short(st.oid)}`));
    if (st.upstream) {
      head.push(h("span", { class: "g-up" }, st.upstream));
      if (st.ahead) head.push(h("span", { class: "g-add" }, `↑${st.ahead}`));
      if (st.behind) head.push(h("span", { class: "g-del" }, `↓${st.behind}`));
    }
    const groups = [["Staged", "staged", st.staged], ["Unstaged", "unstaged", st.unstaged], ["Untracked", "untracked", st.untracked]];
    const body = [];
    for (const [name, source, files] of groups) {
      if (!files.length) continue;
      body.push(h("div", { class: "g-group" }, name, h("span", { class: "g-n" }, files.length)));
      for (const f of files) {
        const shown = source === "untracked" ? { ...f, status: "?", additions: f.additions } : f;
        body.push(fileLine(shown, () => { location.hash = diffRoute(k, source, null, f.path, f.old_path); }));
      }
    }
    const empty = !body.length;
    return h("section", { class: "card g-status" },
      h("div", { class: "g-sthead" }, h("h2", {}, "Uncommitted"), ...head,
        empty ? h("span", { class: "g-tag clean" }, "clean") : null),
      ...body,
      st.files_cut ? h("div", { class: "g-tag" }, "list cut") : null);
  }

  function drawStatus() {
    const holder = $("gl-status");
    const card = statusCard();
    holder.replaceChildren(...(card ? [card] : []));
  }

  function geometry() {
    const w = $("git-log").clientWidth || window.innerWidth;
    const max = Math.max(1, ...L.rows.map((r) => r.width));
    const sp = Math.max(4, Math.min(MAX_LANE, (w * LANE_SHARE) / max));
    return { max, sp, width: Math.ceil(max * sp) };
  }

  function drawList() {
    const list = $("gl-list");
    const geo = geometry();
    if (L.drawn > L.rows.length || L.drawnMax !== geo.max || L.drawnSp !== geo.sp) {
      list.replaceChildren(...L.rows.map((r) => logRow(r, geo.sp, geo.width)));
    } else {
      list.append(...L.rows.slice(L.drawn).map((r) => logRow(r, geo.sp, geo.width)));
    }
    L.drawn = L.rows.length;
    L.drawnMax = geo.max;
    L.drawnSp = geo.sp;
  }

  function drawFoot() {
    const foot = $("gl-foot");
    if (L.error) foot.replaceChildren(h("div", { class: "g-refusal" }, L.error));
    else if (L.reason) foot.replaceChildren(h("div", { class: "g-refusal" }, refusal(L.reason, L.machine || machineOf(L.key.hub_id))));
    else if (L.loading) foot.replaceChildren(h("div", { class: "g-loading" }, "Loading…"));
    else foot.replaceChildren();
    $("gl-refresh").classList.toggle("spin", L.loading);
  }

  // The log's folder under a screen's title, when the log held is the one of `k`.
  function drawFolder(id, k) {
    const el = $(id);
    const same = L.key && k && L.key.hub_id === k.hub_id && L.key.session_id === k.session_id
      && (L.key.agent_id || null) === (k.agent_id || null);
    const folder = same ? L.folder : null;
    el.textContent = folder || "";
    el.hidden = !folder;
  }

  function drawBar() {
    const k = L.key;
    if (!k) return;
    const head = (L.status && !L.status.reason ? { branch: L.status.branch, oid: L.status.oid } : L.head) || null;
    $("gl-title").textContent = head ? head.branch || `detached ${short(head.oid)}` : "Repo";
    $("gl-sub").textContent = where(k);
    drawFolder("gl-folder", k);
  }

  function drawLog() {
    drawBar();
    drawStatus();
    drawList();
    drawFoot();
    nearEnd();
  }

  async function loadLog() {
    const k = L.key;
    const gen = ++L.gen;
    L.loading = true;
    L.error = null;
    drawFoot();
    const [st, lg] = await Promise.allSettled([invoke("git_status", args(k)), invoke("git_log", { ...args(k), more: false })]);
    if (gen !== L.gen) return;
    L.loading = false;
    L.loadedOnce = true;
    if (st.status === "fulfilled") L.status = st.value;
    if (lg.status === "fulfilled") {
      const v = lg.value;
      L.rows = v.rows;
      L.drawn = Infinity;
      L.more = v.more;
      L.head = v.head || null;
      L.machine = v.machine;
      L.folder = v.folder || null;
      L.reason = v.reason || null;
      L.error = null;
    } else if (!superseded(lg.reason)) {
      L.error = String(lg.reason);
    }
    drawLog();
  }

  async function loadMore() {
    if (!L.more || L.loading || !L.key) return;
    const gen = L.gen;
    L.loading = true;
    drawFoot();
    try {
      const v = await invoke("git_log", { ...args(L.key), more: true });
      if (gen !== L.gen) return;
      if (v.reset) { L.rows = v.rows; L.drawn = Infinity; } else L.rows = L.rows.concat(v.rows);
      L.more = v.more;
      if (v.head) L.head = v.head;
      if (v.folder) L.folder = v.folder;
      L.reason = v.reason || null;
      L.error = null;
    } catch (e) {
      if (gen !== L.gen || superseded(e)) return;
      L.error = String(e);
      L.more = false;
    } finally {
      if (gen === L.gen) { L.loading = false; drawLog(); }
    }
  }

  function nearEnd() {
    const s = $("gl-scroll");
    if (L.more && !L.loading && s.scrollHeight - s.scrollTop - s.clientHeight < 1.5 * s.clientHeight) loadMore();
  }

  // Back on a log already shown: the status card is read again, and the log is loaded afresh only
  // when the repo moved (a failed check counts as moved).
  async function refreshOnReturn() {
    const k = L.key;
    const gen = L.gen;
    const [st, moved] = await Promise.allSettled([invoke("git_status", args(k)), invoke("git_log_moved", args(k))]);
    if (gen !== L.gen || !sameKey(k, L.key)) return;
    if (st.status === "fulfilled") { L.status = st.value; drawStatus(); }
    if (moved.status !== "fulfilled" || moved.value) loadLog();
  }

  function openLog(p) {
    if (!sameKey(L.key, p.key)) {
      Object.assign(L, { key: p.key, rows: [], more: false, head: null, machine: "", folder: null, reason: null, error: null, status: null,
        drawn: 0, drawnMax: 0, drawnSp: 0, loadedOnce: false });
      $("gl-list").replaceChildren();
      $("gl-status").replaceChildren();
      $("gl-scroll").scrollTop = 0;
    }
    drawBar();
    if (L.loadedOnce && !L.reload) {
      $("gl-scroll").scrollTop = L.scroll;
      refreshOnReturn();
      return;
    }
    L.reload = false;
    loadLog();
  }

  // Pull down at the top to refresh; a left-to-right swipe goes back to the chat.
  function pullToRefresh(scroller) {
    const pull = $("gl-pull");
    let t = null;
    const set = (dy) => {
      pull.style.height = `${dy}px`;
      pull.classList.toggle("ready", dy >= PULL_AT);
      pull.firstChild.style.opacity = String(Math.min(1, dy / PULL_AT));
    };
    const reset = () => { pull.style.transition = "height .15s"; set(0); };
    scroller.addEventListener("touchstart", (e) => {
      t = null;
      if (e.touches.length === 1 && scroller.scrollTop <= 0) t = { y: e.touches[0].clientY, x: e.touches[0].clientX, on: false, dy: 0 };
    }, { passive: true });
    scroller.addEventListener("touchmove", (e) => {
      if (!t) return;
      const p = e.touches[0];
      const dy = p.clientY - t.y;
      if (!t.on) {
        if (dy > 10 && dy > 2 * Math.abs(p.clientX - t.x) && scroller.scrollTop <= 0) t.on = true;
        else if (Math.abs(dy) > 10 || Math.abs(p.clientX - t.x) > 10) { t = null; return; }
        else return;
      }
      t.dy = Math.max(0, dy);
      pull.style.transition = "none";
      set(Math.min(t.dy, PULL_AT * 1.4));
    }, { passive: true });
    const end = (e) => {
      if (!t) return;
      const done = t;
      t = null;
      reset();
      if (done.on && e.type === "touchend" && done.dy >= PULL_AT) loadLog();
    };
    scroller.addEventListener("touchend", end, { passive: true });
    scroller.addEventListener("touchcancel", end, { passive: true });
  }

  // ---- a commit ----

  const C = { gen: 0 };

  function drawCommit(p, info) {
    const k = p.key;
    drawFolder("gc-folder", k);
    const machine = machineOf(k.hub_id);
    if (info.reason) {
      $("gc-title").textContent = "Commit";
      $("gc-sub").textContent = where(k);
      $("gc-body").replaceChildren(h("div", { class: "g-refusal" }, refusal(info.reason, machine)));
      return;
    }
    const c = info.commit;
    $("gc-title").textContent = c ? c.subject : short(p.oid);
    $("gc-sub").textContent = where(k);
    const parts = [];
    const meta = [h("span", { class: "g-oid" }, short(p.oid))];
    if (c) {
      meta.push(h("span", { class: "g-by" }, c.author));
      meta.push(h("span", { class: "g-age" }, new Date(c.time_ms).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })));
    }
    parts.push(h("div", { class: "g-l2 g-cmeta" }, ...meta));
    // The hub's commit reply carries no labels; the log's row for it has them.
    const row = L.rows.find((r) => r.oid === p.oid || (c && r.oid === c.oid));
    const refs = c && c.refs && c.refs.length ? c.refs : row ? row.refs : [];
    if (refs.length) parts.push(h("div", { class: "g-l1 g-crefs" }, ...labels(refs)));
    const nl = info.message.indexOf("\n");
    const bodyText = nl < 0 ? "" : info.message.slice(nl + 1).trim();
    if (bodyText) parts.push(h("div", { class: "g-msg" }, bodyText));
    if (c && c.parents && c.parents.length > 1) {
      parts.push(h("div", { class: "g-l2" }, "merge of", ...c.parents.map((x) => h("button", { class: "g-oid link", onclick: () => { location.hash = commitRoute(k, x); } }, short(x)))));
    }
    const files = info.files.map((f) => fileLine(f, () => { location.hash = diffRoute(k, "commit", p.oid, f.path, f.old_path); }));
    parts.push(h("section", { class: "card g-files" }, ...files,
      info.files_cut ? h("div", { class: "g-tag" }, "more files") : null,
      !files.length ? h("div", { class: "g-tag" }, "no files") : null));
    $("gc-body").replaceChildren(...parts);
  }

  async function openCommit(p) {
    const gen = ++C.gen;
    $("gc-title").textContent = short(p.oid);
    $("gc-sub").textContent = where(p.key);
    $("gc-body").replaceChildren(h("div", { class: "g-loading" }, "Loading…"));
    $("gc-scroll").scrollTop = 0;
    try {
      const info = await invoke("git_commit", { ...args(p.key), oid: p.oid });
      if (gen === C.gen) drawCommit(p, info);
    } catch (e) {
      if (gen === C.gen && !superseded(e)) $("gc-body").replaceChildren(h("div", { class: "g-refusal" }, String(e)));
    }
  }

  // ---- a diff ----

  const D = { gen: 0 };
  const WRAP = "git-diff-wrap";
  const wrapping = () => localStorage.getItem(WRAP) !== "0";

  function sourceLabel(p) {
    return p.source === "commit" ? short(p.oid) : p.source;
  }

  function drawDiff(p, v) {
    const machine = machineOf(p.key.hub_id);
    if (v.reason) {
      $("gd-body").replaceChildren(h("div", { class: "g-refusal" }, refusal(v.reason, machine)));
      return;
    }
    if (v.binary) {
      $("gd-body").replaceChildren(h("span", { class: "g-tag" }, "binary"));
      return;
    }
    if (!v.lines.length) {
      $("gd-body").replaceChildren(h("span", { class: "g-tag" }, "no changes"));
      return;
    }
    const digits = (n) => String(Math.max(1, ...v.lines.map((l) => l[n] || 0))).length;
    const widths = `--dl-old: ${digits("old")}ch; --dl-new: ${digits("new")}ch`;
    const rows = v.lines.map((l) => {
      const mark = l.kind === "add" ? "+" : l.kind === "del" ? "−" : "";
      const num = (n) => (l.kind === "hunk" || l.kind === "note" || n == null ? "" : n);
      return h("div", { class: `dl dl-${l.kind}` },
        h("span", { class: "dl-n dl-old" }, num(l.old)),
        h("span", { class: "dl-n dl-new" }, num(l.new)),
        h("span", { class: "dl-m" }, mark),
        h("span", { class: "dl-t" }, l.text));
    });
    const box = h("div", { class: `g-diff${wrapping() ? "" : " nowrap"}`, id: "gd-lines" }, h("div", { class: "g-lines", style: widths }, ...rows));
    const parts = [box];
    if (v.cut) parts.push(h("div", { class: "g-cut" }, `cut at ${v.lines.length} of ${v.total} lines`));
    $("gd-body").replaceChildren(...parts);
  }

  async function openDiff(p) {
    const gen = ++D.gen;
    $("gd-title").textContent = p.path;
    $("gd-sub").textContent = `${sourceLabel(p)} · ${where(p.key)}`;
    drawFolder("gd-folder", p.key);
    $("gd-wrap").classList.toggle("on", wrapping());
    $("gd-body").replaceChildren(h("div", { class: "g-loading" }, "Loading…"));
    $("gd-scroll").scrollTop = 0;
    try {
      const v = await invoke("git_diff", { ...args(p.key), source: p.source, oid: p.oid, path: p.path, oldPath: p.old_path });
      if (gen === D.gen) drawDiff(p, v);
    } catch (e) {
      if (gen === D.gen && !superseded(e)) $("gd-body").replaceChildren(h("div", { class: "g-refusal" }, String(e)));
    }
  }

  // ---- routing ----

  function routed(hash) {
    const p = hash.startsWith("#g") ? parse(hash) : null;
    const was = current;
    if (was && was.screen === "log") L.scroll = $("gl-scroll").scrollTop;
    current = p;
    $("git-log").hidden = !(p && p.screen === "log");
    $("git-commit").hidden = !(p && p.screen === "commit");
    $("git-diff").hidden = !(p && p.screen === "diff");
    if (!p) {
      if (!Transcript.parse(hash)) openedFromChat = false;
      shownHash = "";
      return;
    }
    if (hash === shownHash && was) return;
    shownHash = hash;
    if (p.screen === "log") openLog(p);
    else if (p.screen === "commit") openCommit(p);
    else openDiff(p);
  }

  // From the chat: the log of the session's (or agent's) folder.
  function open(key) {
    if (!hubHas(key.hub_id)) return;
    openedFromChat = true;
    L.reload = true;
    location.hash = logRoute(key);
  }

  function backToChat() {
    const k = L.key;
    if (!k) return;
    if (openedFromChat && history.length > 1) {
      openedFromChat = false;
      history.back();
    } else {
      location.replace(Transcript.route(k));
    }
  }

  // The bar's button and the head's features follow the board.
  function onBoard() {
    const k = Transcript.current();
    $("t-git").hidden = !(k && hubHas(k.hub_id));
    if (current) {
      if (current.screen === "log") drawBar();
    }
  }

  // ---- wiring ----

  $("t-git").addEventListener("click", () => { const k = Transcript.current(); if (k) open(k); });
  $("gl-refresh").addEventListener("click", () => { if (L.key) loadLog(); });
  $("gl-scroll").addEventListener("scroll", nearEnd, { passive: true });
  $("gd-wrap").addEventListener("click", () => {
    const on = !wrapping();
    localStorage.setItem(WRAP, on ? "1" : "0");
    $("gd-wrap").classList.toggle("on", on);
    const box = $("gd-lines");
    if (box) box.classList.toggle("nowrap", !on);
  });
  pullToRefresh($("gl-scroll"));
  swipe(document.querySelector("#session .t-body"), -1, document.querySelector("#session .t-body"),
    () => { const k = Transcript.current(); return !$("session").hidden && !!k && hubHas(k.hub_id); },
    () => { const k = Transcript.current(); if (k) open(k); });
  swipe($("gl-scroll"), 1, $("git-log"), () => !$("git-log").hidden, backToChat);

  return { route: logRoute, parse, routed, open, onBoard, hubHas };
})();
