// The locks line and screen (ui/locks.js) under stub DOM helpers: `node --test crates/claude-app/tests/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/locks.js", import.meta.url), "utf8");

// Elements as plain objects: { tag, attrs, kids }, with strings kept as they are.
function h(tag, attrs, ...children) {
  const kids = children.flat().filter((c) => c != null && c !== false);
  return { tag, attrs: attrs || {}, kids };
}

function element() {
  return {
    hidden: false, textContent: "", className: "", kids: [],
    addEventListener() {},
    replaceChildren(...kids) { this.kids = kids; },
    querySelectorAll() { return []; },
  };
}

function load() {
  const els = {};
  const went = [];
  const context = vm.createContext({
    h,
    $: (id) => (els[id] ??= element()),
    go: (t) => went.push(t),
    Transcript: { route: (k) => `#t/${k.hub_id}/${k.session_id}` },
    setInterval: () => 1,
    clearInterval() {},
  });
  vm.runInContext(`${source}\nglobalThis.Locks = Locks;`, context);
  return { Locks: context.Locks, els, went };
}

const MIN = 60000;
const NOW = 100 * MIN;

const run = (extra = {}) => ({
  pid: 1, repo: "claude", session: "w1", session_id: null, command: "cargo test",
  since_ms: NOW - 12 * MIN, mode: null, branch: null, step: null, long_at_ms: null, ...extra,
});
const resource = (name, holders = [], waiters = []) => ({
  name, label: name.replace(/^need-/, ""), holders, waiters,
});
const machine = (extra = {}) => ({
  hub_id: "h1", machine: "box", reachable: true, updated_ms: 1, resources: [resource("machine")],
  landings: [], ...extra,
});
const text = (node) => (typeof node === "string" ? node : node.kids.map(text).join(""));
const all = (node, pred, out = []) => {
  if (typeof node === "string") return out;
  if (pred(node)) out.push(node);
  for (const k of node.kids) all(k, pred, out);
  return out;
};
const cls = (name) => (n) => (n.attrs.class || "").split(/\s+/).includes(name);
const texts = (segs) => Array.from(segs, (s) => s.text);

test("durations", () => {
  const { Locks } = load();
  assert.equal(Locks.dur(45000), "45 s");
  assert.equal(Locks.dur(12 * MIN), "12 min");
  assert.equal(Locks.dur(65 * MIN), "1 h 05 min");
  assert.equal(Locks.dur(-5), "0 s");
});

test("a hold is long from its long_at_ms on", () => {
  const { Locks } = load();
  const r = run({ long_at_ms: 1000 });
  assert.equal(Locks.isLong(r, 999), false);
  assert.equal(Locks.isLong(r, 1000), true);
  assert.equal(Locks.isLong(run(), 1e12), false);
});

test("the home row for an idle machine", () => {
  const { Locks } = load();
  assert.deepEqual(texts(Locks.summary(machine(), NOW)), ["idle"]);
});

test("held with waiters and a landing", () => {
  const { Locks } = load();
  const m = machine({
    resources: [
      resource("machine", [run({ mode: "quiet" })], [run({ pid: 2 })]),
      resource("need-note20", [run({ pid: 3, repo: "tandem", since_ms: NOW - 3 * MIN })], [run({ pid: 4 })]),
    ],
    landings: [run({ pid: 5, branch: "b", step: "check" }), run({ pid: 6, branch: "c", step: "rebase" })],
  });
  const segs = Locks.summary(m, NOW);
  assert.deepEqual(texts(segs), ["machine: claude quiet 12 min", "note20: tandem 3 min", "2 waiting", "2 landings"]);
  assert.ok(segs.every((s) => !s.long));
  const one = machine({ landings: [run({ branch: "b", step: "s" })] });
  assert.deepEqual(texts(Locks.summary(one, NOW)), ["idle", "1 landing"]);
});

test("a long build is marked", () => {
  const { Locks } = load();
  const long = run({ mode: "build", since_ms: NOW - 31 * MIN, long_at_ms: NOW - MIN });
  const segs = Locks.summary(machine({ resources: [resource("machine", [long])] }), NOW);
  assert.deepEqual(texts(segs), ["machine: claude build 31 min · long"]);
  assert.equal(segs[0].long, true);
});

test("an unreachable machine says offline", () => {
  const { Locks } = load();
  assert.deepEqual(texts(Locks.summary(machine({ reachable: false }), NOW)), ["offline"]);
});

test("the home line is hidden without machines and names each machine", () => {
  const { Locks, els } = load();
  Locks.receive({ machines: [] });
  assert.equal(els["locks-line"].hidden, true);
  Locks.receive({ machines: [machine(), machine({ hub_id: "h2", machine: "zed", reachable: false })] });
  const line = els["locks-line"];
  assert.equal(line.hidden, false);
  assert.equal(line.kids.length, 2);
  assert.deepEqual(line.kids.map((r) => text(r.kids[0])), ["box", "zed"]);
  assert.equal(text(line.kids[1].kids[1]), "offline");
});

const ORD = ["1st", "2nd", "3rd", "4th", "5th"];
const placed = (pid, place, extra = {}) =>
  run({ pid, session: `w${pid}`, place, place_text: ORD[place - 1], first: false, together: false, ...extra });

function sheet(waiters) {
  const { Locks, els } = load();
  Locks.receive({ machines: [machine({ resources: [resource("need-note20", [], waiters)] })] });
  Locks.routed("#locks");
  const block = all(els["lk-body"].kids[0], cls("lk-res"))[0];
  return { block, subs: all(block, cls("lk-sub")).map(text), rows: all(block, cls("lk-run")) };
}

test("an ordered queue shows its places in order", () => {
  const { subs, rows } = sheet([placed(1, 1), placed(2, 2), placed(3, 3)]);
  assert.deepEqual(subs, ["Waiting, in order"]);
  assert.deepEqual(rows.map((r) => text(all(r, cls("lk-place"))[0])), ["1st", "2nd", "3rd"]);
});

test("builds sharing a place say so in the heading and show the place twice", () => {
  const { subs, rows } = sheet([placed(1, 1, { together: true }), placed(2, 1, { together: true }), placed(3, 3)]);
  assert.deepEqual(subs, ["Waiting, in order (builds at one place start together)"]);
  assert.deepEqual(rows.map((r) => text(all(r, cls("lk-place"))[0])), ["1st", "1st", "3rd"]);
});

test("a --first waiter has a first chip", () => {
  const { rows } = sheet([placed(1, 1, { first: true }), placed(2, 2)]);
  assert.deepEqual(all(rows[0], cls("lk-mode")).map(text), ["first"]);
  assert.equal(all(rows[1], cls("lk-mode")).length, 0);
});

test("a mixed queue lists the unordered ones after, under their own heading", () => {
  const old = run({ pid: 9, session: "old", place: null, place_text: null });
  const { subs, rows } = sheet([placed(1, 1), old]);
  assert.deepEqual(subs, ["Waiting, in order", "Not in order (older workflow-lock)"]);
  assert.equal(all(rows[1], cls("lk-place")).length, 0);
  assert.ok(text(rows[1]).includes("old"));
});

test("only unordered waiters keep the old heading", () => {
  const { subs } = sheet([run({ pid: 9, place: null })]);
  assert.deepEqual(subs, ["Waiting (no set order)"]);
});

test("the home line names who is next on each resource", () => {
  const { Locks } = load();
  const m = machine({
    resources: [
      resource("machine", [run({ mode: "quiet" })], [placed(2, 1, { mode: "build", together: true }), placed(3, 1, { mode: "build", together: true })]),
      resource("need-note20", [], [placed(4, 1, { repo: "tandem", first: true }), placed(5, 2)]),
      resource("need-old", [], [run({ pid: 6 })]),
    ],
  });
  assert.deepEqual(texts(Locks.summary(m, NOW)), [
    "machine: claude quiet 12 min", "machine next: claude build", "note20 next: tandem", "5 waiting",
  ]);
});

test("the screen lists a waiter under its resource and links only sessions with an id", () => {
  const { Locks, els, went } = load();
  const m = machine({
    resources: [
      resource("machine", [run({ session_id: "s-link", session: "linked" })], []),
      resource("need-note20", [], [run({ pid: 2, session: "plain" })]),
      resource("need-idle"),
    ],
    landings: [run({ pid: 5, session: "lander", branch: "worktree-x", step: "checking" })],
  });
  Locks.receive({ machines: [m] });
  Locks.routed("#locks");
  assert.equal(els.locks.hidden, false);
  const card = els["lk-body"].kids[0];
  const blocks = all(card, cls("lk-res"));
  assert.equal(blocks.length, 4);
  const note20 = blocks[1];
  assert.equal(text(note20.kids[0]), "note20");
  assert.equal(text(note20.kids[1]), "Waiting (no set order)");
  assert.ok(text(note20.kids[2]).includes("plain"));
  assert.equal(text(blocks[2]), "idlefree");
  assert.ok(text(blocks[3]).includes("worktree-x · checking"));

  const links = all(card, (n) => n.tag === "button");
  assert.equal(links.length, 1);
  assert.equal(text(links[0]), "linked");
  links[0].attrs.onclick();
  assert.deepEqual(went, ["#t/h1/s-link"]);

  Locks.routed("");
  assert.equal(els.locks.hidden, true);
});
