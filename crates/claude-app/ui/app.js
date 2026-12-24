// The home screen (the inbox of open questions, the board of every session, the machines),
// pairing, and the routes between screens. The Rust side (src/hubs.rs) holds the connections and
// sends the whole board as the `board` event whenever it changes; transcripts are in
// transcript.js.
"use strict";

const { listen } = window.__TAURI__.event;
const android = /Android/.test(navigator.userAgent);

let board = { hubs: [], orchestrators: [], sessions: [], inbox: [], starts: [], queue: { unseen: [], open: [], history: [] } };
let earlierOpen = false;
let foldedProjects = (() => {
  try { return new Set(JSON.parse(localStorage.getItem("board.folded")) || []); } catch { return new Set(); }
})();
let scanning = false;
// A link waiting for its session to show up on the board: { session_id, question, until }.
let pendingLink = null;

const gone = (s) => s.ended || !s.connected;

function hubOf(s) {
  return board.hubs.find((x) => x.hub_id === s.hub_id);
}

// A clock time, with the date when it isn't today.
function since(ms) {
  const d = new Date(ms);
  if (d.toDateString() === new Date().toDateString()) return clock(ms);
  return `${d.toLocaleDateString([], { day: "numeric", month: "short" })} ${clock(ms)}`;
}

function unreachable(down) {
  return down ? `unreachable since ${since(down)}` : "unreachable";
}

function sessionState(s) {
  if (s.ended) return ["ended", "ended"];
  if (!s.live) return ["stale", "stale"];
  if (!s.connected) return ["away", "away"];
  if (Board.waiting(s, board.inbox)) return ["waiting", "waiting"];
  if (s.busy) return ["busy", "working"];
  return Running.state(s) || ["idle", "idle"];
}

function agentState(a) {
  if (a.running) return a.busy ? "working" : a.status;
  return a.status === "completed" ? "done" : a.status;
}

// The agent tree; with `open`, each agent is a button that opens its transcript.
function agentList(agents, open) {
  if (!agents.length) return null;
  return h("ul", { class: "agents" },
    Agents.order(agents).map((a) => {
      const failed = !a.running && a.status !== "completed";
      const line = h(open ? "button" : "div", {
        class: "a-line",
        onclick: open ? (e) => { e.stopPropagation(); open(a.id); } : null,
      },
        h("span", { class: "a-type" }, a.agent_type),
        h("span", { class: "a-desc" }, a.description || ""),
        h("span", { class: "a-state" }, agentState(a)),
        open ? h("span", { class: "chev" }, "›") : null);
      return h("li", { class: `agent ${a.running ? "running" : "done"} ${a.busy ? "busy" : ""} ${failed ? "failed" : ""}` },
        line, agentList(a.children, open));
    }));
}

function questionsOf(s) {
  return board.inbox.filter((q) => q.hub_id === s.hub_id && q.session_id === s.session_id).length;
}

// `grouped`: the card sits under its project's heading, so its title is the branch.
function sessionCard(s, grouped) {
  const [cls, label] = sessionState(s);
  const meta = [s.machine];
  if (gone(s)) meta.push(`${s.ended ? "ended" : "last heard"} ${ago(s.last_ms)}`);
  if (!s.live) meta.push(unreachable((hubOf(s) || {}).down_since_ms));
  const asks = questionsOf(s);
  return h("button", {
    class: `session ${s.live ? "" : "stale"}`,
    onclick: () => { location.hash = Transcript.route(s); },
  },
    h("div", { class: "s-top" },
      grouped
        ? h("span", { class: "s-project" }, s.branch || "no branch")
        : [h("span", { class: "s-project" }, s.project), s.branch ? h("span", { class: "s-branch" }, s.branch) : null],
      h("span", { class: `state ${cls}` }, h("i"), label)),
    s.name ? h("div", { class: "s-name" }, s.name) : null,
    h("div", { class: "s-meta" }, meta.join(" · "),
      asks ? h("span", { class: "s-asks" }, asks === 1 ? "1 question" : `${asks} questions`) : null),
    agentList(s.agents));
}

function projectGroup(g) {
  const folded = foldedProjects.has(g.project);
  const waiting = folded && g.sessions.some((s) => Board.waiting(s, board.inbox));
  const head = h("button", {
    class: "b-head",
    onclick: () => {
      if (!foldedProjects.delete(g.project)) foldedProjects.add(g.project);
      try { localStorage.setItem("board.folded", JSON.stringify([...foldedProjects])); } catch {}
      renderBoard();
    },
  },
    h("span", { class: "b-chev" }, folded ? "▸" : "▾"),
    h("span", { class: "b-name" }, g.project),
    h("span", { class: "b-count" }, String(g.sessions.length)),
    waiting ? h("span", { class: "b-waiting" }, "waiting") : null);
  return h("div", { class: "b-group" }, head,
    folded ? null : h("div", { class: "sessions" }, g.sessions.map((s) => sessionCard(s, true))));
}

function renderInbox() {
  const list = board.inbox;
  $("inbox-count").textContent = list.length ? String(list.length) : "";
  $("inbox-card").classList.toggle("has", list.length > 0);
  if (!list.length) {
    // With review items below, the empty line would only be noise.
    $("inbox").replaceChildren(Queue.hasItems() ? "" : h("p", { class: "empty" }, "No open questions."));
    return;
  }
  $("inbox").replaceChildren(h("div", { class: "asks" }, list.map((q) => {
    const where = [q.machine];
    if (q.name) where.push(q.name);
    return h("button", {
      class: `ask ${q.live ? "" : "stale"}`,
      onclick: () => {
        location.hash = Transcript.route({ hub_id: q.hub_id, session_id: q.session_id, agent_id: q.agent_id }, q.question_id);
      },
    },
      h("div", { class: "s-top" },
        h("span", { class: "s-project" }, q.project),
        q.branch ? h("span", { class: "s-branch" }, q.branch) : null,
        h("span", { class: "ask-wait" }, q.sending ? "sending…" : waited(q.asked_ms))),
      q.agent ? h("div", { class: "ask-agent" }, h("span", { class: "a-type" }, q.agent.agent_type), h("span", { class: "a-desc" }, q.agent.description)) : null,
      h("div", { class: "ask-q" },
        q.header ? h("span", { class: "q-header" }, q.header) : null,
        h("span", { class: "ask-text" }, q.question),
        q.count > 1 ? h("span", { class: "ask-more" }, ` (+${q.count - 1} more)`) : null),
      h("div", { class: "s-meta" }, where.join(" · ")));
  })));
}

// This app's starts still on their way. An orchestrator's shows on its row instead.
function startShown(s) {
  if (s.orchestrator || s.on_board || s.state === "lost") return false;
  return Board.shown(s, Date.now());
}

function startCard(s) {
  const hub = board.hubs.find((x) => x.hub_id === s.hub_id);
  const label = s.state === "failed" ? (s.reason === "untrusted" ? "trust prompt" : s.reason === "no_hello" ? "no word yet" : "failed") : "starting";
  return h("button", {
    class: "session starting",
    onclick: () => NewSession.push(`#start/${encodeURIComponent(s.hub_id)}/${encodeURIComponent(s.start_id)}`),
  },
    h("div", { class: "s-top" },
      h("span", { class: "s-project" }, (s.path || s.root).split("/").pop()),
      h("span", { class: `state ${s.state === "failed" ? "failed" : "busy"}` }, h("i"), label)),
    h("div", { class: "s-meta" }, [hub ? hub.machine : "", NewSession.backendName(s.hub_id, s.backend), s.model, s.agent].filter(Boolean).join(" · ")));
}

// The question open on an orchestrator's card: { hub_id, sending, error }.
let orchAsk = null;

const startHash = (hubId, startId) => `#start/${encodeURIComponent(hubId)}/${encodeURIComponent(startId)}`;

// The state's class and word on an orchestrator's card, and the note beside the machine.
function orchestratorState({ kind, session, start }) {
  if (kind === "running") return [...sessionState(session), ""];
  if (kind === "offline") return ["stale", "unreachable", ""];
  if (kind === "off") return ["ended", "not running", "tap to start it"];
  const note = NewSession.orchestratorNote(start);
  if (kind === "starting") return ["busy", "starting", note];
  if (kind === "trust") return ["failed", "trust prompt", note];
  if (kind === "failed") return ["failed", "failed", note];
  return start.reason === "running" ? ["idle", "connecting", note] : ["failed", "no word yet", note];
}

async function sendOrchestrator(hubId) {
  const ask = orchAsk;
  ask.sending = true;
  ask.error = null;
  const sent = invoke("start_orchestrator", { hubId }).then((id) => ({ id }), (e) => ({ error: String(e) }));
  // Called at the tap: the side pane's mark of it doesn't last until the command answers.
  fromSideThen(async () => {
    const { id, error } = await sent;
    ask.sending = false;
    if (error) ask.error = error;
    else if (orchAsk === ask) orchAsk = null;
    renderBoard();
    if (!error) NewSession.push(startHash(hubId, id));
  });
  renderBoard();
}

function orchestratorCard(o) {
  const state = Board.orchestrator(o, board, Date.now());
  const { kind, session: s, start } = state;
  const [cls, label, note] = orchestratorState(state);
  const offers = kind === "off" || kind === "failed";
  if (!offers && orchAsk && orchAsk.hub_id === o.hub_id) orchAsk = null;
  const ask = orchAsk && orchAsk.hub_id === o.hub_id ? orchAsk : null;
  const tap = () => {
    if (kind === "running") {
      location.hash = Transcript.route(s);
    } else if (kind === "starting" || kind === "trust" || kind === "waiting") {
      fromSideThen(() => NewSession.push(startHash(o.hub_id, start.start_id)));
    } else if (offers && !ask) {
      orchAsk = { hub_id: o.hub_id };
      renderBoard();
    }
  };
  const asks = s ? questionsOf(s) : 0;
  const meta = [o.machine];
  if (s && !s.live) meta.push(unreachable((hubOf(s) || {}).down_since_ms));
  return h("div", { class: `orch ${o.live ? "" : "stale"}` },
    h("button", { class: "orch-main", onclick: tap },
      h("div", { class: "s-top" },
        h("span", { class: "orch-name" }, "◆ Orchestrator"),
        h("span", { class: `state ${cls}` }, h("i"), label)),
      h("div", { class: "s-meta" }, meta.join(" · "),
        note ? h("span", { class: `orch-note ${kind === "failed" || kind === "trust" ? "error" : ""}` }, ` · ${note}`) : null,
        asks ? h("span", { class: "s-asks" }, asks === 1 ? "1 question" : `${asks} questions`) : null),
      s && s.name ? h("div", { class: "s-name" }, s.name) : null,
      s ? agentList(s.agents) : null),
    ask ? h("div", { class: "c-confirm" },
      h("p", { class: "c-q" }, `Start the orchestrator on ${o.machine}?`),
      h("div", { class: "c-buttons" },
        h("button", { class: "c-cancel", onclick: () => { orchAsk = null; renderBoard(); } }, "Cancel"),
        h("button", { class: "m-go", disabled: !!ask.sending, onclick: () => sendOrchestrator(o.hub_id) }, "Start")),
      ask.error ? h("p", { class: "status error" }, ask.error) : null) : null);
}

function renderBoard() {
  const root = $("board");
  const sessions = Board.ordinary(board.sessions);
  const running = sessions.filter((s) => !gone(s));
  const earlier = sessions.filter(gone);
  const starting = board.starts.filter(startShown);
  $("new-open").hidden = !board.hubs.length;
  $("board-count").textContent = running.length === 1 ? "1 session" : `${running.length} sessions`;
  const parts = board.orchestrators.map(orchestratorCard);
  if (!board.hubs.length) {
    parts.push(h("div", { class: "empty-board" },
      h("p", { class: "lead" }, "No machine paired yet."),
      h("button", { class: "primary", onclick: () => { location.hash = "#pair"; } }, "Pair a machine")));
  } else if (!running.length && !starting.length) {
    parts.push(h("div", { class: "empty-board" },
      h("p", { class: "lead" }, board.orchestrators.some((o) => o.session_id) ? "Nothing else running." : "Nothing running."),
      h("button", { class: "primary", onclick: () => NewSession.push("#new") }, "Start a session")));
  } else {
    if (starting.length) parts.push(h("div", { class: "sessions" }, starting.map(startCard)));
    parts.push(...Board.groups(running).map(projectGroup));
  }
  if (earlier.length) {
    const details = h("details", { class: "earlier", open: earlierOpen },
      h("summary", {}, `Ended or away (${earlier.length})`),
      h("div", { class: "sessions" }, earlier.map((s) => sessionCard(s))));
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
    case "disconnected": return `${unreachable(hub.down_since_ms)} · ${st.error.replace(/:? ?https?:\/\/\S+/g, "")}`;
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
  $("reconnect-all").hidden = board.hubs.every((x) => x.status.state === "connected");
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
      hub.status.state === "connected" ? null
        : h("button", { class: "m-remove", onclick: () => invoke("reconnect", { hubId: hub.hub_id }) }, "Reconnect"),
      removeButton(hub)))));
}

function renderLive() {
  const live = $("live");
  const n = board.hubs.length;
  const up = board.hubs.filter((x) => x.status.state === "connected").length;
  live.className = "live " + (!n ? "" : up === n ? "ok" : up ? "stale" : "error");
  $("live-text").textContent = !n ? "No hub" : up === n ? "Live" : up ? `${up} of ${n} live` : "Offline";
}

// ---- the transcript screen's header ----

// The model and effort under the title, a button to the picker while the session can switch.
function renderModel(s) {
  let el = $("t-model");
  if (!el) {
    el = h("button", { id: "t-model", class: "t-model", onclick: () => Transcript.openModels() });
    $("t-sub").after(el);
  }
  const switches = !!s && Transcript.canSwitch();
  const line = s ? Agents.modelLine(s) || (switches ? "Model" : "") : "";
  const words = [s && s.backend && s.backend.name, line].filter(Boolean).join(" · ");
  el.hidden = !words;
  el.disabled = !switches;
  el.textContent = words;
}

function renderTranscriptHead(head) {
  const key = Transcript.current();
  if (!key) return;
  Git.onBoard();
  if (!head) {
    $("t-title").textContent = "Session";
    $("t-sub").textContent = "";
    $("t-state").replaceChildren();
    $("t-agents").replaceChildren();
    renderModel(null);
    return;
  }
  const s = head.session;
  renderModel(key.agent_id ? null : s);
  const [cls, label] = sessionState(s);
  const agent = head.agent;
  $("t-title").textContent = s.project;
  const sub = [s.branch || "no branch", s.machine];
  if (s.name) sub.push(s.name);
  if (!s.live) sub.push(unreachable((hubOf(s) || {}).down_since_ms));
  $("t-sub").textContent = sub.join(" · ");
  let state = [cls, label];
  if (key.agent_id) {
    if (!agent) state = ["ended", "agent"];
    else if (agent.running) state = [agent.busy ? "busy" : "idle", agentState(agent)];
    else state = ["ended", agent.status === "completed" ? "done" : agent.status];
  }
  $("t-state").className = `state ${state[0]}`;
  $("t-state").replaceChildren(h("i"), state[1]);

  // Which conversation: the session's, or one of its agents'.
  const openAgent = (id) => {
    const next = Transcript.route({ hub_id: key.hub_id, session_id: key.session_id, agent_id: id });
    go(next);
  };
  const parts = [];
  if (key.agent_id) {
    parts.push(h("div", { class: "t-agent-head" },
      h("span", { class: "a-type" }, agent ? agent.agent_type : "agent"),
      h("span", { class: "a-desc" }, agent ? agent.description : key.agent_id),
      h("button", {
        class: "text-btn",
        onclick: () => go(Transcript.route({ hub_id: key.hub_id, session_id: key.session_id })),
      }, "Session ›"),
      h("button", { class: "text-btn", onclick: () => go(Agents.route(s)) }, "Tree ›")));
    const full = Agents.find(s.tree, key.agent_id);
    if (full && full.context) parts.push(h("div", { class: "t-ctx" }, Agents.meter(full.context)));
  } else {
    const total = countAgents(s.tree);
    const running = countRunning(s.tree);
    if (s.spend || s.limits) {
      parts.push(h("button", { class: "t-treebtn spend", onclick: () => go(Agents.route(s)) },
        Agents.halves(s),
        Running.strip(s),
        h("span", { class: "t-line" },
          h("span", { class: "t-count" }, total ? `${total} agents${running ? ` · ${running} running` : ""}` : "No agents"),
          h("span", { class: "chev" }, "›"))));
    } else {
      parts.push(h("button", { class: "t-treebtn", onclick: () => go(Agents.route(s)) },
        Agents.meter(s.context),
        h("span", { class: "t-count" }, total ? `${total} agents${running ? ` · ${running} running` : ""}` : ""),
        h("span", { class: "chev" }, "›"),
        Running.strip(s)));
    }
  }
  $("t-agents").replaceChildren(...parts);
}

function countAgents(list) {
  return list.reduce((n, a) => n + 1 + countAgents(a.children), 0);
}

function countRunning(list) {
  return list.reduce((n, a) => n + (a.running ? 1 : 0) + countRunning(a.children), 0);
}

// The board without the figures the home screen doesn't show: they change every couple of
// seconds while agents run, and would redraw it for nothing.
let drawnKey = "";
const withoutFigures = (k, v) => (k === "tree" || k === "context" || k === "usage" || k === "spend" || k === "crons" ? undefined : v);

function render() {
  const key = JSON.stringify(board, withoutFigures);
  if (key !== drawnKey) {
    drawnKey = key;
    renderLive();
    renderInbox();
    renderBoard();
    renderMachines();
  }
  Queue.onBoard(board.queue, board.hubs);
  NewSession.onBoard();
  Usage.tick();
  Locks.tick();
  Agents.render();
  Git.onBoard();
  followLink();
}

// ---- routes ----

// Session transcript (0), its agent tree (1) and one agent's transcript (2) stay one chain: a move
// deeper pushes an entry that remembers the hashes below it, a move to one of those goes back to
// it, and a move across at the same depth, or to a level not below, replaces the entry.
const baseHash = (hash) => hash.replace(/\/q\/[^/]+$/, "");

function levelOf(hash) {
  if (/^#agents\//.test(hash)) return 1;
  const t = Transcript.parse(hash);
  return t ? (t.key.agent_id ? 2 : 0) : -1;
}

// Entries above home in the current history entry (history.state.level), so a tap in the side pane can
// unwind to home before it opens something.
let level = 0;

function go(target) {
  const here = location.hash;
  const from = levelOf(here);
  const to = levelOf(target);
  if (from < 0 || to < 0) { location.hash = target; return; }
  const chain = (history.state && history.state.chain) || [];
  if (to > from) {
    history.pushState({ chain: [...chain, here], level: level + 1 }, "", target);
  } else if (to < from) {
    const at = chain.map(baseHash).lastIndexOf(baseHash(target));
    if (at >= 0) { history.go(at - chain.length); return; }
    history.replaceState({ chain, level }, "", target);
  } else {
    history.replaceState({ chain, level }, "", target);
  }
  route();
}

// From 720px wide, home stays beside whatever else is open (style.css, html.wide).
const wide = window.matchMedia("(min-width: 720px)");
wide.addEventListener("change", () => route());

// Screens by the URL's hash, so Android's back gesture goes back a screen.
function route() {
  const hash = location.hash;
  if (scanning && hash !== "#scan") {
    scanning = false;
    document.documentElement.classList.remove("scanning");
    $("scanner").hidden = true;
    invoke("plugin:barcode-scanner|cancel").catch(() => {});
  }
  const atHome = hash === "" || hash === "#";
  if (atHome) {
    level = 0;
  } else if (history.state && typeof history.state.level === "number") {
    level = history.state.level;
  } else {
    level += 1;
    history.replaceState({ ...(history.state || {}), level }, "");
  }
  const transcript = Transcript.parse(hash);
  NewSession.routed(hash);
  Usage.routed(hash);
  Locks.routed(hash);
  Agents.routed(hash);
  Queue.routed(hash);
  Settings.routed(hash);
  Git.routed(hash);
  const full = hash === "#usage" || hash === "#scan";
  const root = document.documentElement;
  root.classList.toggle("wide", wide.matches);
  root.classList.toggle("detail", !atHome);
  root.classList.toggle("full", full);
  $("home").hidden = !(atHome || (wide.matches && !full));
  $("pair").hidden = !(hash === "#pair" || hash === "#scan");
  $("session").hidden = !transcript;
  document.documentElement.classList.toggle("in-transcript", !!transcript);
  if (hash === "#pair") {
    $("pair-status").textContent = "";
    if (!$("pair-name").value) invoke("device_name").then((n) => { if (!$("pair-name").value) $("pair-name").value = n; }, () => {});
  }
  if (transcript) {
    Transcript.open(transcript.key, transcript.question);
    renderTranscriptHead(Transcript.head());
  } else {
    Transcript.close();
    for (const s of document.querySelectorAll(".screen")) if (!(wide.matches && s.id === "home")) s.scrollTop = 0;
  }
}

// ---- links: claude-app://session/<session id>[?q=<question id>], claude-app://queue[/<hub>/<item>] ----

// A link from a notification opens over home, so back goes home whatever was on screen.
function openFromLink(target) {
  if (location.hash !== "" && location.hash !== "#") history.replaceState({ level: 0 }, "", location.pathname);
  level = 0;
  location.hash = target;
}

function takeLink(link) {
  let url;
  try { url = new URL(link); } catch { return; }
  if (url.protocol === "claude-app:" && url.hostname === "home") {
    if (location.hash !== "" && location.hash !== "#") {
      history.replaceState({ level: 0 }, "", location.pathname);
      route();
    }
    return;
  }
  if (url.protocol === "claude-app:" && url.hostname === "queue") {
    openFromLink(Queue.linkHash(url));
    return;
  }
  if (url.protocol !== "claude-app:" || url.hostname !== "session") return;
  const sessionId = decodeURIComponent(url.pathname.replace(/^\/+/, ""));
  if (!sessionId) return;
  pendingLink = { session_id: sessionId, question: url.searchParams.get("q"), until: Date.now() + 30000 };
  if (!followLink()) toast("Waiting for its machine…");
}

// Opens the pending link's session once a hub has it; true when done.
function followLink() {
  if (!pendingLink) return false;
  if (Date.now() > pendingLink.until) {
    pendingLink = null;
    toast("That session isn't on any paired machine.");
    return false;
  }
  const s = board.sessions.find((x) => x.session_id === pendingLink.session_id);
  if (!s) return false;
  let question = pendingLink.question;
  pendingLink = null;
  // A notification may not know the question: open the session's oldest open one, if any.
  const asks = board.inbox.filter((q) => q.hub_id === s.hub_id && q.session_id === s.session_id);
  const ask = asks.find((q) => q.question_id === question) || (question ? null : asks[0]);
  if (ask) question = ask.question_id;
  const next = Transcript.route({ hub_id: s.hub_id, session_id: s.session_id, agent_id: ask ? ask.agent_id : null }, question);
  openFromLink(next);
  return true;
}

async function checkLink() {
  const link = await invoke("take_link").catch(() => null);
  if (link) takeLink(link);
}

// ---- pairing ----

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
    const machine = await invoke("pair", { payload, name: $("pair-name").value.trim() || null });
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
      setStatus("Camera permission refused", "error");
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
  if (e.target.closest("[data-back]")) {
    // Opened from a link with nothing to go back to: go home instead of leaving the app.
    if (history.length <= 1) location.hash = ""; else history.back();
  }
});
$("new-open").addEventListener("click", () => fromSideThen(() => NewSession.push("#new")));
$("pair-open").addEventListener("click", () => { location.hash = "#pair"; });
$("reconnect-all").addEventListener("click", () => invoke("reconnect"));
$("pair-go").addEventListener("click", () => pair($("payload").value));
$("scan").hidden = !android;
$("scan").addEventListener("click", scan);

// A tap in the side pane with a screen open replaces that screen: go back to home first, then open the
// target, so Back from it returns home and nothing of the old screen stays under it.
// The flag outlives the click by 100ms: hashchange is a separate task and can come after a 0ms timer.
let fromSide = false;
let afterHome = null;
$("home").addEventListener("click", () => {
  if (!wide.matches || !document.documentElement.classList.contains("detail")) return;
  fromSide = true;
  setTimeout(() => { fromSide = false; }, 100);
}, true);

function fromSideThen(open) {
  if (fromSide && level > 0) {
    afterHome = open;
    history.go(-level);
  } else {
    open();
  }
}

window.addEventListener("hashchange", () => {
  if (afterHome) {
    const open = afterHome;
    afterHome = null;
    if (location.hash === "" || location.hash === "#") {
      level = 0;
      open();
      return;
    }
  } else if (fromSide && level > 0 && !(history.state && typeof history.state.level === "number")) {
    const target = location.hash;
    afterHome = () => { location.hash = target; };
    history.go(-(level + 1));
    return;
  }
  route();
});
// A connection may have died while the page was away or the network changed. On Android the
// Rust side already reconnects on the activity's resume.
window.addEventListener("online", () => invoke("reconnect"));
document.addEventListener("visibilitychange", () => {
  if (!android && document.visibilityState === "visible") invoke("reconnect");
});
// Relative times ("5 min ago", how long a question has waited) age without an update.
setInterval(() => {
  if (location.hash === "" || location.hash === "#") { renderInbox(); renderBoard(); }
  Queue.tick();
  Usage.tick();
  Locks.tick();
  Agents.tick();
}, 30000);

Transcript.onHead(renderTranscriptHead);
Usage.onChange(() => {
  if (Transcript.current()) renderTranscriptHead(Transcript.head());
  Agents.render();
});
listen("board", (e) => { board = e.payload; render(); });
listen("transcript", (e) => Transcript.apply(e.payload));
listen("link", () => checkLink());
listen("dictation", (e) => Dictation.receive(e.payload));
Dictation.refresh();
// The first answer can come after a newer event.
let usageHeard = false;
listen("usage", (e) => { usageHeard = true; Usage.receive(e.payload); });
invoke("usage").then((u) => { if (!usageHeard) Usage.receive(u); });
let locksHeard = false;
listen("locks", (e) => { locksHeard = true; Locks.receive(e.payload); });
invoke("locks").then((l) => { if (!locksHeard) Locks.receive(l); });
listen("download", (e) => Queue.onDownload(e.payload));
invoke("downloads").then(Queue.loadDownloads);
invoke("board").then((b) => { board = b; render(); });
if (location.hash) history.replaceState(null, "", location.pathname);
route();
checkLink();
