# Brief: <the problem or deliverable, in a line>

Role: <worker | chore | investigator>. Branch: `worktree-<name>` <from `main`, or from the stopped agent's
branch>. Files it may touch: <paths>.

## The symptom

<What happens, how often, since when. For a deliverable: what has to exist at the end.>

## The evidence

<Logs, runs, commits and files, each with its path. Facts, not conclusions.>

## What was ruled out, and how

- <Hypothesis>: <the run or test that ruled it out, with its path or commit>.

## What a good answer looks like

<The finding or change that would close this, and how it is checked: which tests, which run, what it must
show.>

## Steps

<Only for a large stage split between a worker and a chore; leave out otherwise. Written by the worker before
any code: numbered steps, each with the files it may touch and the check that ends it.>

## Findings

<Written by the agent as it goes: hypotheses tested and how, what it found, how sure it is and why, the
commits, and what it would do next. Someone else must be able to pick the work up from here.>
