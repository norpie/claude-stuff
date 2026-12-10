// Enter in the composer (ui/enter.js): `node --test crates/claude-app/tests/enter.test.mjs`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/enter.js", import.meta.url), "utf8");
const page = (userAgent, window = {}) =>
  vm.runInNewContext(`${source}\n({ enterAction, hardwareEnter });`, { navigator: { userAgent }, window });
const ANDROID = "Mozilla/5.0 (Linux; Android 13; SM-N986B)";
const { enterAction } = page(ANDROID);
const enter = { key: "Enter", code: "Enter", keyCode: 13 };

test("a physical Enter sends, or picks in the open slash menu", () => {
  assert.equal(enterAction(enter, "press", false), "send");
  assert.equal(enterAction(enter, "press", true), "pick");
});

test("any other Enter is left to add a newline, with the menu open too", () => {
  assert.equal(enterAction(enter, null, false), null);
  assert.equal(enterAction(enter, null, true), null);
});

test("Ctrl+Enter and Shift+Enter add a newline", () => {
  assert.equal(enterAction({ ...enter, ctrlKey: true }, "press", true), "newline");
  assert.equal(enterAction({ ...enter, ctrlKey: true }, null, false), "newline");
  assert.equal(enterAction({ ...enter, shiftKey: true }, "press", false), null);
});

test("an unfinished word is never sent, and a held Enter sends once", () => {
  assert.equal(enterAction({ ...enter, isComposing: true }, "press", false), null);
  assert.equal(enterAction({ ...enter, keyCode: 229 }, "press", false), null);
  assert.equal(enterAction(enter, "repeat", false), "none");
});

test("on Android a noted press counts once, so a later on-screen Enter doesn't send", () => {
  let latest = 0;
  const { hardwareEnter } = page(ANDROID, { HardwareEnter: { latest: () => latest } });
  assert.equal(hardwareEnter(enter), null);
  latest = 1;
  assert.equal(hardwareEnter(enter), "press");
  assert.equal(hardwareEnter(enter), null);
  latest = -2;
  assert.equal(hardwareEnter(enter), "repeat");
  assert.equal(hardwareEnter(enter), null);
  latest = 3;
  assert.equal(hardwareEnter(enter), "press");
});

test("on Android without the app's answer nothing counts as physical", () => {
  assert.equal(page(ANDROID).hardwareEnter(enter), null);
});

test("on the desktop every Enter is a physical one", () => {
  const { hardwareEnter } = page("Mozilla/5.0 (X11; Linux x86_64)");
  assert.equal(hardwareEnter(enter), "press");
  assert.equal(hardwareEnter({ ...enter, repeat: true }), "repeat");
});
