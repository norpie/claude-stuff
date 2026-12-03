# Stub hub for the hub-probe mod

`hub.py` is a stand-in for the session hub in `investigations/APP_HUB.md`. It logs every request from the
probe mod (`plugins/hub-probe/`) as a JSON line and holds or answers the requests the probes need held. The
answers it gave are in `briefs/done/hub-probe.md` (or `briefs/done/hub-probe.md` once it is closed).

Python 3 standard library only; nothing to build.

## Running it

```sh
# 1. The hub: TCP on 127.0.0.1:47800 and a Unix socket at $XDG_RUNTIME_DIR/hub-probe/hub.sock.
#    Logs go to probes/hub/logs/hub-<date>-<time>.jsonl. Note its pid from the first line.
python3 probes/hub/hub.py serve &

# 2. A test session in a scratch folder, with the mod loaded for this session only. The PATH entry shadows
#    claude-notify with a no-op script so the user's settings hooks send nothing to the phone.
mkdir -p /tmp/hub-probe/scratch /tmp/hub-probe/bin
printf '#!/bin/sh\nexit 0\n' > /tmp/hub-probe/bin/claude-notify && chmod +x /tmp/hub-probe/bin/claude-notify
tmux new-session -d -s hub-probe -c /tmp/hub-probe/scratch
tmux send-keys -t hub-probe "PATH=/tmp/hub-probe/bin:\$PATH claude --model haiku \
  --plugin-dir $PWD/plugins/hub-probe --settings '{\"remoteControlAtStartup\":false}' \
  --debug-file /tmp/hub-probe/debug.log" Enter
```

The first start in the folder asks for trust (Down, Enter). The user's settings may start the session in
bypass-permissions mode whatever `--permission-mode` says; shift+tab cycles to manual mode.

## Steering it

`hub.py ctl key=value ...` changes a setting of the running hub (values are JSON, else strings) and prints
them all; `hub.py ctl release` answers every held `/poll` with `{"cmd": "noop"}`.

| Setting | Default | What it does |
| --- | --- | --- |
| `probes` | `[]` | Long-poll loops a session starts at `session.start`: `tcp`, `unix`, `tcp-abort10` (an AbortController aborted at 10 s), `tcp-timeout120` (`timeoutMs: 120000` in the init), `tcp-trickle` (the hub streams the body for 90 s). Read when a session starts or the mod reloads. |
| `check_tools` | `["Bash"]` | Tools whose `tool.check` the hub holds and answers. Other tools get `pass` at once. |
| `check_hold` | `0` | Seconds to hold such a check in all. |
| `check_chunk` | `0` | When set, the hub answers `{"decision":"wait"}` after this many seconds and the mod asks again, so no single fetch passes the host's 30 s cap. |
| `check_answer` | `pass` | `allow`, `deny`, `ask`, or `pass` (the mod hands up the engine's own verdict). |
| `ask_mode` | `pass` | For `AskUserQuestion` at `tool.call`: `pass` (the dialog runs), `result` (the hook answers in the tool's place), `prefill` (the hook fills the input's `answers` and calls `next`), `race` (the dialog runs while the hub holds `/ask-wait`; the first answer wins). |
| `ask_hold` | `15` | In `race`, seconds the hub holds `/ask-wait` before answering. |
| `ask_answer` | `null` | The answers for `result` and `prefill`: `{"<question text>": "<label>"}`; `null` picks each question's last option. |

## Reading the log

`python3 probes/hub/timeline.py <log> [--from HH:MM:SS] [--to HH:MM:SS] [--polls]` prints one line per mod event:
the hub's time, the mod's clock (ms, last five digits), the event, the `agentId` and a summary. Poll lines are
left out unless `--polls` is given. Each held request also has a `held-end` line with how long it was held and
why it ended (`client-closed`, `released`, `answered`).

## Stopping

Exit each test session with `/exit`, `tmux kill-session -t hub-probe`, then `kill <hub pid>`.
