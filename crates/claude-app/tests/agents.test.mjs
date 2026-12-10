// The agent tree screen (ui/agents.js) under stub DOM helpers: `node --test crates/claude-app/tests/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = ["percent.js", "running.js", "agents.js"]
  .map((f) => readFileSync(new URL(`../ui/${f}`, import.meta.url), "utf8")).join("\n");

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

function load(board) {
  const els = {};
  const context = vm.createContext({
    h,
    $: (id) => (els[id] ??= element()),
    document: { addEventListener() {} },
    board,
    sessionState: () => ["live", "working"],
    agentState: (a) => (a.running ? (a.busy ? "working" : a.status) : a.status === "completed" ? "done" : a.status),
    go() {},
    Transcript: { route: () => "#t" },
    Usage: { week: () => null },
    since: (ms) => `T${ms}`,
    setInterval: () => 0,
    clearInterval() {},
  });
  vm.runInContext(`${source}\nglobalThis.Agents = Agents;`, context);
  return { Agents: context.Agents, body: () => els["ag-body"].kids };
}

const agent = (id, running, children = [], extra = {}) => ({
  id, agent_type: "Explore", description: id, running, busy: false,
  status: running ? "waiting" : "completed", started_ms: 0, ended_ms: running ? null : 1000,
  model: "claude-haiku-5-5", children, ...extra,
});

const session = (tree) => ({
  hub_id: "hub1", session_id: "s1", project: "claude", model: "claude-opus-5-5",
  first_seen_ms: 0, last_ms: 0, ended: false, tree,
});

const text = (node) => (typeof node === "string" ? node : node.kids.map(text).join(""));
const all = (node, pred, out = []) => {
  if (typeof node === "string") return out;
  if (pred(node)) out.push(node);
  for (const k of node.kids) all(k, pred, out);
  return out;
};
const cls = (name) => (n) => (n.attrs.class || "").split(/\s+/).includes(name);

function tree(body) {
  const [, list] = body();
  assert.ok(cls("ag-tree")(list), "the second part is the tree");
  return list;
}

test("finished agents go under one closed row at the end", () => {
  const s = session([
    agent("done-1", false, [agent("done-1a", false)]),
    agent("busy", true, [agent("busy-child-done", false)], { busy: true }),
    agent("done-2", false, [], { status: "failed" }),
    agent("idle", true),
    agent("parent-of-running", false, [agent("still-running", true)]),
  ]);
  const { Agents, body } = load({ sessions: [s] });
  Agents.routed("#agents/hub1/s1");

  const list = tree(body);
  const rows = list.kids;
  assert.deepEqual(
    rows.slice(0, -1).map((li) => text(li.kids[0].kids[0].kids[1])),
    ["busy", "idle", "parent-of-running"],
    "running and idle agents stay in their order, finished ones nested under them stay put",
  );
  assert.equal(all(list, (n) => text(n) === "busy-child-done" && cls("a-desc")(n)).length, 1);

  const group = rows.at(-1);
  assert.ok(cls("ag-done")(group));
  const button = group.kids[0];
  assert.equal(text(button), "›3 done");
  assert.equal(button.attrs["aria-expanded"], "false");
  assert.equal(group.kids.length, 1, "closed: no list under the row");

  button.attrs.onclick();
  const opened = tree(body).kids.at(-1);
  assert.equal(opened.kids[0].attrs["aria-expanded"], "true");
  const descs = all(opened.kids[1], cls("a-desc")).map(text);
  assert.deepEqual(descs, ["done-1", "done-1a", "done-2"]);

  opened.kids[0].attrs.onclick();
  assert.equal(tree(body).kids.at(-1).kids.length, 1, "a second tap closes it");
});

test("no row when nothing has finished, only the row when everything has", () => {
  const running = session([agent("a", true), agent("b", true)]);
  const { Agents, body } = load({ sessions: [running] });
  Agents.routed("#agents/hub1/s1");
  assert.equal(all(tree(body), cls("ag-done")).length, 0);

  const finished = session([agent("a", false), agent("b", false)]);
  const second = load({ sessions: [finished] });
  second.Agents.routed("#agents/hub1/s1");
  const rows = tree(second.body).kids;
  assert.equal(rows.length, 1);
  assert.equal(text(rows[0].kids[0]), "›2 done");
});

test("the open state is per session", () => {
  const a = session([agent("x", false)]);
  const b = { ...session([agent("y", false)]), session_id: "s2" };
  const { Agents, body } = load({ sessions: [a, b] });
  Agents.routed("#agents/hub1/s1");
  tree(body).kids[0].kids[0].attrs.onclick();
  assert.equal(tree(body).kids[0].kids.length, 2);
  Agents.routed("#agents/hub1/s2");
  assert.equal(tree(body).kids[0].kids.length, 1);
  Agents.routed("#agents/hub1/s1");
  assert.equal(tree(body).kids[0].kids.length, 2);
});

test("what the lead has running sits between its row and the agents", () => {
  const task = { id: "b1", kind: "shell", description: "wait for build", command: null, started_ms: 5 };
  const cron = { id: "c1", words: "every 2 minutes", prompt: "check", recurring: true, next_ms: 7 };
  const { Agents, body } = load({ sessions: [{ ...session([agent("a", true)]), tasks: [task], crons: [cron] }] });
  Agents.routed("#agents/hub1/s1");
  const [lead, running, scheduled, tree] = body();
  assert.match(lead.attrs.class, /ag-lead/);
  assert.equal(text(running), "Runningwait for buildshell · since T5");
  assert.equal(text(scheduled), "Scheduledcheckevery 2 minutes · next T7");
  assert.match(tree.attrs.class, /ag-tree/);
});
