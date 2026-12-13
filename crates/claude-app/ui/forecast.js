// The words of a limit's forecast, as the terminal client's usage screen has them
// (crates/claude-tui/src/usage_text.rs, `forecast_line`). Pure: `when` formats a time.
"use strict";

const Forecast = (() => {
  const num = (v) => typeof v === "number" && Number.isFinite(v);

  // ` ± 3.2` when the forecast has a spread.
  const spread = (f) => (num(f.spread) ? ` ± ${f.spread.toFixed(1)}` : "");

  const atReset = (f) => `${fmtPct(Math.min(100, f.expected_at_reset))} at reset${spread(f)}`;

  // The Pace card's Expected: when the limit runs out, else where it ends up at reset.
  function expected(f, when) {
    return f.crosses_at ? `100% ${when(f.crosses_at)}${spread(f)}` : atReset(f);
  }

  // `expected X at reset ± s · runs out <when> | could run out <when> · budget X a day`; null for a
  // limit that isn't projected.
  function line(f, when) {
    if (!f || f.state !== "projected" || !num(f.expected_at_reset)) return null;
    const parts = [`expected ${atReset(f)}`];
    if (f.crosses_at) parts.push(`runs out ${when(f.crosses_at)}`);
    else if (f.upper_crosses_at) parts.push(`could run out ${when(f.upper_crosses_at)}`);
    if (num(f.daily_budget)) parts.push(`budget ${fmtPct(f.daily_budget)} a day`);
    return parts.join(" · ");
  }

  return { line, expected };
})();
