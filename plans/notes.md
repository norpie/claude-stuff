# Plan: `notes`, the working notes out of the code repos (2026-12-23)

PLAN.md's `notes`.

## Where it starts

`briefs/notes-survey.md`: 23 repos run the workflow (12 under `~/repos`, 10 under `~/repos/dc/`,
`Leonida/tandem`); notes are committed in all, and claude-stuff, constellation and tuidom are public.
Briefs are committed on code branches today. `~/repos/nix` pins this repo by commit.

## Decisions

1. **One notes repo for everything (user, 12-23)**, work repos in a folder of their own.
2. **Images outside git (user, 12-23).**
3. **Every repo moves (user, 12-23)**, and the workflow loads everywhere without `/install-workflow`.
4. **Private (user, 12-23):** the author e-mail, username and hostnames are public on purpose. To scrub: LAN
   and Tailscale addresses, the test phone's serial, work project names, the screenshots.
5. **One session does the migration (user, 12-23)**, through every repo in one go, launched from here.
6. **Every repo's history is rewritten (user, 12-23)** at migration time, once the whole plan is done, so no
   repo keeps its notes or private details in history.

## Stages

1. **Can a worktree agent commit in a second repo** (done, aafc91c; `briefs/done/notes-commit.md`).
2. **The layout and the loading** (done, ac064ef): the notes repo's shape, the global import and session and subagent hooks,
   the tools, agents and rules that name the in-repo paths (`briefs/notes-layout.md`). Look point: the user looks
   at the layout before it lands.
3. **The migration**, one session through every repo (`briefs/notes-migrate.md`).
4. **The rewrite** of every repo's history, then the `~/repos/nix` pin.

## Left open

## Log

- 2026-12-23 03:40 Started on the user's go; stage 1 briefed (`briefs/notes-commit.md`).
- 2026-12-23 03:35 Stage 1: a worktree coder wrote, edited and committed in a repo under `/tmp`, in its main
  checkout and in a worktree of it, with `git -C` or `cd ... &&` in one command. Untested: other permission
  modes than bypass, and a repo under the home directory.
- 2026-12-23 05:00 Stage 2 started (`briefs/notes-layout.md`); its landing waits for the user's look at the layout.
- 2026-12-23 05:20 Stage 2 built and tested on `worktree-notes-layout`: notes in `~/repos/notes/<the repo's path under ~/repos>/`,
  the rules imported globally, a session and subagent hook naming the folder, `workflow-notes` to commit there. The landing
  waits for the user's look; the migration also waits for their deploy, for that command.
- 2026-12-23 05:27 Stage 2 built on `worktree-notes-layout` (313a658, check passed): `workflow-notes` (dir, commit, init, hook), the global import and start hooks, tools and rules for moved and unmoved repos. Held for the user's look (review item `notes-layout`).
- 2026-12-23 14:14 The user said land it, with the defaults (plain repos stay plain, no backup, permissions untouched). Two landings failed in the nix check of claude-tui, which fails on `main` alone too (`briefs/tui-start-nix.md`); it lands once that is fixed.
- 2026-12-23 14:26 Stage 2 landed (ac064ef) with the orchestrator launcher, whose check passed with the claude-tui nix check, so that one fails only at times. Stage 3 waits for the user's switch, which brings `workflow-notes`.
- 2026-12-23 15:29 Settings now default to bypassed permissions with `~/repos/notes` in `additionalDirectories` (c1dfa7f, the user's call). Trial: a worktree coder wrote, edited and committed twice with `notes.sh` in a scratch notes repo under `~/repos`; nothing refused or prompted. The user had deployed, so stage 3 started (`briefs/notes-migrate.md`); repos with a running session or unlanded branches are skipped and listed.
- 2026-12-23 15:35 Stage 3: 18 of 23 repos moved (402M, about 10M text in git, 397M images in `files/`, `briefs/notes-migrate.md`). Skipped: tandem, ky-bi, inference, media (worktrees or unlanded branches). `claude` moves next, by the worker on its branch and landed by the lead. Before stage 4: a backup for `files/` (its only other copy is the history stage 4 rewrites), the four skipped repos, addresses in working settings in ky-dev, ky-commodity-exchange-new and ky-auth.
