// The folded tool runs (ui/runs.js): `node --test crates/claude-app/tests/*.mjs`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/runs.js", import.meta.url), "utf8");

function load() {
  const context = vm.createContext({});
  vm.runInContext(`${source}\nglobalThis.Runs = Runs;`, context);
  return context.Runs;
}

const tool = (id, name = "Read", state = "ok") => ({ kind: "tool", id, name, state });
const reply = (id) => ({ kind: "reply", id });
const ids = (rows) => Array.from(rows, (r) => r.id);

test("a lone tool call is not grouped", () => {
  const R = load();
  const rows = R.rows([reply("r1"), tool("t1"), reply("r2")], new Map());
  assert.deepEqual(ids(rows), ["r1", "t1", "r2"]);
});

test("two or more consecutive tools become one run, folded when it is not last", () => {
  const R = load();
  const rows = R.rows([tool("t1"), tool("t2"), tool("t3"), reply("r1")], new Map());
  assert.deepEqual(ids(rows), ["run:t1", "r1"]);
  assert.equal(rows[0].kind, "run");
  assert.equal(rows[0].open, false);
  assert.equal(rows[0].tools.length, 3);
});

test("the run that ends the transcript is open by default and lists its tools", () => {
  const R = load();
  const rows = R.rows([reply("r1"), tool("t1"), tool("t2")], new Map());
  assert.deepEqual(ids(rows), ["r1", "run:t1", "t1", "t2"]);
  assert.equal(rows[1].open, true);
});

test("the map overrides the default either way", () => {
  const R = load();
  const items = [tool("t1"), tool("t2"), reply("r1"), tool("t3"), tool("t4")];
  const rows = R.rows(items, new Map([["run:t1", true], ["run:t3", false]]));
  assert.deepEqual(ids(rows), ["run:t1", "t1", "t2", "r1", "run:t3"]);
});

test("runs are separate when a different item sits between them", () => {
  const R = load();
  const rows = R.rows([tool("t1"), tool("t2"), reply("r1"), tool("t3"), tool("t4")], new Map());
  assert.deepEqual(ids(rows), ["run:t1", "r1", "run:t3", "t3", "t4"]);
});

test("the label counts calls and names in first-seen order", () => {
  const R = load();
  assert.equal(R.label([tool("a", "Read"), tool("b", "Bash"), tool("c", "Read")]), "3 tool calls · Read ×2 · Bash ×1");
});

test("running: any tool still running", () => {
  const R = load();
  assert.equal(R.running([tool("a"), tool("b", "Bash", "running")]), true);
  assert.equal(R.running([tool("a"), tool("b", "Bash", "failed")]), false);
});
