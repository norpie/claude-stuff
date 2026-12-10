// The running tasks and cron jobs (ui/running.js) under stub DOM helpers: `node --test crates/claude-app/tests/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/running.js", import.meta.url), "utf8");

// Elements as plain objects: { tag, attrs, kids }, with strings kept as they are.
function h(tag, attrs, ...children) {
  const kids = children.flat().filter((c) => c != null && c !== false);
  return { tag, attrs: attrs || {}, kids };
}

function load() {
  const context = vm.createContext({ h, since: (ms) => `T${ms}` });
  vm.runInContext(`${source}\nglobalThis.Running = Running;`, context);
  return context.Running;
}

// Values made in the page's context have its own Array; compare them as JSON.
const plain = (x) => JSON.parse(JSON.stringify(x));
const text = (node) => (typeof node === "string" ? node : node.kids.map(text).join(""));
const all = (node, pred, out = []) => {
  if (typeof node === "string") return out;
  if (pred(node)) out.push(node);
  for (const k of node.kids) all(k, pred, out);
  return out;
};
const cls = (name) => (n) => (n.attrs.class || "").split(/\s+/).includes(name);

// The element a tap lands on: it keeps its own classes, as the page's does.
function tapped(node) {
  const classes = new Set((node.attrs.class || "").split(/\s+/).filter(Boolean));
  const el = {
    classList: { toggle: (c) => (classes.delete(c) ? false : (classes.add(c), true)) },
    attrs: {},
    setAttribute(k, v) { this.attrs[k] = v; },
  };
  node.attrs.onclick({ currentTarget: el });
  return { classes, attrs: el.attrs };
}

const task = (id, extra = {}) => ({ id, kind: "shell", description: `task ${id}`, command: null, started_ms: null, ...extra });
const cron = (id, extra = {}) => ({ id, words: "every 2 minutes", prompt: `prompt ${id}`, recurring: true, next_ms: null, ...extra });
const session = (extra = {}) => ({
  hub_id: "hub1", session_id: "s1", live: true, connected: true, ended: false, busy: false,
  agents: [], tasks: [], crons: [], ...extra,
});
const agent = (busy, children = []) => ({ id: "a", busy, children });

test("the state word: agents first, then tasks, nothing for a busy, ended or stale session", () => {
  const R = load();
  assert.equal(R.state(session()), null);
  assert.equal(R.state(session({ crons: [cron("c1")] })), null, "cron jobs alone leave it idle");
  assert.deepEqual(plain(R.state(session({ tasks: [task("b1")] }))), ["run-tasks", "tasks running"]);
  assert.deepEqual(plain(R.state(session({ agents: [agent(true)] }))), ["run-agents", "agents working"]);
  assert.equal(R.state(session({ agents: [agent(false)] })), null);
  assert.deepEqual(
    plain(R.state(session({ tasks: [task("b1")], agents: [agent(false, [agent(false, [agent(true)])])] }))),
    ["run-agents", "agents working"],
    "a busy agent nested deep counts, and wins over tasks",
  );
  for (const off of [{ busy: true }, { ended: true }, { connected: false }, { live: false }]) {
    assert.equal(R.state(session({ tasks: [task("b1")], ...off })), null, JSON.stringify(off));
  }
});

test("the strip: nothing, one task, many tasks and cron jobs", () => {
  const R = load();
  assert.equal(R.strip(session()), null);
  const one = R.strip(session({ tasks: [task("b1")] }));
  assert.equal(text(one), "task b1");
  assert.equal(all(one, cls("run-more")).length, 0);
  assert.equal(all(one, cls("run-clock")).length, 0);

  const many = R.strip(session({
    tasks: [task("old", { started_ms: 10 }), task("new", { started_ms: 30 }), task("mid", { started_ms: 20 })],
    crons: [cron("c1"), cron("c2")],
  }));
  assert.equal(text(all(many, cls("run-now"))[0]), "task new", "the newest start");
  assert.equal(text(all(many, cls("run-more"))[0]), "+2");
  const clock = all(many, cls("run-clock"))[0];
  assert.equal(clock.attrs["aria-label"], "cron jobs");
  assert.equal(text(all(many, cls("run-cron"))[0]), "2");

  const noTimes = R.strip(session({ tasks: [task("a"), task("b")] }));
  assert.equal(text(all(noTimes, cls("run-now"))[0]), "task b", "without start times, the last");
  const cronsOnly = R.strip(session({ crons: [cron("c1")] }));
  assert.equal(all(cronsOnly, cls("run-now")).length, 0);
  assert.equal(text(cronsOnly), "1");

  const interactive = all(many, (n) => ["button", "a", "input"].includes(n.tag) || "onclick" in n.attrs);
  assert.equal(interactive.length, 0, "it sits inside a button");
});

test("the cards: none, one task, many entries, once and repeating", () => {
  const R = load();
  assert.equal(R.groups(session()).length, 0);

  const [running] = R.groups(session({ tasks: [task("b1", { description: "wait for build", command: "sleep 600", started_ms: 5 })] }));
  assert.equal(text(all(running, (n) => n.tag === "h2")[0]), "Running");
  const entry = all(running, cls("run-entry"))[0];
  assert.equal(entry.tag, "button");
  assert.equal(entry.attrs["aria-expanded"], "false");
  assert.deepEqual(entry.kids.map(text), ["wait for build", "shell · since T5", "sleep 600"]);

  const same = R.groups(session({ tasks: [task("b2", { description: "make", command: "make" })] }))[0];
  assert.deepEqual(all(same, cls("run-entry"))[0].kids.map(text), ["make", "shell"], "no command line when it says the same");

  const many = R.groups(session({
    tasks: [task("a"), task("b"), task("c")],
    crons: [
      cron("c1", { next_ms: 7 }),
      cron("c2", { recurring: false, words: "10 Dec at 01:31", next_ms: 8 }),
      cron("c3", { recurring: false, next_ms: null }),
    ],
  }));
  assert.deepEqual(plain(many.map((c) => text(all(c, (n) => n.tag === "h2")[0]))), ["Running", "Scheduled"]);
  assert.equal(all(many[0], cls("run-entry")).length, 3);
  const metas = all(many[1], cls("run-meta")).map(text);
  assert.deepEqual(metas, ["every 2 minutes · next T7", "once · T8", "once · every 2 minutes"]);
  assert.equal(text(all(many[1], cls("run-title"))[0]), "prompt c1");

  const crons = R.groups(session({ crons: [cron("c1")] }));
  assert.equal(crons.length, 1, "only the cards with entries");
});

test("an opened entry stays open across a render and goes with its task", () => {
  const R = load();
  const render = (tasks) => R.groups(session({ tasks }))[0];
  const first = all(render([task("a"), task("b")]), cls("run-entry"));
  const result = tapped(first[1]);
  assert.ok(result.classes.has("open"));
  assert.equal(result.attrs["aria-expanded"], "true");

  const again = all(render([task("a"), task("b")]), cls("run-entry"));
  assert.ok(!cls("open")(again[0]));
  assert.ok(cls("open")(again[1]));
  assert.equal(again[1].attrs["aria-expanded"], "true");

  // Gone from the list, it is forgotten: the same id coming back later starts closed.
  render([task("a")]);
  const back = all(render([task("a"), task("b")]), cls("run-entry"));
  assert.ok(!cls("open")(back[1]));

  // A second tap closes it, and another session's entries are separate.
  tapped(back[1]);
  const open = all(render([task("a"), task("b")]), cls("run-entry"));
  assert.ok(cls("open")(open[1]));
  const closed = tapped(open[1]);
  assert.ok(!closed.classes.has("open"));
  const other = R.groups(session({ session_id: "s2", tasks: [task("b")] }))[0];
  assert.ok(!cls("open")(all(other, cls("run-entry"))[0]));
});

test("text from a hub stays text, with line breaks read as spaces", () => {
  const R = load();
  const [running, scheduled] = R.groups(session({
    tasks: [task("b1", { description: "<b>bold</b>\nnext", command: "echo '<img src=x onerror=1>'\tdone" })],
    crons: [cron("c1", { prompt: "<script>alert(1)</script>" })],
  }));
  const entry = all(running, cls("run-entry"))[0];
  assert.equal(text(entry.kids[0]), "<b>bold</b> next");
  assert.equal(text(entry.kids[2]), "echo '<img src=x onerror=1>' done");
  assert.equal(all(running, (n) => n.tag === "b" || n.tag === "img").length, 0);
  assert.equal(text(all(scheduled, cls("run-title"))[0]), "<script>alert(1)</script>");
  assert.equal(all(scheduled, (n) => n.tag === "script").length, 0);
  assert.ok(all(running, (n) => "html" in n.attrs).length === 0);
  const strip = R.strip(session({ tasks: [task("b1", { description: "<i>x</i>" })] }));
  assert.equal(text(strip), "<i>x</i>");
});
