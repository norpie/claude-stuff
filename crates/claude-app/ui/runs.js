// Folded runs of tool calls: the transcript's display list. Pure data, no DOM.
"use strict";

const Runs = (() => {
  // The rows to show for the hub's items. Each maximal run of two or more consecutive tool items
  // becomes one `run` row, followed by its tools when it is open. `open` maps a run's id to
  // whether the user opened (true) or folded (false) it; a run not in it is open only when it ends
  // the transcript.
  function rows(items, open) {
    const out = [];
    let i = 0;
    while (i < items.length) {
      if (items[i].kind !== "tool") { out.push(items[i++]); continue; }
      let j = i;
      while (j < items.length && items[j].kind === "tool") j++;
      if (j - i < 2) { out.push(items[i]); i = j; continue; }
      const tools = items.slice(i, j);
      const id = `run:${tools[0].id}`;
      const isOpen = open.has(id) ? !!open.get(id) : j === items.length;
      out.push({ kind: "run", id, tools, open: isOpen });
      if (isOpen) out.push(...tools);
      i = j;
    }
    return out;
  }

  // `N tool calls · Read ×2 · Bash ×1`: the tool names in the order first seen.
  function label(tools) {
    const counts = new Map();
    for (const t of tools) counts.set(t.name, (counts.get(t.name) || 0) + 1);
    return [`${tools.length} tool calls`, ...[...counts].map(([name, n]) => `${name} ×${n}`)].join(" · ");
  }

  const running = (tools) => tools.some((t) => t.state === "running");

  return { rows, label, running };
})();
