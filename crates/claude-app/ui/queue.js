// The review queue: the section on the home screen, the queue screen (#queue, #queue/open,
// #queue/history), one item (#item/<hub>/<id>) and the quiet hours setting. The Rust side
// (src/queue.rs) merges every hub's queue and sends it as `board.queue`: `unseen`, `open` and
// `history`, each item with its hub, project name, whether it can be answered, and what is in
// flight or refused.
"use strict";

const Queue = (() => {
  const enc = encodeURIComponent;
  const dec = decodeURIComponent;
  const EMPTY = { unseen: [], open: [], history: [], last_opened_ms: null };
  const HOME_ROWS = 5;
  // A swipe past this share of the row's width counts.
  const SWIPE_AT = 0.35;
  // Finger travel that turns a touch into a swipe rather than a tap.
  const SLOP = 8;
  const KINDS = { done: "done", problem: "problem", action: "action", decision: "decision" };
  const WHY = {
    no_session: "no session of that project is running on its machine",
    not_decision: "only a decision takes an answer",
    not_action: "only an action can be marked done",
    bad_answer: "the answer must be 1 to 4000 characters",
    unknown_item: "the hub no longer has that item",
    unsupported: "that hub is too old for this",
  };

  let q = EMPTY;
  let hubs = [];
  let dragging = false;
  let stale = false;
  let route = null; // { screen: "queue", tab } | { screen: "item", hub, id }
  let itemDrawn = "";
  let drawnKey = "";
  const drafts = new Map(); // item key -> text typed in the answer box

  const keyOf = (it) => `${it.hub_id}/${it.id}`;
  const all = () => [...q.unseen, ...q.open, ...q.history];
  const find = (hub, id) => all().find((it) => it.hub_id === hub && it.id === id);
  const itemHash = (it) => `#item/${enc(it.hub_id)}/${enc(it.id)}`;
  const why = (r) => {
    const code = String(r || "").replace(/^refused: /, "");
    return WHY[code] || code;
  };
  const count = (n, one, many) => (n === 1 ? `1 ${one}` : `${n} ${many}`);
  const leave = () => { if (history.length <= 1) location.hash = ""; else history.back(); };
  // replaceChildren would write a null part out as the text "null".
  const fill = (el, ...parts) => el.replaceChildren(...parts.filter((p) => p != null && p !== false));

  function mark(it, how) {
    invoke("queue_mark", { hubId: it.hub_id, itemId: it.id, mark: how }).catch((e) => toast(String(e)));
  }

  // ---- rows ----

  function rowBody(it) {
    const first = (it.lines || [])[0];
    return [
      h("div", { class: "q-top" },
        h("span", { class: `q-kind k-${KINDS[it.kind] || "other"}` }, KINDS[it.kind] || "item"),
        h("span", { class: "q-project" }, it.project_name),
        it.pending ? h("span", { class: "q-age" }, "sending…") : h("span", { class: "q-age" }, ago(it.updated_ms))),
      h("div", { class: "q-title" }, it.title),
      first ? h("div", { class: "q-first" }, first) : null,
      it.new_lines && it.new_lines.length ? h("div", { class: "q-new" }, "updated") : null,
    ];
  }

  // A row of the queue: tap to open, swipe right for seen, left for the back of the queue.
  function swipeRow(it) {
    const row = h("div", { class: "q-row", "data-item": keyOf(it) }, rowBody(it));
    const wrap = h("div", { class: "q-swipe", id: `q-${keyOf(it)}`, "data-item": keyOf(it), "data-kind": it.kind },
      h("div", { class: "q-behind" }, h("span", { class: "q-tick" }, "✓ Seen"), h("span", { class: "q-back" }, "To the back ↻")),
      row);
    let x0 = 0, y0 = 0, dx = 0, id = null, swiping = false, moved = false;
    row.addEventListener("pointerdown", (e) => {
      if (it.pending) return;
      id = e.pointerId; x0 = e.clientX; y0 = e.clientY; dx = 0; swiping = false; moved = false;
    });
    row.addEventListener("pointermove", (e) => {
      if (e.pointerId !== id) return;
      const mx = e.clientX - x0;
      const my = e.clientY - y0;
      if (!swiping) {
        if (Math.abs(mx) < SLOP || Math.abs(mx) < Math.abs(my)) return;
        swiping = true;
        moved = true;
        dragging = true;
        row.setPointerCapture(id);
        row.style.transition = "none";
      }
      dx = mx;
      row.style.transform = `translateX(${dx}px)`;
      wrap.classList.toggle("to-seen", dx > 0);
      wrap.classList.toggle("to-back", dx < 0);
    });
    const finish = (e) => {
      if (e.pointerId !== id) return;
      id = null;
      if (!swiping) return;
      swiping = false;
      const far = Math.abs(dx) > row.offsetWidth * SWIPE_AT;
      row.style.transition = "transform .15s ease-out";
      if (far && e.type === "pointerup") {
        row.style.transform = `translateX(${dx > 0 ? 110 : -110}%)`;
        mark(it, dx > 0 ? "seen" : "back");
      } else {
        row.style.transform = "";
      }
      dragging = false;
      setTimeout(() => { if (stale) { stale = false; renderAll(); } }, 180);
    };
    row.addEventListener("pointerup", finish);
    row.addEventListener("pointercancel", finish);
    row.addEventListener("click", () => {
      if (moved) { moved = false; return; }
      location.hash = itemHash(it);
    });
    return wrap;
  }

  function plainRow(it, extra) {
    return h("div", { class: "q-plain", "data-item": keyOf(it), id: `q-${keyOf(it)}` },
      h("button", { class: "q-row", "data-item": keyOf(it), onclick: () => { location.hash = itemHash(it); } },
        rowBody(it), extra && extra.line ? h("div", { class: "q-how" }, extra.line) : null),
      extra && extra.button ? extra.button : null);
  }

  function how(it) {
    const at = it.cleared_ms ? since(it.cleared_ms) : "";
    if (it.answer) return `answered “${it.answer.text}” · ${at}`;
    if (it.done_ms) return `done${it.done_by ? ` by ${it.done_by}` : ""} · ${at}`;
    return `seen · ${at}`;
  }

  // ---- the home section ----

  function renderHome() {
    const root = $("review");
    if (!root) return;
    const { unseen, open, history } = q;
    if (!unseen.length && !open.length && !history.length) {
      root.replaceChildren();
      return;
    }
    const links = [];
    if (unseen.length > HOME_ROWS) links.push(h("button", { class: "text-btn", id: "review-all", onclick: () => { location.hash = "#queue"; } }, `All ${unseen.length} ›`));
    if (open.length) links.push(h("button", { class: "text-btn", id: "review-open", onclick: () => { location.hash = "#queue/open"; } }, `Open (${open.length})`));
    if (history.length) links.push(h("button", { class: "text-btn", id: "review-history", onclick: () => { location.hash = "#queue/history"; } }, "History"));
    fill(root,
      h("div", { class: "review-head" },
        h("span", { class: "review-title" }, "To review"),
        h("span", { class: "review-count" }, unseen.length ? String(unseen.length) : "nothing waiting")),
      h("div", { class: "q-list" }, unseen.slice(0, HOME_ROWS).map(swipeRow)),
      links.length ? h("div", { class: "review-links" }, links) : null);
  }

  const hasItems = () => !!(q.unseen.length || q.open.length || q.history.length);

  // ---- the queue screen ----

  function renderQueueScreen() {
    const tab = route && route.screen === "queue" ? route.tab : null;
    if (!tab) return;
    const tabs = [["queue", "Queue", q.unseen.length], ["open", "Open", q.open.length], ["history", "History", q.history.length]];
    $("rq-tabs").replaceChildren(...tabs.map(([id, label, n]) =>
      h("button", {
        class: `u-tab ${id === tab ? "on" : ""}`,
        id: `rq-tab-${id}`,
        onclick: () => location.replace(id === "queue" ? "#queue" : `#queue/${id}`),
      }, n ? `${label} (${n})` : label)));
    let body;
    if (tab === "queue") {
      body = q.unseen.length
        ? [h("p", { class: "hint" }, "Swipe right when you have seen an item, left to send it to the back."),
          h("div", { class: "q-list" }, q.unseen.map(swipeRow))]
        : [h("p", { class: "empty" }, "Nothing to review.")];
    } else if (tab === "open") {
      body = q.open.length
        ? [h("div", { class: "q-list" }, q.open.map((it) => plainRow(it, {
          button: h("button", {
            class: "q-done", id: `open-done-${keyOf(it)}`, "data-item": keyOf(it), disabled: !!it.pending,
            onclick: () => mark(it, "done"),
          }, it.pending === "done" ? "…" : "Done"),
        })))]
        : [h("p", { class: "empty" }, "No open actions.")];
    } else {
      body = q.history.length
        ? [h("p", { class: "hint" }, "Cleared items are kept for 48 hours."),
          h("div", { class: "q-list muted" }, q.history.map((it) => plainRow(it, { line: how(it) })))]
        : [h("p", { class: "empty" }, "Nothing cleared in the last 48 hours.")];
    }
    $("rq-body").replaceChildren(...body);
  }

  // ---- one item ----

  function linkNode(l) {
    const label = l.label || l.target;
    if (/^https?:\/\//i.test(l.target)) {
      return h("button", {
        class: "q-link text-btn", style: "text-align: left", "data-url": l.target,
        onclick: () => invoke("open_url", { url: l.target }).catch((e) => toast(String(e))),
      }, label);
    }
    return h("div", { class: "q-link path" },
      l.label ? h("span", {}, l.label) : null, h("code", {}, l.target));
  }

  function startLine(it) {
    const out = h("p", { class: "q-start-note", id: "item-start-note" });
    const go = h("button", {
      class: "text-btn", id: "item-start",
      onclick: async () => {
        out.textContent = "";
        try {
          const ok = await NewSession.startAt(it.hub_id, it.project.path);
          if (!ok) out.textContent = `${it.project.path} isn't under ${it.hub_machine}'s roots.`;
        } catch (e) { out.textContent = String(e); }
      },
    }, "Start a session there ›");
    return h("div", { class: "q-start" },
      h("p", { class: "q-nosession" }, `No session of ${it.project_name} on ${it.hub_machine}`), go, out);
  }

  function answerForm(it) {
    const key = keyOf(it);
    const on = it.can_answer && it.pending !== "answer";
    const send = (text) => {
      text = text.trim();
      if (!text) return;
      drafts.delete(key);
      invoke("queue_answer", { hubId: it.hub_id, itemId: it.id, text }).catch((e) => toast(String(e)));
    };
    const box = h("textarea", {
      id: "item-text", rows: 3, placeholder: it.default ? `Default: ${it.default}` : "Your answer",
      disabled: !on, spellcheck: "true",
    });
    box.value = drafts.get(key) || "";
    box.addEventListener("input", () => drafts.set(key, box.value));
    const form = h("div", { class: `q-answer ${on ? "" : "off"}`, id: "item-answer" },
      it.default ? h("p", { class: "q-default" }, `Default: ${it.default}`) : null,
      it.options && it.options.length
        ? h("div", { class: "q-options" }, it.options.map((o, i) =>
          h("button", { class: "q-opt-btn", id: `item-opt-${i}`, disabled: !on, onclick: () => send(o) }, o)))
        : null,
      box,
      h("button", { class: "primary", id: "item-send", disabled: !on, onclick: () => send(box.value) },
        it.pending === "answer" ? "Sending…" : "Send"));
    return h("div", { class: "q-answer-wrap" }, form, it.can_answer || it.answer ? null : startLine(it));
  }

  function renderItem() {
    if (!route || route.screen !== "item") return;
    const it = find(route.hub, route.id);
    const sig = JSON.stringify([it, hubs.length]);
    if (sig === itemDrawn) return;
    itemDrawn = sig;
    if (!it) {
      $("item-body").replaceChildren(h("section", { class: "card" }, h("p", { class: "empty" }, "That item isn't in the queue, or its machine hasn't answered yet.")));
      return;
    }
    const cleared = !!it.cleared_ms;
    const isOpen = it.kind === "action" && it.seen_ms && !cleared;
    const newLines = new Set(it.new_lines || []);
    const buttons = [];
    if (!it.seen_ms && !cleared) {
      buttons.push(h("button", { class: "primary", id: "item-seen", disabled: !!it.pending, onclick: () => { mark(it, "seen"); leave(); } }, "Seen"));
      buttons.push(h("button", { class: "q-ghost", id: "item-back", disabled: !!it.pending, onclick: () => { mark(it, "back"); leave(); } }, "To the back"));
    }
    if (isOpen) {
      buttons.push(h("button", { class: "primary", id: "item-done", disabled: !!it.pending, onclick: () => { mark(it, "done"); leave(); } }, "Done"));
    }
    fill($("item-body"),
      h("section", { class: "card q-item", "data-item": keyOf(it) },
        h("div", { class: "q-top" },
          h("span", { class: `q-kind k-${KINDS[it.kind] || "other"}` }, KINDS[it.kind] || "item"),
          h("span", { class: "q-project" }, it.project_name),
          h("span", { class: "q-age" }, it.hub_machine)),
        h("h2", { class: "q-item-title", id: "item-title" }, it.title),
        (it.lines || []).map((line, i) =>
          h("p", { class: `q-line ${newLines.has(i) ? "is-new" : ""}` }, newLines.has(i) ? h("span", { class: "q-newtag" }, "new") : null, line)),
        it.links && it.links.length ? h("div", { class: "q-links" }, it.links.map(linkNode)) : null,
        h("div", { class: "q-meta" },
          `posted ${ago(it.posted_ms)}`,
          it.updates > 0 ? ` · ${count(it.updates, "update", "updates")}, the last ${ago(it.updated_ms)}` : "",
          it.machine && it.machine !== it.hub_machine ? ` · from ${it.machine}` : ""),
        cleared ? h("p", { class: "q-how" }, how(it)) : null,
        it.pending && it.pending !== "answer" ? h("p", { class: "q-pending" }, "sending…") : null,
        it.refused ? h("p", { class: "status error", id: "item-refused" }, `Refused: ${why(it.refused)}`) : null),
      it.kind === "decision" && !cleared ? h("section", { class: "card" }, answerForm(it)) : null,
      it.kind === "decision" && it.answer ? h("section", { class: "card" }, h("p", { class: "q-how" }, `Answered “${it.answer.text}” from ${it.answer.by}`)) : null,
      buttons.length ? h("div", { class: "q-actions", id: "item-actions" }, buttons) : null);
  }

  // ---- drawing ----

  function renderAll() {
    renderHome();
    renderQueueScreen();
    renderItem();
  }

  // The board changed.
  function onBoard(queue, hubList) {
    const key = JSON.stringify([queue, (hubList || []).length]);
    if (key === drawnKey) return;
    drawnKey = key;
    q = queue || EMPTY;
    hubs = hubList || [];
    if (dragging) { stale = true; return; }
    renderAll();
  }

  // Relative times age without an update.
  function tick() {
    if (dragging) return;
    drawnKey = "";
    if (!$("item").contains(document.activeElement)) itemDrawn = "";
    renderAll();
  }

  // ---- routes ----

  const atHome = (hash) => hash === "" || hash === "#";

  function parse(hash) {
    let m = /^#queue(?:\/(open|history))?$/.exec(hash);
    if (m) return { screen: "queue", tab: m[1] || "queue" };
    m = /^#item\/([^/]+)\/([^/]+)$/.exec(hash);
    if (m) return { screen: "item", hub: dec(m[1]), id: dec(m[2]) };
    return null;
  }

  let lastSeenOn = false;
  function opened() {
    if (document.visibilityState === "visible") invoke("queue_opened").catch(() => {});
  }

  // Called on every route; true when the hash is one of this module's screens.
  function routed(hash) {
    route = parse(hash);
    $("queue").hidden = !(route && route.screen === "queue");
    $("item").hidden = !(route && route.screen === "item");
    itemDrawn = "";
    renderQueueScreen();
    renderItem();
    const on = !!route || atHome(hash);
    if (on) opened();
    lastSeenOn = on;
    return !!route;
  }

  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible" && lastSeenOn) opened();
  });

  // claude-app://queue[/<hub>/<item>]
  function linkHash(url) {
    const parts = url.pathname.split("/").filter(Boolean).map(dec);
    return parts.length >= 2 ? `#item/${enc(parts[0])}/${enc(parts[1])}` : "#queue";
  }

  // ---- quiet hours ----

  const quiet = () => ({
    on: $("quiet-on").checked,
    start: $("quiet-start").value,
    end: $("quiet-end").value,
  });

  async function loadSettings() {
    try {
      const s = await invoke("settings");
      $("quiet-on").checked = s.quiet.on;
      $("quiet-start").value = s.quiet.start;
      $("quiet-end").value = s.quiet.end;
    } catch (e) { toast(String(e)); }
  }

  async function saveSettings() {
    const quietNow = quiet();
    if (!quietNow.start || !quietNow.end) { toast("Pick both times."); loadSettings(); return; }
    try {
      await invoke("set_settings", { settings: { quiet: quietNow } });
    } catch (e) { toast(String(e)); loadSettings(); }
  }

  for (const id of ["quiet-on", "quiet-start", "quiet-end"]) $(id).addEventListener("change", saveSettings);
  loadSettings();

  return { onBoard, tick, routed, hasItems, linkHash };
})();
