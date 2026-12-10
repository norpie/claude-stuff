"use strict";

// The usage window. In the app the data comes from Rust (the `view` command, then `view` events);
// in the design study (design/usage-window/) from window.VIEW in data.js.

const NS = "http://www.w3.org/2000/svg";
// After this long without a reading the dot turns amber: the daemon polls every 5 minutes.
const STALE_MS = 15 * 60000;
const WEEK_MS = 7 * 24 * 3600000;

const SKELETON = `
  <header class="titlebar">
    <span class="mark" aria-hidden="true"></span>
    <h1>Usage</h1>
    <span class="live" id="live"><span class="live-dot"></span><span id="live-text"></span></span>
  </header>

  <section class="hero" id="hero"></section>

  <section class="card chart-card">
    <div class="card-head">
      <h2 id="chart-title">This window, by model</h2>
      <div class="nav">
        <button class="nav-btn" id="prev" aria-label="Previous window">‹</button>
        <span class="nav-label" id="window-label"></span>
        <button class="nav-btn" id="next" aria-label="Next window">›</button>
      </div>
    </div>
    <div class="legend" id="legend"></div>
    <div class="plot" id="plot">
      <svg id="chart" role="img" aria-label="Cumulative usage per model"></svg>
      <svg id="strip" role="img" aria-label="Usage per hour"></svg>
      <div class="tip" id="tip" hidden></div>
    </div>
  </section>

  <section class="split">
    <div class="card">
      <h2>Projects</h2>
      <ol class="bars" id="projects"></ol>
    </div>
    <div class="card">
      <h2>Pace</h2>
      <dl class="facts" id="facts"></dl>
    </div>
  </section>`;
document.getElementById("win").innerHTML = SKELETON;

// The data drawn now; set by receive().
let V, H, S, NOW, STEP, FROM, MODELS = [];
let error = null;

// Color follows the model, in the order the palette was validated for adjacency.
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

// ---- formatting
// A share of a usage limit, to a tenth of a percent: "0%" for none, "<0.1%" for one that would round to 0.0.
function fmtPct(v) {
  if (v == null) return "–";
  if (!(v > 0)) return "0%";
  const s = v.toFixed(1);
  return s === "0.0" ? "<0.1%" : `${s}%`;
}
const dayFmt = new Intl.DateTimeFormat(undefined, { weekday: "short" });
const dateFmt = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const timeFmt = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
const whenFmt = new Intl.DateTimeFormat(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" });
function ago(t) {
  const m = Math.round((NOW - new Date(t)) / 60000);
  if (m < 1) return "just now";
  if (m < 60) return `${m} min ago`;
  return `${Math.floor(m / 60)} h ${m % 60} min ago`;
}
function until(t) {
  const m = Math.max(0, Math.round((new Date(t) - NOW) / 60000));
  const d = Math.floor(m / 1440), h = Math.floor((m % 1440) / 60), mm = m % 60;
  if (d) return `${d} d ${h} h`;
  if (h) return `${h} h ${mm} min`;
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

// ---- header and hero
function renderHeader() {
  const live = document.getElementById("live");
  const text = document.getElementById("live-text");
  if (error) {
    live.className = "live error";
    text.textContent = "No data";
    return;
  }
  const old = NOW - new Date(S.fetched_at) > STALE_MS;
  live.className = `live ${S.status === "ok" && old ? "stale" : S.status}`;
  const by = S.shared?.snapshot_from ? ` by ${S.shared.snapshot_from}` : "";
  text.textContent =
    S.status === "ok" ? `Read ${ago(S.fetched_at)}${by}` : `${S.status === "stale" ? "Stale" : "Error"} · ${ago(S.fetched_at)}`;
}

function renderHero() {
  const hero = document.getElementById("hero");
  hero.replaceChildren();
  const limits = S.snapshot?.limits ?? [];
  const all = limits.find((l) => l.kind === "weekly_all");
  const f = S.forecasts?.weekly_all;
  if (!all) {
    hero.append(el("div", { class: "empty" }, "No reading yet."));
    return;
  }
  const [label, num, meter] = limitRow("Weekly · all models", all, f);
  const side = el("div", { class: "hero-side" });
  const resets = f?.resets_at ?? f?.until ?? all.resets_at;
  const l1 = el("div");
  l1.append("Resets in ", el("strong", {}, until(resets)));
  const l2 = el("div", {}, whenFmt.format(new Date(resets)));
  side.append(l1, l2);
  hero.append(label, num, side, meter);

  for (const l of limits) {
    if (l.kind === "weekly_all") continue;
    const key = l.model ? `${l.kind}:${l.model}` : l.kind;
    const lf = S.forecasts?.[key];
    const left = l.model && f?.excluded?.includes(l.model.toLowerCase()) ? " · left out of the forecast above" : "";
    const row = limitRow(`${l.model ? `Weekly · ${l.model}` : l.label}${left}`, l, lf);
    row[0].classList.add("next");
    row[1].classList.add("wide");
    hero.append(...row);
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

  const pace = evenPace(l, f);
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
  return [label, num, meter];
}

// Where a weekly limit would be now if its window were used evenly: the share of the window passed.
function evenPace(l, f) {
  if (l.kind !== "weekly_all" && l.kind !== "weekly_scoped") return null;
  const resets = f?.resets_at ?? f?.until ?? l.resets_at;
  if (!resets) return null;
  const left = new Date(resets) - NOW;
  return Math.max(0, Math.min(100, 100 * (1 - left / WEEK_MS)));
}

// ---- the window chart
// The window shown; null follows the current one.
let win = null;
const shown = () => win ?? H.windows.length - 1;
// The last pointer position over the plot, while the pointer is there.
let hover = null;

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
  const rest = series(H.elsewhere ?? []);
  const other = rest.cum[rest.cum.length - 1] >= 0.05 ? rest : null;
  const readings = (H.readings.weekly_all ?? [])
    .map(([t, p]) => [new Date(t), p])
    .filter(([t]) => t >= start && t <= end);
  return { start, end, stop, times, rows, else: other, readings };
}

function renderLegend(d) {
  const lg = document.getElementById("legend");
  lg.replaceChildren();
  for (const r of d.rows) {
    const s = el("span");
    const i = el("i");
    i.style.background = colorOf(r.m.id);
    s.append(i, r.m.name, " ", el("b", {}, fmtPct(r.cum[r.cum.length - 1])));
    lg.append(s);
  }
  if (d.else) {
    const s = el("span", {
      class: "else",
      title: "Usage the limit counted that the logs here don't explain: claude.ai, other machines",
    });
    s.append(el("i"), "Elsewhere", " ", el("b", {}, fmtPct(d.else.cum[d.else.cum.length - 1])));
    lg.append(s);
  }
  if (d.readings.length) {
    const s = el("span", { class: "ref" });
    s.append(el("i"), "Measured");
    lg.append(s);
  }
  if (shown() === H.windows.length - 1 && S.forecasts?.weekly_all?.state === "projected") {
    const s = el("span", { class: "fc" });
    s.append(el("i"), "Forecast");
    lg.append(s);
  }
}

function renderNav() {
  const w = H.windows[shown()];
  const s = new Date(w.start), e = new Date(+new Date(w.end) - 60000);
  const label = `${dateFmt.format(s)} – ${dateFmt.format(e)}`;
  document.getElementById("window-label").textContent = label;
  document.getElementById("chart-title").textContent =
    shown() === H.windows.length - 1 ? "This window, by model" : "Earlier window, by model";
  document.getElementById("prev").disabled = shown() === 0;
  document.getElementById("next").disabled = shown() === H.windows.length - 1;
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
    const h = dx[i] / 3;
    d += `C${(p[i][0] + h).toFixed(1)},${(p[i][1] + t[i] * h).toFixed(1)} ` +
      `${(p[i + 1][0] - h).toFixed(1)},${(p[i + 1][1] - t[i + 1] * h).toFixed(1)} ` +
      `${p[i + 1][0].toFixed(1)},${p[i + 1][1].toFixed(1)}`;
  }
  return d;
}

function niceMax(v) {
  if (v <= 100) return 100;
  return Math.ceil(v / 25) * 25;
}

function renderChart() {
  const w = H.windows[shown()];
  const d = windowData(w);
  renderLegend(d);
  renderNav();
  renderProjects(); // before measuring: in one column its height changes the chart's

  const chart = document.getElementById("chart");
  const strip = document.getElementById("strip");
  chart.replaceChildren();
  strip.replaceChildren();
  const W = chart.clientWidth, Hc = chart.clientHeight, Hs = strip.clientHeight;
  const pad = { l: 30, r: 8, t: 8, b: 20 };
  const x = (t) => pad.l + ((+t - +d.start) / (+d.end - +d.start)) * (W - pad.l - pad.r);

  const isCurrent = shown() === H.windows.length - 1;
  const f = S.forecasts?.weekly_all;
  const showForecast = isCurrent && f?.state === "projected";
  const top = d.rows.reduce((a, r) => a + r.cum[r.cum.length - 1], 0) + (d.else?.cum[d.else.cum.length - 1] ?? 0);
  const maxRead = d.readings.reduce((a, [, p]) => Math.max(a, p), 0);
  const ymax = niceMax(Math.max(top, maxRead));
  const y = (v) => pad.t + (1 - v / ymax) * (Hc - pad.t - pad.b);

  // grid and y axis
  const grid = svg("g", { class: "grid" }), axis = svg("g", { class: "axis" });
  for (let v = 0; v <= ymax; v += 25) {
    grid.append(svg("line", { x1: pad.l, x2: W - pad.r, y1: y(v), y2: y(v) }));
    const t = svg("text", { x: pad.l - 6, y: y(v) + 3.5, "text-anchor": "end" });
    t.textContent = v === 0 ? "0" : `${v}%`;
    axis.append(t);
  }
  // day ticks at local midnight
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
  const defs = svg("defs");
  const hatch = svg("pattern", { id: "hatch-else", width: 5, height: 5, patternUnits: "userSpaceOnUse", patternTransform: "rotate(45)" });
  const hatchLine = svg("line", { x1: 0, y1: 0, x2: 0, y2: 5 });
  hatchLine.style.stroke = "var(--elsewhere)";
  hatchLine.style.strokeWidth = "1.1";
  hatch.append(hatchLine);
  defs.append(hatch);
  chart.append(defs);
  for (const { r, lo, hi, other } of layers) {
    if (other) {
      const dpath = `M${pts(hi).join("L")}L${pts(lo).reverse().join("L")}Z`;
      const tint = svg("path", { d: dpath });
      tint.style.fill = "var(--elsewhere)";
      tint.style.fillOpacity = "0.10";
      chart.append(tint, svg("path", { d: dpath, fill: "url(#hatch-else)" }));
      continue;
    }
    const c = colorOf(r.m.id);
    const area = svg("path", {
      d: `M${pts(hi).join("L")}L${pts(lo).reverse().join("L")}Z`,
      fill: c, "fill-opacity": "var(--fill-alpha)",
    });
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

  // forecast from now to the reset, with the spread
  // the limit blocks use at 100%, so both stop there, at the forecast's own crossing times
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
  const sl = svg("text", { x: pad.l - 6, y: 10, "text-anchor": "end", class: "axis" });
  sl.textContent = "/h";
  sl.style.fill = "var(--ink-3)";
  sl.style.font = "10.5px var(--sans)";
  strip.append(sl);

  // hover
  const cross = svg("line", { class: "cross", y1: pad.t, y2: Hc - pad.b, visibility: "hidden" });
  chart.append(cross);
  const tip = document.getElementById("tip");
  const plot = document.getElementById("plot");
  plot.onpointerleave = () => { hover = null; tip.hidden = true; cross.setAttribute("visibility", "hidden"); };
  plot.onpointermove = (ev) => {
    hover = ev;
    const rect = chart.getBoundingClientRect();
    const px = ev.clientX - rect.left;
    if (px < pad.l || px > W - pad.r || d.times.length < 2) return plot.onpointerleave();
    let i = 0, best = Infinity;
    d.times.forEach((t, k) => { const dd = Math.abs(x(t) - px); if (dd < best) { best = dd; i = k; } });
    const t = d.times[i];
    cross.setAttribute("x1", x(t)); cross.setAttribute("x2", x(t));
    cross.setAttribute("visibility", "visible");
    tip.replaceChildren(el("div", { class: "tip-time" }, whenFmt.format(t)));
    let total = 0;
    if (d.else) {
      const row = el("div", { class: "tip-row" });
      const sw = el("i"); sw.className = "else-sw";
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
    const left = x(t) + 12 + tw > W ? x(t) - tw - 12 : x(t) + 12;
    tip.style.left = `${left}px`;
    tip.style.top = `${pad.t + 4}px`;
  };
  // Keep the readout up across the updates that redraw the chart.
  if (hover) plot.onpointermove(hover);
}

function renderProjects() {
  const ol = document.getElementById("projects");
  ol.replaceChildren();
  const list = H.windows[shown()].projects.filter((p) => p.value >= 0.05).slice(0, 5);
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

function renderFacts() {
  const dl = document.getElementById("facts");
  dl.replaceChildren();
  const f = S.forecasts?.weekly_all;
  const add = (k, v) => dl.append(el("dt", {}, k), el("dd", {}, v));
  if (f?.state === "projected") {
    add("Now", `${fmtPct(f.pace_per_hour ?? 0)}/h`);
    add("At this pace", f.pace_crosses_at ? `100% ${whenFmt.format(new Date(f.pace_crosses_at))}` : "stays under");
    add("Expected", f.crosses_at ? `100% ${whenFmt.format(new Date(f.crosses_at))}` : "stays under");
    add("Headroom", fmtPct(Math.max(0, 100 - f.expected_at_reset)));
    add("Elsewhere", fmtPct(f.elsewhere));
    add("Method", `${f.method}, ${f.profile_windows} wk`);
  } else {
    dl.append(el("dd", { class: "empty" }, "No forecast."));
  }
}

// ---- data in

function render() {
  const w = document.getElementById("win");
  w.classList.toggle("failed", !!error);
  renderHeader();
  if (error) {
    const hero = document.getElementById("hero");
    hero.replaceChildren(el("div", { class: "empty" }, error));
    return;
  }
  renderHero();
  renderFacts();
  renderChart();
}

function receive(p) {
  if (p.error) {
    error = p.error;
  } else {
    // A reply to the first call can come after a newer event.
    if (V && new Date(p.view.generated_at) < new Date(V.generated_at)) return;
    error = null;
    V = p.view;
    H = V.history;
    S = V.state;
    NOW = new Date(V.generated_at);
    STEP = H.step_seconds * 1000;
    FROM = new Date(H.from);
    MODELS = [...H.models].sort((a, b) => slotOf(a.id) - slotOf(b.id));
    if (win != null && win >= H.windows.length - 1) win = null;
  }
  render();
}

document.getElementById("prev").onclick = () => {
  const n = H.windows.length;
  const cur = win ?? n - 1;
  if (cur > 0) { win = cur - 1; renderChart(); }
};
document.getElementById("next").onclick = () => {
  const n = H.windows.length;
  const cur = win ?? n - 1;
  if (cur < n - 1) { win = cur + 1 === n - 1 ? null : cur + 1; renderChart(); }
};
// The chart's height follows the window (it fills what the rest leaves), so redraw on its size.
let drawnSize = "";
new ResizeObserver(() => {
  const c = document.getElementById("chart");
  const size = c ? `${c.clientWidth}x${c.clientHeight}` : "";
  if (size !== drawnSize && V && !error) { drawnSize = size; renderChart(); }
}).observe(document.body);
window.addEventListener("resize", () => { if (V && !error) renderChart(); });
window.usageWindow = { render };

(async () => {
  const T = window.__TAURI__;
  if (T) {
    await T.event.listen("view", (e) => receive(e.payload));
    receive(await T.core.invoke("view"));
    // The window is hidden until now; animation frames don't run while it is, so wait only for
    // the fonts (or a moment), and let the window's background colour cover the first paint.
    await Promise.race([document.fonts.ready, new Promise((r) => setTimeout(r, 300))]);
    T.core.invoke("ready");
  } else if (window.VIEW) {
    receive({ view: window.VIEW });
  } else {
    receive({ error: "No data: run design/usage-window/export.sh." });
  }
})();

