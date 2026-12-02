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
