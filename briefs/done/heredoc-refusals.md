# Brief: which heredocs Claude Code's worktree check refuses, and whether a patch could let them through

Role: explorer. Branch: `worktree-agent-a027726a5eb038664` from `main`. Files it may touch: this brief.

## Where it stands

Done (03:53), nothing applied. All 1,140 heredoc refusals (12-11 to 12-23) came from Claude Code's worktree
guard, none from `workflow-bash-hook`. Running the installed 2.1.337 parser on every recorded command reproduces
all 1,107 "too complex" refusals with the right reason. Two causes account for 994 of them. One whole-string
regex fires on `{` followed by a quote inside heredoc bodies (791). A parser bug loses the heredoc body when
`X && cat > f <<'EOF'` puts the redirect before `<<` (203). Three same-length patches (below) would let 1,028
of the 1,073 generic refusals through in a scratch copy of the parser. Open: a real run on a patched build.

## The symptom

`workflow/RULES.md` says heredocs get refused in worktrees (12-12 to 12-15: 556 refused). Tonight a coder's
`cat >> file <<EOF` went through. Which shapes pass, which don't, why, and could a patch let them through.

## Findings

### 1. The data

Scripts are in `/tmp/heredoc-survey/` (`extract.py`, `analyze.py`, `shapes.py`, `compare.py`; `/tmp` is
scratch). They ran over the 1,049 transcripts in `~/.claude/projects/*/` modified since 12-11, both main
sessions and `subagents/agent-*.jsonl` (agent type from the `.meta.json` beside each): 71,403 Bash calls,
6,406 of them with a heredoc (`<<`, not `<<<`).

- **Only worktree-isolated subagents are refused.** Main sessions had 1,210 heredocs, 1 refused, including 66
  run with a cwd inside a worktree. Subagents in `.claude/worktrees/` had 5,191, of which 1,140 were refused
  (22%). Every refusal starts "This agent is isolated in the worktree ...". The hook only warns, and it
  denied 6 non-heredoc calls in the period.
- **Refusal texts**: 1,073 "this command is too complex to verify that it stays inside the worktree"; 34
  "names git in a form too complex to verify ..."; 29 "changes directory to a location computed at runtime
  before running git"; 3 "changes directory to the shared checkout"; 1 "runs a string through hash".
- **Permission mode doesn't matter.** Subagent records have no `permissionMode`, but their tool results carry
  `permissionDecision: {"decision":"accept","source":"config","reasonType":"mode"}`, and the parent sessions
  are `bypassPermissions`. The guard runs at exec time, after the permission decision (see 2).
- **Versions**: 2.1.332 from 12-11 to 12-15 (1,957 heredocs, 423 refused) and 2.1.337 from 12-14 to 12-23
  (3,234, 717 refused). Both refuse 22%, and the 2.1.337 parser reproduces the 2.1.332 outcomes too.
- **By agent** (heredocs / refused): coder 3,513 / 912 (26%), worker 1,380 / 164 (12%), explorer 212 / 48,
  investigator 61 / 10, strategist 13 / 3, reader 6 / 3, chore 6 / 0.
- **By shape** (a command can be in two): `python3 - <<` 3,875 / 538 (14%); `cat > f <<` 808 / 403 (50%);
  `cat >> f <<` 509 / 298 (59%); a heredoc plus `git commit` 516 / 50; `git commit -F - <<` 1 / 1;
  `git commit -m "$(cat <<'EOF' …)"` 1 / 0; other 162 / 17.
- **Delimiter**: quoted 5,051 / 1,122, unquoted 32 / 4. Almost every heredoc is already quoted, and quoting
  doesn't save it.
- **`cd x &&` first**: 2,462 / 651 (26%), against 2,729 / 489 (18%) without.
- **Target of `cat >`/`>>`**: relative 663 / 461, `/tmp/…` 555 / 204, other absolute 87 / 30, absolute in
  the worktree 10 / 3. The guard never resolves the target for these refusals. Relative targets are refused
  more because they are mostly appends to briefs and docs, whose Markdown bodies hold `{` and quotes.
- **Why tonight's `cat >> file <<EOF` passed**: it was a single command whose body had no `{…'`. Run like that,
  `cat >> f <<'EOF'` passes (see the table in 2).

### 2. The check

The installed binary is `/nix/store/x631mw787z4gfqdfrvb12c1lizc63zq6-claude-code-patched-2.1.337/bin/.claude-wrapped`.

- **Where it runs**: the shell exec function (source near byte 365,520,853) does `if(Ts){…}`, where `Ts` is the
  agent's isolation root, so only isolated agents are checked. For bash it calls
  `judgeBgWorktreeCommand(await kk(e), e, cwd, Ts, …)` inside `QYe`, which turns off the parser's "misreading"
  and nested-command extras. A non-null verdict becomes the tool error. Neither the mode nor the allow rules
  are consulted.
- **The verdict** (`Tn`, exported as `judgeBgWorktreeCommand`, module at byte 385,211,229; its refusal string
  is at 385,224,080): when the parse result is not `simple`, the command is refused as "too complex" if
  `nodeType` is unset, `PARSE_ABORT` or `ERROR`, or the result is `differential` with a `nodeType` other than
  `heredoc_redirect|concatenation|word|string`. Otherwise it is refused as "names git" when `/git/i` matches
  anywhere in the command, heredoc bodies included (so "digit" and "gitignore" count). If neither holds, it
  passes. Simple results go to the per-command cd/git checks, which never read heredoc bodies: `bash <<'EOF'
  git push EOF` parses as plain `bash`.
- **The parser** is Claude Code's own JS bash parser, not tree-sitter: `kk`/`Gt` are in the module at byte
  354,295,441 (it imports `/$bunfs/root/chunk-xcya31xh.js`), and the tokenizer and tree builder are in
  `chunk-1nz0cc3r` at 354,210,687. Those two modules, cut from the binary, load in `node` with stubs for 11
  tiny imports (`/tmp/heredoc-survey/mods/`, `run.mjs`). Feature gates take their defaults, since none of the
  parser's gates is in `~/.claude.json`. Run on all 5,191 worktree heredocs, its verdict matches every
  refusal (1,073 too complex and 34 names-git) and all 3,890 simple runs. The only miss is 1 that ran but is
  predicted names-git.
- **The causes of the 1,073 "too complex"**:
  - 791: **"Contains brace with quote character"**. `Gt` tests `/\{[^{}]*['"]/` on `cn(e)`, the whole command,
    before parsing. `cn` blanks braces inside quotes but doesn't know heredocs, so any body with `{` followed by
    a quote before the next `}` is refused. That covers a Python dict `{'a': 1}`, JSON, Rust `{ "x" }`, and
    Markdown. A bare `f'{y}'` passes.
  - 203: **a heredoc body outside the tree** ("Parser skipped input between top-level statements" 193, "did not
    consume trailing input" 10). For `cat > f <<'EOF'`, the builder orders the children as
    `[command, heredoc_redirect, file_redirect]`. When such a command is the right side of `&&`/`||`
    (`Ft`), `|` (`yt`) or `!` (`V`), the redirects are hoisted over the whole list, and the new node ends at its
    last child's end, which is `> f`, not the body's end. So `true && cat > f <<'EOF'` and
    `x && python3 - > out <<'EOF'` are refused. `x; cat > f <<'EOF'`, `x && cat <<'EOF' > f` and
    `x && python3 - <<'EOF'` pass. This is why `cd x &&` raises the refusal rate.
  - 52: **over 10,000 characters** (`Dt=1e4` in `DW`; "Parser aborted"). Another 71 of the brace cases are also
    over the limit.
  - 13: "Text after the heredoc start on the same line" (`cat > f <<'EOF' && echo ok`).
  - 11: "Contains backslash-escaped whitespace" (a body line ending `foo\` or holding `a\ b`).
  - 3: "Contains zsh =cmd equals expansion" (a body with ` =word`).
- **Unquoted bodies with `$VAR` or `$(…)`** come back `heredoc_redirect` / differential, which the guard lets
  through. That is why the 32 unquoted heredocs are refused no more often than quoted ones.

### 3. A patch (not applied)

The fragments were checked in the scratch copy (`/tmp/heredoc-survey/p123.json`, `patchmods.py`). Each `old`
occurs once in the installed binary, all in the source region (`count.py`). The modules touched are
`chunk-1nz0cc3r` (patch A) and `chunk-xcya31xh` (B and C), so `apply.py` would zero two bytecode pointers.

- **A, `hoist-*`** (fixes the 203): end the hoisted node at the inner statement's end, which already covers the
  heredoc body. Count 1 each:
  - `n=u(e,"redirected_statement",f.startIndex,d.endIndex,[f,...l])` → `…,i.endIndex,…`
  - `p=u(e,"redirected_statement",b.startIndex,h.endIndex,[b,...d])` → `…,l.endIndex,…`
  - `return u(e,"redirected_statement",l.startIndex,f.endIndex,[l,...a])` → `…,s.endIndex,…`

  Risk: low. The list form then parses exactly as the `;` form already does: the body is scanned, `dt` checks
  the heredoc, and the redirect attaches to the last command. The parser is shared with ordinary permission
  checks, so in default mode these commands get the normal per-command prompts instead of "too complex".
- **B, `mask-quoted-bodies`** (fixes most of the 791, plus the 11 and the 3): `old` is the eight statements from
  `if(YVt.test(e))return{kind:"too-complex",reason:"Contains lone surrogate",differential:!0};` through
  `…reason:"Contains brace with quote character (expansion obfuscation)",differential:!0};` (850 bytes). `new`
  is the following, padded with 154 spaces. The order and reason strings are unchanged. Surrogates, control
  characters and Unicode spaces are still tested on the raw string. The other five tests see a copy with the
  bodies blanked:
  ```
  {let q=e;if(t&&t!==bk){let b=Buffer.from(e),f=(n)=>n.children.forEach((c)=>c&&(br(c)&&/^['"]/.test(c.children[1].text)?b.fill(32,c.children[2].startIndex,c.children[2].endIndex):f(c)));f(t);q=b.toString()}let X=YVt.test(e)?"Contains lone surrogate":tgt.test(e)?"Contains control characters":YOt.test(e)?"Contains Unicode whitespace":Mr.test(q)&&(o?crr:Dr).test(q)?"Contains backslash-escaped whitespace":ycs.test(q)?"Contains zsh ~[ dynamic directory syntax":Scs.test(q)?"Contains zsh =cmd equals expansion":sSi.test(q)?"Contains zsh <N-M> numeric-range glob":Wr.test(cn(q))?"Contains brace with quote character (expansion obfuscation)":0;if(X)return{kind:"too-complex",reason:X,differential:!0}}
  ```
  It reuses the module's own `br()`, so a body is blanked only when its heredoc is exactly
  `<<`/`<<-`, a `'…'` or `"…"` delimiter, the body starting on the next line, and the terminator, found by
  `gSi`, on the last line and nowhere earlier (also with `\`-newlines removed). Unquoted, `<<\EOF`, a second
  heredoc on the same line, text after the delimiter, and a tree that failed to parse all stay unmasked.
  Adversarial checks (`t3.json`), all still refused: `echo {'a','b'}`; a body followed by `git {'pu','sh'}`;
  a body line `EOF)`; `<<'EOF' $(foo)`; unquoted bodies; `\r` in a body; `foo\` before an `EOF` line. Risk:
  medium-low. A quoted body is literal stdin to bash and zsh, and those regexes look for word-splitting
  differences, which a body can't have. What the body feeds (`bash <<'EOF'`, `python3 -`) was never checked by
  the guard. The rewrite is 850 bytes in a function every permission check runs, so it needs a real run.
- **C, `parse-length`**: `var Dt=1e4,ur=` → `var Dt=5e4,ur=` (count 1; `Dt` is also used by `Zyi`). The
  parser's 50 ms deadline and 50,000-node budget still apply, and the longest recorded command (30,871
  characters) took 1.4 ms in node. Risk: low, at a little more parse time.
- **Effect** on the 1,073 "too complex" refusals, replayed: A alone lets 192 through. A and B let 910 through
  (886 parse `simple`, 24 too complex but passing), and 8 move to "names git". A, B and C let 1,028 through
  and leave 37: 13 text after the delimiter, 8 braces outside bodies (`{ cat <<'EOF'` groups), 7 herestring
  oddities, 4 backslash, 4 aborts and 1 zsh. Commands that parse `simple` still meet the guard's cd/git
  checks, which the scratch copy doesn't run. These are mostly `cat`/`python3` writes with no git.
- **Not proposed**: the names-git test seeing bodies affects 5 of 43, which doesn't pay for the code.
  "Text after the heredoc start" is a real parsing limit.
- **Without a patch**: write the heredoc command on its own line, not after `&&`. That avoids the 203 caused
  by the parser bug. The brace and length cases need Write/Edit.

## Open

- A real check before any of this reaches `nix/claude-code-patched.nix`: build `.#claude-code-patched` with A
  to C, then have a worktree-isolated subagent run `cd x && cat > f <<'EOF'` with `{'a': 1}` in the body, a
  20,000-character `python3 - <<'EOF'`, and the `t3.json` adversarial set. Not run, because the brief allows
  no builds.
- Whether to ship B is a judgment call for the lead and the user: it is the largest win and the largest change.
- The guard's per-command cd/git checks (`Tn`'s simple branch, which needs about eight more modules) were not
  run in the scratch copy. The pass counts above are therefore an upper bound.
