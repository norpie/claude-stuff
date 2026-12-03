# Plan: `app`, multi-agent phone app (2026-12-03)

PLAN.md's `app`: an Android app that connects to every machine's hub and handles multi-agent work better than
Remote Control.

## Where it starts

- Nothing built. The hub's protocol comes from `hub` (`plans/hub.md`); the look from the desktop usage window
  (`crates/claude-usage-app/`, `design/usage-window/`), Tauri 2 with static frontend files.
- The user has little mobile development experience; Android only, no iOS.

## Decisions

1. **What Remote Control gets wrong (user, 2026-12-03).** It centres on chatting, while the work is
   orchestration with an occasional question. It shows no subagents and their transcripts, one session at a
   time, and no single place for what waits on the user. A question locks the user into answering at once, with
   no way to read its context first. It shows the chat's name but not the repository or project.
2. **Stack (user, 2026-12-03).** Tauri 2 on Android: the desktop window's CSS and palette carry over, and the
   protocol types are Rust shared with the hub. Priorities are performance and looks; long transcripts are
   virtualized.
3. **Look (user, 2026-12-03).** The same aesthetic as the desktop usage window: Claude/Anthropic in feel, no logos.
4. **Home screen (user, 2026-12-03).** A board of every session across machines (project, branch, machine,
   state, running agents) and an inbox of open questions. A question opens inside its session's transcript, so
   the user reads the context and answers when ready.
5. **Actions, sessions, usage, alerts:** as in `plans/hub.md` decisions 6, 8, 9, 10 and 11.

6. **Transcripts (user, 2026-12-03).** Prompts, replies and agent reports in full; each tool call one line
   (tool, target, ok or failed) that expands to its input and output; thinking hidden.
7. **Build (user, 2026-12-03).** The Android SDK and NDK come from the flake (nixpkgs' androidenv); the APK is
   signed with the user's own key and installed with adb. No store.
8. **First version (user, 2026-12-03).** The board, live transcripts and questions; then the rest in the
   order of `plans/hub.md` decision 13.

## Stages

Proposed by the lead, 2026-12-03.

1. **A Tauri Android app on the phone.** The dev shell builds an APK from the flake, signed and installed with
   adb, showing a screen in the desktop window's style. Can start beside `hub` stage 1. Exit: it runs on the
   phone, built from the flake.
2. **Pairing and the board.** Scan the QR, connect to each hub by its addresses in order, the board of sessions
   and agents live. Needs `hub` stage 2.
3. **Transcripts and the inbox.** Virtualized transcripts with collapsed tools, the inbox, answering a question
   inside its transcript, the deep link from `claude-notify`'s notification. Needs `hub` stage 3. This is the
   first version the user would use. Check the keyboard inset here with the first text field (an "Other"
   answer), since stage 1 has nothing to type into.
4. **Actions, new sessions, usage**, each after its `hub` stage.

## Left open

- Nothing reconnects while the app is in the background (Android drops the socket after ~25 s), so the app
  can't notify; `claude-notify` still does. With the hub's notifications (PLAN.md).
- Removing a hub in the app doesn't revoke the device; `claude-hub clients revoke` does. Parked.
- `/compact`'s summary shows above its prompt; a gap mid-conversation isn't paged forward. Parked.
- Starts live in the app's memory; a start whose claude exits early waits until the board drops it (2 min).
  Parked.
- Usage accounts are told apart by the weekly reset time; two resetting within 10 minutes would merge. Parked.
- The fonts and palette are copies of `crates/claude-usage-app/ui/`. Parked.

## Log

- 2026-12-03 Decisions 1–8 taken with the user.
- 2026-12-03 17:35 Stage 1 started (`briefs/done/app-s1-android.md`).
- 2026-12-03 17:48 Stage 1 done: `nix develop .#android -c claude-app-apk` builds a signed arm64 APK (12.8 MB) in about a minute; installed with `claude-app-install` and running on the phone (Galaxy S24 Ultra, Android 17), the empty board in dark mode. SDK platforms 36 and 37, NDK 29, JDK 21 (17 crashed Gradle once). Not yet seen: light mode, the icon, the keyboard inset. Key in `~/.local/share/claude-app/`, a symlink to `~/persist/claude-app/` (17:55), which is backed up.
- 2026-12-03 18:00 The user: light mode and the launcher icon look right on the phone (the icon "fine for now"). The keyboard inset can't be tried until there is a text field; checked in stage 3.
- 2026-12-03 18:40 Stage 2 started (`briefs/done/app-s2-board.md`).
- 2026-12-03 19:04 Stage 2 done (`briefs/done/app-s2-board.md`): pairing by QR scan (Tauri's barcode-scanner plugin) or paste, one `claude_hub::client::Client` per hub, the live board (project, branch, machine, name, working or idle, agent tree; ended ones folded; an offline hub's sessions dimmed). On the phone: paired by paste, the session and its agent showed live, resumed after 25 s in the background, reconnected 4 s after a hub restart. Found: Android 17 blocks LAN connections without `ACCESS_LOCAL_NETWORK` (it only worked over Tailscale until added); R8 broke ML Kit's scanner (keep rules added). The keyboard inset works (the paste field). Not checked: a camera scan of a real QR. Open: no keepalive ping in the client library, so a silently dead connection in the foreground waits for the next resume; removing a hub in the app doesn't revoke it on the hub; nothing reconnects in the background.
- 2026-12-03 19:10 Stage 3 started (`briefs/done/app-s3-transcripts.md`).
- 2026-12-03 19:42 Stage 3 done (`briefs/done/app-s3-transcripts.md`): live transcripts per session and agent (markdown, one-line tool calls that expand, agent links, a virtual list that holds still when scrolled up), the inbox on the home screen, answering in the transcript (options, multi-select, previews, free text), deep links `claude-app://session/<id>`, set by `claude-notify` as the notification click (`app_links`). On the phone: a two-part answer with an option and typed text reached the model; a terminal answer left the inbox; the link opened the session warm and cold; flinging a 150-call transcript had 0.48% janky frames. Found and fixed: scrolling up from the bottom was pinned. The keyboard inset works with the answer field. Open: a stale answer not raced on the phone; a real notification tap; the 'earlier messages aren't kept' note not seen live; a question closed while disconnected shows only 'Done'; the home-manager module can't set `app_links`.
- 2026-12-03 20:02 Pinch zoom turned off in the page's viewport (`50d4401`); the user confirmed on the phone.
- 2026-12-03 20:14 Stage 4's actions started (`briefs/done/app-s4-actions.md`).
- 2026-12-03 20:32 Stage 4's actions done (`briefs/done/app-s4-actions.md`): a composer under each transcript (prompt in a session, note in a running agent's), stop with a confirmation, each command's state live and kept across reconnects (unacknowledged ones resent; the hub ignores repeated ids). On the phone against a test hub: a prompt while idle ran, one mid-turn showed Queued then ran, stop ended the turn, a note reached a background subagent and it acted on it, a refusal showed its reason. Fixed on the way: a race in stage 3's hub test. Open: after an app restart its own commands show as from the device name; not tried live: a command sent as the connection drops, a hub restart with commands in flight.
- 2026-12-03 20:54 Stage 4's history paging started (`briefs/done/app-s4-history.md`).
- 2026-12-03 21:18 Stage 4's history paging done (`briefs/done/app-s4-history.md`): scrolling up asks for older pages, merged by uuid, retrying past `unknown_row`, newest page first after a hub restart; the top shows loading, the start, or the hub's reason with Try again. On the phone with a 720-row copied session: nine pages to the start, all 720 rows, the view held during a drag, 2% janky frames; a subagent paged to its task (483 rows); paging again after a hub restart; a live session with `/compact` showed every row once. A hub older than stage 6 gives 'the hub didn't answer' after 20 s. Open: `/compact`'s summary shows above its prompt (file order); no filling of gaps mid-conversation.
- 2026-12-03 21:30 Stage 4's new-session screen started (`briefs/done/app-s4-start.md`).
- 2026-12-03 21:55 Stage 4's new-session screen done (`briefs/done/app-s4-start.md`): New session on the board, pick a machine, browse or make a folder, pick model and agent, start, follow the steps, land in the transcript once the session is on the board. On the phone against a test hub: refusals in words, a project agent answered in character, a deleted folder refused, a hub restart mid-start shown without resending, a fresh repo auto-trusted and in the transcript in ~3 s. Open: a start whose Claude exits or never says hello waits (dropped from the board after 2 min); starts live in the app's memory only; the agent pick resets on going back.
- 2026-12-03 21:55 Usage screen started (`briefs/done/app-s4-usage.md`).
- 2026-12-03 22:13 Usage screen done (`briefs/done/app-s4-usage.md`), which completes stage 4: a home line (weekly percent, expected at reset, when it runs out) opening a usage screen with the desktop window's drawing (copied), one tab per account (told apart by the weekly reset time), and each machine's state. On the phone against two test hubs, dark and light: figures matched the daemon, a `state.json` change showed in ~2 s, unavailable with reasons, back on return. Open: two accounts resetting within the same 10 minutes would merge; the ~110 KB updates not measured for jank.
- 2026-12-03 23:50 Closed: the user ran their sessions from the phone against the real hubs and prefers it to Remote Control.
