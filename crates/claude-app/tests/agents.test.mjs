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

// Values made in the page's context have its own Object; compare them as JSON.
const plain = (x) => JSON.parse(JSON.stringify(x));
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
  assert.equal(all(list, (n) => text(n) === "busy-child-done" && cls("a-desc")(n)).length, 0, "nested finished ones are folded too");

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
  assert.deepEqual(descs, ["done-1", "done-2"]);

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

const descs = (node) => all(node, cls("a-desc")).map(text);
const rowsOf = (li) => li.kids[1].kids;
const nameOf = (li) => text(li.kids[0].kids[0].kids[1]);

test("a nested level folds its finished agents on its own key", () => {
  const worker = agent("worker", true, [
    agent("d1", false, [agent("d1a", false)]),
    agent("w", true, [], { busy: true }),
    agent("d2", false),
  ], { busy: true });
  const { Agents, body } = load({ sessions: [session([worker, agent("top-done", false)])] });
  Agents.routed("#agents/hub1/s1");

  const [live, group] = rowsOf(tree(body).kids[0]);
  assert.equal(nameOf(live), "w");
  assert.ok(cls("ag-done")(group));
  assert.equal(text(group.kids[0]), "›3 done", "counts the grandchild too");
  assert.equal(group.kids.length, 1, "closed by default");

  group.kids[0].attrs.onclick();
  const nested = () => rowsOf(tree(body).kids[0])[1];
  assert.equal(nested().kids[0].attrs["aria-expanded"], "true");
  assert.deepEqual(descs(nested().kids[1]), ["d1", "d2"]);
  assert.equal(tree(body).kids[1].kids.length, 1, "the top level's row stays closed");

  tree(body).kids[1].kids[0].attrs.onclick();
  assert.equal(tree(body).kids[1].kids.length, 2);
  assert.equal(nested().kids.length, 2, "the nested row stays open");
  nested().kids[0].attrs.onclick();
  assert.equal(nested().kids.length, 1, "and closes on its own");
  assert.equal(tree(body).kids[1].kids.length, 2, "without closing the top level's");
});

test("each level lists working, then waiting, then the done row", () => {
  const worker = agent("worker", true, [
    agent("idle1", true),
    agent("done", false),
    agent("work", true, [], { busy: true }),
    agent("idle2", true),
  ]);
  const { Agents, body } = load({
    sessions: [session([agent("i", true), agent("d", false), agent("b", true, [], { busy: true }), worker])],
  });
  Agents.routed("#agents/hub1/s1");
  const rows = tree(body).kids;
  assert.deepEqual(rows.slice(0, -1).map(nameOf), ["b", "worker", "i"]);
  assert.ok(cls("ag-done")(rows.at(-1)));
  const kids = rowsOf(rows[1]);
  assert.deepEqual(kids.slice(0, -1).map(nameOf), ["work", "idle1", "idle2"]);
  assert.ok(cls("ag-done")(kids.at(-1)));
});

test("a done parent with a working child ranks with the working ones and is not folded", () => {
  const parent = agent("parent", false, [agent("child", true, [], { busy: true })]);
  const { Agents, body } = load({ sessions: [session([agent("idle", true), parent, agent("gone", false)])] });
  Agents.routed("#agents/hub1/s1");
  const rows = tree(body).kids;
  assert.equal(rows.length, 3);
  assert.deepEqual(rows.slice(0, 2).map(nameOf), ["parent", "idle"]);
  assert.equal(nameOf(rowsOf(rows[0])[0]), "child");
  assert.equal(text(rows[2].kids[0]), "›1 done");
});

test("Agents.order sorts by rank and keeps the order within one", () => {
  const { Agents } = load({ sessions: [] });
  const list = [
    agent("d1", false), agent("i1", true), agent("b1", true, [], { busy: true }),
    agent("d2", false, [agent("c", true, [], { busy: true })]), agent("i2", true), agent("b2", true, [], { busy: true }),
  ];
  assert.deepEqual(Agents.order(list).map((a) => a.id), ["b1", "d2", "b2", "i1", "i2", "d1"]);
  assert.deepEqual(list.slice(0, 4).map((a) => Agents.rank(a)), [2, 1, 0, 0]);
  assert.equal(list[0].id, "d1", "the input is left alone");
});

const switchable = (extra = {}) => ({
  model_label: "Opus 5.6", effort: "high",
  controls: { models: [{ id: "claude-opus-5-6", label: "Opus 5.6" }, { id: "claude-sonnet-5", label: "Sonnet 5" }], efforts: ["low", "high"] },
  ...extra,
});

test("the header's model line: the model alone while the effort is unknown", () => {
  const { Agents } = load({ sessions: [] });
  assert.equal(Agents.modelLine(switchable()), "Opus 5.6 · high");
  assert.equal(Agents.modelLine(switchable({ effort: null })), "Opus 5.6");
  assert.equal(Agents.modelLine({ model_label: null, effort: "high" }), "");
});

test("a switch sends only what changed", () => {
  const { Agents } = load({ sessions: [] });
  const change = (pick, extra) => plain(Agents.modelChange(switchable(extra), { model: null, effort: null, ...pick }));
  assert.equal(change({}), null);
  assert.equal(change({ model: "claude-opus-5-6", effort: "high" }), null);
  assert.deepEqual(change({ effort: "low" }), { type: "set_model", effort: "low" });
  assert.deepEqual(change({ model: "claude-sonnet-5" }), { type: "set_model", model: "claude-sonnet-5" });
  assert.deepEqual(change({ model: "claude-sonnet-5", effort: "high" }), { type: "set_model", model: "claude-sonnet-5", effort: "high" },
    "the new model has its own effort");
  assert.deepEqual(change({ effort: "high" }, { effort: null }), { type: "set_model", effort: "high" });
});

test("/model and /effort open the picker, other texts don't", () => {
  const { Agents } = load({ sessions: [] });
  for (const t of ["/model", " /effort high ", "/model opus"]) assert.ok(Agents.pickerCommand(t), t);
  for (const t of ["/models", "/clear", "use /model", "model"]) assert.ok(!Agents.pickerCommand(t), t);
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
