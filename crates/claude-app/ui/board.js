// The board's grouping by project, the waiting state and the orchestrator's row. Pure data, no DOM.
"use strict";

const Board = (() => {
  const gone = (s) => s.ended || !s.connected;

  // The running sessions by project: groups in the order of their first session, each session in
  // board order.
  function groups(sessions) {
    const out = [];
    const byProject = new Map();
    for (const s of sessions) {
      if (gone(s)) continue;
      let g = byProject.get(s.project);
      if (!g) {
        g = { project: s.project, sessions: [] };
        byProject.set(s.project, g);
        out.push(g);
      }
      g.sessions.push(s);
    }
    return out;
  }

  // A live, connected session that has an open question in the inbox.
  function waiting(s, inbox) {
    if (!s.live || !s.connected || s.ended) return false;
    return (inbox || []).some((q) => q.hub_id === s.hub_id && q.session_id === s.session_id);
  }

  // The sessions with a share of the week, the largest first.
  function byShare(sessions) {
    return sessions.filter((s) => s.spend).sort((a, b) => b.spend.total.all - a.spend.total.all);
  }

  // The sessions of the ordinary list: not the ones an orchestrator's row stands for.
  const ordinary = (sessions) => sessions.filter((s) => !s.orchestrator);

  // Whether a start still shows: for ten minutes, or two once failed (a session that stopped at
  // the trust prompt or never said hello may have exited, which nothing reports).
  const shown = (start, now) => now - start.sent_ms < (start.state === "failed" ? 120000 : 600000);

  // The state of an orchestrator's row: the session that runs, else what this app's latest start
  // of it has come to.
  function orchestrator(o, board, now) {
    const session = o.session_id
      && board.sessions.find((s) => s.hub_id === o.hub_id && s.session_id === o.session_id);
    if (session) return { kind: "running", session };
    if (!o.live) return { kind: "offline" };
    const start = board.starts.filter((s) => s.orchestrator && s.hub_id === o.hub_id).pop();
    if (!start || start.state === "lost" || !shown(start, now)) return { kind: "off" };
    if (start.on_board && (start.state === "ready" || start.reason === "running")) return { kind: "off" };
    if (start.state !== "failed") return { kind: "starting", start };
    if (start.reason === "untrusted") return { kind: "trust", start };
    if (start.reason === "no_hello" || start.reason === "running") return { kind: "waiting", start };
    return { kind: "failed", start };
  }

  return { groups, waiting, byShare, ordinary, shown, orchestrator };
})();
