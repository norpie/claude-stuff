// Helpers the page shares, and the transcript screen: a virtualized list of the items the Rust
// side sends (src/transcript.rs), and the question form.
"use strict";

const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);

// Builds an element; strings become text nodes, so nothing from a hub is parsed as HTML. The one
// exception is `html` (Markdown the Rust side rendered, with any markup in the text escaped).
function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === false || v == null) continue;
    if (k === "class") el.className = v;
    else if (k === "html") el.innerHTML = v;
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat()) {
    if (c == null || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

function ago(ms) {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} d ago`;
}

function waited(ms) {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return "under a minute";
  if (s < 3600) return `${Math.round(s / 60)} min`;
  if (s < 86400) return `${Math.round(s / 3600)} h`;
  return `${Math.round(s / 86400)} d`;
}

function clock(ms) {
  const d = new Date(ms);
  return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function toast(text, ms = 3500) {
  const t = $("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { t.hidden = true; }, ms);
}

const Transcript = (() => {
  const OVERSCAN = 900; // px rendered above and below the visible part
  const OLDER_AHEAD = 2; // screens from the top at which the next older page is asked for
  const scroller = $("t-scroll");
  const list = $("t-list");
  const topPad = h("div", { class: "t-pad" });
  const bottomPad = h("div", { class: "t-pad" });

  let key = null; // { hub_id, session_id, agent_id }
  let rev = 0;
  let head = null;
  let raw = []; // the hub's items
  let items = []; // what is shown: raw with its tool runs folded (Runs.rows)
  const runOpen = new Map(); // run id -> opened (true) or folded (false) by the user
  let inRun = new Set(); // ids of the tools shown under an open run
  const measured = new Map(); // item id -> measured height, kept while the item is folded away
  let heights = []; // of `items`: measured, or estimated until rendered
  let offsets = [0]; // offsets[i]: top of item i within the list; offsets[n]: the list's height
  let offsetsStale = true;
  const nodes = new Map(); // id -> { item, node }
  const expanded = new Set(); // ids of the tools, messages and reports shown open
  const forms = new Map(); // question id -> { pick: {question: Set(labels)}, other: {question: text}, otherOn: {question: bool} }
  let stick = true; // follow new items at the bottom
  let target = null; // a question id to scroll to once it is there
  let loaded = false;
  let unseen = 0;
  let frame = 0;
  let followNext = true;
  let askedAt = -1; // the rev an older page was last asked for at
  let onHead = () => {};

  function estimate(item) {
    if (Folds.foldable(item) && !expanded.has(item.id)) return item.agent_id && item.kind !== "prompt" ? 64 : 40;
    const lines = (text, per) => Math.ceil(((text || "").length + 1) / per);
    switch (item.kind) {
      case "tool": return 38 + (item.images && hasToolImages() ? 112 : 0);
      case "run": return 38;
      case "notice": return 34;
      case "slash": return 34;
      case "prompt": {
        const pics = (item.text || "").match(/^\[Image: .+\]\s*$/gm) || [];
        const text = (item.text || "").replace(/^\[Image: .+\]\s*$/gm, "");
        return 56 + 21 * lines(text, 40) + (pics.length ? (hubHas("image") ? 104 : 34) : 0);
      }
      case "reply":
      case "summary": return 24 + 22 * lines(item.text, 44);
      case "agent": return 70 + (item.report ? 22 * lines(item.report, 44) : 0);
      case "report": return 64 + (item.text ? 22 * lines(item.text, 44) : 0);
      case "command": return ["abort", "stop", "set_model"].includes(item.action) || item.slash ? 40 : 76 + 21 * lines(item.text, 40);
      case "question": return item.state === "open"
        ? 140 + item.questions.reduce((n, q) => n + 70 + 52 * (q.options.length + 1), 0)
        : 80 + item.questions.reduce((n, q) => n + 56 + 22 * q.options.length, 0);
      default: return 40;
    }
  }

  const runSig = (it) => `${it.open}|${it.tools.map((t) => `${t.id}:${t.state}`).join(",")}`;

  // Rebuilds what is shown from the hub's items, keeping the heights measured so far.
  function rebuild() {
    items = Runs.rows(raw, runOpen);
    inRun = new Set();
    for (const it of items) if (it.kind === "run" && it.open) for (const t of it.tools) inRun.add(t.id);
    heights = items.map((it) => measured.get(it.id) ?? estimate(it));
    offsetsStale = true;
  }

  // Holds item `id` where it is on screen through a `render`.
  function pinOn(id) {
    computeOffsets();
    const index = items.findIndex((x) => x.id === id);
    return index < 0 ? null : { id, index, within: scroller.scrollTop - list.offsetTop - offsets[index] };
  }

  function toggleRun(it) {
    const open = !it.open;
    runOpen.set(it.id, open);
    const pin = pinOn(it.id);
    rebuild();
    if (pin) pin.index = items.findIndex((x) => x.id === pin.id);
    render(false, pin && pin.index >= 0 ? pin : null);
  }

  function toggleFold(it) {
    const pin = pinOn(it.id);
    if (expanded.has(it.id)) expanded.delete(it.id); else expanded.add(it.id);
    measured.delete(it.id);
    nodes.delete(it.id);
    if (pin) {
      heights[pin.index] = estimate(it);
      offsetsStale = true;
    }
    render(false, pin);
    stick = atBottom();
  }

  function computeOffsets() {
    if (!offsetsStale) return;
    offsets = new Array(items.length + 1);
    offsets[0] = 0;
    for (let i = 0; i < items.length; i++) offsets[i + 1] = offsets[i] + heights[i];
    offsetsStale = false;
  }

  // The first item whose bottom is below `y` (list coordinates).
  function indexAt(y) {
    let lo = 0, hi = items.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (offsets[mid + 1] <= y) lo = mid + 1; else hi = mid;
    }
    return Math.max(0, lo);
  }

  function nodeFor(i) {
    const item = items[i];
    const cached = nodes.get(item.id);
    // A run row is made anew on every rebuild: it is the same while its tools and state are.
    const sig = item.kind === "run" ? runSig(item) : null;
    if (cached && (sig != null ? cached.sig === sig : cached.item === item)) {
      cached.node.classList.toggle("in-run", inRun.has(item.id));
      return cached.node;
    }
    const node = build(item);
    node.dataset.index = i;
    node.classList.toggle("in-run", inRun.has(item.id));
    nodes.set(item.id, { item, node, sig });
    return node;
  }

  function atBottom() {
    return scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 48;
  }

  // Renders the items on screen and near it, keeping what the user looks at in place.
  // `follow`: keep to the bottom when the view is there. Renders caused by the user scrolling
  // never do, or a drag that starts near the bottom would be pulled back down.
  // `pin`: { index, within } keeps item `index` at `within` px above the view's top, for when the
  // items above it changed (an older page arrived) and the rendered nodes no longer say where it is.
  function render(follow = true, pin = null) {
    frame = 0;
    if (!key) return;
    computeOffsets();
    if (pin) {
      // Room for the new position before the pads are set again, or the scroll would be clamped.
      bottomPad.style.height = `${offsets[items.length]}px`;
      scroller.scrollTop = list.offsetTop + offsets[pin.index] + pin.within;
    }
    const listTop = list.offsetTop;
    const view = scroller.clientHeight;
    // Following the bottom: render the last items, wherever the scroll was (a page added above
    // moves the bottom far from it).
    const top = stick && follow && !pin
      ? Math.max(0, offsets[items.length] - view)
      : scroller.scrollTop - listTop;

    // The anchor: the first rendered node still visible at the top.
    let anchor = null, anchorTop = 0;
    if (!stick && !pin) {
      const scrollerTop = scroller.getBoundingClientRect().top;
      for (const child of list.children) {
        if (child === topPad || child === bottomPad) continue;
        const r = child.getBoundingClientRect();
        if (r.bottom > scrollerTop) { anchor = child; anchorTop = r.top; break; }
      }
    }

    let first = 0, last = -1;
    if (items.length) {
      first = indexAt(Math.max(0, top - OVERSCAN));
      last = indexAt(top + view + OVERSCAN);
    }
    const wanted = [];
    for (let i = first; i <= last; i++) wanted.push(nodeFor(i));
    // Keep nodes that stay (the focused field, the anchor) instead of re-inserting them.
    const current = Array.from(list.children).filter((c) => c !== topPad && c !== bottomPad);
    const same = current.length === wanted.length && current.every((c, j) => c === wanted[j]);
    if (!same) {
      const keep = new Set(wanted);
      for (const c of current) if (!keep.has(c)) c.remove();
      let prev = topPad;
      if (topPad.parentNode !== list) list.prepend(topPad);
      for (const n of wanted) {
        if (prev.nextSibling !== n) prev.after(n);
        prev = n;
      }
      if (bottomPad.parentNode !== list || prev.nextSibling !== bottomPad) prev.after(bottomPad);
    }
    topPad.style.height = `${offsets[first]}px`;

    let changed = false;
    for (let i = first; i <= last; i++) {
      const hgt = wanted[i - first].offsetHeight;
      if (hgt && Math.abs(hgt - heights[i]) > 0.5) { heights[i] = hgt; measured.set(items[i].id, hgt); changed = true; }
    }
    if (changed) { offsetsStale = true; computeOffsets(); }
    topPad.style.height = `${offsets[first]}px`;
    bottomPad.style.height = `${offsets[items.length] - offsets[last + 1 > items.length ? items.length : last + 1]}px`;

    if (pin) {
      scroller.scrollTop = list.offsetTop + offsets[pin.index] + pin.within;
    } else if (stick && follow) {
      scroller.scrollTop = scroller.scrollHeight;
    } else if (anchor && anchor.isConnected) {
      const moved = anchor.getBoundingClientRect().top - anchorTop;
      if (Math.abs(moved) > 0.5) scroller.scrollTop += moved;
    }
  }

  function schedule(follow = true) {
    followNext = followNext && follow;
    if (!frame) frame = requestAnimationFrame(() => { const f = followNext; followNext = true; render(f); });
  }

  function scrollToIndex(i) {
    // Estimated offsets first, then again once the items around it are measured.
    stick = false;
    for (let pass = 0; pass < 3; pass++) {
      computeOffsets();
      scroller.scrollTop = list.offsetTop + offsets[i] - 72;
      render();
    }
    const node = nodes.get(items[i].id);
    if (node) {
      node.node.classList.add("flash");
      setTimeout(() => node.node.classList.remove("flash"), 1600);
    }
    stick = atBottom();
  }

  function seekTarget() {
    if (!target) return false;
    const i = items.findIndex((it) => it.id === target);
    if (i < 0) return false;
    target = null;
    scrollToIndex(i);
    return true;
  }

  scroller.addEventListener("scroll", () => {
    stick = atBottom();
    if (stick) { unseen = 0; $("t-latest").hidden = true; }
    schedule(false);
    wantOlder();
  }, { passive: true });

  // Asks for the next older page when the top is near and there may be one.
  function wantOlder() {
    if (!key || !loaded || !head || !head.older || head.older.state !== "more") return;
    if (!head.session.live || askedAt === rev) return;
    if (scroller.scrollTop - list.offsetTop > OLDER_AHEAD * scroller.clientHeight) return;
    askedAt = rev;
    invoke("load_older", { key }).catch(() => {});
  }
  // The composer growing (a longer text, the abort confirmation) shrinks the list without a
  // window resize.
  new ResizeObserver(() => schedule()).observe(scroller);
  window.addEventListener("resize", () => {
    schedule();
    // The keyboard took part of the screen: keep the field being typed in visible.
    const field = document.activeElement;
    if (field && scroller.contains(field) && field.matches("textarea, input")) {
      setTimeout(() => field.scrollIntoView({ block: "center" }), 60);
    }
  });
  $("t-latest").addEventListener("click", () => {
    stick = true;
    unseen = 0;
    $("t-latest").hidden = true;
    render();
  });

  function apply(delta) {
    if (!key || !sameKey(delta.key, key)) return;
    if (delta.base !== 0 && delta.base !== rev) {
      // Missed a change: ask for the whole transcript again.
      invoke("open_transcript", { key });
      return;
    }
    const before = raw.length;
    // What the user looks at, to keep in place when items above it change.
    let pin = null;
    if (loaded && !stick && delta.base !== 0 && items.length) {
      computeOffsets();
      const y = scroller.scrollTop - list.offsetTop;
      const i = indexAt(Math.max(0, y));
      pin = { id: items[i].id, index: i, within: y - offsets[i] };
    }
    if (delta.base === 0) {
      raw = [];
      items = [];
      heights = [];
      measured.clear();
      runOpen.clear();
      nodes.clear();
    }
    const tail = delta.base === 0 ? 0 : delta.tail;
    const keepFrom = raw.length - tail;
    const old = raw.slice(delta.from, keepFrom);
    // A changed item keeps its measured height until it is measured again; a new one starts from
    // its estimate.
    delta.items.forEach((it, j) => {
      const prev = old[j];
      const cached = nodes.get(it.id);
      if (prev && prev.id === it.id && cached) measured.set(it.id, cached.node.offsetHeight || estimate(it));
      else measured.delete(it.id);
    });
    raw.splice(delta.from, keepFrom - delta.from, ...delta.items);
    // The page's items are new objects: a replaced one's node is never reused.
    for (const it of old) {
      const c = nodes.get(it.id);
      if (c && c.item === it) { c.node.remove(); nodes.delete(it.id); }
    }
    rebuild();
    if (pin) {
      pin.index = items.findIndex((it) => it.id === pin.id);
      if (pin.index < 0) pin = null;
    }
    rev = delta.rev;
    head = delta.head;
    renderStart();
    renderEnd();
    renderCompose();
    onHead(head);
    drawModels();
    if (!loaded) {
      loaded = true;
      if (!seekTarget()) { stick = true; render(); }
      wantOlder();
      return;
    }
    if (seekTarget()) return;
    if (!stick && delta.base !== 0 && tail === 0 && raw.length > before) {
      unseen += raw.length - before;
      $("t-latest").hidden = false;
    }
    render(true, pin);
    wantOlder();
  }

  function renderStart() {
    const el = $("t-start");
    if (!head) {
      el.replaceChildren(h("p", {}, "Session gone from the hub"));
      return;
    }
    const older = head.older || { state: "start" };
    if (older.state === "refused") {
      const why = OLDER_REASONS[older.reason] || older.reason || "refused";
      el.replaceChildren(
        h("p", { class: "cut" }, `Earlier messages can't be loaded: ${why}.`),
        h("button", { class: "text-btn", onclick: () => invoke("load_older", { key }).catch((e) => toast(String(e))) }, "Try again"));
      return;
    }
    if (older.state !== "start") {
      el.replaceChildren(head.session.live
        ? h("p", { class: "working" }, h("i"), raw.length ? "Loading earlier messages" : "Loading")
        : h("p", {}, "Machine offline"));
      return;
    }
    if (!raw.length) {
      el.replaceChildren(h("p", {}, "Nothing yet"));
      return;
    }
    const when = head.first_ms ? clock(head.first_ms) : "";
    el.replaceChildren(h("p", {}, `Start of the ${key.agent_id ? "agent's work" : "session"} · ${when}`));
  }

  const OLDER_REASONS = {
    unknown_session: "the hub can't find this session's transcript",
    unknown_agent: "the hub can't find this agent's transcript",
    unknown_row: "the hub can't find where these messages are in the transcript",
    read_failed: "the hub couldn't read the transcript",
    bad_request: "the hub couldn't read the request",
    no_answer: "the hub didn't answer; it may be older than this app",
  };

  function renderEnd() {
    const el = $("t-end");
    const s = head && head.session;
    let busy = false;
    if (key && key.agent_id) busy = !!(head && head.agent && head.agent.running && (head.agent.busy || s.busy));
    else busy = !!(s && s.busy);
    const why = s && !key.agent_id && s.end_why;
    el.replaceChildren(busy ? h("p", { class: "working" }, h("i"), "Working")
      : why ? h("p", { class: "q-hint" }, `Ended: ${why}`) : "");
  }

  function sameKey(a, b) {
    return a.hub_id === b.hub_id && a.session_id === b.session_id && (a.agent_id || null) === (b.agent_id || null);
  }

  // ---- items ----

  function build(item) {
    const make = builders[item.kind] || builders.notice;
    const node = make(item);
    node.classList.add("t-item", `t-${item.kind}`);
    return node;
  }

  function stateDot(state) {
    return h("i", { class: `dot ${state}` });
  }

  function openAgent(agentId) {
    if (!agentId || !key) return;
    go(route({ hub_id: key.hub_id, session_id: key.session_id, agent_id: agentId }));
  }

  function openSpeaker(from) {
    if (from.kind === "session") return;
    if (from.kind === "agent" && from.agent_id) openAgent(from.agent_id);
    else if (key) go(route({ hub_id: key.hub_id, session_id: key.session_id }));
  }

  function speakerTag(from) {
    if (from.kind === "session") return [h("span", { class: "a-type peer" }, from.name || "session")];
    return [
      h("span", { class: "a-type" }, from.kind === "lead" ? "lead" : from.agent_type || "agent"),
      from.description ? h("span", { class: "a-desc" }, from.description) : null,
    ];
  }

  // The button that opens and closes a message or report, with `children` then a chevron.
  function foldToggle(it, ...children) {
    return h("button", { class: "fold-toggle", "aria-expanded": String(expanded.has(it.id)), onclick: () => toggleFold(it) },
      children.flat(), h("span", { class: "chev" }, "›"));
  }

  // `[Image: <path>]` lines of a prompt, as thumbnails (chips where the hub can't send the image)
  // under its text.
  const thumbs = new Map(); // hub id + path -> the image's data URL, or the request for it

  function hubHas(feature) {
    return !!(head && head.features && head.features.includes(feature));
  }

  function hasToolImages() {
    return hubHas("tool_image") && head.session.tool_images !== false;
  }

  // A thumbnail button that fills in when `fetch()` answers, and becomes a chip when it fails.
  // `id` is the cache key.
  function thumbNode(id, label, fetch) {
    const chip = () => h("span", { class: "img-chip" }, h("i", { class: "img-glyph" }), label);
    const box = h("button", { class: "img-thumb", "aria-label": "Open image" });
    const show = (url) => {
      box.replaceChildren(h("img", { src: url, alt: "" }));
      box.onclick = () => Viewer.open(url, { label });
    };
    const known = thumbs.get(id);
    if (typeof known === "string") { show(known); return box; }
    let asked = known;
    if (!asked) {
      asked = fetch();
      thumbs.set(id, asked);
      asked.then((url) => thumbs.set(id, url), () => thumbs.delete(id));
    }
    asked.then(show, () => { box.replaceWith(chip()); schedule(false); });
    return box;
  }

  function imageNode(path) {
    const name = path.split("/").pop();
    if (!key || !hubHas("image")) return h("span", { class: "img-chip" }, h("i", { class: "img-glyph" }), name);
    return thumbNode(`${key.hub_id}\n${path}`, name,
      () => invoke("prompt_image", { hubId: key.hub_id, path }));
  }

  // The images of a tool call, as thumbnails under its line; nothing where the hub can't send them.
  function toolImages(it) {
    if (!key || !it.images || !hasToolImages()) return null;
    const { hub_id, session_id, agent_id } = key;
    return h("div", { class: "img-chips tool-imgs" }, it.images.map((img) =>
      thumbNode(`tool\n${hub_id}\n${session_id}\n${agent_id || ""}\n${it.id}\n${img.index}`, img.label,
        () => invoke("tool_image", { hubId: hub_id, sessionId: session_id, agentId: agent_id || null, toolUseId: it.id, index: img.index }))));
  }

  function imageChips(text) {
    const paths = [];
    const rest = text.replace(/^\[Image: (.+)\]\s*$/gm, (_, path) => {
      paths.push(path);
      return "";
    }).trim();
    return { rest, chips: paths.length ? h("div", { class: "img-chips" }, paths.map(imageNode)) : null };
  }

  function slashLine(it) {
    const via = it.via ? ` · from ${it.via.mine ? "this phone" : it.via.by || "another device"}` : "";
    return h("p", { class: "slash-line" }, h("i", { class: "slash-glyph" }, "/"), it.text,
      h("span", { class: "at" }, clock(it.at_ms) + via));
  }

  const builders = {
    prompt(it) {
      const label = key && key.agent_id ? "Task" : "You";
      const via = it.via ? ` · from ${it.via.mine ? "this phone" : it.via.by || "another device"}` : "";
      const { rest, chips } = imageChips(it.text);
      const from = it.via ? null : it.from;
      const when = h("span", { class: "at" }, clock(it.at_ms));
      const bubble = h("div", { class: `bubble ${from && from.kind === "agent" ? "from-agent" : from && from.kind === "session" ? "from-session" : ""}` }, rest, chips);
      if (!Folds.foldable(it)) return h("div", {}, h("div", { class: "who" }, label + via, when), bubble);
      const open = expanded.has(it.id);
      const session = from.kind === "session";
      return h("div", {},
        h("div", { class: "who fold-line" },
          session ? null : h("button", { class: "who-from", onclick: () => openSpeaker(from) }, speakerTag(from)),
          foldToggle(it,
            session ? speakerTag(from) : null,
            h("span", { class: "fold-first" }, open ? "" : Folds.firstLine(rest)),
            when)),
        open ? bubble : null);
    },

    reply(it) {
      return h("div", {},
        h("div", { class: "md", html: it.html || "" }),
        it.truncated ? h("p", { class: "cutnote" }, "Cut at 8,000 characters") : null);
    },

    summary(it) {
      return h("div", {}, h("div", { class: "md summary", html: it.html || "" }));
    },

    tool(it) {
      const open = expanded.has(it.id);
      const label = { running: "running", ok: "", failed: "failed" }[it.state];
      const node = h("div", { class: open ? "open" : "" },
        h("button", {
          class: "tool-line",
          onclick: () => {
            if (expanded.has(it.id)) expanded.delete(it.id); else expanded.add(it.id);
            nodes.delete(it.id);
            render();
          },
        },
          stateDot(it.state),
          h("span", { class: "tool-name" }, it.name),
          h("span", { class: "tool-target" }, it.target),
          label ? h("span", { class: `tool-state ${it.state}` }, label) : null,
          h("span", { class: "chev" }, "›")),
        toolImages(it));
      if (open) {
        if (it.input) node.append(h("div", { class: "io-label" }, "Input"), h("pre", { class: "io" }, it.input));
        node.append(h("div", { class: "io-label" }, "Output"),
          it.output == null
            ? h("p", { class: "io-none" }, it.state === "running" ? "No result yet." : "No output.")
            : h("pre", { class: `io ${it.state === "failed" ? "failed" : ""}` }, it.output || "(empty)"));
        if (it.truncated) node.append(h("p", { class: "cutnote" }, "Cut at 8,000 characters"));
      }
      return node;
    },

    run(it) {
      return h("div", {},
        h("button", { class: "run-line", "aria-expanded": String(it.open), onclick: () => toggleRun(it) },
          h("span", { class: "run-chev" }, it.open ? "▾" : "▸"),
          !it.open && Runs.running(it.tools) ? h("span", { class: "working" }, h("i")) : null,
          h("span", { class: "run-label" }, Runs.label(it.tools))));
    },

    agent(it) {
      const state = it.state === "running" ? (it.background ? "background" : "running")
        : it.state === "failed" ? "failed" : it.background ? "background" : "done";
      const folds = Folds.foldable(it);
      const line = [
        h("span", { class: "a-type" }, it.agent_type),
        h("span", { class: "agent-desc" }, it.description),
        h("span", { class: `tool-state ${it.state}` }, state),
      ];
      return h("div", {},
        h("div", { class: "agent-line" }, folds ? foldToggle(it, line) : line),
        it.agent_id ? h("button", { class: "text-btn open-agent", onclick: () => openAgent(it.agent_id) }, "Open its transcript ›") : null,
        it.html && (!folds || expanded.has(it.id)) ? h("div", { class: "md report", html: it.html }) : null);
    },

    report(it) {
      const folds = Folds.foldable(it);
      const line = [
        stateDot(it.status === "completed" ? "ok" : it.status === "failed" || it.status === "killed" ? "failed" : "running"),
        h("span", { class: "report-summary" }, it.summary),
      ];
      return h("div", {},
        h("div", { class: "report-line" },
          it.from ? h("button", { class: "who-from", onclick: () => openSpeaker(it.from) }, speakerTag(it.from)) : null,
          folds ? foldToggle(it, line) : line),
        it.html && (!folds || expanded.has(it.id)) ? h("div", { class: "md report", html: it.html }) : null,
        it.agent_id ? h("button", { class: "text-btn open-agent", onclick: () => openAgent(it.agent_id) }, "Open its transcript ›") : null);
    },

    notice(it) {
      return h("div", {}, h("p", {}, it.text || ""));
    },

    slash(it) {
      return h("div", {}, slashLine(it));
    },

    question(it) {
      return h("div", {}, questionNode(it));
    },

    command(it) {
      const from = it.mine ? "this phone" : it.by || "another device";
      const state = h("p", { class: `cmd-state ${it.state}` }, stateDot(it.state), commandStatus(it));
      if (it.slash) {
        return h("div", { class: "cmd-line" }, slashLine({ text: it.slash, at_ms: it.at_ms, via: { mine: it.mine, by: it.by } }), state);
      }
      if (it.action === "abort") {
        return h("div", { class: "cmd-line" }, `Stop requested from ${from} ·`, state);
      }
      if (it.action === "stop") {
        return h("div", { class: "cmd-line" }, `End requested from ${from} ·`, state);
      }
      if (it.action === "set_model") {
        return h("div", { class: "cmd-line" }, `Switch to ${it.text} requested from ${from} ·`, state);
      }
      const label = it.action === "note" ? `Note from ${from}` : `Prompt from ${from}`;
      const { rest, chips } = imageChips(it.text || "");
      return h("div", { class: `cmd ${it.action}` },
        h("div", { class: "who" }, label, h("span", { class: "at" }, clock(it.at_ms))),
        h("div", { class: "bubble" }, rest, chips),
        state);
    },
  };

  const REASONS = {
    unknown_session: "the hub doesn't know this session",
    bad_command: "the hub couldn't read it",
    unsupported: "this session's hub mod is too old to take commands",
    session_ended: "the session has ended",
    agent_gone: "the agent has finished",
    not_busy: "nothing was running",
    not_delivered: "the session didn't pick it up in time",
    no_result: "the session never said what became of it",
    reload: "the session's mod reloaded",
    hub_restarted: "the hub restarted",
    no_terminal: "the hub can't reach the session's terminal",
    unknown_model: "Claude Code's picker doesn't list that model",
    no_effort: "the model has no such effort level",
    not_switched: "Claude Code didn't switch",
    use_picker: "switch it with the model button",
    needs_argument: "the command needs an argument",
    unknown_command: "this command only works in the terminal",
    dropped: "dropped when the turn was stopped",
  };

  function commandStatus(it) {
    const why = it.reason ? (REASONS[it.reason] || it.reason) : "";
    switch (it.state) {
      case "sending": return "Sending…";
      case "pending": return "At the hub";
      case "delivered": return "Delivered";
      case "queued": return "Queued";
      case "done":
        if (it.action === "prompt") return "Started";
        if (it.action === "abort") return "Stopped";
        if (it.action === "stop") return "Ended";
        if (it.action === "set_model") return "Switched";
        return "Delivered";
      case "refused": return why ? `Refused · ${why}` : "Refused";
      case "lost": return why ? `Lost · ${why}` : "Lost";
      default: return it.state;
    }
  }

  // ---- questions ----

  function formOf(it) {
    let f = forms.get(it.id);
    if (!f) {
      f = { pick: {}, other: {}, otherOn: {}, error: "" };
      for (const q of it.questions) { f.pick[q.question] = new Set(); f.other[q.question] = ""; f.otherOn[q.question] = false; }
      forms.set(it.id, f);
    }
    return f;
  }

  function answerOf(q, f) {
    const picked = q.options.map((o) => o.label).filter((l) => f.pick[q.question].has(l));
    const other = f.otherOn[q.question] ? f.other[q.question].trim() : "";
    if (q.multi_select) return [...picked, other].filter(Boolean).join(", ");
    return other || picked[0] || "";
  }

  const QUESTION_STATES = {
    open: "Open",
    answered: "Answered",
    answered_in_terminal: "Answered in terminal",
    aborted: "Dismissed",
    gone: "Withdrawn",
    waiting: "Asked",
    done: "Answered",
  };

  function sentLine(sent) {
    if (!sent) return null;
    switch (sent.state) {
      case "sending": return h("p", { class: "sent" }, "Sending…");
      case "accepted": return h("p", { class: "sent ok" }, "Sent");
      case "refused": return h("p", { class: "sent bad" }, sent.reason === "stale"
        ? "Not sent · answered in terminal"
        : `Refused · ${sent.reason}`);
      default: return null;
    }
  }

  function questionNode(it) {
    const open = it.state === "open";
    const node = h("div", { class: `q ${open ? "q-open" : ""}` });
    node.append(h("div", { class: "q-head" },
      h("span", { class: "q-badge" }, open ? "Question" : "Asked"),
      h("span", { class: "q-state" }, QUESTION_STATES[it.state] || it.state),
      h("span", { class: "at" }, clock(it.at_ms))));

    if (!open) {
      for (const q of it.questions) {
        const given = (it.answers && it.answers[q.question]) || "";
        const parts = given ? (q.multi_select ? given.split(", ") : [given]) : [];
        const labels = new Set(q.options.map((o) => o.label));
        const other = parts.filter((p) => !labels.has(p));
        node.append(h("div", { class: "q-asked" },
          q.header ? h("span", { class: "q-header" }, q.header) : null,
          h("p", { class: "q-text" }, q.question),
          q.options.map((o) => {
            const on = parts.includes(o.label);
            return h("p", { class: `q-optline ${on ? "on" : ""}` }, on ? "✓" : "•", " ", o.label,
              o.description ? ` — ${o.description}` : null);
          }),
          other.length ? h("p", { class: "q-answer" }, "→ ", other.join(", ")) : null));
      }
      if (it.state === "answered" && it.by) node.append(h("p", { class: "q-by" }, `from ${it.by}`));
      if (!it.answers && it.result) node.append(h("p", { class: "q-by" }, it.result));
      node.append(sentLine(it.sent) || "");
      return node;
    }

    const f = formOf(it);
    const sending = it.sent && it.sent.state === "sending";
    const send = h("button", { class: "primary q-send" }, "Send answer");
    const error = h("p", { class: "sent bad" }, f.error || "");
    const refresh = () => {
      const ready = it.questions.every((q) => answerOf(q, f));
      send.disabled = !ready || sending || !(head && head.session.live);
    };

    for (const q of it.questions) {
      const block = h("div", { class: "q-block" });
      if (q.header) block.append(h("span", { class: "q-header" }, q.header));
      block.append(h("p", { class: "q-text" }, q.question));
      if (q.multi_select) block.append(h("p", { class: "q-hint" }, "Choose any"));
      const optionButtons = [];
      const otherBtn = h("button", { class: "q-opt q-other-btn" });
      const otherField = h("textarea", {
        class: "q-other", rows: 2, placeholder: "Your answer", spellcheck: "true",
      });
      otherField.value = f.other[q.question];
      const sync = () => {
        for (const [b, label] of optionButtons) b.classList.toggle("on", f.pick[q.question].has(label));
        otherBtn.classList.toggle("on", f.otherOn[q.question]);
        otherField.hidden = !f.otherOn[q.question];
        refresh();
      };
      for (const o of q.options) {
        const b = h("button", { class: `q-opt ${q.multi_select ? "multi" : "single"}` },
          h("span", { class: "q-mark" }),
          h("span", { class: "q-opt-text" },
            h("span", { class: "q-label" }, o.label),
            o.description ? h("span", { class: "q-desc" }, o.description) : null,
            o.preview ? h("pre", { class: "q-preview" }, o.preview) : null));
        b.addEventListener("click", () => {
          const set = f.pick[q.question];
          if (q.multi_select) { if (set.has(o.label)) set.delete(o.label); else set.add(o.label); }
          else { set.clear(); set.add(o.label); f.otherOn[q.question] = false; }
          sync();
          remeasure();
        });
        optionButtons.push([b, o.label]);
        block.append(b);
      }
      otherBtn.classList.add(q.multi_select ? "multi" : "single");
      otherBtn.append(h("span", { class: "q-mark" }), h("span", { class: "q-opt-text" }, h("span", { class: "q-label" }, "Other"), h("span", { class: "q-desc" }, "Write your own answer")));
      otherBtn.addEventListener("click", () => {
        const on = !f.otherOn[q.question];
        f.otherOn[q.question] = on;
        if (on && !q.multi_select) f.pick[q.question].clear();
        sync();
        remeasure();
        if (on) setTimeout(() => otherField.focus(), 30);
      });
      otherField.addEventListener("input", () => { f.other[q.question] = otherField.value; refresh(); });
      otherField.addEventListener("focus", () => setTimeout(() => otherField.scrollIntoView({ block: "center" }), 350));
      block.append(otherBtn, otherField);
      node.append(block);
      sync();
    }

    send.addEventListener("click", async () => {
      const answers = {};
      for (const q of it.questions) answers[q.question] = answerOf(q, f);
      send.disabled = true;
      f.error = "";
      error.textContent = "";
      try {
        await invoke("answer", { hubId: key.hub_id, sessionId: key.session_id, questionId: it.id, answers });
      } catch (e) {
        f.error = String(e);
        error.textContent = f.error;
        refresh();
        remeasure();
      }
    });
    node.append(send, error);
    if (head && !head.session.live) node.append(h("p", { class: "q-hint" }, "Machine offline"));
    node.append(sentLine(it.sent) || "");
    refresh();
    return node;
  }

  // A node changed height in place (an option row opened a field): measure it on the next frame.
  function remeasure() { schedule(); }

  // ---- open and close ----

  function route(k, question) {
    let r = `#s/${encodeURIComponent(k.hub_id)}/${encodeURIComponent(k.session_id)}`;
    if (k.agent_id) r += `/a/${encodeURIComponent(k.agent_id)}`;
    if (question) r += `/q/${encodeURIComponent(question)}`;
    return r;
  }

  function parse(hash) {
    const m = /^#s\/([^/]+)\/([^/]+)(?:\/a\/([^/]+))?(?:\/q\/([^/]+))?$/.exec(hash);
    if (!m) return null;
    const d = (x) => (x == null ? null : decodeURIComponent(x));
    return { key: { hub_id: d(m[1]), session_id: d(m[2]), agent_id: d(m[3]) }, question: d(m[4]) };
  }

  function open(k, question) {
    const same = key && sameKey(k, key);
    if (same) {
      if (question) { target = question; seekTarget(); }
      return;
    }
    saveDraft();
    key = k;
    rev = 0;
    head = null;
    raw = [];
    items = [];
    heights = [];
    offsetsStale = true;
    nodes.clear();
    measured.clear();
    runOpen.clear();
    inRun = new Set();
    expanded.clear();
    list.replaceChildren();
    $("t-start").replaceChildren(h("p", {}, "Loading…"));
    $("t-end").replaceChildren();
    $("t-latest").hidden = true;
    resetCompose();
    stick = true;
    unseen = 0;
    loaded = false;
    askedAt = -1;
    target = question || null;
    invoke("open_transcript", { key: k });
  }

  function close() {
    if (!key) return;
    if (mic === "recording") invoke("dictation_cancel_recording").catch(() => {});
    if (mic === "recording" || mic === "starting") { micRun++; mic = "idle"; renderMic(); }
    saveDraft();
    hideModels();
    key = null;
    $("compose").hidden = true;
    list.replaceChildren();
    nodes.clear();
    invoke("close_transcript");
  }

  // ---- the composer: a prompt to the session, a note to a running agent, abort ----

  const text = $("c-text");
  const drafts = new Map(); // route -> text not sent yet
  let sendingNow = false;

  function draftKey() { return key ? route(key) : ""; }
  function saveDraft() {
    if (!key) return;
    if (text.value.trim()) drafts.set(draftKey(), text.value); else drafts.delete(draftKey());
  }

  function resetCompose() {
    hideModels();
    text.value = drafts.get(draftKey()) || "";
    $("c-error").textContent = "";
    $("c-confirm").hidden = true;
    $("t-end-confirm").hidden = true;
    $("t-end-btn").hidden = true;
    $("t-clear-confirm").hidden = true;
    $("t-clear-btn").hidden = true;
    $("t-cleared").hidden = true;
    $("t-watch").hidden = true;
    $("compose").hidden = true;
    clearImages();
    slash.delete(slashId(key));
    renderSlash();
    grow();
  }

  // ---- images: picked or pasted, scaled on a canvas, sent with the prompt ----

  const IMAGES_MAX = 4;
  const LONG_SIDE = 1568;
  const KEEP_PNG_UNDER = 1024 * 1024;
  const IMAGE_BYTES_MAX = 5 * 1024 * 1024;
  let images = []; // { id, media_type, data, url }
  let imageId = 0;
  let preparing = 0;

  function clearImages() {
    for (const i of images) URL.revokeObjectURL(i.url);
    images = [];
    renderThumbs();
  }

  function renderThumbs() {
    const box = $("c-thumbs");
    box.hidden = !images.length;
    box.replaceChildren(...images.map((i) => h("div", { class: "c-thumb" },
      h("img", { src: i.url, alt: "" }),
      h("button", { "aria-label": "Remove", onclick: () => removeImage(i.id) }, "×"))));
    refreshSend();
  }

  function removeImage(id) {
    const i = images.find((x) => x.id === id);
    if (i) URL.revokeObjectURL(i.url);
    images = images.filter((x) => x.id !== id);
    renderThumbs();
  }

  function toBase64(blob) {
    return new Promise((resolve, reject) => {
      const r = new FileReader();
      r.onload = () => resolve(String(r.result).split(",")[1] || "");
      r.onerror = () => reject(r.error);
      r.readAsDataURL(blob);
    });
  }

  // At most LONG_SIDE on the long side, as JPEG; a PNG already small is kept as it is.
  async function prepareImage(file) {
    const bitmap = await createImageBitmap(file);
    const scale = Math.min(1, LONG_SIDE / Math.max(bitmap.width, bitmap.height));
    let blob = file;
    if (!(file.type === "image/png" && scale === 1 && file.size < KEEP_PNG_UNDER)) {
      const canvas = document.createElement("canvas");
      canvas.width = Math.max(1, Math.round(bitmap.width * scale));
      canvas.height = Math.max(1, Math.round(bitmap.height * scale));
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "#fff";
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.85));
      if (!blob) throw new Error("can't read it");
    }
    bitmap.close();
    if (blob.size > IMAGE_BYTES_MAX) throw new Error("over 5 MB");
    return { media_type: blob.type, data: await toBase64(blob), url: URL.createObjectURL(blob) };
  }

  async function addFiles(files) {
    const k = key;
    const picked = Array.from(files).filter((f) => f.type.startsWith("image/"));
    if (!picked.length) return;
    $("c-error").textContent = "";
    preparing++;
    refreshSend();
    try {
      // Every file is read at once, and the picker's input cleared only after: on Android, files
      // read one at a time while the input was cleared failed with NotReadableError.
      const read = await Promise.all(picked.map((f) =>
        f.arrayBuffer().then((b) => new File([b], f.name, { type: f.type }), (e) => e)));
      for (const [i, f] of read.entries()) {
        if (images.length >= IMAGES_MAX) { $("c-error").textContent = `At most ${IMAGES_MAX} images`; break; }
        try {
          if (f instanceof Error) throw f;
          const img = await prepareImage(f);
          if (key !== k) { URL.revokeObjectURL(img.url); return; }
          images.push({ id: ++imageId, ...img });
          renderThumbs();
        } catch (e) {
          $("c-error").textContent = `${picked[i].name || "Image"}: ${e.message || e}`;
        }
      }
    } finally {
      preparing--;
      refreshSend();
    }
  }

  // ---- the slash menu: the session's commands while the text is `/` and a name ----

  const SLASH_ROWS = 8;
  const SLASH_RETRY_MS = 30000;
  // Answered here with the model panel, so no hub lists them.
  const PICKERS = [
    { name: "model", description: "Switch this session's model" },
    { name: "effort", description: "Switch this session's effort" },
  ];
  const slash = new Map(); // hub/session -> { list, at, loading }

  function slashId(k) { return k ? `${k.hub_id}/${k.session_id}` : ""; }

  async function loadSlash(k) {
    const id = slashId(k);
    const have = slash.get(id);
    if (have && (have.loading || have.list || Date.now() - have.at < SLASH_RETRY_MS)) return;
    slash.set(id, { list: null, at: Date.now(), loading: true });
    let entry = { list: null, at: Date.now() };
    try {
      const res = await invoke("slash_commands", { hubId: k.hub_id, sessionId: k.session_id });
      if (!res.reason) entry = { list: res.commands, at: Date.now() };
    } catch {}
    slash.set(id, entry);
    if (key && slashId(key) === id) renderSlash();
  }

  function slashMatches(list, query) {
    const q = query.toLowerCase();
    const rank = (c) => {
      const name = c.name.toLowerCase();
      if (!q || name.startsWith(q)) return 0;
      if (name.includes(q)) return 1;
      return (c.description || "").toLowerCase().includes(q) ? 2 : 3;
    };
    return list
      .map((c, i) => ({ c, i, r: rank(c) }))
      .filter((x) => x.r < 3)
      .sort((a, b) => a.r - b.r || a.i - b.i)
      .slice(0, SLASH_ROWS)
      .map((x) => x.c);
  }

  function renderSlash() {
    const box = $("c-slash");
    const typing = key && !key.agent_id && !text.disabled && !$("compose").hidden && /^\/\S*$/.test(text.value);
    if (!typing) { box.hidden = true; return; }
    loadSlash(key);
    const have = slash.get(slashId(key));
    const own = canSwitch() ? PICKERS : [];
    const listed = ((have && have.list) || []).filter((c) => !own.some((o) => o.name === c.name));
    const rows = have && !have.loading ? slashMatches([...own, ...listed], text.value.slice(1)) : [];
    box.hidden = !rows.length;
    box.replaceChildren(...rows.map((c) => {
      const row = h("button", { class: "c-slash-row" },
        h("span", { class: "c-slash-name" }, `/${c.name}`),
        h("span", { class: "c-slash-note" }, c.description || ""),
        c.skill ? h("span", { class: "c-slash-tag" }, "skill") : c.plugin ? h("span", { class: "c-slash-tag" }, c.plugin) : null);
      // Pressing the row must not take the focus from the text, or the keyboard closes.
      row.addEventListener("pointerdown", (e) => e.preventDefault());
      row.addEventListener("click", () => {
        text.value = `/${c.name} `;
        if (takePickerCommand()) return;
        text.focus();
        text.setSelectionRange(text.value.length, text.value.length);
        grow();
        refreshSend();
        renderSlash();
      });
      return row;
    }));
  }

  function grow() {
    text.style.height = "auto";
    text.style.height = `${Math.min(text.scrollHeight + 2, 150)}px`;
  }

  // What the composer can do for the open conversation, from the head.
  function composeMode() {
    if (!head) return { hidden: true };
    const s = head.session;
    if (key.agent_id) {
      const a = head.agent;
      if (!a || !a.running || s.notes === false) return { hidden: true };
      return { note: true, off: offReason(s), hint: "" };
    }
    if (s.ended) return { hidden: true };
    const waiting = head.waiting_prompts;
    const hint = waiting ? `${waiting} queued` : "";
    return { off: offReason(s), hint, busy: s.busy, stop: s.busy && s.connected && s.live };
  }

  function offReason(s) {
    if (!s.live) return "Machine offline";
    if (!s.connected) return "Session not connected";
    return "";
  }

  // The header's End control and the tag of a session a /clear replaced.
  function renderSessionControls() {
    const s = head && head.session;
    const main = !!key && !key.agent_id;
    const live = !!s && main && s.live && s.connected && !s.ended && hubHas("stop");
    $("t-end-btn").hidden = !live;
    if (!live) $("t-end-confirm").hidden = true;
    const clearable = !!s && main && s.live && s.connected && !s.ended;
    $("t-clear-btn").hidden = !clearable;
    if (!clearable) $("t-clear-confirm").hidden = true;
    $("t-cleared").hidden = !(s && main && s.ended && s.cleared_to);
    const watch = $("t-watch");
    watch.hidden = !(s && main && s.live && hubHas("notifications"));
    watch.classList.toggle("on", !!(s && s.watched));
    watch.setAttribute("aria-pressed", String(!!(s && s.watched)));
  }

  function renderCompose() {
    renderSessionControls();
    const m = composeMode();
    const el = $("compose");
    if (m.hidden) {
      el.hidden = true;
      return;
    }
    const wasHidden = el.hidden;
    el.hidden = false;
    text.placeholder = m.off || (m.note ? "Note to this agent" : m.busy ? "Queue a prompt" : "Message the session");
    text.disabled = !!m.off;
    $("c-attach").hidden = !!m.note;
    $("c-attach").disabled = !!m.off;
    $("c-hint").textContent = m.off ? "" : m.hint;
    $("c-hint").classList.toggle("busy", !!m.busy);
    $("c-stop").hidden = !m.stop;
    if (!m.stop) $("c-confirm").hidden = true;
    refreshSend();
    renderMic();
    renderSlash();
    if (wasHidden && stick) schedule();
  }

  function refreshSend() {
    const something = text.value.trim() || (images.length > 0 && !(key && key.agent_id));
    $("c-send").disabled = sendingNow || preparing > 0 || text.disabled || !something;
  }

  async function send(action) {
    if (!key) return;
    const k = key;
    sendingNow = true;
    refreshSend();
    $("c-error").textContent = "";
    try {
      await invoke("command", { hubId: k.hub_id, sessionId: k.session_id, action });
      return true;
    } catch (e) {
      if (key === k) $("c-error").textContent = String(e);
      return false;
    } finally {
      sendingNow = false;
      refreshSend();
    }
  }

  // ---- the model and effort picker ----

  let picker = null; // { el, pick: { model, effort }, drawn }

  function canSwitch() {
    const s = head && head.session;
    return !!(key && !key.agent_id && s && s.controls && s.live && s.connected && !s.ended);
  }

  // Opens the panel in place of a `/model` or `/effort` in the composer. True when it did.
  function takePickerCommand() {
    if (!canSwitch() || !Agents.pickerCommand(text.value)) return false;
    text.value = "";
    drafts.delete(draftKey());
    grow();
    refreshSend();
    renderSlash();
    text.blur();
    openModels();
    return true;
  }

  function openModels() {
    if (picker || !canSwitch()) return;
    const el = h("div", { class: "model-panel" });
    el.addEventListener("click", (e) => { if (e.target === el) closeModels(); });
    picker = { el, pick: { model: null, effort: null }, drawn: "" };
    document.body.append(el);
    history.pushState({ ...(history.state || {}), models: true }, "");
    drawModels();
  }

  function hideModels() {
    if (!picker) return;
    picker.el.remove();
    picker = null;
  }

  function closeModels() {
    if (history.state && history.state.models) history.back(); else hideModels();
  }

  function drawModels() {
    if (!picker) return;
    if (!canSwitch()) { closeModels(); return; }
    const s = head.session;
    const { pick } = picker;
    // Only a change redraws: a head arrives every few seconds and would replace a row mid-tap.
    const drawn = JSON.stringify([s.controls, s.model_label, s.effort, s.busy, pick]);
    if (drawn === picker.drawn) return;
    picker.drawn = drawn;
    const choose = (field, value) => () => { pick[field] = value; drawModels(); };
    const models = s.controls.models.map((m) => {
      const on = pick.model ? m.id === pick.model : m.label === s.model_label;
      return h("button", { class: `q-opt single${on ? " on" : ""}`, "aria-pressed": String(on), onclick: choose("model", m.id) },
        h("span", { class: "q-mark" }), h("span", { class: "q-label" }, m.label));
    });
    const change = Agents.modelChange(s, pick);
    const effort = pick.effort || (change && change.model ? null : s.effort);
    const efforts = s.controls.efforts.map((level) => {
      const on = level === effort;
      return h("button", { class: `q-opt-btn${on ? " on" : ""}`, "aria-pressed": String(on), onclick: choose("effort", level) }, level);
    });
    picker.el.replaceChildren(h("div", { class: "m-card", role: "dialog", "aria-label": "Model and effort" },
      h("div", {}, h("h2", { class: "c-q" }, "Model"), h("p", { class: "q-hint" }, "This session only")),
      h("div", { class: "m-models" }, models),
      efforts.length ? h("p", { class: "q-hint" }, "Effort") : null,
      efforts.length ? h("div", { class: "q-options" }, efforts) : null,
      s.busy ? h("p", { class: "m-wait" }, "A turn is running: the switch waits for it to end.") : null,
      h("div", { class: "c-buttons" },
        h("button", { class: "c-cancel", onclick: closeModels }, "Cancel"),
        h("button", {
          class: "m-go",
          disabled: !change,
          onclick: async () => {
            closeModels();
            if (await send(change)) { stick = true; schedule(); }
          },
        }, "Switch"))));
  }

  window.addEventListener("popstate", hideModels);

  // ---- the mic: tap to record, tap again to stop; the text goes in at the cursor ----

  let mic = "idle"; // idle, starting (permission, microphone), recording, transcribing
  let micRun = 0; // changes when the recording is dropped, so a late answer is ignored

  function renderMic() {
    const b = $("c-mic");
    const s = Dictation.get();
    b.hidden = !(s.available && s.installed) || $("compose").hidden;
    b.disabled = mic === "starting" || mic === "transcribing" || (mic === "idle" && text.disabled);
    b.classList.toggle("recording", mic === "recording");
    b.classList.toggle("busy", mic === "starting" || mic === "transcribing");
    b.setAttribute("aria-label", mic === "recording" ? "Stop dictating" : "Dictate");
  }

  // The dictated words go into the composer the recording began in, even if the page has moved on.
  function insertDictated(route0, words) {
    if (draftKey() === route0) {
      const r = Dictation.insertAt(text.value, text.selectionStart, text.selectionEnd, words);
      text.value = r.text;
      text.setSelectionRange(r.cursor, r.cursor);
      text.dispatchEvent(new Event("input"));
      return;
    }
    const old = drafts.get(route0) || "";
    drafts.set(route0, Dictation.insertAt(old, old.length, old.length, words).text);
  }

  $("c-mic").addEventListener("click", async () => {
    $("c-error").textContent = "";
    if (mic === "idle") {
      const run = ++micRun;
      mic = "starting";
      renderMic();
      try {
        await invoke("dictation_start");
      } catch (e) {
        if (run === micRun) { mic = "idle"; renderMic(); toast(String(e)); }
        return;
      }
      if (run !== micRun) { invoke("dictation_cancel_recording").catch(() => {}); return; }
      mic = "recording";
      renderMic();
    } else if (mic === "recording") {
      const run = micRun;
      const from = draftKey();
      mic = "transcribing";
      renderMic();
      try {
        insertDictated(from, await invoke("dictation_stop"));
      } catch (e) {
        toast(String(e));
      }
      if (run === micRun) { mic = "idle"; renderMic(); }
    }
  });
  Dictation.onChange(renderMic);

  text.addEventListener("input", () => { grow(); refreshSend(); renderSlash(); });
  text.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    const what = enterAction(e, hardwareEnter(e), !$("c-slash").hidden);
    if (!what) return;
    e.preventDefault();
    if (what === "newline") document.execCommand("insertText", false, "\n");
    if (what === "pick") $("c-slash").firstElementChild.click();
    if (what === "send") $("c-send").click();
  });
  text.addEventListener("paste", (e) => {
    const files = Array.from((e.clipboardData && e.clipboardData.files) || []).filter((f) => f.type.startsWith("image/"));
    if (!files.length || (key && key.agent_id)) return;
    e.preventDefault();
    addFiles(files);
  });
  $("c-attach").addEventListener("click", () => $("c-file").click());
  $("c-file").addEventListener("change", () => {
    addFiles(Array.from($("c-file").files)).finally(() => { $("c-file").value = ""; });
  });
  text.addEventListener("focus", () => { if (stick) setTimeout(() => schedule(), 300); });
  $("c-send").addEventListener("click", async () => {
    const body = text.value;
    if (!key || (!body.trim() && (key.agent_id || !images.length))) return;
    if (takePickerCommand()) return;
    const action = key.agent_id
      ? { type: "note", agent_id: key.agent_id, text: body }
      : {
          type: "prompt",
          text: body,
          images: images.map((i) => ({ media_type: i.media_type, data: i.data })),
        };
    const sentFrom = draftKey();
    if (await send(action)) {
      drafts.delete(sentFrom);
      if (draftKey() === sentFrom) { text.value = ""; clearImages(); grow(); refreshSend(); renderSlash(); }
      stick = true;
      schedule();
    }
  });
  $("c-stop").addEventListener("click", () => { $("c-confirm").hidden = !$("c-confirm").hidden; });
  $("c-cancel").addEventListener("click", () => { $("c-confirm").hidden = true; });
  // End + new stays disabled until the hub's roots are known to hold the session's folder, and
  // goes when none does.
  $("t-end-btn").addEventListener("click", () => {
    const box = $("t-end-confirm");
    box.hidden = !box.hidden;
    $("t-clear-confirm").hidden = true;
    const again = $("t-end-new");
    again.hidden = false;
    again.disabled = true;
    const k = key;
    const cwd = head && head.session.cwd;
    if (box.hidden || !k || !cwd) return;
    NewSession.canStartIn(k.hub_id, cwd).then(
      (ok) => { if (key === k) { again.disabled = !ok; again.hidden = !ok; } },
      () => { if (key === k) again.hidden = true; });
  });
  $("t-clear-btn").addEventListener("click", () => {
    const box = $("t-clear-confirm");
    box.hidden = !box.hidden;
    $("t-end-confirm").hidden = true;
  });
  $("t-clear-keep").addEventListener("click", () => { $("t-clear-confirm").hidden = true; });
  $("t-clear-go").addEventListener("click", async () => {
    $("t-clear-confirm").hidden = true;
    await send({ type: "prompt", text: "/clear", images: [] });
  });
  $("t-end-keep").addEventListener("click", () => { $("t-end-confirm").hidden = true; });
  $("t-end-go").addEventListener("click", async () => {
    $("t-end-confirm").hidden = true;
    await send({ type: "stop" });
  });
  $("t-end-new").addEventListener("click", async () => {
    const k = key;
    const cwd = head && head.session.cwd;
    const backend = head && head.session.backend;
    $("t-end-confirm").hidden = true;
    if (!k || !cwd || !(await send({ type: "stop" }))) return;
    try {
      await NewSession.startIn(k.hub_id, cwd, backend && backend.id);
    } catch (e) {
      toast(String(e));
    }
  });
  $("t-watch").addEventListener("click", async () => {
    if (!key || !head) return;
    try {
      await invoke("watch", { hubId: key.hub_id, sessionId: key.session_id, on: !head.session.watched });
    } catch (e) {
      toast(String(e));
    }
  });
  $("t-cleared").addEventListener("click", () => {
    const to = head && head.session.cleared_to;
    if (to && key) go(route({ hub_id: key.hub_id, session_id: to }));
  });
  $("c-stop-go").addEventListener("click", async () => {
    $("c-confirm").hidden = true;
    if (await send({ type: "abort" })) { stick = true; schedule(); }
  });

  return {
    apply, open, close, route, parse,
    onHead(f) { onHead = f; },
    openModels, canSwitch,
    current: () => key,
    head: () => head,
  };
})();
