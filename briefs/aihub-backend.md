# Brief: the hub's backend trait, Claude behind it, then Codex (`aihub` stage 2)

Role: worker. Branch: `worktree-aihub-backend` from `main`. Files it may touch: `crates/claude-hub/`, a new crate for
the wire protocol (`crates/hub-protocol/` or a better name), `crates/agent-codex/` (its dependency on the protocol, and
what the hub needs from it), `crates/claude-app/` and `crates/claude-tui/` only where the protocol change makes them
(showing which backend a session runs, an approval shown as a question), `plugins/hub/` only if the protocol change
reaches it, `Cargo.toml`/`Cargo.lock`, `flake.nix` if a crate needs packaging, `docs/code.md` (its lines),
`briefs/aihub-backend.md`, log lines in `plans/aihub.md`. Not `crates/agent-pi/`: another worker is building the
little-coder adapter there; tell the lead before the protocol move lands so that worker can follow it.

## Where it stands

Started 04:39, built and run live by 06:20. All steps are done: the protocol crate, the trait with Claude, the driver for held
sessions, Codex, the TUI, the app, approvals read in full, and little-coder. The live runs (TUI, Note20) are in Findings.
What is open is in "Left open" at the end.

From the lead (04:50): the nix files in step 4 are approved, and Codex stays opt-in (`codex = "<program>"`). `agent-pi`
landed at 3355ef7; this branch is rebased on it, and `agent-pi` depends on `hub-protocol` now (lint and its 37 tests pass). Its findings are in
`briefs/done/aihub-little-coder.md`. Wiring it in is step 7, after Codex and the clients, if time allows.

## What has to exist

Read `plans/aihub.md`, `briefs/done/aihub-codex.md` ("The trait, on paper" and "What follows for stage 2" whole),
`briefs/aihub-survey.md` section 1, `briefs/done/commands.md` (just landed: the model and effort switches go through
the hub, and must become backend calls), then `crates/claude-hub/src/protocol.rs`, the hub's start-session path and
`crates/agent-codex/src/`.

Decided (user, 12-23): Codex and little-coder run headless, driven by the hub; the terminal is only a fallback.

1. **The protocol in its own crate**, re-exported by `claude-hub` so existing paths keep working, and `agent-codex`
   depending on it instead of on `claude-hub`. A mechanical step that lands on its own first, so the little-coder
   worker can follow it: report it to the lead (`SendMessage` to `main`) once its check passes.
2. **The trait in the hub**, `Backend` and `AgentSession` as on paper, corrected where the code says otherwise, with
   Claude behind it and no change in what the clients see. The tests that pass now still pass.
3. **Codex behind it.** A client can start a Codex session in a folder, prompt it, interrupt it, switch its model and
   effort, see its history, and answer its approvals (as an `OpenQuestion` with the decisions as options until there is
   a wire type). `SessionInfo`/`Hello` say which backend a session runs and what it can do, and the clients hide what it
   can't. Limits show where Codex gives them.
4. **The live run**: a test hub of its own (own socket, own state directory, no live variables), a real short Codex
   session started and driven from the TUI in `workflow-tmux -L <name>`, and from the app on the Note20 through
   `workflow-lock --need note20`. Codex runs spend the user's OpenAI plan: keep them short and few, count them in
   Findings. Run Codex in a scratch directory under the worktree, with `-c sandbox_workspace_write.exclude_slash_tmp=true`
   (a Codex run left an empty `/tmp/.git` on 12-23 that broke a landing); check `/tmp` for `.git`, `.codex`, `.agents`
   afterwards, and remove any "trusted" entries a run adds to `~/.codex/config.toml`.

Known and left for later unless cheap: a held session dies with the hub's process (each deploy ends a running Codex turn;
`codex app-server --listen unix://…` in its own unit is the way out, untested); an interrupt can leave a background
command running.

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

1. **The protocol crate.** Files: `crates/hub-protocol/` (new: `Cargo.toml`, `src/lib.rs`), `crates/claude-hub/` (`Cargo.toml`,
   `src/lib.rs`, `src/protocol.rs` gone), `crates/agent-codex/` (its `Cargo.toml` and `use` lines), `Cargo.lock`,
   `nix/claude-hub.nix` and `nix/claude-tui.nix` (their source lists name each path dependency), `docs/code.md`.
   - `git mv crates/claude-hub/src/protocol.rs crates/hub-protocol/src/lib.rs`, unchanged; it needs `serde` and `serde_json` only.
   - `claude-hub` has `pub use hub_protocol as protocol;`, so `claude_hub::protocol::…` and `crate::protocol::…` stay.
   - `agent-codex` depends on `hub-protocol` instead of `claude-hub`.
   Check: `workflow-land --check` (lint, all tests, the flake checks, which build both nix packages).
   Built by the worker: a move and a few manifest lines (4ccea7e).

The shape, corrected from the paper (`briefs/done/aihub-codex.md`) where the code says otherwise:

- **The state's command queue is the seam for commands, for every backend.** `State` already takes `ModEvent`s and holds
  the commands. A Claude session's are taken by its mod at `/mod/poll`; a held session's by a driver task in the hub, which
  uses the same `State` calls (`hello`, `apply`, `ask`, take the commands) that the `/mod/*` handlers use. Clients
  therefore see one kind of session.
- **Claude's `AgentSession` is its mod**, so there is no Claude type for it. What the hub does in the pane while the mod
  carries out a command (`picker.rs` for `SetModel`, `exit.rs` for `Stop`) is one call, `Claude::assist`.
- **`launch` covers the whole start**, the watching for the trust dialog and the hello included, and tells how it goes
  through a `Progress`, since Claude's session id and pane are published before it is done.
- **Approvals reach the hub already worded**, as `Question`s; the backend turns the answer back into its own decision.
  The hub needs no approval type.
- `past` gives every past session; the hub groups and filters by folder for all backends in one place.

2. **The trait, with Claude behind it.** Nothing a client sees changes, and no test's expectation is edited. Files:
   `crates/claude-hub/` (`Cargo.toml`: `async-trait`, in the `server` feature; `src/server/`: new `backend/mod.rs`,
   `backend/claude.rs`; `mod.rs`, `start.rs`, `projects.rs`, `clients.rs`, `spend.rs`, `exit.rs`, `picker.rs`), `Cargo.lock`.
   - `pub mod backend`, public types, none of which names `Shared`:

     ```rust
     #[async_trait]
     pub trait Backend: Send + Sync {
         fn id(&self) -> &'static str;                       // "claude", "codex"
         fn name(&self) -> &'static str;                     // "Claude", "Codex"
         async fn choices(&self) -> Result<Choices, String>;
         async fn launch(&self, launch: Launch, progress: &dyn Progress) -> Result<Launched, LaunchError>;
         async fn past(&self) -> Result<Vec<Past>, String>;
         async fn history(&self, session_id: &str, agent_id: Option<&str>, before: Option<&str>, limit: usize)
             -> Result<Page, &'static str>;                  // the HistoryPage reasons
         async fn tool_image(&self, image: &ToolImageRef) -> Result<(String, Vec<u8>), &'static str>;
         async fn shutdown(&self) {}
     }
     pub struct Choices { pub models: Vec<String>, pub default_model: Option<String> }
     pub struct Launch { pub folder: PathBuf, pub root: PathBuf, pub model: Option<String>, pub agent: Option<String>,
                         pub resume: Option<String>, pub live: bool }   // live: the session to resume is on the board
     pub trait Progress: Send + Sync {
         fn session(&self, id: &str);  fn pane(&self, pane: &str);  fn trusted(&self);
         fn waiting(&self) -> bool;    // false once the session said hello
     }
     pub struct LaunchError { pub reason: &'static str, pub output: Option<String> }
     pub enum Launched { Announced }                         // step 3 adds Held(Held)
     pub struct Past { pub session_id: String, pub cwd: String, pub title: String, pub last_ms: u64 }  // was projects::Found
     ```
   - `Claude` holds what is Claude's own, moved out of `Shared`: the transcripts map, `projects_dir`, the anchors, the
     projects cache, the titles, the launching lock, and an `Arc<StartConfig>` (`Shared.start` is the same `Arc`). Its
     methods run the disk reads on blocking threads as now, so it is a cheap clone around an `Arc`. `conversation_file`,
     `check_resume`, `claude_line`, `Tmux`, the trust dialog, `new_session_id` and `fill_bare_rows` go with it (their
     tests too); `start.rs` keeps the config, the listings, `Starts` and the backend-neutral start. The order in which a
     start is checked, its reasons, its log lines and its published states stay exactly as they are.
   - `Claude::assist(&self, sh, session_id, &ModCommand)` replaces the `match` in `mod_poll`.
   - `Shared.claude: Claude` and `Shared.backends: Vec<Arc<dyn Backend>>` (Claude first), `Shared::backend(id)`.
     History, tool images, past sessions and starts go through the trait. `Later` gets an async variant beside
     `blocking`, under the same semaphore. A session's backend is always `claude` for now.
   Check: `cargo nextest run -p claude-hub -p claude-tui -p claude-app`, lint; no assertion under `tests/` changed.
   Built (5663e6a, 9e991bf), reviewed: 1069 tests of the three crates pass, none changed. `Launch` also has `start_id`, for
   Claude's log lines; `live` is read by the neutral start, and the resume and model checks are in each backend's `launch`.

3. **The protocol's fields and the driver for held sessions**, tested with a fake backend. Files: `crates/hub-protocol/`,
   `crates/claude-hub/` (`src/state.rs`, `src/watch.rs`, `src/server/`, new `src/server/held.rs`, `tests/`), and the literals
   of the changed structs in `crates/claude-transcript`, `claude-tui`, `claude-app` (new fields only, no behaviour).
   - Protocol, all serde-default so older peers parse them:
     - `Hello.backend: Option<String>` (absent: `claude`). `SessionInfo.backend: String`, default `claude`.
     - `SessionInfo.capabilities: Capabilities { notes: bool, tool_images: bool, spend: bool }`, each true when absent, the
       whole struct too. Claude's are all true.
     - `SessionInfo.limits: Vec<LimitInfo { label: String, percent: f64, resets_ms: Option<u64> }>`, skipped when empty.
     - `StartOptions.backends: Vec<BackendOptions { id, name, models, default_model, agents: bool }>`: every backend, Claude
       first, when there is more than one; else empty and left out. The old fields stay Claude's.
     - `ClientMsg::Start.backend`, `StartInfo.backend`, `PastSession.backend`: `Option<String>`, absent for Claude.
     - Start reasons: `unknown_backend`, `launch_failed` (`output` has the backend's words).
     - Hub feature `backends`.
   - `backend/mod.rs`:

     ```rust
     pub struct Held { pub session_id: String, pub name: Option<String>, pub model: Option<String>, pub effort: Option<String>,
                       pub controls: Option<Controls>, pub capabilities: Capabilities, pub limits: Vec<LimitInfo>,
                       pub session: Arc<dyn AgentSession>, pub events: BoxStream<'static, AgentEvent> }
     pub enum AgentEvent {
         Hub(ModEvent), Context { agent_id: Option<String>, context: ContextInfo },
         Settings { model: String, effort: Option<String>, controls: Option<Controls> },
         Name(Option<String>), Limits(Vec<LimitInfo>),
         Ask { id: String, agent_id: Option<String>, questions: Vec<Question> }, AskClosed { id: String },
         Replaced { session_id: String },   // the same process goes on under a new id (pi's /clear)
         Closed { reason: String },
     }
     pub enum Interrupted { NotBusy, Stopped { dropped: Vec<String> } }   // dropped: texts of queued prompts that won't run
     #[async_trait]
     pub trait AgentSession: Send + Sync {
         async fn prompt(&self, text: &str, images: &[PathBuf]) -> Result<(), SessionError>;
         async fn interrupt(&self) -> Result<Interrupted, SessionError>;
         async fn note(&self, agent_id: &str, text: &str) -> Result<(), SessionError>;   // default: Unsupported
         async fn set_model(&self, model: &str) -> Result<(), SessionError>;
         async fn set_effort(&self, effort: &str) -> Result<(), SessionError>;
         async fn compact(&self) -> Result<(), SessionError>;
         async fn rename(&self, name: &str) -> Result<(), SessionError>;
         async fn answer(&self, id: &str, answers: &Answers) -> Result<(), SessionError>;
         async fn close(&self) -> Result<(), SessionError>;
     }
     pub enum SessionError { Unsupported, UnknownModel, NoEffort, Failed(String) }
     // refusal reasons: "unsupported", "unknown_model", "no_effort", the text
     ```
   - `State`: `hold(session_id, …)` after a `hello` with a backend sets controls, capabilities, limits and name; setters
     for controls and limits. `take_commands` splits so that a held session gets the plain `CommandInfo`s (a prompt's text
     without the `[Image: …]` lines, its image paths apart). A `SetModel` is `no_terminal` when the session has no
     `controls` (the same for Claude, whose controls need a pane). A `Note` without `capabilities.notes` is
     `unsupported`. `spend_targets` leaves out sessions without `capabilities.spend`.
   - `held.rs`, one task per held session:
     - It says the hello itself (cwd, model, effort, backend; repo root, remote and branch from a new
       `git::identity(folder)`: the top level, or for a linked worktree the main checkout; `origin`'s url), with
       `commands` and `set_model` true and `started_ms` now, then `hold`, then `Starts::hello`, so the start turns
       `ready`. It holds one `poll_started` for as long as it runs, which keeps the session connected.
     - A resumed session's last 100 rows come from the backend's `history` and are applied before any event. Row ids are
       the same live and in history, so `State` drops repeats. A failed read is logged and skipped.
     - Events and commands run side by side (two loops in one `select!`), so an interrupt isn't held up by events.
       Prompts, notes and model switches go one at a time in order. **`Abort`, `Stop` and answers don't wait for them**: they
       run at once beside the one under way, since a pi prompt that runs an extension command isn't answered until that
       command ends, dialogs included. A prompt has no time limit; one that takes over 2 s, and every command waiting
       behind another, is reported `queued`, which the sweep leaves alone. The other calls get 60 s, then `no_result`.
     - Commands: a prompt is `done` when the session took it. `/compact` and `/rename <name>` as the whole text call the
       session's methods; a lone `/word` the session's own slash list names is a prompt; any other lone `/word` is
       `unknown_command`; every other text is a prompt. `Abort`: `done`, or refused `not_busy`; each dropped text turns
       the newest prompt command with that text (trimmed) that isn't refused into `refused` `dropped`, also when it was
       `done` (a `State` method of its own, as nothing else goes back from `done`). `SetModel`: the model, then the effort. `Stop`: interrupt if busy, `close`,
       `done`, then `End`. The driver sends the slash list `compact` and `rename` (source `builtin`) at its start; a
       `ModEvent::SlashCommands` from the session is sent on with those two added, the driver's own kept on a name clash.
     - `Replaced`: as `/clear` with the mod, whose new session says hello with `cleared_from`. The command under way, if it is a
       lone `/word`, is `done`; the old session gets `End { reason: "clear" }`; the driver says hello for the new id with
       `cleared_from`, holds it with the same controls, capabilities and limits, sends the slash list again, and goes on
       with the same handle and events. The name, the known agents and the open asks start afresh.
     - `Context` of an agent is merged into the last `AgentInfo` seen for it and sent as `ModEvent::Agent`; the main one's
       goes in `EventBatch.context`. With no name, the first prompt's first line (at most 80 characters) becomes the name.
     - `Ask` opens through `State::ask` with question id `<nonce>-<id>`, the nonce random per launch: a backend's ids start
       again with its process, and `State` remembers how an id was settled, so without it an old answer would settle a new
       approval. On `answered` the driver looks at each of its open asks; an answered one goes to `session.answer`.
       `AskClosed` is `QuestionDone { by: Aborted }`.
     - `Closed`, the end of the events, or the hub stopping ends the session with `End { reason }`; `Handle::stop` waits
       for the drivers, then calls each backend's `shutdown`.
   - Routing: a start names its backend; a session on the board is read through its own backend; one that isn't is asked of
     Claude first, then of the others in turn while the answer is `unknown_session`. `Projects` and `ProjectSessions` merge
     every backend's `past`, each given 10 s, a failing one logged and left out. `Roots` asks each backend's `choices`, 5 s
     each; one that fails is offered with no models. `Options.backends: Vec<Arc<dyn Backend>>`: those beside Claude.
   - `claude-hub watch`: `start … --backend <id>`, the backend on a session's line when it isn't Claude, the limits.
   - Tests (`tests/held.rs`, a fake backend scripted by the test): a start turns ready with backend, controls and limits;
     rows, a turn and its notification; prompt, prompt with an image, abort with and without a turn, a model switch and
     each refusal, note refused, stop; an ask answered, one closed by the session, and the same backend id asked again after
     a relaunch of the same session, which must open anew; a resume's rows without repeats; `Closed`; `Replaced` by a
     `/clear` under way; a listed and an unlisted `/word`; an abort and an answer while a prompt call hangs; dropped prompts;
     unknown backend;
     `Roots`, `Projects`, `History` over two backends; a hub with Claude alone sends the same `Roots` as before. Protocol
     tests: an old hub's `SessionInfo` parses with every capability true.
   Check: `cargo nextest run --workspace`, lint.
   Built, reviewed: all 1603 workspace tests pass (the coder's run), no assertion changed. Ends are `exit` (a stop),
   `closed`, `hub_stopped` or the backend's words. `Handle::stop` gives the drivers 5 s, then each backend's `shutdown` 5 s.
   Untested: the 60 s `no_result`, and the time limits of `choices` and `past`.

4. **Codex behind it.** Files: `crates/claude-hub/` (`Cargo.toml`: `agent-codex` in `server`; `src/server/backend/codex.rs`,
   `src/server/config.rs`, `src/main.rs`, `tests/codex.rs`), `crates/agent-codex/` where named, `Cargo.lock`,
   `nix/claude-hub.nix`, `nix/claude-tui.nix`, `nix/home-manager-hub.nix`, `nix/module-checks.nix`; `src/server/held.rs` and `tests/held.rs` for the first item.
   - First, a commit of its own: a resumed session's commands aren't taken while its history is read, and the sweep refuses
     an untaken one after 30 s. That read gets its own limit of 10 s instead of `CALL_WAIT`. Test: a history that never
     answers, a prompt sent meanwhile still reaches the session (tokio's paused clock if the harness allows it).
   - `Codex::new(ServerConfig)`, and `Codex::with_connect(…)` taking a function that gives an `AppServer`, for tests over a
     duplex stream. One `AppServer` for all sessions, started at the first use and again once closed
     (`AppServer::is_closed`, new). `shutdown` ends it.
   - `choices`: the listed models that aren't hidden; no default (the user's Codex config decides). Kept for an hour.
   - `launch`: a model not listed is `unknown_model`, an agent `bad_start`; a resume of a live one `live`, of a thread that
     isn't among the folder's `threads` `bad_resume`; anything else `launch_failed` with the error. At most 30 s. Approvals
     and sandbox are never sent, so the user's Codex config holds. `controls`: all models, and the efforts of the current
     one; sent again with each `Settings`. Capabilities all false. Limits as `5h` and `weekly` by the window's minutes (300,
     10080; others `<n>h`), at launch and on each event.
   - `history`: the agent's thread when `agent_id` is set, its rows given that `agent_id`; `UnknownRow` is `unknown_row`, a
     server error `unknown_session`, else `read_failed`. Ids that aren't plain are `bad_request`. `tool_image`:
     `unsupported`.
   - An approval is one question, header `Approval`: `Run this command?` with the command and its folder, `Change these
     files?` with the paths, `Allow this access?` with the permissions as JSON, and the reason when there is one. The options
     are the decisions offered: `Allow`, `Allow for this session`, `Refuse`, `Refuse and stop`. An answer that is an option's
     label is that decision; **any other text refuses**, and is then sent as a prompt when the approval was the main
     conversation's.
   - Config: `codex = "<program>"` turns it on, `codex_args` are added after `app-server`. Absent: no Codex, since it starts
     a process and spends another plan. The module gets `codex` (null or a string) and `codexArgs`.
   - Tests over a duplex fake that plays the lines of `agent-codex`'s fixtures: start to ready, rows, an approval accepted,
     refused with other text, and closed; history of a closed thread and of an agent; a server that goes away ends its
     sessions and the next start opens a new one; config parsing.
   Check: `cargo nextest run --workspace`, lint, the flake checks through `workflow-land --check`.
   Built, reviewed: 1652 workspace tests and `workflow-land --check` pass (f5dac81, the coder's run). Approval wording and label
   matching are in `backend/approval.rs`, for step 7 too. Only Codex's `acceptForSession` depends on what it lists; `Refuse` is always
   offered, since an unlisted `decline` worked in stage 1's real run. Listings stop at 500 threads.
   Known: `Roots` waits 5 s for the models and then drops a Codex still starting, so one slower than that has no models there
   until a launch or a past listing starts it. The hub has no `tracing` subscriber, so `agent-codex`'s warnings are lost.

5. **TUI.** Files: `crates/claude-transcript/src/`, `crates/claude-tui/src/`, their tests.
   - The start form gets a `Backend` choice above `Model` when `backends` isn't empty; it decides the models offered, and the
     agents are hidden for one with `agents: false`. Past sessions name their backend when it isn't Claude; a resume sends
     it, with a model only when that backend has it. `starts.rs` carries it through a resend.
   - A session's run line shows `Codex` before its model when it isn't Claude; the side panel shows its limits
     (`5h 12% · weekly 3%`). Without `notes` an agent's prompt box isn't offered. Tool images aren't fetched without
     `tool_images`.
   - The new reasons in words; `unsupported` doesn't blame the mod's age for another backend.
   Check: `cargo nextest run -p claude-transcript -p claude-tui`, lint.
   Built (d580799, 88353f1), reviewed: 815 tests of `claude-transcript`, `claude-tui` and `claude-app` pass (the coder's run). What the app
   needs too is in `claude-transcript/src/backends.rs`. A session's own limits stand where the plan share goes, in its head.
   Open, not diagnosed: a test that opened a second screen in one process lost the start form's focus in about 1 of 9 runs (focused
   on mount, then none). The tests open one screen each. Look for it by hand in the live run.

6. **App.** Files: `crates/claude-app/src/`, `ui/`, `tests/`; `docs/code.md` for steps 2 to 6. The same as 5: backend chips
   in the start card and the project page, the backend in the transcript's header and on past sessions, the limits in the
   session's panel, no note box without `notes`, no image fetch without `tool_images`, the reasons.
   Check: the Node tests, `cargo nextest run -p claude-app`, lint.
   Built (88e40b0, c7f7763, 34c9666), reviewed: 1664 workspace tests, 80 Node tests and `workflow-land --check` pass (the coder's run).

6b. **An approval is read in full before it is allowed.** Found in step 6. Files: `crates/claude-tui/src/question_ui.rs` and its tests,
   `crates/claude-app/src/` where the notification's `buttons` and `reply` are chosen and its tests, `crates/agent-pi/examples/`.
   - The TUI's card keeps the question's line breaks and leading spaces, and breaks a word wider than the card. When the card is taller
     than the screen allows, the text scrolls or says that there is more, and the options stay in view.
   - The app's notification offers no answer buttons and no reply for a question with a line break or over 300 characters: Android may cut
     that text without a sign. Tapping it opens the card. One-line questions, as Claude's mostly are, stay as they are.
   - `agent-pi`'s example is renamed `pi_session`: cargo warns that it and `agent-codex`'s `session` write the same file.
   Check: `cargo nextest run -p claude-tui -p claude-app -p agent-pi`, lint.
   Built (0b255d3, a3d43ed, 1ec29c1), reviewed: 766 tests of the three crates pass (the coder's run). A question taller than the card is read with
   PageUp and PageDown; the mouse wheel doesn't move it.

7. **little-coder behind it.** Added to the stage by the lead at 05:20, if time allows, else left open. Files: `crates/claude-hub/`
   (`Cargo.toml`: `agent-pi` in `server`; `src/server/backend/{little_coder.rs,mod.rs}`, `src/server/config.rs`, `src/main.rs`,
   `tests/little_coder.rs`), `crates/agent-pi/` where the hub needs it, `Cargo.lock`, the four nix files of step 4, `docs/code.md`.
   - Id `little-coder`, one process per session. The hub names a new session (`StartOptions.session_id`, a uuid).
     `choices`: `Pi::models`, no default, kept for an hour, since it starts a process.
   - `launch` checks and fails as Codex's does. `controls`: the models as `provider/id` and `Session::efforts()`, asked again after
     a `Settings`. Capabilities: `tool_images` only. No limits. `history` of an agent: `unknown_agent`, as pi has none.
   - An approval's options are `Allow`, `Refuse`, `Refuse and stop` by its decisions; its title and message are the question.
     Only an exact label accepts, as in step 4. **The approval of a write comes as a `Question`** (`Apply`, `Deny`, `Apply all (this
     session)`), whose answers go back as they are. Text that is none of its options (`WrongAnswer`) cancels the dialog, which
     refuses, and is then sent as a prompt, as in step 4.
   - A prompt during a turn is a `Steer`. `Compacting` and `Busy` are refusals in words. `Queue` is ignored; a `Notice` is logged.
   - After `Replaced` the adapter's handle and events go on; `Settings`, `Name` and `SlashCommands` of the new session follow it.
   - Config: `little_coder = "<program>"` turns it on; `little_coder_permission_mode` is passed as `LITTLE_CODER_PERMISSION_MODE`.
     Absent, the user's wrapper decides, and that is `accept-all`: no approvals. The module gets both options.
   - Known: rows pi writes while closing during a command are only in its file; a client sees them when it reads the history.
   Check: as step 4. The coder never starts the real `little-coder`.

8. **Live** (the worker): as item 4 of "What has to exist", and a short little-coder session if step 7 is built (its model runs on
   the user's engine: `workflow-lock --need hearth-engine`, a scratch agent directory, no `/clear` within 4 s of a start or a
   model switch). Then `workflow-land --check`.

Built by: a `coder` for steps 2 to 7, one at a time, since they are code to this spec; the worker did step 1 (a move) and
does 8 (runs).

## Findings

- 2026-12-23, from the little-coder worker through the lead, before step 3 was built: pi has its own slash commands, can replace the
  session under the same process, holds a prompt's reply until an extension command ends, and drops queued prompts at an
  interrupt. All four went into step 3 (`Replaced`, `Interrupted`, the merged slash list, aborts and answers that overtake).
- **Live run, the TUI, from 05:45** (a test hub in `target/live/`: `hub.sh <config>` restarts it, `hub.log`; the TUI in `workflow-tmux -L aihub`).
  Codex with `approval_policy="on-request"`, `sandbox_mode="read-only"`, low effort. **Codex runs so far: 1 session, 4 prompts**, and one
  text sent by a refusal, which may have steered the running turn.
  - Works: start, name after the first prompt, model, effort, context and limits shown; an approval allowed (the file was written) and one
    answered with other text (not written, and the text answered as a prompt); model and effort switch; interrupt; end; the past list; a
    resume with the whole history on the switched model. `~/.codex/config.toml` is unchanged (sha256 4dc5bfbb…, copy in `/tmp/aihub-w/`).
  - Fixed: Codex's own words when it can't start were lost ("connection closed"); now the toast and the start list have them. This Codex
    refuses `approval_policy="untrusted"`.
  - Fixed: the 10 s limit on past sessions also held for Claude, whose first read of the user's 7.4 GB takes longer (debug build), so
    the hub listed none of its sessions. The limit is now for the other backends only. There is no test of a slow Claude read.
  - Fixed: a stop the user asked for ended as `closed`, since Codex's events end before its `close` answers; now `exit`.
  - Fixed: after a hub restart a held session's start showed as `starting` for ten minutes, since `Ready` starts waited for the session
    to come back. Such a start is now `lost`. A restart of the hub ends Codex with it in about 1 s, and the session is `hub_stopped`.
  - Fixed: Codex's nine models ran past the start form's edge, so one picked there couldn't be seen. Models too many for the bar are now
    a list to pick from, as the agents are; Claude's stay a bar.
  - The start form's focus held in 8 of 8 openings of one running TUI, so what the coder saw stays undiagnosed
    and only in tests.
  - The fourth prompt, after a resume in a new hub: Codex still knew the word in the file.
  - Seen, left: an interrupted command goes on in Codex and shows as running until it is over (known from stage 1). A client that fetched
    the start options while Codex couldn't start keeps the empty model list until it asks again.
- **Live run, the phone** (Note20, from 06:02; the test hub by `adb reverse tcp:47899`). Read before: `screen_off_timeout` 600000, `zen_mode` 1, no
  `adb reverse`, a hub "narr" of someone else's paired (left alone). **Changed for the run: the app's `POST_NOTIFICATIONS` was
  `granted=false`, flags `USER_SENSITIVE_WHEN_GRANTED|USER_SENSITIVE_WHEN_DENIED`; granted at 06:05, revoked at 06:09 (flags as before).**
  **Codex runs there: 1 session, 2 prompts** (gpt-5.6-luna, low), so 2 sessions and 6 prompts in all, and the text of one refusal.
  - Works: pairing; the start card with Backend chips and Codex's nine models wrapped inside it; start; the header's `Codex · model ·
    effort`; plan limits and context; an approval shown whole on its card, allowed (the command ran), and another refused with
    "Refuse and stop" (nothing written, the turn interrupted); its notification, posted with the app in the background, has the
    full text and no buttons; the effort switch; end; the project page's past list, marked `Codex ·`; one tap there resumes with
    the whole history.
  - Seen, left: the board's "Waiting on you" row cuts the approval's text after two lines; the card has all of it.
  - `adb shell input text` puts spaces after `?` and `.` (the file came out as `three.`): the phone's keyboard, not the app.
  - Put back at 06:09: the hub removed from the app, no `adb reverse`, `screen_off_timeout` and `zen_mode` as read. The app on
    the Note20 is this branch's build.
- **An APK build failed once** (05:5x to 06:01): Gradle rewrote Tauri's `mobile/android/build` in the shared cargo registry while the
  barcode plugin's build script copied it, so `InvalidCommandException.class` was missing. No other build ran. The same command
  passed the second time. Not looked into further.
- **Live run, little-coder, from the TUI** (06:12 to 06:18; `little_coder_permission_mode = "manual"`, a scratch `PI_CODING_AGENT_DIR`, the
  engine's lock held). 1 session, 3 prompts (one of them a refusal's text).
  - Works: its three models in the picker; start; a command's approval allowed (`five.txt` written); a write's question answered with
    other text (nothing written, and the text went on as a prompt); context; end; the past list; a resume with the whole
    history. Its process ends with the hub.
  - Fixed: a TUI left open kept a hub's start options for good, so one restarted with Codex turned on would never have
    offered it. It asks again at each connection; seen live by swapping Codex for little-coder under an open TUI. The
    app already asks each time a machine is picked.
  - Seen once, not explained: the answer field of "Other" had lost the keyboard after `4`, Enter, then `No, reply…` sent in one burst (so
    `N`, `o` and `,` reached the app as keys). Tab gave it back. The same keys on the card alone, without `N` and `o`,
    work. It may be what the coder saw once in tests.
  - Not a fault: after a question closes, the prompt box is in vim's normal mode (`focus_normal`), so text sent at once is commands.
  - Left outside the scratch directory: nothing. The one checkpoint in `~/.little-coder/checkpoints/` was deleted; both tools'
    settings files are unchanged; no `/tmp/.git`, `.codex`, `.agents`.

## Left open

- At deploy: the hub's module needs `codex = "<program>"` and `littleCoder = "<program>"`; the user's `little-coder` wrapper accepts everything
  unless `littleCoderPermissionMode = "manual"`.
- Codex and little-coder sessions end when the hub restarts; they can be resumed. Claude's, in tmux, go on.
- An interrupted Codex command goes on and shows as running until it is over.
- The hub's notify, ask and review tools aren't offered in Codex or little-coder sessions.
- A notification for a question of several lines or over 300 characters has no answer buttons.
- "Refuse and stop" in little-coder drops the prompts queued in that turn without saying so. A compaction there of over 60 s shows as
  refused while it goes on.
- `Roots` gives Codex 5 s to start. A TUI that asked while Codex couldn't start keeps the empty list until it reconnects.
- The hub has no `tracing` subscriber, so the adapters' own logs go nowhere.
- `new_session_id` is in both `backend/claude.rs` and `backend/little_coder.rs`.
- No test of a slow read of Claude's past sessions. The wheel doesn't move a tall question card in the TUI. The lost keyboard above.
