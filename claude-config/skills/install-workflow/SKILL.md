---
name: install-workflow
description: Sets up what the lead-and-workers workflow needs from a repo (its notes folder, AGENTS.md's commands, scripts/check), or converts a repo's old copy of the rules, or reports drift in an installed one. Run only when the user asks for it.
disable-model-invocation: true
argument-hint: "[repo path; defaults to the current repo]"
---

Install the lead-and-workers workflow in a repo: the repo in `$ARGUMENTS`, or the current one. The shared parts
live once in `/home/norpie/repos/claude` and are linked into `~/.claude`: the rules every session loads through the
global `CLAUDE.md` (`~/.claude/workflow/RULES.md`), the lead's notes (`~/.claude/workflow/LEAD.md`), the roles (`~/.claude/agents`),
the hooks and the skills. A repo gets only its own part: `AGENTS.md`, `scripts/check` and its notes folder
(`RULES.md`, "Where the notes are"). A repo whose notes are still in it also keeps the import line in `AGENTS.md`; moving
its notes out is the `notes` milestone's migration, not this skill's work. Read `~/.claude/workflow/README.md` and `RULES.md` before starting.

Run it on the main checkout, on `main`, with a clean tree for the files it touches; if it isn't, say so and stop.

## 1. Check

Run `python3 -I ~/.claude/skills/install-workflow/check.py <repo>`. It prints one line per finding and nothing
when all is installed and in sync. The kinds are explained at the top of the script.

- **No output**: the repo is installed and in sync. Report that, and stop. Change nothing.
- **`user` lines**: the machine's setup. Fix the links yourself (`ln -s /home/norpie/repos/claude/<path>
  ~/.claude/<name>`; `~/.claude/skills` stays a real directory, with each skill linked inside it). Settings and
  the PATH tools belong to the user's nix config and `claude-config/settings.json`: list them for the user,
  don't edit them from here.
- **No `AGENTS.md` and no `CLAUDE.md` of its own**: a fresh install, section 2.
- **`convert` lines**: a copy from before the import, section 3.
- **An `approve` line** (a repo that holds its own notes): run the script again with
  `--approve-import`. It records the approval in `~/.claude.json`, so the repo's first session doesn't stop on
  the dialog for imports from outside the repo.
- **Only `missing`, `placeholder`, `override` or `drift` lines** on an installed repo: report them and offer to
  fix each; `override` is often on purpose (a project's own model for a role), so ask, don't assume.

## 2. Fresh install

Run `workflow-notes init <repo>`: it makes and commits the notes folder, with an empty `STATUS.md` and `plans/PLAN.md`,
and has git ignore `.claude/worktrees/`. Copy `~/.claude/workflow/AGENTS.md` into the repo and link `CLAUDE.md` to it
(`ln -s AGENTS.md CLAUDE.md`). Never overwrite a file that exists.

Then fill `AGENTS.md`'s placeholders. Find what you can and ask only for the rest:

- **What the project is**: one paragraph from the README and the build files. Show it to the user with the
  questions below so they can correct it.
- **Commands**: from the build files. Cargo (`Cargo.toml`): `cargo fmt --all --check && cargo clippy
  --workspace --all-targets -- -D warnings`, `cargo nextest run --workspace` if nextest is in the dev shell or
  installed, else `cargo test --workspace`, `cargo build --workspace`, `cargo run -p <crate>`. A `flake.nix`
  with a dev shell wraps them in `nix develop -c`. `package.json`: its `lint`, `test`, `build`, `dev` or `start`
  scripts through the lock file's package manager. A `Makefile` or `justfile`: its targets of those names.
  `pyproject.toml`: the tools it configures (ruff, pytest). The lint, tests and build are written with
  `workflow-lock --build` in front, and `--need <name>` before that for a suite that uses a shared resource; a command
  of several steps goes in one `sh -c '...'`, or only its first step holds the lock. The run command takes no
  `--build`. Run each found command once, if it is quick, to
  see it works; put a command you couldn't find or that failed to the user.
- **What the lint and tests are for**: the source directories and build files you found.
- **Known skips**: from a test run; if the tests couldn't run, say so in that line instead of claiming none.
- **The code map**: `docs/code.md` if the repo has one; otherwise ask whether to start one or name another file.
- **Shared resources**: ask whether anything can't be used by two sessions at once (a device, a database, a
  fixed port, an integration environment). If so, its name, its lock (`workflow-lock --need <name>`)
  and the command that shows the user is using it. Use the name in `~/.claude/workflow/resources.toml` if it is there
  already; a new one is added to `workflow/resources.toml` as a change to the shared files (below). If not, delete the section.
- **Project rules**: leave the section with the line "None yet." The rules come from incidents.

**The landing scripts.** Once the commands are filled in, write `scripts/check` from them (`chmod +x`), in the shape of
`/home/norpie/repos/claude/scripts/check` and of
`/home/norpie/repos/dc/ky-group/ky-legal/scripts/check`: take an optional commit (default the merge base with `main`) as
known good; sort the files changed between it and `HEAD` into one flag per kind of step; print `scripts/check: nothing
to run ...` and exit 0 when none is set; run each step through a `step <name> <command...>` function that prints `== <name>`
first and exits 1 with `scripts/check: <name> failed` on a failure; end with `scripts/check: passed`. The steps are the
lint, tests and build commands from the table, each with its own `workflow-lock` (`--need <name>` for a shared resource), and
the files that trigger each are the ones named in "what the lint and tests are for"; a change to `scripts/check` itself
sets every flag. Where a copy of the project runs that the lead keeps current (a service, a dev server), also write
`scripts/up` in the shape of `/home/norpie/repos/dc/ky-group/ky-bi/scripts/up`: it refuses to run in a worktree, rebuilds
under `workflow-lock --build`, restarts the units and waits until each answers, exiting 1 with the log's path if one
doesn't. Ask the user whether such a copy exists. Add the `workflow-land` rows (and `scripts/up`, when written) to the
command table, as in the template. Commit the scripts on a branch, run `workflow-land --check` there once for real, and
land it with `workflow-land <branch>`; they don't go straight to `main`.

Put the questions in one `AskUserQuestion` call where they fit (up to four), with what you found as the first
option of each. Remove each placeholder once filled, so `check.py` stops reporting it.

## 3. Converting a copy

The repo has the workflow's rules written into its own `AGENTS.md` (and often `LEAD.md`, agents, a hook and
tool scripts), copied before the import existed and changed since. Keep the repo's own part, and sort every
other rule.

1. Move a stand-alone `CLAUDE.md` to `AGENTS.md` and link it, if that's how it is.
2. Split the repo's `AGENTS.md` and `LEAD.md` into their rules (a bullet or a paragraph each) and match each to
   `RULES.md` or the shared `LEAD.md`:
   - **The same rule**, worded alike or saying the same thing: drop it from the repo without asking.
   - **Only in the repo, about the repo** (its commands, files, devices, crates, data): keep it, without
     asking.
   - **Everything else** (a shared rule the repo changed, or a general rule the repo learned): the user marks
     it **shared** (it goes into `RULES.md` or the shared `LEAD.md`, replacing the old version if there is one),
     **project** (it stays in the repo's file) or **drop**. Ask in `AskUserQuestion` calls of up to four
     questions, each naming the rule, quoting the two versions short, and saying which you'd pick and why; the
     user's answers are final.
3. Write the repo's `AGENTS.md` in the template's shape (`~/.claude/workflow/AGENTS.md`): title, the line
   `@~/.claude/workflow/RULES.md` as long as the repo holds its own notes, project paragraph, read-first, commands, project rules, shared resources. The project's `LEAD.md` keeps only what is the
   repo's own, with a first line saying it adds to `~/.claude/workflow/LEAD.md`; if nothing is left, delete it.
4. Project agents under `.claude/agents/` that `check.py` reports as `override`: show the user the diff against
   the shared one (`diff ~/.claude/agents/<name>.md .claude/agents/<name>.md`) and ask per agent: drop it (the
   shared one is used), keep it as an override (say what it changes), or carry its change into the shared one.
   Project agents with names of their own stay.
5. Drop the repo's own landing steps (its rebase, test and merge commands in `AGENTS.md` and `LEAD.md`) and write
   `scripts/check` (and `scripts/up`, renaming an existing `scripts/up.sh`) as in section 2; landing goes through
   `workflow-land` from then on.
6. Delete the copies of the hook and of `tools/checkin.sh` and `tools/lock.sh`, and point the notes at
   `workflow-checkin` and `workflow-lock`. Remove `hooks` entries for the old hook path from the repo's
   `.claude/settings.json` or agent frontmatter if any remain.
7. Run `check.py` again; only the `override` lines the user chose to keep may remain.

Changes to the shared files (`RULES.md`, the shared `LEAD.md`, a shared agent) are made in a worktree of
`/home/norpie/repos/claude` (`git -C /home/norpie/repos/claude worktree add -b worktree-<name>
.claude/worktrees/<name> main`), committed there, and left for that repo's lead to land: name the branch in the
report. Keep `RULES.md` free of anything that names one repo's files or devices, apart from the incident a rule
cites.

## 4. Finish

- Commit the repo's changes with explicit paths, in the repo's commit style (Conventional Commits unless its
  notes say otherwise), with no attribution lines: one commit for the install or conversion. Don't push.
- Report: what was installed or converted, the questions and the user's answers in a line each, the commits
  (and the branch in `/home/norpie/repos/claude` if shared files changed), and what `check.py` still reports and
  why.
- A repo whose sessions are running keeps the notes they loaded: say to restart them.
