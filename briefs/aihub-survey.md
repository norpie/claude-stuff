# Brief: survey the hub's ties to Claude Code, for an "ai-hub" (Codex, little-coder)

## Where it stands (03:20)

Survey finished; nothing built or run beyond `--help`, the Codex schema dump and read-only scripts.

- The mod's HTTP protocol (`/mod/*` on a Unix socket) is already close to agent-neutral: a second agent
  can join by speaking it. The Claude-only parts inside the hub are launch, tmux dialog handling,
  transcript reading and spend.
- Codex has a richer control surface than Claude (`codex app-server`, JSON-RPC). pi has an extension API
  that can do what the mod does, and an `--mode rpc` stdin/stdout protocol.
- `/model x` from the app or TUI fails today (`unknown_command`), and the shown model goes stale after a
  switch in the terminal. Allowing it is not enough: a confirm dialog and a write to the tracked
  `claude-config/settings.json` come with it.
- `claude-transcript` does not parse transcripts. It is the clients' view model over the hub's rows.

## 1. Couplings in the hub

Difficulty is of putting it behind a per-agent backend. Paths are under the repo root; `mod` is
`plugins/hub/hooks/register.ts`.

| Coupling | Where | Difficulty |
| --- | --- | --- |
| Launch: `claude --session-id\|--resume <id> [--model] [--agent] … && exit` typed into a tmux window | `crates/claude-hub/src/server/start.rs:259` (`claude_line`), `:475` (`run`); config keys `claude`, `claude_args` `server/config.rs:39-41,160` | Easy for the command line. Medium overall: the hub picks the session id before launch and waits for a hello with it; Codex assigns the thread id itself |
| Model and agent choices: `opus/sonnet/haiku`, `.claude/agents/*.md` | `server/start.rs:17`, `server/folders.rs:154` | Easy (per-backend list) |
| Trust and exit dialogs: scraped from the pane and answered with send-keys (strings from 2.1.332) | `server/start.rs:28-37` and `run`; `server/exit.rs:16-70` | Easy to skip per backend; they exist only for Claude's TUI |
| Prompts in: the mod long-polls `/mod/poll` and runs `$.prompt.submit`, `$.command.run`, `$.turn.abort`, `$.session.append` | mod `:633` (`pollOnce`), `:1004` (`runSlash`), `:1026` (`runPrompt`), `runAbort`/`runStop`/`runNote` below it | Easy at the hub: `Action` is `Prompt/Abort/Stop/Note` (`protocol.rs:214`). Each agent needs its own implementation |
| Prompt images become `[Image: path]` lines that Claude reads with `Read`, allowed by a `tool.check` hook | `state.rs:392` (`mod_command`), `server/images.rs`, mod `:1567` | Easy: hand the adapter paths, let it attach them its own way |
| Output out: the mod pushes rows, turns, agents, context, tasks, crons, slash list | mod `:206` (`convertAppended`), `:522` (hello), `:657`-`:891`; `server/mod.rs:519-525`; types `protocol.rs:10-205` | Medium. `Row`/`Block` are Claude's content blocks (`text`, `thinking`, `tool_use`, `tool_result`) but generic enough to map onto |
| Older history, tool images, narration check: reads Claude's JSONL | `history.rs` (`agent_path:48`, `find_transcript:70`, `tool_image:233`, `row_from_line:386`, narration protobuf `:605`), `server/clients.rs` `conversation_file` | Medium-hard: one reader per format, plus a row id that pages can be anchored on. This is the main piece of a Rust trait |
| Titles (`custom-title`, `ai-title`) and past sessions under `~/.claude/projects` | `title.rs:66`, `server/projects.rs:69,125`, `server/mod.rs:358` | Medium (same trait: list, title, resume check) |
| Spend per session and agent: Claude usage lines weighed with the daemon's limit model | `server/spend.rs:13,241`, `crates/claude-usage/src/jsonl.rs:277`, `spend.rs` | Hard to generalise; make it optional per backend. `SpendInfo` means percent of Claude weekly limits |
| Usage view: the `claude-usage` daemon (Claude OAuth usage endpoint) | `server/usage.rs:7`, `crates/claude-usage/src/api.rs` | Separate problem. Hide it for other backends at first |
| `/clear` makes a new session id (`cleared_from`) | mod `:1579`, `protocol.rs:36`, `state.rs:916` | Easy: optional already |
| Question race: `AskUserQuestion` answered by the terminal dialog or the phone | mod `:1510`, `/mod/ask`, `state.rs` `ask`/`answer`, `claude-transcript/src/transcript.rs:1044` | Easy at the hub (question types are generic). Hard or different per agent |
| Tools `notify`, `ask`, `review`, registered by the plugin | mod `:1253-1418`; hub side `/mod/notify`, `/mod/question`, `/mod/review` | Easy: the HTTP routes don't care who calls. Each agent needs a way to register tools |
| Permissions | Nothing relays permission prompts. Only the image `Read` allow, the trust dialog, and whatever `claude_args` sets (none in `~/repos/nix/hosts/common/optional/claude-hub.nix`) | Nothing to abstract; it would be new work |
| Lock holders mapped to sessions through `~/.claude/sessions/<pid>.json` | `server/locks.rs:58` | Easy: let the hello carry the pid |
| Patched Claude Code: the hub relies only on the `external-imports-*` patches (no dialog holding a started session) | `nix/claude-code-patched.nix`; the other patches serve the workflow | Claude backend only |
| Versions: plugin read live from the main checkout; `MOD_VERSION` 0.16.0; `Hello.commands` is the one capability flag | mod `:11`, `claude-config/settings.json:84`, `state.rs:910` | Add `backend` and capability flags to `Hello`/`SessionInfo` so clients can gate UI |
| Client view: tool names (`Bash`, `Edit`, `Agent`, `SendMessage`, `SendUserFile`…), `<command-name>`, `<task-notification>`, "This session is being continued", "[Request interrupted" | `claude-transcript/src/transcript.rs:957-975,1009,1342`; `claude-app/ui/agents.js:27` (opus/sonnet/haiku), `:58` ("Fable"); `ui/start.js:253` ("claude's own") | Medium: unknown tools already render generically. Easiest if adapters send the same markers or the hub adds explicit row kinds |

Inference: the cheapest shape is two seams rather than one trait. (a) Per session, an adapter that speaks
`/mod/*` (the Claude mod is the first one). (b) In the hub, a `Backend` trait for host-side work: launch,
post-launch watching, end, history/title/listing, choices, spend.

## 2. Codex (`codex-cli 0.174.0`)

Sources: `codex --help` and subcommand help; `codex app-server generate-json-schema --experimental` (method
names below are from that dump); rollout files under `~/.codex/sessions/YYYY/MM/DD/`.

Surfaces:
- `codex app-server`: JSON-RPC over stdio, `unix://` or `ws://` (with token auth). Marked experimental.
  `codex app-server daemon` runs a shared one, `proxy` bridges stdio to it, and the TUI takes
  `--remote unix://PATH`; its `--no-daemon` help says it otherwise uses a shared background server.
- `codex exec --json` / `exec resume`: one non-interactive run per prompt. No mid-turn steering.
- `codex queue --thread <id> --message <text>`: queues a message for an existing session.
- `codex mcp-server`: Codex as an MCP tool. No use for a hub. `codex mcp` adds MCP servers to Codex.
- Hooks (`preToolUse`, `permissionRequest`, `stop`, `subagentStart`, …) exist (`HookEventName`).

Mapping:

| Hub need | Codex |
| --- | --- |
| Start / resume | `thread/start` (cwd, model, approvalPolicy, sandbox), `thread/resume`; or `codex resume <id>` in tmux |
| Prompt, mid-turn, abort | `turn/start`, `turn/steer`, `turn/interrupt`, `thread/queue/*` |
| Output | `item/started`, `item/completed`, deltas, `turn/started/completed`; item types include `userMessage`, `agentMessage`, `reasoning`, `commandExecution`, `fileChange`, `mcpToolCall`, `dynamicToolCall`, `collabAgentToolCall`, `subAgentActivity`, `contextCompaction` |
| History, past sessions, titles | `thread/list`, `thread/turns/list`, `thread/items/list`, `thread/name/set`, `thread/name/updated` (no need to parse rollouts) |
| Agents | Subagents are threads with `parentThreadId`, `agentNickname`, `agentRole` |
| Questions | server request `item/tool/requestUserInput`; `default_mode_request_user_input` is off and "under development" (`codex features list`), so likely plan mode only |
| Permissions | server requests `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval`: a phone could answer them, which Claude can't today |
| notify/ask/review tools | `thread/start` `dynamicTools` + request `item/tool/call`. `ThreadResumeParams` has no `dynamicTools`, so a resumed or TUI-made thread needs an MCP server instead |
| Model, effort | `model/list` (with `supportedReasoningEfforts`), `thread/settings/update`, `turn/start` `model`/`effort` |
| Compact, clear | `thread/compact/start`; clear is a new thread |
| Context, usage | `thread/tokenUsage/updated` (`modelContextWindow`), `account/rateLimits/read`; rollouts also carry `token_count` with `rate_limits` |
| Slash commands | `skills/list`. The TUI's built-ins have no "run command" method in the dump; each maps to a method |

Rollout JSONL has `session_meta`, `turn_context` (model, effort, approval policy), `response_item`,
`event_msg` (`item_completed`, `token_count`, `task_started/complete`, `turn_aborted`), `compacted`.
Current config: `gpt-6.2-astra`, effort `xhigh` (`~/.codex/config.toml`).

Not checked (needs a live server): whether a second client on the daemon sees a TUI's thread events and
approval requests, and who wins when both answer. This decides between "hub attaches to the user's terminal
session" (like today) and "hub owns the session". Test it first.

## 3. little-coder / pi

little-coder is a launcher (`bin/little-coder.mjs:105,519`) that runs its bundled pi **1.10.0**
(`node_modules/@earendil-works/pi-coding-agent`, `$P` below) with its `.pi/extensions`. The `pi` command
runs another build, `~/repos/pi/pi-mono` **1.4.0**; an adapter would have to cope with both.

Two routes:
- **Extension** (like the mod; keeps the terminal session). Node, so it can poll the hub's socket directly.
  Has `pi.sendUserMessage(…, {deliverAs: "steer"|"followUp"})`, `ctx.abort()`, `ctx.compact()`,
  `ctx.getContextUsage()`, `pi.setModel()` (session only, default untouched), `pi.setThinkingLevel()`,
  `pi.registerTool`, `pi.registerCommand`, and events `session_start/shutdown/compact`, `agent_*`, `turn_*`,
  `message_end`, `tool_call`, `tool_result`, `model_select`, `thinking_level_select`, `ui_prompt_start/end`
  (`$P/docs/extensions.md`, `$P/dist/core/extensions/types.d.ts:1326-1388`).
- **`--mode rpc`** (hub or adapter owns the process; no terminal UI). Commands `prompt` (with images and
  `streamingBehavior`), `steer`, `follow_up`, `abort`, `new_session`, `get_state`, `get_messages`,
  `get_entries`, `set_model`, `get_available_models`, `set_thinking_level`, `compact`, `get_session_stats`,
  `switch_session`, `fork`, `set_session_name`, `get_commands`; extension dialogs arrive as
  `extension_ui_request` (select, confirm, input, editor), so the phone can answer them
  (`$P/docs/rpc-commands.md`, `rpc-extension-ui.md`, `dist/modes/rpc/rpc-types.d.ts`).

Mapping notes:
- Session files: `~/.pi/agent/sessions/--<cwd>--/<time>_<id>.jsonl`, a **tree** (`id`/`parentId`), entry types
  `session`, `message` (user/assistant/toolResult), `model_change`, `thinking_level_change`, `compaction`,
  `session_info`, `custom_message` (`$P/docs/session-format.md`, and the local files). History needs a new
  reader that follows the current branch. Caller-chosen `--session-id` works, as the hub's starts expect.
- Questions: no built-in ask tool. little-coder's `plan-mode` uses `ctx.ui.select/input`
  (`.pi/extensions/plan-mode/index.ts:491,505`); an extension sees that a dialog is open
  (`ui_prompt_start`) but I found no API to answer another extension's dialog. Only RPC mode can.
- Permissions: `permission-gate` uses `ctx.ui.confirm` (`index.ts:298`) unless `accept-all`, which the
  `little-coder` wrapper sets by default.
- Subagents are child processes (`--mode json -p --no-session`, `subagent/spawn.ts:319-322`); they would
  show as nothing unless the subagent extension or the adapter reports them as agents.
- `/model` and other built-ins are not in `get_commands` (only extension commands, templates, skills):
  map them to the calls above.
- Usage limits: none for local llama.cpp; context and token counts only.

## 4. `/model` and other slash commands

Path today: app/TUI send any text as `Action::Prompt` → hub → mod `runPrompt` (`:1026`), which matches
`^/name args` and calls `runSlash` (`:1004`). A name not in the session's sent list is refused
`unknown_command`. The list (`slashSweep`, `:830-848`) drops built-ins except `PHONE_BUILTINS`
(`:53`: `clear compact context init code-review security-review recap rename`) and skills.

- `/compact`, `/clear`, `/context`, `/rename` work.
- `/model x`, `/effort x` are refused. The clients have no `unknown_command` wording
  (`claude-app/ui/transcript.js` `REASONS`), so the raw word shows.
- The slash menus only complete names, not arguments (`transcript.js` `renderSlash`, `/^\/\S*$/`).

What allowing them takes (inferences from 2.1.337's binary; none was run):
1. `$.command.run` queues `/model x` as a typed line, so adding `model` and `effort` to `PHONE_BUILTINS`
   would likely run it. Require an argument: bare `/model` opens a picker nobody can close from the phone.
2. The binary has a "Switch model?" / "Change effort level?" confirm, shown mid-conversation when the prompt
   cache is warm. Expect it to hold the command. Options: answer it with send-keys as `exit.rs` does, or see
   whether a `PreModelSwitch` hook answering `allow` skips it (unverified).
3. The command saves the choice as the default for new sessions ("Set model to `Haiku 5.5` and saved as your
   default for new sessions", seen in local transcripts). `~/.claude/settings.json` is a symlink to
   `claude-config/settings.json` here, so a phone switch edits a tracked file and every later session.
   I found no mod API to set the model for one session (`session.model` only reads).
4. Showing it: `SessionInfo.model` comes from the hello only (mod `:536`, `state.rs:916`), and hellos repeat
   only on a hub reconnect, `/clear` or a branch change. So it is stale after any switch. Read
   `$.session.model()` at `turn.start`/`turn.complete` and send it when changed (an optional field on the
   batch, as `context` is). Agents already carry `AgentInfo.model`.
5. Effort is not reported at all. Transcript assistant lines carry `message.model`, `effort` and
   `perTurnEffort` (all 9606 sampled lines had them), so history or the hub can read the last one. `Row`
   drops them (`protocol.rs:431`).
6. A model/effort picker in the clients needs a list from the session (`StartOptions.models` is only the
   hub's start list) and new client UI. Cleanest as backend-neutral actions (`SetModel`, `SetEffort`,
   `Compact`, `Clear`) that each adapter carries out, since Codex and pi have direct calls for them.

A headless Claude backend (`claude -p --input-format stream-json`) is the other route: the binary handles a
`set_model` control request there. It would give up the shared terminal session.

## 5. Renaming

`git grep -E 'claude[-_](hub|app|tui|transcript)'` outside `briefs/` and `plans/`: **514 lines in 131 files**
(tui 186, app 113, hub 83, nix 55, docs 30, the rest under 15 each). Most are crate paths and `use` lines.

What breaks a deployed install unless migrated:

| Name | Where | Effect |
| --- | --- | --- |
| App id `local.claude.app` | `tauri.conf.json:6`, `gen/android/app/build.gradle.kts:19-22`, Kotlin package, plugin registrations (`notifier.rs:121`, `keepalive.rs:93`, `dictation.rs:541`) | A second app on the phone; paired hubs and settings lost. Keep the id |
| Hub state dir `~/.local/state/claude-hub` (cert, hub id, `clients.json`, `queue.json`, `watches.json`) | `server/config.rs:78` | Every client must pair again; queue lost |
| Hub config `~/.config/claude-hub/config.toml` | `config.rs:78`, `nix/home-manager-hub.nix:143` | Roots and settings ignored |
| Mod socket `$XDG_RUNTIME_DIR/claude-hub/mod.sock`, `CLAUDE_HUB_SOCKET` | `server/mod.rs:119`, mod `:892-894` | Running sessions lose the hub; mod and hub must switch together (the mod is read live from the main checkout) |
| `claude-hub://pair`, `claude-app://…` | `pairing.rs:26`, `notifications.rs:17,95`, `AndroidManifest.xml:43-69`, `ui/app.js:447-458`, `claude-notify/src/config.rs:68` | Old app rejects new payloads and links, and the reverse |
| Unit `claude-hub`, options `services.claude-hub`, `programs.claude-tui` | `nix/home-manager-hub.nix:30,146`, `home-manager-tui.nix:13`, used by `~/repos/nix/hosts/common/optional/claude-hub.nix` | `~/repos/nix` stops evaluating |
| TUI data `~/.local/share/claude-tui/hubs`, `CLAUDE_TUI_*`, `CLAUDE_APP_*` | `claude-tui/src/hubs.rs:28` and others | TUI must pair again; env overrides ignored |
| APK keystore `~/.local/share/claude-app/release.jks` | `nix/android-scripts.nix:23` | A new key would block upgrading the installed app |
| tmux session `__ai_claude-hub__` | `start.rs:16` | Cosmetic; old panes stay in the old one |

The plugin and tool names (`hub`, `mcp__hub__*`) don't carry "claude". Binary, crate and package names can
change freely if the four persisted things (app id, state and config dirs, keystore) stay or are moved.

## Open

- Codex: multi-client behaviour of the app-server daemon (section 2).
- Claude: whether `/model` through `$.command.run` hits the confirm dialog, and what skips it.
- Decision for the user: should Codex and little-coder sessions stay usable in their own terminal UI (hooks
  or extensions, shared daemon), or may the hub own them headless (app-server, `--mode rpc`)? The second is
  much less work and loses the terminal.
