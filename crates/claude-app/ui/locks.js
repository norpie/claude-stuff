// The machines' locks: the line on the home screen and the locks screen (#locks). The Rust side
// (src/locks.rs) sends the `locks` event: per machine its resources with holders and waiters, and
// its landings. Ages come from the phone's clock against each run's `since_ms`.
"use strict";

const Locks = (() => {
  let data = { machines: [] };
  let visible = false;
  let timer = null;

  // 45 s, 12 min, 1 h 05 min
  function dur(ms) {
    const s = Math.max(0, Math.floor(ms / 1000));
    if (s < 60) return `${s} s`;
    const m = Math.floor(s / 60);
    if (m < 60) return `${m} min`;
    return `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} min`;
  }

  const isLong = (run, now) => run.long_at_ms != null && now >= run.long_at_ms;

  const holdText = (run, now) => `${dur(now - run.since_ms)}${isLong(run, now) ? " · long" : ""}`;

  // What the home line says of one machine, as segments of text; `long` marks the ones to colour.
  function summary(m, now) {
    if (!m.reachable) return [{ text: "offline", long: false }];
    if (m.updated_ms == null) return [{ text: "no reading yet", long: false }];
    const out = [];
    let waiting = 0;
    const next = [];
    for (const r of m.resources) {
      waiting += r.waiters.length;
      for (const run of r.holders) {
        const what = [run.repo, run.mode].filter(Boolean).join(" ");
        out.push({ text: `${r.label}: ${what} ${holdText(run, now)}`, long: isLong(run, now) });
      }
      const first = r.waiters.find((w) => w.place === 1);
      if (first) {
        const what = [first.repo, first.mode].filter(Boolean).join(" ");
        next.push({ text: `${r.label} next: ${what}`, long: false });
      }
    }
    if (!out.length) out.push({ text: "idle", long: false });
    out.push(...next);
    if (waiting) out.push({ text: `${waiting} waiting`, long: false });
    const n = m.landings.length;
    if (n) out.push({ text: `${n} landing${n > 1 ? "s" : ""}`, long: false });
    return out;
  }

  function renderHome() {
    const line = $("locks-line");
    line.hidden = !data.machines.length;
    if (!data.machines.length) return;
    const now = Date.now();
    line.replaceChildren(...data.machines.map((m) => {
      const segs = summary(m, now);
      const kids = [];
      segs.forEach((s, i) => {
        if (i) kids.push(" · ");
        kids.push(h("span", { class: s.long ? "long" : null }, s.text));
      });
      return h("div", { class: "lk-row" }, h("span", { class: "lk-m" }, m.machine), h("span", { class: "lk-sum" }, kids));
    }));
  }

  // ---- the screen

  const durEl = (run, holder) => h("span", {
    class: "lk-dur",
    "data-since": run.since_ms,
    "data-long-at": holder && run.long_at_ms != null ? run.long_at_ms : null,
  }, holder ? holdText(run, Date.now()) : dur(Date.now() - run.since_ms));

  function runRow(m, run, holder) {
    const session = run.session_id
      ? h("button", {
        class: "lk-link",
        onclick: () => go(Transcript.route({ hub_id: m.hub_id, session_id: run.session_id })),
      }, run.session)
      : h("span", { class: "lk-session" }, run.session);
    const long = holder && isLong(run, Date.now());
    return h("div", { class: `lk-run${long ? " long" : ""}` },
      h("div", { class: "lk-top" },
        run.place_text ? h("span", { class: "lk-place" }, run.place_text) : null,
        h("span", { class: "lk-repo" }, run.repo), session,
        run.mode ? h("span", { class: "lk-mode" }, run.mode) : null,
        run.first ? h("span", { class: "lk-mode" }, "first") : null, durEl(run, holder)),
      h("div", { class: "lk-cmd" }, run.command));
  }

  function landingRow(m, run) {
    return h("div", { class: "lk-run" },
      h("div", { class: "lk-top" }, h("span", { class: "lk-repo" }, run.repo),
        run.session_id
          ? h("button", {
            class: "lk-link",
            onclick: () => go(Transcript.route({ hub_id: m.hub_id, session_id: run.session_id })),
          }, run.session)
          : h("span", { class: "lk-session" }, run.session),
        durEl(run, false)),
      h("div", { class: "lk-cmd" }, `${run.branch} · ${run.step}`));
  }

  function resourceBlock(m, r) {
    const kids = [h("h3", {}, r.label)];
    for (const run of r.holders) kids.push(runRow(m, run, true));
    const placed = r.waiters.filter((w) => w.place != null);
    const unordered = r.waiters.filter((w) => w.place == null);
    if (placed.length) {
      const together = placed.some((w) => w.together);
      kids.push(h("div", { class: "lk-sub" },
        `Waiting, in order${together ? " (builds at one place start together)" : ""}`));
      for (const run of placed) kids.push(runRow(m, run, false));
    }
    if (unordered.length) {
      kids.push(h("div", { class: "lk-sub" },
        placed.length ? "Not in order (older workflow-lock)" : "Waiting (no set order)"));
      for (const run of unordered) kids.push(runRow(m, run, false));
    }
    if (!r.holders.length && !r.waiters.length) kids.push(h("div", { class: "lk-free" }, "free"));
    return h("div", { class: "lk-res" }, kids);
  }

  function machineCard(m) {
    const kids = [h("div", { class: "card-head" }, h("h2", {}, m.machine),
      m.reachable ? null : h("span", { class: "lk-off" }, "offline"))];
    if (m.updated_ms == null) kids.push(h("div", { class: "lk-free" }, "no reading yet"));
    for (const r of m.resources) kids.push(resourceBlock(m, r));
    if (m.landings.length) {
      kids.push(h("div", { class: "lk-res" }, h("h3", {}, "Landings"), m.landings.map((l) => landingRow(m, l))));
    }
    return h("section", { class: "card lk-machine" }, kids);
  }

  function renderScreen() {
    if (!visible) return;
    const body = $("lk-body");
    if (!data.machines.length) {
      body.replaceChildren(h("p", { class: "hint" }, "No paired hub reports locks."));
      return;
    }
    body.replaceChildren(...data.machines.map(machineCard));
  }

  // Only the ages move, so a tap across a tick isn't lost to a new button.
  function tickScreen() {
    const now = Date.now();
    for (const t of $("lk-body").querySelectorAll(".lk-dur")) {
      const longAt = t.dataset.longAt;
      const run = { long_at_ms: longAt === undefined ? null : Number(longAt), since_ms: Number(t.dataset.since) };
      const long = isLong(run, now);
      t.textContent = longAt === undefined ? dur(now - run.since_ms) : holdText(run, now);
      t.parentElement.parentElement.classList.toggle("long", long);
    }
  }

  function receive(view) {
    data = view;
    renderHome();
    renderScreen();
  }

  function routed(hash) {
    visible = hash === "#locks";
    $("locks").hidden = !visible;
    clearInterval(timer);
    timer = visible ? setInterval(tickScreen, 1000) : null;
    renderScreen();
  }

  function tick() {
    renderHome();
  }

  $("locks-line").addEventListener("click", () => { location.hash = "#locks"; });

  return { receive, routed, tick, dur, isLong, summary, render: renderScreen };
})();
