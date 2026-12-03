// The new-session screens: pick a machine, browse its roots and folders (or make a folder), pick
// the model and an agent, start, and follow the start until its transcript opens. Routes:
//   #new                          the machines
//   #new/<hub>                    the hub's roots
//   #new/<hub>/<root>[/<folder>]  a folder under the root (the root by its index in the hub's list)
//   #start/<hub>/<start id>       a start's progress
// The flow's own screens are pushed with a depth in history.state, so a ready start can go back
// to where the flow began before it opens the transcript.
"use strict";

const NewSession = (() => {
  const LISTING_WHY = {
    unknown_root: "That root is no longer in the hub's config.",
    bad_path: "That isn't a plain folder under the root.",
    not_found: "That folder isn't there any more.",
    not_a_folder: "That's a file, not a folder.",
    read_failed: "The hub couldn't read that folder.",
  };
  const CREATE_WHY = {
    ...LISTING_WHY,
    bad_name: "Use one plain name: no slashes, and not starting with a dot.",
    exists: "Something with that name is already there.",
    create_failed: "The hub couldn't make the folder.",
  };
  const START_WHY = {
    ...LISTING_WHY,
    off: "Starting sessions is off on that machine: its hub has no roots in its config.",
    unknown_model: "The hub doesn't offer that model.",
    unknown_agent: "That agent isn't defined for this folder.",
    bad_start: "The hub turned the request down as malformed.",
    tmux_failed: "tmux couldn't open a window for it.",
    no_hello: "The session hasn't reported to the hub in time. It still opens here if it comes up.",
  };

  const options = new Map(); // hub id -> { roots, models, default_model }
  let token = 0; // the latest render; an older fetch that finishes late is dropped
  let model; // the model picked, kept across folders; undefined until the hub's default applies
  let agent = null;
  let creating = false;
  let current = null; // the parsed route on show
  let afterFlow = null; // the transcript to open once back where the flow began

  const enc = encodeURIComponent;
  const dec = decodeURIComponent;
  const depth = () => (history.state && history.state.depth) || 0;

  function push(hash) {
    history.pushState({ depth: depth() + 1 }, "", hash);
    route();
  }
  function replace(hash) {
    history.replaceState({ depth: depth() }, "", hash);
    route();
  }

  function folderHash(hub, rootIdx, path) {
    let r = `#new/${enc(hub)}/${rootIdx}`;
    if (path) r += "/" + path.split("/").map(enc).join("/");
    return r;
  }

  function parse(hash) {
    if (hash === "#new") return { step: "machine" };
    let m = /^#start\/([^/]+)\/([^/]+)$/.exec(hash);
    if (m) return { step: "progress", hub: dec(m[1]), id: dec(m[2]) };
    m = /^#new\/([^/]+)(?:\/(\d+)((?:\/[^/]+)*))?$/.exec(hash);
    if (!m) return null;
    const hub = dec(m[1]);
    if (m[2] == null) return { step: "roots", hub };
    const path = (m[3] || "").split("/").filter(Boolean).map(dec).join("/");
    return { step: "folder", hub, rootIdx: Number(m[2]), path };
  }

  const hubOf = (id) => board.hubs.find((x) => x.hub_id === id);
  const online = (hub) => hub && hub.status.state === "connected";
  const base = (p) => p.replace(/\/+$/, "").split("/").pop() || p;

  async function optionsOf(hub, fresh) {
    if (fresh || !options.has(hub)) options.set(hub, await invoke("start_options", { hubId: hub }));
    return options.get(hub);
  }

  // A route is shown, or left (null).
  function show(r) {
    current = r;
    token++;
    $("new").hidden = !r || r.step === "progress";
    $("starting").hidden = !r || r.step !== "progress";
    if (!r) {
      creating = false;
      return;
    }
    window.scrollTo(0, 0);
    if (r.step === "machine") machines();
    else if (r.step === "roots") roots(r);
    else if (r.step === "folder") { agent = null; creating = false; folder(r); }
    else progress(r);
  }

  function sub(text) { $("n-sub").textContent = text; }

  function body(...parts) { $("n-body").replaceChildren(...parts); }

  function problem(text, retry) {
    return h("section", { class: "card" },
      h("p", { class: "status error" }, text),
      retry ? h("button", { class: "primary", onclick: retry }, "Try again") : null);
  }

  function loading(text) {
    return h("section", { class: "card" }, h("p", { class: "hint" }, text));
  }

  // ---- the machine ----

  function machines() {
    sub("Pick a machine");
    const hubs = board.hubs;
    const up = hubs.filter(online);
    if (hubs.length === 1 && up.length === 1) return replace(`#new/${enc(up[0].hub_id)}`);
    if (!hubs.length) {
      return body(h("section", { class: "card" },
        h("p", { class: "hint" }, "No machine is paired yet."),
        h("button", { class: "primary", onclick: () => replace("#pair") }, "Pair a machine")));
    }
    body(h("section", { class: "card" },
      h("ul", { class: "n-list" }, hubs.map((hub) =>
        h("li", {},
          h("button", {
            class: `n-row machine ${hub.status.state}`,
            disabled: !online(hub),
            onclick: () => push(`#new/${enc(hub.hub_id)}`),
          },
            h("span", { class: "m-dot" }),
            h("span", { class: "n-name" }, hub.machine),
            h("span", { class: "n-note" }, hubStatus(hub)),
            online(hub) ? h("span", { class: "chev" }, "›") : null))))));
  }

  // ---- the root ----

  async function roots(r) {
    const hub = hubOf(r.hub);
    const mine = token;
    sub(hub ? hub.machine : "");
    body(loading("Asking the hub for its roots…"));
    let opts;
    try { opts = await optionsOf(r.hub, true); } catch (e) {
      if (mine === token) body(problem(String(e), () => roots(r)));
      return;
    }
    if (mine !== token) return;
    if (!opts.roots.length) {
      return body(problem(`Starting sessions is off on ${hub ? hub.machine : "that machine"}: its hub has no roots in its config.`));
    }
    if (opts.roots.length === 1) return replace(folderHash(r.hub, 0, ""));
    body(h("section", { class: "card" },
      h("div", { class: "card-head" }, h("h2", {}, "Where")),
      h("ul", { class: "n-list" }, opts.roots.map((root, i) =>
        h("li", {}, h("button", { class: "n-row", onclick: () => push(folderHash(r.hub, i, "")) },
          h("span", { class: "n-name" }, base(root)),
          h("span", { class: "n-note mono" }, root),
          h("span", { class: "chev" }, "›")))))));
  }

  // ---- a folder ----

  async function folder(r) {
    const hub = hubOf(r.hub);
    const mine = token;
    body(loading("Listing the folder…"));
    let opts, listing;
    try {
      opts = await optionsOf(r.hub, false);
      const root = opts.roots[r.rootIdx];
      if (root == null) throw new Error("That root is no longer in the hub's config.");
      sub([hub ? hub.machine : "", base(root) + (r.path ? "/" + r.path : "")].join(" · "));
      listing = await invoke("list_folder", { hubId: r.hub, root, path: r.path });
    } catch (e) {
      if (mine === token) body(problem(String(e).replace(/^Error: /, ""), () => folder(r)));
      return;
    }
    if (mine !== token) return;
    if (listing.reason) return body(problem(LISTING_WHY[listing.reason] || `Refused: ${listing.reason}`));
    const keep = model === null ? opts.default_model == null : opts.models.includes(model);
    if (model === undefined || !keep) model = opts.default_model ?? null;
    renderFolder(r, opts, listing);
  }

  function renderFolder(r, opts, listing) {
    const name = r.path ? base(r.path) : base(listing.root);
    const into = (child) => push(folderHash(r.hub, r.rootIdx, r.path ? `${r.path}/${child}` : child));

    const rows = listing.folders.map((f) =>
      h("li", {}, h("button", { class: "n-row", onclick: () => into(f.name) },
        h("span", { class: "n-name" }, f.name),
        f.git ? h("span", { class: "s-branch n-branch" }, f.branch || "git") : null,
        h("span", { class: "chev" }, "›"))));

    const nameField = h("input", {
      class: "n-input", type: "text", placeholder: "new-project", autocapitalize: "off",
      autocomplete: "off", spellcheck: "false", enterkeyhint: "done",
    });
    const createStatus = h("p", { class: "status" });
    const create = async () => {
      const wanted = nameField.value.trim();
      if (!wanted) return;
      if (wanted.includes("/")) { createStatus.textContent = CREATE_WHY.bad_name; createStatus.className = "status error"; return; }
      createBtn.disabled = true;
      createStatus.className = "status";
      createStatus.textContent = "Making it…";
      try {
        const made = await invoke("create_folder", { hubId: r.hub, root: listing.root, path: r.path, name: wanted });
        if (made.reason) {
          createStatus.className = "status error";
          createStatus.textContent = CREATE_WHY[made.reason] || `Refused: ${made.reason}`;
        } else {
          creating = false;
          into(wanted);
        }
      } catch (e) {
        createStatus.className = "status error";
        createStatus.textContent = String(e);
      } finally {
        createBtn.disabled = false;
      }
    };
    nameField.addEventListener("keydown", (e) => { if (e.key === "Enter") create(); });
    const createBtn = h("button", { class: "primary n-create-go", onclick: create }, "Make folder");
    const createBox = h("div", { class: "n-create", hidden: !creating },
      h("label", { class: "hint" }, `A new folder in ${name}:`),
      h("div", { class: "n-create-row" }, nameField, createBtn),
      createStatus);
    const toggle = h("button", { class: "text-btn" }, creating ? "Cancel" : "New folder");
    toggle.addEventListener("click", () => {
      creating = !creating;
      createBox.hidden = !creating;
      toggle.textContent = creating ? "Cancel" : "New folder";
      if (creating) nameField.focus();
    });

    const folders = h("section", { class: "card" },
      h("div", { class: "card-head" },
        h("h2", {}, listing.folders.length ? "Folders" : "No folders here"),
        toggle),
      createBox,
      rows.length ? h("ul", { class: "n-list" }, rows) : null);

    body(startCard(r, opts, listing, name), folders);
  }

  function chips(choices, picked, onPick) {
    const row = h("div", { class: "n-chips" });
    const paint = () => row.querySelectorAll(".n-chip").forEach((c, i) => c.classList.toggle("on", choices[i].value === picked()));
    choices.forEach((c) => {
      row.append(h("button", { class: "n-chip", onclick: () => { onPick(c.value); paint(); } },
        h("span", {}, c.label),
        c.note ? h("span", { class: "n-chip-note" }, c.note) : null));
    });
    paint();
    return row;
  }

  function startCard(r, opts, listing, name) {
    const models = opts.models.map((m) => ({ value: m, label: m, note: m === opts.default_model ? "default" : null }));
    if (opts.default_model == null) models.unshift({ value: null, label: "Default", note: "claude's own" });
    const agents = [{ value: null, label: "None" }].concat(listing.agents.map((a) => ({ value: a.name, label: a.name, note: a.source })));
    if (agent !== null && !listing.agents.some((a) => a.name === agent)) agent = null;
    const about = h("p", { class: "hint n-about" });
    const describe = () => {
      const a = listing.agents.find((x) => x.name === agent);
      about.textContent = a ? a.description : "";
      about.hidden = !a || !a.description;
    };
    describe();
    const status = h("p", { class: "status" });
    const go = h("button", { class: "primary" }, `Start in ${name}`);
    go.addEventListener("click", async () => {
      go.disabled = true;
      status.className = "status";
      status.textContent = "";
      try {
        const id = await invoke("start_session", { hubId: r.hub, root: listing.root, path: r.path, model, agent });
        push(`#start/${enc(r.hub)}/${enc(id)}`);
      } catch (e) {
        status.className = "status error";
        status.textContent = String(e);
        go.disabled = false;
      }
    });
    return h("section", { class: "card n-start" },
      h("div", { class: "card-head" },
        h("h2", {}, `Start in ${name}`),
        listing.git ? h("span", { class: "s-branch" }, listing.branch || "git") : null),
      h("div", { class: "n-label" }, "Model"),
      chips(models, () => model, (v) => { model = v; }),
      listing.agents.length ? h("div", { class: "n-label" }, "Agent") : null,
      listing.agents.length ? chips(agents, () => agent, (v) => { agent = v; describe(); }) : null,
      about,
      go,
      status);
  }

  // ---- a start's progress ----

  function startOf(r) {
    return board.starts.find((s) => s.hub_id === r.hub && s.start_id === r.id);
  }

  function progress(r) {
    const s = startOf(r);
    const hub = hubOf(r.hub);
    const root = $("st-body");
    if (!s) {
      root.replaceChildren(problem("This start isn't known any more (the app restarted). If it came up, it is on the board."));
      return;
    }
    if (s.on_board) return openSession(s);
    const where = (s.path ? s.path : base(s.root));
    const step = (label, state, note) => h("li", { class: `st-step ${state}` },
      h("i"), h("span", { class: "st-label" }, label), note ? h("span", { class: "st-note" }, note) : null);
    const after = (want) => {
      const order = ["sending", "starting", "launched", "ready"];
      const at = order.indexOf(s.state);
      if (at < 0) return "todo";
      const i = order.indexOf(want);
      return at > i ? "done" : at === i ? "now" : "todo";
    };
    const untrusted = s.state === "failed" && s.reason === "untrusted";
    const waiting = s.state === "failed" && s.reason === "no_hello";
    const failed = s.state === "failed" && !untrusted && !waiting;
    const steps = [
      failed && !s.tmux_pane
        ? step("The hub turned it down", "failed")
        : step("Asked the hub", s.state === "sending" ? "now" : "done"),
      step("Opened a tmux window", s.tmux_pane ? "done" : failed ? "todo" : after("starting"), s.tmux_pane),
      step(untrusted ? "Claude asks whether to trust the folder" : "Waiting for Claude to start",
        s.state === "ready" ? "done" : (s.state === "launched" || untrusted || waiting) ? "now" : "todo",
        untrusted ? "answer it in the terminal" : s.trusted ? "the hub trusted the folder" : null),
      step("Opening the transcript", s.state === "ready" ? "now" : "todo"),
    ];
    if (s.state === "lost") steps.splice(1);
    const parts = [
      h("section", { class: "card" },
        h("div", { class: "card-head" }, h("h2", {}, where), s.model ? h("span", { class: "count" }, s.model) : null),
        h("div", { class: "s-meta" }, [hub ? hub.machine : "", s.agent ? `as ${s.agent}` : null].filter(Boolean).join(" · ")),
        h("ul", { class: "st-steps" }, steps)),
    ];
    if (failed || waiting || s.state === "lost") {
      const why = s.state === "lost"
        ? "The hub restarted before the session came up. If it started, it shows on the board."
        : START_WHY[s.reason] || `Failed: ${s.reason}`;
      parts.push(h("section", { class: "card" },
        h("p", { class: `status ${waiting ? "" : "error"}` }, why),
        s.output ? h("pre", { class: "st-output" }, s.output) : null,
        h("button", { class: "primary", onclick: () => history.back() }, "Back to the folder")));
    } else if (untrusted && s.output) {
      parts.push(h("details", { class: "card st-more" }, h("summary", {}, "What the pane shows"),
        h("pre", { class: "st-output" }, s.output)));
    }
    if (!online(hub)) parts.push(h("p", { class: "hint" }, `${hub ? hub.machine : "The machine"} is offline; this picks up when it is back.`));
    root.replaceChildren(...parts);
  }

  // Back to where the flow began, then into the new session.
  function openSession(s) {
    const next = Transcript.route({ hub_id: s.hub_id, session_id: s.session_id });
    const d = depth();
    if (d > 0) {
      afterFlow = next;
      history.go(-d);
    } else {
      location.replace(next);
    }
  }

  // Called on every route: true when this module took it.
  function routed(hash) {
    if (afterFlow && !parse(hash)) {
      const next = afterFlow;
      afterFlow = null;
      location.hash = next;
      return false;
    }
    const r = parse(hash);
    show(r);
    return !!r;
  }

  // The board changed.
  function onBoard() {
    if (!current) return;
    if (current.step === "progress") progress(current);
    else if (current.step === "machine") machines();
  }

  return { routed, onBoard, push };
})();
