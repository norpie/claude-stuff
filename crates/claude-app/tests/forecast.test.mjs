// The forecast wording (ui/forecast.js): `node --test crates/claude-app/tests/*.mjs`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const read = (name) => readFileSync(new URL(`../ui/${name}`, import.meta.url), "utf8");

function load() {
  const context = vm.createContext({});
  vm.runInContext(`${read("percent.js")}\n${read("forecast.js")}\nglobalThis.Forecast = Forecast;`, context);
  return context.Forecast;
}

const when = (t) => `@${t}`;
const projected = (extra = {}) => ({ state: "projected", expected_at_reset: 62.34, ...extra });

test("line: expected at reset, capped at 100%", () => {
  const F = load();
  assert.equal(F.line(projected(), when), "expected 62.3% at reset");
  assert.equal(F.line(projected({ expected_at_reset: 140 }), when), "expected 100.0% at reset");
});

test("line: spread with one decimal, then runs out, then budget", () => {
  const F = load();
  const f = projected({ spread: 3.25, crosses_at: "mon", daily_budget: 12.5 });
  assert.equal(F.line(f, when), "expected 62.3% at reset ± 3.3 · runs out @mon · budget 12.5% a day");
});

test("line: could run out only when it doesn't surely run out", () => {
  const F = load();
  assert.equal(F.line(projected({ upper_crosses_at: "tue" }), when), "expected 62.3% at reset · could run out @tue");
  assert.equal(F.line(projected({ crosses_at: "mon", upper_crosses_at: "tue" }), when),
    "expected 62.3% at reset · runs out @mon");
});

test("line: nothing for a blocked limit or one without a forecast", () => {
  const F = load();
  assert.equal(F.line({ state: "blocked" }, when), null);
  assert.equal(F.line(undefined, when), null);
  assert.equal(F.line({ state: "projected" }, when), null);
});

test("expected: the time it runs out, else the figure at reset, each with its spread", () => {
  const F = load();
  assert.equal(F.expected(projected({ crosses_at: "mon", spread: 2 }), when), "100% @mon ± 2.0");
  assert.equal(F.expected(projected(), when), "62.3% at reset");
  assert.equal(F.expected(projected({ spread: 1.04 }), when), "62.3% at reset ± 1.0");
});
