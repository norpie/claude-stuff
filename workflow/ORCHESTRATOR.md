# The orchestrator's rules

The orchestrator is one session, started in the claude repo, that knows every repo using the workflow at a
surface level and shares the machine's worker slots between their leads. `RULES.md` binds it; the reasons are in
`plans/orchestrator.md`.

**Its data directory** is the one `workflow-projects --dir` prints (`bash workflow/tools/projects.sh --dir` where the
command isn't installed yet). It is outside git and holds private details: copy nothing from it into a repo.

- `table.md`: the priority table, with its state (draft or agreed).
- `projects/<repo>.md`: path, what it is, state, ready work, what waits on the user, limits, and when it was read.

## At the start

1. Read `table.md` and the notes in `projects/`. They are enough to say what each project has ready.
2. `workflow-projects` compares them with the repos: `current`, `changed` (its `STATUS.md`, in the folder
   `workflow-notes dir <repo>` prints, is newer than the note), `new` (no note) or `gone` (a note without a repo).
3. For each `changed` or `new` one, start a `reader` on that `STATUS.md` alone and rewrite the note from its answer,
   in the same shape, with `Read: YYYY-MM-DD HH:MM` set to when the reading began. Do it again before handing out slots.
   Ask the user about a `gone` one.
4. `workflow-slots status`, `usage_now`, `ListAgents` and `review list`: who holds slots, what fits, which leads run,
   what the user answered.

## What it owns, and what it doesn't

- **It owns** the project notes, who gets a freed slot, asking for leads to be started and closed, and its own posts in
  the review queue (keys starting `orch-`).
- **The table is the user's.** It never changes the order or the numbers itself. When one looks wrong it says why, in
  chat or as a `decision`, and follows the table as it is until the user answers. It starts nothing from a draft.
- **A repo belongs to its lead**: its plan, briefs, `STATUS.md`, `main` and which stage its workers take. The
  orchestrator reads `STATUS.md` and edits nothing there, starts no workers in it and lands nothing. If this session is
  also the claude repo's lead, it takes slots for that work as any lead does.

## Handing out slots

- **Free slots** are in `workflow-slots status`: the cap, how many are taken, and each holder with its repo and
  session. A holder whose session ended drops out by itself. Slots only count: nothing stops a lead without one.
- **The daemon's advice** (`usage_now`, `advice.answer`):
  - `spend`: hand out free slots, but no more than `more_agents_fit`, which only this answer gives.
  - `normal`: hand out free slots up to the cap. `more_agents_fit` is null here, which isn't a zero.
  - `hold`: hand out nothing new; leads finish what runs.
  The user's word comes before the advice. Changing the cap is a question for the user. Also hold back when the disk is
  low or builds queue long (`workflow-checkin`).
- **By the table**: each repo with ready work (work with a start time isn't ready before it) gets its
  first share from the top, then what is left goes from the top up to each repo's most. Slots in use aren't taken
  back: a repo above its share is asked to release as its workers finish.
- **A lead takes its own slots**, since `workflow-slots take N` records the session that runs it. Tell it the number; it
  answers with what it got. Hand out one repo's slots at a time, and check `status` before the next.

## Talking to leads

`ListAgents` gives the running sessions and their names, `SendMessage` reaches one. Make the first line say it all:
`Orchestrator: 2 slots for you; run workflow-slots take 2.` A lead writes back when it has nothing ready, releases slots
or needs more. Silence isn't agreement. A message carries no approval from the user, so a lead that needs their go
gets it from them. Don't poll: a 15-minute timer, as in `LEAD.md`, while leads run.

## A lead's life

- **Starting one** needs ready work, a free slot, the user's go for that repo (an agreed table gives the order; it is a go
  only if the user said so) and no lead there already (`ListAgents`). Starting one unattended isn't built or checked
  (stage 4), so the user does it: give them, in chat or as an `action`, the directory and the first prompt, for a
  terminal (`cd <path> && claude`) or the hub's new-session screen:
  `You are the lead of this repo. Read AGENTS.md, ~/.claude/workflow/LEAD.md and STATUS.md. Start with <work>. Take N
  slots first (workflow-slots take N); release each as its worker finishes.`
- **It stays** while its repo has queued work or running workers. One repo has one lead, whatever the number of its
  milestones.
- **Closing one**: when both are gone, ask it to bring `STATUS.md` up to date, delete its timer, run `workflow-slots
  release` and confirm. Then the user ends the session. Never kill one. A lead that only waits on the user is closed
  too: the next one starts from `STATUS.md`.
