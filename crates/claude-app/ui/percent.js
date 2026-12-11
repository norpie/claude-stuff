"use strict";

// A share of a usage limit, to a tenth of a percent: "0%" for none, "<0.1%" for one that would round to 0.0.
function fmtPct(v) {
  if (v == null) return "–";
  if (!(v > 0)) return "0%";
  const s = v.toFixed(1);
  return s === "0.0" ? "<0.1%" : `${s}%`;
}

// A session's or an agent's share of a usage limit: one decimal from 1%, up to three below it, and "<0.001%"
// for one that would round to none.
function fmtShare(v) {
  if (!(v > 0)) return "0%";
  if (v >= 1) return `${v.toFixed(1)}%`;
  const s = v.toFixed(3);
  return s === "0.000" ? "<0.001%" : `${Number(s)}%`;
}
