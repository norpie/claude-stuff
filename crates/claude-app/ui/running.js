// What a session still has running in the background and its cron jobs: the state word for an idle
// lead that has work going, the one-line strip for the session's header, and the `Running` and
// `Scheduled` cards of the agents screen. The data is the board's session view (`tasks`, `crons`,
// `agents`). Built on the page's `h` and `since`.
"use strict";

const Running = (() => {
  // Entries (`<hub>/<session>/<t|c>:<id>`) the user opened to read their whole text; kept for the
  // app's life, and dropped once the entry is gone.
  const opened = new Set();

  // Control characters and line breaks read as spaces, as they do in the terminal client.
  const flat = (text) => String(text == null ? "" : text).replace(/[\u0000-\u001f\u007f]/g, " ").trim();

  const busy = (list) => (list || []).some((a) => a.busy || busy(a.children));

  // The word for a live, connected session whose own turn is idle: an agent is busy, or a task runs.
  function state(s) {
    if (!s.live || !s.connected || s.ended || s.busy) return null;
    if (busy(s.agents)) return ["run-agents", "agents working"];
    if ((s.tasks || []).length) return ["run-tasks", "tasks running"];
    return null;
  }

  const titleOf = (t) => flat(t.description) || flat(t.command) || flat(t.kind) || t.id;

  // The task started last; without start times, the last of the list.
  function newest(tasks) {
    let best = tasks[tasks.length - 1];
    let at = -Infinity;
    for (const t of tasks) {
      if (t.started_ms != null && t.started_ms >= at) { best = t; at = t.started_ms; }
    }
    return best;
  }

  // One line: the newest task, `+N` for the others, and the number of cron jobs after a clock. It
  // sits inside a button, so it holds nothing to tap.
  function strip(s) {
    const tasks = s.tasks || [];
    const crons = s.crons || [];
    if (!tasks.length && !crons.length) return null;
    return h("span", { class: "run-strip" },
      tasks.length ? h("span", { class: "run-now" }, titleOf(newest(tasks))) : null,
      tasks.length > 1 ? h("span", { class: "run-more" }, `+${tasks.length - 1}`) : null,
      crons.length
        ? h("span", { class: "run-cron" },
          h("span", { class: "run-clock", role: "img", "aria-label": "cron jobs" }),
          String(crons.length))
        : null);
  }

  const keyOf = (s, id) => `${s.hub_id}/${s.session_id}/${id}`;

  // An entry cut to a line each, opened by a tap on the element itself: the class flips there, so
  // the board's next render finds it in `opened` and draws it the same.
  function entry(s, id, lines) {
    const key = keyOf(s, id);
    const open = opened.has(key);
    return h("button", {
      class: `run-entry ${open ? "open" : ""}`,
      "aria-expanded": String(open),
      onclick: (e) => {
        const el = e.currentTarget;
        const now = el.classList.toggle("open");
        el.setAttribute("aria-expanded", String(now));
        if (now) opened.add(key); else opened.delete(key);
      },
    }, ...lines);
  }

  function taskEntry(s, t) {
    const meta = [flat(t.kind), t.started_ms != null ? `since ${since(t.started_ms)}` : ""].filter(Boolean).join(" · ");
    const command = flat(t.command);
    return entry(s, `t:${t.id}`, [
      h("span", { class: "run-title" }, titleOf(t)),
      meta ? h("span", { class: "run-meta" }, meta) : null,
      command && command !== flat(t.description) ? h("span", { class: "run-cmd" }, command) : null,
    ]);
  }

  function cronEntry(s, c) {
    const words = flat(c.words);
    const next = c.next_ms != null ? since(c.next_ms) : "";
    let meta;
    if (c.recurring) meta = next ? `${words} · next ${next}` : words;
    else meta = `once · ${next || words}`;
    return entry(s, `c:${c.id}`, [
      h("span", { class: "run-title" }, flat(c.prompt) || words),
      h("span", { class: "run-meta" }, meta),
    ]);
  }

  function card(title, entries) {
    return h("section", { class: "card run-card" },
      h("div", { class: "card-head" }, h("h2", {}, title)),
      h("div", { class: "run-list" }, ...entries));
  }

  // The cards with entries, `Running` before `Scheduled`; none for a session with neither.
  function groups(s) {
    const tasks = s.tasks || [];
    const crons = s.crons || [];
    const present = new Set([...tasks.map((t) => keyOf(s, `t:${t.id}`)), ...crons.map((c) => keyOf(s, `c:${c.id}`))]);
    const prefix = keyOf(s, "");
    for (const key of [...opened]) {
      if (key.startsWith(prefix) && !present.has(key)) opened.delete(key);
    }
    const out = [];
    if (tasks.length) out.push(card("Running", tasks.map((t) => taskEntry(s, t))));
    if (crons.length) out.push(card("Scheduled", crons.map((c) => cronEntry(s, c))));
    return out;
  }

  return { state, strip, groups };
})();
