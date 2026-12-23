// The board's groups and waiting state (ui/board.js): `node --test crates/claude-app/tests/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/board.js", import.meta.url), "utf8");

function load() {
  const context = vm.createContext({});
  vm.runInContext(`${source}\nglobalThis.Board = Board;`, context);
  return context.Board;
}

const plain = (x) => JSON.parse(JSON.stringify(x));
const session = (id, project, extra = {}) => ({
  hub_id: "hub1", session_id: id, project, live: true, connected: true, ended: false, ...extra,
});
const ask = (id, hub = "hub1") => ({ hub_id: hub, session_id: id });

test("groups: by project, in order of the first session, board order inside", () => {
  const B = load();
  const out = B.groups([session("a", "p"), session("b", "q"), session("c", "p"), session("d", "r")]);
  assert.deepEqual(plain(out).map((g) => [g.project, g.sessions.map((s) => s.session_id)]),
    [["p", ["a", "c"]], ["q", ["b"]], ["r", ["d"]]]);
});

test("groups: ended and away sessions are left out, and a project with only those has no group", () => {
  const B = load();
  const out = B.groups([
    session("a", "p", { ended: true }), session("b", "q", { connected: false }), session("c", "p"),
  ]);
  assert.deepEqual(plain(out).map((g) => [g.project, g.sessions.length]), [["p", 1]]);
  assert.deepEqual(plain(B.groups([])), []);
});

test("waiting: true for a live, connected session with its own question", () => {
  const B = load();
  assert.equal(B.waiting(session("a", "p"), [ask("a")]), true);
});

test("waiting: false for no question, another session's or hub's question", () => {
  const B = load();
  assert.equal(B.waiting(session("a", "p"), []), false);
  assert.equal(B.waiting(session("a", "p"), [ask("b")]), false);
  assert.equal(B.waiting(session("a", "p"), [ask("a", "hub2")]), false);
});

test("byShare: only sessions with a spend, largest total first", () => {
  const B = load();
  const spent = (id, all) => session(id, "p", { spend: { own: { all: 0 }, total: { all } } });
  const out = B.byShare([spent("a", 1), session("b", "p"), spent("c", 5), spent("d", 3)]);
  assert.deepEqual(plain(out).map((s) => s.session_id), ["c", "d", "a"]);
});

test("waiting: false for an ended, away or stale session", () => {
  const B = load();
  for (const off of [{ ended: true }, { connected: false }, { live: false }]) {
    assert.equal(B.waiting(session("a", "p", off), [ask("a")]), false, JSON.stringify(off));
  }
});

test("ordinary: without the sessions an orchestrator's row stands for", () => {
  const B = load();
  const out = B.ordinary([session("a", "p"), session("o", "o", { orchestrator: true })]);
  assert.deepEqual(plain(out).map((s) => s.session_id), ["a"]);
});

test("orchestrator: running, offline, and what the latest start has come to", () => {
  const B = load();
  const now = 20 * 60000;
  const o = { hub_id: "hub1", machine: "m", live: true, session_id: null };
  const start = (extra) => ({
    hub_id: "hub1", start_id: "s", orchestrator: true, state: "starting", on_board: false, sent_ms: now - 1000, ...extra,
  });
  const kind = (starts, extra = {}) => B.orchestrator({ ...o, ...extra }, { sessions: [], starts }, now).kind;
  const failed = (reason, extra) => start({ state: "failed", reason, ...extra });

  const running = session("o", "o", { orchestrator: true });
  const got = B.orchestrator({ ...o, live: false, session_id: "o" }, { sessions: [running], starts: [] }, now);
  assert.equal(got.kind, "running");
  assert.equal(got.session.session_id, "o");

  assert.equal(kind([]), "off");
  assert.equal(kind([start()], { live: false }), "offline");
  for (const state of ["sending", "starting", "launched", "ready"]) {
    assert.equal(kind([start({ state })]), "starting", state);
  }
  assert.equal(kind([failed("untrusted")]), "trust");
  assert.equal(kind([failed("no_hello")]), "waiting");
  assert.equal(kind([failed("running")]), "waiting");
  assert.equal(kind([failed("unknown_agent")]), "failed");
  assert.equal(kind([failed("running", { on_board: true })]), "off");
  assert.equal(kind([start({ state: "ready", on_board: true })]), "off");
  assert.equal(kind([start({ state: "lost" })]), "off");
  assert.equal(kind([start({ sent_ms: now - 600000 })]), "off");
  assert.equal(kind([failed("off", { sent_ms: now - 120000 })]), "off");
  assert.equal(kind([start({ orchestrator: false })]), "off");
  assert.equal(kind([start({ hub_id: "hub2" })]), "off");
  assert.equal(kind([failed("off"), start()]), "starting", "the latest counts");
});
