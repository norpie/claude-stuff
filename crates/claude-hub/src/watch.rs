//! `claude-hub watch`: a text client that prints the board and then every event.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, bail};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tokio::signal::unix::{SignalKind, signal};

use crate::client::{self, Client, Credentials, Update};
use crate::pairing::Pairing;
use crate::protocol::{Agent, Block, Event, HubInfo, ServerMsg, SessionInfo, SessionState};

const ROW_TEXT_CHARS: usize = 100;

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn clock(ms: u64, tz: &TimeZone, format: &str) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map_or_else(
            || "--:--:--".to_string(),
            |ts| ts.to_zoned(tz.clone()).strftime(format).to_string(),
        )
}

fn one_line(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let flat = flat.trim();
    match flat.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", &flat[..end]),
        None => flat.to_string(),
    }
}

/// Everything about a session except its id: name, place, state.
fn session_summary(info: &SessionInfo) -> String {
    let place = info
        .repo_root
        .as_deref()
        .and_then(|r| r.rsplit('/').find(|s| !s.is_empty()))
        .unwrap_or(&info.cwd);
    let mut parts = vec![info.name.clone().unwrap_or_else(|| "-".into())];
    parts.push(match &info.branch {
        Some(b) => format!("{place} @{b}"),
        None => place.to_string(),
    });
    if let Some(pane) = &info.tmux_pane {
        parts.push(pane.clone());
    }
    parts.push(match &info.ended {
        Some(e) => format!("ended ({})", e.reason.as_deref().unwrap_or("-")),
        None if info.connected => "connected".into(),
        None => "disconnected".into(),
    });
    if info.busy {
        parts.push("busy".into());
    }
    parts.push(format!("hellos {}", info.hellos));
    parts.join("  ")
}

fn agent_summary(agent: &Agent) -> String {
    format!(
        "{} {} {}",
        agent.info.agent_type, agent.info.status, agent.info.description
    )
}

fn agent_tree(agents: &[Agent], tz: &TimeZone, out: &mut Vec<String>) {
    let ids: Vec<&str> = agents.iter().map(|a| a.info.id.as_str()).collect();
    let mut children: HashMap<Option<&str>, Vec<&Agent>> = HashMap::new();
    for a in agents {
        let parent = a
            .info
            .parent_id
            .as_deref()
            .filter(|p| ids.contains(p) && *p != a.info.id);
        children.entry(parent).or_default().push(a);
    }
    fn walk<'a>(
        parent: Option<&str>,
        depth: usize,
        children: &HashMap<Option<&'a str>, Vec<&'a Agent>>,
        tz: &TimeZone,
        out: &mut Vec<String>,
        seen: &mut Vec<&'a str>,
    ) {
        for a in children.get(&parent).into_iter().flatten() {
            if seen.contains(&a.info.id.as_str()) {
                continue;
            }
            seen.push(&a.info.id);
            let ended = a
                .ended_ms
                .map(|ms| format!(" ended {}", clock(ms, tz, "%H:%M:%S")))
                .unwrap_or_default();
            out.push(format!(
                "{}{} {}{ended}",
                "  ".repeat(depth + 1),
                short(&a.info.id),
                agent_summary(a)
            ));
            walk(Some(&a.info.id), depth + 1, children, tz, out, seen);
        }
    }
    walk(None, 0, &children, tz, out, &mut Vec::new());
}

fn board(hub: &HubInfo, seq: u64, sessions: &[SessionState], tz: &TimeZone) -> Vec<String> {
    let mut out = vec![format!(
        "hub {}  {}  v{}  started {}  seq {seq}",
        hub.machine,
        hub.hub_id,
        hub.version,
        clock(hub.started_ms, tz, "%Y-%m-%d %H:%M:%S")
    )];
    if sessions.is_empty() {
        out.push("no sessions".into());
    }
    for s in sessions {
        out.push(format!(
            "{}  {}",
            short(&s.info.session_id),
            session_summary(&s.info)
        ));
        agent_tree(&s.agents, tz, &mut out);
        out.push(format!("  rows kept: {}", s.rows.len()));
    }
    out
}

fn row_summary(row: &crate::protocol::Row) -> String {
    let role = format!("{:?}", row.role).to_lowercase();
    let text = row.blocks.iter().find_map(|b| match b {
        Block::Text { text, .. } => Some(one_line(text, ROW_TEXT_CHARS)),
        _ => None,
    });
    let what = text.or_else(|| {
        row.blocks.iter().find_map(|b| match b {
            Block::ToolUse { name, .. } => Some(format!("tool_use {name}")),
            Block::ToolResult { is_error, .. } => Some(if *is_error {
                "tool_result [error]".to_string()
            } else {
                "tool_result".to_string()
            }),
            Block::Thinking => Some("thinking".into()),
            Block::Other { kind } => Some(format!("other {kind}")),
            Block::Text { .. } => None,
        })
    });
    format!("{role} {}", what.unwrap_or_default())
        .trim_end()
        .to_string()
}

fn event_line(event: &Event, now_ms: u64, tz: &TimeZone) -> String {
    let (session_id, agent, kind, summary) = match event {
        Event::SessionUpdated(info) => (
            info.session_id.as_str(),
            None,
            "session",
            session_summary(info),
        ),
        Event::SessionRemoved { session_id } => {
            (session_id.as_str(), None, "removed", String::new())
        }
        Event::AgentUpdated { session_id, agent } => (
            session_id.as_str(),
            Some(agent.info.id.as_str()),
            "agent",
            agent_summary(agent),
        ),
        Event::Row { session_id, row } => (
            session_id.as_str(),
            row.agent_id.as_deref(),
            "row",
            row_summary(row),
        ),
        Event::Turn {
            session_id,
            agent_id,
            busy,
            reason,
        } => {
            let mut text = if *busy { "busy" } else { "idle" }.to_string();
            if let Some(reason) = reason {
                text = format!("{text} ({reason})");
            }
            (session_id.as_str(), agent_id.as_deref(), "turn", text)
        }
        Event::Gap {
            session_id,
            dropped,
        } => (
            session_id.as_str(),
            None,
            "gap",
            format!("{dropped} events dropped"),
        ),
    };
    format!(
        "{} {} {} {kind} {summary}",
        clock(now_ms, tz, "%H:%M:%S"),
        short(session_id),
        agent.map_or("main", short),
    )
    .trim_end()
    .to_string()
}

/// The lines to print for one message. `now_ms` stamps event lines.
pub fn lines(msg: &ServerMsg, now_ms: u64, tz: &TimeZone) -> Vec<String> {
    match msg {
        ServerMsg::Snapshot { hub, seq, sessions } => board(hub, *seq, sessions, tz),
        ServerMsg::Event { event, .. } => vec![event_line(event, now_ms, tz)],
        ServerMsg::Welcome { .. } | ServerMsg::Resumed { .. } | ServerMsg::Refused { .. } => {
            Vec::new()
        }
    }
}

fn print(lines: &[String]) {
    let mut out = std::io::stdout().lock();
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
    let _ = out.flush();
}

/// The lines to print for one client update. `json` prints server messages as received, except
/// `Welcome`, which carries the token.
pub fn update_lines(update: &Update, now_ms: u64, tz: &TimeZone, json: bool) -> Vec<String> {
    match update {
        Update::Connected { address } => vec![format!("connected to {address}")],
        Update::Message(ServerMsg::Resumed { from_seq, seq }) => vec![format!(
            "resumed from {from_seq} to {seq} ({} events)",
            seq.saturating_sub(*from_seq)
        )],
        Update::Message(ServerMsg::Welcome { .. }) => Vec::new(),
        Update::Message(msg) if json => serde_json::to_string(msg).into_iter().collect(),
        Update::Message(msg) => lines(msg, now_ms, tz),
        Update::Disconnected { error, retry_in } => vec![format!(
            "disconnected: {error} (retrying in {}s)",
            retry_in.as_secs()
        )],
        Update::Refused { reason } => vec![format!("refused by the hub: {reason}")],
    }
}

pub struct Options {
    /// A pairing payload; without it the credentials file must exist.
    pub pair: Option<String>,
    pub credentials: PathBuf,
    /// The device name given when pairing.
    pub name: String,
    pub json: bool,
}

/// Pairs when asked, then prints until killed. SIGUSR1 drops the connection, which reconnects at
/// once with catch-up. A refusal ends the run with an error.
pub async fn run(options: Options) -> anyhow::Result<()> {
    let tz = TimeZone::system();
    let path = options.credentials.clone();
    let save = {
        let path = path.clone();
        move |credentials: &Credentials| credentials.save(&path)
    };
    let mut client = match &options.pair {
        Some(text) => {
            let pairing = Pairing::parse(text).context("can't read the pairing payload")?;
            let (credentials, connection) = client::pair(&pairing, &options.name).await?;
            credentials.save(&path)?;
            print(&[format!(
                "paired as {} with {}, credentials in {}",
                options.name,
                pairing.machine,
                path.display()
            )]);
            Client::with_connection(credentials, connection, save)
        }
        None => {
            let credentials = Credentials::load(&path).with_context(
                || "pair first: claude-hub watch --pair '<payload from `claude-hub pair`>'",
            )?;
            Client::new(credentials, save)
        }
    };
    let mut usr1 = signal(SignalKind::user_defined1()).context("can't watch SIGUSR1")?;
    loop {
        tokio::select! {
            update = client.next() => {
                print(&update_lines(&update, crate::server::now_ms(), &tz, options.json));
                if let Update::Refused { reason } = update {
                    bail!("the hub refused this device ({reason}); pair again");
                }
            }
            _ = usr1.recv() => client.disconnect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{AgentInfo, Ended, Role, Row};

    const T0: u64 = 1_700_000_000_000; // 2023-11-14 22:13:20 UTC

    fn info() -> SessionInfo {
        SessionInfo {
            session_id: "0123456789abcdef".into(),
            machine: "box".into(),
            cwd: "/home/u/work".into(),
            repo_root: Some("/home/u/repos/claude/".into()),
            repo_remote: None,
            branch: Some("main".into()),
            tmux_pane: Some("%3".into()),
            tmux: None,
            name: Some("Fix bug".into()),
            model: None,
            agent_type: None,
            first_seen_ms: T0,
            last_hello_ms: T0,
            hellos: 2,
            connected: true,
            busy: true,
            ended: None,
        }
    }

    fn agent(id: &str, parent: Option<&str>, status: &str, ended: Option<u64>) -> Agent {
        Agent {
            info: AgentInfo {
                id: id.into(),
                parent_id: parent.map(Into::into),
                agent_type: "Explore".into(),
                description: "look around".into(),
                name: None,
                status: status.into(),
                label: None,
                model: None,
                started_ms: None,
            },
            first_seen_ms: T0,
            ended_ms: ended,
            report_status: None,
        }
    }

    fn row(blocks: Vec<Block>, agent_id: Option<&str>) -> Row {
        Row {
            uuid: "u".into(),
            agent_id: agent_id.map(Into::into),
            at_ms: T0,
            role: Role::Assistant,
            door: "t".into(),
            is_meta: false,
            name: None,
            blocks,
        }
    }

    fn event(event: Event) -> String {
        let msg = ServerMsg::Event { seq: 1, event };
        lines(&msg, T0, &TimeZone::UTC).remove(0)
    }

    #[test]
    fn the_board_lists_sessions_and_an_agent_tree() {
        let msg = ServerMsg::Snapshot {
            hub: HubInfo {
                machine: "box".into(),
                hub_id: "abcd".into(),
                run_id: "wxyz".into(),
                started_ms: T0,
                version: "0.1.0".into(),
            },
            seq: 9,
            sessions: vec![SessionState {
                info: info(),
                agents: vec![
                    agent(
                        "child-000",
                        Some("parent-00"),
                        "completed",
                        Some(T0 + 61_000),
                    ),
                    agent("parent-00", None, "running", None),
                    agent("orphan-00", Some("gone"), "running", None),
                ],
                rows: vec![row(vec![], None), row(vec![], None)],
            }],
        };
        assert_eq!(
            lines(&msg, T0, &TimeZone::UTC),
            vec![
                "hub box  abcd  v0.1.0  started 2023-11-14 22:13:20  seq 9",
                "01234567  Fix bug  claude @main  %3  connected  busy  hellos 2",
                "  parent-0 Explore running look around",
                "    child-00 Explore completed look around ended 22:14:21",
                "  orphan-0 Explore running look around",
                "  rows kept: 2",
            ]
        );
    }

    #[test]
    fn an_empty_board_and_session_states() {
        let hub = HubInfo {
            machine: "m".into(),
            hub_id: "h".into(),
            run_id: "r".into(),
            started_ms: T0,
            version: "1".into(),
        };
        let out = board(&hub, 0, &[], &TimeZone::UTC);
        assert_eq!(out[1], "no sessions");

        let mut i = info();
        i.name = None;
        i.repo_root = None;
        i.branch = None;
        i.tmux_pane = None;
        i.busy = false;
        i.connected = false;
        assert_eq!(
            session_summary(&i),
            "-  /home/u/work  disconnected  hellos 2"
        );
        i.ended = Some(Ended {
            reason: Some("logout".into()),
            at_ms: T0,
        });
        assert_eq!(
            session_summary(&i),
            "-  /home/u/work  ended (logout)  hellos 2"
        );
    }

    #[test]
    fn session_and_removed_events() {
        assert_eq!(
            event(Event::SessionUpdated(info())),
            "22:13:20 01234567 main session Fix bug  claude @main  %3  connected  busy  hellos 2"
        );
        assert_eq!(
            event(Event::SessionRemoved {
                session_id: "0123456789abcdef".into()
            }),
            "22:13:20 01234567 main removed"
        );
    }

    #[test]
    fn agent_and_turn_events() {
        assert_eq!(
            event(Event::AgentUpdated {
                session_id: "0123456789abcdef".into(),
                agent: agent("a1b2c3d4e5", None, "running", None)
            }),
            "22:13:20 01234567 a1b2c3d4 agent Explore running look around"
        );
        let turn = |agent_id: Option<&str>, busy, reason: Option<&str>| {
            event(Event::Turn {
                session_id: "0123456789abcdef".into(),
                agent_id: agent_id.map(Into::into),
                busy,
                reason: reason.map(Into::into),
            })
        };
        assert_eq!(turn(None, true, None), "22:13:20 01234567 main turn busy");
        assert_eq!(
            turn(Some("a1b2c3d4e5"), false, Some("stop")),
            "22:13:20 01234567 a1b2c3d4 turn idle (stop)"
        );
        assert_eq!(
            event(Event::Gap {
                session_id: "0123456789abcdef".into(),
                dropped: 3
            }),
            "22:13:20 01234567 main gap 3 events dropped"
        );
    }

    #[test]
    fn row_events() {
        let sid = || "0123456789abcdef".to_string();
        let text = |t: &str| Block::Text {
            text: t.into(),
            truncated: false,
        };
        let long = "word ".repeat(40);
        let got = event(Event::Row {
            session_id: sid(),
            row: row(
                vec![Block::Thinking, text(&format!("line one\n{long}"))],
                None,
            ),
        });
        assert!(got.starts_with("22:13:20 01234567 main row assistant line one word word"));
        assert!(got.ends_with("..."));
        assert!(!got.contains('\n'));
        assert_eq!(
            got.trim_start_matches("22:13:20 01234567 main row assistant ")
                .chars()
                .count(),
            ROW_TEXT_CHARS + 3
        );

        let tool_use = Block::ToolUse {
            id: "t".into(),
            name: "Bash".into(),
            input: serde_json::Value::Null,
        };
        assert_eq!(
            event(Event::Row {
                session_id: sid(),
                row: row(vec![tool_use], Some("a1b2c3d4e5"))
            }),
            "22:13:20 01234567 a1b2c3d4 row assistant tool_use Bash"
        );
        let result = |is_error| Block::ToolResult {
            tool_use_id: "t".into(),
            is_error,
            text: "x".into(),
            truncated: false,
        };
        assert!(
            event(Event::Row {
                session_id: sid(),
                row: row(vec![result(true)], None)
            })
            .ends_with("row assistant tool_result [error]")
        );
        assert!(
            event(Event::Row {
                session_id: sid(),
                row: row(vec![result(false)], None)
            })
            .ends_with("row assistant tool_result")
        );
    }

    #[test]
    fn update_lines_for_each_kind() {
        let tz = TimeZone::UTC;
        let lines_of = |u: Update, json| update_lines(&u, T0, &tz, json);
        assert_eq!(
            lines_of(
                Update::Connected {
                    address: "10.0.0.2:47810".into()
                },
                false
            ),
            ["connected to 10.0.0.2:47810"]
        );
        assert_eq!(
            lines_of(
                Update::Message(ServerMsg::Resumed {
                    from_seq: 4,
                    seq: 9
                }),
                false
            ),
            ["resumed from 4 to 9 (5 events)"]
        );
        assert_eq!(
            lines_of(
                Update::Disconnected {
                    error: "the hub closed the connection".into(),
                    retry_in: std::time::Duration::from_secs(2)
                },
                false
            ),
            ["disconnected: the hub closed the connection (retrying in 2s)"]
        );
        assert_eq!(
            lines_of(
                Update::Refused {
                    reason: "revoked".into()
                },
                false
            ),
            ["refused by the hub: revoked"]
        );
        let welcome = ServerMsg::Welcome {
            device_id: "d".into(),
            token: "secret".into(),
            hub: HubInfo {
                machine: "m".into(),
                hub_id: "h".into(),
                run_id: "r".into(),
                started_ms: 0,
                version: "1".into(),
            },
        };
        assert!(lines_of(Update::Message(welcome.clone()), false).is_empty());
        assert!(lines_of(Update::Message(welcome), true).is_empty());

        let event = ServerMsg::Event {
            seq: 3,
            event: Event::SessionRemoved {
                session_id: "s1".into(),
            },
        };
        let json = lines_of(Update::Message(event.clone()), true);
        assert_eq!(serde_json::from_str::<ServerMsg>(&json[0]).unwrap(), event);
        assert_eq!(lines_of(Update::Message(event), false).len(), 1);
    }
}
