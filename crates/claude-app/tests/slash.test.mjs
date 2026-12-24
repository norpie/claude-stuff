// The composer's slash menu (ui/transcript.js) in a stub page: `node --test crates/claude-app/tests/slash.test.mjs`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = ["percent.js", "enter.js", "runs.js", "folds.js", "transcript.js", "running.js", "agents.js"]
  .map((f) => readFileSync(new URL(`../ui/${f}`, import.meta.url), "utf8")).join("\n");

class Element {
  constructor(tag) {
    Object.assign(this, {
      tag, kids: [], on: {}, attrs: {}, style: {}, dataset: {}, className: "", value: "", hidden: false,
      disabled: false, scrollHeight: 0, scrollTop: 0, clientHeight: 0, offsetTop: 0, offsetHeight: 0,
    });
    this.classList = { add() {}, remove() {}, toggle() {}, contains: () => false };
  }
  get children() { return this.kids; }
  get firstElementChild() { return this.kids[0]; }
  get textContent() { return this.kids.map((k) => k.textContent).join(""); }
  set textContent(t) { this.kids = [{ textContent: t }]; }
  append(...kids) { this.kids.push(...kids); }
  prepend(...kids) { this.kids.unshift(...kids); }
  after() {}
  remove() { this.removed = true; }
  replaceChildren(...kids) { this.kids = kids; }
  setAttribute(k, v) { this.attrs[k] = v; }
  addEventListener(type, f) { (this.on[type] ??= []).push(f); }
  fire(type, event = {}) { return Promise.all((this.on[type] || []).map((f) => f({ preventDefault() {}, ...event }))); }
  click() { return this.fire("click"); }
  focus() {}
  blur() {}
  setSelectionRange() {}
  getBoundingClientRect() { return { top: 0, bottom: 0 }; }
}

const KEY = { hub_id: "hub1", session_id: "s1", agent_id: null };
const PING = { name: "ping", description: "Pings", source: "user", plugin: null, skill: false };
const CONTROLS = { models: [{ id: "claude-opus-5-6", label: "Opus 5.6" }], efforts: ["low", "high"] };

// Opens a session's transcript with `answer` as the hub's list of commands.
function open(controls, answer) {
  const els = {};
  const calls = [];
  const body = new Element("body");
  const context = vm.createContext({
    window: {
      __TAURI__: { core: { invoke: async (name, args) => { calls.push({ name, args }); return name === "slash_commands" ? answer : null; } } },
      addEventListener() {},
    },
    document: {
      body,
      getElementById: (id) => (els[id] ??= new Element(id)),
      createElement: (tag) => new Element(tag),
      createTextNode: (t) => ({ textContent: t }),
      addEventListener() {},
    },
    Node: Element,
    ResizeObserver: class { observe() {} },
    navigator: { userAgent: "test" },
    history: { state: null, pushState(s) { this.state = s; } },
    requestAnimationFrame: () => 1,
    setTimeout: () => 0,
    setInterval: () => 0,
    clearInterval() {},
    Dictation: { get: () => ({}), onChange() {} },
    hubHas: () => false,
    board: { sessions: [] },
  });
  vm.runInContext(`${source}\nglobalThis.Transcript = Transcript;`, context);
  const { Transcript } = context;
  Transcript.open(KEY);
  const session = { live: true, connected: true, ended: false, busy: false, controls, model_label: "Opus 5.6", effort: "high" };
  const head = (extra) => Transcript.apply({ key: KEY, base: 0, rev: 1, from: 0, tail: 0, items: [], head: { session: { ...session, ...extra } } });
  head();
  const rows = () => (els["c-slash"].hidden ? [] : els["c-slash"].kids);
  return {
    head,
    rows,
    names: () => rows().map((r) => r.kids[0].textContent),
    text: els["c-text"],
    panel: () => body.kids.find((k) => k.className === "model-panel" && !k.removed),
    sent: () => calls.filter((c) => c.name === "command"),
    async type(t) {
      els["c-text"].value = t;
      await els["c-text"].fire("input");
      await new Promise((resolve) => setImmediate(resolve));
    },
  };
}

const list = (...commands) => ({ commands, reason: null });

test("a session that can switch lists model and effort first, with descriptions", async () => {
  const page = open(CONTROLS, list(PING, { ...PING, name: "model", description: "Another" }));
  await page.type("/");
  assert.deepEqual(page.names(), ["/model", "/effort", "/ping"]);
  assert.equal(page.rows()[0].kids[1].textContent, "Switch this session's model");
  await page.type("/ef");
  assert.deepEqual(page.names(), ["/effort"]);
});

test("choosing either opens the panel and sends nothing", async () => {
  for (const name of ["/model", "/effort"]) {
    const page = open(CONTROLS, list(PING));
    await page.type(name.slice(0, 3));
    assert.deepEqual(page.names(), [name]);
    await page.rows()[0].click();
    assert.ok(page.panel(), name);
    assert.equal(page.text.value, "");
    assert.deepEqual(page.rows(), []);
    assert.deepEqual(page.sent(), []);
  }
});

test("other commands still go into the composer", async () => {
  const page = open(CONTROLS, list(PING));
  await page.type("/pi");
  await page.rows()[0].click();
  assert.equal(page.text.value, "/ping ");
  assert.equal(page.panel(), undefined);
});

test("a session that can't switch doesn't list them, nor one that stops being able to", async () => {
  const fixed = open(null, list(PING));
  await fixed.type("/");
  assert.deepEqual(fixed.names(), ["/ping"]);
  const page = open(CONTROLS, list(PING));
  await page.type("/");
  page.head({ controls: null });
  assert.deepEqual(page.names(), ["/ping"]);
});

test("a session without a list still has them", async () => {
  const page = open(CONTROLS, { commands: [], reason: "unsupported" });
  await page.type("/");
  assert.deepEqual(page.names(), ["/model", "/effort"]);
});
