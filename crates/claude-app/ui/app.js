// The board of every session across the paired hubs. The Rust side (src/hubs.rs) holds the
// connections and sends the whole board as the `board` event whenever it changes.
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const android = /Android/.test(navigator.userAgent);

let board = { hubs: [], sessions: [] };
let earlierOpen = false;
let scanning = false;
const $ = (id) => document.getElementById(id);

// Builds an element; strings become text nodes, so nothing from a hub is parsed as HTML.
function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === false || v == null) continue;
    if (k === "class") el.className = v;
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

const gone = (s) => s.ended || !s.connected;

function sessionState(s) {
  if (s.ended) return ["ended", "ended"];
  if (!s.connected) return ["away", "away"];
  if (s.busy) return ["busy", "working"];
  return ["idle", "idle"];
}

function agentState(a) {
  if (a.running) return a.busy ? "working" : a.status === "running" ? "" : a.status;
  return a.status === "completed" ? "done" : a.status;
}

function agentList(agents, hidden) {
  if (!agents.length && !hidden) return null;
  return h("ul", { class: "agents" },
    agents.map((a) => {
      const failed = !a.running && a.status !== "completed";
      return h("li", { class: `agent ${a.running ? "running" : "done"} ${a.busy ? "busy" : ""} ${failed ? "failed" : ""}` },
        h("div", { class: "a-line" },
          h("span", { class: "a-type" }, a.agent_type),
          h("span", { class: "a-desc" }, a.description || ""),
          h("span", { class: "a-state" }, agentState(a))),
        agentList(a.children, 0));
    }),
    hidden ? h("li", { class: "a-more" }, `${hidden} earlier finished`) : null);
}

function sessionCard(s) {
  const [cls, label] = sessionState(s);
  const meta = [s.machine];
  if (gone(s)) meta.push(`${s.ended ? "ended" : "last heard"} ${ago(s.last_ms)}`);
  if (!s.live) meta.push("hub offline, may be out of date");
  return h("button", {
    class: `session ${s.live ? "" : "stale"}`,
    onclick: () => { location.hash = `#session/${encodeURIComponent(s.hub_id)}/${encodeURIComponent(s.session_id)}`; },
  },
    h("div", { class: "s-top" },
      h("span", { class: "s-project" }, s.project),
      s.branch ? h("span", { class: "s-branch" }, s.branch) : null,
      h("span", { class: `state ${cls}` }, h("i"), label)),
    s.name ? h("div", { class: "s-name" }, s.name) : null,
    h("div", { class: "s-meta" }, meta.join(" · ")),
    agentList(s.agents, s.finished_hidden));
}

function renderBoard() {
  const root = $("board");
  const running = board.sessions.filter((s) => !gone(s));
  const earlier = board.sessions.filter(gone);
  $("board-count").textContent = running.length === 1 ? "1 session" : `${running.length} sessions`;
  const parts = [];
  if (!board.hubs.length) {
    parts.push(h("div", { class: "empty-board" },
      h("p", { class: "lead" }, "No machine paired yet."),
      h("p", { class: "empty" }, "Pair a machine's hub to see its sessions and agents here."),
      h("button", { class: "primary", onclick: () => { location.hash = "#pair"; } }, "Pair a machine")));
  } else if (!running.length) {
    parts.push(h("div", { class: "empty-board" },
      h("p", { class: "lead" }, "Nothing running."),
      h("p", { class: "empty" }, "Sessions started with the hub's mod show up here.")));
  } else {
    parts.push(h("div", { class: "sessions" }, running.map(sessionCard)));
  }
  if (earlier.length) {
    const details = h("details", { class: "earlier", open: earlierOpen },
      h("summary", {}, `Ended or away (${earlier.length})`),
      h("div", { class: "sessions" }, earlier.map(sessionCard)));
    details.addEventListener("toggle", () => { earlierOpen = details.open; });
    parts.push(details);
  }
  root.replaceChildren(...parts);
}

function hubStatus(hub) {
  const st = hub.status;
  switch (st.state) {
    case "connected": return `connected via ${st.address}`;
    case "connecting": return "connecting…";
    // rustls appends a documentation URL to some errors.
    case "disconnected": return `offline, retrying: ${st.error.replace(/:? ?https?:\/\/\S+/g, "")}`;
    case "refused": return `refused (${st.reason}); remove it and pair again`;
    default: return st.state;
  }
}

function removeButton(hub) {
  let armed = null;
  const btn = h("button", { class: "m-remove" }, "Remove");
  btn.addEventListener("click", async () => {
    if (!armed) {
      btn.textContent = "Remove?";
      btn.classList.add("confirm");
      armed = setTimeout(() => { armed = null; btn.textContent = "Remove"; btn.classList.remove("confirm"); }, 3000);
      return;
    }
    clearTimeout(armed);
    try { await invoke("remove_hub", { hubId: hub.hub_id }); } catch (e) { btn.textContent = String(e); }
  });
  return btn;
}

function renderMachines() {
  const root = $("machines");
  if (!board.hubs.length) {
    root.replaceChildren(h("p", { class: "empty" }, "None yet."));
    return;
  }
  root.replaceChildren(h("ul", { class: "machines" }, board.hubs.map((hub) =>
    h("li", { class: `machine ${hub.status.state}` },
      h("span", { class: "m-dot" }),
      h("div", { class: "m-text" },
        h("div", { class: "m-name" }, hub.machine),
        h("div", { class: "m-status" }, hubStatus(hub))),
      removeButton(hub)))));
}

function renderLive() {
  const live = $("live");
  const n = board.hubs.length;
  const up = board.hubs.filter((x) => x.status.state === "connected").length;
  live.className = "live " + (!n ? "" : up === n ? "ok" : up ? "stale" : "error");
  $("live-text").textContent = !n ? "No hub" : up === n ? "Live" : up ? `${up} of ${n} live` : "Offline";
}

function renderSession() {
  const m = /^#session\/([^/]+)\/(.+)$/.exec(location.hash);
  if (!m) return;
  const [hubId, sid] = [decodeURIComponent(m[1]), decodeURIComponent(m[2])];
  const s = board.sessions.find((x) => x.hub_id === hubId && x.session_id === sid);
  $("session-title").textContent = s ? s.project : "Session";
  if (!s) {
    $("session-head").replaceChildren(h("p", { class: "empty" }, "This session is no longer on the hub."));
    return;
  }
  const [cls, label] = sessionState(s);
  $("session-head").replaceChildren(...[
    h("div", { class: "s-top" },
      h("span", { class: "s-branch" }, s.branch || "no branch"),
      h("span", { class: `state ${cls}` }, h("i"), label)),
    s.name ? h("div", { class: "s-name" }, s.name) : null,
    h("div", { class: "s-meta" }, `${s.machine} · ${s.session_id}`),
    agentList(s.agents, s.finished_hidden),
  ].filter(Boolean));
}

function render() {
  renderLive();
  renderBoard();
  renderMachines();
  renderSession();
}

// Screens by the URL's hash, so Android's back gesture goes back a screen.
async function route() {
  const hash = location.hash;
  if (scanning && hash !== "#scan") {
    scanning = false;
    document.documentElement.classList.remove("scanning");
    $("scanner").hidden = true;
    invoke("plugin:barcode-scanner|cancel").catch(() => {});
  }
  $("home").hidden = !(hash === "" || hash === "#");
  $("pair").hidden = !(hash === "#pair" || hash === "#scan");
  $("session").hidden = !hash.startsWith("#session/");
  if (hash === "#pair") $("pair-status").textContent = "";
  if (hash.startsWith("#session/")) renderSession();
  window.scrollTo(0, 0);
}

function setStatus(text, kind) {
  const el = $("pair-status");
  el.textContent = text;
  el.className = `status ${kind || ""}`;
}

async function pair(payload) {
  payload = payload.trim();
  if (!payload) return setStatus("Paste the text or scan the code first.", "error");
  $("pair-go").disabled = true;
  setStatus("Pairing…");
  try {
    const machine = await invoke("pair", { payload });
    setStatus(`Paired with ${machine}.`, "ok");
    $("payload").value = "";
    setTimeout(() => { if (location.hash === "#pair") history.back(); }, 700);
  } catch (e) {
    setStatus(String(e), "error");
  } finally {
    $("pair-go").disabled = false;
  }
}

async function scan() {
  try {
    const perm = await invoke("plugin:barcode-scanner|request_permissions");
    if (perm.camera !== "granted") {
      setStatus("The camera permission was refused; allow it in the app's settings, or paste the text.", "error");
      return;
    }
    scanning = true;
    location.hash = "#scan";
    document.documentElement.classList.add("scanning");
    $("scanner").hidden = false;
    const result = await invoke("plugin:barcode-scanner|scan", { windowed: true, formats: ["QR_CODE"] });
    endScan();
    $("payload").value = result.content;
    await pair(result.content);
  } catch (e) {
    endScan();
    if (!/cancel/i.test(String(e))) setStatus(`Scanning failed: ${e}`, "error");
  }
}

// After the scanner has stopped by itself: leave the scan screen without cancelling it again.
function endScan() {
  scanning = false;
  document.documentElement.classList.remove("scanning");
  $("scanner").hidden = true;
  if (location.hash === "#scan") history.back();
}

document.addEventListener("click", (e) => {
  if (e.target.closest("[data-back]")) history.back();
});
$("pair-open").addEventListener("click", () => { location.hash = "#pair"; });
$("pair-go").addEventListener("click", () => pair($("payload").value));
$("scan").hidden = !android;
$("scan").addEventListener("click", scan);
window.addEventListener("hashchange", route);
// A connection may have died while the page was away or the network changed. On Android the
// Rust side already reconnects on the activity's resume.
window.addEventListener("online", () => invoke("reconnect"));
document.addEventListener("visibilitychange", () => {
  if (!android && document.visibilityState === "visible") invoke("reconnect");
});
// Relative times on the board ("5 min ago") age without an update.
setInterval(() => { if (location.hash === "" || location.hash === "#") renderBoard(); }, 30000);

listen("board", (e) => { board = e.payload; render(); });
invoke("board").then((b) => { board = b; render(); });
if (location.hash) history.replaceState(null, "", location.pathname);
route();
