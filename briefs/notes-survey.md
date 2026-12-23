# notes-survey: where workflow files and private details live (2026-12-23)

## Where it stands

All five questions are answered (03:26). Read-only survey; nothing changed outside this file. The main
surprises:

- The workflow runs in **23 repos**, not 12: the brief's list, plus 10 under `~/repos/dc/` (work repos) and
  `~/repos/Leonida/tandem`.
- Three of the listed repos are public on GitHub with their notes committed: claude-stuff, constellation,
  tuidom. No notes directory is gitignored anywhere.
- 1605 of claude's 1609 commits are already on the public `origin/main`.
- Every role that writes a brief commits it **on its code branch**. A notes repo outside the code changes
  that flow (section 3), and whether the harness lets a worktree agent commit there is not tested.

Not done: only 8 of 172 screenshots looked at; constellation's and tuidom's histories not scanned.

## 1. Per repo

All 12 have `AGENTS.md` (with `CLAUDE.md -> AGENTS.md`), `STATUS.md`, `plans/` and `briefs/`, all tracked.
Every repo also ignores `/.claude/worktrees/` (keyboard's only entry). Sizes are the working tree's.

| Repo | LEAD.md | plans | briefs | scripts/check | `.claude/` besides worktrees | docs/ | Remote | `.git` objects |
|---|---|---|---|---|---|---|---|---|
| claude | 1.7K | 23 / 247K | 395 / 28M | yes | `parked-branches.txt` (ignored) | 2 | `norpie/claude-stuff` **public** | 65M |
| coexist | - | 21 / 234K | 33 / 0.8M | yes | `parked-branches.txt` (untracked) | 2 | none | 26M |
| constellation | - | 17 / 97K | 16 / 232K | yes | - | 6 (`SCRATCHPAD.md` ignored) | `norpie/constellation` **public** | 5M |
| hearth | - | 35 / 159K | 717 / 63M (596 png) | yes | tracked `settings.json` + `hooks/guard` | 4 | none | 63M |
| image-editor | 1.6K | 19 / 124K | 1014 / 329M (710 images, 57 py, 41 mjs) | yes | - | 2 | none | 464M |
| inference | - | 9 / 113K | 66 / 1.1M | yes | - | 1 | none | 9M |
| keyboard | 11K | 5 / 12K | 2 / 1K | **no** | tracked 7 agents, hook, `skills/reflect` | 2 | none | <1M |
| ky-components | 0.6K | 8 / 40K | 29 / 298K | yes | - | - | none | 3M |
| media | - | 25 / 209K | 749 / 156M (649 images) | yes | tracked `parked-branches.txt` | 1 | none | 164M |
| seer | - | 15 / 82K | 29 / 571K | yes | - | 2 | none | 9M |
| tuidom | - | 10 / 38K | 39 / 458K | yes | - | 22 | `norpie/tuidom` **public** | 29M |
| xr | - | 11 / 98K | 20 / 236K | yes | untracked `settings.local.json` | 19 | none | 5M |

- Visibility from `gh repo view <name> --json visibility`. "none" means `.git/config` has no remote.
- claude also has `investigations/` (1 file) and `reflections/` (18 files, 16 of them Python), both tracked and
  both notes in kind.
- Ignore entries that touch notes: tuidom `.plans`; constellation `**/PROGRESS.md`, `**/*_EXTENSION.md`,
  `docs/SCRATCHPAD.md`; xr `*.png` (so xr's brief images are never committed); claude
  `/.claude/parked-branches.txt`. Most repos also have Claude Code's own `.claude/*` lines in
  `.git/info/exclude`.
- **keyboard is an unconverted copy**: no import line, `<command>` placeholders still in `AGENTS.md`, its own
  copies of the rules, agents and hook.

Other repos importing `workflow/RULES.md` (all: `CLAUDE.md` symlink, `STATUS.md`, `plans/`, `briefs/`
committed, no remote):

| Repo | LEAD.md | briefs | scripts/check |
|---|---|---|---|
| `dc/ky-group/ky-auth`, `ky-notify` | - | 3 files each | yes |
| `dc/ky-group/ky-dev` | - | 3 | no |
| `dc/ky-group/ky-legal`, `ky-commodity-exchange-new` | - | 24 and 23 | yes |
| `dc/ky-group/ky-asset-management`, `ky-bi` | yes | 29 and 16 | yes |
| `dc/mods/dc-utils`, `dc-utils-extended` | yes | 2 each | yes |
| `dc/tools/dc-forums` | yes | 2 | no |
| `Leonida/tandem` | 5K | 150 files, 2.8M (plans 285K) | yes |

The `ky-components` directories inside three ky repos are symlinks to `~/repos/ky-components`. The 23 repo
directory names are unique, so `basename` of the main checkout works as `<project>` today.

Notes in total are about 590M of working tree, nearly all images in image-editor, media, hearth and claude. A
single notes repo that takes them as they are starts at that size.

## 2. Repo-specific content against boilerplate

`AGENTS.md` sections (line counts). "Intro" is title, import, project paragraph and read-first.

| Repo | Intro | Commands | Project rules | Shared resources | Extra sections |
|---|---|---|---|---|---|
| claude | 14 | 23 | 8 | 8 | |
| coexist | 13 | 22 | 18 | 10 | |
| constellation | 15 | 21 | 7 | - | How we work 14, Quick reference 51 |
| hearth | 17 | 33 | 15 | - | |
| image-editor | 15 | 26 | 14 | 14 | |
| inference | 19 | 29 | 10 | 7 | |
| ky-components | 16 | 33 | 9 | - | about 120 lines of component rules |
| media | 13 | 27 | 7 | - | |
| seer | 15 | 36 | 6 | - | |
| tuidom | 33 | 19 | 40 | - | |
| xr | 11 | 29 | 45 | 6 | |
| keyboard | 9 | 17 | - | 23 | ~100 lines of old shared rules |

- **Boilerplate** (same everywhere, from `workflow/AGENTS.md`): the import line; the "Read first ... `STATUS.md`,
  `plans/`, `docs/code.md` ... `briefs/`, `briefs/done/`" paragraph; the rows `workflow-land --check` and
  `workflow-land <branch>` (and `scripts/up`); "tests pass with no failures".
- **Repo-specific**: the project paragraph, the code map's name and `README.md`, the command table's commands,
  which files the lint and tests are for, build-directory notes, project rules, shared resources.
- So almost all of `AGENTS.md` is about the code and could stay in the code repo; the parts that name notes are
  the read-first paragraph and, in some repos, a few links to particular briefs (`briefs/general-audit.md`
  coexist, `briefs/ux-audit.md` seer, `briefs/android-shell.md` image-editor, `plans/engine.md` coexist and
  inference, `plans/split.md` xr).
- Per-repo `LEAD.md`: claude (app install on the user's devices, IPs, the `~/repos/nix` build before deploy),
  image-editor, ky-components and keyboard. claude's holds private details and belongs with the notes.

`/install-workflow` (`claude-config/skills/install-workflow/SKILL.md`):

- Writes: `AGENTS.md`, `CLAUDE.md` symlink, `STATUS.md`, `plans/PLAN.md`, `plans/TEMPLATE.md`,
  `briefs/TEMPLATE.md`, `briefs/done/.gitkeep`, `/.claude/worktrees/` in `.gitignore`, `scripts/check`,
  `scripts/up` where a copy runs, and the import approval in `~/.claude.json`.
- `check.py` checks: the links `~/.claude/{agents,hooks,workflow,skills/*}`; three env settings; `workflow-{checkin,
  lock,land}` on PATH; the import line; no shared headings or unfilled `<...>` left; `workflow-land` named; the
  `CLAUDE.md` link; the five notes paths (lines 127-131, with drift against the templates); `scripts/check`
  executable; the ignore line; overriding agents and old tool copies.
- Two of its checks are stale. It wants `BASH_MAX_TIMEOUT_MS=2700000` and `BASH_DEFAULT_TIMEOUT_MS=120000`
  (`check.py` `ENV`), while `claude-config/settings.json` sets neither and `RULES.md` says the defaults are kept.
  The `approve` step is moot with the patched Claude Code (`nix/claude-code-patches/README.md:60-65`).

What still has to live in the code repo with no install: `scripts/check` (`land.sh:207,421` refuse without it),
`.claude/worktrees/` ignored (a global git ignore would cover it), and whatever commands the agents need.

## 3. What hard-codes the notes' location or in-repo layout

Nothing in the Rust hub, TUI, app or usage daemon reads `STATUS.md`, `plans/` or `briefs/`. Review links are
shown as text (`crates/claude-app/ui/queue.js:210-220`), only checked for length
(`crates/claude-hub/src/server/queue.rs:154-167`). The dependency is in prose and a few scripts.

| Place | What it assumes |
|---|---|
| `workflow/RULES.md:11-47` | `plans/PLAN.md`, `plans/<id>.md`, `plans/TEMPLATE.md`, `STATUS.md` in the repo; STATUS changes "in the same commit as the work" (also :52) |
| `workflow/RULES.md:123-136, 172` | lead owns `main` and the shared notes; `briefs/<name>-log.md`; a stuck worker writes and commits its brief |
| `workflow/RULES.md:88` | read another agent's work by branch name (stops working for briefs outside the repo) |
| `workflow/LEAD.md:7, 38, 62-63, 66, 139-142` | shared notes, `STATUS.md` Next, "notes may go straight to `main`", `briefs/TEMPLATE.md`, `git mv` to `briefs/done/` |
| `workflow/AGENTS.md`, `STATUS.md`, `plans/`, `briefs/` | the templates and the read-first paragraph |
| `claude-config/agents/strategist.md` | `STATUS.md`, `plans/`, `briefs/`, writes `briefs/STRATEGY-<name>.md` "on your branch" |
| `claude-config/agents/explorer.md` | writes `briefs/<name>.md`, commits on its branch |
| `claude-config/agents/worker.md`, `coder.md`, `investigator.md` | the brief's path, committed on the branch; coder rebases onto the worker's branch to get the brief; a successor investigator starts from the stopped one's branch |
| `claude-config/skills/install-workflow/{SKILL.md,check.py}` | the whole in-repo layout |
| `claude-config/skills/reflect`, `audit-rules` | read `AGENTS.md`/`LEAD.md` in the repo; session logs by repo path (unaffected) |
| `claude-config/hooks/after-compact.sh` | fires only if `AGENTS.md` or `CLAUDE.md` mentions `workflow/RULES.md` |
| `workflow/tools/checkin.sh:13,56` | `.claude/parked-branches.txt`; `:26-50` flags files two worktrees both changed, which would no longer see two agents editing one brief |
| `workflow/tools/land.sh`, `watch.sh`, `checkin.sh:20` | `.claude/worktrees/`, `~/.claude/projects/<mangled path>`, `scripts/check`; no notes paths |
| `workflow/tools/{lock,slots,bash-hook}.sh` | `~/.claude/workflow/*.toml`; no notes paths |
| `plans/orchestrator.md` decisions 6-7 | the orchestrator reads each repo's `STATUS.md`; its data defaults to `~/.claude/orchestrator/` |
| `crates/*/…` `project_name`/`project_of` | strip `/.claude/worktrees/<name>`; a session started inside the notes repo would count as project `notes` |

Code that points into notes (would break or dangle):

- `media/web/e2e-shots/*.spec.ts` (7 specs) **write** screenshots to `../../briefs/<name>/`.
- `image-editor/briefs/` holds tracked `.py`/`.mjs` probes, and `ky-asset-management/briefs/` 9 scripts; any
  that use paths relative to the repo would break (not checked one by one).
- Comments citing briefs or plans: claude (`predict.rs`, `lock.sh`, `land.sh`, `slots.sh`,
  `nix/claude-code-patches/README.md:67`, `probes/hub/README.md`), inference (11 files), image-editor, coexist,
  xr, hearth, seer.

The harness (read from the installed 2.1.337 binary; **inference, not tested**):

- Write/Edit isolation for a worktree agent fences the repo's shared checkout and sibling worktrees only, so
  writes to `~/repos/notes/` should pass.
- The git guard refuses commands aimed at the shared checkout. `git -C <other repo> ls-files` ran from this
  worktree. It also has a `shared_git_state` class refused "in every repository", and any compound command
  naming git was refused here. Whether `git -C ~/repos/notes commit -- <path>` passes needs one trial before
  the design depends on it.
- With `permissions.defaultMode: "default"` (`claude-config/settings.json`), writes outside the project prompt
  unless the notes repo is in `permissions.additionalDirectories` (or the session runs bypass).
- One notes repo means every lead and worker commits in one working tree and index. `git commit -- <paths>`
  keeps commits separate, but new files need `git add` first and two commits can collide on `index.lock`.

## 4. Private details in this repo

Scanned: 716 text files in the tree, all blobs in all objects, and commit messages. History figures count each
version of a file, so they are upper bounds on distinct mentions. "Outside notes" means not in `briefs/`,
`plans/`, `STATUS.md`, `investigations/`, `reflections/`.

| Category | Tree hits / files | History hits | Outside notes (tree) |
|---|---|---|---|
| Author email in commit metadata | all 1609 commits | same | one address, author and committer |
| Email or surname inside files | 0 | 0 | only `git@github.com` |
| Username `norpie` | 117 / 50 | 546 | `Cargo.toml`/`lock` (public GitHub URLs), config, skills |
| `/home/norpie/...` | 70 / 29, and 15 `-home-norpie` slugs | 238 + 57 | `AGENTS.md`, `LEAD.md`, `settings.json`, 3 skills, `workflow/{LEAD,RULES}.md`, 4 `probes/hub/logs/*.jsonl` |
| LAN IPs | 91 / 30 | 503 | **real**: `AGENTS.md`, `LEAD.md` (`192.168.1.105`, `.97`); in `crates/claude-hub` mostly test values |
| Tailnet name and Tailscale IPs | `tail9cc75d.ts.net` and `100.125.116.5`, `100.100.113.123` | 39 tailnet mentions | **notes only** (`briefs/done/{hub-s2,hub-s4,m3-s2,m3-s3,app-s2}*`); code uses made-up `example`/`box` names |
| Hostnames (`jupiter`, `venus`) | 420 / 103 | 3730 | about 40 files: tests, fixtures, `claude-tui` sources, `nix/*.nix`, `design/spend-header/mock.html` |
| Test phone serial `R5CN807MWEY` | 26 / 24 | 220 | notes only in the tree; 9 history hits in non-note files |
| Device names and model codes (Note20, S24, Redmi, `SM-N986B`, `SM-S928B`) | 461 + 11 | 3194 + 44 | `AGENTS.md`, `LEAD.md`, `workflow/resources.toml`, lock tests, `claude-tui` examples |
| Work (`ky-*`, `dc-utils`, `K/Y`, `~/repos/dc` paths) | 137 / 18 | 562, and 2 commit subjects | `workflow/resources.toml` (6), `install-workflow/SKILL.md` (6), `workflow/README.md`, `workflow/LEAD.md`, `agents/worker.md`; history also `claude-tui` sources |
| Other projects (tandem, tuidom, seer, hearth, ...) | 859 / 146 | 9795 | incident tags in `RULES.md`, `LEAD.md`, agents, skills; many are the public `tuidom` dependency |
| Own domain | `users.norpie.services` is a nix option path, not a domain | | no real domain found |
| Tokens, keys | none found (`sk-`, `gh?_`, `tk_`, JWT, private key, ssh pubkey) | none | the one long hex hit is a model file's checksum (`crates/claude-app/src/dictation.rs:80`) |
| Session UUIDs, transcripts | 1494 / 31 | 1607 | `probes/hub/logs/`, `crates/*/tests/fixtures/`; prompts seen were scripted test runs in `/tmp` |
| Images | 172 files, 25M (150 png, 13 jpg, 9 webp) | 187 | all under `briefs/` but app icons and `design/spend-header/header.png` |

- Screenshots, 8 sampled: `briefs/parity-app-shots/8-usage-sessions-share.webp` shows real project names
  including `ky-legal` and `ky-components` with usage shares; `briefs/done/polish-board-usage/27-usage-dark.png`
  shows real plan usage and the hostname; the others showed test data and the phone's status bar. The rest
  need looking at, or removing wholesale with `briefs/`.
- The regexes don't catch personal habits written as prose (sleep and work hours, decisions quoted from the
  user in `plans/`, the reflections on sessions). Removing the notes paths from history covers those.
- Dropping `STATUS.md`, `plans/`, `briefs/`, `investigations/`, `reflections/` from history removes the tailnet,
  the serial, the screenshots and most work mentions. What is left to edit by hand: `AGENTS.md`, `LEAD.md`,
  `workflow/{LEAD,RULES,README}.md`, `resources.toml`, agents and skills, `probes/hub/logs/`, `crates` tests and
  examples, and the old names they had (`plans/MILESTONE*.md`, `docs/code.md` versions).
- Rewrite consequences: `~/repos/nix/flake.lock` pins `norpie/claude-stuff` at `49cfb99` (today's
  `origin/main`), and its flake and `hosts/common/**` import from it, so the pin must move right after the
  force-push. Every local worktree and branch has to be gone first. The repo has 0 forks and stars; GitHub can
  still serve old commits by SHA until it garbage-collects (general knowledge, not checked).
- Outside this repo: constellation and tuidom are public with their notes committed. Moving notes out leaves
  them in those histories.

## 5. Loading the workflow without a per-repo install

What is loaded in every repo already: `~/.claude/CLAUDE.md`, `settings.json` (hooks, env), agents, skills,
hooks, and the `workflow-*` tools. Only the `RULES.md` import and each repo's own files are per repo.

| Option | How | Reaches | For | Against |
|---|---|---|---|---|
| A. Global import | `@~/.claude/workflow/RULES.md` in `claude-config/CLAUDE.md` | every session and subagent, any folder | one line; no hook; survives compaction; repos that still import load it once (the loader skips a path already read) | also loads in non-workflow repos and `/tmp` test sessions (14K characters) |
| B. Ancestor file | `~/repos/CLAUDE.md` importing the rules | everything under `~/repos`, dc included | scoped to real repos without any detection | also the other repos there (about 50) that don't use it; nothing outside `~/repos`; a file to manage outside every repo |
| C. Hook that detects the project | `SessionStart` + `SubagentStart` hook: if `~/repos/notes/<name>/` exists, inject the notes path and point at the project file | only projects with a notes directory | opt-in by creating a directory; resolves `<name>` and paths exactly | `SessionStart` alone misses subagents; hook output is capped (10,000 characters as I recall, not verified here), so `RULES.md` (14K) can't be inlined; injected text ranks below `CLAUDE.md`; needs the compact matcher |
| D. Per-repo pointer | `CLAUDE.local.md` or a symlink into the notes repo | that repo's main checkout; worktrees need checking | no hook | still an install per repo, and untracked files don't follow into new worktrees |

A or B for the rules, plus C for the per-project part, covers it. A alone works if `RULES.md` states the
convention ("notes are in `~/repos/notes/<basename of the main checkout>/`"), leaving agents to read from there.

What each means for per-repo content:

| Content | Where it can go | Consequence |
|---|---|---|
| Read-first list, `STATUS.md`, `plans/`, `briefs/` | notes repo, by convention in `RULES.md` | read-first becomes shared text; per-repo brief links move to the project file |
| Commands, "lint and tests are for", project rules | stay in the code repo's `AGENTS.md`/`CLAUDE.md` (loads natively, versioned with the code), or move to `notes/<name>/AGENTS.md` | in the notes repo they need the hook or an explicit "read this first" in every agent definition, and a change to commands no longer lands with the code change |
| `scripts/check`, `scripts/up` | code repo | `workflow-land` needs them as they are |
| Project `LEAD.md` | `notes/<name>/LEAD.md` | `RULES.md` points the lead there; private device details leave the code repo |
| `.claude/parked-branches.txt` | either | `checkin.sh:56` if moved |
| A repo with no `AGENTS.md` | nothing to run | rules must say what to do then: ask the lead, or derive commands; agent definitions say "Read `AGENTS.md`" today |

## Open, for whoever plans this

1. Trial: a worktree-isolated subagent writes and commits in a second repo (section 3). This decides how
   workers record findings.
2. Do the 11 extra repos (10 work ones and tandem) follow into the same notes repo, or a separate one for work?
3. Images in the notes repo: all 590M, or leave screenshots outside git.
4. History: whether the author email, hostnames and `norpie` paths count as private. The first is in every
   commit and the last is also the GitHub account name.
5. constellation and tuidom histories.
