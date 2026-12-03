# Plan: `notify2`, notifications through the hub and the app (2026-12-03)

PLAN.md's `notify2`: the app keeps its hub connections while in the background and shows the sessions'
notifications itself, with answers from the notification, so `claude-notify` and ntfy are no longer needed for
Claude Code.

## Where it starts

- `claude-notify` sends through ntfy on jupiter: the Notification hook ("waiting for you"), the `notify` and
  non-blocking `ask` MCP tools, answers fed back by Stop hooks. No automatic notifications by default
  (`plans/notify.md`). Its notifications open the app through `app_links`.
- The app holds one TLS WebSocket per hub, with a ping after 10 s of silence. Android drops it about 25 s after
  the app goes to the background, and nothing reconnects until it is resumed (`briefs/done/app-s2-board.md`).
  The app doesn't declare `POST_NOTIFICATIONS`.
- The hub already knows what a notification would be about: `QuestionOpened`/`QuestionClosed`, `Turn` with
  `busy`, sessions ending, and which clients are connected.

## Decisions

1. **The exit (default, 2026-12-03).** For a day the user's Claude Code notifications come only from the app,
   with `claude-notify` switched off on both machines, and at least one question is answered from a
   notification.
2. **Delivery (user, 2026-12-03).** The app runs its own foreground service holding the hub connections, as
   the ntfy app does for a self-hosted server; no Google push. Battery set to Unrestricted on the phone.
3. **What notifies (default).** An opened question, always. A turn ending, only in a session the user prompted
   from the phone or marked to watch in the app. Anything Claude sends with the mod's `notify` tool. Permission
   prompts don't arise: the user's sessions run in bypass mode.
4. **Withdrawn when settled (default).** A question's notification goes away once it is answered anywhere (the
   terminal, another client); a turn's when its session is opened in the app.
5. **`claude-notify` (default).** Left installed but its hooks and MCP server off once stage 4 holds for a day;
   whether to remove the crate is decided at the close.

## Stages

1. **Probe: staying connected.** A foreground service in `gen/android` that keeps the app's process, and so
   the Rust client, alive with the screen off; the service type Android 17 accepts for it; the permanent
   notification on a channel the user can hide. Measured on the phone against a test hub: the connection over
   an hour with the screen off, through Doze and a Wi-Fi to mobile-data switch, and the battery used. Exit: an
   event sent after an hour of screen-off reaches the app within seconds.
2. **Hub: notifications.** A notification event in the protocol (id, session, kind, title, text, the
   question's options), sent to clients by the rules of decision 3 and withdrawn by decision 4; a watch flag a
   client sets on a session; the mod registers a `notify` tool. Exit: a test client receives and sees
   withdrawn each kind.
3. **App: Android notifications.** `POST_NOTIFICATIONS`, a channel per kind, a tap opening the session or the
   question, up to three answer buttons and a reply field for "Other", withdrawal. Exit: on the phone, with the
   screen off, a question answered from its notification reaches the session.
4. **Switching over.** The hub's `notify` tool and a non-blocking `ask` cover what `claude-notify`'s MCP
   tools did; `claude-notify` off in `~/repos/nix` for both machines. Exit: decision 1.

## Left open

## Log

- 2026-12-03 Drafted with the user: the app's own foreground service, as ntfy does (decision 2).
- 2026-12-04 00:32 Test phone for the night: Galaxy Note20 Ultra (SM-N986B, Android 13, SDK 33), adb serial `R5CN807MWEY`, authorized. Always pass `-s R5CN807MWEY`; the user's S24 is not for tests. Android 13 doesn't enforce foreground-service types (14+ does), so the S24's Android 17 still has the last word on stage 1.
