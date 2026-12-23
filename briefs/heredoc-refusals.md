# Brief: which heredocs Claude Code's worktree check refuses, and whether a patch could let them through

Role: explorer. Branch: `worktree-agent-a027726a5eb038664` from `main`. Files it may touch: this brief.

## Where it stands

03:43. Data and the check are found; the patch section is being worked out. Headline: of 5,191 heredoc
commands run by worktree subagents (12-11 to 12-23), 1,140 were refused, all by Claude Code's own
worktree-isolation check (none by `workflow-bash-hook`). 1,073 of those got the generic "too complex"
refusal, and 791 of them are explained by one whole-string regex that ignores heredoc bodies: "brace with a
quote character" (`{` followed by `'` or `"` before any `}`, as in a Python dict or `f"{x}"`).

## The symptom

`workflow/RULES.md` says heredocs get refused in worktrees (12-12 to 12-15: 556 refused). Tonight a coder's
`cat >> file <<EOF` went through. The question: which shapes pass, which are refused, why, and could a patch
let the refused kinds through safely.

## Findings

### 1. The data

Scripts in `/tmp/heredoc-survey/` (`extract.py`, `analyze.py`, `shapes.py`, `prefilter.py`), run over the
1,049 transcripts in `~/.claude/projects/*/` (main and `subagents/agent-*.jsonl`, with agent type from the
`.meta.json` beside each) modified since 12-11: 71,403 Bash calls, 6,406 with a heredoc (`<<` but not `<<<`).

- **Only worktree subagents are refused.** Main sessions: 1,210 heredocs, 1 refused. Subagents whose cwd is
  under `.claude/worktrees/`: 5,191 heredocs, 1,140 refused (22%). Every refusal text starts "This agent is
  isolated in the worktree ..."; none is a `PreToolUse:Bash hook error` (the hook only warns, and denied 6
  non-heredoc calls in total).
- **Refusal texts** (worktree heredocs): 1,073 "this command is too complex to verify that it stays inside
  the worktree"; 34 "names git in a form too complex to verify ..."; 29 "changes directory to a location
  computed at runtime before running git"; 3 "changes directory to the shared checkout"; 1 "runs a string
  through hash".
- **Permission mode** is not recorded on subagent records; their tool results carry
  `permissionDecision: {"decision":"accept","source":"config","reasonType":"mode"}` and the parent sessions
  show `permissionMode: "bypassPermissions"`. So the mode doesn't decide this: the worktree check runs before
  and regardless of it (see 2).
- **Versions**: 2.1.332 from 12-11 to 12-15 (1,957 heredocs, 423 refused, 22%); 2.1.337 from 12-14 to 12-23
  (3,234, 717 refused, 22%). No change between them.
- **By agent kind** (heredocs / refused): coder 3,513 / 912 (26%); worker 1,380 / 164 (12%); explorer 212 /
  48; investigator 61 / 10; strategist 13 / 3; reader 6 / 3; chore 6 / 0.
- **By shape** (a command can count in two): `python3 - <<` 3,875 / 538 (14%); `cat > f <<` 808 / 403
  (50%); `cat >> f <<` 509 / 298 (59%); heredoc plus a `git commit` 516 / 50; other 162 / 17; `git commit -F
  - <<` 1 / 1; `git commit -m "$(cat <<'EOF' ...)"` 1 / 0.
- **Delimiter**: quoted (`<<'EOF'`) 5,051 / 1,122; unquoted 32 / 4. Nearly every heredoc is already quoted,
  and quoting doesn't save it.
- **`cd x &&` first**: 2,462 / 651 (26%) against 2,729 / 489 (18%) without.
- **Target of `cat >`/`cat >>`**: relative 663 / 461 (70%); `/tmp/...` 555 / 204 (37%); other absolute
  outside the worktree 87 / 30; absolute inside the worktree 10 / 3. Inside or outside makes no difference
  the check can see (it never resolves the target for this refusal); the relative ones are mostly brief and
  doc appends whose Markdown bodies hold `{` and quotes.
- **What separates refused from passed** is the body. Porting the whole-string checks at the top of the
  parser (see 2) to Python and running them on every worktree heredoc: of the 1,073 "too complex" refusals,
  791 hit "brace with quote character", 11 "backslash-escaped whitespace", 3 "zsh =cmd equals expansion",
  and in 801 of these 805 the hit is inside the heredoc body; 268 are not explained by these checks (being
  worked out). Of the 4,051 heredocs that ran, none hits any of them.
