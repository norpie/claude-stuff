// Plan usage: the line on the home screen and the usage screen (#usage). The Rust side
// (src/usage.rs) sends the readings to show, the freshest per account, as the `usage` event; each
// is the desktop usage window's payload, and the drawing below is that window's
// (crates/claude-usage-app/ui/app.js), fitted to a phone: the page scrolls, the chart has a
// fixed height, and the readout follows a finger and stays after it lifts.
"use strict";

const Usage = (() => {
  const NS = "http://www.w3.org/2000/svg";
  // After this long without a reading the dot turns amber: the daemon polls every 5 minutes.
  const STALE_MS = 15 * 60000;
  const WEEK_MS = 7 * 24 * 3600000;
  const WHY = {
    off: "its hub reads no usage",
    no_daemon: "no usage daemon",
    read_failed: "its hub couldn't read the daemon's figures",
  };

  let data = { entries: [], shown: [] };
  let account = 0; // the index in data.shown on screen
  let picked = null; // the hub whose account was picked, kept when the order of accounts changes
  let visible = false;
  let changed = () => {};

  // The reading drawn now; set by use(). NOW is when the hub read it: the series end there.
  let V, H, S, NOW, STEP, FROM, MODELS = [];

  const SLOTS = [
    { test: (id) => id.includes("opus"), v: "--m-opus" },
    { test: (id) => id === "claude-fable-5-2", v: "--m-fable" },
    { test: (id) => id.includes("fable"), v: "--m-fable-old" },
    { test: (id) => id.includes("haiku"), v: "--m-haiku" },
    { test: (id) => id.includes("sonnet"), v: "--m-sonnet" },
  ];
  const slotOf = (id) => {
    const i = SLOTS.findIndex((s) => s.test(id));
    return i < 0 ? SLOTS.length : i;
  };
  const colorOf = (id) => `var(${SLOTS[slotOf(id)]?.v ?? "--m-other"})`;

  // ---- formatting; relative times are from the phone's clock
  const dayFmt = new Intl.DateTimeFormat(undefined, { weekday: "short" });
  const dateFmt = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
  const timeFmt = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
  const whenFmt = new Intl.DateTimeFormat(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" });
  function since(t) {
    const m = Math.round((Date.now() - new Date(t)) / 60000);
    if (m < 1) return "just now";
    if (m < 60) return `${m} min ago`;
    if (m < 1440) return `${Math.floor(m / 60)} h ${m % 60} min ago`;
    return `${Math.floor(m / 1440)} d ago`;
  }
  function until(t) {
    const m = Math.max(0, Math.round((new Date(t) - Date.now()) / 60000));
    const d = Math.floor(m / 1440), hh = Math.floor((m % 1440) / 60), mm = m % 60;
    if (d) return `${d} d ${hh} h`;
    if (hh) return `${hh} h ${mm} min`;
    return `${mm} min`;
  }
  function el(tag, attrs = {}, text) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    if (text != null) e.textContent = text;
    return e;
  }
  function svg(tag, attrs = {}) {
    const e = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
    return e;
  }

  // ---- the home screen's line

  function weekly(view) {
    const s = view.state;
    const all = (s.snapshot?.limits ?? []).find((l) => l.kind === "weekly_all");
    return { s, all, f: s.forecasts?.weekly_all };
  }

  // Where a weekly limit would be now if its window were used evenly: the share of the window passed.
  function evenPace(l, f, now) {
    if (l.kind !== "weekly_all" && l.kind !== "weekly_scoped") return null;
    const resets = f?.resets_at ?? f?.until ?? l.resets_at;
    if (!resets) return null;
    const left = new Date(resets) - now;
    return Math.max(0, Math.min(100, 100 * (1 - left / WEEK_MS)));
  }

  // The reading of one hub's account: the weekly all-models limit's figure and even pace, and the
  // Fable weekly limit's when it has one; null without a reading.
  function week(hubId) {
    const entry = data.entries.find((e) => e.hub_id === hubId);
    const view = entry?.shown == null ? null : data.shown[entry.shown]?.view;
    if (!view) return null;
    const limits = view.state.snapshot?.limits ?? [];
    const figure = (l, f) => ({
      percent: f?.state === "projected" ? f.current : l.percent,
      pace: evenPace(l, f, Date.now()),
    });
    const all = limits.find((l) => l.kind === "weekly_all");
    if (!all) return null;
    const out = figure(all, view.state.forecasts?.weekly_all);
    const fable = limits.find((l) => l.kind === "weekly_scoped" && /fable/i.test(l.model ?? ""));
    if (fable) out.fable = figure(fable, view.state.forecasts?.[`weekly_scoped:${fable.model}`]);
    return out;
  }

  function homeRow(shown, named) {
    const { s, all, f } = weekly(shown.view);
    const row = el("div", { class: "uh-row" });
    if (!all) {
      row.append(el("span", { class: "uh-none" }, `No reading yet${named ? ` on ${shown.machine}` : ""}.`));
      return row;
    }
    const current = f?.state === "projected" ? f.current : all.percent;
    const num = el("span", { class: "uh-num" });
    num.append(fmtPct(current).slice(0, -1), el("span", { class: "uh-pct" }, "%"));
    if (f?.state === "projected") num.append(el("span", { class: "uh-proj" }, `→ ${fmtPct(Math.min(100, f.expected_at_reset))}`));
    const side = el("span", { class: "uh-side" });
    if (f?.state === "blocked") {
      side.append("blocked until ", el("strong", {}, timeFmt.format(new Date(f.until))));
    } else if (f?.state === "projected" && f.crosses_at) {
      side.append("runs out ", el("strong", {}, whenFmt.format(new Date(f.crosses_at))));
    } else {
      side.append("resets in ", el("strong", {}, until(f?.resets_at ?? all.resets_at)));
    }
    const label = el("span", { class: "uh-label" }, named ? `${shown.machine} · weekly` : "Weekly · all models");
    const stale = s.status !== "ok" || Date.now() - new Date(s.fetched_at) > STALE_MS;
    if (stale) label.append(el("span", { class: "uh-stale" }, ` · ${since(s.fetched_at)}`));
    const meter = el("span", { class: "uh-meter" });
    const fill = el("i");
    fill.style.width = `${Math.max(0, Math.min(100, current))}%`;
    meter.append(fill);
    if (f?.state === "projected") {
      const tick = el("b");
      tick.style.left = `calc(${Math.max(0, Math.min(100, f.expected_at_reset))}% - 1px)`;
      meter.append(tick);
    }
    const pace = evenPace(all, f, Date.now());
    if (pace != null) {
      const mark = el("b", { class: "meter-pace", title: `Even pace: ${fmtPct(pace)}` });
      mark.style.left = `calc(${Math.max(0, Math.min(100, pace))}% - 1px)`;
      meter.append(mark);
    }
    row.append(label, num, side, meter);
    return row;
  }

  function renderHome() {
    const line = $("usage-line");
    const heard = data.entries.filter((e) => e.role !== "unheard");
    line.hidden = !heard.length;
    if (!heard.length) return;
    if (data.shown.length) {
      line.className = "card usage-line";
      line.replaceChildren(...data.shown.map((s) => {
        const row = homeRow(s, data.shown.length > 1);
        row.onclick = () => pick(s.hub_id);
        return row;
      }));
    } else {
      line.className = "card usage-line off";
      const why = heard.map((e) => `${e.machine}: ${WHY[e.reason] ?? e.reason ?? "an ended week"}`).join("; ");
      const row = el("div", { class: "uh-row" });
      row.append(el("span", { class: "uh-none" }, `Usage unavailable. ${why}.`));
      line.replaceChildren(row);
    }
  }

  // ---- the usage screen

  function use(view) {
    V = view;
    H = V.history;
    S = V.state;
    NOW = new Date(V.generated_at);
    STEP = H.step_seconds * 1000;
    FROM = new Date(H.from);
    MODELS = [...H.models].sort((a, b) => slotOf(a.id) - slotOf(b.id));
  }

  function renderHeader() {
    const live = $("u-live");
    const text = $("u-live-text");
    if (!S) {
      live.className = "live error";
      text.textContent = "No data";
      return;
    }
    const old = Date.now() - new Date(S.fetched_at) > STALE_MS;
    live.className = `live ${S.status === "ok" && old ? "stale" : S.status}`;
    const by = S.shared?.snapshot_from ?? data.shown[account].machine;
    text.textContent = S.status === "ok"
      ? `Read ${since(S.fetched_at)} by ${by}`
      : `${S.status === "stale" ? "Stale" : "Error"} · ${since(S.fetched_at)}`;
  }

  function renderTabs() {
    const tabs = $("u-tabs");
    tabs.hidden = data.shown.length < 2;
    if (tabs.hidden) return;
    tabs.replaceChildren(...data.shown.map((s, i) => {
      const b = el("button", { class: `u-tab ${i === account ? "on" : ""}` }, s.machine);
      b.onclick = () => { if (account !== i) { pick(s.hub_id); renderScreen(); } };
      return b;
    }));
  }

  function renderHero() {
    const hero = $("u-hero");
    hero.replaceChildren();
    const { all, f } = weekly(V);
    const limits = S.snapshot?.limits ?? [];
    if (!all) {
      hero.append(el("div", { class: "empty" }, "No reading yet."));
      return;
    }
    const [label, num, meter, forecast] = limitRow("Weekly · all models", all, f);
    const side = el("div", { class: "hero-side" });
    const resets = f?.resets_at ?? f?.until ?? all.resets_at;
    const l1 = el("div");
    l1.append("Resets in ", el("strong", {}, until(resets)));
    const l2 = el("div", {}, whenFmt.format(new Date(resets)));
    side.append(l1, l2);
    hero.append(label, num, side, meter);
    if (forecast) hero.append(forecast);

    for (const l of limits) {
      if (l.kind === "weekly_all") continue;
      const key = l.model ? `${l.kind}:${l.model}` : l.kind;
      const lf = S.forecasts?.[key];
      const left = l.model && f?.excluded?.includes(l.model.toLowerCase()) ? " · left out of the forecast above" : "";
      const row = limitRow(`${l.model ? `Weekly · ${l.model}` : l.label}${left}`, l, lf);
      row[0].classList.add("next");
      row[1].classList.add("wide");
      hero.append(...row.filter(Boolean));
    }
  }

  // The label, the numbers and the meter of one limit, as children of the hero's grid.
  function limitRow(name, l, f) {
    const current = f?.state === "projected" ? f.current : l.percent;
    const label = el("div", { class: "hero-label" }, name);
    const num = el("div", { class: "hero-num" });
    num.append(fmtPct(current).slice(0, -1), el("span", { class: "pct" }, "%"));
    if (f?.state === "projected") {
      num.append(el("span", { class: "arrow" }, "→"), el("span", { class: "proj" }, fmtPct(Math.min(100, f.expected_at_reset))));
    } else if (f?.state === "blocked") {
      num.append(el("span", { class: "proj" }, `blocked until ${timeFmt.format(new Date(f.until))}`));
    }
    const pace = evenPace(l, f, NOW);
    const meter = el("div", { class: "meter", role: "img",
      "aria-label": `${fmtPct(current)} used, ${f?.expected_at_reset ? fmtPct(f.expected_at_reset) + " expected at reset" : ""}${pace == null ? "" : `, ${fmtPct(pace)} at an even pace`}` });
    const clamp = (v) => Math.max(0, Math.min(100, v));
    const fill = el("div", { class: "meter-fill" });
    fill.style.width = `${clamp(current)}%`;
    meter.append(fill);
    if (f?.state === "projected") {
      const p = el("div", { class: "meter-proj" });
      p.style.left = `${clamp(current)}%`;
      p.style.width = `${clamp(f.expected_at_reset) - clamp(current)}%`;
      const tick = el("div", { class: "meter-tick" });
      tick.style.left = `calc(${clamp(f.expected_at_reset)}% - 1px)`;
      meter.append(p, tick);
    }
    if (pace != null) {
      const mark = el("div", { class: "meter-pace", title: `Even pace: ${fmtPct(pace)}` });
      mark.style.left = `calc(${clamp(pace)}% - 1px)`;
      meter.append(mark);
    }
    const text = Forecast.line(f, (t) => whenFmt.format(new Date(t)));
    return [label, num, meter, text ? el("div", { class: "hero-forecast" }, text) : null];
  }

  // ---- the window chart
  // The window shown; null follows the current one.
  let win = null;
  const shownWin = () => win ?? H.windows.length - 1;
  // The last touch or pointer over the plot, kept so an update redraws the readout.
  let hover = null;
  // The chart's size as last drawn, whatever asked for the drawing.
  let drawnSize = "";
  const chartSize = () => `${$("u-chart").clientWidth}x${$("u-chart").clientHeight}`;

  function windowData(w) {
    const start = new Date(w.start), end = new Date(w.end);
    const stop = new Date(Math.min(end, NOW));
    const i0 = Math.max(0, Math.floor((start - FROM) / STEP));
    const i1 = Math.ceil((stop - FROM) / STEP);
    const times = [];
    for (let i = i0; i <= i1; i++) times.push(new Date(Math.max(+start, Math.min(+stop, +FROM + i * STEP))));
    const series = (values) => {
      const hourly = [], cum = [];
      let acc = 0;
      cum.push(0);
      for (let i = i0; i < i1; i++) {
        const v = values[i] ?? 0;
        hourly.push(v);
        acc += v;
        cum.push(acc);
      }
      return { hourly, cum };
    };
    const rows = MODELS.map((m) => ({ m, ...series(m.values) }))
      .filter((r) => r.cum[r.cum.length - 1] >= 0.05);
    // A hub from before the daemon kept elsewhere sends no series: no band then.
    const rest = series(H.elsewhere ?? []);
    const other = rest.cum[rest.cum.length - 1] >= 0.05 ? rest : null;
    const readings = (H.readings.weekly_all ?? [])
      .map(([t, p]) => [new Date(t), p])
      .filter(([t]) => t >= start && t <= end);
    return { start, end, stop, times, rows, else: other, readings };
  }

  function renderLegend(d) {
    const lg = $("u-legend");
    lg.replaceChildren();
    for (const r of d.rows) {
      const s = el("span");
      const i = el("i");
      i.style.background = colorOf(r.m.id);
      s.append(i, r.m.name, " ", el("b", {}, fmtPct(r.cum[r.cum.length - 1])));
      lg.append(s);
    }
    if (d.else) {
      const s = el("span", { class: "else" });
      s.append(el("i"), "Elsewhere", " ", el("b", {}, fmtPct(d.else.cum[d.else.cum.length - 1])));
      lg.append(s);
    }
    if (d.readings.length) {
      const s = el("span", { class: "ref" });
      s.append(el("i"), "Measured");
      lg.append(s);
    }
    if (shownWin() === H.windows.length - 1 && S.forecasts?.weekly_all?.state === "projected") {
      const s = el("span", { class: "fc" });
      s.append(el("i"), "Forecast");
      lg.append(s);
    }
  }

  function renderNav() {
    const w = H.windows[shownWin()];
    const s = new Date(w.start), e = new Date(+new Date(w.end) - 60000);
    $("u-window-label").textContent = `${dateFmt.format(s)} – ${dateFmt.format(e)}`;
    $("u-chart-title").textContent = shownWin() === H.windows.length - 1 ? "By model" : "Earlier";
    $("u-prev").disabled = shownWin() === 0;
    $("u-next").disabled = shownWin() === H.windows.length - 1;
  }

  // Fritsch–Carlson monotone cubic through the points (x increasing), as an SVG path.
  function monotonePath(p) {
    const n = p.length;
    if (n === 0) return "";
    if (n < 3) return `M${p.map((q) => q.map((v) => v.toFixed(1)).join(",")).join("L")}`;
    const dx = [], m = [];
    for (let i = 0; i < n - 1; i++) {
      dx.push(p[i + 1][0] - p[i][0]);
      m.push(dx[i] > 0 ? (p[i + 1][1] - p[i][1]) / dx[i] : 0);
    }
    const t = [m[0]];
    for (let i = 1; i < n - 1; i++) {
      if (m[i - 1] * m[i] <= 0) t.push(0);
      else {
        const w1 = 2 * dx[i] + dx[i - 1], w2 = dx[i] + 2 * dx[i - 1];
        t.push((w1 + w2) / (w1 / m[i - 1] + w2 / m[i]));
      }
    }
    t.push(m[n - 2]);
    let d = `M${p[0][0].toFixed(1)},${p[0][1].toFixed(1)}`;
    for (let i = 0; i < n - 1; i++) {
      const hh = dx[i] / 3;
      d += `C${(p[i][0] + hh).toFixed(1)},${(p[i][1] + t[i] * hh).toFixed(1)} ` +
        `${(p[i + 1][0] - hh).toFixed(1)},${(p[i + 1][1] - t[i + 1] * hh).toFixed(1)} ` +
        `${p[i + 1][0].toFixed(1)},${p[i + 1][1].toFixed(1)}`;
    }
    return d;
  }

  const niceMax = (v) => (v <= 100 ? 100 : Math.ceil(v / 25) * 25);

  function renderChart() {
    const w = H.windows[shownWin()];
    const d = windowData(w);
    renderLegend(d);
    renderNav();

    const chart = $("u-chart");
    const strip = $("u-strip");
    chart.replaceChildren();
    strip.replaceChildren();
    const W = chart.clientWidth, Hc = chart.clientHeight, Hs = strip.clientHeight;
    drawnSize = chartSize();
    const pad = { l: 30, r: 8, t: 8, b: 20 };
    const x = (t) => pad.l + ((+t - +d.start) / (+d.end - +d.start)) * (W - pad.l - pad.r);

    const isCurrent = shownWin() === H.windows.length - 1;
    const f = S.forecasts?.weekly_all;
    const showForecast = isCurrent && f?.state === "projected";
    const top = d.rows.reduce((a, r) => a + r.cum[r.cum.length - 1], 0) + (d.else?.cum[d.else.cum.length - 1] ?? 0);
    const maxRead = d.readings.reduce((a, [, p]) => Math.max(a, p), 0);
    const ymax = niceMax(Math.max(top, maxRead));
    const y = (v) => pad.t + (1 - v / ymax) * (Hc - pad.t - pad.b);

    const grid = svg("g", { class: "grid" }), axis = svg("g", { class: "axis" });
    for (let v = 0; v <= ymax; v += 25) {
      grid.append(svg("line", { x1: pad.l, x2: W - pad.r, y1: y(v), y2: y(v) }));
      const t = svg("text", { x: pad.l - 6, y: y(v) + 3.5, "text-anchor": "end" });
      t.textContent = v === 0 ? "0" : `${v}%`;
      axis.append(t);
    }
    const day = new Date(d.start);
    day.setHours(24, 0, 0, 0);
    for (; day < d.end; day.setDate(day.getDate() + 1)) {
      const xx = x(day);
      if (xx - pad.l < 14) continue;
      const t = svg("text", { x: xx, y: Hc - 5, "text-anchor": "middle" });
      t.textContent = dayFmt.format(day);
      axis.append(t);
      grid.append(svg("line", { x1: xx, x2: xx, y1: Hc - pad.b, y2: Hc - pad.b + 3 }));
    }
    chart.append(grid, axis);
    chart.append(svg("line", { class: "limit-line", x1: pad.l, x2: W - pad.r, y1: y(100), y2: y(100) }));

    // stacked areas, bottom first
    const base = d.times.map(() => 0);
    const layers = [];
    for (const r of d.rows) {
      const lo = [...base];
      r.cum.forEach((v, i) => (base[i] += v));
      layers.push({ r, lo, hi: [...base] });
    }
    if (d.else) {
      const lo = [...base];
      d.else.cum.forEach((v, i) => (base[i] += v));
      layers.push({ r: d.else, lo, hi: [...base], other: true });
    }
    const pts = (arr) => arr.map((v, i) => `${x(d.times[i]).toFixed(1)},${y(v).toFixed(1)}`);
    const hatch = svg("pattern", { id: "u-hatch-else", width: 5, height: 5, patternUnits: "userSpaceOnUse", patternTransform: "rotate(45)" });
    const hatchLine = svg("line", { x1: 0, y1: 0, x2: 0, y2: 5 });
    hatchLine.style.stroke = "var(--elsewhere)";
    hatchLine.style.strokeWidth = "1.1";
    hatch.append(hatchLine);
    const defs = svg("defs");
    defs.append(hatch);
    chart.append(defs);
    for (const { r, lo, hi, other } of layers) {
      const dpath = `M${pts(hi).join("L")}L${pts(lo).reverse().join("L")}Z`;
      if (other) {
        const tint = svg("path", { d: dpath });
        tint.style.fill = "var(--elsewhere)";
        tint.style.fillOpacity = "0.10";
        chart.append(tint, svg("path", { d: dpath, fill: "url(#u-hatch-else)" }));
        continue;
      }
      const area = svg("path", { d: dpath, fill: colorOf(r.m.id) });
      area.style.fillOpacity = "var(--fill-alpha)";
      chart.append(area);
    }
    // edges drawn after the fills, each with a surface-colored underlay for the gap between layers
    for (const { r, hi, other } of layers) {
      const dpath = `M${pts(hi).join("L")}`;
      chart.append(svg("path", { d: dpath, fill: "none", stroke: "var(--card)", "stroke-width": 3.5, "stroke-linejoin": "round" }));
      const edge = svg("path", { d: dpath, fill: "none", "stroke-width": other ? 1.25 : 1.75, "stroke-linejoin": "round" });
      if (other) {
        edge.style.stroke = "var(--elsewhere)";
        edge.setAttribute("stroke-dasharray", "4 3");
      } else {
        edge.setAttribute("stroke", colorOf(r.m.id));
      }
      chart.append(edge);
    }

    // readings: the API gives whole percents, so the line runs through the point where each step
    // happens, on a monotone curve that never dips or overshoots between them
    if (d.readings.length) {
      const knots = [d.readings[0]];
      for (let i = 1; i < d.readings.length; i++) {
        if (d.readings[i][1] !== d.readings[i - 1][1]) knots.push(d.readings[i]);
      }
      const last = d.readings[d.readings.length - 1];
      if (knots[knots.length - 1] !== last) knots.push(last);
      chart.append(svg("path", { class: "reading", d: monotonePath(knots.map(([t, v]) => [x(t), y(v)])) }));
    }

    // forecast from now to the reset, with the spread; both stop at 100%, at the forecast's own
    // crossing times
    if (showForecast) {
      const x0 = x(NOW), x1 = x(new Date(f.resets_at));
      const y0 = y(f.current);
      const y100 = y(100);
      const upper = f.upper_crosses_at
        ? `L${x(new Date(f.upper_crosses_at))},${y100}L${x1},${y100}`
        : `L${x1},${y(Math.min(100, f.expected_at_reset + f.spread))}`;
      const lower = Math.min(100, Math.max(f.current, f.expected_at_reset - f.spread));
      const band = svg("path", { class: "forecast-band", d: `M${x0},${y0}${upper}L${x1},${y(lower)}Z` });
      const end = f.crosses_at
        ? `${x(new Date(f.crosses_at))},${y100}`
        : `${x1},${y(Math.min(100, f.expected_at_reset))}`;
      chart.append(band, svg("path", { class: "forecast", d: `M${x0},${y0}L${end}` }));
      chart.append(svg("circle", { class: "now-dot", cx: x0, cy: y0, r: 4 }));
    }

    // the hourly strip
    const sy = (v, m) => Hs - (v / m) * (Hs - 2);
    const all = d.else ? [...d.rows, d.else] : d.rows;
    const totals = all[0]?.hourly.map((_, i) => all.reduce((a, r) => a + r.hourly[i], 0)) ?? [];
    const smax = Math.max(0.5, ...totals);
    for (let i = 0; i < totals.length; i++) {
      let acc = 0;
      const x0 = x(d.times[i]), x1 = x(d.times[i + 1]);
      const bw = Math.max(1, x1 - x0 - 1);
      for (const r of all) {
        const v = r.hourly[i];
        if (v <= 0) continue;
        const yTop = sy(acc + v, smax), yBot = sy(acc, smax);
        const seg = svg("rect", { x: x0, y: yTop, width: bw, height: Math.max(0.5, yBot - yTop), rx: 0.5 });
        if (r.m) seg.setAttribute("fill", colorOf(r.m.id));
        else seg.style.fill = "var(--elsewhere)";
        strip.append(seg);
        acc += v;
      }
    }
    strip.append(svg("line", { x1: pad.l, x2: W - pad.r, y1: Hs - 0.5, y2: Hs - 0.5, stroke: "var(--grid)" }));
    const sl = svg("text", { x: pad.l - 6, y: 10, "text-anchor": "end", class: "strip-label" });
    sl.textContent = "/h";
    strip.append(sl);

    // the readout: follows a mouse while it is over the plot, or a finger, staying where the
    // finger lifts until a tap outside the plot
    const cross = svg("line", { class: "cross", y1: pad.t, y2: Hc - pad.b, visibility: "hidden" });
    chart.append(cross);
    const tip = $("u-tip");
    const plot = $("u-plot");
    const hide = () => { hover = null; tip.hidden = true; cross.setAttribute("visibility", "hidden"); };
    plot.onpointerleave = (ev) => { if (ev.pointerType === "mouse") hide(); };
    plot.onpointerdown = plot.onpointermove = (ev) => {
      if (ev.pointerType === "mouse" || ev.type === "pointerdown" || ev.buttons || ev.pressure > 0) show(ev.clientX);
    };
    function show(clientX) {
      hover = clientX;
      const rect = chart.getBoundingClientRect();
      const px = clientX - rect.left;
      if (px < pad.l || px > W - pad.r || d.times.length < 2) return hide();
      let i = 0, best = Infinity;
      d.times.forEach((t, k) => { const dd = Math.abs(x(t) - px); if (dd < best) { best = dd; i = k; } });
      const t = d.times[i];
      cross.setAttribute("x1", x(t)); cross.setAttribute("x2", x(t));
      cross.setAttribute("visibility", "visible");
      tip.replaceChildren(el("div", { class: "tip-time" }, whenFmt.format(t)));
      let total = 0;
      if (d.else) {
        const row = el("div", { class: "tip-row" });
        const sw = el("i", { class: "else-sw" });
        const hour = i > 0 ? d.else.hourly[i - 1] : 0;
        row.append(sw, el("span", {}, "Elsewhere"), el("span", {}, fmtPct(d.else.cum[i])));
        if (hour > 0.05) row.append(el("small", {}, ` +${hour.toFixed(1)}`));
        tip.append(row);
      }
      for (const r of [...d.rows].reverse()) {
        const row = el("div", { class: "tip-row" });
        const sw = el("i"); sw.style.background = colorOf(r.m.id);
        const hour = i > 0 ? r.hourly[i - 1] : 0;
        row.append(sw, el("span", {}, r.m.name), el("span", {}, fmtPct(r.cum[i])));
        if (hour > 0.05) row.append(el("small", {}, ` +${hour.toFixed(1)}`));
        tip.append(row);
        total += r.cum[i];
      }
      const tr = el("div", { class: "tip-row total" });
      tr.append(el("i"), el("span", {}, "Claude Code here"), el("span", {}, fmtPct(total)));
      tip.append(tr);
      if (d.else) {
        const er = el("div", { class: "tip-row" });
        er.append(el("i"), el("span", {}, "With elsewhere"), el("span", {}, fmtPct(total + d.else.cum[i])));
        tip.append(er);
      }
      const rd = [...d.readings].reverse().find(([rt]) => rt <= t);
      if (rd) {
        const rr = el("div", { class: "tip-row" });
        rr.append(el("i"), el("span", {}, "Measured"), el("span", {}, fmtPct(rd[1])));
        tip.append(rr);
      }
      tip.hidden = false;
      const tw = tip.offsetWidth;
      const left = x(t) + 12 + tw > W ? Math.max(0, x(t) - tw - 12) : x(t) + 12;
      tip.style.left = `${left}px`;
      tip.style.top = `${pad.t + 4}px`;
    }
    renderChart.hide = hide;
    if (hover != null) show(hover);

    renderProjects();
  }

  function renderProjects() {
    const ol = $("u-projects");
    ol.replaceChildren();
    const list = H.windows[shownWin()].projects.filter((p) => p.value >= 0.05).slice(0, 5);
    if (!list.length) {
      ol.append(el("li", { class: "empty" }, "No usage in this window."));
      return;
    }
    const max = list[0].value;
    for (const p of list) {
      const li = el("li");
      const track = el("div", { class: "track" });
      const bar = el("span");
      bar.style.width = `${(p.value / max) * 100}%`;
      track.append(bar);
      li.append(el("span", { class: "name" }, p.name === "(unknown)" ? "Before projects were recorded" : p.name),
        el("span", { class: "val" }, fmtPct(p.value)), track);
      ol.append(li);
    }
  }

  // The board's sessions by their share of the week; the hub sends no account with a session, so
  // every account's tab shows them all.
  function renderSessions() {
    const box = $("u-sessions");
    const list = Board.byShare(typeof board !== "undefined" ? board.sessions : []);
    if (!list.length) {
      box.replaceChildren(el("p", { class: "empty" }, "No sessions with a share yet."));
      return;
    }
    box.replaceChildren(...list.map((s) => {
      const fable = (s.spend.total.scoped || []).find((x) => x.model === "Fable");
      const fig = (name, v) => {
        const b = el("span", { class: "u-fig" });
        b.append(el("i", {}, name), el("b", {}, v == null ? "" : fmtShare(v)));
        return b;
      };
      const row = el("button", { class: "u-sess" });
      row.onclick = () => { location.hash = Transcript.route(s); };
      const what = [s.name || s.branch].filter(Boolean).join("");
      const top = el("div", { class: "u-sess-top" });
      top.append(el("span", { class: "u-sess-project" }, s.project), what ? el("span", { class: "u-sess-name" }, what) : "");
      const figs = el("div", { class: "u-figs" });
      figs.append(fig("own", s.spend.own.all), fig("total", s.spend.total.all));
      figs.append(fig("Fable", fable ? fable.percent : null));
      row.append(top, el("div", { class: "u-sess-meta" }, s.machine || ""), figs);
      return row;
    }));
  }

  function renderFacts() {
    const dl = $("u-facts");
    dl.replaceChildren();
    const f = S.forecasts?.weekly_all;
    const add = (k, v) => dl.append(el("dt", {}, k), el("dd", {}, v));
    if (f?.state === "projected") {
      add("Now", `${fmtPct(f.pace_per_hour ?? 0)}/h`);
      add("At this pace", f.pace_crosses_at ? `100% ${whenFmt.format(new Date(f.pace_crosses_at))}` : "stays under");
      add("Expected", Forecast.expected(f, (t) => whenFmt.format(new Date(t))));
      if (!f.crosses_at && f.upper_crosses_at) add("Could run out", whenFmt.format(new Date(f.upper_crosses_at)));
      if (typeof f.daily_budget === "number") add("Daily budget", `${fmtPct(f.daily_budget)} a day`);
      add("Headroom", fmtPct(Math.max(0, 100 - f.expected_at_reset)));
      add("Elsewhere", fmtPct(f.elsewhere));
      add("Method", `${f.method}, ${f.profile_windows} wk`);
    } else {
      dl.append(el("dd", { class: "empty" }, "No forecast."));
    }
  }

  // What each machine's hub sent, and whether it is the reading shown.
  function renderSources() {
    const hubs = (typeof board !== "undefined" ? board.hubs : []);
    const online = (id) => hubs.find((x) => x.hub_id === id)?.status.state === "connected";
    $("u-sources").replaceChildren(...data.entries.map((e) => {
      let text, cls;
      const read = e.fetched_ms ? `read ${since(e.fetched_ms)}` : "";
      switch (e.role) {
        case "shown": cls = "connected"; text = `shown, ${read}`; break;
        case "older": cls = "connected"; text = `same account as ${data.shown[e.shown].machine}, ${read}`; break;
        case "ended": cls = ""; text = `an ended week, ${read}`; break;
        case "unavailable": cls = "disconnected"; text = `unavailable: ${WHY[e.reason] ?? e.reason}`; break;
        default: cls = ""; text = online(e.hub_id) ? "sent no usage; its hub may be older than usage" : "nothing yet; offline";
      }
      if (e.role !== "unheard" && !online(e.hub_id)) text += " · offline";
      const li = el("li", { class: `machine ${cls}` });
      const t = el("div", { class: "m-text" });
      t.append(el("div", { class: "m-name" }, e.machine), el("div", { class: "m-status" }, text));
      li.append(el("span", { class: "m-dot" }), t);
      return li;
    }));
  }

  // Shows the account of the hub's reading.
  function pick(hubId) {
    picked = hubId;
    const i = data.entries.find((e) => e.hub_id === hubId)?.shown ?? 0;
    if (i !== account) { account = i; win = null; hover = null; }
  }

  function renderScreen() {
    if (!visible) return;
    if (picked) pick(picked);
    if (account >= data.shown.length) { account = 0; win = null; }
    const has = data.shown.length > 0;
    $("usage").classList.toggle("failed", !has);
    renderTabs();
    renderSources();
    renderSessions();
    if (!has) {
      V = S = null;
      renderHeader();
      const heard = data.entries.filter((e) => e.role !== "unheard");
      $("u-hero").replaceChildren(el("div", { class: "empty" },
        heard.length ? "Usage unavailable" : "No machine has sent usage yet."));
      return;
    }
    const prev = V;
    use(data.shown[account].view);
    if (prev && prev.history.windows.length !== H.windows.length) win = null;
    if (win != null && win >= H.windows.length - 1) win = null;
    renderHeader();
    renderHero();
    renderFacts();
    renderChart();
  }

  function receive(view) {
    data = view;
    renderHome();
    renderScreen();
    changed();
  }

  function routed(hash) {
    const was = visible;
    visible = hash === "#usage";
    $("usage").hidden = !visible;
    if (visible && !was) { win = null; hover = null; $("u-tip").hidden = true; }
    renderScreen();
  }

  $("u-prev").onclick = () => {
    const cur = win ?? H.windows.length - 1;
    if (cur > 0) { win = cur - 1; renderChart(); }
  };
  $("u-next").onclick = () => {
    const n = H.windows.length;
    const cur = win ?? n - 1;
    if (cur < n - 1) { win = cur + 1 === n - 1 ? null : cur + 1; renderChart(); }
  };
  // A tap outside the plot puts the readout away.
  document.addEventListener("pointerdown", (ev) => {
    if (visible && renderChart.hide && !ev.target.closest("#u-plot")) renderChart.hide();
  });
  new ResizeObserver(() => {
    if (visible && V && chartSize() !== drawnSize) renderChart();
  }).observe($("u-chart"));
  $("usage-line").addEventListener("click", () => { location.hash = "#usage"; });

  // Relative times age without an update.
  function tick() {
    renderHome();
    if (visible && V) { renderHeader(); renderHero(); renderSources(); }
    if (visible) renderSessions();
  }

  return { receive, routed, tick, week, onChange: (fn) => { changed = fn; } };
})();
