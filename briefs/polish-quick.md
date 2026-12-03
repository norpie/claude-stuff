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

The test phone is a Galaxy Note20 Ultra (Android 13, SDK 33), adb over Wi-Fi at `192.168.0.107:5555` (it was `R5CN807MWEY` on USB), on a charger for the night.
Run every adb command, `claude-app-install` included, with `ANDROID_SERIAL=192.168.0.107:5555` (or `-s`): the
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
