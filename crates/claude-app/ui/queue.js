// The review queue: the section on the home screen, the queue screen (#queue, #queue/open,
// #queue/history), one item (#item/<hub>/<id>). The Rust side (src/queue.rs) merges every hub's queue and sends it as `board.queue`: `unseen`, `open` and
// `history`, each item with its hub, project name, whether it can be answered, and what is in
// flight or refused.
"use strict";

// `512 B`, `240 KB`, `1.5 MB` (the TUI's wording).
function humanSize(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.ceil(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

// `1 file`, `3 files`; null for an item with none.
function fileCount(it) {
  const n = (it.files || []).length;
  if (!n) return null;
  return n === 1 ? "1 file" : `${n} files`;
}

// A download the Rust side is still working on.
function isDownloading(d) {
  return !!d && (d.state === "running" || d.state === "saving");
}

// Floored as in src/downloads.rs, so 100% means every byte is there.
function downloadPercent(d) {
  return d.size ? Math.floor(Math.min(d.got, d.size) * 100 / d.size) : 100;
}

// What a download's progress bar says: `42%`, then `Saving…`.
function progressText(d) {
  return d.state === "saving" ? "Saving…" : `${downloadPercent(d)}%`;
}

// Images up to this size show inline (`MAX_QUEUE_IMAGE` in src/lib.rs); the rest download.
const QUEUE_IMAGE_MAX = 20 * 1000 * 1000;

function isInlineImage(file) {
  return String(file.media_type || "").startsWith("image/") && file.size <= QUEUE_IMAGE_MAX;
}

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
    const files = fileCount(it);
    return [
      h("div", { class: "q-top" },
        h("span", { class: `q-kind k-${KINDS[it.kind] || "other"}` }, KINDS[it.kind] || "item"),
        h("span", { class: "q-project" }, it.project_name),
        files ? h("span", { class: "q-count" }, files) : null,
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
          h("div", { class: "q-list card" }, q.unseen.map(swipeRow))]
        : [h("p", { class: "empty" }, "Nothing to review.")];
    } else if (tab === "open") {
      body = q.open.length
        ? [h("div", { class: "q-list card" }, q.open.map((it) => plainRow(it, {
          button: h("button", {
            class: "q-done", id: `open-done-${keyOf(it)}`, "data-item": keyOf(it), disabled: !!it.pending,
            onclick: () => mark(it, "done"),
          }, it.pending === "done" ? "…" : "Done"),
        })))]
        : [h("p", { class: "empty" }, "No open actions.")];
    } else {
      body = q.history.length
        ? [h("p", { class: "hint" }, "Cleared items are kept for 48 hours."),
          h("div", { class: "q-list card muted" }, q.history.map((it) => plainRow(it, { line: how(it) })))]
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

  // The files of an item: thumbnails for images, rows with a Download button for the rest.
  const imageLoads = new Map(); // item key + file id -> the promise of its data: URL
  const downloads = new Map(); // item key + file id -> the Rust side's view of its download

  const fileKey = (it, file) => `${keyOf(it)}/${file.id}`;
  const downloadKey = (d) => `${d.hub_id}/${d.item_id}/${d.file_id}`;

  function imageNode(it, file, index) {
    const label = file.label || file.name;
    const k = fileKey(it, file);
    const box = h("button", { class: "img-thumb q-thumb", "aria-label": `Open ${label}` },
      h("span", { class: "q-thumb-note" }, "Loading…"));
    let load = imageLoads.get(k);
    if (!load) {
      load = invoke("queue_image", { hubId: it.hub_id, itemId: it.id, index });
      imageLoads.set(k, load);
      load.catch(() => imageLoads.delete(k));
    }
    load.then((url) => {
      box.replaceChildren(h("img", { src: url, alt: "" }));
      box.classList.add("loaded");
      box.onclick = () => Viewer.open(url, { label, name: file.name });
    }, (e) => {
      box.classList.add("failed");
      box.replaceChildren(h("span", { class: "q-thumb-note" }, String(e)));
      box.disabled = true;
    });
    return h("div", { class: "q-file q-file-image", "data-file": file.id }, box,
      h("span", { class: "q-file-name" }, label));
  }

  function downloadNode(it, file, index) {
    const k = fileKey(it, file);
    const state = downloads.get(k);
    const busy = isDownloading(state);
    // Sets the width, so that the button and the bar that replaces it are the same size.
    const sizer = h("span", { class: "q-download-sizer" }, "Download");
    const go = busy
      ? h("div", {
        class: "q-opt-btn q-download q-progress", role: "progressbar", tabindex: "-1",
        "aria-label": `Downloading ${file.name}`, "aria-valuemin": 0, "aria-valuemax": 100,
      }, h("i", { class: "q-progress-fill" }), sizer, h("span", { class: "q-progress-text" }))
      : h("button", {
        class: "q-opt-btn q-download",
        onclick: () => {
          if (!isDownloading(downloads.get(k))) downloads.delete(k);
          invoke("queue_download", { hubId: it.hub_id, itemId: it.id, index }).then(
            (text) => toast(String(text)),
            (e) => {
              toast(String(e));
              // A download the Rust side started has told of its own end.
              if (!downloads.has(k)) {
                onDownload({ hub_id: it.hub_id, item_id: it.id, file_id: file.id, state: "failed", note: String(e) });
              }
            },
          );
        },
      }, sizer, h("span", {}, "Download"));
    const row = h("div", { class: "q-file", "data-file": file.id },
      h("div", { class: "q-file-info" },
        h("span", { class: "q-file-name" }, file.name),
        h("span", { class: "q-file-size" }, humanSize(file.size)),
        file.label ? h("span", { class: "q-file-label" }, file.label) : null,
        !busy && state && state.note
          ? h("span", { class: `q-file-note ${state.state === "failed" ? "error" : ""}` }, state.note)
          : null),
      go);
    if (busy) paintProgress(row, state);
    return row;
  }

  function paintProgress(row, d) {
    const bar = row.querySelector(".q-progress");
    const text = progressText(d);
    bar.querySelector(".q-progress-text").textContent = text;
    bar.querySelector(".q-progress-fill").style.transform = `scaleX(${downloadPercent(d) / 100})`;
    bar.setAttribute("aria-valuetext", text);
    if (d.state === "saving") bar.removeAttribute("aria-valuenow");
    else bar.setAttribute("aria-valuenow", downloadPercent(d));
    row.querySelector(".q-file-size").textContent = `${humanSize(d.got)} of ${humanSize(d.size)}`;
  }

  function drawnRow(d) {
    const item = $("item-body").querySelector(".q-item");
    if (!item || item.dataset.item !== `${d.hub_id}/${d.item_id}`) return null;
    return [...item.querySelectorAll(".q-file")].find((row) => row.dataset.file === d.file_id) || null;
  }

  // Bytes arriving repaint the bar; a new state replaces that file's row.
  function onDownload(d) {
    const k = downloadKey(d);
    const before = downloads.get(k);
    downloads.set(k, d);
    const row = drawnRow(d);
    if (!row) return;
    if (isDownloading(d) && before && before.state === d.state) {
      paintProgress(row, d);
      return;
    }
    const it = find(d.hub_id, d.item_id);
    const index = it ? (it.files || []).findIndex((f) => f.id === d.file_id) : -1;
    if (index < 0) return;
    const next = downloadNode(it, it.files[index], index);
    const focused = row.contains(document.activeElement);
    row.replaceWith(next);
    if (focused) next.querySelector(".q-download").focus({ preventScroll: true });
  }

  // The downloads from before this page loaded; one heard of since is newer.
  function loadDownloads(list) {
    for (const d of list) if (!downloads.has(downloadKey(d))) onDownload(d);
  }

  function filesNode(it) {
    const files = it.files || [];
    if (!files.length) return null;
    return h("div", { class: "q-files" }, files.map((f, i) => (isInlineImage(f) ? imageNode(it, f, i) : downloadNode(it, f, i))));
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

  let focusedFor = null; // the item whose default option took the focus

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
      id: "item-text", rows: 3, placeholder: "Your answer",
      disabled: !on, spellcheck: "true",
    });
    const isDefault = (o) => it.default != null && o === it.default;
    const defaultIsOption = (it.options || []).some(isDefault);
    box.value = drafts.has(key) ? drafts.get(key) : defaultIsOption || !it.default ? "" : it.default;
    box.addEventListener("input", () => drafts.set(key, box.value));
    const form = h("div", { class: `q-answer ${on ? "" : "off"}`, id: "item-answer" },
      it.default ? h("p", { class: "q-default" }, `Default: ${it.default}`) : null,
      it.options && it.options.length
        ? h("div", { class: "q-options" }, it.options.map((o, i) =>
          h("button", { class: `q-opt-btn ${isDefault(o) ? "is-default" : ""}`, id: `item-opt-${i}`, disabled: !on, onclick: () => send(o) },
            o, isDefault(o) ? h("span", { class: "q-default-tag" }, "default") : null)))
        : null,
      box,
      h("button", { class: "primary", id: "item-send", disabled: !on, onclick: () => send(box.value) },
        it.pending === "answer" ? "Sending…" : "Send"));
    const preselected = form.querySelector(".is-default");
    if (on && preselected && focusedFor !== key) {
      focusedFor = key;
      setTimeout(() => { if (preselected.isConnected) preselected.focus(); }, 0);
    }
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
    const active = document.activeElement;
    const held = active && active.matches(".q-download") ? active.closest(".q-file").dataset.file : null;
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
        filesNode(it),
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
    if (held) {
      const again = $("item-body").querySelector(`.q-file[data-file="${CSS.escape(held)}"] .q-download`);
      if (again) again.focus({ preventScroll: true });
    }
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

  return { onBoard, onDownload, loadDownloads, tick, routed, hasItems, linkHash };
})();
