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

## Findings
