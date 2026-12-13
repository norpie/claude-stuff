// The board's grouping by project and the waiting state. Pure data, no DOM.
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

  return { groups, waiting, byShare };
})();
