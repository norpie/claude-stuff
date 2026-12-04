# Brief: `polish` items 1, 4 and 8: hint prose, the scrollbar, the queued prompt shown twice

Role: worker. Branch: `worktree-polish-quick` from `main`. Files it may touch: `crates/claude-app/ui/` and
`crates/claude-app/src/` except `lib.rs` (another worker adds a background service there). Not
`crates/claude-app/gen/`, `crates/claude-hub/`, `plugins/`, `docs/code.md`, `STATUS.md` or `plans/`.

## The symptom

Three of the user's items from using the app (`plans/polish.md`, items 1, 4, 8; decision 2 there):

1. **Hint prose out.** States should show by look (a tag, colour, icon), not sentences explaining them. The
   user named the orange "Queued: runs when the current turn ends" under the composer
   (`ui/transcript.js` ~line 506) and said it happens in other places too. Go through the whole UI for text
   of that kind (explanations of what will happen, how something works, reassurance) and remove or replace
   it with a short label or visual state. Keep error reasons and real content (a refusal's reason, an empty
   state's one or two words). List what you changed in Findings so the user can review it.
4. **No scrollbar**, anywhere, always (transcripts, lists, the usage screen, pickers), in both themes.
8. **A queued prompt shows twice.** A prompt sent while a turn runs shows as a queued user message; when it
   is actually submitted the real user row arrives too, and the queued one stays: User (queued) "hi",
   Claude's tool calls, User "hi". Once the real row arrives (or the command is `done`), the queued one
   gives way to it, in the place the real one belongs. Find the cause first (app state, or how the hub's
   command state and rows relate: `briefs/done/hub-s5-actions.md` says a queued prompt is marked `done`
   at the first main `turn.start` with its text) and fix it where it belongs; if it needs the hub, stop and
   say so rather than editing it.

## The evidence

`crates/claude-app/` (`docs/code.md` has the map), `briefs/done/app-s4-actions.md` (the composer and
command states), `briefs/done/app-s3-transcripts.md`.

## Testing on a phone

The test phone is a Galaxy Note20 Ultra (Android 13, SDK 33), adb over Wi-Fi at `192.168.1.19:5555` (it was `R5CN807MWEY` on USB), on a charger for the night.
Run every adb command, `claude-app-install` included, with `ANDROID_SERIAL=192.168.1.19:5555` (or `-s`): the
user's own S24 must never be touched. It has no hubs paired; pair it only with temp hubs of your own (own
socket, port and state dir, the mod switched off in test sessions with `enabledPlugins: {"hub@claude-stuff":
false}` beside `--plugin-dir`), and don't touch the user's `claude-hub` service, its paired devices or their
sessions. Screenshots with `adb exec-out screencap -p`. Package lists need `--user 0` (a Secure Folder is
user 150). Build the APK with `nix develop .#android -c claude-app-apk` from your worktree.

**The phone is shared by three workers tonight**, and every install replaces the same app. Hold the lock for
the whole of each phone session (install, pair, check, screenshots), and keep sessions short:
`flock /tmp/note20.lock -c '<your commands>'`, or for a longer interactive spell take it with
`exec 9>/tmp/note20.lock; flock 9` in one shell and release it by closing that shell. Install your own build
at the start of each session, since another worker's may be on it; remove the temp hubs you paired before
releasing. Do builds and everything else outside the lock.

## What a good answer looks like

On the Note20 against a temp hub with a live session: no explanatory sentences left (list them), no
scrollbar anywhere, and a prompt queued during a turn shows once after it runs, with a test for #8's logic.
Lint and tests pass. Findings: what you changed, screenshots' paths if useful, what the user should look at.

## Findings

### #8, the queued prompt shown twice (00:30)

- Cause, in the app: `Commands::place` (`src/commands.rs`) let a prompt command give way to its row
  ("You · from this phone") only once the hub had marked it `done`. The mod marks a queued prompt `done` at the
  first main `turn.start` with its text (`plugins/hub/hooks/register.ts`, `promptStarted`), or when its submit
  resolves after the turn it waited behind. Until then the command item stayed beside the real row. The user's
  order (queued item, tool calls, real row) fits the row arriving while the hub still had it `queued`. Not
  reproduced live (see "On the phone"): in both tries the hub said `done` as the prompt's turn started.
- Fix (app only): a prompt command the hub has heard of and hasn't refused now marks the first row after its
  place with the same text, whatever its state; a refused one never ran, so a row with its text is someone
  else's. The composer's count of waiting prompts is now taken from the placed items
  (`commands::waiting_prompts`), so a prompt whose row came no longer counts as waiting. Test:
  `a_queued_prompt_gives_way_to_its_row`. No hub change needed.

### #4, scrollbars

`* { scrollbar-width: none }` and `::-webkit-scrollbar { display: none }` in `ui/style.css` hide the bars of
element scrollers (the transcript, code blocks, textareas, tabs). That wasn't enough: on the phone the usage
screen still showed a bar while scrolling, because the home, usage, pair and new-session screens scrolled the
document itself, and Android's WebView draws the document's scrollbar natively, out of CSS's reach. Now
`html, body` are fixed at the window's height with `overflow: hidden`, and each `.screen` scrolls inside
itself (`overflow-y: auto`; its children don't shrink); the two `window.scrollTo(0, 0)` calls on a route
change (`ui/app.js`, `ui/start.js`) reset the screens' `scrollTop` instead.

### #1, hint prose: what changed (for the user to review)

Composer (`ui/transcript.js`, `ui/index.html`):
- Under the composer: "A turn is running: a prompt waits until it ends." and "N prompts waiting." become
  "N queued" (orange while busy), shown only when prompts wait; the session's busy dot in the title bar and the
  placeholder "Queue a prompt" show the running turn.
- Note mode: "A note this agent reads at its next step. It may set aside what goes beyond its task." removed.
- Off reasons (placeholder): "The machine is offline." to "Machine offline"; "The session isn't connected to
  its hub." to "Session not connected".
- Stop confirmation: "It can't be undone. A shell command the turn is running keeps going in the background."
  removed; "Stop the running turn?" with its two buttons stays. (The background Bash caveat is gone with it:
  the user should say if they want that back as a tag.)

Command items (`commandStatus`), dot colour unchanged:
- pending "At the hub, waiting for the session to take it" to "At the hub"; delivered "The session has it" to
  "Delivered"; queued "Queued: runs when the current turn ends" to "Queued"; abort done "The turn stopped" to
  "Stopped"; note done "Delivered: the agent sees it at its next step" to "Delivered"; refused "Not carried
  out: reason" to "Refused · reason"; lost "No word back: reason; it may still run" to "Lost · reason".

Questions:
- States: "Waiting for your answer" to "Open"; "Answered in the terminal" to "Answered in terminal";
  "Dismissed: the turn was stopped" to "Dismissed"; "No longer asked" to "Withdrawn".
- After answering: "Sent: the session has your answer." to "Sent"; "Not sent: it was answered in the terminal
  first." to "Not sent · answered in terminal"; "Not taken by the hub (x)." to "Refused · x"; "The machine is
  offline; the answer can go once it is back." to "Machine offline".

Transcript:
- "This session is no longer on the hub." to "Session gone from the hub"; "Earlier messages load once the
  machine is back online." to "Machine offline"; "Nothing from this agent yet." / "Nothing in this session
  yet." to "Nothing yet"; "Cut at 8,000 characters by the hub." to "Cut at 8,000 characters".
- Notices from `src/transcript.rs`: "Conversation compacted: it went on from a summary" to "Compacted";
  "N events from the session were lost on the way" to "N events lost".

Home and pairing (`ui/app.js`, `ui/index.html`):
- Empty board: "Pair a machine's hub to see its sessions and agents here." and "Sessions started with the
  hub's mod show up here." removed (the heading and button stay).
- Link toast "Opening the session once its machine is connected…" to "Waiting for its machine…".
- Pair screen: "On the machine, run `claude-hub pair`, then scan the code it prints." to just the command
  `claude-hub pair`; "Or paste the text printed under the code:" to "Or paste"; the scanner's "Point the camera
  at the code `claude-hub pair` printed." removed; "The camera permission was refused; allow it in the app's
  settings, or paste the text." to "Camera permission refused".

New session (`ui/start.js`):
- "Starting sessions is off on that machine: its hub has no roots in its config." to "No roots in the hub's
  config" (and "No roots in <machine>'s hub config").
- no_hello "The session hasn't reported to the hub in time. It still opens here if it comes up." to "No word
  from the session yet".
- "This start isn't known any more (the app restarted). If it came up, it is on the board." to "Start unknown:
  the app restarted"; lost "The hub restarted before the session came up. If it started, it shows on the
  board." to "The hub restarted"; "<machine> is offline; this picks up when it is back." to "<machine>
  offline"; step notes "answer it in the terminal" to "answer in the terminal", "the hub trusted the folder" to
  "trusted".

Usage (`ui/usage.js`): "Usage is unavailable: no machine sent figures. Each machine's reason is below." to
"Usage unavailable" (the reasons stay in the machines list).

Kept: error reasons (folder, start and older-page refusals, the `REASONS` table), step labels, empty states of
a few words ("No open questions.", "No reading yet."), "Loading earlier messages", "No result yet."/"No
output." on a tool.

### On the phone (00:44 to 01:08, Note20 over Wi-Fi, 192.168.1.19:5555)

Temp hub `claude-hub serve --mod-socket /tmp/pq/mod.sock --state-dir /tmp/pq/state --listen 0.0.0.0:47971
--machine pq-test`, one haiku session in tmux from `/tmp/pq/scratch` with `--plugin-dir` this worktree's
`plugins/hub`, `CLAUDE_HUB_SOCKET`, the `hub@claude-stuff` plugin off, a no-op `claude-notify` on `PATH`.
Paired by typing the payload with `adb input text`. The Samsung keyboard puts a space after the `?`, which
makes the app say "unsupported pairing payload version"; deleting that one space fixed it. Two sessions under
the lock, the temp hub removed in the app before each release. Screenshots in `/tmp/pq/shots/` (not kept).

- **Queued prompt, parallel tool calls:** KIWI sent while the turn ran two `work.sh` calls: "Prompt from this
  phone", "Queued" tag, "1 queued" under the composer. After the turn: pending, delivered, queued, then done
  as its turn started. It showed once, as "You · from this phone", with the reply after it.
- **Queued prompt, sequential tool calls:** MANGO sent during the first of two sequential `work.sh` calls. The
  terminal showed it waiting from the first call onwards, but it ran as its own turn after DONE2, and the hub
  said `done` then. It showed once.
- So both tries took the path the old code already handled (`done` before or with the row). The user's case,
  a row arriving while the hub still says `queued` (or never says `done`), wasn't reproduced. The unit test
  covers the fix, but it hasn't been seen live. A queued prompt whose text Claude Code changes (merged with a
  second queued one, or rewritten by a hook) would still show twice, since the row's text no longer matches.
- **Scrollbars:** with the first build the usage screen showed a native bar while scrolling. With the
  screen-scroller change, nothing showed on usage or the new-session folder list while scrolling, in dark and
  in light (system night mode switched off and back on). A faint mark at the right edge, around a third of the
  way down, shows in every screenshot, scrolling or not: likely the Samsung Edge panel handle, not the page.
- **Prose:** seen on the phone: the pair screen (`claude-hub pair`, "Or paste"), the empty board, "Nothing
  yet", "Queued" and "1 queued", "You · from this phone".

Teardown: the tmux session and the hub (PID 2678520) stopped; nothing from `/tmp/pq` left running.

### What the user should look at

The list of changed strings above (in particular, the stop confirmation no longer warns that a running shell
command keeps going), and a scroll through each screen. The empty pair screen now shows only the command.

### Open

- #8's original case not reproduced live. If it comes back, note the prompt's text and the hub's log line for
  the command (`command <id> in <session>: <state>`).
- A queued prompt whose text changes on the way still shows as a command item beside its row.
