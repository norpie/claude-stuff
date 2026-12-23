// The folded messages and reports (ui/folds.js): `node --test crates/claude-app/tests/*.mjs`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/folds.js", import.meta.url), "utf8");

function load() {
  const context = vm.createContext({});
  vm.runInContext(`${source}\nglobalThis.Folds = Folds;`, context);
  return context.Folds;
}

test("messages from agents, sessions and the lead fold", () => {
  const F = load();
  for (const kind of ["agent", "session", "lead"]) {
    assert.equal(F.foldable({ kind: "prompt", text: "hi", from: { kind } }), true, kind);
  }
});

test("what the user typed or sent from a device does not fold", () => {
  const F = load();
  assert.equal(F.foldable({ kind: "prompt", text: "hi" }), false);
  assert.equal(F.foldable({ kind: "prompt", text: "hi", from: { kind: "lead" }, via: { mine: true } }), false);
});

test("a report and an agent row fold only with a report to show", () => {
  const F = load();
  assert.equal(F.foldable({ kind: "report", text: "Done." }), true);
  assert.equal(F.foldable({ kind: "report", text: null }), false);
  assert.equal(F.foldable({ kind: "agent", report: "Done." }), true);
  assert.equal(F.foldable({ kind: "agent" }), false);
  assert.equal(F.foldable({ kind: "reply", text: "Done." }), false);
});

test("the first line is the first non-blank one", () => {
  const F = load();
  assert.equal(F.firstLine("\n  \n  The build is done.  \nMore."), "The build is done.");
});

test("a message with only images is called an image", () => {
  const F = load();
  assert.equal(F.firstLine(""), "Image");
});
