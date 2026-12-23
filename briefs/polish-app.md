# Brief: the app's polish leftovers (`polish`, Left open)

Role: worker. Branch: `worktree-polish-app` from `main`. Files it may touch: `crates/claude-app/`,
`crates/claude-usage-app/`, `crates/claude-transcript/` only for item 3, `docs/code.md` (their lines), this brief, log
lines and Left open in `plans/polish.md`. Not `crates/claude-hub/` or `plugins/`: the `midturn-rows` worker is there.

## Where it stands

Not started (06:24).

## What has to exist

Read `plans/polish.md` (Left open, and the entries 28-37 it names), then the code each item points to. The items, each
fixed with its cause, or explained and left open:

1. **Keyboard focus** (from 37): when a physical keyboard connects while the composer has the focus, the focus can jump
   to the Back button, so letters are lost and Enter goes back (Note20, Samsung keyboard).
2. **Back after a display-size or density change** (from 28): Back leaves the app because Wry's back callback isn't
   registered again when the activity is recreated.
3. **SendMessage's raw JSON** (from 29): opening a SendMessage call to an agent shows the tool's raw `success` JSON.
4. **The desktop usage window** (from 31): its chart runs over the cards under 520 px wide or at 560 px tall.
5. **Queue files** (from `attach`): clear the app's `queue-files` cache (when, and how much it may hold); a queue
   thumbnail crops to a square; home rows show no file count.

Every app change is checked on the Note20 (`workflow-lock --need note20`, `ANDROID_SERIAL` set) before it lands, with
screenshots in this brief's folder; never on the user's own devices. Hold the phone only while running, and pair it
with a test hub of your own, putting its settings back afterwards.

Write your Steps before code; coders build them. `workflow-land --check` before reporting.

## Steps

## Findings
