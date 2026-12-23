// Folded messages and reports: which transcript rows fold, and what a closed one shows. Pure data,
// no DOM.
"use strict";

const Folds = (() => {
  // A message from another agent, a session or the lead, and an agent's report. What the user
  // typed or sent from a device never folds.
  function foldable(item) {
    switch (item.kind) {
      case "prompt": return !!item.from && !item.via;
      case "report": return !!item.text;
      case "agent": return !!item.report;
      default: return false;
    }
  }

  // `rest` is a message's text without its image lines.
  function firstLine(rest) {
    const line = rest.split("\n").find((l) => l.trim());
    return line ? line.trim() : "Image";
  }

  return { foldable, firstLine };
})();
