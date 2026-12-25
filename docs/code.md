# Where things are

- `Cargo.toml`: the workspace. Members are every directory under `crates/`; shared dependency versions,
  edition and lints are set here.
- `crates/claude-usage/`: the usage monitor (milestone `usage`), one binary with `snapshot`, `daemon`, `waybar`
  and `mcp`.
  - `src/api.rs`: the usage endpoint client and the token (read-only).
  - `src/jsonl.rs`: incremental, deduplicated reading of Claude Code's JSONL logs into per-minute buckets,
    also per project (`project_of`: the git root of the line's `cwd`, worktrees mapped to their repo).
    `parse_line` and `Seen::absorb`, shared by `Ingester` and `spend::Tally`.
  - `src/spend.rs`: a session's share of the weekly limits with the daemon's rules: `Rates::from_state`
    (weights with factors, each weekly limit's scale and window start, early resets), `Tally` (incremental
    reading of several files with one dedup map, per-file buckets), `Rates::spend`. Fixtures in
    `tests/fixtures/spend/`, tests in `tests/spend.rs`.
  - `src/store.rs`: SQLite with numbered migrations: readings, scoped shares, buckets by host and project,
    ingest state, the shared-dir offsets and outbox; `Store::open_read_only` for readers.
  - `src/shared.rs`: the exchange of buckets and readings with other hosts through a synced dir.
  - `src/daemon.rs`: the poll loop, backoff, `state.json`; `daemon::forecasts` is the one call into the
    predictor, `forecast_from_store` feeds it from a store (the poll, and `view_export --refit`).
    `State.elsewhere` is `weekly_all`'s elsewhere series as rises (`ElsewhereRise`) over the history.
  - `src/predict.rs` and `src/predict/`: calibration, per-model factors, profile, projection, the backtest. The
    scale comes from `fit_blocks` and the usage elsewhere from `elsewhere_levels`, neither from the other. `Weights::list`
    is dollars at list price, `Weights::limits` what limits count (cache reads at a third); `state.json` has the fitted
    `limit_scale` and its `cache_read_weight` beside the list-price `scale` that older readers use.
    `Elsewhere` (the usage the logs don't explain, per reading), `Elsewhere::rises` (each increase with the
    span `added_to` spreads it over), `elsewhere_series`; `limits::LimitForecast.elsewhere`.
    `predict/promo.rs`: `PROMOTIONS`, the spans in which usage counts at a fraction toward the limits (add the next
    one there); `Weights::weigh_at` applies the factor by minute, the profile and intensity use unweighted demand
    (`Usage::demand_between_s`), and `project` applies each step's factor.
    `Params::spread` is one standard deviation a whole window ahead; `deviation` scales it by the square root of
    the time left, for `Forecast.spread` and the upper crossing.
    `Projection.current` is an estimate with a fraction: the API rounds up to whole percents (`shown_range`,
    `backtest::shown_percent`), and `level_at_last` places the last reading inside its percent by the usage since the last step.
  - `src/view.rs`: the usage window's data (`View`): hourly usage per model as percent of `weekly_all`,
    `History.elsewhere` per step (`bin_rises`), the weekly windows with their project and model shares, the
    readings.
  - `src/advice.rs`: `usage_now`'s `advice`: `advise` (`spend`, `normal` or `hold` from `weekly_all`'s forecast, by
    the thresholds in `workflow/LEAD.md`), `active_agents` (transcripts with a response in the last 10 minutes, this
    machine's), `more_agents` (with `spend`, what fits at `AGENT_HOUR` percent an agent-hour).
  - `src/waybar.rs`: the module JSON from `state.json`; `is_stale`, shared with `advice.rs`.
  - `src/mcp.rs`: the MCP server over stdio (`rmcp`): `usage_now`, `usage_history`, `usage_by_model`,
    `usage_by_project`, from `state.json` and the database opened read-only; their default `from` (`window_start`) is
    rounded to the minute.
  - Fixtures in `tests/fixtures/`; `examples/` has the JSONL totals, the backtest, `scoped_replay` (hourly forecasts replayed from a database copy), `view_export` (the window's data as JSON; `--refit` refits a copy of the store first), and `db_backtest` (the predictor against linear on the recorded readings, through `backtest::replay_limits`), `advice_replay` (`cost`: the percent an agent-hour takes, by day, kind and model; `replay`: the advice over a past range).
- `crates/claude-usage-app/`: the usage window (milestone `desktop`), a Tauri 2 app, binary
  `claude-usage-app [--toggle]`, built with plain cargo (`build.rs` runs `tauri-build`; `tauri.conf.json`,
  `capabilities/`, `icons/`).
  - `ui/`: the page, embedded in the binary: `index.html`, `style.css`, `app.js` (draws from `receive()`,
    fed by the `view` command and `view` events), `fonts.css` and `fonts/` (Inter and Source Serif 4, OFL).
    The design study in `design/usage-window/` loads these same files.
    Both weekly meters carry an even-pace mark (`.meter-pace`, `evenPace`) beside the expected-at-reset tick.
    The model chart stacks `History.elsewhere` on top of the models as a hatched band (`--elsewhere`,
    `#hatch-else`), with a legend entry, a strip segment and two hover rows.
    A window too small for the content scrolls (`.window`), without a scrollbar; the chart is at least 120 px high.
  - `src/main.rs`: the window (560 × 750, no decorations, app id `claude-usage`), the `view` command, the
    GTK DPI fallback WebKit needs on Hyprland.
  - `src/data.rs`: `claude_usage::view::load` into the page's payload, or an error the window shows.
  - `src/watch.rs`: reload on a `state.json` rewrite (inotify on the dir, debounced) and every minute.
  - `src/instance.rs`: one instance, through a socket in `$XDG_RUNTIME_DIR`; `--toggle` closes a running one.
- `design/usage-window/`: the design study: `study.css` and `study.js` around the app's `ui/` files, on data
  from `export.sh`.
- `contrib/waybar/`: the waybar module entry (a click toggles the window) and its CSS.
- `contrib/hyprland/`: the window rule for the usage window (float, size, bottom-right above the bar).
- `plugins/hub/`: the mod that reports a session to the local hub (`hooks/register.ts`), listed in
  `.claude-plugin/marketplace.json`; its `tool.call` races `AskUserQuestion`'s dialog against the hub; it runs the poll's commands
  (`$.prompt.submit`, `$.turn.abort`, `$.session.append` to a subagent) and reports `command_result`; it also sends each agent's context and tokens (`$.agent.list()`, swept again at an
  agent's `turn.complete`), the main conversation's context (`$.session.usage()`) and the compaction point
  (exact for the lead; an agent's estimated from the settings' per-model `autoCompactWindow`). Enabled by
  `hub@claude-stuff` in `claude-config/settings.json`, read live from the main checkout. A `set_model` command opens Claude Code's own `/model` picker for the hub to drive and reports from `$.session.model()`; the model goes to the hub on `classic.PostModelSwitch` and `turn.complete`, the effort on `classic.Stop` (unknown after a switch until then). `PHONE_BUILTINS` lists the built-ins a client may run, `NEEDS_ARGUMENT` those refused bare.
  Mod 0.5.0 also sends the session's slash commands (non-built-ins, skills by the usage breakdown, an allow
  list of built-ins) when they change, runs `/name args` prompts through `$.command.run`, and allows `Read` of
  exactly the image paths the hub handed it (a day) in a `tool.check`.
  Mod 0.6.0: an agent's compaction point also takes its definition's `autoCompactWindow` (frontmatter of
  `.claude/agents/<type>.md` from the agent's cwd up to the repo root, then the config dir's).
  Mod 0.7.0: re-sends open turns after a hello; `/clear` reports done at `session.end` and the new session's
  hello carries `cleared_from`; `abortTurn` stops the turn's background Bash with `TaskStop`; `runStop` runs
  `/exit`; the `session.compact` hook sends the summary row and the new context; `TERMINAL_ONLY` hides
  terminal-only commands from the slash list.
  Mod 0.8.0: the `notify` tool (`mcp__hub__notify`), posting to `/mod/notify`. Mod 0.9.0: a tool result's
  `images` (media type and size) in its rows.
  Mod 0.10.0: the `review` tool (`mcp__hub__review`: post, list, close), posting to `/mod/review`. Mod 0.11.0: each agent's
  `cwd` from `$.agent.list()`.
  Mod 0.12.0: the `ask` tool (`mcp__hub__ask`: a question and up to three options, returns at once with an
  `ask-` id), posting to `/mod/question`; unanswered asks (`S.asks`, 20 at most, 24 h) posted again after
  each hello and dropped on their `answer-<id>` command or a settled reply.
  Mod 0.14.0: a thinking block's `summary` (Claude Code's "· summary" line between tool calls), kept only when
  `isNarration` finds "narration" in its signature; other thinking goes without its text.
  Mod 0.15.0: a hub prompt is submitted with `wait: false`, so the host folds it into the running turn after
  the next tool batch (or, when it keeps it out, runs it after the turn); `done` is reported when the submit
  resolves. A plugin's folded prompt, which comes only as a `queued_command` attachment, is sent as a user row
  (`foldedPromptText`). Mod 0.16.0: the `review` tool's post takes `files` (`{ path, label? }` or a bare path; `reviewFiles`).
  Mod 0.18.0: every folded prompt of the main conversation (typed, plugin, a task's notice, another agent's
  message) is sent as that row, and each queued text's `queue` row goes once (`repeatsQueued`, `S.queuedTexts`,
  cleared at the main loop's `turn.start`): the second one, sent as the text leaves the queue, is dropped.
  Mod 0.18.1: the two are matched without a cross-session message's `hop-chain` (`withoutHopChain`), which the second lacks.
  Mod 0.19.0: the orchestrator's `peer` tool (`mcp__hub__peer`: list, send), registered only where `agentType` is
  `orchestrator` (`registerPeerTool`), posting to `/mod/peer`; a command with `from_peer` is submitted without `asUser` and
  runs no slash command; `unframed` takes Claude Code's plugin frame off a peer's message in the rows.
  Mod 0.20.0: the repo root and remote in the hello come from where the session started (`$.session.root()`, in
  `detectPlace`), so a shell `cd` doesn't change its project; `start_dir` sends that folder, which the hub checks for the
  orchestrator's role, and a changed `cwd` sends a new hello at the turn's end (`checkPlace`). The orchestrator's folder is
  in no repo, so the hub (`State::hello`) takes that folder, and not the repo its shell is in, for its `repo_root`.
  A session's queue project is the repo of its start folder, found by the hub (`SessionInfo.project`).
  Mod 0.21.0: refuses a main conversation's agent with `isolation: "worktree"` while the shell is in another repo than
  the session's (`vcs.isolate`, `foreignCopy`), where its copy would be made; whatever it can't tell, it lets through.
  Mod 0.22.0: drops the check-in timer's prompt (`CHECKINS`, `prompt.submit`, `idleCheckin`) when
  `workflow-checkin` prints nothing, or while the usage limit that ended the last turn hasn't reset (read from the
  transcript's last reply, `lastReply`); it lets it through 30 minutes after the last turn and on any doubt.
  Mod 0.23.0: the same for the orchestrator's timer, whose exact prompt goes with `workflow-overview --new`.
- `plugins/self-compact/`: the self-compact mod (`hooks/register.ts`), listed by `.claude-plugin/marketplace.json`: the `compact` tool, the `context` tool (the caller's tokens, window and compaction point; a subagent's from `$.agent.list()`, its point worked out by `agentWindow` from the windows set at the session's start, kept in `$.state`), the `rename` tool (`/rename` at the turn's end, kept over an interruption), and the main session's nudge to compact past `NUDGE_AT` (150k, then every 50k), appended at `turn.complete`. A hooks module must not pass `$` to a nested function or call `$.env.get` with a non-literal name, or Claude Code silently skips it.
  as marketplace `claude-stuff`.
- `crates/claude-hub/`: the session hub (milestone `hub`), binary `claude-hub` with `serve`, `pair`, `clients` and `watch`.
  - Running work: the mod keeps the main conversation's background tasks (`toolRan`, `noteTaskEnds`, `reconcileTasks`) and asks
    `CronList` (`cronSweep`), and sends whole lists as `ModEvent::Tasks` and `Crons`; `SessionInfo.tasks`/`crons` have them
    while the session is connected and not ended (`state.rs` `sync_running`). `claude-transcript/src/running.rs` words a
    cron's schedule, and the TUI draws both in `running_ui.rs`. An agent's compaction point is `agentWindow`, as in self-compact.
  - `crates/hub-protocol` (`src/lib.rs`), re-exported as `claude_hub::protocol`: the wire types (mod side: `Hello`, `EventBatch`, `ModEvent`, `Row`, `AgentInfo`;
    client side: `ServerMsg`, `Event`, `SessionState`), shared with the app. `ContextInfo` (tokens, window,
    compaction point) on `AgentInfo`, `SessionInfo` and `EventBatch.context`; `TokenUsage` per agent;
    `ModEvent::Unknown` keeps a later mod's batches readable. Also `Projects`/`ProjectSessions` (`ProjectList`, `KnownProject`,
    `PastSession`), `Start.resume`/`StartInfo.resume`, `SlashCommands` (`SlashCommandList`, `SlashCommand`,
    `ModEvent::SlashCommands`), `Action::Prompt.images` (`PromptImage`), `ModCommand.images`. `Agent.busy`, `HubInfo.features`,
    `Action::SetModel` (model and effort for this session only), `SessionInfo.effort` and `.controls` (`Controls`: the models and efforts on offer), `Hello.set_model`/`effort`, `ModEvent::Model`, `model_label`, hub feature `set_model`. `Hello`/`SessionInfo` `cleared_from`, `SessionInfo.active_ms` and `Event::Turn.at_ms` (set by `state.rs` `turn` when a turn of the session or an agent starts or ends; the board's order), `ClientMsg::Image` → `ServerMsg::Image(ImageData)`, `Action::Stop`. Notifications: `Notification`, `NotificationKind`,
    `NotificationQuestion`, `Event::Notification`/`NotificationWithdrawn`, `SessionState.notifications`,
    `ClientMsg::Watch`/`Opened`, `ServerMsg::Watching`, `NotifyRequest`/`NotifyReply`. Tool images: `Block::ToolResult.images`
    (`ResultImage`: media type, decoded bytes), `ToolImageRef`, `ClientMsg::ToolImage` answered by
    `ServerMsg::Image` with `ImageData.tool`; feature `tool_image`.
    Backends (hold a session other than Claude's): `StartOptions.backends` (`BackendOptions`: id, name, models, default,
    `agents`; Claude first, empty when it is alone), `Start.backend`/`StartInfo.backend`, `PastSession.backend`,
    `SessionInfo.backend`, `.capabilities` (`Capabilities`: `notes`, `tool_images`, `spend`) and `.limits` (`LimitInfo`).
    The machine's orchestrator (`orchestrator` stage 6): `SessionInfo.role` (`SessionRole::Orchestrator`, unknown roles parse to `Other`), `ClientMsg::StartOrchestrator { start_id }` answered by `ServerMsg::Start` (`failed` with `running` names the running one), hub feature `orchestrator`. The hub side is `server/start.rs` (start in `orchestrator_dir`, default `~/.claude/orchestrator`, one at a time) and `state.rs` (the mark, by folder and `--agent orchestrator`, so it holds across a restart); nix option `orchestratorDir`.
    The review queue: `QueueItem` (`QueueKind`, `QueueProject` with `of(&SessionInfo)` (`SessionInfo.project` when the hub set it, else the hello's folder) and `in_folder` (id by remote, name by folder) and `normalize_remote`,
    `project_name` (the repo's or cwd's folder, a worktree counted as its repo; the app re-exports it),
    `QueueLink`, `QueueAnswer`), `QueueList`, `QueueMark`; `ClientMsg::QueueMark`, `QueueOpened`, `QueueAnswer`;
    `ServerMsg::Queue`, `QueueChanged`, `QueueResult`; `NotificationKind::Review` and `Notification.item_id`;
    the mod's `ReviewRequest`/`ReviewAction`/`ReviewReply`; feature `queue`. Files: `QueueFile` on `QueueItem.files`, `FileRequest` on `ReviewAction::Post.files`, `ClientMsg::QueueFile` (item, index, offset) answered by `ServerMsg::QueueFile(QueueFileChunk)`, `FILE_CHUNK` (1 MiB); feature `queue_files`. `ServerMsg::Snapshot.notifications`: hub-level
    notifications whose session isn't in the snapshot (review ones).
    Git: `AgentInfo.cwd` (the agent's own folder, a worktree's when it has one); `ClientMsg::GitLog`/`GitCommit`/
    `GitStatus`/`GitDiff(GitDiffRef)` answered by `ServerMsg::GitLog(GitLogPage)`, `GitCommit(GitCommitInfo)`,
    `GitStatus(GitStatusInfo)`, `GitDiff(GitDiffText)`; `GitCommit`, `GitRefLabel` (`GitRefKind`), `GitHead`,
    `GitFile`, `GitDiffSource`; feature `git`.
  - `src/state.rs`: sessions, agents, rows (200 per conversation, deduplicated by uuid), the numbered event
    buffer (2000), liveness sweep; no I/O, every call takes `now_ms`. Each session's standing notifications (`notify`, `opened`;
    raised on a question opened and on a main turn end for devices that `prompted` or `watch`; withdrawn on the
    question's close, `opened`, a replacing turn, a cap of 32), `watch`/`watching` per device (saved by the server in `watches.json`; restored as pending until the
    session's hello, dropped if unconfirmed: `restore_watches`, `take_watches_to_save`),
    `snapshot_for(device)` (rows within `SNAPSHOT_ROW_BYTES`, 2 MiB, newest first across every conversation, each
    keeping a suffix of its ring; older ones by `History`). Also each session's open questions and
    the last settled ones (`ask`, `ask_status`, `ask_ended`, `answer`, `AnswerError`); a question is abandoned
    on a dropped ask, a new mod copy's hello, the session's end, or 10 s with no ask. A detached question
    (`question`, the mod's `ask`) is kept through idleness and a new mod copy, closed only by the session's end;
    its answer becomes the prompt command `answer-<id>` (`AnswerError::NoSession` when the session has ended or
    runs no commands). Also each session's
    last 64 commands (`command`, `take_commands`, `take_command_changes`, `recent_commands`, `command_status`); `sweep` refuses
    ones not taken in 30 s and loses ones taken with no word in 60 s. Each session's last slash command list; `live_sessions`. A turn start reopens an agent that had ended (a resume: `ended_ms` and
    `report_status` cleared, status `running`); a note is refused `agent_gone` only for a final status; a
    session's end marks its open agents `ended`. Review notifications in `State.reviews` (hub-wide, cap `REVIEW_NOTIFICATIONS` 32, ids
    `review-<item>-<updates>`, the same across a restart; a session's removal leaves them; the snapshot puts each
    in its poster's session when listed, else hub-level); `review_raise`/`review_withdraw` (a decision's or
    problem's notification, withdrawn on seen, done, answer, close or expiry; `opened` keeps them), `answer_target`
    (the poster if live, else the project's newest live session), `session_info`. `merge_agent` keeps an agent's last `cwd`;
    `git_folder` (the session's or agent's cwd, or `unknown_session`/`unknown_agent`/`no_folder`).
  - The library's `server` feature (default) gates the daemon, `watch` and the binary; without it the library
    is `protocol`, `pairing` and `client`, and builds for Android.
  - `src/pairing.rs`: the pairing payload (`claude-hub://pair?...`), `Pairing::parse`/`to_uri`, `Fingerprint`.
  - `src/client.rs`: the client library: pinned-fingerprint TLS, `race` over addresses, `connect_one` (frames and
    messages up to `MAX_MESSAGE`, 64 MiB), `pair`,
    `Credentials`, and `Client` (token rotation, reconnect, resume; `outbox()` for messages to the hub); `updated_addresses` (the hub's list from
    `Welcome` replaces the saved one); keepalive in `next` (ping after 10 s of silence, dropped after 15 s more).
  - `src/server/mod.rs`: `serve(Config)`: the mod's HTTP router on a Unix socket (`/mod/hello`, `/mod/events`,
    `/mod/poll` held 25 s, `/mod/ask` held up to the same and woken by any closed question, `/mod/question` (a detached question,
    answered at once), `/mod/notify`, `/mod/peer`); `watches.json` in the state dir (`save_watches`, `load_watches`), the client
    listener, sweep and title timers; the address list refreshed every 60 s and sent in `Welcome`;
    `Handle::stop` closes client connections; each session's transcript path from its hellos (kept after
    it ends), `serve_with_projects` (`serve` uses `$CLAUDE_CONFIG_DIR/projects` or `~/.claude/projects`). `/mod/poll` answers at once with pending commands
    (woken by `commands_ready`); command changes go out on their own broadcast (`publish_commands`).
    A hello's project (`started_in`, before the state lock): `git::project` of `start_dir`, else of the folder the
    transcript began in (`backend::claude::start_folder`); `State::hello_in` keeps it over hellos without one.
    `/mod/review` (post, list, close for the calling session's project); `Shared.queue`/`queue_tx`,
    `publish_queue` (`save_queue`, then sends `QueueChanged`; lock order state, then queue); the sweep's `expire_queue` (deletes the dropped items' copies). A post's files are copied on a blocking thread before the locks; a replaced item's copies go after the post; `Shared.queue_files_dir`, swept of unnamed files on start. On start, a
    review notification for every unseen decision and problem in `queue.json`.
  - `src/server/queue.rs`: the review queue store: items by project and the poster's key, `q<n>` ids, the
    user's marks (seen, back, done), the last look, answers, lines new since the last seen, 48 h history of
    cleared items; `queue.json` in the state dir (a corrupt one moved to `queue.json.bad`). `list`, `post`, `close` and the file totals also reach the caller's strays (open items it posted under another project); a post moves one to the project. A device's done mark stays on the item as `tell` until the poster has it (`untold`, `tell_sent`, `told`; close and a new post drop it; an item with one doesn't expire). `files_total_except`, `file_ids_of`, `file_ids`, `expired_file_ids`; `QueueError::QueueFull`.
  - `src/server/tells.rs`: tells posters of done marks: a loop that gathers the untold ones by `answer_target`,
    sends one prompt (`queue-done-<item>-<ms>`) `Config.tell_after` (90 s) after the oldest mark or the hub's
    start, and follows the command until told; a session that refused or lost it is left alone for 5 min. Takes
    state, then queue.
  - `src/server/queue_files.rs`: queue item files: `copy_in` (10 files, 200 MB each, the 1 GB budget; relative paths from the session's cwd; nothing left on a refusal), copies named by 16 hex chars in `<state>/queue-files/` (0700, files 0600), `media_type` by extension, `delete`, `cleanup`, `read_chunk`, `chunk_for`.
  - `src/server/git.rs`: read-only git: `run` (byte cap, 10 s limit, `GIT_OPTIONAL_LOCKS=0`, literal pathspecs,
    config overrides), `top`, `log` (tips: HEAD, local branches and their upstreams; later pages from the first
    page's tips and `skip`), `commit` (files against the first parent or the empty tree), `status` (porcelain
    v2), `diff` (commit, staged, unstaged, untracked after an `ls-files` check; cut at 2000 lines or 512 KB);
    pure parsers `parse_log`, `parse_refs`, `parse_show`, `parse_name_status`, `parse_numstat`,
    `parse_status_v2`, `cut_diff`.
  - `src/server/folders.rs`: folders under the roots: `resolve` (a client's path, each step checked to stay
    under the root), `list` (subfolders with their git state), `create` (one plain name, never over
    anything), `git_state`, `agents` (`.claude/agents/*.md` from the folder up to the root, then the user's).
  - `src/server/backend/`: what runs sessions. `mod.rs`: the `Backend` trait (`choices`, `launch`, `past`, `history`,
    `tool_image`) and `AgentSession` (a held session's calls), `Held` and its `AgentEvent`s; `Options.backends` lists
    those beside Claude. `claude.rs`: Claude Code (the tmux window, the `claude` line, the wait for the hello, its
    transcripts); its commands go through the mod. `codex.rs`: Codex through `agent-codex`, one `codex app-server` for
    every session (config `codex`, `codex_args`). `little_coder.rs`: little-coder through `agent-pi`, one process per session, past
    sessions read from its files (config `little_coder`, `little_coder_permission_mode`). `approval.rs`: a permission request as one question; only an offered
    option's exact label allows anything.
  - `src/server/held.rs`: drives a held session, doing for it what the mod does for Claude's: hello, events, commands,
    questions, its end.
  - `src/server/start.rs`: starting sessions: `StartConfig` (roots, models, tmux, the `claude` line),
    `request` and `run` (session id made by the hub, a window in the hub's tmux session,
    `__ai_claude-hub__` by default, which the user's `tmux-session` picker hides; `claude … && exit` typed into
    the user's shell, so the pane closes when claude ends well and stays after a failure; then waiting for the hello: `ready`, `untrusted` from the trust dialog, or
    `no_hello`), `Starts` (the last 64); answers the trust dialog in its own starts (`auto_trust`: Down,
    look again, Enter only on Yes). Under systemd the tmux server is started in a scope of its own
    (tmux makes panes `PartOf` the server's unit, so stopping the hub would kill them), and each claude is typed behind
    `systemd-run --user --scope -p OOMPolicy=continue` (`Tmux::scope_for` in `backend/claude.rs`), so that a child killed for
    memory doesn't end the session; tried on `true` first, and left out where no scope can be made. The scope is `PartOf` the
    tmux server's unit, as tmux's pane scopes are.
  - `src/server/exit.rs`: an end a client asked for, held at claude's exit dialog ("Background work is
    running"): when the mod takes a `Stop` on `/mod/poll`, `answer` looks at the session's pane (`tmux_pane`,
    the server's socket from its `$TMUX`) every second while the command is `delivered`, and picks "Exit and
    stop tasks" (Up to it, Enter only there; `exit_dialog` reads the cursor). Sessions not in tmux are left be.
  - `src/server/picker.rs`: a client's model or effort switch, driven in Claude Code's `/model` picker, which the
    mod opens: `switch` watches the pane while the command is unsettled and the main turn isn't running, walks
    the rows, sets the effort and presses `s` (this session only). Enter goes only to a closed "More models" row
    and to the confirm's "Yes, switch to" line: on a model row it would save the user's default for new
    sessions. `picker` and `confirm` read the pane, `Terminal` lets tests drive a fake one. Needs the session
    in tmux (else `no_terminal`).
  - `src/server/usage.rs`: the `claude-usage` daemon's figures for clients: `UsageConfig`, `load`
    (`claude_usage::view::load` into JSON, or `no_daemon`/`read_failed`), `run` (watches the dir for
    `state.json`, and its parent while it's missing; debounced, plus a 60 s tick; sends only a changed reading).
  - `src/server/locks.rs`: `workflow-lock`'s and `workflow-land`'s records in `$XDG_RUNTIME_DIR/workflow-locks`
    (`LocksConfig`, `default_dir`; key `locks_dir`) as `ServerMsg::Locks(LocksInfo)`: `LockResource`s (`machine` first,
    then each `need-<x>`) with holders and waiters, and `LandingRun`s (`land.<pid>.run`). Waiters: first the queue's
    tickets (`<base>.<class><12-digit seq>.ticket`, 8 lines, in name order, `--first` class `0` first) with `place`
    from 1 (`first` for class `0`; `ticket_order`), the machine's in the order `lock.sh` will start them (`machine_order`,
    from the tickets, the holders and `machine.state`: quiet and load runs before builds only in a batch or when one is
    due; builds that start at once share a place and get `together`, 6 at most with those running), then, with no place, the `.waiter` and gate/`.first` holders of pids with no ticket (copies of
    `workflow-lock` without the queue) by start; each pid once, none while it holds the lock. The three `LockRun`
    fields are serde-default (older hubs' messages parse); `protocol::ordinal` gives `1st`, `2nd`. A record
    whose pid's start ticks don't match is ignored, never deleted; `since_ms` is line 7, else the file's mtime.
    `session_id` from the nearest ancestor with a `~/.claude/sessions/<pid>.json` whose `sessionId` the hub knows,
    else line 4 as an id or a unique live name. `run`: watched dir (its parent while missing), debounced, 2 s tick,
    sends only a change; after the login's `Usage`. Feature `locks`; off in test hubs unless `Options.locks` is set.
  - `src/server/spend.rs`: every 10 s (`UsageConfig.spend_every`) each session's and agent's spend from its
    transcripts (`Spender`), sent through `State::set_spend` (`spend_targets` lists the files);
    the protocol's `Spend`, `ScopedSpend`, `SpendInfo` (`own`, `total` with everything under it),
    `SessionInfo.spend`, `Agent.spend`; `watch` prints `spend <total>% (own <own>%)`. Figures go out to three
    significant figures (0 means no tokens). An ended session's files are read until `SETTLE` (60 s) after its
    end, and again if it comes back live.
  - `src/server/projects.rs`: known projects and past sessions from the projects folder: `Cache` (per file by
    length and mtime, read incrementally: cwd from the head, first prompt, titles), `list` (sessions grouped by
    a cwd under a root with no hidden part, newest first, with live counts), `sessions` (a project's last 50),
    `check_resume` (a resume names a transcript of that folder, not live).
  - `src/server/images.rs`: a prompt's images: checks (4, png/jpeg/webp/gif, 5 MB), base64, files 0600 in a
    0700 `images` folder beside the mod socket, removed after 24 h. `load` reads a stored image for `ClientMsg::Image`,
    refusing any path outside the session's image folder (`bad_path`).
  - `src/server/clients.rs`: the TLS listener and the per-connection protocol (pair/auth, `Welcome`, resume or
    snapshot (its size logged), revocation, `answer`, `command` and `history` messages after the login (history read on a blocking
    thread, two at a time per connection), recent commands after the catch-up; `Watch`, `Opened`, prompts mark the device,
    notifications filtered per device, `Watching` after the catch-up; `conversation_file` (a session's or agent's transcript, for history and
    tool images), `ToolImage` on a blocking thread); `roots`, `folder`, `create_folder` (blocking threads)
    and `start`, with start changes forwarded to every client; the usage after the catch-up and on each change, and
    `usage` answered. `QueueMark`, `QueueOpened`, `QueueAnswer` (routed as a prompt command `queue-<item>-<ms>`),
    each but `QueueOpened` answered by `QueueResult`; `Queue` after `Watching` in the catch-up and after a lag,
    `QueueChanged` forwarded. The four git messages on blocking threads (`git_read`: the folder from the state, then
    `git::top`).
  - `src/server/admin.rs`: `/admin/pair`, `/admin/clients`, `/admin/revoke`, `/admin/peer` (list, add) on the local socket;
    `src/server/ctl.rs` the CLI side of `pair`, `clients` and `peer` (requests, table, QR text).
  - `src/server/devices.rs`: devices, pairing codes and token rotation; `clients.json`. A device's kind is `client` or
    `peer` (another machine's hub, from `pair --peer`), saved in its own `peers` list so an older hub doesn't take it for a
    client; `clients.rs` sends a peer to `peer_session`, which carries only `Peer` frames.
  - `src/server/peers.rs`: the links with other machines' hubs and the orchestrator messages over them: the dial tasks
    (config `peers`, credentials in `<state>/peers/`), `add`, `list`, `send`, delivery to this machine's orchestrator
    (`State::peer_message`, wrapped by `state::peer_text`), `mod_peer`; time limits in `PeersConfig` (`serve_with_peers`).
  - `src/server/tls.rs`: the hub's certificate, key and id in the state dir.
  - `src/server/addresses.rs`: configured or detected addresses (LAN, then Tailscale).
  - `src/server/config.rs`: `config.toml` (also the start keys, `FileConfig::start_config`, and `auto_trust`, `usage_dir`, `usage_windows`, `locks_dir`), state dir
    defaults, atomic writes. `serve_with(Config, Options)` in `server/mod.rs` takes the start options.
  - `src/history.rs`: `result_images` (a result's images counted, not carried); `tool_image` (a call's image
    from the transcript, read backwards: the result's, or a `SendUserFile` file from disk, sniffed, 10 MB cap).
    `is_narration`: which thinking blocks are summaries (`Block::Thinking.summary`), the mod's check in Rust.
    Rows the mod reads back at its start come without them, and without folded prompts, so
    `complete_backfill` in `server/backend/claude.rs` takes both from the transcript (`folded_after`
    places each prompt after the row it follows).
    Older rows on demand: a transcript line as the row the mod sends (`row_from_line`, the
    mod's `convertAppended` in Rust; a main conversation's `queued_command` attachment is a folded prompt's row), pages read backwards from the end or from a row (`Anchors` keeps where
    pages' rows are, per file), `find_transcript` under the projects folder, `agent_path` for a subagent's
    file. `tests/fixtures/history/` a recorded session's files and its live rows. `typed_command` takes a command record's tags in either order; a
    record row is its typed line alone.
  - `src/title.rs`: the session's name from its transcript's `custom-title`/`ai-title` rows, read incrementally.
  - `src/watch.rs`: the test client: pairs from the payload, keeps its token in a file, resumes on reconnect (SIGUSR1 drops the connection), open questions, `answer <id> <answer>[ || ...]` on stdin (option
    numbers stand for labels), `prompt <session> <text>`, `abort <session>`, `note <session> <agent> <text>`,
    `history <session> [<agent>|main] [<before>|-] [<limit>]`, `roots`, `ls <root> [<path>]`,
    `mkdir <root> <path>|- <name>`, `start <root> <path>|- [<model>|-] [<agent>]`;
    `lines()` formats messages. Also `projects`, `sessions <root> <path>|-`,
    `resume <root> <path>|- <id> [<model>]`, `slash <session>`, `image <session> <file> [<text>]`, `image-get <session> <path>`, `stop <session>`, `watch <session> [off]`, `orchestrator`,
    `opened <session>`, `tool-image <session> <tool_use_id> [<index>] [<agent>]`; it prints notification, withdrawn and standing lines. The
    queue: `queue`, `item`, `item removed`, `queue opened` and result lines; `seen|back|done <item>`,
    `queue-opened`, `decide <item> <text>`, `queue-file <item> <index> <out file>` (`Known::note` returns the next chunk to send; item lines list `file <n>: <name> <size>`). Git: `git-log <session> [<agent>|main] [more]`, `git-commit`, `git-status`,
    `git-diff <session> <agent>|main <oid>|staged|unstaged|untracked <path> [<old_path>]`.
  - `tests/serve.rs`: a hub on a temp socket and port 0, driven over raw HTTP and a WebSocket. `tests/peers.rs`: two such
    hubs as peers, with scripted mods. `tests/held.rs`: the
    held sessions' driver against a scripted backend. `tests/codex.rs`: the Codex backend against a fake app server that
    plays `agent-codex`'s fixtures. `tests/little_coder.rs`: the little-coder backend against a fake pi,
    and a shell script as a process that has to be killed.
- `crates/agent-codex/`: headless Codex sessions (milestone `aihub`; lib, used by the hub's Codex backend), over `codex app-server`'s
  JSON lines on stdio; written against codex-cli 0.174.0. Depends on `hub-protocol` for the row types.
  - `src/wire.rs`: the parts of Codex's messages that are read; an unknown item kind keeps its name (`ItemKind::Unknown`).
  - `src/convert.rs`: items and turns to `Row`s (`item_rows`, `turn_end_rows`, `agent_info`, `context`), pure. Row ids are
    `<turn>/<item>`, `…/result` for a call's result and `<turn>/end` for an interruption or failure, the same live and in history.
    Codex's commands show as `Bash`, file changes as `Write`/`Edit`/`Delete`, subagents as `Agent`.
  - `src/rpc.rs`: the JSON-RPC client: one reader task, which hands lines on in order; `call_then` runs on a reply before the
    next line is read.
  - `src/server.rs`: `AppServer` (`spawn`, `start`, `resume`, `models`, `limits`, `threads`, `history`, `shutdown`), one process
    for all sessions, and `State`: which session a thread's messages go to, a subagent's thread to its parent's session.
  - `src/session.rs`: `Session` (`prompt`, which steers a running turn; `interrupt`, `set_model`, `set_effort`, `compact`,
    `rename`, `answer`, `close`), its `Event`s and `Approval`s.
  - `tests/fixtures/`: two recorded sessions, account data removed. `examples/session.rs` runs a real short session, which
    spends the OpenAI plan.
- `crates/agent-pi/`: headless little-coder sessions (milestone `aihub`; lib, used by the hub's little-coder backend), over `little-coder --mode
  rpc`'s JSON lines; written against its pi 1.10.0. Depends on `hub-protocol` for the row types.
  - `src/wire.rs`: the parts of pi's messages and session entries that are read.
  - `src/convert.rs`: entries to `Row`s (`entry_rows`), tool names and inputs as the clients know them (`tool_use`),
    `slash_commands`; pure. Row ids are the entry's id, with `/result`, `/unrun` or `/end`, the same live and in history.
  - `src/files.rs`: pi's session files: `SessionFiles` (`list`, `find`), `history` along a file's current branch, `tool_image`.
  - `src/rpc.rs`: commands and their responses; one reader task, `call_then` as in `agent-codex`.
  - `src/pi.rs`: `Pi` (`start`, `resume`, `ephemeral`, `models`, `sessions`, `history`, `tool_image`), one process per session.
  - `src/session.rs`: `Session` (`prompt`, `interrupt`, `set_model`, `set_effort`, `compact`, `rename`, `answer`, `history`, `close`)
    and its `Event`s. Rows come from `get_entries` after each message; an outbox of slots keeps them in order with the other
    events. `/clear` gives `Replaced`.
  - `tests/fixtures/`: four recorded connections and two session files. `examples/pi_session.rs` runs a real session on the
    local model (`workflow-lock --need hearth-engine`).
- `crates/claude-app/`: the phone app (milestone `app`), Tauri 2 on Android; on Linux it builds as a desktop
  window of the same page. `icons/icon.png` the source of the icons. `icons/logo.py` writes `logo.svg` (square tile),
  `logo-round.svg` and `logo-mark.svg` (the adaptive foreground); `icons/render.sh` renders `icon.png` and the
  launcher PNGs in `gen/android/.../mipmap-*` from them; the adaptive background is `#C9603A`. `tests/fixtures/resumed-agent.jsonl` the mod's hello and batches from a
    session whose sub-subagent is resumed.
  - `src/lib.rs`: the entry point (`run`, also the desktop binary's); the Tauri commands; the `board`
    (coalesced, 100 ms), `transcript`, `link` and `usage` events; deep links `claude-app://session/<id>[?q=<question>]`, `claude-app://queue[/<hub>/<item>]` and
    `claude-app://home` (a group summary's; `takeLink` in `ui/app.js` opens each over home, so back goes home);
    the barcode-scanner plugin on Android. The `watch` command; each pass of the loop hands the notification
    changes to `notifier::show`.
  - `src/hubs.rs`: the paired hubs: credentials per hub in `<app data>/hubs/<hub id>.json`
    (`CLAUDE_APP_DATA_DIR` overrides the data dir on desktop), one `claude_hub::client::Client` task per hub,
    each hub's status, `reconnect` (on resume and `online`), the `BoardView` sent to the page, the watched
    transcript and its deltas, `answer` and `command` (prompt, abort, note) through the client's outbox, `load_older`
    (`ClientMsg::History`, refused as `no_answer` after 20 s), deltas that keep the items at the end (`tail`); `start_options`, `list_folder`, `create_folder`,
    `start_session`, and `BoardView.starts`; each hub's last usage (`Hubs::usage`, `take_usage_change`). Also `projects`, `project_sessions`, `slash_commands`, resume in
    `start_session`. `HubView.down_since_ms` (the first failure since the last connection); live sessions sort
    before stale ones. The queued notification changes (`take_notification_changes`), `Opened` on
    `open_transcript` and on coming to the foreground with a transcript open (`set_foreground`),
    `answer_choice` (`Choice`: a label or typed text, for a one-question ask; a refused one reposts its
    notification with the reason, `answer_settled`, `tag_of_question`), `repost`, `keep_only_active` (at start:
    posts Android no longer shows are dropped from `Shown`, so they're posted again), `watch` and each hub's
    `watching` (`SessionView.watched`), sent again after a hub restart (new `run_id`). The queue: a `HubQueue` per hub,
    `BoardView.queue`, `queue_mark`, `queue_answer`, `queue_opened` (at most once a minute, cancels the count),
    `settings`/`set_settings`, `quiet_tick`, `set_clock` (tests), `local_minute` (jiff's system zone; on Android
    `persist.sys.timezone` when it reads UTC).
  - `src/notifications.rs`: what the app shows as Android notifications: `Post` (tag `<hub>/<id>`, kind, link,
    `buttons` for one to three options of a single-select question, `reply` when under three), `Change`,
    `Shown` (the shown ones in `<data>/notifications.json`, 200 kept; `apply` per hub message: new, withdrawn,
    session removed, a snapshot's standing set; `looking`, the session on screen, isn't posted and its turn and
    notify ones get `Opened`), `forget_hub`, `repost` (with an error), `keep_only`, `post_of_tag`. Kind `review` with the link
    `claude-app://queue/<hub>/<item>`, the `hold` argument of `Shown::apply`, `count_post` (tag `queue/quiet`). `Shown::apply` also lists
    the snapshot's hub-level notifications; `SessionRemoved` leaves `review` posts.
  - `src/notifier.rs`: the `notifier` plugin (Android: `NotifierPlugin`): posts and cancels (logged as
    `notification post|cancel <tag>`), and its events: foreground, answers (an error reposts). `open_url` (the plugin's `open`:
    http/https in the browser).
  - `src/board.rs`: one hub's sessions and agents from its messages, each session's conversations, open and
    settled questions and this app's answers; the session, agent, inbox and transcript views (project name
    from the hub's `project_name`, `SessionView.agents` the card's list (running agents under their finished ancestors, `agent_tree(true)`); `SessionView.cleared_to` (via `view_of`), `HubView.features`; `SessionView.tree` with every agent, the model and context; an agent
    that reported but waits on a shell counts as running; `SessionView.spend`, `AgentView.spend`; `model_label`, `effort`, `controls` for the model panel); routes `ServerMsg::History` to its conversation, `unknown_row`
    retries (`take_asks`), lost requests on a disconnect, `trim` when a transcript closes. `SessionView.cwd`. `HubBoard::live_projects` (project ids with a live session).
  - `src/locks.rs`: the locks view (milestone `lockview`): `view` keeps the hubs with feature `locks`, by machine,
    each with `reachable`, its resources (`label`: `need-` dropped) and landings; `RunView.long_at_ms` on holders
    only (`LONG_BUILD_MS` 30 min for `build`, else `LONG_MS` 10); waiters' `place`, `place_text` (`ordinal`),
    `first`, `together`. `hubs.rs` keeps each hub's last
    `ServerMsg::Locks` (`Hub.locks`, kept while away), `Hubs::locks`, `take_locks_change`; the `locks` command and
    event in `lib.rs`. `ui/locks.js`: the home line (`#locks-line` under the usage line: per machine what holds
    each resource, `<label> next: <repo>` for each queue's 1st, waiting and landing counts, `long`, `offline`) and
    the sheet `#locks` (holders; waiters under "Waiting, in order" with a place chip and a `first` chip, then those
    with no place under "Not in order (older workflow-lock)"; landings; a session with `session_id` links to its transcript; ages re-rendered every second
    while open); `tests/locks.test.mjs`.
  - `src/starts.rs`: `Waiting` (requests the hub answers to this app alone, handed their replies over tokio
    `oneshot`s); re-exports `claude_transcript::starts` (`Want`, `Starts`, `StartView`).
  - `src/hubs.rs` also has `markdown_html` (Markdown to HTML for the page; raw HTML shown as text, links and images reduced to their text).
  - `slash`, `transcript`, `commands`, `queue`, `usage` and `git` are re-exported from `claude-transcript` (`pub use` in `lib.rs`).
  - `src/dictation.rs`: dictation (milestone `dictation`): the Parakeet TDT 0.6B v2 int8 model (`Model::parakeet`,
    each file's size and SHA-256) downloaded on request into `<data>/dictation/`, resumed from its `.part`
    files, checked, deleted; the state read from disk (`Status`, `available` only on Android) and sent as the
    `dictation` event; the `dictation_*` commands, and `start`/`stop`/`cancel_recording` driving
    `DictationPlugin.kt` (`gen/android/...`: `AudioRecord` at 16 kHz, sherpa-onnx's `OfflineRecognizer`, the
    model loaded while recording and kept 2 minutes). `ui/dictation.js` the shared state and where the text
    goes (`tests/dictation.test.mjs`); the Dictation card in `settings.js` and the composer's mic button in
    `transcript.js`.
  - `ui/running.js`: `Running`, with `state` (the word for an idle lead with work going), `strip` (the header's line) and
    `groups` (the Running and Scheduled cards on the agents screen); `running.css` is its look. `SessionView.tasks` and
    `.crons` (`CronView`) in `board.rs` are empty unless the hub is reachable and the session live.
  - `ui/percent.js`: `fmtPct`, the format of limits, forecasts, projects and models, and `fmtShare`, of a session's or an
    agent's share (`pct` and `share_pct` in `hub-protocol` are the same for the TUI and `watch`). `ui/enter.js`: what Enter does in the composer;
    `gen/android/.../HardwareEnter.kt` notes a physical keyboard's Enter for it.
  - `src/files.rs`: names and folders of queue item files and of images saved from the viewer (`image_data`,
    `image_name`), and the queue files' cache (`<cache>/queue-files/<file id>/`): `prune` (least
    recently used first, down to `QUEUE_CACHE_MAX`, after each fetch and at start), `clear_parts`; `queue_download` drops the
    cached copy of what isn't shown inline.
  - `src/downloads.rs`: `Downloads`, the files being fetched from review items, by hub, item and file (and viewer images,
    `Key::image`, which have no row on the page): `State` (running,
    saving, done, failed), the views for the page (the `downloads` command, the `download` event), and `notice`, which paces
    the notification: first after 700 ms, then every 500 ms times the downloads running, since Android drops an app's updates
    past 5 a second. In `hubs.rs`, `queue_file` reports its bytes through `progress`, and `file_part` asks for a part again
    when the connection is replaced (the app drops it on each return to the foreground), at most `PART_WAIT` (45 s) a part.
    `queue_download` in `lib.rs` fetches, saves and posts the notification; `save_download` opens the installer only with the
    app in front, since Android drops it otherwise. `save_image` saves the viewer's `data:` URL; both commands end in
    `run_download`. The page's side is `downloadNode` (the button or its progress bar) and
    `paintProgress` in `ui/queue.js`, tested in `tests/queue-files.test.mjs`.
  - `src/keepalive.rs`: keeping the hubs connected in the background: the `keepalive` plugin (Android:
    `KeepAlivePlugin`), starting and stopping `HubService` while any hub is paired, reconnecting on a change of
    the default network, and the logcat lines (tag `claude-app`).
  - `src/settings.rs`: `<data>/settings.json`: `Quiet` (on, `HH:MM` start and end, wrapping midnight; default
    on, 23:00–08:00), `Held` (review notifications held in the window with their tags; at its end the one post itself when
    exactly one still stands, else the count post). `Held` is kept
    in `<data>/held.json`; `tick` takes `None` until some hub's queue has arrived (`HubQueue::loaded`).
  - git: the pure parts are `claude_transcript::git` (below). `starts.rs` `Want::GitLog`/`GitCommit`/`GitStatus`/`GitDiff`, matched on what
    the reply echoes; `hubs.rs` `git_log` (the one open log: tips, commits held, lanes, an epoch; `more`
    continues, `reset` when it can't), `git_commit`, `git_status`, `git_diff`, `set_git_page` (tests),
    `git_hub` (connected and feature `git`); the four Tauri commands in `lib.rs`. `Graph` closes up free columns at
    each row's end (the shift drawn as a diagonal in the row's `down` segments). `git_log_moved` (a 1-commit first
    page's tips and HEAD against the open log's; command of the same name); `git.js` `refreshOnReturn` (back on
    a log already shown: status reloaded, the log only when it moved).
  - `ui/`: the static page (the usage window's palette and fonts, copied); `app.js` home (inbox, board,
    machines), pairing (scan on Android, paste everywhere), routes and links, screens by URL hash for Android's
    back; `sessionState` gives `stale` for a session whose hub is unreachable (`since`, `unreachable`);
    from 720 px wide (`wide`, a `matchMedia`) home stays as a side pane beside every other screen except usage
    (`html.wide`, `html.detail`, `html.full`; `--side` in `style.css`, `#empty-mark` in `index.html`);
    `history.state.level`, the entries above home, kept by `route()` and `go()`, and a tap in the side pane
    with a screen open goes back to home first (`fromSide`, `fromSideThen`), so Back from what it opens returns
    home (`start.js`'s own `history.state.depth` is separate); `style.css` puts usage in two columns there
    (`.u-left`/`.u-right`, `display: contents` on phones), fits a phone held sideways (`max-height: 500px`)
    and caps the transcript at 820 px from 1300 px wide;
    `transcript.js` the transcript screen (virtual list, question forms, the composer for prompts
    and notes with images (picker, paste, scaled to 1568 px, JPEG 0.85) and the slash menu, abort with its confirmation, the model and effort panel (also on `/model` or `/effort`, which head the slash menu while the session can switch, `tests/slash.test.mjs`; `modelChange` in `agents.js`; `app.js` draws its button in the header), command items, older pages asked for near the top with the view held
    still as they land; messages from agents, sessions and the lead and agents' reports start folded to one line,
    the rules in `ui/folds.js`, `tests/folds.test.mjs`); `start.js` the new-session screens (`#new` machines, roots with a Projects card, a folder with the model,
    agent, start and new-folder forms; `#new/<hub>/p/<root>/<path>` a project: Continue, past sessions, a live
    one opens its transcript; `#start/<hub>/<id>` a start's steps); `usage.js` the home screen's usage line and the usage screen
    (`#usage`: the desktop window's hero, chart, pace and projects copied from
    `crates/claude-usage-app/ui/app.js`, with the elsewhere band (`windowData`'s `else`, from `history.elsewhere`;
    none when the hub sends none), its legend total, strip segment and readout rows; one tab per account, what each machine sent; `evenPace` and the
    `.meter-pace` mark on the weekly bars and the home line; `Usage.week(hub_id)`, `Usage.onChange`); `agents.js` the agent
    tree (`#agents/<hub>/<session>`: the lead's context against its compaction point, every agent nested with
    state, run time, model, tokens and context), opened from the transcript header; at every level agents list working first, then waiting (`Agents.order`, `rank`: the best state over an agent and
    its descendants), and those whose subtree has finished go under one `N done`
    row at the end, closed by default (`opened` holds the rows opened, keyed `<hub>/<session>` and `<hub>/<session>/<agent id>`; `tests/agents.test.mjs`); `fmtShare`, `plan(s)` (the week's bar with the session's part and the pace tick),
    `halves(s)` (Context and Plan side by side) for the transcript header (`.t-treebtn.spend` in `app.js`)
    and the lead card, each agent row's share (own, with its agents, Fable). `go(hash)` in `app.js` keeps one chain, session → tree → agent (push
    deeper, back to one below, replace across); `transcript.js` speaker tags, and thumbnails (chips on a hub without
    `image`) for `[Image: <path>]` lines; the stop and End confirms; the cleared tag;
    `thumbNode`, `toolImages` (thumbnails under a tool's line, opening the viewer); `viewer.js` the full-screen
    image viewer, `Viewer.open(url, { label, name })` (`#img-view`: pinch, wheel and double-tap zoom 1x to 8x, pan
    kept within the image, a tap closes only at fit, Back/Escape/close button close it as a history step, a
    label and a save button (`<a download>`; on Android, whose WebView ignores it, the `save_image` command)); the bell (`#t-watch`,
    `renderSessionControls`) watches a session for turn-end notifications. Each screen scrolls inside
    its own element, since the WebView draws a scrollbar for page scrolling.
    `queue.js` the review section on home (under the questions), swipe rows (right seen, left to the back),
    `#queue[/open|/history]`, `#item/<hub>/<id>` (lines with the new ones marked, links as `open_url` buttons,
    the answer form, greyed with the start link through `NewSession.startAt`); `app.js`
    takes `claude-app://queue[/<hub>/<item>]`. `settings.js` the settings screen (`#settings`, from the gear in
    the home titlebar): one card per group, now Quiet hours, read and written through `settings` / `set_settings`.
    `start.js` `rootOf` (the longest root holding a folder), `NewSession.canStartIn` and `startIn(hub, folder)`
    (default model, the progress screen replacing the current one); `transcript.js` the End confirm's End + new
    (`#t-end-new`), shown when a root holds the session's folder: it stops, then starts. The home title's
    `.mark` is the logo as inline SVG.
    `git.js` the repo page: `#git/<hub>/<session>[/a/<agent>]` the log (uncommitted card, rows with an SVG of
    the lanes, labels by kind, HEAD a ring, paging near the bottom, pull and button refresh), `#gc/...` a commit
    (labels from the log's row, "merge of" links), `#gd/.../<source>/<oid|->/<path>` a diff (wrap toggle kept
    in `localStorage`, cut band, binary tag); the swipes (left on the transcript's body to the log, right on the
    log back to the chat), `#t-git` in the transcript bar; refusals in words.
  - `tests/fixtures/agents.jsonl`: a recorded supervisor-and-sub session for the speaker tests.
  - `tests/agents.test.mjs`: `agents.js` in a Node `vm` with stub `h` and `$`, run with `node --test
    crates/claude-app/tests/agents.test.mjs` (Node from the system; not part of nextest).
  - Other backends: `board.rs` adds `backend` (id, name), `limits`, `end_why`, `notes` and `tool_images` to the views
    and asks the hub's roots once for the names; `ui/start.js` has the backend chips. `tests/backends.test.mjs`.
  - `tests/hubs.rs`: the app's hub side against a real hub on loopback; `tests/fixtures/session.jsonl` a
    recorded session's events for the transcript tests; also browsing, a folder and a start against a hub with
    a stand-in tmux.
  - `gen/android/`: Tauri's Android project, committed. Changed from the template: `MainActivity.kt` (insets, Back on
    every activity through Wry's `handleBackNavigation`, `setNeedInitialFocus(false)` so the WebView leaves the focus alone,
    and requesting `ACCESS_LOCAL_NETWORK`, without which Android 17 blocks LAN connections), themes, icons,
    `gradle.properties`, the manifest's permissions, ML Kit keep rules in `app/proguard-rules.pro` (R8 broke
    the scanner). `capabilities/android.json` grants the scanner on Android only. `Notices.kt` (channels
    `questions`, `turns`, `notify`; drawing; `restate` of a shown one through `recoverBuilder`; a group per kind, `claude.<channel>`, with a summary,
    id 3 and tag `group/<kind>`, from two children until none, counted from `activeNotifications` corrected by
    the last 5 s of posts and cancels, since Android cancels a group's children with its summary; `activeTags`),
    `NotifierPlugin.kt` (`active`: the shown tags), `NotifierPlugin.open` (a URL in the browser), channel `review` in `Notices.kt`, `AnswerReceiver.kt` (a button or reply: "Sending…", then to Rust; with no Rust side in
    the process, "Open the app to answer"); `MainActivity` asks `POST_NOTIFICATIONS` once; the manifest's
    permission and receivers. `Notices.download` posts id 4 on the silent channel `downloads`, tag `download/<hub>/<item>/<file>`;
    progress has a 60 s timeout, so Android removes it if the process dies, and `DownloadDismissedReceiver` keeps a swiped one
    away until its end.
- `crates/claude-transcript/`: what a client shows of a session, shared by `claude-app` and `claude-tui` (lib; depends on `claude-hub` without its `server` feature). `CommandState` (in `src/lib.rs`, with `From<CommandStatus>`), and the modules moved out of `claude-app` unchanged:
  - `src/orchestrator.rs`: the machine's orchestrator row (`orchestrator` stage 7): which session is the running orchestrator of a hub, and whether a hub offers one; `starts.rs` sends `ClientMsg::StartOrchestrator`. The app pins it in `ui/board.js` (`start_orchestrator` command in `src/lib.rs`, `src/hubs.rs`), the TUI in `src/board.rs` and `side_ui.rs`, both kept out of the ordinary list and counts and asking before a start.
  - `src/commands.rs`: each session's commands (this app's from sending, every client's from
    `ServerMsg::Command`), their place among a conversation's items, the resend of unacknowledged ones after a
    reconnect. `check_prompt` (image limits), `check_text`, `prompt_row_text`, `waiting_prompts`. `place` also
    marks a `Slash` row; `Item::Command.slash` is the event text of a prompt that is a command line.
  - `src/backends.rs`: what a client says and offers for a session by its backend: `other` (not Claude), `name`,
    `offer` (what a start may ask), `limits_line`, the reasons in words, `reword` of refused commands.
  - `src/starts.rs`: `Want` (a request whose reply goes to this client alone: `answered_by` its reply, `msg`),
    `Starts` (own starts on one hub, sent again on a login to the same hub run, `lost` after a restart),
    `StartView` (with `on_board`), `StartState`.
  - `src/slash.rs`: typed command lines (`parse`, `line`) and their event text (`describe`: the `/` menu's
    built-ins, "Ran /<name>" otherwise). Only the main conversation turns a typed `/word` into an event.
  - `src/queue.rs`: the review queue merged across hubs: `HubQueue` (each hub's items from `Queue` and
    `QueueChanged`, a client's marks and answers in flight, the hub's refusals), `view` into `QueueView`
    (`unseen` by `order_ms`, `open` actions, 48 h `history`; one project name per `project.id`; `can_answer`
    from the live projects the caller passes).
  - `src/usage.rs`: plan usage from the hubs: `Reading` (a hub's last `UsageInfo`, its `fetched_at` and weekly
    reset read out), `choose` (the freshest reading per account, accounts told apart by the weekly reset time;
    each hub's role: shown, older, ended, unavailable, unheard) into `UsageView`.
  - `src/git.rs`: the git view's pure parts: `Graph` (lanes carried across pages; a first parent awaited
    further right is pulled into the node's column; free columns closed up at each row's end, the shift drawn
    as a diagonal in the row's `down` segments), `GraphRow`, `Seg`; `parse_diff` into `DiffLine`s;
    `GitLogView`, `GitDiffView`.
  - `src/order.rs`: the board's order, shared by the TUI and the app (`by_activity`: running first, then by
    last activity, newest first; each project's sessions together, projects by their first).
  - `src/transcript.rs`: rows per conversation and the page's transcript items (tool pairing, agent reports,
    summaries between calls (`Item::Summary`), questions, markdown to HTML); what lies before a conversation's first kept row (`Older`), the request
    for the next older page (`ask_older`, skipping rows no transcript has), the merge of a page by uuid
    (`apply_page`); a session with no file yet (`unknown_session`) is at its start. `Speaker` and `from` on `Item::Prompt`/`Item::Report`: a subagent's
    prompts are its supervisor's; messages between agents are prompts from their sender, shown once; a `<cross-session-message>` is a card from the sending session (`from-name`, else `session <pid>`), its queued and delivered copies shown once, where it was delivered; an outgoing SendMessage reads `SendMessage → <who> · <summary>`, its result as the `message` in its JSON (`send_message_result`); a
    sub-subagent's notice copied into the main queue is left out. `Item::Tool.images` (`ToolImage`: index, label), fetched with the
    `tool_image` command (`hubs.rs`, `starts.rs` `Want::ToolImage`). `Item::Slash`: a command row or a typed
    `/name args` line in the main conversation, with `via` once a sent command marks it. Each delivered
    copy pairs with the oldest queue row of its text still waiting (`delivered_copy_of`), so a real repeat shows:
    a typed prompt stays at its queue row, a message's card moves to the delivered copy; a `<task-notification>`
    repeat is always dropped.
- `crates/claude-tui/`: the terminal client (milestone `tui`), binary `claude-tui [--dir <hubs dir>]` with
  `pair '<payload>' [--name]` and `hubs`; with no subcommand, the session screen (three columns). Built on tuidom, from
  crates.io.
  - `src/board.rs`: every paired hub's sessions folded from `client::Update`s (`Board::apply`), and the rows
    the screen shows (`rows`: sessions not ended, with state and running agents; `ended_count`), `groups`
    (`Group`s: the rows by project, in `order::by_activity`'s order), `hub_count`, `SessionRow::label`. `State::Agents`
    is a session whose own turn is idle while one of its agents runs; `machine_tags` gives each hub a one- or
    two-letter tag in its own colour, shown on rows and hub lines once there are two hubs.
  - `src/side_ui.rs`: the session screen's left column (`Side`, 30 cells, `LEFT`): the title, the counts (one
    `FactLine` per thing that needs the user) and the hubs, then the session list grouped by project (a `List`:
    tuidom's `Tree` has no bold label, no tone for its spinner and no coloured span after the label, which
    the open session, `Mark::AgentSpinner` and the machine tag need; `entries` gives a `▾ claude  3` heading per project, folded by Enter or a click,
    and a row per session; `Mark`: a braille `Spinner` for a running turn (`Mark::AgentSpinner`, grey, when only its agents run), a `●` in a theme colour, `○` for stale,
    away or ended; the machine muted when more than one hub is paired; the open session bold; the selection is
    kept on an entry's key, which Enter and a click open by, and follows a session opened from elsewhere). Under the list, pinned to the bottom,
    the usage bars (`bars_of`: the label in 5 cells, a `ProgressBar` toned by level, the percent; one row per
    limit) and the review teaser (`teaser_of`: `To review` with the unseen count, the first unseen item, `+N
    more`, or `nothing waiting · N open`; a click opens the item (`Queue::show_item`) or the queue, through a
    `Click` signal an effect acts on), then the `Locks` line (`locks_ui::summary` over `Sessions::locks_view`, in
    `--warning` when a hold is long; a click opens the locks view). `empty_text`: the middle's words with no session open.
  - `src/agents_ui.rs`: pure; the right column's agents tree: `nodes` turns the session's `TreeRow`s into `TreeNode`s
    (`main` the root, the live agents nested under their nearest live parent; each level lists working agents, then
    waiting ones, by the best state over an agent and its descendants, then one `N done` node holding the finished
    ones: id `done` under main, `done/<agent id>` under an agent, `is_done` tells them) with each node's `TreeMark`
    (a `Spinner` for a running turn, else a `●`: warning for a session waiting on the user, accent for main with
    live agents and for an agent with a live child, green or red for a done or failed agent, muted otherwise;
    ended agents' labels muted). `opening` lists the nodes that open on their own the first time they show.
  - `src/main.rs`: `lock_dir` (see `hubs.rs`) is held for the TUI's run and for `pair`; `hubs` doesn't lock.
    `CLAUDE_TUI_LOG=<file>` installs a `tracing-subscriber` writing there (no ANSI), at the level of
    `CLAUDE_TUI_LOG_LEVEL` (default `warn`): the screen is the terminal's, so tracing can't go to stderr.
  - `src/hubs.rs`: credentials, one file per hub in `~/.local/share/claude-tui/hubs/<hub id>.json`; `pair`,
    `load_all`, `connect` (a task per hub writing into the board signal and `SharedSessions`, and sending
    `Sessions::take_outgoing` after each update; `Link::reconnect`). `Links`: the running connections behind a
    mutex, `send(hub_id, msg) -> bool`, `add` (replacing and aborting a hub's old link), `remove`, `hub_ids`,
    `reconnect`, `reconnect_all`, `abort_all`. `lock_dir(dir) -> DirLock`: `<dir>/.lock` held with `File::try_lock`, so two
    clients never share a device's credentials (a second one exits with `another claude-tui is using <dir>`).
    `SharedSessions`: the sessions store behind a mutex plus a revision signal `set` after each change (no
    copy of the store per write).
  - `src/sessions.rs`: every hub's sessions with agents, conversations (`claude_transcript::Conversation`), open
    and settled questions, this client's commands and sent answers, folded from `Update`s; `tree`, `items`
    (with commands placed and `sent` passed in), `older`, `head`, `ask_older` and `take_outgoing(hub, now_ms)`
    (history retries, unheard commands after `Connected`, starts again after a same-run `Welcome`);
    `expire(now_ms)` gives up asks and requests out for 20 s; `Disconnected` frees pending asks. Acting:
    `answering`/`answer_not_sent`, `sending_command`/`command_not_sent`, `can_send`, `waiting_prompts`,
    `inbox` (`InboxRow`, oldest first), `question_count`, `open_question`, `sent`, `cleared_to`, `ask`/`request`
    (id-less requests through `Requests`), `start`/`starts`. Per hub also its machine, features and device id
    (from `Welcome`/`Snapshot`), the review queue (`claude_transcript::queue::HubQueue`), the standing
    notifications (`notices::Notices`), the last usage `Reading`, the last `LocksInfo` and the watched sessions: `queue_view` (each
    item's project named by `board::project_name` over its path, as the board and notifications name it),
    `queue_mark`/`queue_answer` (mark pending, return the message to send), `notices` (`NoticeRow`, only those for
    this device), `usage_view`, `locks_view` (`MachineLocks` per machine, hubs naming one machine merged, the newer
    info kept), `spend_rows` (`SpendRow`, by total share), `figures` (a conversation's context and
    spend for the sidebar), `watched`, `features`, `forget_hub`. `look` names the session on screen: a non-question
    notification for it sends `Opened`, as the app does.
  - `src/requests.rs`: pure; `Requests` per hub over `claude_transcript::starts::Want`: `ask` (deduped while
    waiting, optionally while fresh), `apply` (by `Want::answered_by`), `expire`, `lost`, `get` ->
    `Reply::{Waiting, Answered, Failed}`.
  - `src/nav.rs`: focus helpers over tuidom's components: `within`, `focus_in`, `focus_wrapped` (focus the
    component under a wrapper box). Vim keys on lists, tables and trees come from `ui::vim_list_keys`, a
    `ListKeys` context the root provides. A list, table or field that should have the keys as it mounts takes
    tuidom's `autofocus`; a wrapper with its own `NodeRef` is for one focused later or read from outside (a ref
    shared by two `match` arms loses the new arm's node). `steady` is a condition for an `if` or `match` whose
    content can hold the focus.
  - `src/toasts.rs`: `Toasts` (`fail`, `info`), filled by `ToastsFill` under the root's `Toaster`; only for what
    happened elsewhere (a start that failed later, a made folder, nothing running). A failure of the action
    just taken shows next to it: the prompt box's `error`, the `New folder` input's `error`, the answer
    modal's label.
  - `src/answer.rs`: pure; `answer_of` (the app's rule for one question's answer) and `AnswerForm` (each
    question's picks, `Other` and its text: `pick_one`, `set_picked`, `set_other_on`, `set_other_text`,
    `answers`), written by the answer modal's fields.
  - `src/inbox_ui.rs`: the inbox screen (`Inbox`: a `Table` of open questions across hubs, `columns`,
    `cell_text`; Enter opens it in its transcript through `Session::show_question`), `age_text`,
    `questions_text` (the board title's count).
  - `src/model_menu.rs`: pure; the model and effort menu (`m`, palette `Model and effort`, or `/model`, `/effort` in the box): `change` (what a pick sends), `model_rows`, `effort_rows`; `session_ui.rs` `open_models` and `ui.rs`'s two `CommandPalette`s show them.
  - `src/slash_menu.rs`: pure; the `/` menu: `query_of` (the text after `/` while it has no space),
    `with_pickers` (`/model` and `/effort` first, while the session can switch) and `items_for(commands)` (each command as a `MenuItem`, `/name` with the first line of its description and its
    origin as the hint). `Suggestions` (`SuggestionHints::Descriptions`, `max_width` the box's width, `menu_keys` in
    `session_ui.rs`: Up/Ctrl-p, Down/Ctrl-n, Enter/Tab, Esc) ranks them by label and description and cuts them.
  - `src/footer.rs`: pure, measured in cells (`unicode-width`, as tuidom lays text out); `fit_ranked(facts, ranks,
    room)`: a fact line fitted by rank, the worst cut or left out first (the session sidebar's); `with_priority`
    (a footer's hints, best ranked first, as the `priority` of each `KeyHint`) and `first_fact_width` (the footer's
    `left_min`). The footer itself is tuidom's `StatusBar`, which hides the lowest-priority hints whole and cuts the left.
  - `src/prompt_ui.rs`: `PromptBox`: the box's text, a draft per hub, session and agent (`switch`), `send_text`
    (a prompt, or a note on an agent) and `act` (any action: `sending_command`, `Links::send`, `command_not_sent`;
    ids `tui-<ms>-<n>`; a send that can't go sets `error`, shown as the `TextArea`'s error until the next edit),
    `ensure_commands` (asks the hub for the slash list once, again after 30 s on a failure or `unsupported`),
    `menu`/`Menu` (the session's commands for `session_ui.rs`'s `Suggestions` under the box, or why there are
    none, shown in the box's footer; `dismissed` keeps it closed after Esc until the text changes), and `key`
    (Esc leaves the box, keeping the draft). `has_focus` is the focused node under the box's wrapper.
  - `src/start_ui.rs`: the start screen (`Starter`; `n` on the board, palette `New session`): `Stage` hub and
    root (a `List` each), the folders (a `FilePicker` in `PickMode::Folder` over `HubFolders`, a `FileSource`
    that asks the hub for `Want::Folder` once per listing and reads the store until a reply or 21 s; entries
    carrying their branch as `detail`; `relative` turns a picked path into the hub's; `l`/`h` open and close
    through a `ListKeys` context; the picker has `selected`, `keep_root` and a `FilePickerRef` that `r` and a
    made folder use to re-read one folder), `N` (a `New folder` `Modal` making beside the selected folder, in
    its parent (the root for a top-level row), and titled with where; the new folder is selected; its refusal as the input's `error`), `s` (the form for the
    selected folder), the form (a
    `SegmentedControl` for the model, a `Combobox` for the agent, a `Start` button; Ctrl-s starts from any of
    them) and this client's starts under it (`state_text`). `drive` is an effect that asks for the roots once,
    picks a lone root, toasts a made folder or a failed start and opens the session of a watched start once it
    is `ready` and `on_board` (either order). `send_start` is shared with the project list; `begin_at` opens it
    in a folder.
  - `src/projects_ui.rs`: the project list (`Projects`; `P`, palette `Projects`): every connected hub's known
    projects in one `Table` (`project_columns`, `project_cells`; machine column when more than one hub), Enter
    lists the past sessions in another (`past_columns`, `past_cells`; `live` opens, another resumes through
    `Starter::send_start`), `n` opens the start form in that folder.
  - `src/notices.rs`: pure; `Notices`, one hub's standing notifications, oldest first: `snapshot` (each session's
    and the top-level list), `add`, `withdraw`, `session_removed` (keeps review ones, whose item outlives the
    session).
  - `src/queue_ui.rs`: the review queue (`Queue`; `R`, palette `Review queue`): `Tabs` Unseen/Open/History over one
    `Table` (kind, project, title, machine, age; the row toned by kind, since cells are plain text), the item
    `Modal` (`s` seen, `b` back, `d` done, `a` answer: a `RadioGroup` of the options plus `Other`, Ctrl-s sends;
    `why` gives the hub's refusals in words), `show_item(hub, item)`; `QueueOpened` on show at most once a minute
    to hubs with `queue`. `review_text` is the counts' `N to review`; `kind_word` and `kind_tone` word the left
    column's teaser. The open item has a `Part::File(i)` row per file (`file n: name · size`, label, the
    download's `FileState` at the end; `build_rows_with` takes the states); Enter on it, `f` or `1`-`9` start
    `Queue::start_download`, and an effect (`drive_downloads`) follows each reply to the next chunk, then opens
    the saved file with `open_url`.
  - `src/downloads.rs`: a queue file saved by chunks: `Download` (`want`, `take(&QueueFileChunk) -> Step`:
    `Next`, `Done`, `Failed`; checks file id, offset and size, appends to `<target>.part`, renames at the end),
    `download_dir` (`CLAUDE_TUI_DOWNLOADS`, `$XDG_DOWNLOAD_DIR`, `~/Downloads`), `safe_name`, `unique_path`
    (`name (1).ext`), `tilde`.
  - `src/notices_ui.rs`: the notifications (`NoticesScreen`; `N`, palette `Notifications`): a `Table` newest first;
    Enter on a question opens its answer modal (`Session::answer_question`), turn and notify open the session,
    review opens the queue item.
  - `src/git_ui.rs`: the git view (`GitScreen`; `L` in a session, palette `Git log and changes`) of the session's
    or the shown agent's folder: `Tabs` Log/Changes, a commit, a file's diff; Esc one level back, `r` reload. The
    log is a `Table` with `lane_text` (one row of glyphs a commit from `GraphRow`; a commit's line into the
    lane on its left is a `╱`) drawn through `cell_spans` (`lane_spans`: each lane in a theme colour by its
    lane number; `subject_spans`: ref labels, the current branch in `--primary`), paged (`PAGE`, 200; the next
    page when the view comes within `REACH` rows of the end, `on_reach_end`); the free-text columns of every
    table `grow()`; the diff is a
    `CodeView` without numbers whose spans carry the old and new numbers (`diff_spans`). Requests through
    `Want::Git*`; refusals in words (`reason_text`).
  - `src/usage_text.rs`: pure; the usage view's words after the app's `usage.js`: `account` (each limit's line and
    forecast from `state.snapshot.limits` and `state.forecasts[<kind>[:<model>]]`), `role_text`, `since`/`until`,
    `share_text`, `fable`, `kilo` (`1M`, `1.5M`), `context_lines` and `plan_lines` (the sidebar's Context and Plan,
    two rows each: `142k of 317k · 45%` over `1M window` with an auto-compact point; `x% own` and `y% with agents`
    with agents), `LimitText::short` (`5h`, `Week`, the model's name) for the left column's bars.
  - `src/usage_ui.rs`: the usage screen (`UsageScreen`; `U`, palette `Usage`) in a `Scrollable`: per account each
    limit's `ProgressBar` and words, the hubs' roles, a `Table` of sessions by share.
  - `src/locks_ui.rs`: the locks and landings view (`LocksScreen`; `K`, palette `Locks and landings`): a `List` of
    `Line`s from `lines` (per machine its resources with holders then waiters, `1st`, `2nd`... by `place` or
    `queued` without one, `queue_note` on the resource line, free ones folded into one line, then its landings);
    Enter or a click on a row with a session link opens it. Pure helpers: `limit_ms`/`long` (10 min, 30 for
    `--build`, as `workflow-checkin`), `command_text` (lock options dropped, `--first` kept for a waiter), `held_text`, `summary`
    (the side line), `facts` (the header), `run_cells`/`landing_cells`. Durations follow the root's `clock` signal,
    set each second by `ui::root_paged`'s ticker, which only its readers (this view and the side line) follow.
  - `src/hubs_ui.rs`: the hubs screen (`HubsScreen`; `H`, palette `Hubs`): a `Table` (machine, status, addresses,
    device id; `columns(width)`, the status taking the room left); `p` pairs (default name
    `hubs::default_device_name(dir)`: `tui@<host>`, or `tui@<host>:<folder>` outside the default dir) from a code in a `Modal` (`hubs::pair`, `connect`, `Links::add`), `x` removes behind a
    `ConfirmDialog` (link stopped, credentials file deleted, `Board::remove_hub`, `Sessions::forget_hub`; the hub
    keeps the device until revoked), `r` reconnects. A pairing outlives its dialog: how it ended (`Ended`) reaches that
    dialog only while it is open, else a failure is a toast; another may run beside it.
  - `src/render.rs`: pure; rows coloured by kind (tool calls `--chart-2`, agent tags and cards `--chart-5`,
    background notices `--chart-3`, the lead's replies plain); an `Item` as styled lines at a width (`item_lines(item, width, expanded, tz)`, every
    row the transcript pane draws, no blank line before or after): a prompt (or a prompt or note from elsewhere) is a
    `--card` box with a fill row above and below and its text `INDENT` (1) cell in, in line with the prompt box's
    text; everything else is indented that much. A message from an agent is a card headed `type · description  time`,
    closed (`expanded` false) to that header row alone, as a session's and the lead's are; a report and an
    agent row are closed to their summary line. `run_lines` is a run of tool calls' header
    (`▸ 14 tool calls · Bash ×11 · Write ×2`, `▾` open, a `◌` for the spinner after the marker while a call of a closed
    run runs) and `call_lines` a call inside an open run, two cells further in. Replies and reports are tuidom's
    `markdown_lines`; tool input and output are `code_lines`. Wrapping breaks long words and counts wide glyphs.
    Colours are theme variables.
  - `src/transcript_pane.rs`: pure; one conversation's items for the transcript pane (`Pane`): lines per entry
    at the width less the 2-cell `GUTTER` (reused while item, kind, width and expanded flag are equal; `version`
    bumped when rebuilt), each entry's first row with a blank row between entries, `rows()` (`Row`: id,
    version, lines, `spin_at`: the cell of a running call's glyph, drawn as a `Spinner`) for the view, the
    selection and expansion. Two or more consecutive tool calls are one entry, id `run:<first call's id>`
    (`Kind::Run`), with its calls after it as `Kind::Call` entries while open; the last run is open until the user
    closes it or an item follows, the user's choice is kept by id, and a selected call whose run closes moves the
    selection to the run. The scroll offset itself is tuidom's: the key
    moves take `(offset, height)` and return the offset to scroll to (`down`/`up` by item, a row at a time
    through an item taller than the view; `first`/`last`, `half_down`/`half_up`, `select_id`, `select_item`
    (no scrolling, for clicks), `reveal_selected`); `toggle` (a run, a call, a card, a report), `wants_older`,
    `max_offset`, `total_lines`; `anchor_at(offset) -> Anchor` (item id, rows into it) and `offset_of(&Anchor)` for
    keeping the place when rows change above.
  - `src/ui.rs`: the screen, inside a `Toaster`, laid out as tuidom's look-and-feel guide's app shell
    (`main_column`: padding `1 2 0 2`, a row between groups; `centered` empty panes). The session screen is home:
    there is no board screen, and other screens (`Screens`) cover it; `Screens::close` hides them and leaves the
    session open. The counts' `FactLine` (`session_facts`), the hubs' `FactLine` (`hub_text`, `hub_tone`), the
    command palette in headed groups (`Session list` takes the keyboard to the list) and key help.
    `vim_list_keys` adds `j`/`k`/`g`/`G`/Ctrl-d/u to `ListKeys`; `j`/`k` are also in the document's `FocusKeys`,
    so they move focus in forms. Global keys: `R`, `N`, `U`, `H`, `n`, `P`, `L` in a session, `q` and `i` with the
    list focused. `root_paged(dir, page)` sets the git log's page size (tests). The root key handler leaves every
    key to an open dialog or modal (only `y`/`n` on the confirmation), then the prompt box, then the screen's own
    `key`.
  - `src/session_ui.rs`: the session screen (`Session`) in three columns: the left `Side`; the middle, the transcript
    pane and the prompt (or `side_ui::empty_text`'s words with no session open, over the hints); the right column
    (`RIGHT`, 34 cells) on `--card`: the session's name, a `FactLine` of project, branch, machine and state that
    wraps (two rows before it cuts, and the `cleared: o opens the new session` warning in full), Context and Plan
    (two rows each, `–` where the shown conversation has none, so the agents never move), and `Agents`, a `Tree` of
    `agents_ui::nodes` (the selected node id and `agent` follow each other; Enter on an agent shows its
    conversation and takes the keyboard to the transcript, on an `N done` node opens or closes it, as Right does). The
    state word `agents working` has a joiner after its space, because tuidom breaks a line after any whitespace
    grapheme, a no-break space too. The right column shows from
    `WIDE` (114) cells; below that it folds, and `l` or any agents focus puts it in the list's place (`agents_left`,
    the focus given once the swapped column has mounted: `pending`, `apply_pending`), with Esc, `h` or Tab bringing the
    list back. Four focus stops, Tab in this order: list, transcript, box, agents; Esc in the transcript goes to the
    list and leaves the session open, `h`/`l` move a column. The transcript is a tuidom scroll container: a keyed
    `each` over the pane's rows by `id:version`, each item a column of one-row lines (a running call's first line
    has a `Spinner` before the rest) with its gutter as one style binding (an `accent_bar` in `--primary` when selected
    and focused, muted unfocused) and one `on_click` per item (selects it, and opens or closes a run, call, card or report),
    `gap: 1 0`, a `WhenScrolling` bar, `scroll_follow_end` bound to `following`; the wheel, PageUp/PageDown and the bar
    are tuidom's. The prompt `TextArea` (one row growing to six, vim mode, Enter sends while the `/` menu is closed,
    `bar: BarShown::Always`) has a `FactLine` footer: the conversation, then its state (a
    `SnakeSpinner` while busy), then the mode; below it a footer touching the box (where the view is at the left, hints
    by focus at the right, `esc normal` or `esc leave` in the box, fitted by `StatusBar` to the column's width; the
    column has `min_width: 0` so long facts can't widen it). Selecting text copies it. The `Pane` is fed on every store revision, agent switch and
    resize (a new agent starts a fresh one); while not following, `keep_place` scrolls to where the item
    at the top before the change now is. tuidom's `scroll_anchor` and keyed virtual list hold nothing at
    offset 0, where a history page usually lands (`g`, or a wheel faster than the hub), and either beside
    `keep_place` moves the view twice (`briefs/tui-tuidom-pin.md`). `on_scroll` sets the offset, `following` (at the model's end, not the layout's,
    since a clamped scroll reports the old end) and asks the hub for older rows through the hub's
    `Link.outbox` when `wants_older` and `Older::More`. Keys: j/k/g/G (transcript: the pane's moves, then
    `scroll_to`; lists: tuidom's through `ListKeys`), Ctrl-d/u; `k`, `g`, Ctrl-u and an inbox
    selection stop following, `G` and a move down to the end follow; Enter or Space to open or close a run, call or
    card; `w` watches or unwatches the session for this device (`watched` in the right column's facts).
    Showing a session sends `Opened` and sets `Sessions::look`. Rule: no signal read or write while the store or pane
    mutex is held. Enter or `a` on an open question opens the
    answer `Modal` (`RadioGroup` or `Checkbox`es per question, a `TextInput` for `Other`, in a `Scrollable`;
    hints at the left, `Cancel` and `Send answer` at the right; `on_submit` sends); the form is kept per
    question while the session is open, and the modal closes itself when the question is no longer open.
    `C`/`E` ask in a `ConfirmDialog`.
  - `tests/common/mod.rs`: a temp hub (pairing and mod requests over its socket, the hub's history fixtures
    placed under it, `ask` holding a question open the way the mod does); `tests/hubs.rs`, `tests/board.rs`
    (headless `Harness` against one and two temp hubs: the three columns at 120 and two at 80, the list's folds,
    marks and clicks, the empty middle), `tests/session.rs` (opening a session, the agents list and its dots, live
    rows, tool lines and runs, agent cards, spinners, thinking, history paging), `tests/locks.rs` (the locks view
    and side line on a hub reading records from a temp dir, `common::start_with_locks` and `write_lock_record`;
    renders to `$LOCKS_RENDERS`), `tests/lock.rs` (the credentials-dir guard, with the binary),
    `tests/answers.rs` (the inbox and answering single, multi and `Other`, and a question settled elsewhere),
    `tests/starts.rs` (folders, a made folder, a start reaching ready and opening, a failed start, resume and a live
    past session; a hub with the fake tmux from `claude-hub`'s tests, `start_with_starts`), `tests/prompts.rs` (prompts, notes, the `/` menu, stop, clear, end, `o` after a clear, against a mod that runs
    commands and holds `/mod/poll`), `tests/queue.rs`, `tests/notices.rs`, `tests/inbox.rs`, `tests/git.rs` (a real temp repo as the session's
    folder), `tests/backends.rs` (a scripted backend beside Claude), `tests/usage.rs` (a temp hub with a usage dir from claude-usage's spend fixture and an empty
    `usage.db`), `tests/hubs_screen.rs` (pairing a second temp hub from the screen, removing it), `tests/look.rs` (at 80 and 120 columns: the box against the footer and its
    bar, the `/` menu's column and width, whole footer hints; the transcript's wheel, following, `k`, a
    history page above keeping the top row, item heights against the model, and timing for 900 lines).
  - `.config/nextest.toml`: a `claude-tui` test that hangs is killed after two minutes.
- `nix/`: the packages (`claude-usage.nix` builds both binaries, the app on Linux only and alone wrapped by
  `wrapGAppsHook3`; `claude-notify.nix`; `claude-hub.nix`, the hub alone; `claude-tui.nix`; all four take their source from
  `workspace-src.nix`: the root manifests and the crates the package lists, so a new path dependency, dev ones
  included, has to be added to that list), the home-manager modules
  (`home-manager.nix` for `services.claude-usage`, `home-manager-notify.nix` for `services.claude-notify`,
  `home-manager-hub.nix` for `services.claude-hub`, a user service running `claude-hub serve` (options
  `roots`, `models`, `defaultModel`, `tmuxSession`, `claudeArgs`, `autoTrust`, `usageDir`, `usageWindows`), all imported by
  `homeManagerModules.default`) and `module-checks.nix` (flake checks evaluating the modules against stand-in
  options, and that the app lands on PATH), exported by `flake.nix`.
- `nix/claude-code-patched.nix`: `.#claude-code-patched` (x86_64-linux), nixpkgs' Claude Code with the listed
  same-length patches; `nix/claude-code-patches/apply.py` applies them with their counts checked and drops the
  patched modules' bytecode. How to redo a patch after an update: `nix/claude-code-patches/README.md`.
- `flake.nix`, `rust-toolchain.toml`, `.envrc`: the dev shell and its toolchain.
- `AGENTS.md` (linked as `CLAUDE.md`; this repo's part, importing the shared rules), `LEAD.md` (the lead's
  additions for this repo), `STATUS.md`, `plans/`, `briefs/`: the working notes.
- `workflow/`, linked as `~/.claude/workflow`: `RULES.md` (the shared rules every adopting repo's `AGENTS.md`
  imports), `LEAD.md` (the lead's shared notes), and templates for a new repo; `workflow/tools/` holds the
  scripts packaged as `workflow-checkin`, `workflow-watch`, `workflow-lock`, `workflow-land`, `workflow-tmux`,
  `workflow-bash-hook`, `workflow-refuse-prompts`, `workflow-hook-stats`, `workflow-slots`, `workflow-projects`,
  `workflow-notes`, `workflow-lead` and `workflow-overview`
  (`nix/claude-workflow.nix`, enabled by `programs.claude-workflow` in `nix/home-manager-workflow.nix`).
  `workflow-lead` (`lead.sh`, checked by `lead-test.sh`) types its line behind the same scope as the hub (`set_prefix`).
  `lead-test.sh <workflow-lead> oom` checks by hand, with 64 MB scopes, that the lead outlives a child killed for memory; the
  nix build has no systemd to run it.
  `workflow-lock` (`lock.sh`) keeps its locks and holder files in `$XDG_RUNTIME_DIR/workflow-locks/` and takes resource names from `workflow/resources.toml`;
  it stops a run and its child processes at a time limit (20 min for `--build`, 45 for one of a live `workflow-land` run's check, 60 otherwise,
  `--limit` to change),
  counted by the loop that waits for the command, without the time the machine is suspended. That loop sleeps in `read -t`
  and calls `wait` only once the command's process is gone, because bash forgets a child whose end it collects in the
  moment that a trapped signal interrupts `wait`;
  the figures that depend on the machine come from `machine_limits`, with M = MemTotal and T = `nproc --all`: memory per run is M/2
  rounded up to a multiple of 4 GB, free builds T/4 (at least 1), the builds up to which starts come faster T/2 (at least 2), nix
  cores T/4 (at least 2) and nix jobs 2, which is 32 GB, 6, 12, 6 and 2 on jupiter's 62 GB and 24 threads; `workflow/machine.toml`
  (git-ignored, read as `~/.claude/workflow/machine.toml`) sets any of `memory_gb`, `free_builds`, `burst_builds`, `nix_cores` and
  `nix_jobs`, and a bad line is named on stderr while its default holds;
  each run starts in a scope of its own (`workflow-run-<pid>-<ticks>.scope`, `workflow-load-...` for `--load`) with that much memory
  (32 GB on jupiter) and no swap (`--memory-limit` to change; above the machine's memory it warns), and is killed whole past it (`report_oom` says so); a run inside another lock stays in the
  outer scope, and without a user systemd there is no limit; `nix build` compiles in the nix daemon, outside it;
  `take_machine` and `machine_state` decide the turns for the machine. While builds run or wait, `--quiet` and `--load` runs
  let them go first until 20 min after the last such run ended, then run back to back for up to 10 min of starts
  (`find_joining`: also those about to come from a resource's queue). One that has waited 3 min for the running builds (`drain`)
  while a build waits lets the builds start and is due again 10 min later, at most 3 times; after that it waits until it has
  the machine. Beyond the free builds (6 on jupiter) running, the next in line starts 10 s
  or more after the last and while `some avg10` and `avg60` in `/proc/pressure/cpu` and `/proc/pressure/io` are under 60 (`pace_allows`), or, after
  10 min of waiting on that, 1 min after the last. While all four pressure figures are under 30 and fewer builds run than the faster
  starts go to (12 on jupiter), that spacing is dropped for up to 3 builds started within 10 s (`pressure_calm`). A run that queues
  for the machine leaves its free builds in `machine.free`, which the hub orders the waiting builds by (`free_builds` in `locks.rs`).
  A landing's builds queue under the number `land.sh` drew when the landing began (`WORKFLOW_LAND_PLACE`, `landing_number`), so each
  step goes before builds that queued after that; `--check` draws none. `run_check` exports `WORKFLOW_LAND_RUN` (pid and start ticks) for both, by which `lock.sh`
  (`in_land_run`) gives their builds the 45 min; the queue doesn't read it. `launch` puts the nix cores and jobs (`cores = 6` and
  `max-jobs = 2` on jupiter) at the start of a `--build` run's `NIX_CONFIG`; the caller's own settings come after and win.
  A `--build --first` run goes before all of these, whatever the pressure, and waits only for
  a run that has the machine alone. The times are in `machine.state`; the `WORKFLOW_LOCK_*` variables change the figures for tests
  and win over the machine's, among them `WORKFLOW_LOCK_MEMINFO`, `WORKFLOW_LOCK_THREADS` and `WORKFLOW_LOCK_MACHINE_FILE`, which
  stand in for `/proc/meminfo`, the thread count and `machine.toml`;
  `lock-test.sh` checks it and runs in the nix build, except for its `load` and `memory` parts, which need systemd and are run by hand. A change to the turns or
  their figures also needs `machine_order` in the hub's `locks.rs`. `workflow-checkin` reports a wait for a lock from 10 min,
  or 30 for a quiet or load run's wait for the machine.
  `workflow-land` (`land.sh`, checked by `land-test.sh` in the same build) lands a branch; its logs and the commits
  that passed are in `$XDG_STATE_HOME/workflow-land/<repo>-<hash of its path>/`.
  While a check runs it has a record there in `running/`, by which another one says that it covers the same patches.
  It refuses, with exit 8, commits not yet in main whose author or committer email ends in `.invalid`.
  `workflow-watch` (`watch.sh`, checked by `watch-test.sh`) is a worker's watch on its coder: it exits when the coder
  ends its turn or looks stuck, reading the transcript as `workflow-checkin` does.
  `workflow-tmux` (`tmux.sh`, checked by `tmux-test.sh`) is tmux for test servers: `-f /dev/null`, no `TMUX`,
  and refused without an own `-L` or `-S` socket.
  `workflow-bash-hook` (`bash-hook.sh`, checked with `workflow-hook-stats` by `bash-hook-test.sh`) is the Bash
  PreToolUse hook that warns on or denies commands breaking a workflow rule (modes in `hook-modes.toml`) and logs
  each match; `workflow-hook-stats` (`hook-stats.sh`) counts that log per rule. `scan_rules` is an awk program that
  walks the command's simple commands past the wrappers it knows (`nix develop -c`, `sh -c`, `timeout`, ...) and lets
  by what it can't follow. It denies by default `pkill -f` and a wait or kill on `pgrep -f`, `rm` with a command
  substitution, a build outside `workflow-lock` and a `timeout` around it; `commit-paths` and `rm-var` only warn. Its `lead-worktree-cd` rule denies
  by default a `cd` that would leave a main session's shell in a worktree, which Claude Code then takes for the
  session's own folder. Its `lead-notes-cd` rule denies one into the notes repo (`WORKFLOW_NOTES_DIR`, a working
  directory of every session), where the session's next agent would get its worktree. Its `bare-cat` rule denies
  by default a top-level `cat` with no file and no pipe, redirect or heredoc on its input, which waits for input that
  never comes; `follow_cd` answers all three in one run.
  `workflow-refuse-prompts` (`refuse-prompts.sh`, checked by `refuse-prompts-test.sh`) is the PermissionRequest hook
  that denies, under `bypassPermissions` only, a call that would wait at a permission prompt, says how to send it
  again, and logs it to the same file as rule `permission-prompt`.
  `workflow-slots` (`slots.sh`, checked by `slots-test.sh`) counts the worker slots leads share across repos (cap 8);
  `take` prints how many it got and how many the session now holds.
  `workflow-projects` (`projects.sh`, checked by `projects-test.sh`) lists the repos using the workflow and whether
  the orchestrator's note on each (in `~/.claude/orchestrator/`) is older than its `STATUS.md`.
  `workflow-overview` (`overview.sh`, checked by `overview-test.sh`) is what the orchestrator reads at a check-in. Each part
  runs as its own process under a time limit and writes facts (`fact`), which `--new` and `--seen` compare with those of the
  last `--seen`, kept in `$XDG_RUNTIME_DIR/workflow-overview/`; `--help` lists what counts as new.
  In the package it is a wrapper that passes the commit of the flake (`WORKFLOW_OVERVIEW_INSTALLED`) to the tested script.
  Its `system` part compares that, `~/repos/nix/flake.lock`, each own input's main and a service's `<INPUT>_GIT_COMMIT`.
  The limits are named at the top of the script: the memory ones as shares of the machine's memory, the disk ones, which
  depend on the machine, as figures.
- `scripts/check`: what `workflow-land` runs here: the lint and the tests, and the nix builds and flake checks, each
  only when a file it depends on has changed.
- `claude-config/settings.json`: the global Claude Code settings, linked from `~/.claude/settings.json`.
- `claude-config/CLAUDE.md`: the global instructions for every project, linked from `~/.claude/CLAUDE.md`.
- `claude-config/output-styles/`: the output styles (`plain-engineering.md` is the one `settings.json` selects),
  linked from `~/.claude/output-styles`.
- `claude-config/agents/`, `claude-config/hooks/`: the workflow's roles and the hook that limits which agents
  they start, shared by every repo, linked from `~/.claude/agents` and `~/.claude/hooks`.
- `claude-config/skills/<name>/`: user-level skills (`/reflect`, `/install-workflow`, `frontend-design`), each linked as `~/.claude/skills/<name>`;
  `~/.claude/skills` itself stays a real directory, since Claude Code keeps a `.trash` there.
- `crates/claude-notify/`: notifications to the phone (milestone `notify`), one binary with `send`, `reachable`,
  `hook`, `mcp`, `install` and `uninstall`.
  - `src/config.rs`: `$XDG_CONFIG_HOME/claude-notify/config.toml` (`server`, `topic`, `token_file`, `phone`).
  - `src/ntfy.rs`: publishing in ntfy's JSON form, with action buttons; the token is redacted in `Debug`.
  - `src/reachability.rs`: the phone's state from `tailscale status --json`.
  - `src/hook.rs`: `claude-notify hook`, dispatching on `hook_event_name`; turn starts under the state dir.
  - `src/mcp.rs`: the `notify`, `reachable`, `ask` and `answer` tools, and the reply-topic polling.
  - `src/ask.rs`: publishing a question with its buttons.
  - `src/store.rs`: questions and answers in SQLite, shared by the server and the hooks.
  - `src/process.rs`: the Claude Code process a question belongs to (survives `/clear`).
  - `src/origin.rs`: host and project names for message titles.
  - `src/wait.rs`: `claude-notify hook --wait`, the background Stop hook that wakes an idle session with an
    answer.
  - `src/install.rs`: merging the hooks (`ENTRIES`) into Claude Code's `settings.json` and registering the MCP
    server.
- `nix/android-shell.nix`: `nix develop .#android`, the SDK, NDK, JDK and Rust Android targets; `SHERPA_ONNX_AAR` (sherpa-onnx's release AAR, pinned by hash; `build.gradle.kts` needs it); the SDK
  versions must match what Gradle asks for. `nix/android-scripts.nix`: `claude-app-apk` (build and sign to
  `target/claude-app.apk`, key in `~/.local/share/claude-app/`) and `claude-app-install` (adb). `gen/android/.../HubService.kt`: the foreground service (`specialUse`) and its
  notification channel `connection`, in a group of its own (`claude.connection`); `KeepAlivePlugin.kt`: the plugin's `start`, `stop`, `setNetworkHandler`,
  and the one-time battery exemption request.
