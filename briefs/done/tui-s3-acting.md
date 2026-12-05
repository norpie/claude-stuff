# Brief: `tui` stage 3, acting: answers, prompts, stop, new sessions

Role: worker. Branch: `worktree-tui-s3` from `main`. Files it may touch: `crates/claude-tui/`,
`crates/claude-transcript/` (shared logic the app also uses: no behaviour change for the app without asking
the lead), the root `Cargo.toml` and `Cargo.lock` (including the tuidom pin), `nix/cargo-lock.nix` (tuidom's
hashes), and `docs/code.md`. Not `crates/claude-hub/` or `crates/claude-app/` without asking the lead. Not
`plans/` or `STATUS.md`, which are the lead's.

## The symptom

Stages 1 and 2 (`briefs/done/tui-s1-board.md`, `briefs/done/tui-s2-transcripts.md`) built the board and the
session view, but the TUI can't act yet. At the end of this stage the user can run a multi-agent session start
to finish from the TUI:

- **Inbox and answers.**
  - Open questions from every hub are listed in one place (a count on the board, and an inbox screen or panel).
  - Picking one opens its session's transcript at the question.
  - The question is answered there: single and multi select, and free text ("Other").
  - It's sent with `ClientMsg::Answer`, and an `AnswerResult` failure is shown.
  - A question answered in the terminal or the app closes in the TUI.
  - There are no permission checks: the sessions run in bypass mode (`plans/hub.md` decision 5).
- **Prompts.**
  - A prompt box in the session view sends to the selected conversation, the main one or an agent.
  - It's multi-line, with a key to send and one for a newline.
  - Typing `/` opens a menu of the session's slash commands and skills (`SlashCommandList`), fuzzy filtered.
  - The command's state (queued, running, done, failed) shows as the app shows it (`CommandState`).
  - Images are out of scope.
- **Stop and `/clear`.** Both are reachable by key and from the palette, with a confirmation for `/clear`.
- **New sessions.**
  - Start a session from a folder under a hub's roots: browse folders, make one, and pick model and agent.
  - The project list and its past sessions, to continue one (`Start.resume`).
  - A started session opens when it's ready; a failed start shows why.
- **Small fixes from stage 2.**
  - `k` leaves following the bottom.
  - History asks time out and can be asked again.
  - The TUI refuses to start, with a message, while another `claude-tui` uses the same credentials dir: two
    clients on one device's credentials break each other through token rotation.
- **tuidom pin.**
  - Move the pin to `b1bd033` (pushed). `f9f2e36` makes other threads wait for a signal's update in progress,
    so `update` no longer drops writes.
  - `b1bd033` documents which thread runs effects, and warns on inline flushes off the session's task.
  - Keep the stores' mutex-plus-revision design. Check the warning doesn't fire in the TUI's own use: run with
    its tracing on, and fix any effect that flushes inline off-task.
  - Update `nix/cargo-lock.nix`'s hashes.

## The evidence

- **The protocol:** `crates/claude-hub/src/protocol.rs`.
  - `ClientMsg::Answer` → `AnswerResult`.
  - `ClientMsg::Command` with `Action` (`Prompt`, `Stop`, the others) → `ServerMsg::Command`, with
    `command_id` dedupe.
  - `SlashCommands`/`SlashCommandList`.
  - `Roots`, `Folder`, `CreateFolder`, `Start` → `StartInfo`/`StartStatus`.
  - `Projects`/`ProjectSessions`.
  - `OpenQuestion`, `Question`, `Answers`.
- **The app does all of this already. Read it for the rules, not the look:**
  - `crates/claude-app/src/commands.rs` and `crates/claude-transcript/src/slash.rs` for commands and the
    slash menu.
  - `crates/claude-app/src/starts.rs` and `crates/claude-app/ui/start.js` for starts and projects.
  - `crates/claude-app/ui/transcript.js` for answering a question in its transcript.
  - Where a rule should be shared, move it into `claude-transcript` as stage 2 did, as its own refactor
    commit.
- **`claude-hub watch`** (`crates/claude-hub/src/watch.rs`) sends answers, prompts and starts from a text
  client.
- **Stage 2's code:** `crates/claude-tui/src/{sessions,render,viewport,session_ui,hubs,ui}.rs`.
  - Writes to shared state keep the stage 1 and 2 rule: change under the mutex, drop the guard, then `set`
    the revision.
  - The nextest override is in `.config/nextest.toml`.
- **tuidom:** `~/repos/tuidom`, with `text_input`/`textarea`, `command_palette`, `popup_list`, `fuzzy`,
  `filtered_list`, `modal`, `confirm_dialog` and `file_picker` among its components. The new docs on effect
  threads are in `b1bd033`.

## What was ruled out, and how

Nothing yet.

## What a good answer looks like

- The lint and the full tests from `AGENTS.md` pass over several full runs.
- Headless tests against temp hubs cover:
  - a question shown in the inbox and answered (single, multi and free text), and closed when answered
    elsewhere;
  - a prompt sent to the main conversation and to an agent;
  - the `/` menu filtering and running a command;
  - stop;
  - `/clear` behind its confirmation;
  - a start from a folder reaching ready and opening;
  - a resume;
  - a failed start shown;
  - the credentials-dir guard.
  - A test session can be a fake mod posting to the hub, as the hub's own tests do.
- A real run on jupiter, with a separate device paired into a temp dir and revoked afterwards. Don't use
  `tui@jupiter`, which is the user's. Start a session in a scratch folder (e.g. under `/tmp` if the roots
  allow, else a new folder under `~/repos` named `tui-s3-scratch`, removed after), send it a prompt, have it
  ask a question with `AskUserQuestion`, answer it from the TUI, stop it, and end it. Record what happened in
  the findings.
- The `nix build` of `claude-tui` and `claude-hub` from the branch.
- A short report of what the protocol lacks.

## Steps

Written 14:30 by the worker. Agent id `afbdf19b2616cf84d`, branch `worktree-tui-s3`. The facts behind the
steps are in "Findings". Every headless test waits with a deadline (as `tests/session.rs` `wait_for`, 30 s),
and every test that needs a mod's answer (a held `/mod/ask`, `/mod/poll`) bounds it with a timeout.

1. **Shared rules into `claude-transcript` (a refactor commit, no behaviour change).**
   `crates/claude-app/src/commands.rs` moves whole (with its tests) to `claude_transcript::commands`:
   `Commands`, `waiting_prompts`, `prompt_row_text`, `check_prompt`, `check_text`, `TEXT_MAX`,
   `IMAGES_MAX`, `IMAGE_BYTES_MAX`. From `crates/claude-app/src/starts.rs`, `Want` (with `msg` and
   `answered_by`), `StartState`, `StartView`, `OwnStart` and `Starts` (with their tests) move to
   `claude_transcript::starts`; `Waiting` (tokio `oneshot`) stays in the app. `claude-app` re-exports
   (`pub use claude_transcript::commands;`, its `starts.rs` keeps `Waiting` and `pub use`s the rest) so
   its other files change only `use` lines. Files: `crates/claude-transcript/**`,
   `crates/claude-app/src/{lib,commands,starts,board,hubs}.rs` (only what the move needs),
   `Cargo.lock` if a dependency moves, `docs/code.md` (both crates' entries). Check: the lint; `cargo
   nextest run -p claude-app -p claude-transcript` with the same test count before and after (count
   first); the Android `cargo check -p claude-app --target aarch64-linux-android` as in stage 2 if cheap,
   else say unchecked.
2. **The tuidom pin, a log, the credentials guard, and the stage 2 fixes.**
   - Pin `tuidom`, `tuidom-components`, `tuidom-ui` to `b1bd03361f6949d7ff4c956fd4577b26aa9d9292`;
     `Cargo.lock`; `nix/cargo-lock.nix`'s five hashes from what `nix build .#claude-tui` reports.
   - `CLAUDE_TUI_LOG=<file>`: when set, `main` installs a `tracing-subscriber` fmt subscriber writing
     to that file (no ANSI), level from `CLAUDE_TUI_LOG_LEVEL` else `warn`. `tracing-subscriber` goes in
     `[workspace.dependencies]` with `default-features = false, features = ["fmt", "std"]`.
   - Credentials guard: `hubs::lock_dir(dir) -> anyhow::Result<DirLock>` creates the dir, opens
     `<dir>/.lock` and takes `File::try_lock`; held (the `DirLock` kept alive) for the TUI's run and for
     `pair`. When another holds it, `claude-tui` exits non-zero before drawing anything with
     `another claude-tui is using <dir>: two clients on one device's credentials break each other's
     tokens; pair a second device into another --dir`. `hubs` (list) doesn't lock.
   - `k` leaves following: `Viewport::up` while `Bottom` drops to an anchor at the current top first
     (the title then reads `line N/M`, and new rows no longer move the view).
   - History asks time out: the store records when each ask went out (`ask_older` and the retries from
     `take_asks`, given `now_ms`); `Sessions::expire(now_ms) -> bool` calls `no_answer(ask,
     Some("no_answer"))` on any out for 20 s. A 1 s ticker task, spawned in `ui::root` beside the links
     and aborted in its `on_cleanup`, calls it through `SharedSessions::change`. The older line reads
     `Older history didn't come: move up to ask again`, and a user move at the top (`on_viewport`) asks
     again when `older` is `More` or `Refused { reason: "no_answer" }` (the feed effect still asks only
     on `More`, so a dead hub isn't asked in a loop).
   - Files: `Cargo.toml`, `Cargo.lock`, `nix/cargo-lock.nix`, `crates/claude-tui/{Cargo.toml,src/**,tests/**}`.
     Check: unit tests for `up` leaving `Bottom` and for `expire` (an ask out 19 s stays, 21 s is
     refused, a new `ask_older` after it is allowed); a test that a second `lock_dir` on the same dir
     fails while the first is held and succeeds after it drops; a test running
     `env!("CARGO_BIN_EXE_claude-tui")` with `--dir` on a held dir that exits non-zero with the message
     (with a timeout); the lint; `nix build .#claude-tui`.
3. **The stores for acting** (pure, unit-tested; no UI yet).
   - `Sessions` per session gains `commands: Commands` and `sent: BTreeMap<String, Sent>` (as
     `claude-app`'s `HubBoard`: `sent` kept across a snapshot). It applies `ServerMsg::Command`
     (`commands.apply`) and `ServerMsg::AnswerResult` (`Sent::Accepted` or `Refused { reason }`). On a
     `Welcome` whose `run_id` differs from the hub's last one, `hub_restarted` on every session's
     commands. `items()` passes `sent` in the `Context` and runs `commands.place(&mut items, agent)`.
   - New methods: `answering(hub, session, question_id)` (`Sent::Sending`), `answer_not_sent`;
     `sending_command(hub, session, command_id, action, now)`, `command_not_sent`; `unheard(hub) ->
     Vec<ClientMsg>`; `waiting_prompts(hub, session)`; `inbox() -> Vec<InboxRow>` (every hub's open
     questions, oldest first: hub id, session id, question id, agent id and type (`main` for none),
     project, machine, the first question's header and text, the number of questions, `asked_ms`);
     `question_count()`; `cleared_to(hub, session) -> Option<String>` (the session whose
     `cleared_from` names it); `can_send(hub, session, agent) -> Result<(), &'static str>` (`Machine
     offline` when the hub isn't connected, `Session not connected`, `Session ended`, `Agent ended` for an
     ended agent).
   - `src/requests.rs`, pure: `Requests` per hub over `claude_transcript::starts::Want`: `ask(want,
     now) -> Option<ClientMsg>` (None while the same want waits under 20 s, or was answered under
     `fresh_ms` ago when the caller passes one), `apply(&ServerMsg) -> bool` (the oldest waiting want
     it answers, by `answered_by`), `expire(now)` (waiting over 20 s turns `Failed("no_answer")`),
     `lost()` (a disconnect turns every waiting one `Failed("disconnected")`), and `get(&want) ->
     Option<&Reply>` with `Reply::{Waiting, Answered(ServerMsg), Failed(String)}`. `HubSessions` owns
     a `Requests` and a `claude_transcript::starts::Starts`; `Sessions::apply` feeds both (`Start`
     to `starts.apply`, `Welcome` to `starts.logged_in` whose messages join the asks to send, a
     disconnect to `requests.lost()`), and `expire` covers requests too. `Sessions::ask(hub, want,
     now)`, `request(hub, &want)`, `start(hub, start_id, root, path, model, agent, resume, now) ->
     ClientMsg`, `starts(hub) -> Vec<StartView>`.
   - `hubs::connect` sends what the store hands back after each update (history retries, `unheard`
     commands after `Connected`, starts again after `Welcome`), so `take_asks` becomes
     `take_outgoing(hub) -> Vec<ClientMsg>`. A `Links` handle (`Arc<Vec<Link>>` with `send(hub_id,
     msg) -> bool`) replaces the bare `Arc<Vec<Link>>`.
   - Files: `crates/claude-tui/src/{sessions,requests,hubs,lib,ui,session_ui}.rs` (the last two only for
     the `Links` type). Check: unit tests: a command placed in its conversation and its states
     followed; a note placed in the agent's conversation; `unheard` after a reconnect; a hub restart
     marks unsettled commands lost; `AnswerResult` accepted and refused (`stale`); the inbox over two
     hubs, oldest first, and a closed question leaving it; `cleared_to`; `can_send` cases; `Requests`
     ask/dedupe/answer/expire/lost; starts resent after a `Welcome` of the same run and lost after
     another run's; the lint and `nextest -p claude-tui`.
4. **Inbox and answers.**
   - The board's title adds `N open questions` (in `--warning`) when there are any; `i` on the board
     and the palette's `Inbox` open the inbox screen: one line per open question (machine, project,
     agent type, `header: question` cut to fit, age `3m`), `j`/`k`/`g`/`G`, Enter opens its session on
     the question's conversation with the question item selected and on screen
     (`Viewport::select_id(id)`, which leaves following), Esc back. `Inbox` lists `No open questions`
     when empty.
   - `src/answer.rs`, pure: `answer_of(q, picked, other) -> String` (the app's rule,
     `crates/claude-app/ui/transcript.js` `answerOf`: multi-select joins the picked labels in option
     order and the other text with `, `; single takes the other text else the pick) and `AnswerForm`
     (per question: picked labels, other on/off and text; a cursor over every question's options,
     its `Other` row, and a final `Send` row): `down`/`up`, `toggle()` (single: pick it and turn
     other off; multi: flip it; on `Other`: turn it on, and off for a single question's picks),
     `answers() -> Result<Answers, String>` (`Answer every question` when one is empty).
   - In the transcript, Enter (or `a`) on an open question opens the answer panel at the bottom of the
     transcript pane, the item staying on screen: each question's header, text and `Choose any` for
     multi-select, its options as `( ) label  description` / `(•)` (single) or `[ ]` / `[x]` (multi),
     `Other` with its text after it, and `Send answer`. `j`/`k` move, Space or Enter toggles, Enter on
     `Other` (on) or typing a letter there edits its text in a one-line `TextInput` (Esc or Enter
     leaves it), Enter on `Send answer` sends `ClientMsg::Answer` (store `answering` first; if the link
     can't take it, `answer_not_sent` and an error line). Esc closes the panel and keeps the form per
     question id. The panel shows `Sending…`, the refusal (`Refused · <reason>`, or `Not sent ·
     answered in terminal` for `stale`) and closes itself once the question is no longer open.
     Sending is refused with `can_send`'s reason.
   - `render.rs`: an open question reads `Open: Enter to answer` (warning); settled states as the app
     words them (`Answered`, `Answered in terminal`, `Dismissed`, `Withdrawn`, `Asked`), each
     question's answer as `→ <answer>`, `from <by>`, and the sent line.
   - Help and palette list the new keys. Files: `src/{answer,inbox_ui,ui,session_ui,viewport,render,
     lib}.rs`, `tests/answers.rs`, `tests/common/mod.rs` (a helper that holds a `/mod/ask` in a
     spawned task, as `crates/claude-hub/tests/serve.rs` `ask` does, and returns its reply).
     Check: headless tests against a temp hub: a question asked by a held `/mod/ask` shows in the
     board's count and the inbox; Enter opens it in its transcript; answered single select (the held
     ask returns `{"Which colour?": "Red"}`), multi select (`"A, B"`) and Other text (`"Green"`), each
     closing in the inbox and the transcript; a question settled elsewhere (a second client
     answers through `claude_hub::client`, or the mod posts its `question_done` as answered in the
     terminal) leaves the inbox and closes an open panel; a refused answer (`stale`) shown; unit tests
     for `answer_of` and `AnswerForm`; the lint and the full tests.
5. **Prompts, the `/` menu, stop, `/clear`, end.**
   - The session screen gets a prompt box under the transcript pane (a `TextArea`, 3 rows, framed,
     placeholder `Message the session` / `Queue a prompt` (busy) / `Note to this agent` / the
     `can_send` reason). `i` (or `p`) in the transcript or tree focuses it; Esc leaves it. Enter sends;
     Alt-Enter inserts a newline (and Shift-Enter where the terminal reports it). If tuidom's input
     can't be made to insert a newline at the cursor for a modified Enter, the coder says so in its
     report and uses Ctrl-S to send and Enter for the newline instead. The main conversation sends
     `Action::Prompt` (no images), a running agent `Action::Note`; `check_text` first; the command id
     `tui-<now_ms>-<n>`; the store's `sending_command` first, `command_not_sent` if the link refuses.
     The text is kept as a draft per conversation and cleared once sent. The transcript title shows
     `N queued` from `waiting_prompts`, and commands show through `Item::Command` with their state.
   - The `/` menu: while the box holds `/` and a name with no space, on the main conversation, ask the
     hub for `SlashCommands` (once per session, again after 30 s if it failed or said `unsupported`)
     and show up to 8 matches above the box: `/<name>  <description>  skill|<plugin>`. Ranked by name:
     prefix, then the query at a word start (after `-`, `:` or `_`), then contained, then its letters
     in order; then the description containing the query; ties in the list's order. Up/Down or
     Ctrl-n/Ctrl-p move, Tab completes to `/<name> `, Enter completes too unless the text already is
     the selected `/<name>` (then it sends). Without a list it says `Loading commands…` or `No
     commands (<reason>)`.
   - Stop, `/clear`, end: `s` stops the running turn (`Action::Abort`, only while the main conversation
     is busy, else `Nothing running`); `C` asks `Clear the conversation? The session ends and a new one
     starts. y/n` and on `y` sends the prompt `/clear`; `E` asks `End the session? y/n` and on `y`
     sends `Action::Stop`. The confirmations are `ConfirmDialog` (or a one-line prompt in the status
     area if that fits better). Palette: `Stop the turn`, `Clear the conversation`, `End the session`,
     `Message the session`. After a `/clear`, the head shows `cleared: o opens the new session` once
     `cleared_to` knows it, and `o` opens it.
   - Help and palette updated; key hints on the status bar follow the focus. Files:
     `src/{prompt_ui,slash_menu,session_ui,ui,lib}.rs`, `tests/prompts.rs`, `tests/common/mod.rs` (a
     mod that says hello with `"commands": true`, a held `/mod/poll` returning its commands, and
     `command_result` events). Check: headless tests: a prompt sent to the main conversation reaches
     the mod's poll with its text and shows `Done` after the mod's `command_result`; a note to a running
     agent reaches the poll with its `agent_id`; the `/` menu after a `slash_commands` event filters
     (`/pi` lists `ping` and not `dataviz`), completes and runs `/ping` (the poll gets the prompt
     `/ping`); `s` sends an abort; `C` then `n` sends nothing and `C` then `y` sends `/clear`; `E` then
     `y` sends a stop; a multi-line prompt arrives with its newline; unit tests for the menu's ranking;
     the lint and the full tests.
6. **New sessions and resume.**
   - `n` on the board and the palette's `New session` open the start screen: the hub (when more than
     one is connected, a list to pick), then the root (when more than one), then a folder browser over
     `Folder` listings: `..` and the subfolders with their branch, the current path and its git branch
     on top; `j`/`k`, Enter or `l` goes in, `h` or Backspace goes up, `N` asks a name (one-line input)
     and sends `CreateFolder` (its reason shown when refused, the listing asked again when made),
     `s` opens the start form here. The form: model (the hub's `models`, the default marked, or
     `default`) and agent (`none`, then the folder's `agents` with their source), each a list
     moved with `j`/`k` and switched with Tab; Enter sends `Start` through the store (`start`).
     Below, this TUI's starts on that hub: path, model or `resume`, state (`sending`, `starting`,
     `launched`, `ready`, `failed: <reason>` with the `output` lines muted, `lost`). A start this
     screen sent that turns ready opens its session as soon as the session is on the board (both
     the `ready` and its `SessionUpdated`, either order).
   - `P` on the board and the palette's `Projects` open the project list (`Projects`, per hub when
     more than one: name, path, sessions, live count, last used), Enter lists its past sessions
     (`ProjectSessions`: title, when, `live`); Enter on a live one opens it, on another sends a start
     with `resume`; `n` there opens the start form in that project's folder. Waiting and failed
     requests read `Loading…` and `Couldn't load (<reason>)`, `r` asks again.
   - Files: `src/{start_ui,projects_ui,ui,lib}.rs`, `tests/starts.rs`, `tests/common/mod.rs` (a hub
     started with `serve_with` and a `StartConfig` whose roots hold a scratch folder and whose `tmux`
     is the fake tmux script from `crates/claude-hub/tests/serve.rs`, copied; a short `hello_timeout`).
     Check: headless tests: browse into a folder, make a folder, start there with a model, the hello
     with the start's `session_id` turns it ready and the session opens; a resume from the project
     list (a past transcript under the hub's projects dir, as `serve.rs` `past_session`) sends
     `resume` and opens on its hello; a failed start (no hello within the timeout: `failed: no_hello`
     with its output) shown; the lint and the full tests.
7. **Docs, full runs, the real run** (the worker). `docs/code.md` for the new files; several full
   workspace runs; `nix build .#claude-tui .#claude-hub`; the real run as the brief says, with
   `CLAUDE_TUI_LOG` set and the log checked for the inline-flush warning.

Builder: steps 1-6 write code, so a `coder` builds them one at a time in one worktree; step 7 stays with
the worker.

## Findings

- 14:30 What the code has (read before the steps):
  - `claude-app/src/commands.rs` is pure (no tauri, no tokio), so it moves whole. `starts.rs` is pure
    except `Waiting`, which hands replies over tokio `oneshot`s; the TUI matches replies in its store
    instead (step 3), reusing `Want::answered_by`.
  - The app's "stop" is `Action::Abort` (stop the running turn, behind a confirmation in the app) and
    its "End" is `Action::Stop` (as `/exit`). `/clear` is no action of its own: it's the prompt `/clear`,
    and the hub links the new session to the old by `SessionInfo::cleared_from`.
  - A prompt to an agent is `Action::Note`, taken only while the agent runs.
  - tuidom's `fuzzy` ranking is `pub(crate)`, so the `/` menu ranks on its own (step 5).
  - A key listener runs before the focused input's default and can `prevent_default`; `edits_input()`
    says whether the input will take the key. That's how Enter can send from a multi-line `TextArea`.
  - Starts in tests need the hub's fake tmux (`crates/claude-hub/tests/serve.rs` `FAKE_TMUX`) and
    `serve_with` with a `StartConfig` (`claude_hub::server::start::StartConfig`, public).
  - b1bd033's warning fires only when an effect with no session flushes inline while an app session
    exists, once per process. `claude-tui` has no tracing subscriber yet, so step 2 adds a log file.
- 14:33 Coder started on step 1 (its worktree under `.claude/worktrees/`, reports to this agent).
- Step 1 done by the coder (ef164a2 here, cherry-picked from its a71e08a): `claude_transcript::{commands, starts}`; `Waiting` and its two tests stay in the app; `Want::answered_by` made `pub`. 140 tests in `-p claude-app -p claude-transcript` before and after; lint clean; Android check unchecked (no rust-std for the target in the devshell).
- Step 2 done by the coder: 0bd592e (tuidom pin at b1bd033; the five nix hashes now
  `sha256-qF3arXqQ3d4S7IHx4LpWSfoF2tykg9uMBKmDTCH7MLc=`; the 87 existing tests passed unchanged on the new
  pin), bd478f7 (`k` leaves following; after `k` the view stays anchored even when everything fits, `G`
  follows again), 62a422a (history asks refused as `no_answer` after 20 s, 1 s ticker), 060aa83
  (`hubs::lock_dir` on `<dir>/.lock`, held for `pair` and the TUI run; `tests/lock.rs` incl. the binary
  exiting with the message), f26286b (`CLAUDE_TUI_LOG`, `CLAUDE_TUI_LOG_LEVEL`, `tracing-subscriber`
  fmt+std). 94 claude-tui tests, 848 full workspace, `nix build .#claude-tui` built.
- Step 3 done by the coder (e16aef9): commands, sent answers, inbox, `can_send`, `cleared_to` in
  `Sessions`; `requests.rs`; starts per hub; `take_outgoing`; `Links`. 112 claude-tui tests. Changes
  from the spec: `waiting_prompts` takes the agent; `ask` takes `fresh_ms`; an answer is stamped with
  the latest clock `ask`/`expire` saw. Checked: an `Item::Question`'s id is the question id (the key of
  `open`/`settled`), so the inbox can select it by `question_id`.
- Step 4 done by the coder (17ba15b, docs 193f260): open-question count on the board, inbox screen
  (`i`), answer panel in the transcript (`answer.rs` `answer_of`/`AnswerForm`), settled questions
  worded as the app. 134 claude-tui tests in each of 3 runs, 888 full workspace. Changes from the spec:
  Other's text is edited by the key handler, not a `TextInput` (the root handler skips keys while an
  input has focus); Enter on a multi-select Other flips it. Not covered headless: a `stale` refusal (it
  needs an answer racing the hub's close; the wording is unit-tested) and a second client answering
  (the TUI sees the same `QuestionClosed` as in the mod's `question_done` test). A settled question
  shows only with its call row, so the tests post one first.
- Step 5 done by the coder (ede5a5e): prompt box (`TextArea`; the root handler hands Esc, Enter, Tab,
  Up/Down, Ctrl-n/p to `PromptBox::key` before its `edits_input` return, with `prevent_default`; Enter
  sends, Alt-Enter or Shift-Enter is a newline), drafts per conversation, `/` menu (`slash_menu.rs`),
  `s` abort, `C` `/clear` and `E` end behind a one-line y/n, `o` opens the session a `/clear` made,
  `N queued`. 151 claude-tui tests in each of 3 runs, 905 full workspace. Poll JSON seen in the tests:
  `{"command_id":"tui-…-1","text":"first\nsecond","type":"prompt"}`, a note with `agent_id`, `abort`,
  `stop`, `/ping` and `/clear` as prompts. Notes: tuidom applies a key's default to whatever is focused
  after a root listener, so `i` typed an `i` into the box and Tab walked focus into it until
  `Session::key` called `prevent_default` on every key it handles; `tests/session.rs` `HEIGHT` 30 → 36
  since the box takes 6 rows; a prompt `Done` reads `Started` (the stage 2 wording).
- Step 6 done by the coder (3f9ec92): `start_ui.rs` (`n`: hub, root, folder browser with `N` new
  folder, form with model and agent, this client's starts with their states and output; opens the
  session once its start is `ready` and on the board, either order) and `projects_ui.rs` (`P`: every
  connected hub's projects merged, a machine column with more than one hub; past sessions; Enter resumes
  or opens a live one). 160 claude-tui tests in each of 3 runs, 914 full workspace, `nix build
  .#claude-tui .#claude-hub` built. Not tested: picking among several hubs or roots, an agent in a start,
  the `ready`/`SessionUpdated` order (covered by `StartView::on_board`).
- 15:15 Real run: paired `tui-s3@jupiter` (device `1276732a`) into `/tmp/tui-s3-run/hubs`; to revoke after. Hub roots on jupiter: `~/repos`, so the scratch folder is `~/repos/tui-s3-scratch`.
- 15:16-15:19 **Real run on jupiter** (debug build of 3f9ec92 plus the start-screen fix below, private
  tmux `-L tui-s3`, 160x45, `CLAUDE_TUI_LOG` set):
  - A second `claude-tui --dir /tmp/tui-s3-run/hubs` while the first ran exited 1 with the guard's
    message.
  - `n` → folder browser over `~/repos`; `N` `tui-s3-scratch` made the folder; into it, `s`, model
    `sonnet`, agent `none`, Enter: the session opened in the TUI within 3 s of the start.
  - Prompt from the box (start a general-purpose agent running `date`, then ask with
    `AskUserQuestion`, then write the answer to `answer.txt`): the agent showed in the tree and its
    report in the transcript; the question showed `Open: Enter to answer`; the board read `1 open
    question` and the session `waiting`; the inbox listed it; Enter opened it, Enter opened the panel,
    `Blue` and `Send answer`: `→ Blue`, `Answered · from tui-s3@jupiter`, `Sent`; `answer.txt` held
    `Blue`.
  - The `/` menu with `/con` listed the session's commands and skills (`/context` first).
  - `s` during a long reply: `Stop requested from this terminal`, `Stopped`, the session idle.
  - `C` then `n`: nothing sent.
  - `E` then `y`: `End requested from this terminal`, then `Lost · the session never said what became
    of it`. In its pane, claude showed its exit dialog `Background work is running ... 1. Exit and stop
    tasks` (a background `sleep 90` from an earlier prompt) and waited there. The hub doesn't answer or
    report that dialog, so a client can't end such a session: a protocol gap. I ended it by pressing
    Enter in its pane (`%172`); the TUI then showed the session `ended`.
  - **Fault fixed (start screen):** with a long folder list (`~/repos`), the new folder's name line,
    the note and this client's starts were drawn below the list and off screen, so `N` looked dead.
    `start_ui.rs` `lines()` now returns those lines apart, kept under the list's window.
  - **The inline-flush warning fired** in both runs, once each (`a write off the event task is running
    3 effect(s) with no session inline`), and not in a headless check (`tests/inline_flush.rs`, which
    passes: it never changes screens). Probe: a copy of tuidom at b1bd033 in `/tmp/tui-s3-tuidom` that
    logs each inline effect's scope and creation stack, built into `/tmp/tui-s3-probe-target` with
    `cargo --config 'patch...'` (the branch untouched). It fired on `n` (board → start screen): the
    three effects belong to `ScopeId(4)`, which no longer exists (`alive Some(false)`), and the writer
    is the hub task (`hubs::connect` → `SharedBoard::change` → `Signal::set`); right after, `text
    binding failed: node ... does not exist`. Cause, from tuidom-ui `runtime/scope.rs`
    `dispose_scope`: it removes the scope from `w.scopes` under one lock, then disposes children and
    runs cleanups, and only then removes the scope's nodes under a second lock. A write from another
    thread in that window dirties the old screen's effects, `session_of` finds no scope, and
    `schedule` runs them inline on the hub task. So it's tuidom's (the TUI's effects are all made in
    the app's scope tree), and the effects it runs are a disposed view's. A fix there: remove (or mark
    dead) the scope's nodes in the first lock, or have `schedule` drop dirtied effects whose scope is
    gone instead of running them. The TUI's stores already drop their locks before `set`, so this
    can't deadlock here; it only runs a dead view's bindings on the hub thread.
- **Final checks:** the lint is clean; full `cargo nextest run --workspace --no-fail-fast`: 914/914 three
  times on 3f9ec92, 915/915 twice after the start-screen fix and `tests/inline_flush.rs`. The first
  `nix build .#claude-tui .#claude-hub` failed in `tests/lock.rs`
  `a_second_lock_on_the_same_dir_fails_while_the_first_is_held`: re-locking right after `drop` was
  refused. Nix runs the tests with `cargo test`, threads in one process, and another test there forks
  the binary; until its exec the child shares the lock's open file. The re-lock now waits up to 5 s
  (c.f. the commit); then both packages built, tests included.
- Cleanup: device `tui-s3@jupiter` revoked, `~/repos/tui-s3-scratch` removed, the scratch session's
  leftover hub window closed, the private tmux server and `/tmp/tui-s3-*` removed. The coder's
  worktree is locked by the harness for its agent, so it's left for the lead (its branch is contained
  in this one).
- **What the protocol lacks:**
  - Ending a session (`Action::Stop`) can stop at claude's own exit dialog (background tasks running);
    the hub neither answers nor reports it, so the command ends `lost` and the session stays up. The hub
    could answer it as it answers the trust dialog, or report it as a state with the choices.
  - No way to clear a pending prompt or edit a queued one (not needed yet).
  - Unchanged from stage 2: no permission checks; settled questions without their call row; the
    `unknown_row` crawl; tool images.
- **Open:**
  - The inline-flush warning on screen changes: a tuidom `dispose_scope` race (above), to fix in tuidom.
  - Not covered headless: a `stale` refusal, a second client answering, several hubs or roots in the
    start screen, an agent chosen in a start.
  - Stage 2's 491 → 623 line jump on reopening an agent is still unexplained.
