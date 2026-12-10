# Brief: the shared rules for `workflow-lock` (`locks` stage 1, the lead's)

Agreed with the user on 2026-12-10. Lands on `main` only after the user has deployed the new `workflow-lock`: every
repo reads `RULES.md` from this checkout, and the old version takes `--build` for a command name.

1. Replace the whole "Shared resources" section of `workflow/RULES.md` with the text below, within its 180 lines.
2. Move the section's last rule (a probe, dump or profiler gets an A/B check before the queue uses it by default) to
   tandem's `AGENTS.md`, through tandem's lead.
3. In the same landing, this repo's command table takes `--build` and the Note20 goes through `--need note20`, while
   no agent uses the phone.

## The text

## The machine and shared resources

`workflow-lock` makes sessions wait for each other, across repos:

- **Builds and tests run through `workflow-lock --build`**, one-off ones too, so that a timing run can have the
  machine to itself. Start a long-running program (an app, a server) outside it. (12-06: a build in one repo
  spoiled another's timed benchmarks.)
- **Timing runs that need a quiet machine** use `--quiet`. Every build waits meanwhile, so use it only when the
  result is a time.
- **Deliberate load** (busy loops, disk writers, stress runs) goes through `--load`, which stops it after 3
  minutes. A session slowed by another's load messages that lead. (claude, 12-10: a stress test took the load to
  378 and cost another repo's worker 40 minutes.)
- **Something two sessions can't use at once** (a device, a database, a fixed port) goes through `--need <name>`,
  with the name registered in `~/.claude/workflow/resources.toml`. The user's own use may not take the lock, so
  run the status command `AGENTS.md` gives first.
- **Give the lock back between runs**: size a run to what it has to show, and release the lock while reading
  results or waiting on a timer. Agree a hold of more than about 10 minutes with the lead first. (claude, 12-04:
  one worker held the shared device for half an hour while two others waited.)
- Follow only your own runs' results, so other sessions' runs don't wake you.
