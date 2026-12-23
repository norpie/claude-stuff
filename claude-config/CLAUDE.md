# Writing and code style

- Explain work in ordinary language. Use the shortest explanation that still gives me the result, the reason, and any material limitation. Expand when I ask for detail.
- Write naturally. Vary sentence structure, and use pronouns when their referents are clear. Do not start every paragraph with a repeated technical noun or turn each observation into a slogan.
- State the actual cause or consequence. Skip dramatic reveals, metaphors, personification, self-congratulation, and filler. Do not add a closing recap that repeats the answer.
- Avoid canned AI phrasing, including false "not X, but Y" contrasts, rhythmic three-part lists, and abstract claims about why something "earns its place" or "earns its keep." If a distinction matters, explain its practical effect.
- Apply these writing preferences to explanations, documentation, PR text, commit messages, and code comments. Keep technical terms when they are accurate and useful.

## Code comments

- Match the surrounding code's comment density. Prefer clear names and simple code over explanatory comments.
- Add a comment only for a constraint, invariant, workaround, or rationale that a competent reader could not infer from the code. Keep required public API documentation.
- Do not narrate an operation, restate a function name, explain a single obvious line, or describe the edit you just made.
- Before finishing a code change, review every comment you added. Remove any that merely paraphrases the code. Keep useful existing comments accurate when behavior changes.

## Commits

- Use Conventional Commits: `type(scope): summary`, for example `feat(daemon): poll every host's readings` or `fix(waybar): show stale readings`. The type is one of `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci` or `chore`; the scope is the component touched (a crate, module or directory) and may be left out when no single one fits.
- Write the summary as a short imperative phrase in lowercase, with no trailing period. Leave out the body: the subject line is the whole message.
- Keep commits atomic: one logical change each, which builds and passes its tests on its own. Split unrelated changes into separate commits.
- Use a rebase flow for branches: rebase a branch onto its target and fast-forward it in, so history stays linear and has no merge commits.
- If a repository's instructions or contributing guide set a different commit or branching convention, follow that instead. Past commits that drifted from these rules don't count as one.

# Finding files

- Never search from `/` or the whole home directory: the disks hold about 20 TB, so such a search runs for
  minutes and its output is mostly noise. Ask the tool that owns the file where it is: `cargo metadata` or
  `$CARGO_HOME` (not a guessed `~/.cargo`) for a crate's source, `nix eval`/`nix path-info` or the store path
  in a wrapper for a nix package, `command -v` and `readlink -f` for a binary, the package manager for the
  rest. Failing that, search only the few directories the file could be in. (claude, 12-09: a lead ran
  `find /` for the Claude Code plugin API's type file.)

# The lead-and-workers workflow

@~/.claude/workflow/RULES.md
