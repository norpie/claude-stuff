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
6. **`ask` in the mod (user, 2026-12-08).** The hub's mod gets a non-blocking `ask`: a question with up to three
   answers on the phone, the answer reaching the session as a prompt. Review decisions don't replace it.

## Stages

1. **Probe: staying connected** (done on the Note20; the S24 checks wait on the user). A foreground service in `gen/android` that keeps the app's process, and so
   the Rust client, alive with the screen off; the service type Android 17 accepts for it; the permanent
   notification on a channel the user can hide. Measured on the phone against a test hub: the connection over
   an hour with the screen off, through Doze and a Wi-Fi to mobile-data switch, and the battery used. Exit: an
   event sent after an hour of screen-off reaches the app within seconds.
2. **Hub: notifications** (done 12-04). A notification event in the protocol (id, session, kind, title, text, the
   question's options), sent to clients by the rules of decision 3 and withdrawn by decision 4; a watch flag a
   client sets on a session; the mod registers a `notify` tool. Exit: a test client receives and sees
   withdrawn each kind.
3. **App: Android notifications** (done 12-04 on the Note20). `POST_NOTIFICATIONS`, a channel per kind, a tap opening the session or the
   question, up to three answer buttons and a reply field for "Other", withdrawal. Exit: on the phone, with the
   screen off, a question answered from its notification reaches the session.
4. **Switching over** (started 12-08). The hub's `notify` tool and a non-blocking `ask` cover what `claude-notify`'s MCP
   tools did; `claude-notify` off in `~/repos/nix` for both machines. Exit: decision 1.

## Left open

- From stage 3: a secure lock screen and the bare-process answer path not tried.
- From `briefs/done/notify2-s4-ask.md`: a refused answer's notification shows the bare reason code
  (`no_session`); a summary can stay over a single notification after a swipe until the next post or cancel.

## Log

- 2026-12-03 Drafted with the user: the app's own foreground service, as ntfy does (decision 2).
- 2026-12-04 00:32 Test phone for the night: Galaxy Note20 Ultra (SM-N986B, Android 13, SDK 33), adb serial `R5CN807MWEY`, authorized. Always pass `-s R5CN807MWEY`; the user's S24 is not for tests. Android 13 doesn't enforce foreground-service types (14+ does), so the S24's Android 17 still has the last word on stage 1.
- 2026-12-04 02:44 Stage 1 landed (`briefs/done/notify2-s1-background.md`): a `specialUse` foreground service while any hub is paired, a reconnect on a change of default network, and a one-time request for the battery exemption (Samsung's Unrestricted). On the Note20 (Android 13): the service alone loses the link in deep idle (no CPU; the hub drops it on its next write); with the Doze allowlist it holds with no wake lock (111 suspends in 5 min, event in ~0.1 s); a 60 s Wi-Fi drop reconnects 215 ms after Wi-Fi returns; the hour 01:42–02:42 (30 min real screen-off on the charger, 30 min forced deep idle, 1620 suspends) had no reconnect and events within a second. Battery: no mAh figure on the charger; the process used 10.2 s CPU in 62 min. Open: the S24's Android 17 checks (service type enforced, the dialog, a night off the charger); a swipe from recents or a kill isn't recovered until the app opens (the service isn't sticky); a hub machine vanishing silently is noticed only on the phone's next wake.
- 2026-12-04 19:16 Stage 2 started (`briefs/notify2-s2-hub.md`); it doesn't wait on the S24 checks, which bear on stage 1's service.
- 2026-12-04 19:43 Stage 2 landed (`briefs/done/notify2-s2-hub.md`), exit met on a temp hub with `watch` and haiku sessions: questions, turn ends (watched or prompted from a device; a new one replaces the old, `Opened` withdraws), the mod's `notify` tool (mod 0.8.0); a reconnect shows nothing twice, a snapshot carries the standing ones; older apps and mod 0.7.0 still work. Choices: answering a question isn't prompting; watches are memory only; `notify` asks permission in manual mode. Stage 3 notes are in the brief's Findings.
- 2026-12-04 19:53 Stage 3 started (`briefs/done/notify2-s3-app.md`).
- 2026-12-04 20:27 Stage 3 landed (`briefs/done/notify2-s3-app.md`), exit met on the Note20: with the screen off, a question answered from its notification's button (20:14) and its reply field (20:15) reached the session within a second. Also seen: a channel per kind, terminal answers withdraw, a tap opens the session or the question and `Opened` withdraws, turn ends only when watched or phone-prompted and not while on screen, nothing twice after an app restart, an answer while the hub is down reposts with "offline", a hub restart re-sends the watch. With Do Not Disturb on, Android dropped them from the shade. 611 tests pass on `main`.
- 2026-12-08 14:55 Switch-over started at the user's word: `claude-notify uninstall` on jupiter removed its hooks from `claude-config/settings.json` (shared with mars through this repo) and its MCP server from jupiter's user config. The nix module stays (decision 5). Still to do: the MCP server on mars, and a non-blocking `ask` in the hub's mod, which has only `notify` and `review`.
- 2026-12-08 16:15 `ask` and the gaps left from stage 3 and from `queue` to a worker (`briefs/done/notify2-s4-ask.md`).
- 2026-12-08 17:31 `ask` and the gaps landed (`briefs/done/notify2-s4-ask.md`), mod 0.12.0, checked on the Note20: a question with buttons while dozing, button and typed answers reaching the session as prompts; a refused answer reposted; watches kept in the hub's `watches.json`; a group per kind with the service apart, a tap on a group opening home; a held notification posted alone after quiet hours; back from a review item going home; a cleared shade or force-stop reposted. An older app and mod 0.11.0 still work. 1116 of 1118 on the rebased branch; the two claude-notify timing tests failed at load 26–32 and passed alone (129 of 129). Stage 4's exit now waits on a day with notifications only from the app.
- 2026-12-09 01:50 Closed: the user calls it done; changes from use go to `polish`, the Left open items with them.
