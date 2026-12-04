# Brief: `notify2` stage 3: Android notifications in the app

Role: worker. Branch: `worktree-notify2-s3` from `main`. Files it may touch: `crates/claude-app/`
(`gen/android/` included: the Kotlin plugins, the manifest). The hub only if stage 2's protocol lacks
something this needs: message the lead first. Not `docs/code.md`, `STATUS.md`, `plans/` or other briefs: list
what `docs/code.md` should gain in Findings and the lead adds it.

## The symptom

What has to exist (`plans/notify2.md` stage 3, decisions 2–4):

- `POST_NOTIFICATIONS` asked for once (Android 13+), and a channel per kind: questions, turn ends, Claude's
  `notify`. The foreground service's own channel stays as stage 1 left it.
- The hub's notifications shown as Android notifications: new `Event::Notification`s, and a snapshot's
  standing ones not shown yet; shown ids kept across app restarts (stage 2's Findings explain why).
- Withdrawal: cancel on `NotificationWithdrawn`, on `SessionRemoved`, and for standing ones a snapshot no
  longer lists.
- A tap opens the session's transcript, or the question inside it (the existing deep link
  `claude-app://session/<id>?q=<question>`), and the app sends `Opened` when a session's screen opens.
- A question's notification has up to three answer buttons (its options) and a reply field for "Other",
  answering through the existing `ClientMsg::Answer`, working with the app in the background and the screen
  off (the stage 1 service holds the connection). A multi-select or a question with more than three options
  opens the app instead.
- A watch toggle on a session (the session screen's header; decision 2 in `plans/polish.md`: by look, no
  prose), its state from `ServerMsg::Watching`.

Exit: on the Note20, with the screen off, a question answered from its notification reaches the session.

## The evidence

`plans/notify2.md`, `briefs/done/notify2-s1-background.md` (the service, `KeepAlivePlugin.kt`, logcat tag
`claude-app`), `briefs/done/notify2-s2-hub.md` (the protocol as built, Findings "For stage 3"),
`docs/code.md` (app section), `briefs/done/app-s3-transcripts.md` (the deep link, answering).

## Testing

- **Temp hubs only**: own socket, port and state dir; test sessions with the user's mod switched off
  (`enabledPlugins: {"hub@claude-stuff": false}` beside `--plugin-dir`). Don't touch the user's `claude-hub`
  service, its paired devices, its `$XDG_RUNTIME_DIR/claude-hub` folder or the user's live sessions.
- **The test phone** is the Note20 on USB, `ANDROID_SERIAL=R5CN807MWEY` on every adb command,
  `claude-app-install` included. Never the S24. Take `flock /tmp/note20.lock` per check and give it back
  between checks (a screen-off wait is a timer: release the lock during it). Pair it only with your temp
  hubs and unpair at the end. Screenshots in `/tmp/notify2-s3/`. Tapping a notification's button can be
  driven with `adb shell input` or `uiautomator`; say which in Findings.
- Test projects under `/tmp`; delete their folders in `~/.claude/projects/` at the end (literal paths).
- No phone notifications to the user: the S24 isn't involved and `claude-notify` isn't used.

## What a good answer looks like

On the Note20 against a temp hub: each kind shows on its channel; a question answered from its notification
button and from the reply field, with the screen off, reaches the session; answering in the terminal
withdraws the notification; a tap opens the right screen; a turn end shows only for a watched or
phone-prompted session and goes when the session is opened; nothing shows twice after an app restart. Tests
where the Rust side has them. Lint and all tests pass. Findings: screenshots, lines for `docs/code.md`, what
stage 4 needs, what is left open.

## Steps

## Findings
