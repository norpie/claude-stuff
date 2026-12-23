// The new-session screens: pick a machine, browse its roots and folders (or make a folder), pick
// the model and an agent, start, and follow the start until its transcript opens. Routes:
//   #new                          the machines
//   #new/<hub>                    the hub's roots
//   #new/<hub>/<root>[/<folder>]  a folder under the root (the root by its index in the hub's list)
//   #new/<hub>/p/<root>[/<folder>] a known project: continue or resume one of its past sessions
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
    off: "No roots in the hub's config",
    unknown_model: "The hub doesn't offer that model.",
    unknown_agent: "That agent isn't defined for this folder.",
    bad_start: "The hub turned the request down as malformed.",
    tmux_failed: "tmux couldn't open a window for it.",
    no_hello: "No word from the session yet",
    bad_resume: "That session can't be resumed in this folder.",
    live: "That session is running already.",
    unknown_backend: "The hub doesn't offer that backend.",
    launch_failed: "The session couldn't be started.",
  };

  // Why a start failed, in words.
  function startWhy(s) {
    if (s.orchestrator && s.reason === "unknown_agent") return "No orchestrator agent on this machine";
    return START_WHY[s.reason] || `Failed: ${s.reason}`;
  }

  // What the orchestrator's row says of a start of it.
  function orchestratorNote(s) {
    if (s.state === "failed") {
      if (s.reason === "running") return "running · not connected yet";
      if (s.reason === "untrusted") return "Claude asks whether to trust the folder: answer in the terminal";
      return startWhy(s);
    }
    if (s.state === "sending") return "asking the hub";
    if (s.state === "starting") return "opening a tmux window";
    if (s.state === "ready") return "opening the transcript";
    return s.trusted ? "trusted, waiting for Claude to start" : "waiting for Claude to start";
  }

  const options = new Map(); // hub id -> { roots, models, default_model, backends }
  let token = 0; // the latest render; an older fetch that finishes late is dropped
  let model; // the model picked, kept across folders; undefined until the hub's default applies
  let agent = null;
  let backend = null; // the backend picked; null is Claude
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
    history.replaceState({ ...history.state, depth: depth() }, "", hash);
    route();
  }

  function folderHash(hub, rootIdx, path) {
    let r = `#new/${enc(hub)}/${rootIdx}`;
    if (path) r += "/" + path.split("/").map(enc).join("/");
    return r;
  }

  function projectHash(hub, rootIdx, path) {
    let r = `#new/${enc(hub)}/p/${rootIdx}`;
    if (path) r += "/" + path.split("/").map(enc).join("/");
    return r;
  }

  function parse(hash) {
    if (hash === "#new") return { step: "machine" };
    const p = /^#new\/([^/]+)\/p\/(\d+)((?:\/[^/]+)*)$/.exec(hash);
    if (p) {
      const path = (p[3] || "").split("/").filter(Boolean).map(dec).join("/");
      return { step: "project", hub: dec(p[1]), rootIdx: Number(p[2]), path };
    }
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

  // ---- backends: what the hub lists beside Claude; none when it has Claude alone ----

  const otherThanClaude = (id) => (id && id !== "claude" ? id : null);
  const listed = (opts, id) => (opts && opts.backends || []).find((b) => b.id === (id || "claude"));

  // What a start on the backend may ask.
  function offer(opts, id) {
    const b = listed(opts, id);
    if (b) return b;
    if (id) return { models: [], default_model: null, agents: false };
    return { models: opts.models, default_model: opts.default_model, agents: true };
  }

  // The backend's name; its id while the hub hasn't said. Null for Claude.
  function backendName(hub, id) {
    const other = otherThanClaude(id);
    if (!other) return null;
    const b = listed(options.get(hub), other);
    return b ? b.name : other;
  }

  // Picks a backend the hub lists, and keeps the picked model only if that one has it.
  function fit(opts, wanted) {
    backend = listed(opts, wanted) ? otherThanClaude(wanted) : null;
    const o = offer(opts, backend);
    const keep = model === null ? o.default_model == null : o.models.includes(model);
    if (model === undefined || !keep) model = o.default_model ?? null;
  }

  function modelChoices(opts) {
    const o = offer(opts, backend);
    const models = o.models.map((m) => ({ value: m, label: m, note: m === o.default_model ? "default" : null }));
    const own = backend ? listed(opts, backend).name : "claude";
    if (o.default_model == null) models.unshift({ value: null, label: "Default", note: `${own}'s own` });
    return models;
  }

  // The backend's label and chips, when the hub has any beside Claude.
  function backendChips(opts, redraw) {
    if (!opts.backends || !opts.backends.length) return [];
    const choices = opts.backends.map((b) => ({ value: otherThanClaude(b.id), label: b.name }));
    return [
      h("div", { class: "n-label" }, "Backend"),
      chips(choices, () => backend, (v) => { fit(opts, v); redraw(); }),
    ];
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
    for (const s of document.querySelectorAll(".screen")) s.scrollTop = 0;
    if (r.step === "machine") machines();
    else if (r.step === "roots") roots(r);
    else if (r.step === "folder") { agent = null; creating = false; folder(r); }
    else if (r.step === "project") { agent = null; project(r); }
    else progress(r);
  }

  function sub(text) { $("n-sub").textContent = text; }

  function body(...parts) { $("n-body").replaceChildren(...parts.filter(Boolean)); }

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
      return body(problem(`No roots in ${hub ? hub.machine : "the machine"}'s hub config`));
    }
    if (opts.roots.length === 1) return replace(folderHash(r.hub, 0, ""));
    body(h("section", { class: "card" },
      h("div", { class: "card-head" }, h("h2", {}, "Where")),
      h("ul", { class: "n-list" }, opts.roots.map((root, i) =>
        h("li", {}, h("button", { class: "n-row", onclick: () => push(folderHash(r.hub, i, "")) },
          h("span", { class: "n-name" }, base(root)),
          h("span", { class: "n-note mono" }, root),
          h("span", { class: "chev" }, "›")))))));
    addProjects(r.hub, opts, mine);
  }

  // ---- known projects ----

  // The projects with past sessions, put first in the body once the hub has sent them; nothing
  // shows when there are none, or the hub is too old to answer.
  async function addProjects(hub, opts, mine) {
    let list;
    try { list = await invoke("projects", { hubId: hub }); } catch { return; }
    if (mine !== token || list.reason || !list.projects.length) return;
    const rows = list.projects.map((p) => {
      const idx = opts.roots.indexOf(p.root);
      return idx < 0 ? null : h("li", {},
        h("button", { class: "n-row", onclick: () => push(projectHash(hub, idx, p.path)) },
          p.live ? h("span", { class: "n-live" }) : null,
          h("span", { class: "n-name" }, p.name),
          h("span", { class: "n-note" }, p.path.includes("/") ? p.path : ""),
          h("span", { class: "n-when" }, ago(p.last_ms)),
          h("span", { class: "chev" }, "›")));
    }).filter(Boolean);
    if (!rows.length) return;
    $("n-body").prepend(h("section", { class: "card" },
      h("div", { class: "card-head" }, h("h2", {}, "Projects")),
      h("ul", { class: "n-list" }, rows)));
  }

  async function project(r) {
    const hub = hubOf(r.hub);
    const mine = token;
    body(loading("Looking for its sessions…"));
    let opts, past;
    try {
      opts = await optionsOf(r.hub, false);
      const root = opts.roots[r.rootIdx];
      if (root == null) throw new Error("That root is no longer in the hub's config.");
      sub([hub ? hub.machine : "", base(root) + (r.path ? "/" + r.path : "")].join(" · "));
      past = await invoke("project_sessions", { hubId: r.hub, root, path: r.path });
    } catch (e) {
      if (mine === token) body(problem(String(e).replace(/^Error: /, ""), () => project(r)));
      return;
    }
    if (mine !== token) return;
    if (past.reason) return body(problem(LISTING_WHY[past.reason] || `Refused: ${past.reason}`));
    // The chips start on the backend of the session Continue resumes.
    fit(opts, past.sessions.length ? past.sessions[0].backend : backend);
    renderProject(r, opts, past);
  }

  function renderProject(r, opts, past) {
    const name = r.path ? base(r.path) : base(past.root);
    const status = h("p", { class: "status" });
    const buttons = [];
    // A live session opens its transcript; a past one starts again in its folder.
    const take = async (s) => {
      if (s.live) {
        location.hash = Transcript.route({ hub_id: r.hub, session_id: s.session_id });
        return;
      }
      buttons.forEach((b) => { b.disabled = true; });
      status.className = "status";
      status.textContent = "";
      try {
        // A resume goes to the session's own backend, with the picked model only if it has it.
        const own = otherThanClaude(s.backend);
        const o = offer(opts, own);
        const picked = model === null || o.models.includes(model) ? model : o.default_model ?? null;
        const id = await invoke("start_session", {
          hubId: r.hub, root: past.root, path: r.path, model: picked, agent: null, resume: s.session_id,
          ...(own ? { backend: own } : {}),
        });
        push(`#start/${enc(r.hub)}/${enc(id)}`);
      } catch (e) {
        status.className = "status error";
        status.textContent = String(e);
        buttons.forEach((b) => { b.disabled = false; });
      }
    };
    const latest = past.sessions[0];
    const go = latest
      ? h("button", { class: "primary", onclick: () => take(latest) }, "Continue")
      : null;
    if (go) buttons.push(go);
    const rows = past.sessions.map((s) => {
      const b = h("button", { class: "n-row", onclick: () => take(s) },
        s.live ? h("span", { class: "n-live" }) : null,
        h("span", { class: "n-title-line" },
          [backendName(r.hub, s.backend), s.title || s.session_id].filter(Boolean).join(" · ")),
        h("span", { class: "n-when" }, ago(s.last_ms)),
        h("span", { class: "chev" }, "›"));
      buttons.push(b);
      return h("li", {}, b);
    });
    body(
      h("section", { class: "card n-start" },
        h("div", { class: "card-head" },
          h("h2", {}, name),
          h("button", { class: "text-btn", onclick: () => push(folderHash(r.hub, r.rootIdx, r.path)) }, "New session")),
        ...backendChips(opts, () => renderProject(r, opts, past)),
        h("div", { class: "n-label" }, "Model"),
        chips(modelChoices(opts), () => model, (v) => { model = v; }),
        go,
        status),
      rows.length ? h("section", { class: "card" }, h("ul", { class: "n-list" }, rows)) : null);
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
    fit(opts, backend);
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
    if (opts.roots.length === 1 && !r.path) addProjects(r.hub, opts, token);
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
    const takesAgents = offer(opts, backend).agents;
    const agents = [{ value: null, label: "None" }].concat(listing.agents.map((a) => ({ value: a.name, label: a.name, note: a.source })));
    if (agent !== null && !(takesAgents && listing.agents.some((a) => a.name === agent))) agent = null;
    const withAgents = takesAgents && listing.agents.length > 0;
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
        const id = await invoke("start_session", {
          hubId: r.hub, root: listing.root, path: r.path, model, agent, ...(backend ? { backend } : {}),
        });
        push(`#start/${enc(r.hub)}/${enc(id)}`);
      } catch (e) {
        status.className = "status error";
        status.textContent = String(e);
        go.disabled = false;
      }
    });
    const card = h("section", { class: "card n-start" },
      h("div", { class: "card-head" },
        h("h2", {}, `Start in ${name}`),
        listing.git ? h("span", { class: "s-branch" }, listing.branch || "git") : null),
      ...backendChips(opts, () => card.replaceWith(startCard(r, opts, listing, name))),
      h("div", { class: "n-label" }, "Model"),
      chips(modelChoices(opts), () => model, (v) => { model = v; }),
      withAgents ? h("div", { class: "n-label" }, "Agent") : null,
      withAgents ? chips(agents, () => agent, (v) => { agent = v; describe(); }) : null,
      about,
      go,
      status);
    return card;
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
      root.replaceChildren(problem("Start unknown: the app restarted"));
      return;
    }
    if (s.on_board) return openSession(s);
    const where = s.orchestrator ? "Orchestrator" : s.path ? s.path : base(s.root);
    const step = (label, state, note) => h("li", { class: `st-step ${state}` },
      h("i"), h("span", { class: "st-label" }, label), note ? h("span", { class: "st-note" }, note) : null);
    const after = (want) => {
      const order = ["sending", "starting", "launched", "ready"];
      const at = order.indexOf(s.state);
      if (at < 0) return "todo";
      const i = order.indexOf(want);
      return at > i ? "done" : at === i ? "now" : "todo";
    };
    // Turned down because one runs: it opens once it is on the board.
    const runs = s.orchestrator && s.state === "failed" && s.reason === "running";
    const untrusted = s.state === "failed" && s.reason === "untrusted";
    const waiting = s.state === "failed" && s.reason === "no_hello";
    const failed = s.state === "failed" && !untrusted && !waiting && !runs;
    const other = backendName(r.hub, s.backend);
    const asked = failed && !s.tmux_pane
      ? step("The hub turned it down", "failed")
      : step("Asked the hub", s.state === "sending" ? "now" : "done");
    // Another backend's session opens no terminal.
    const steps = other ? [
      asked,
      step(`Starting ${other}`,
        s.state === "ready" ? "done" : s.state === "starting" || s.state === "launched" ? "now" : "todo"),
      step("Opening the transcript", s.state === "ready" ? "now" : "todo"),
    ] : [
      asked,
      step("Opened a tmux window", s.tmux_pane ? "done" : failed ? "todo" : after("starting"), s.tmux_pane),
      step(untrusted ? "Claude asks whether to trust the folder" : "Waiting for Claude to start",
        s.state === "ready" ? "done" : (s.state === "launched" || untrusted || waiting) ? "now" : "todo",
        untrusted ? "answer in the terminal" : s.trusted ? "trusted" : null),
      step("Opening the transcript", s.state === "ready" ? "now" : "todo"),
    ];
    if (s.state === "lost") steps.splice(1);
    if (runs) steps.splice(0);
    const parts = [
      h("section", { class: "card" },
        h("div", { class: "card-head" }, h("h2", {}, where),
          other || s.model ? h("span", { class: "count" }, [other, s.model].filter(Boolean).join(" · ")) : null),
        h("div", { class: "s-meta" },
          [hub ? hub.machine : "", s.agent && !s.orchestrator ? `as ${s.agent}` : null].filter(Boolean).join(" · ")),
        steps.length ? h("ul", { class: "st-steps" }, steps) : null),
    ];
    if (failed || waiting || runs || s.state === "lost") {
      const why = s.state === "lost"
        ? "The hub restarted"
        : runs ? "It runs already; waiting for it to connect" : startWhy(s);
      parts.push(h("section", { class: "card" },
        h("p", { class: `status ${waiting || runs ? "" : "error"}` }, why),
        s.output ? h("pre", { class: "st-output" }, s.output) : null,
        h("button", { class: "primary", onclick: () => history.back() },
          s.orchestrator ? "Back" : "Back to the folder")));
    } else if (untrusted && s.output) {
      parts.push(h("details", { class: "card st-more" }, h("summary", {}, "What the pane shows"),
        h("pre", { class: "st-output" }, s.output)));
    }
    if (!online(hub)) parts.push(h("p", { class: "hint" }, `${hub ? hub.machine : "Machine"} offline`));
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

  // The longest root of the hub that is an absolute folder on its machine or a parent of it: the
  // root's index and the folder's path under it. Null when no root holds it.
  function rootOf(opts, path) {
    const folder = path.replace(/\/+$/, "");
    let best = -1;
    let bestRoot = "";
    opts.roots.forEach((root, i) => {
      const r = root.replace(/\/+$/, "");
      if ((folder === r || folder.startsWith(r + "/")) && r.length >= bestRoot.length) {
        best = i;
        bestRoot = r;
      }
    });
    if (best < 0) return null;
    return { index: best, path: folder.slice(bestRoot.length).replace(/^\/+/, "") };
  }

  // Opens the project screen for an absolute folder on the hub's machine. False when no root
  // holds it.
  async function startAt(hub, path) {
    const at = rootOf(await optionsOf(hub, true), path);
    if (!at) return false;
    push(projectHash(hub, at.index, at.path));
    return true;
  }

  async function canStartIn(hub, path) {
    return !!rootOf(await optionsOf(hub, true), path);
  }

  // Starts a session in the folder with the default model of the backend `of` (Claude's when
  // left out). Its progress replaces the current screen, so the new transcript takes that
  // screen's place once ready.
  async function startIn(hub, path, of) {
    const opts = await optionsOf(hub, false);
    const at = rootOf(opts, path);
    if (!at) throw new Error("No root of the hub holds that folder");
    const own = otherThanClaude(of);
    const id = await invoke("start_session", {
      hubId: hub, root: opts.roots[at.index], path: at.path,
      model: offer(opts, own).default_model ?? null, agent: null, ...(own ? { backend: own } : {}),
    });
    history.replaceState({ depth: 0, level: history.state && history.state.level }, "", `#start/${enc(hub)}/${enc(id)}`);
    route();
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

  return { routed, onBoard, push, startAt, canStartIn, startIn, backendName, orchestratorNote };
})();
