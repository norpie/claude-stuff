// What the page offers for a backend beside Claude (ui/start.js, ui/agents.js) under stub DOM
// helpers: `node --test crates/claude-app/tests/*.test.mjs`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const read = (file) => readFileSync(new URL(`../ui/${file}`, import.meta.url), "utf8");

// Just enough of an element for the screens: children, a class set and listeners.
function element(tag, attrs = {}) {
  const classes = new Set((attrs.class || "").split(/\s+/).filter(Boolean));
  const el = {
    tag, attrs, kids: [], parent: null, hidden: false, textContent: "", className: "",
    classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)), contains: (c) => classes.has(c) },
    on: attrs.onclick ? { click: attrs.onclick } : {},
    addEventListener(type, f) { this.on[type] = f; },
    append(...kids) { for (const k of kids) { if (k.tag) k.parent = this; this.kids.push(k); } },
    prepend(...kids) { this.kids.unshift(...kids); },
    replaceChildren(...kids) { this.kids = []; this.append(...kids); },
    replaceWith(next) {
      next.parent = this.parent;
      this.parent.kids[this.parent.kids.indexOf(this)] = next;
    },
    querySelectorAll(selector) { return all(this, cls(selector.slice(1))); },
    click() { return this.on.click({}); },
  };
  return el;
}

function h(tag, attrs, ...children) {
  const el = element(tag, attrs || {});
  el.append(...children.flat().filter((c) => c != null && c !== false));
  return el;
}

const text = (node) => (node.tag ? node.kids.map(text).join("") : String(node));
const all = (node, pred, out = []) => {
  if (!node.tag) return out;
  if (pred(node)) out.push(node);
  for (const k of node.kids) all(k, pred, out);
  return out;
};
const cls = (name) => (n) => (n.attrs.class || "").split(/\s+/).includes(name);
const tagged = (name) => (n) => n.tag === name;
const settle = () => new Promise((resolve) => setImmediate(resolve));

const CLAUDE_ONLY = { roots: ["/r"], models: ["opus", "haiku"], default_model: "opus" };
const BOTH = {
  ...CLAUDE_ONLY,
  backends: [
    { id: "claude", name: "Claude", models: ["opus", "haiku"], default_model: "opus", agents: true },
    { id: "codex", name: "Codex", models: ["gpt-a", "gpt-b"], default_model: null, agents: false },
    { id: "little-coder", name: "little-coder", models: ["local/q"], default_model: null, agents: false },
  ],
};
const LISTING = { root: "/r", path: "p", folders: [], agents: [{ name: "helper", source: "user" }] };

// The new-session screens with a hub that answers with `opts`; `calls` holds what they sent.
function load(opts, past = []) {
  const els = {};
  const calls = [];
  const replies = {
    start_options: opts,
    list_folder: LISTING,
    project_sessions: { root: "/r", sessions: past },
    start_session: "st1",
  };
  const $ = (id) => (els[id] ??= element("div"));
  const context = vm.createContext({
    h, $,
    invoke: async (name, args) => { calls.push([name, JSON.parse(JSON.stringify(args))]); return replies[name]; },
    board: { hubs: [{ hub_id: "h1", machine: "box", status: { state: "connected" } }], starts: [] },
    history: { state: null, pushState() {}, replaceState() {} },
    location: { hash: "" },
    document: { querySelectorAll: () => [] },
    route: () => {},
    ago: () => "now",
  });
  vm.runInContext(`${read("start.js")}\nglobalThis.NewSession = NewSession;`, context);
  const body = $("n-body");
  const chipsNow = () => all(body, cls("n-chip"));
  const chip = (label) => chipsNow().find((c) => text(c).startsWith(label));
  const starts = () => calls.filter((c) => c[0] === "start_session").map((c) => c[1]);
  return {
    NewSession: context.NewSession, body, starts, chip,
    labels: () => chipsNow().map(text),
    button: (label) => all(body, tagged("button")).find((b) => text(b) === label),
  };
}

async function folder(opts) {
  const page = load(opts);
  page.NewSession.routed("#new/h1/0/p");
  await settle();
  return page;
}

test("a hub with Claude alone: the start card and what it sends are Claude's", async () => {
  const page = await folder(CLAUDE_ONLY);
  assert.ok(!text(page.body).includes("Backend"), text(page.body));
  assert.deepEqual(page.labels(), ["opusdefault", "haiku", "None", "helperuser"]);
  await page.button("Start in p").click();
  assert.deepEqual(page.starts(), [{ hubId: "h1", root: "/r", path: "p", model: "opus", agent: null }]);
});

test("switching the backend changes the models, and lets go of a model and agent it lacks", async () => {
  const page = await folder(BOTH);
  assert.deepEqual(page.labels().slice(0, 3), ["Claude", "Codex", "little-coder"]);
  await page.chip("haiku").click();
  await page.chip("helper").click();
  await page.chip("Codex").click();
  assert.deepEqual(page.labels(), ["Claude", "Codex", "little-coder", "DefaultCodex's own", "gpt-a", "gpt-b"]);
  assert.ok(!text(page.body).includes("Agent"), text(page.body));
  await page.chip("gpt-b").click();
  await page.button("Start in p").click();
  assert.deepEqual(page.starts(), [
    { hubId: "h1", root: "/r", path: "p", model: "gpt-b", agent: null, backend: "codex" },
  ]);

  await page.chip("Claude").click();
  await page.button("Start in p").click();
  assert.deepEqual(page.starts()[1], { hubId: "h1", root: "/r", path: "p", model: "opus", agent: null });
});

test("a resume goes to the past session's backend, with a model only that one has", async () => {
  const page = load(BOTH, [
    { session_id: "c1", title: "codex work", last_ms: 2, live: false, backend: "codex" },
    { session_id: "a1", title: "claude work", last_ms: 1, live: false },
  ]);
  page.NewSession.routed("#new/h1/p/0/p");
  await settle();
  assert.ok(text(page.body).includes("Codex · codex work"), text(page.body));
  // The chips start on the backend that Continue resumes.
  await page.chip("gpt-a").click();
  await page.button("Continue").click();
  assert.deepEqual(page.starts()[0], {
    hubId: "h1", root: "/r", path: "p", model: "gpt-a", agent: null, resume: "c1", backend: "codex",
  });

  // Whatever the chips say, the Claude session resumes on Claude.
  const row = all(page.body, cls("n-row")).find((b) => text(b).includes("claude work"));
  page.body.kids.flatMap((k) => all(k, tagged("button"))).forEach((b) => { b.disabled = false; });
  await row.click();
  assert.deepEqual(page.starts()[1], { hubId: "h1", root: "/r", path: "p", model: "opus", agent: null, resume: "a1" });
});

test("End + new keeps the ended session's backend and takes its default model", async () => {
  const page = load(BOTH);
  await page.NewSession.startIn("h1", "/r/p", "codex");
  await page.NewSession.startIn("h1", "/r/p");
  assert.deepEqual(page.starts(), [
    { hubId: "h1", root: "/r", path: "p", model: null, agent: null, backend: "codex" },
    { hubId: "h1", root: "/r", path: "p", model: "opus", agent: null },
  ]);
});

test("the session panel shows a backend's limits where the plan share goes", () => {
  const context = vm.createContext({
    h,
    $: () => element("div"),
    document: { addEventListener() {} },
  });
  vm.runInContext(`${read("agents.js")}\nglobalThis.Agents = Agents;`, context);
  const halves = context.Agents.halves({ limits: "5h 12% · weekly 3%", context: null, spend: null });
  assert.equal(text(halves), "Plan5h 12% · weekly 3%");
});
