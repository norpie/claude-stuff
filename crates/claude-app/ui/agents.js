// The agent tree of a session (#agents/<hub>/<session>): the lead at the top with its context
// meter, every agent under it with state, run time, model, output tokens and context. The data is
// the board's session view (`tree`, `context`, `model`); tapping a row opens that conversation.
"use strict";

const Agents = (() => {
  let key = null; // { hub_id, session_id } while the screen shows
  let timer = null;
  // A render that arrives under a finger waits for it to lift, so the tap's row is still there.
  let pressing = false;
  let pending = false;

  function route(s) {
    return `#agents/${encodeURIComponent(s.hub_id)}/${encodeURIComponent(s.session_id)}`;
  }

  function parse(hash) {
    const m = /^#agents\/([^/]+)\/([^/]+)$/.exec(hash);
    if (!m) return null;
    return { hub_id: decodeURIComponent(m[1]), session_id: decodeURIComponent(m[2]) };
  }

  const kilo = (n) => (n < 1000 ? String(n) : n < 100000 ? `${(n / 1000).toFixed(1).replace(/\.0$/, "")}k` : `${Math.round(n / 1000)}k`);

  function modelName(id) {
    if (!id) return "";
    const m = /opus|sonnet|haiku/.exec(id);
    return m ? m[0] : id;
  }

  // 12s, 3m 12s, 1h 04m
  function span(ms) {
    const s = Math.max(0, Math.floor(ms / 1000));
    if (s < 60) return `${s}s`;
    if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
    return `${Math.floor(s / 3600)}h ${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}m`;
  }

  // The bar of the tokens over the compaction point (else the window), and the figures.
  function ctxParts(ctx) {
    const limit = ctx.autocompact_at || ctx.window || 0;
    const pct = limit ? Math.min(100, (ctx.tokens / limit) * 100) : 0;
    const level = ctx.autocompact_at ? (pct > 95 ? "crit" : pct > 80 ? "warn" : "") : "";
    return {
      level,
      bar: limit ? h("span", { class: "ctx-bar" }, h("i", { style: `width:${pct.toFixed(1)}%` })) : null,
      fig: limit ? `${kilo(ctx.tokens)} / ${kilo(limit)}` : kilo(ctx.tokens),
    };
  }

  function meter(ctx) {
    if (!ctx) return null;
    const { level, bar, fig } = ctxParts(ctx);
    return h("span", { class: `ctx ${level}` }, bar, h("span", { class: "ctx-fig" }, fig));
  }

  // `scoped` is left out of the JSON when empty.
  const fable = (spend) => ((spend.scoped || []).find((x) => x.model === "Fable") || {}).percent;

  // The week's bar: grey for all use so far, the session's part with its agents in the accent colour at
  // the end of it, a tick where an even pace would be now.
  function plan(s) {
    const week = Usage.week(s.hub_id);
    const total = s.spend.total.all;
    const clamp = (v) => Math.max(0, Math.min(100, v));
    const bar = h("span", { class: "plan-bar" });
    if (week) bar.append(h("i", { class: "plan-week", style: `width:${clamp(week.percent)}%` }));
    const width = Math.min(total, week ? week.percent : 100);
    const mine = h("i", { class: "plan-ses", style: `left:${clamp(week ? week.percent - total : 0)}%;width:${clamp(width)}%` });
    if (total > 0) mine.style.minWidth = "2px";
    bar.append(mine);
    if (week && week.pace != null) bar.append(h("b", { class: "plan-pace", style: `left:calc(${clamp(week.pace)}% - 1px)` }));
    return bar;
  }

  // Context and plan side by side, each a label with its figure and a bar under it.
  function halves(s) {
    const half = (name, fig, bar) => h("div", { class: "half" },
      h("div", { class: "half-lab" }, name, h("b", {}, ...fig)), bar);
    const parts = [];
    if (s.context) {
      const { level, bar, fig } = ctxParts(s.context);
      parts.push(half("Context", [fig], h("span", { class: `ctx ${level}` }, bar)));
    }
    if (s.limits) {
      // A backend with limits of its own shows them where the plan's share goes.
      parts.push(h("div", { class: "half" },
        h("div", { class: "half-lab" }, "Plan", h("b", { class: "half-limits" }, s.limits))));
    } else if (s.spend) {
      const fab = fable(s.spend.total);
      const fig = [fmtShare(s.spend.total.all)];
      if (fab != null) fig.push(h("span", { class: "half-fable" }, ` · F ${fmtShare(fab)}`));
      parts.push(half("Plan", fig, plan(s)));
    }
    return h("div", { class: "halves" }, ...parts);
  }

  function find(list, id) {
    for (const a of list) {
      if (a.id === id) return a;
      const hit = find(a.children, id);
      if (hit) return hit;
    }
    return null;
  }

  function timeSpan(start, end) {
    const attrs = { class: "ag-time", "data-start": start };
    if (end != null) attrs["data-end"] = end;
    return h("span", attrs, span((end ?? Date.now()) - start));
  }

  function leadRow(s) {
    const [cls, label] = sessionState(s);
    return h("button", { class: "ag-row ag-lead", onclick: () => go(Transcript.route(s)) },
      h("div", { class: "ag-top" },
        h("span", { class: "a-type" }, "lead"),
        h("span", { class: "ag-model" },
          [s.backend && s.backend.name, modelName(s.model)].filter(Boolean).join(" · ")),
        h("span", { class: `state ${cls}` }, h("i"), label),
        timeSpan(s.first_seen_ms, s.ended ? s.last_ms : null)),
      s.spend || s.limits ? halves(s) : meter(s.context));
  }

  // Sessions (`<hub>/<session>`) whose finished agents the user opened; kept for the app's life.
  const opened = new Set();

  const running = (a) => a.running || a.children.some(running);
  const busy = (a) => a.busy || a.children.some(busy);

  // 0 when it or a descendant has a turn running, 1 when one is still running, 2 when all have finished.
  const rank = (a) => (busy(a) ? 0 : running(a) ? 1 : 2);
  const order = (list) => list.map((a, i) => [rank(a), i, a]).sort((x, y) => x[0] - y[0] || x[1] - y[1]).map((x) => x[2]);
  const count = (a) => a.children.reduce((n, c) => n + 1 + count(c), 0);

  // An agent's share of the week: its own, and with its agents when it has any.
  function share(a) {
    if (!a.spend) return null;
    const { own, total } = a.spend;
    const fab = fable(total);
    const fig = (v) => h("b", {}, fmtShare(v));
    const text = a.children.length ? [fig(own.all), " own · ", fig(total.all), " with agents"] : [fig(own.all)];
    return h("span", { class: "ag-share" }, ...text,
      fab != null ? h("span", { class: "half-fable" }, ` · F ${fmtShare(fab)}`) : null);
  }

  function agentRow(s, a) {
    const failed = !a.running && a.status !== "completed";
    const state = agentState(a);
    const out = a.usage && a.usage.output ? `${kilo(a.usage.output)} out` : "";
    return h("li", { class: `agent ${a.running ? "running" : "done"} ${a.busy ? "busy" : ""} ${failed ? "failed" : ""}` },
      h("button", {
        class: "ag-row",
        onclick: () => go(Transcript.route({ hub_id: s.hub_id, session_id: s.session_id, agent_id: a.id })),
      },
        h("div", { class: "ag-top" },
          h("span", { class: "a-type" }, a.agent_type),
          h("span", { class: "a-desc" }, a.description || ""),
          h("span", { class: "a-state" }, state ? h("i") : null, state),
          timeSpan(a.started_ms, a.ended_ms)),
        h("div", { class: "ag-sub" },
          h("span", { class: "ag-model" }, modelName(a.model)),
          out ? h("span", { class: "ag-out" }, out) : null,
          meter(a.context),
          share(a))),
      a.children.length ? h("ul", { class: "agents" }, level(s, a.children, `${s.hub_id}/${s.session_id}/${a.id}`)) : null);
  }

  // The live agents by rank, then the finished ones under one row; `id` keys the row's open state.
  function level(s, list, id) {
    const sorted = order(list);
    const done = sorted.filter((a) => rank(a) === 2);
    return [...sorted.filter((a) => rank(a) < 2).map((a) => agentRow(s, a)), done.length ? doneGroup(s, done, id) : null];
  }

  // The agents of one level whose whole subtree has finished, under one row closed by default.
  function doneGroup(s, done, id) {
    const open = opened.has(id);
    const n = done.reduce((n, a) => n + 1 + count(a), 0);
    return h("li", { class: `ag-done ${open ? "open" : ""}` },
      h("button", {
        class: "ag-done-row",
        "aria-expanded": String(open),
        onclick: () => {
          if (open) opened.delete(id); else opened.add(id);
          render();
        },
      }, h("span", { class: "chev" }, "›"), `${n} done`),
      open ? h("ul", { class: "agents" }, done.map((a) => agentRow(s, a))) : null);
  }

  function tree(s) {
    return h("ul", { class: "agents ag-tree" }, ...level(s, s.tree, `${s.hub_id}/${s.session_id}`));
  }

  function render() {
    const screen = $("agents");
    if (screen.hidden || !key) return;
    if (pressing) { pending = true; return; }
    const s = board.sessions.find((x) => x.hub_id === key.hub_id && x.session_id === key.session_id);
    if (!s) {
      $("ag-title").textContent = "";
      $("ag-state").replaceChildren();
      $("ag-body").replaceChildren();
      return;
    }
    const [cls, label] = sessionState(s);
    $("ag-title").textContent = s.project;
    $("ag-state").className = `state ${cls}`;
    $("ag-state").replaceChildren(h("i"), label);
    const parts = [leadRow(s), ...Running.groups(s)];
    if (s.tree.length) parts.push(tree(s));
    $("ag-body").replaceChildren(...parts);
  }

  function routed(hash) {
    key = parse(hash);
    $("agents").hidden = !key;
    clearInterval(timer);
    timer = key ? setInterval(tick, 1000) : null;
    render();
  }

  // Only the running times move; the rows stay, so a tap across a tick isn't lost.
  function tick() {
    if ($("agents").hidden) return;
    const now = Date.now();
    for (const t of $("ag-body").querySelectorAll(".ag-time:not([data-end])")) {
      t.textContent = span(now - Number(t.dataset.start));
    }
  }

  $("agents").addEventListener("pointerdown", () => { pressing = true; });
  const lifted = () => {
    if (!pressing) return;
    pressing = false;
    if (pending) { pending = false; setTimeout(render, 0); }
  };
  document.addEventListener("pointerup", lifted);
  document.addEventListener("pointercancel", lifted);

  // The session's model and effort in words; the model alone while the effort isn't known.
  const modelLine = (s) => [s.model_label, s.model_label && s.effort].filter(Boolean).join(" · ");

  // The set_model action for what was picked and differs from what runs; null when nothing does.
  // Each model has its own effort, so one picked along with a new model is always sent.
  // A pick is a model's id or an effort level, null where nothing was picked.
  function modelChange(s, pick) {
    const model = pick.model && (s.controls.models.find((m) => m.id === pick.model) || {}).label !== s.model_label
      ? pick.model : null;
    const effort = pick.effort && (model || pick.effort !== s.effort) ? pick.effort : null;
    if (!model && !effort) return null;
    return { type: "set_model", ...(model ? { model } : {}), ...(effort ? { effort } : {}) };
  }

  // Whether a composer text asks for the picker.
  const pickerCommand = (text) => /^\/(model|effort)(\s|$)/.test(text.trim());

  return { route, routed, render, tick, meter, find, plan, halves, order, rank, modelLine, modelChange, pickerCommand };
})();
