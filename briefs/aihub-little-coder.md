# Brief: a headless little-coder session the hub can drive (`aihub` stage 3)

Role: worker. Branch: `worktree-aihub-little-coder` from `main`. Files it may touch: a new crate
`crates/agent-pi/` (in the workspace, following the project's Rust rules), `Cargo.toml`/`Cargo.lock` for it,
`docs/code.md` (its lines), `briefs/aihub-little-coder.md`, log lines in `plans/aihub.md`. Not `crates/claude-hub/`
and not `crates/agent-codex/`: read them only. Nothing in `~/repos/little-coder` or `~/repos/pi`.

## Where it stands

Not started (04:30).

## What has to exist

Read `plans/aihub.md`, `briefs/aihub-survey.md` section 3, `briefs/done/aihub-codex.md` (the trait and its table, the
Steps for the conventions of row ids, conversion and the fixtures), then `crates/agent-codex/src/` and
`crates/claude-hub/src/protocol.rs`.

Decided (user, 12-23): little-coder runs headless, driven by the hub; the terminal is only a fallback.

1. **The adapter.** A library crate, `agent-pi` (pi is what both little-coder and plain `pi` run), shaped like
   `agent-codex` so stage 2 can put both behind the same `AgentSession`: it runs `little-coder --mode rpc` (or
   the bundled pi with little-coder's extensions, whichever the launcher allows; find out from
   `~/repos/little-coder/bin/little-coder.mjs`) in a directory and gives start, resume by session id, a prompt, a
   prompt during a turn (steer and follow-up), interrupt, model and thinking level, compaction, history (open:
   `get_entries`; closed: the session file's tree along its current branch), token and context counts, and
   `extension_ui_request` dialogs (confirm, select, input, editor) with a way to answer them. Its events map onto
   the hub's row and block types with the same conventions as `agent-codex` (a conversion function tested on
   recorded `--mode rpc` output and on a real session file).
2. **Versions.** little-coder bundles pi 1.10.0; the `pi` command is 1.4.0. Record in Findings what differs in
   the RPC and session format between the two. The adapter targets little-coder's; note what 1.4.0 would need.
3. **Fill in the trait's table.** The little-coder column in `briefs/done/aihub-codex.md` is from pi's docs only; copy
   the table here and correct it from what really happened. Say whether the trait needs a change.

A real session runs on a local model. Find out from little-coder's config which endpoint it uses. If it is the
user's engine on `localhost:5005`, every run goes through `workflow-lock --need hearth-engine` and stays short. If
it needs a model loaded on the GPU, take `--need gpu`. If no local model is reachable, record the fixtures from a
stub provider if pi has one, and say so. Count the real runs in Findings. Run it in a scratch directory under the
worktree, not in `/tmp` itself, and remove what it writes outside that directory (check `~/.pi/agent/sessions/`
for the session files a run leaves, and list them in Findings rather than deleting the user's own).

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

## Findings
