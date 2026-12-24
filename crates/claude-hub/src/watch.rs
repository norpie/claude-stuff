//! `claude-hub watch`: a text client that prints the board and then every event.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::signal::unix::{SignalKind, signal};

use crate::client::{self, Client, Credentials, Update};
use crate::pairing::Pairing;
use crate::protocol::{
    Action, Agent, Answers, BackgroundTask, Block, ClientMsg, CommandInfo, CommandStatus, CronJob,
    Event, FolderCreated, FolderListing, GitCommitInfo, GitDiffRef, GitDiffSource, GitDiffText,
    GitFile, GitLogPage, GitRefKind, GitStatusInfo, HistoryPage, HubInfo, LockRun, LocksInfo,
    Notification, OpenQuestion, ProjectList, ProjectSessions, PromptImage, Question,
    QuestionOutcome, QueueFileChunk, QueueItem, QueueKind, QueueMark, ServerMsg, SessionInfo,
    SessionRole, SessionState, SlashCommandList, SpendInfo, StartInfo, StartOptions, StartStatus,
    ToolImageRef, UsageInfo, pct, share_pct,
};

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
    if let Some(c) = &info.context {
        let limit = c.autocompact_at.or(c.window);
        parts.push(match limit {
            Some(limit) => format!("ctx {}/{}", tokens(c.tokens), tokens(limit)),
            None => format!("ctx {}", tokens(c.tokens)),
        });
    }
    if let Some(spend) = &info.spend {
        parts.push(spend_text(spend));
    }
    if !info.tasks.is_empty() {
        parts.push(format!("tasks {}", info.tasks.len()));
    }
    if !info.crons.is_empty() {
        parts.push(format!("crons {}", info.crons.len()));
    }
    for l in &info.limits {
        parts.push(format!("{} {:.0}%", l.label, l.percent));
    }
    if info.backend != "claude" {
        parts.push(info.backend.clone());
    }
    if info.role == Some(SessionRole::Orchestrator) {
        parts.push("orchestrator".into());
    }
    parts.push(format!("hellos {}", info.hellos));
    parts.join("  ")
}

fn task_line(t: &BackgroundTask, tz: &TimeZone) -> String {
    let mut out = format!(
        "  task {} {}  {}",
        t.id,
        t.kind,
        one_line(&t.description, ROW_TEXT_CHARS)
    );
    if let Some(ms) = t.started_ms {
        out.push_str(&format!("  since {}", clock(ms, tz, "%H:%M:%S")));
    }
    if let Some(command) = t.command.as_deref().filter(|c| *c != t.description) {
        out.push_str(&format!("  $ {}", one_line(command, ROW_TEXT_CHARS)));
    }
    out
}

fn cron_line(c: &CronJob, tz: &TimeZone) -> String {
    let mut out = format!(
        "  cron {} {} ({})",
        c.id,
        if c.human.is_empty() {
            &c.cron
        } else {
            &c.human
        },
        if c.recurring { "repeating" } else { "once" }
    );
    if let Some(ms) = c.next_ms {
        out.push_str(&format!("  next {}", clock(ms, tz, "%Y-%m-%d %H:%M:%S")));
    }
    out.push_str(&format!("  {}", one_line(&c.prompt, ROW_TEXT_CHARS)));
    out
}

/// The entries of a session's background tasks and cron jobs, a line each.
fn running_lines(info: &SessionInfo, tz: &TimeZone) -> Vec<String> {
    let tasks = info.tasks.iter().map(|t| task_line(t, tz));
    let crons = info.crons.iter().map(|c| cron_line(c, tz));
    tasks.chain(crons).collect()
}

/// A token count as `950` or `12.3k`.
fn tokens(n: u64) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        format!("{:.1}k", n as f64 / 1000.0)
    }
}

fn agent_summary(agent: &Agent) -> String {
    let info = &agent.info;
    let mut out = format!("{} {} {}", info.agent_type, info.status, info.description);
    if let Some(model) = &info.model {
        out.push_str(&format!("  {model}"));
    }
    if let Some(c) = &info.context {
        out.push_str(&format!("  ctx {}", tokens(c.tokens)));
    }
    if let Some(u) = &info.usage {
        out.push_str(&format!("  out {}", tokens(u.output)));
    }
    if let Some(spend) = &agent.spend {
        out.push_str(&format!("  {}", spend_text(spend)));
    }
    out
}

/// `spend <total> (own <own>)`, then each scoped limit's the same way.
fn spend_text(s: &SpendInfo) -> String {
    let mut out = format!(
        "spend {} (own {})",
        share_pct(s.total.all),
        share_pct(s.own.all)
    );
    for t in &s.total.scoped {
        let own = s
            .own
            .scoped
            .iter()
            .find(|o| o.model == t.model)
            .map_or(0.0, |o| o.percent);
        out.push_str(&format!(
            " {} {} (own {})",
            t.model,
            share_pct(t.percent),
            share_pct(own)
        ));
    }
    out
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

fn standing_line(n: &Notification) -> String {
    format!(
        "  standing {} {} {} \"{}\"",
        n.id,
        kind_name(n),
        short(&n.session_id),
        one_line(&n.title, ROW_TEXT_CHARS)
    )
}

fn board(
    hub: &HubInfo,
    seq: u64,
    sessions: &[SessionState],
    loose: &[Notification],
    tz: &TimeZone,
) -> Vec<String> {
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
        out.extend(running_lines(&s.info, tz));
        out.push(format!("  rows kept: {}", s.rows.len()));
        for n in &s.notifications {
            out.push(standing_line(n));
        }
        for q in &s.questions {
            out.push(format!(
                "  {} {}",
                q.agent_id.as_deref().map_or("main", short),
                question_head(q)
            ));
            out.extend(question_detail(q));
        }
    }
    out.extend(loose.iter().map(standing_line));
    out
}

fn kind_name(n: &Notification) -> String {
    serde_json::to_value(n.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn notification_line(n: &Notification) -> String {
    let mut line = format!(
        "notification {} {} {} \"{}\": {}",
        n.id,
        kind_name(n),
        short(&n.session_id),
        one_line(&n.title, ROW_TEXT_CHARS),
        one_line(&n.text, ROW_TEXT_CHARS)
    );
    if let Some(q) = n.question.as_ref().filter(|q| !q.options.is_empty()) {
        line.push_str(&format!(" [{}]", q.options.join(" | ")));
    }
    if !n.devices.is_empty() {
        line.push_str(&format!(" for {} devices", n.devices.len()));
    }
    line
}

fn question_head(q: &OpenQuestion) -> String {
    format!("question {} open", q.question_id)
}

/// Each question with its options numbered, as `answer` takes them.
fn question_detail(q: &OpenQuestion) -> Vec<String> {
    let mut out = Vec::new();
    for (n, item) in q.questions.iter().enumerate() {
        let multi = if item.multi_select { " (several)" } else { "" };
        out.push(format!(
            "    {}. [{}] {}{multi}",
            n + 1,
            item.header,
            one_line(&item.question, ROW_TEXT_CHARS)
        ));
        for (i, option) in item.options.iter().enumerate() {
            let about = option
                .description
                .as_deref()
                .filter(|d| !d.is_empty())
                .map(|d| format!(": {}", one_line(d, ROW_TEXT_CHARS)))
                .unwrap_or_default();
            out.push(format!("       {}) {}{about}", i + 1, option.label));
        }
    }
    out
}

fn outcome_text(outcome: QuestionOutcome) -> &'static str {
    match outcome {
        QuestionOutcome::Answered => "answered",
        QuestionOutcome::AnsweredInTerminal => "answered in the terminal",
        QuestionOutcome::Aborted => "aborted",
        QuestionOutcome::Gone => "gone",
    }
}

fn answers_text(answers: &Answers) -> String {
    answers
        .iter()
        .map(|(q, a)| format!("{} -> {}", one_line(q, 40), one_line(a, 60)))
        .collect::<Vec<_>>()
        .join("; ")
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
            Block::Thinking {
                summary: Some(text),
            } => Some(one_line(text, ROW_TEXT_CHARS)),
            Block::Thinking { summary: None } => Some("thinking".into()),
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
        Event::Notification(_) | Event::NotificationWithdrawn { .. } => return String::new(),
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
            ..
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
        Event::QuestionOpened(q) => (
            q.session_id.as_str(),
            q.agent_id.as_deref(),
            "question",
            format!("{} open", q.question_id),
        ),
        Event::QuestionClosed {
            session_id,
            question_id,
            outcome,
            answers,
            by,
        } => {
            let mut text = format!("{question_id} {}", outcome_text(*outcome));
            if let Some(by) = by {
                text = format!("{text} by {by}");
            }
            if let Some(answers) = answers {
                text = format!("{text}: {}", answers_text(answers));
            }
            (session_id.as_str(), None, "question", text)
        }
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

fn command_line(c: &CommandInfo, tz: &TimeZone) -> String {
    let (agent, what) = match &c.action {
        Action::Prompt { text, images } => {
            let with = if images.is_empty() {
                String::new()
            } else {
                format!(" +{} images", images.len())
            };
            (None, format!("prompt \"{}\"{with}", one_line(text, 60)))
        }
        Action::Abort => (None, "abort".to_string()),
        Action::Stop => (None, "stop".to_string()),
        Action::Note { agent_id, text } => (
            Some(agent_id.as_str()),
            format!("note \"{}\"", one_line(text, 60)),
        ),
        Action::SetModel { model, effort } => {
            let mut what = format!("model {}", model.as_deref().unwrap_or("-"));
            if let Some(effort) = effort {
                what = format!("{what} {effort}");
            }
            (None, what)
        }
    };
    let status = match c.status {
        CommandStatus::Pending => "pending",
        CommandStatus::Delivered => "delivered",
        CommandStatus::Queued => "queued",
        CommandStatus::Done => "done",
        CommandStatus::Refused => "refused",
        CommandStatus::Lost => "lost",
    };
    let mut line = format!(
        "{} {} {} command {} {what} {status}",
        clock(c.updated_ms, tz, "%H:%M:%S"),
        short(&c.session_id),
        agent.map_or("main", short),
        c.command_id,
    );
    if let Some(reason) = &c.reason {
        line = format!("{line}: {reason}");
    }
    if let Some(by) = &c.by {
        line = format!("{line} (from {by})");
    }
    line
}

fn folder_name(root: &str, path: &str) -> String {
    if path.is_empty() {
        root.to_string()
    } else {
        format!("{}/{path}", root.trim_end_matches('/'))
    }
}

fn roots_lines(options: &StartOptions) -> Vec<String> {
    if options.roots.is_empty() {
        return vec!["roots: none, starting is off".to_string()];
    }
    let mut out: Vec<String> = options
        .roots
        .iter()
        .enumerate()
        .map(|(i, r)| format!("root {} {r}", i + 1))
        .collect();
    out.push(format!(
        "models: {} (default: {})",
        options.models.join(" "),
        options.default_model.as_deref().unwrap_or("claude's own")
    ));
    out
}

fn git_mark(git: bool, branch: Option<&str>) -> String {
    match (git, branch) {
        (true, Some(b)) => format!(" @{b}"),
        (true, None) => " (git)".to_string(),
        (false, _) => String::new(),
    }
}

fn folder_lines(listing: &FolderListing) -> Vec<String> {
    let name = folder_name(&listing.root, &listing.path);
    if let Some(reason) = &listing.reason {
        return vec![format!("folder {name} refused: {reason}")];
    }
    let mut out = vec![format!(
        "folder {name}{}: {} folders, {} agents",
        git_mark(listing.git, listing.branch.as_deref()),
        listing.folders.len(),
        listing.agents.len()
    )];
    out.extend(
        listing
            .folders
            .iter()
            .map(|f| format!("  {}/{}", f.name, git_mark(f.git, f.branch.as_deref()))),
    );
    out.extend(listing.agents.iter().map(|a| {
        format!(
            "  agent {} ({}) {}",
            a.name,
            a.source,
            one_line(&a.description, 80)
        )
        .trim_end()
        .to_string()
    }));
    out
}

fn slash_lines(list: &SlashCommandList) -> Vec<String> {
    let session = short(&list.session_id);
    if let Some(reason) = &list.reason {
        return vec![format!("slash commands of {session} refused: {reason}")];
    }
    let mut out = vec![format!(
        "slash commands of {session}: {}",
        list.commands.len()
    )];
    out.extend(list.commands.iter().map(|c| {
        let mut line = format!("  /{} ({}", c.name, c.source);
        if let Some(plugin) = &c.plugin {
            line = format!("{line} {plugin}");
        }
        if c.skill {
            line.push_str(", skill");
        }
        format!("{line}) {}", one_line(&c.description, 80))
            .trim_end()
            .to_string()
    }));
    out
}

fn project_lines(list: &ProjectList, tz: &TimeZone) -> Vec<String> {
    if let Some(reason) = &list.reason {
        return vec![format!("projects refused: {reason}")];
    }
    let mut out = vec![format!("projects: {}", list.projects.len())];
    out.extend(list.projects.iter().map(|p| {
        format!(
            "  {} ({} sessions, {} live) {}",
            folder_name(&p.root, &p.path),
            p.sessions,
            p.live,
            clock(p.last_ms, tz, "%Y-%m-%d %H:%M")
        )
    }));
    out
}

fn past_session_lines(list: &ProjectSessions, tz: &TimeZone) -> Vec<String> {
    let name = folder_name(&list.root, &list.path);
    if let Some(reason) = &list.reason {
        return vec![format!("sessions of {name} refused: {reason}")];
    }
    let mut out = vec![format!("sessions of {name}: {}", list.sessions.len())];
    out.extend(list.sessions.iter().map(|s| {
        format!(
            "  {} {}{} {}",
            s.session_id,
            clock(s.last_ms, tz, "%Y-%m-%d %H:%M"),
            if s.live { " live" } else { "" },
            s.title
        )
    }));
    out
}

fn created_line(created: &FolderCreated) -> String {
    let name = folder_name(&folder_name(&created.root, &created.path), &created.name);
    match &created.reason {
        None => format!("created {name}"),
        Some(reason) => format!("mkdir {name} refused: {reason}"),
    }
}

fn start_lines(start: &StartInfo, tz: &TimeZone) -> Vec<String> {
    let status = match start.status {
        StartStatus::Starting => "starting",
        StartStatus::Launched => "launched",
        StartStatus::Ready => "ready",
        StartStatus::Failed => "failed",
    };
    let mut line = format!(
        "{} start {} {status} in {}",
        clock(start.updated_ms, tz, "%H:%M:%S"),
        start.start_id,
        folder_name(&start.root, &start.path)
    );
    for (what, value) in [
        ("model", &start.model),
        ("agent", &start.agent),
        ("resume", &start.resume),
        ("session", &start.session_id),
        ("pane", &start.tmux_pane),
    ] {
        if let Some(value) = value {
            line = format!("{line} {what} {value}");
        }
    }
    if start.trusted {
        line = format!("{line} trusted by the hub");
    }
    if let Some(reason) = &start.reason {
        line = format!("{line}: {reason}");
    }
    if let Some(by) = &start.by {
        line = format!("{line} (from {by})");
    }
    let mut out = vec![line];
    out.extend(
        start
            .output
            .iter()
            .flat_map(|o| o.lines())
            .map(|l| format!("  | {l}")),
    );
    out
}

/// One line per lock with its holders and waiters, one per landing.
fn locks_lines(locks: &LocksInfo, tz: &TimeZone) -> Vec<String> {
    let at = clock(locks.updated_ms, tz, "%H:%M:%S");
    let runs = |runs: &[LockRun]| {
        runs.iter()
            .map(|r| format!("{} {} {}", r.pid, r.session, r.command))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let mut out: Vec<String> = locks
        .resources
        .iter()
        .map(|r| {
            format!(
                "{at} lock {}: holders [{}], waiters [{}]",
                r.name,
                runs(&r.holders),
                runs(&r.waiters)
            )
        })
        .collect();
    out.extend(locks.landings.iter().map(|l| {
        format!(
            "{at} landing {} {} {}: {}",
            l.repo, l.branch, l.step, l.session
        )
    }));
    out
}

/// Each limit's reading and its forecast at the reset, from the view's JSON.
fn usage_lines(usage: &UsageInfo, tz: &TimeZone) -> Vec<String> {
    let at = clock(usage.updated_ms, tz, "%H:%M:%S");
    let Some(view) = usage.view.as_ref().filter(|_| usage.available) else {
        return vec![format!(
            "{at} usage unavailable: {}",
            usage.reason.as_deref().unwrap_or("-")
        )];
    };
    let state = &view["state"];
    let history = &view["history"];
    let mut out = vec![format!(
        "{at} usage {}, read {}, {} windows of history, {} models, {} bytes",
        state["status"].as_str().unwrap_or("?"),
        state["fetched_at"].as_str().unwrap_or("never"),
        history["windows"].as_array().map_or(0, Vec::len),
        history["models"].as_array().map_or(0, Vec::len),
        view.to_string().len()
    )];
    for limit in state["snapshot"]["limits"].as_array().into_iter().flatten() {
        let key = match limit["model"].as_str() {
            Some(m) => format!("{}:{m}", limit["kind"].as_str().unwrap_or("?")),
            None => limit["kind"].as_str().unwrap_or("?").to_string(),
        };
        let forecast = &state["forecasts"][&key];
        let ahead = match forecast["state"].as_str() {
            Some("projected") => format!(
                ", {} expected at the reset",
                pct(forecast["expected_at_reset"].as_f64().unwrap_or(0.0))
            ),
            Some("blocked") => ", blocked".to_string(),
            _ => String::new(),
        };
        out.push(format!(
            "  {} {}{ahead}",
            limit["label"].as_str().unwrap_or(&key),
            pct(limit["percent"].as_f64().unwrap_or(0.0))
        ));
    }
    out
}

fn history_lines(page: &HistoryPage, tz: &TimeZone) -> Vec<String> {
    let whose = page.agent_id.as_deref().map_or("main", short);
    let before = page.before.as_deref().map_or("the end", short);
    let head = format!(
        "history {} {whose} before {before}:",
        short(&page.session_id)
    );
    if let Some(reason) = &page.reason {
        return vec![format!("{head} refused: {reason}")];
    }
    let mut out = vec![format!(
        "{head} {} rows{}",
        page.rows.len(),
        if page.start { ", from the start" } else { "" }
    )];
    out.extend(page.rows.iter().map(|row| {
        format!(
            "  {} {} {}",
            clock(row.at_ms, tz, "%H:%M:%S"),
            row.uuid,
            row_summary(row)
        )
    }));
    out
}

fn git_target(session_id: &str, agent_id: Option<&str>) -> String {
    format!("{} {}", short(session_id), agent_id.map_or("main", short))
}

fn git_refused(what: &str, target: String, reason: &str) -> Vec<String> {
    vec![format!("git {what} {target} refused: {reason}")]
}

fn git_head_name(branch: Option<&str>, oid: Option<&str>) -> String {
    match (branch, oid) {
        (Some(b), Some(o)) => format!("{b}@{}", &o[..o.len().min(10)]),
        (Some(b), None) => format!("{b} (no commits)"),
        (None, Some(o)) => format!("detached@{}", &o[..o.len().min(10)]),
        (None, None) => "-".to_string(),
    }
}

fn git_file_line(f: &GitFile) -> String {
    let counts = if f.binary {
        "binary".to_string()
    } else {
        match (f.additions, f.deletions) {
            (Some(a), Some(d)) => format!("+{a} -{d}"),
            (Some(a), None) => format!("+{a}"),
            (None, Some(d)) => format!("-{d}"),
            (None, None) => String::new(),
        }
    };
    let path = match &f.old_path {
        Some(old) => format!("{old} -> {}", f.path),
        None => f.path.clone(),
    };
    let counts = if counts.is_empty() {
        counts
    } else {
        format!("{counts} ")
    };
    format!("{} {counts}{path}", f.status)
}

fn git_log_lines(page: &GitLogPage, tz: &TimeZone) -> Vec<String> {
    let target = git_target(&page.session_id, page.agent_id.as_deref());
    if let Some(reason) = &page.reason {
        return git_refused("log", target, reason);
    }
    let head = page.head.as_ref().map_or("-".to_string(), |h| {
        git_head_name(h.branch.as_deref(), h.oid.as_deref())
    });
    let mut out = vec![format!(
        "git log {target} {} head {head}: {} commits from {}{}",
        page.folder.as_deref().unwrap_or("-"),
        page.commits.len(),
        page.skip,
        if page.more { ", more" } else { "" }
    )];
    for c in &page.commits {
        let parents = if c.parents.is_empty() {
            "-".to_string()
        } else {
            c.parents
                .iter()
                .map(|p| &p[..p.len().min(7)])
                .collect::<Vec<_>>()
                .join(",")
        };
        let refs = if c.refs.is_empty() {
            String::new()
        } else {
            let names: Vec<String> = c
                .refs
                .iter()
                .map(|r| match r.kind {
                    GitRefKind::Tag => format!("tag:{}", r.name),
                    _ if r.current => format!("*{}", r.name),
                    _ => r.name.clone(),
                })
                .collect();
            format!(" [{}]", names.join(", "))
        };
        out.push(format!(
            "{} {parents} {} {}{refs} {}",
            &c.oid[..c.oid.len().min(10)],
            clock(c.time_ms, tz, "%Y-%m-%d"),
            c.author,
            c.subject
        ));
    }
    out
}

fn git_commit_lines(info: &GitCommitInfo, tz: &TimeZone) -> Vec<String> {
    let target = git_target(&info.session_id, info.agent_id.as_deref());
    let what = format!("commit {}", &info.oid[..info.oid.len().min(10)]);
    if let Some(reason) = &info.reason {
        return git_refused(&what, target, reason);
    }
    let by = info.commit.as_ref().map_or(String::new(), |c| {
        format!(" {} {}", c.author, clock(c.time_ms, tz, "%Y-%m-%d %H:%M"))
    });
    let mut out = vec![format!(
        "git {what} {target}{by}: {} files",
        info.files.len()
    )];
    out.extend(info.message.lines().map(|l| format!("  {l}")));
    out.extend(info.files.iter().map(|f| format!("  {}", git_file_line(f))));
    if info.files_cut {
        out.push("  (more files than listed)".to_string());
    }
    out
}

fn git_status_lines(info: &GitStatusInfo) -> Vec<String> {
    let target = git_target(&info.session_id, info.agent_id.as_deref());
    if let Some(reason) = &info.reason {
        return git_refused("status", target, reason);
    }
    let mut head = format!(
        "git status {target} {} {}",
        info.folder.as_deref().unwrap_or("-"),
        git_head_name(info.branch.as_deref(), info.oid.as_deref())
    );
    if let Some(up) = &info.upstream {
        head.push_str(&format!(
            " upstream {up} +{} -{}",
            info.ahead.unwrap_or(0),
            info.behind.unwrap_or(0)
        ));
    }
    let mut out = vec![head];
    for (name, list) in [
        ("staged", &info.staged),
        ("unstaged", &info.unstaged),
        ("untracked", &info.untracked),
    ] {
        if list.is_empty() {
            continue;
        }
        out.push(format!("  {name} {}:", list.len()));
        out.extend(list.iter().map(|f| format!("    {}", git_file_line(f))));
    }
    if out.len() == 1 {
        out.push("  clean".to_string());
    }
    if info.files_cut {
        out.push("  (more files than listed)".to_string());
    }
    out
}

fn git_diff_lines(d: &GitDiffText) -> Vec<String> {
    let r = &d.diff;
    let source = match r.source {
        GitDiffSource::Commit => format!(
            "commit {}",
            r.oid.as_deref().map_or("-", |o| &o[..o.len().min(10)])
        ),
        GitDiffSource::Staged => "staged".to_string(),
        GitDiffSource::Unstaged => "unstaged".to_string(),
        GitDiffSource::Untracked => "untracked".to_string(),
    };
    let target = git_target(&r.session_id, r.agent_id.as_deref());
    let what = format!("diff {source} {}", r.path);
    if let Some(reason) = &d.reason {
        return git_refused(&what, target, reason);
    }
    let mut out = vec![format!("git {what} {target}")];
    out.extend(d.text.lines().map(str::to_string));
    if d.binary {
        out.push("binary".to_string());
    } else if d.text.is_empty() {
        out.push("(empty diff)".to_string());
    }
    if d.cut {
        let shown = d.text.lines().count();
        out.push(if d.lines > 0 {
            format!("cut at {shown} of {} lines", d.lines)
        } else {
            format!("cut at {shown} lines")
        });
    }
    out
}

fn queue_state(item: &QueueItem) -> &'static str {
    if item.done_ms.is_some() {
        "done"
    } else if item.cleared_ms.is_some() {
        "cleared"
    } else if item.seen_ms.is_some() {
        "open"
    } else {
        "unseen"
    }
}

fn queue_kind(kind: QueueKind) -> &'static str {
    match kind {
        QueueKind::Done => "done",
        QueueKind::Problem => "problem",
        QueueKind::Action => "action",
        QueueKind::Decision => "decision",
        QueueKind::Other => "other",
    }
}

fn item_line(item: &QueueItem) -> String {
    let mut line = format!(
        "item {} {} {} [{}] {} \"{}\": {}",
        item.id,
        queue_kind(item.kind),
        queue_state(item),
        item.project.name,
        item.key,
        item.title,
        item.lines.join(" / ")
    );
    if !item.new_lines.is_empty() {
        let new: Vec<String> = item.new_lines.iter().map(usize::to_string).collect();
        line.push_str(&format!(" new {}", new.join(",")));
    }
    if let Some(a) = &item.answer {
        line.push_str(&format!(" answer \"{}\" by {}", a.text, a.by));
        if let Some(session) = &a.session_id {
            line.push_str(&format!(" to {}", short(session)));
        }
    }
    line
}

/// The item's line, then a line per file.
fn item_lines(item: &QueueItem) -> Vec<String> {
    let mut out = vec![item_line(item)];
    for (n, f) in item.files.iter().enumerate() {
        let label = f
            .label
            .as_deref()
            .map_or(String::new(), |l| format!(" ({l})"));
        out.push(format!("file {n}: {} {}{label}", f.name, f.size));
    }
    out
}

fn opened_text(ms: Option<u64>, tz: &TimeZone) -> String {
    ms.map_or_else(|| "never".to_string(), |ms| clock(ms, tz, "%H:%M"))
}

fn queue_lines(msg: &ServerMsg, tz: &TimeZone) -> Vec<String> {
    match msg {
        ServerMsg::Queue(list) => {
            let mut out = vec![format!(
                "queue {} items, last opened {}",
                list.items.len(),
                opened_text(list.last_opened_ms, tz)
            )];
            out.extend(list.items.iter().flat_map(item_lines));
            out
        }
        ServerMsg::QueueChanged {
            items,
            removed,
            last_opened_ms,
        } => {
            let mut out: Vec<String> = items.iter().flat_map(item_lines).collect();
            out.extend(removed.iter().map(|id| format!("item removed {id}")));
            if let (true, Some(ms)) = (out.is_empty(), last_opened_ms) {
                out.push(format!("queue opened {}", opened_text(Some(*ms), tz)));
            }
            out
        }
        ServerMsg::QueueResult {
            item_id,
            accepted,
            reason,
            session_id,
        } => vec![if *accepted {
            match session_id {
                Some(session) => format!("queue {item_id} accepted to {}", short(session)),
                None => format!("queue {item_id} accepted"),
            }
        } else {
            format!(
                "queue {item_id} refused {}",
                reason.as_deref().unwrap_or("-")
            )
        }],
        _ => Vec::new(),
    }
}

/// The lines to print for one message. `now_ms` stamps event lines.
pub fn lines(msg: &ServerMsg, now_ms: u64, tz: &TimeZone) -> Vec<String> {
    match msg {
        ServerMsg::Snapshot {
            hub,
            seq,
            sessions,
            notifications,
        } => board(hub, *seq, sessions, notifications, tz),
        ServerMsg::Event {
            event: Event::Notification(n),
            ..
        } => vec![notification_line(n)],
        ServerMsg::Event {
            event:
                Event::NotificationWithdrawn {
                    notification_id,
                    reason,
                    ..
                },
            ..
        } => vec![format!("withdrawn {notification_id} {reason}")],
        ServerMsg::GitLog(page) => git_log_lines(page, tz),
        ServerMsg::GitCommit(info) => git_commit_lines(info, tz),
        ServerMsg::GitStatus(info) => git_status_lines(info),
        ServerMsg::GitDiff(d) => git_diff_lines(d),
        ServerMsg::Queue(_) | ServerMsg::QueueChanged { .. } | ServerMsg::QueueResult { .. } => {
            queue_lines(msg, tz)
        }
        ServerMsg::Watching { session_ids } => vec![format!(
            "watching {}",
            if session_ids.is_empty() {
                "-".to_string()
            } else {
                session_ids
                    .iter()
                    .map(|id| short(id))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        )],
        ServerMsg::Event { event, .. } => {
            let mut out = vec![event_line(event, now_ms, tz)];
            if let Event::QuestionOpened(q) = event {
                out.extend(question_detail(q));
            }
            out
        }
        ServerMsg::AnswerResult {
            question_id,
            accepted,
            reason,
            ..
        } => vec![if *accepted {
            format!("answer to {question_id} accepted")
        } else {
            format!(
                "answer to {question_id} refused: {}",
                reason.as_deref().unwrap_or("-")
            )
        }],
        ServerMsg::Command(c) => vec![command_line(c, tz)],
        ServerMsg::History(page) => history_lines(page, tz),
        ServerMsg::Roots(options) => roots_lines(options),
        ServerMsg::Folder(listing) => folder_lines(listing),
        ServerMsg::FolderCreated(created) => vec![created_line(created)],
        ServerMsg::Start(start) => start_lines(start, tz),
        ServerMsg::Usage(usage) => usage_lines(usage, tz),
        ServerMsg::Locks(locks) => locks_lines(locks, tz),
        ServerMsg::SlashCommands(list) => slash_lines(list),
        // `Known::note` prints the outcome of a transfer.
        ServerMsg::QueueFile(_) => Vec::new(),
        ServerMsg::Image(image) => vec![match (&image.tool, &image.reason) {
            (Some(t), Some(reason)) => {
                format!(
                    "tool image {}[{}] refused: {reason}",
                    t.tool_use_id, t.index
                )
            }
            (Some(t), None) => format!(
                "tool image {}[{}]: {}, {} bytes",
                t.tool_use_id,
                t.index,
                image.media_type.as_deref().unwrap_or("-"),
                image
                    .data
                    .as_deref()
                    .and_then(crate::server::images::decode_base64)
                    .map_or(0, |b| b.len())
            ),
            (None, Some(reason)) => format!("image {} refused: {reason}", image.path),
            (None, None) => format!(
                "image {}: {}, {} bytes of base64",
                image.path,
                image.media_type.as_deref().unwrap_or("-"),
                image.data.as_ref().map_or(0, String::len)
            ),
        }],
        ServerMsg::Projects(list) => project_lines(list, tz),
        ServerMsg::ProjectSessions(list) => past_session_lines(list, tz),
        ServerMsg::Welcome { .. }
        | ServerMsg::Resumed { .. }
        | ServerMsg::Refused { .. }
        | ServerMsg::Peer { .. } => Vec::new(),
    }
}

/// The sessions and agents the watch has seen, to resolve `prompt`, `abort` and `note` against.
#[derive(Debug, Default)]
pub struct Known {
    sessions: BTreeMap<String, BTreeSet<String>>,
    /// From the last `Roots`, for `ls`, `mkdir` and `start` to name a root by its number.
    roots: Vec<String>,
    /// The file each `image-get` writes its image to, by the stored path asked for.
    image_out: std::cell::RefCell<BTreeMap<String, String>>,
    /// The `queue-file` transfers under way, by item and index.
    file_xfers: std::cell::RefCell<BTreeMap<(String, u32), FileXfer>>,
    /// The tips and next `skip` of the last `git-log` page of each session and agent, for `more`.
    git_pages: BTreeMap<(String, Option<String>), (Vec<String>, u32)>,
    /// The tasks and crons last printed for each session, to print them again only when they change.
    running: BTreeMap<String, (Vec<BackgroundTask>, Vec<CronJob>)>,
}

/// A `queue-file` transfer: the chunks are asked one after the other and appended to `out`.
#[derive(Debug)]
struct FileXfer {
    out: String,
    file_id: Option<String>,
    written: u64,
}

impl FileXfer {
    /// Appends the chunk to the out file. `Ok(Some(line))` when the file is complete, `Ok(None)`
    /// when the next chunk is due, `Err(reason)` when the transfer must stop.
    fn accept(&mut self, chunk: &QueueFileChunk) -> Result<Option<String>, String> {
        if let Some(reason) = &chunk.reason {
            return Err(reason.clone());
        }
        if self.file_id.is_some() && self.file_id != chunk.file_id {
            return Err("changed".to_string());
        }
        self.file_id = chunk.file_id.clone();
        let bytes = chunk
            .data
            .as_deref()
            .and_then(crate::server::images::decode_base64)
            .ok_or("read_failed")?;
        if chunk.offset != self.written || (bytes.is_empty() && self.written < chunk.size) {
            return Err("bad_offset".to_string());
        }
        std::fs::OpenOptions::new()
            .append(true)
            .open(&self.out)
            .and_then(|mut f| f.write_all(&bytes))
            .map_err(|e| format!("can't write {}: {e}", self.out))?;
        self.written += bytes.len() as u64;
        Ok((self.written >= chunk.size)
            .then(|| format!("saved {} ({} bytes)", self.out, self.written)))
    }
}

/// The one id that is `id`, or starts or ends with it.
fn resolve<'a>(
    ids: impl Iterator<Item = &'a String>,
    id: &str,
    what: &str,
) -> Result<String, String> {
    let ids: Vec<&String> = ids.collect();
    if let Some(exact) = ids.iter().find(|i| i.as_str() == id) {
        return Ok((*exact).clone());
    }
    let found: Vec<&&String> = ids
        .iter()
        .filter(|i| i.starts_with(id) || i.ends_with(id))
        .collect();
    match found.as_slice() {
        [one] => Ok((**one).clone()),
        [] => Err(format!("no {what} matches {id}")),
        _ => Err(format!("{id} matches several {what}s")),
    }
}

impl Known {
    /// The entry lines for a session whose tasks or crons changed since the last one printed;
    /// `none` for a list that has just become empty.
    pub fn changed_running(&mut self, msg: &ServerMsg, tz: &TimeZone) -> Vec<String> {
        match msg {
            ServerMsg::Snapshot { sessions, .. } => {
                self.running = sessions
                    .iter()
                    .filter(|s| !s.info.tasks.is_empty() || !s.info.crons.is_empty())
                    .map(|s| {
                        (
                            s.info.session_id.clone(),
                            (s.info.tasks.clone(), s.info.crons.clone()),
                        )
                    })
                    .collect();
                Vec::new()
            }
            ServerMsg::Event {
                event: Event::SessionRemoved { session_id },
                ..
            } => {
                self.running.remove(session_id);
                Vec::new()
            }
            ServerMsg::Event {
                event: Event::SessionUpdated(info),
                ..
            } => {
                let now = (info.tasks.clone(), info.crons.clone());
                let before = self
                    .running
                    .get(&info.session_id)
                    .cloned()
                    .unwrap_or_default();
                if before == now {
                    return Vec::new();
                }
                let mut out = Vec::new();
                if info.tasks != before.0 && info.tasks.is_empty() {
                    out.push("  tasks none".to_string());
                }
                if info.crons != before.1 && info.crons.is_empty() {
                    out.push("  crons none".to_string());
                }
                out.extend(running_lines(info, tz));
                if now == Default::default() {
                    self.running.remove(&info.session_id);
                } else {
                    self.running.insert(info.session_id.clone(), now);
                }
                out
            }
            _ => Vec::new(),
        }
    }

    /// Takes in a message from the hub. Returns the messages to send (the next chunk of a file)
    /// and lines to print (a transfer's end).
    pub fn note(&mut self, msg: &ServerMsg) -> (Vec<ClientMsg>, Vec<String>) {
        if let ServerMsg::QueueFile(chunk) = msg {
            return self.note_chunk(chunk);
        }
        self.note_state(msg);
        (Vec::new(), Vec::new())
    }

    fn note_chunk(&mut self, chunk: &QueueFileChunk) -> (Vec<ClientMsg>, Vec<String>) {
        let name = format!("file {}[{}]", chunk.item_id, chunk.index);
        let key = (chunk.item_id.clone(), chunk.index);
        let mut xfers = self.file_xfers.borrow_mut();
        let Some(xfer) = xfers.get_mut(&key) else {
            return (Vec::new(), Vec::new());
        };
        match xfer.accept(chunk) {
            Err(reason) => {
                xfers.remove(&key);
                (Vec::new(), vec![format!("{name} refused: {reason}")])
            }
            Ok(None) => {
                let next = ClientMsg::QueueFile {
                    item_id: chunk.item_id.clone(),
                    index: chunk.index,
                    offset: xfer.written,
                };
                (vec![next], Vec::new())
            }
            Ok(Some(done)) => {
                xfers.remove(&key);
                (Vec::new(), vec![format!("{name} {done}")])
            }
        }
    }

    fn note_state(&mut self, msg: &ServerMsg) {
        match msg {
            ServerMsg::Roots(options) => self.roots = options.roots.clone(),
            ServerMsg::GitLog(page) if page.reason.is_none() => {
                let next = page.skip + u32::try_from(page.commits.len()).unwrap_or(u32::MAX);
                self.git_pages.insert(
                    (page.session_id.clone(), page.agent_id.clone()),
                    (page.tips.clone(), next),
                );
            }
            ServerMsg::Image(image) => {
                let out = self.image_out.borrow_mut().remove(&image.path);
                let bytes = image
                    .data
                    .as_deref()
                    .and_then(crate::server::images::decode_base64);
                if let (Some(out), Some(bytes)) = (out, bytes)
                    && let Err(e) = std::fs::write(&out, bytes)
                {
                    eprintln!("can't write {out}: {e}");
                }
            }
            ServerMsg::Snapshot { sessions, .. } => {
                self.sessions = sessions
                    .iter()
                    .map(|s| {
                        let agents = s.agents.iter().map(|a| a.info.id.clone()).collect();
                        (s.info.session_id.clone(), agents)
                    })
                    .collect();
            }
            ServerMsg::Event { event, .. } => match event {
                Event::SessionUpdated(info) => {
                    self.sessions.entry(info.session_id.clone()).or_default();
                }
                Event::SessionRemoved { session_id } => {
                    self.sessions.remove(session_id);
                }
                Event::AgentUpdated { session_id, agent } => {
                    self.sessions
                        .entry(session_id.clone())
                        .or_default()
                        .insert(agent.info.id.clone());
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// `prompt <session> <text>`, `abort <session>`, `note <session> <agent> <text>` or `history
    /// <session> [<agent>|main] [<before>|-] [<limit>]`, `usage`, `watch <session> [off]`, `opened
    /// <session>`, `seen|back|done <item>`, `queue-opened`, `decide <item> <text>`, ids as a unique start or end (`history`
    /// also takes a full id the watch hasn't seen), or one of `parse_start`'s; `None` when the line
    /// is none of these. `command_id` is also a start's id.
    pub fn parse(&self, line: &str, command_id: &str) -> Option<Result<ClientMsg, String>> {
        let line = line.trim();
        let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match verb {
            "history" => return Some(self.parse_history(rest)),
            "git-log" | "git-commit" | "git-status" | "git-diff" => {
                return Some(self.parse_git(verb, rest));
            }
            "image" => return Some(self.parse_image(rest, command_id)),
            "slash" => {
                let session = rest.trim();
                if session.is_empty() || session.contains(char::is_whitespace) {
                    return Some(Err("usage: slash <session>".to_string()));
                }
                return Some(
                    resolve(self.sessions.keys(), session, "session")
                        .map(|session_id| ClientMsg::SlashCommands { session_id }),
                );
            }
            "image-get" => {
                let words: Vec<&str> = rest.split_whitespace().collect();
                let [path, out] = words.as_slice() else {
                    return Some(Err("usage: image-get <path> <out file>".to_string()));
                };
                self.image_out
                    .borrow_mut()
                    .insert((*path).to_string(), (*out).to_string());
                return Some(Ok(ClientMsg::Image {
                    path: (*path).to_string(),
                }));
            }
            "queue-file" => {
                let words: Vec<&str> = rest.split_whitespace().collect();
                let [item, index, out] = words.as_slice() else {
                    return Some(Err(
                        "usage: queue-file <item> <index> <out file>".to_string()
                    ));
                };
                let Ok(index) = index.parse::<u32>() else {
                    return Some(Err(
                        "usage: queue-file <item> <index> <out file>".to_string()
                    ));
                };
                if let Err(e) = std::fs::File::create(out) {
                    return Some(Err(format!("can't write {out}: {e}")));
                }
                self.file_xfers.borrow_mut().insert(
                    ((*item).to_string(), index),
                    FileXfer {
                        out: (*out).to_string(),
                        file_id: None,
                        written: 0,
                    },
                );
                return Some(Ok(ClientMsg::QueueFile {
                    item_id: (*item).to_string(),
                    index,
                    offset: 0,
                }));
            }
            "tool-image" => return Some(self.parse_tool_image(rest)),
            "usage" if rest.trim().is_empty() => return Some(Ok(ClientMsg::Usage)),
            "watch" => {
                let words: Vec<&str> = rest.split_whitespace().collect();
                let (session, watch) = match words.as_slice() {
                    [session] => (*session, true),
                    [session, "off"] => (*session, false),
                    _ => return Some(Err("usage: watch <session> [off]".to_string())),
                };
                return Some(
                    resolve(self.sessions.keys(), session, "session")
                        .map(|session_id| ClientMsg::Watch { session_id, watch }),
                );
            }
            "opened" => {
                let session = rest.trim();
                if session.is_empty() || session.contains(char::is_whitespace) {
                    return Some(Err("usage: opened <session>".to_string()));
                }
                return Some(
                    resolve(self.sessions.keys(), session, "session")
                        .map(|session_id| ClientMsg::Opened { session_id }),
                );
            }
            "seen" | "back" | "done" => {
                let id = rest.trim();
                if id.is_empty() || id.contains(char::is_whitespace) {
                    return Some(Err(format!("usage: {verb} <item>")));
                }
                let mark = match verb {
                    "seen" => QueueMark::Seen,
                    "back" => QueueMark::Back,
                    _ => QueueMark::Done,
                };
                return Some(Ok(ClientMsg::QueueMark {
                    item_id: id.to_string(),
                    mark,
                }));
            }
            "queue-opened" if rest.trim().is_empty() => return Some(Ok(ClientMsg::QueueOpened)),
            "decide" => {
                return Some(match rest.trim().split_once(char::is_whitespace) {
                    Some((id, text)) if !text.trim().is_empty() => Ok(ClientMsg::QueueAnswer {
                        item_id: id.to_string(),
                        text: text.trim().to_string(),
                    }),
                    _ => Err("usage: decide <item> <text>".to_string()),
                });
            }
            "roots" | "ls" | "mkdir" | "start" | "projects" | "sessions" | "resume"
            | "orchestrator" => {
                return Some(self.parse_start(verb, rest, command_id));
            }
            _ => {}
        }
        let usage = match verb {
            "prompt" => "usage: prompt <session> <text>",
            "abort" => "usage: abort <session>",
            "stop" => "usage: stop <session>",
            "note" => "usage: note <session> <agent> <text>",
            "model" => "usage: model <session> <model|-> [<effort>]",
            _ => return None,
        };
        Some(self.parse_command(verb, rest.trim(), command_id, usage))
    }

    /// A root by its number in the last `roots` reply, or as written.
    fn root(&self, given: &str) -> String {
        given
            .parse::<usize>()
            .ok()
            .and_then(|n| self.roots.get(n.wrapping_sub(1)))
            .cloned()
            .unwrap_or_else(|| given.to_string())
    }

    /// `orchestrator`, `projects`, `sessions <root> <path>|-`, `resume <root> <path>|- <id> [<model>]`, `roots`, `ls <root> [<path>]`, `mkdir <root> <path>|- <name>` or `start <root> <path>|-
    /// [<model>|-] [<agent>]`; a root by its number or in full. `start` and `resume` take
    /// `--backend <id>` anywhere after the verb.
    fn parse_start(&self, verb: &str, rest: &str, start_id: &str) -> Result<ClientMsg, String> {
        let mut words: Vec<&str> = rest.split_whitespace().collect();
        let mut backend = None;
        if matches!(verb, "start" | "resume")
            && let Some(at) = words.iter().position(|w| *w == "--backend")
        {
            let id = words
                .get(at + 1)
                .ok_or_else(|| "--backend takes a backend's id".to_string())?;
            backend = Some(id.to_string());
            words.drain(at..at + 2);
        }
        let path = |i: usize| {
            words
                .get(i)
                .filter(|p| **p != "-")
                .map_or_else(String::new, |p| p.to_string())
        };
        let given = |i: usize| words.get(i).filter(|w| **w != "-").map(|w| w.to_string());
        match (verb, words.len()) {
            ("roots", 0) => Ok(ClientMsg::Roots),
            ("projects", 0) => Ok(ClientMsg::Projects),
            ("orchestrator", 0) => Ok(ClientMsg::StartOrchestrator {
                start_id: start_id.to_string(),
            }),
            ("sessions", 1..=2) => Ok(ClientMsg::ProjectSessions {
                root: self.root(words[0]),
                path: path(1),
            }),
            ("resume", 3..=4) => Ok(ClientMsg::Start {
                backend,
                start_id: start_id.to_string(),
                root: self.root(words[0]),
                path: path(1),
                model: given(3),
                agent: None,
                resume: Some(words[2].to_string()),
            }),
            ("ls", 1..=2) => Ok(ClientMsg::Folder {
                root: self.root(words[0]),
                path: path(1),
            }),
            ("mkdir", 3) => Ok(ClientMsg::CreateFolder {
                root: self.root(words[0]),
                path: path(1),
                name: words[2].to_string(),
            }),
            ("start", 1..=4) => Ok(ClientMsg::Start {
                backend,
                start_id: start_id.to_string(),
                root: self.root(words[0]),
                path: path(1),
                model: given(2),
                agent: given(3),
                resume: None,
            }),
            ("roots", _) => Err("usage: roots".to_string()),
            ("projects", _) => Err("usage: projects".to_string()),
            ("orchestrator", _) => Err("usage: orchestrator".to_string()),
            ("sessions", _) => Err("usage: sessions <root> <path>|-".to_string()),
            ("resume", _) => Err("usage: resume <root> <path>|- <id> [<model>]".to_string()),
            ("ls", _) => Err("usage: ls <root> [<path>]".to_string()),
            ("mkdir", _) => Err("usage: mkdir <root> <path>|- <name>".to_string()),
            _ => Err("usage: start <root> <path>|- [<model>|-] [<agent>]".to_string()),
        }
    }

    /// `image <session> <file> [<text>]`: a prompt with one image read from `file`.
    fn parse_image(&self, rest: &str, command_id: &str) -> Result<ClientMsg, String> {
        const USAGE: &str = "usage: image <session> <file> [<text>]";
        let mut words = rest.trim().splitn(3, char::is_whitespace);
        let (Some(session), Some(file)) = (words.next(), words.next()) else {
            return Err(USAGE.to_string());
        };
        let session_id = resolve(self.sessions.keys(), session, "session")?;
        let media_type = match Path::new(file).extension().and_then(|e| e.to_str()) {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("webp") => "image/webp",
            Some("gif") => "image/gif",
            _ => return Err("an image is a .png, .jpg, .webp or .gif file".to_string()),
        };
        let bytes = std::fs::read(file).map_err(|e| format!("can't read {file}: {e}"))?;
        Ok(ClientMsg::Command {
            session_id,
            command_id: command_id.to_string(),
            action: Action::Prompt {
                text: words.next().unwrap_or("").trim().to_string(),
                images: vec![PromptImage {
                    media_type: media_type.to_string(),
                    data: Some(crate::server::images::encode_base64(&bytes)),
                    path: None,
                }],
            },
        })
    }

    fn parse_tool_image(&self, rest: &str) -> Result<ClientMsg, String> {
        const USAGE: &str = "usage: tool-image <session> <tool_use_id> [<index>] [<agent>]";
        let words: Vec<&str> = rest.split_whitespace().collect();
        if words.len() < 2 || words.len() > 4 {
            return Err(USAGE.to_string());
        }
        let session_id = resolve(self.sessions.keys(), words[0], "session")?;
        let index = match words.get(2) {
            None => 0,
            Some(n) => n.parse().map_err(|_| USAGE.to_string())?,
        };
        let agent_id = match words.get(3) {
            None => None,
            Some(agent) => {
                let agents = self.sessions.get(&session_id);
                Some(resolve(agents.into_iter().flatten(), agent, "agent")?)
            }
        };
        Ok(ClientMsg::ToolImage(ToolImageRef {
            session_id,
            agent_id,
            tool_use_id: words[1].to_string(),
            index,
        }))
    }

    /// The session and agent a git command names; the agent is `main` (or absent) for the session's own.
    fn git_target(
        &self,
        session: &str,
        agent: Option<&str>,
    ) -> Result<(String, Option<String>), String> {
        let session_id = resolve(self.sessions.keys(), session, "session")?;
        let agent_id = match agent {
            None | Some("main") | Some("-") => None,
            Some(agent) => {
                let agents = self.sessions.get(&session_id);
                Some(resolve(agents.into_iter().flatten(), agent, "agent")?)
            }
        };
        Ok((session_id, agent_id))
    }

    fn parse_git(&self, verb: &str, rest: &str) -> Result<ClientMsg, String> {
        const LOG: &str = "usage: git-log <session> [<agent>|main] [more]";
        const COMMIT: &str = "usage: git-commit <session> <agent>|main <oid>";
        const STATUS: &str = "usage: git-status <session> [<agent>|main]";
        const DIFF: &str = "usage: git-diff <session> <agent>|main <oid>|staged|unstaged|untracked <path> [<old_path>]";
        let words: Vec<&str> = rest.split_whitespace().collect();
        match verb {
            "git-log" => {
                let more = words.last() == Some(&"more") && words.len() > 1;
                let words = if more {
                    &words[..words.len() - 1]
                } else {
                    &words[..]
                };
                if words.is_empty() || words.len() > 2 {
                    return Err(LOG.to_string());
                }
                let (session_id, agent_id) = self.git_target(words[0], words.get(1).copied())?;
                let (skip, tips) = if more {
                    match self.git_pages.get(&(session_id.clone(), agent_id.clone())) {
                        Some((tips, next)) => (*next, tips.clone()),
                        None => return Err("no earlier git-log page to continue".to_string()),
                    }
                } else {
                    (0, Vec::new())
                };
                Ok(ClientMsg::GitLog {
                    session_id,
                    agent_id,
                    skip,
                    tips,
                    limit: None,
                })
            }
            "git-commit" => {
                let [session, agent, oid] = words.as_slice() else {
                    return Err(COMMIT.to_string());
                };
                let (session_id, agent_id) = self.git_target(session, Some(agent))?;
                Ok(ClientMsg::GitCommit {
                    session_id,
                    agent_id,
                    oid: (*oid).to_string(),
                })
            }
            "git-status" => {
                if words.is_empty() || words.len() > 2 {
                    return Err(STATUS.to_string());
                }
                let (session_id, agent_id) = self.git_target(words[0], words.get(1).copied())?;
                Ok(ClientMsg::GitStatus {
                    session_id,
                    agent_id,
                })
            }
            _ => {
                if !(4..=5).contains(&words.len()) {
                    return Err(DIFF.to_string());
                }
                let (session_id, agent_id) = self.git_target(words[0], Some(words[1]))?;
                let (source, oid) = match words[2] {
                    "staged" => (GitDiffSource::Staged, None),
                    "unstaged" => (GitDiffSource::Unstaged, None),
                    "untracked" => (GitDiffSource::Untracked, None),
                    oid => (GitDiffSource::Commit, Some(oid.to_string())),
                };
                Ok(ClientMsg::GitDiff(GitDiffRef {
                    session_id,
                    agent_id,
                    source,
                    oid,
                    path: words[3].to_string(),
                    old_path: words.get(4).map(|p| (*p).to_string()),
                }))
            }
        }
    }

    fn parse_history(&self, rest: &str) -> Result<ClientMsg, String> {
        const USAGE: &str = "usage: history <session> [<agent>|main] [<before>|-] [<limit>]";
        let words: Vec<&str> = rest.split_whitespace().collect();
        if words.is_empty() || words.len() > 4 {
            return Err(USAGE.to_string());
        }
        let or_full = |found: Result<String, String>, id: &str| {
            found.or_else(|e| {
                if id.len() >= 17 {
                    Ok(id.to_string())
                } else {
                    Err(e)
                }
            })
        };
        let session_id = or_full(resolve(self.sessions.keys(), words[0], "session"), words[0])?;
        let agent_id = match words.get(1) {
            None | Some(&"main") | Some(&"-") => None,
            Some(agent) => {
                let agents = self.sessions.get(&session_id);
                let found = resolve(agents.into_iter().flatten(), agent, "agent");
                Some(or_full(found, agent)?)
            }
        };
        let before = words.get(2).filter(|b| **b != "-").map(|b| b.to_string());
        let limit = match words.get(3) {
            None => None,
            Some(n) => Some(n.parse().map_err(|_| USAGE.to_string())?),
        };
        Ok(ClientMsg::History {
            session_id,
            agent_id,
            before,
            limit,
        })
    }

    fn parse_command(
        &self,
        verb: &str,
        rest: &str,
        command_id: &str,
        usage: &str,
    ) -> Result<ClientMsg, String> {
        let (session, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        if session.is_empty() {
            return Err(usage.to_string());
        }
        let session_id = resolve(self.sessions.keys(), session, "session")?;
        let rest = rest.trim();
        let action = match verb {
            "prompt" if !rest.is_empty() => Action::Prompt {
                text: rest.to_string(),
                images: Vec::new(),
            },
            "abort" if rest.is_empty() => Action::Abort,
            "stop" if rest.is_empty() => Action::Stop,
            "model" => {
                let words: Vec<&str> = rest.split_whitespace().collect();
                let given = |i: usize| words.get(i).filter(|w| **w != "-").map(|w| w.to_string());
                let (model, effort) = (given(0), given(1));
                if words.len() > 2 || (model.is_none() && effort.is_none()) {
                    return Err(usage.to_string());
                }
                Action::SetModel { model, effort }
            }
            "note" => {
                let (agent, text) = rest.split_once(char::is_whitespace).ok_or(usage)?;
                let agents = &self.sessions[&session_id];
                Action::Note {
                    agent_id: resolve(agents.iter(), agent, "agent")?,
                    text: text.trim().to_string(),
                }
            }
            _ => return Err(usage.to_string()),
        };
        Ok(ClientMsg::Command {
            session_id,
            command_id: command_id.to_string(),
            action,
        })
    }
}

/// Closed questions the watch still lets you answer, so the hub's refusal of a late answer shows.
const CLOSED_KEPT: usize = 20;

/// The questions as the watch has seen them, to resolve `answer` commands against: the open ones,
/// and the last few closed.
#[derive(Debug, Default)]
pub struct OpenQuestions {
    open: Vec<OpenQuestion>,
    closed: Vec<OpenQuestion>,
}

impl OpenQuestions {
    pub fn note(&mut self, msg: &ServerMsg) {
        match msg {
            ServerMsg::Snapshot { sessions, .. } => {
                self.open = sessions
                    .iter()
                    .flat_map(|s| s.questions.iter().cloned())
                    .collect();
            }
            ServerMsg::Event { event, .. } => match event {
                Event::QuestionOpened(q) => {
                    self.open.retain(|o| o.question_id != q.question_id);
                    self.open.push(q.clone());
                }
                Event::QuestionClosed { question_id, .. } => {
                    if let Some(i) = self.open.iter().position(|o| &o.question_id == question_id) {
                        self.closed.push(self.open.remove(i));
                        if self.closed.len() > CLOSED_KEPT {
                            self.closed.remove(0);
                        }
                    }
                }
                Event::SessionRemoved { session_id } => {
                    self.open.retain(|o| &o.session_id != session_id);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn find(&self, id: &str) -> Result<&OpenQuestion, String> {
        let matches = |q: &&OpenQuestion| {
            q.question_id == id || q.question_id.starts_with(id) || q.question_id.ends_with(id)
        };
        for list in [&self.open, &self.closed] {
            let found: Vec<&OpenQuestion> = list.iter().filter(matches).collect();
            match found.as_slice() {
                [one] => return Ok(one),
                [] => {}
                _ => return Err(format!("{id} matches several questions")),
            }
        }
        Err(format!("no question matches {id}"))
    }

    /// `answer <id, or a unique start or end of it> <answer>[ || <answer to the next question>]`.
    /// An answer of option numbers (`2`, `1,3`) stands for those options' labels.
    pub fn parse(&self, line: &str) -> Result<ClientMsg, String> {
        let usage = "usage: answer <question id> <answer>[ || <next answer>]";
        let rest = line
            .trim()
            .strip_prefix("answer")
            .filter(|r| r.starts_with(char::is_whitespace))
            .ok_or(usage)?
            .trim_start();
        let (id, text) = rest.split_once(char::is_whitespace).ok_or(usage)?;
        let open = self.find(id)?;
        let parts: Vec<&str> = text.split("||").map(str::trim).collect();
        if parts.len() > open.questions.len() {
            return Err(format!(
                "{} answers for {} questions",
                parts.len(),
                open.questions.len()
            ));
        }
        let mut answers = Answers::new();
        for (item, part) in open.questions.iter().zip(parts) {
            if part.is_empty() {
                continue;
            }
            answers.insert(item.question.clone(), option_labels(item, part));
        }
        Ok(ClientMsg::Answer {
            session_id: open.session_id.clone(),
            question_id: open.question_id.clone(),
            answers,
        })
    }
}

/// `2` or `1, 3` as the labels of those options, when every number names one (one number only
/// for a single choice); anything else is the answer as typed.
fn option_labels(item: &Question, text: &str) -> String {
    let numbers: Option<Vec<usize>> = text
        .split(',')
        .map(|n| n.trim().parse::<usize>().ok())
        .collect();
    let labels: Option<Vec<&str>> = numbers.and_then(|numbers| {
        if numbers.len() > 1 && !item.multi_select {
            return None;
        }
        numbers
            .iter()
            .map(|n| {
                n.checked_sub(1)
                    .and_then(|i| item.options.get(i))
                    .map(|o| o.label.as_str())
            })
            .collect()
    });
    match labels {
        Some(labels) => labels.join(", "),
        None => text.to_string(),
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
    let outbox = client.outbox();
    let mut questions = OpenQuestions::default();
    let mut known = Known::default();
    let mut sent = 0u32;
    let run_id = crate::server::now_ms();
    let mut stdin = BufReader::new(tokio::io::stdin()).lines();
    let mut stdin_open = true;
    loop {
        tokio::select! {
            update = client.next() => {
                print(&update_lines(&update, crate::server::now_ms(), &tz, options.json));
                if let Update::Message(msg) = &update {
                    let entries = known.changed_running(msg, &tz);
                    if !options.json {
                        print(&entries);
                    }
                    questions.note(msg);
                    let (send, lines) = known.note(msg);
                    print(&lines);
                    for next in send {
                        let _ = outbox.send(next);
                    }
                }
                if let Update::Refused { reason } = update {
                    bail!("the hub refused this device ({reason}); pair again");
                }
            }
            line = stdin.next_line(), if stdin_open => match line {
                Ok(Some(line)) if line.trim().is_empty() => {}
                Ok(Some(line)) => {
                    let command_id = format!("w{run_id}-{}", sent + 1);
                    let parsed = known
                        .parse(&line, &command_id)
                        .unwrap_or_else(|| questions.parse(&line));
                    match parsed {
                        Ok(msg) => {
                            if matches!(
                                msg,
                                ClientMsg::Command { .. }
                                    | ClientMsg::Start { .. }
                                    | ClientMsg::StartOrchestrator { .. }
                            ) {
                                sent += 1;
                            }
                            let _ = outbox.send(msg);
                        }
                        Err(e) => print(&[e]),
                    }
                }
                Ok(None) | Err(_) => stdin_open = false,
            },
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
            backend: "claude".into(),
            capabilities: Default::default(),
            limits: Vec::new(),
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
            context: None,
            cleared_from: None,
            effort: None,
            controls: None,
            spend: None,
            active_ms: None,
            tasks: Vec::new(),
            crons: Vec::new(),
            role: None,
            project: None,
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
                context: None,
                usage: None,
                cwd: None,
            },
            first_seen_ms: T0,
            ended_ms: ended,
            report_status: None,
            busy: false,
            spend: None,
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
    fn summaries_show_figures_when_known() {
        use crate::protocol::{ContextInfo, TokenUsage};
        let mut i = info();
        assert!(!session_summary(&i).contains("ctx"));
        i.context = Some(ContextInfo {
            tokens: 123_456,
            window: Some(200_000),
            autocompact_at: Some(167_000),
        });
        assert!(session_summary(&i).contains("  ctx 123.5k/167.0k  hellos"));
        i.context = Some(ContextInfo {
            tokens: 950,
            window: Some(200_000),
            autocompact_at: None,
        });
        assert!(session_summary(&i).contains("ctx 950/200.0k"));
        i.context = Some(ContextInfo {
            tokens: 950,
            ..Default::default()
        });
        assert!(session_summary(&i).contains("ctx 950  hellos"));

        let mut a = agent("a1", None, "running", None);
        assert_eq!(agent_summary(&a), "Explore running look around");
        a.info.model = Some("haiku".into());
        a.info.context = Some(ContextInfo {
            tokens: 12_300,
            ..Default::default()
        });
        a.info.usage = Some(TokenUsage {
            output: 800,
            ..Default::default()
        });
        assert_eq!(
            agent_summary(&a),
            "Explore running look around  haiku  ctx 12.3k  out 800"
        );
    }

    #[test]
    fn percents_have_one_decimal_and_a_small_share_is_not_none() {
        assert_eq!(
            [95.0, 100.0, 10.64, 0.156, 0.05].map(pct),
            ["95.0%", "100.0%", "10.6%", "0.2%", "0.1%"]
        );
        assert_eq!([0.049, 0.0004].map(pct), ["<0.1%", "<0.1%"]);
        assert_eq!(pct(0.0), "0%");
    }

    #[test]
    fn a_spend_keeps_three_decimals_below_one_percent() {
        let spend = |all, fable| crate::protocol::Spend {
            all,
            scoped: vec![crate::protocol::ScopedSpend {
                model: "Fable".into(),
                percent: fable,
            }],
        };
        let info = SpendInfo {
            own: spend(0.0123, 0.0002),
            total: spend(1.25, 0.05),
        };
        assert_eq!(
            spend_text(&info),
            "spend 1.2% (own 0.012%) Fable 0.05% (own <0.001%)"
        );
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
                features: Vec::new(),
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
                questions: vec![],
                notifications: vec![],
            }],
            notifications: Vec::new(),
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
            features: Vec::new(),
        };
        let out = board(&hub, 0, &[], &[], &TimeZone::UTC);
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
    fn a_changed_task_or_cron_list_prints_its_entries_once() {
        let tz = TimeZone::UTC;
        let mut i = info();
        assert!(!session_summary(&i).contains("tasks"));
        i.tasks = vec![BackgroundTask {
            id: "b1".into(),
            kind: "shell".into(),
            description: "wait for build".into(),
            command: Some("sleep 600".into()),
            started_ms: Some(T0),
        }];
        i.crons = vec![CronJob {
            id: "c1".into(),
            cron: "*/2 * * * *".into(),
            human: "Every 2 minutes".into(),
            prompt: "check the queue".into(),
            recurring: true,
            next_ms: Some(T0 + 60_000),
        }];
        assert!(session_summary(&i).contains("  tasks 1  crons 1  hellos"));
        let update = |i: &SessionInfo| ServerMsg::Event {
            seq: 1,
            event: Event::SessionUpdated(i.clone()),
        };
        let mut known = Known::default();
        assert_eq!(
            known.changed_running(&update(&i), &tz),
            [
                "  task b1 shell  wait for build  since 22:13:20  $ sleep 600",
                "  cron c1 Every 2 minutes (repeating)  next 2023-11-14 22:14:20  check the queue",
            ]
        );
        assert!(known.changed_running(&update(&i), &tz).is_empty());
        i.tasks.clear();
        assert_eq!(known.changed_running(&update(&i), &tz)[0], "  tasks none");
        i.crons.clear();
        assert_eq!(known.changed_running(&update(&i), &tz), ["  crons none"]);
        assert!(known.changed_running(&update(&i), &tz).is_empty());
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
                at_ms: None,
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
                vec![
                    Block::Thinking { summary: None },
                    text(&format!("line one\n{long}")),
                ],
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
            images: vec![],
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
                features: Vec::new(),
            },
            addresses: Vec::new(),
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

    fn open_question(id: &str) -> OpenQuestion {
        serde_json::from_value(serde_json::json!({
            "session_id": "0123456789abcdef", "question_id": id, "agent_id": null,
            "asked_ms": T0,
            "questions": [
                {"question": "Which colour?", "header": "Colour",
                 "options": [{"label": "Red", "description": "warm"}, {"label": "Blue"}]},
                {"question": "Which sizes?", "header": "Size", "multi_select": true,
                 "options": [{"label": "S"}, {"label": "M"}, {"label": "L"}]}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn question_events_and_answer_results() {
        let msg = ServerMsg::Event {
            seq: 1,
            event: Event::QuestionOpened(open_question("toolu_01abc")),
        };
        assert_eq!(
            lines(&msg, T0, &TimeZone::UTC),
            vec![
                "22:13:20 01234567 main question toolu_01abc open",
                "    1. [Colour] Which colour?",
                "       1) Red: warm",
                "       2) Blue",
                "    2. [Size] Which sizes? (several)",
                "       1) S",
                "       2) M",
                "       3) L",
            ]
        );
        assert_eq!(
            event(Event::QuestionClosed {
                session_id: "0123456789abcdef".into(),
                question_id: "toolu_01abc".into(),
                outcome: QuestionOutcome::Answered,
                answers: Some(Answers::from([("Which colour?".into(), "Red".into())])),
                by: Some("phone".into()),
            }),
            "22:13:20 01234567 main question toolu_01abc answered by phone: Which colour? -> Red"
        );
        let refused = ServerMsg::AnswerResult {
            session_id: "s".into(),
            question_id: "toolu_01abc".into(),
            accepted: false,
            reason: Some("stale".into()),
        };
        assert_eq!(
            lines(&refused, T0, &TimeZone::UTC),
            vec!["answer to toolu_01abc refused: stale"]
        );
    }

    #[test]
    fn answer_commands_resolve_ids_and_option_numbers() {
        let mut open = OpenQuestions::default();
        for id in ["toolu_01abc", "toolu_02xyz"] {
            open.note(&ServerMsg::Event {
                seq: 1,
                event: Event::QuestionOpened(open_question(id)),
            });
        }
        let answers_of = |open: &OpenQuestions, line: &str| match open.parse(line) {
            Ok(ClientMsg::Answer {
                question_id,
                answers,
                ..
            }) => (question_id, answers),
            other => panic!("{other:?}"),
        };
        let (id, answers) = answers_of(&open, "answer xyz 2 || 1, 3");
        assert_eq!(id, "toolu_02xyz");
        assert_eq!(answers["Which colour?"], "Blue");
        assert_eq!(answers["Which sizes?"], "S, L");
        // Free text, out-of-range numbers and several numbers for one choice stay as typed.
        let (_, answers) = answers_of(&open, "answer toolu_01 Green please || 4");
        assert_eq!(answers["Which colour?"], "Green please");
        assert_eq!(answers["Which sizes?"], "4");
        let (_, answers) = answers_of(&open, "answer abc 1,2");
        assert_eq!(answers["Which colour?"], "1,2");
        assert!(!answers.contains_key("Which sizes?"));

        assert!(
            open.parse("answer toolu_0 Red")
                .unwrap_err()
                .contains("several")
        );
        assert!(
            open.parse("answer nope Red")
                .unwrap_err()
                .contains("no question")
        );
        assert!(open.parse("answer abc a || b || c").is_err());
        assert!(open.parse("answerabc Red").is_err());
        assert!(open.parse("answer abc").is_err());

        open.note(&ServerMsg::Event {
            seq: 2,
            event: Event::QuestionClosed {
                session_id: "0123456789abcdef".into(),
                question_id: "toolu_01abc".into(),
                outcome: QuestionOutcome::Gone,
                answers: None,
                by: None,
            },
        });
        // The open one wins a shared prefix; the closed one can still be answered, for the hub to
        // refuse.
        let (id, _) = answers_of(&open, "answer toolu_0 Red");
        assert_eq!(id, "toolu_02xyz");
        let (id, _) = answers_of(&open, "answer abc Red");
        assert_eq!(id, "toolu_01abc");
    }

    #[test]
    fn the_orchestrator_is_asked_for_and_shown() {
        let known = Known::default();
        assert_eq!(
            known.parse("orchestrator", "c1"),
            Some(Ok(ClientMsg::StartOrchestrator {
                start_id: "c1".into()
            }))
        );
        assert_eq!(
            known.parse("orchestrator x", "c1"),
            Some(Err("usage: orchestrator".into()))
        );

        let mut i = info();
        assert!(!session_summary(&i).contains("orchestrator"));
        i.role = Some(SessionRole::Orchestrator);
        assert!(session_summary(&i).contains("  orchestrator  hellos 2"));
    }

    #[test]
    fn a_start_names_a_backend_and_its_session_shows_it_with_its_limits() {
        let known = Known::default();
        let started = |line: &str| match known.parse(line, "c1") {
            Some(Ok(ClientMsg::Start {
                backend,
                model,
                path,
                ..
            })) => (backend, model, path),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            started("start /r p --backend codex m1"),
            (Some("codex".into()), Some("m1".into()), "p".into())
        );
        assert_eq!(
            started("resume /r - id --backend codex"),
            (Some("codex".into()), None, String::new())
        );
        assert_eq!(started("start /r -"), (None, None, String::new()));
        assert!(matches!(
            known.parse("start /r p --backend", "c1"),
            Some(Err(_))
        ));

        let mut i = info();
        assert!(!session_summary(&i).contains("claude  hellos"));
        i.backend = "codex".into();
        i.limits = vec![crate::protocol::LimitInfo {
            label: "5h".into(),
            percent: 12.4,
            resets_ms: None,
        }];
        assert!(session_summary(&i).contains("  5h 12%  codex  hellos 2"));
    }

    #[test]
    fn command_lines() {
        let mut c = CommandInfo {
            session_id: "0123456789abcdef".into(),
            command_id: "w1-1".into(),
            action: Action::Prompt {
                text: "carry on\nplease".into(),
                images: Vec::new(),
            },
            status: CommandStatus::Queued,
            reason: None,
            by: Some("phone".into()),
            sent_ms: T0,
            updated_ms: T0,
        };
        let line = |c: &CommandInfo| lines(&ServerMsg::Command(c.clone()), T0, &TimeZone::UTC);
        assert_eq!(
            line(&c),
            vec![
                r#"22:13:20 01234567 main command w1-1 prompt "carry on please" queued (from phone)"#
            ]
        );
        c.action = Action::Note {
            agent_id: "a1b2c3d4e5".into(),
            text: "stop".into(),
        };
        c.status = CommandStatus::Refused;
        c.reason = Some("agent_gone".into());
        c.by = None;
        assert_eq!(
            line(&c),
            vec![r#"22:13:20 01234567 a1b2c3d4 command w1-1 note "stop" refused: agent_gone"#]
        );
    }

    #[test]
    fn prompt_abort_and_note_resolve_sessions_and_agents() {
        let mut known = Known::default();
        let mut state = SessionState {
            info: info(),
            agents: vec![agent("a1b2c3d4e5", None, "running", None)],
            rows: Vec::new(),
            questions: Vec::new(),
            notifications: Vec::new(),
        };
        let mut other = state.clone();
        other.info.session_id = "0123ffff".into();
        other.agents.clear();
        state.agents.push(agent("a1ffff", None, "running", None));
        known.note(&ServerMsg::Snapshot {
            hub: HubInfo {
                machine: "box".into(),
                hub_id: "h".into(),
                run_id: "r".into(),
                started_ms: 0,
                version: "0".into(),
                features: Vec::new(),
            },
            seq: 0,
            sessions: vec![state, other],
            notifications: Vec::new(),
        });
        let parse = |line: &str| known.parse(line, "c1").unwrap();
        assert_eq!(
            parse("prompt 01234567 go on, then stop"),
            Ok(ClientMsg::Command {
                session_id: "0123456789abcdef".into(),
                command_id: "c1".into(),
                action: Action::Prompt {
                    text: "go on, then stop".into(),
                    images: Vec::new(),
                }
            })
        );
        assert!(matches!(
            parse("abort cdef"),
            Ok(ClientMsg::Command {
                action: Action::Abort,
                ..
            })
        ));
        assert_eq!(
            parse("note 0123456 a1b2 look at the tests"),
            Ok(ClientMsg::Command {
                session_id: "0123456789abcdef".into(),
                command_id: "c1".into(),
                action: Action::Note {
                    agent_id: "a1b2c3d4e5".into(),
                    text: "look at the tests".into()
                }
            })
        );
        assert!(parse("abort 0123").unwrap_err().contains("several"));
        assert!(parse("note cdef a1 x").unwrap_err().contains("several"));
        assert!(parse("note cdef zz x").unwrap_err().contains("no agent"));
        assert!(parse("prompt cdef").is_err());
        assert!(parse("abort cdef now").is_err());
        assert!(parse("abort").is_err());
        assert!(known.parse("answer x 1", "c1").is_none());

        let history = |session: &str, agent: Option<&str>, before: Option<&str>, limit| {
            Ok(ClientMsg::History {
                session_id: session.into(),
                agent_id: agent.map(String::from),
                before: before.map(String::from),
                limit,
            })
        };
        assert_eq!(
            parse("history cdef"),
            history("0123456789abcdef", None, None, None)
        );
        assert_eq!(
            parse("history cdef a1b2 u-9 20"),
            history(
                "0123456789abcdef",
                Some("a1b2c3d4e5"),
                Some("u-9"),
                Some(20)
            )
        );
        assert_eq!(
            parse("history cdef main - 5"),
            history("0123456789abcdef", None, None, Some(5))
        );
        let gone = "b974c87d-cfc5-4df4-988b-4dca0231eef1";
        assert_eq!(
            parse(&format!("history {gone} aaa1a3a1a0bd75893")),
            history(gone, Some("aaa1a3a1a0bd75893"), None, None)
        );
        assert!(parse("history zz").unwrap_err().contains("no session"));
        assert!(parse("history").is_err());
        assert!(parse("history cdef - - many").is_err());
        assert_eq!(
            parse("tool-image cdef toolu_1 2 a1b2"),
            Ok(ClientMsg::ToolImage(ToolImageRef {
                session_id: "0123456789abcdef".into(),
                agent_id: Some("a1b2c3d4e5".into()),
                tool_use_id: "toolu_1".into(),
                index: 2,
            }))
        );
        assert!(parse("tool-image cdef").is_err());
    }

    #[test]
    fn history_lines() {
        let tz = TimeZone::UTC;
        let page = HistoryPage {
            session_id: "0123456789abcdef".into(),
            agent_id: None,
            before: None,
            rows: vec![row(
                vec![Block::Text {
                    text: "hi".into(),
                    truncated: false,
                }],
                None,
            )],
            start: true,
            reason: None,
        };
        let out = lines(&ServerMsg::History(page.clone()), T0, &tz);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "history 01234567 main before the end: 1 rows, from the start"
        );
        assert!(out[1].ends_with(" u assistant hi"), "{}", out[1]);
        let refused = HistoryPage {
            rows: Vec::new(),
            start: false,
            reason: Some("unknown_row".into()),
            before: Some("u-123456789".into()),
            ..page
        };
        assert_eq!(
            lines(&ServerMsg::History(refused), T0, &tz),
            ["history 01234567 main before u-123456: refused: unknown_row"]
        );
    }

    fn notification(kind: &str) -> Notification {
        serde_json::from_value(serde_json::json!({
            "id": "r1-n3", "session_id": "0123456789abcdef", "kind": kind,
            "title": "Fix bug", "text": "All\ndone.", "at_ms": T0
        }))
        .unwrap()
    }

    #[test]
    fn notification_lines() {
        let line = |n: Notification| {
            lines(
                &ServerMsg::Event {
                    seq: 1,
                    event: Event::Notification(n),
                },
                T0,
                &TimeZone::UTC,
            )
        };
        assert_eq!(
            line(notification("turn")),
            vec![r#"notification r1-n3 turn 01234567 "Fix bug": All done."#]
        );
        let mut n = notification("question");
        n.text = "Which colour?".into();
        n.question = Some(crate::protocol::NotificationQuestion {
            question_id: "q1".into(),
            options: vec!["Red".into(), "Blue".into(), "Green".into()],
            multi_select: false,
        });
        n.devices = vec!["d1".into(), "d2".into()];
        assert_eq!(
            line(n),
            vec![
                r#"notification r1-n3 question 01234567 "Fix bug": Which colour? [Red | Blue | Green] for 2 devices"#
            ]
        );
        let withdrawn = ServerMsg::Event {
            seq: 2,
            event: Event::NotificationWithdrawn {
                session_id: "0123456789abcdef".into(),
                notification_id: "r1-n3".into(),
                reason: "opened".into(),
            },
        };
        assert_eq!(
            lines(&withdrawn, T0, &TimeZone::UTC),
            vec!["withdrawn r1-n3 opened"]
        );
        let watching = |ids: &[&str]| ServerMsg::Watching {
            session_ids: ids.iter().map(|s| s.to_string()).collect(),
        };
        assert_eq!(
            lines(
                &watching(&["0123456789abcdef", "ffffffff00"]),
                T0,
                &TimeZone::UTC
            ),
            vec!["watching 01234567 ffffffff"]
        );
        assert_eq!(
            lines(&watching(&[]), T0, &TimeZone::UTC),
            vec!["watching -"]
        );
    }

    #[test]
    fn a_snapshot_lists_the_standing_notifications() {
        let msg = ServerMsg::Snapshot {
            hub: HubInfo {
                machine: "box".into(),
                hub_id: "h".into(),
                run_id: "r".into(),
                started_ms: T0,
                version: "1".into(),
                features: Vec::new(),
            },
            seq: 3,
            sessions: vec![SessionState {
                info: info(),
                agents: vec![],
                rows: vec![],
                questions: vec![],
                notifications: vec![notification("notify")],
            }],
            notifications: vec![notification("review")],
        };
        let out = lines(&msg, T0, &TimeZone::UTC);
        let standing: Vec<&String> = out.iter().filter(|l| l.contains("standing")).collect();
        assert_eq!(standing.len(), 2);
        assert_eq!(standing[0], r#"  standing r1-n3 notify 01234567 "Fix bug""#);
        assert_eq!(standing[1], r#"  standing r1-n3 review 01234567 "Fix bug""#);
        assert_eq!(out.last(), Some(standing[1]));
    }

    #[test]
    fn watch_and_opened_resolve_sessions() {
        let mut known = Known::default();
        for id in ["0123456789abcdef", "0123ffffffffffff"] {
            let mut i = info();
            i.session_id = id.into();
            known.note(&ServerMsg::Event {
                seq: 1,
                event: Event::SessionUpdated(i),
            });
        }
        let parse = |line: &str| known.parse(line, "c1").unwrap();
        assert_eq!(
            parse("watch cdef"),
            Ok(ClientMsg::Watch {
                session_id: "0123456789abcdef".into(),
                watch: true
            })
        );
        assert_eq!(
            parse("watch 0123456 off"),
            Ok(ClientMsg::Watch {
                session_id: "0123456789abcdef".into(),
                watch: false
            })
        );
        assert_eq!(
            parse("opened ffff"),
            Ok(ClientMsg::Opened {
                session_id: "0123ffffffffffff".into()
            })
        );
        assert!(parse("watch 0123").unwrap_err().contains("several"));
        assert!(parse("watch").unwrap_err().contains("usage"));
        assert!(parse("watch cdef on").unwrap_err().contains("usage"));
        assert!(parse("opened").unwrap_err().contains("usage"));
        assert!(parse("opened zz").unwrap_err().contains("no session"));
    }

    fn git_known() -> Known {
        let mut known = Known::default();
        let mut i = info();
        i.session_id = "0123456789abcdef".into();
        known.note(&ServerMsg::Event {
            seq: 1,
            event: Event::SessionUpdated(i),
        });
        known.note(&ServerMsg::Event {
            seq: 2,
            event: Event::AgentUpdated {
                session_id: "0123456789abcdef".into(),
                agent: agent("agent-wt-1", None, "running", None),
            },
        });
        known
    }

    fn git_commit_data(oid: &str, parents: &[&str]) -> crate::protocol::GitCommit {
        crate::protocol::GitCommit {
            oid: oid.into(),
            parents: parents.iter().map(|p| (*p).to_string()).collect(),
            author: "Ann".into(),
            email: "a@x".into(),
            time_ms: 1_600_000_000_000,
            subject: "fix: x".into(),
            refs: Vec::new(),
        }
    }

    fn gfile(status: &str, path: &str, a: Option<u32>, d: Option<u32>) -> GitFile {
        GitFile {
            path: path.into(),
            old_path: None,
            status: status.into(),
            additions: a,
            deletions: d,
            binary: false,
        }
    }

    #[test]
    fn git_commands_parse_and_resolve() {
        let mut known = git_known();
        let parse = |known: &Known, line: &str| known.parse(line, "c1").unwrap();
        assert_eq!(
            parse(&known, "git-log cdef"),
            Ok(ClientMsg::GitLog {
                session_id: "0123456789abcdef".into(),
                agent_id: None,
                skip: 0,
                tips: vec![],
                limit: None
            })
        );
        assert!(matches!(
            parse(&known, "git-log cdef agent-wt"),
            Ok(ClientMsg::GitLog { agent_id: Some(a), .. }) if a == "agent-wt-1"
        ));
        assert!(
            parse(&known, "git-log cdef more")
                .unwrap_err()
                .contains("no earlier")
        );
        let mut page = GitLogPage {
            session_id: "0123456789abcdef".into(),
            agent_id: None,
            skip: 0,
            tips: vec!["t1".into()],
            folder: None,
            head: None,
            commits: vec![git_commit_data("c1", &[]), git_commit_data("c2", &[])],
            more: true,
            reason: None,
        };
        known.note(&ServerMsg::GitLog(page.clone()));
        assert_eq!(
            parse(&known, "git-log cdef main more"),
            Ok(ClientMsg::GitLog {
                session_id: "0123456789abcdef".into(),
                agent_id: None,
                skip: 2,
                tips: vec!["t1".into()],
                limit: None
            })
        );
        page.skip = 2;
        page.commits.pop();
        known.note(&ServerMsg::GitLog(page));
        assert!(matches!(
            parse(&known, "git-log cdef more"),
            Ok(ClientMsg::GitLog { skip: 3, .. })
        ));
        assert!(matches!(
            parse(&known, "git-log cdef agent-wt more"),
            Err(e) if e.contains("no earlier")
        ));
        assert_eq!(
            parse(&known, "git-commit cdef main abc123"),
            Ok(ClientMsg::GitCommit {
                session_id: "0123456789abcdef".into(),
                agent_id: None,
                oid: "abc123".into()
            })
        );
        assert!(
            parse(&known, "git-commit cdef abc123")
                .unwrap_err()
                .contains("usage")
        );
        assert_eq!(
            parse(&known, "git-status cdef agent-wt"),
            Ok(ClientMsg::GitStatus {
                session_id: "0123456789abcdef".into(),
                agent_id: Some("agent-wt-1".into())
            })
        );
        assert!(parse(&known, "git-status").unwrap_err().contains("usage"));
        assert!(
            parse(&known, "git-status zz")
                .unwrap_err()
                .contains("no session")
        );
        let Ok(ClientMsg::GitDiff(d)) = parse(&known, "git-diff cdef main staged src/a.rs old.rs")
        else {
            panic!()
        };
        assert_eq!(d.source, GitDiffSource::Staged);
        assert_eq!(
            (d.path.as_str(), d.old_path.as_deref()),
            ("src/a.rs", Some("old.rs"))
        );
        let Ok(ClientMsg::GitDiff(d)) = parse(&known, "git-diff cdef agent-wt abc123 a") else {
            panic!()
        };
        assert_eq!(d.source, GitDiffSource::Commit);
        assert_eq!(d.oid.as_deref(), Some("abc123"));
        assert_eq!(d.agent_id.as_deref(), Some("agent-wt-1"));
        assert!(
            parse(&known, "git-diff cdef main staged")
                .unwrap_err()
                .contains("usage")
        );
    }

    #[test]
    fn git_log_lines_show_the_head_commits_refs_and_more() {
        use crate::protocol::{GitHead, GitRefLabel};
        let tz = TimeZone::UTC;
        let mut merge = git_commit_data("0123456789abcdef", &["aaaaaaaaaaaa", "bbbbbbbbbbbb"]);
        merge.refs = vec![
            GitRefLabel {
                name: "main".into(),
                kind: GitRefKind::Branch,
                current: true,
            },
            GitRefLabel {
                name: "origin/main".into(),
                kind: GitRefKind::Remote,
                current: false,
            },
            GitRefLabel {
                name: "v1".into(),
                kind: GitRefKind::Tag,
                current: false,
            },
        ];
        let page = GitLogPage {
            session_id: "0123456789abcdef".into(),
            agent_id: Some("agent-wt-1".into()),
            skip: 0,
            tips: vec![],
            folder: Some("/r".into()),
            head: Some(GitHead {
                branch: Some("main".into()),
                oid: Some("0123456789abcdef".into()),
            }),
            commits: vec![merge, git_commit_data("fedcba9876543210", &[])],
            more: true,
            reason: None,
        };
        let out = lines(&ServerMsg::GitLog(page.clone()), T0, &tz);
        assert_eq!(
            out,
            [
                "git log 01234567 agent-wt /r head main@0123456789: 2 commits from 0, more",
                "0123456789 aaaaaaa,bbbbbbb 2020-09-13 Ann [*main, origin/main, tag:v1] fix: x",
                "fedcba9876 - 2020-09-13 Ann fix: x",
            ]
        );
        let refused = GitLogPage {
            commits: vec![],
            reason: Some("no_repo".into()),
            agent_id: None,
            ..page
        };
        assert_eq!(
            lines(&ServerMsg::GitLog(refused), T0, &tz),
            ["git log 01234567 main refused: no_repo"]
        );
    }

    #[test]
    fn git_commit_status_and_diff_lines() {
        let tz = TimeZone::UTC;
        let mut renamed = gfile("R", "new.rs", Some(3), Some(1));
        renamed.old_path = Some("old.rs".into());
        let mut bin = gfile("M", "logo.png", None, None);
        bin.binary = true;
        let info = GitCommitInfo {
            session_id: "0123456789abcdef".into(),
            agent_id: None,
            oid: "abcdef0123456789".into(),
            folder: Some("/r".into()),
            commit: Some(git_commit_data("abcdef0123456789", &[])),
            committer: None,
            committer_time_ms: None,
            message: "fix: x\n\nbody".into(),
            files: vec![gfile("M", "a.rs", Some(3), Some(1)), renamed, bin],
            files_cut: true,
            reason: None,
        };
        assert_eq!(
            lines(&ServerMsg::GitCommit(info.clone()), T0, &tz),
            [
                "git commit abcdef0123 01234567 main Ann 2020-09-13 12:26: 3 files",
                "  fix: x",
                "  ",
                "  body",
                "  M +3 -1 a.rs",
                "  R +3 -1 old.rs -> new.rs",
                "  M binary logo.png",
                "  (more files than listed)",
            ]
        );
        let refused = GitCommitInfo {
            reason: Some("unknown_commit".into()),
            ..info
        };
        assert_eq!(
            lines(&ServerMsg::GitCommit(refused), T0, &tz)[0],
            "git commit abcdef0123 01234567 main refused: unknown_commit"
        );

        let status = GitStatusInfo {
            session_id: "0123456789abcdef".into(),
            agent_id: None,
            folder: Some("/r".into()),
            branch: Some("main".into()),
            oid: Some("abcdef0123456789".into()),
            upstream: Some("origin/main".into()),
            ahead: Some(2),
            behind: Some(0),
            staged: vec![gfile("A", "s.rs", Some(1), Some(0))],
            unstaged: vec![],
            untracked: vec![gfile("A", "u.txt", Some(4), None)],
            files_cut: false,
            reason: None,
        };
        assert_eq!(
            lines(&ServerMsg::GitStatus(status.clone()), T0, &tz),
            [
                "git status 01234567 main /r main@abcdef0123 upstream origin/main +2 -0",
                "  staged 1:",
                "    A +1 -0 s.rs",
                "  untracked 1:",
                "    A +4 u.txt",
            ]
        );
        let clean = GitStatusInfo {
            staged: vec![],
            untracked: vec![],
            upstream: None,
            branch: None,
            ..status.clone()
        };
        assert_eq!(
            lines(&ServerMsg::GitStatus(clean), T0, &tz),
            ["git status 01234567 main /r detached@abcdef0123", "  clean"]
        );
        let refused = GitStatusInfo {
            reason: Some("no_folder".into()),
            ..status
        };
        assert_eq!(
            lines(&ServerMsg::GitStatus(refused), T0, &tz),
            ["git status 01234567 main refused: no_folder"]
        );

        let diff = GitDiffText {
            diff: GitDiffRef {
                session_id: "0123456789abcdef".into(),
                agent_id: Some("agent-wt-1".into()),
                source: GitDiffSource::Unstaged,
                oid: None,
                path: "a.rs".into(),
                old_path: None,
            },
            folder: None,
            text: "@@ -1 +1 @@\n-a\n+b\n".into(),
            lines: 2500,
            cut: true,
            binary: false,
            reason: None,
        };
        assert_eq!(
            lines(&ServerMsg::GitDiff(diff.clone()), T0, &tz),
            [
                "git diff unstaged a.rs 01234567 agent-wt",
                "@@ -1 +1 @@",
                "-a",
                "+b",
                "cut at 3 of 2500 lines",
            ]
        );
        let binary = GitDiffText {
            text: String::new(),
            cut: false,
            binary: true,
            ..diff.clone()
        };
        assert_eq!(lines(&ServerMsg::GitDiff(binary), T0, &tz)[1], "binary");
        let refused = GitDiffText {
            reason: Some("not_found".into()),
            ..diff
        };
        assert_eq!(
            lines(&ServerMsg::GitDiff(refused), T0, &tz),
            ["git diff unstaged a.rs 01234567 agent-wt refused: not_found"]
        );
    }

    fn queue_item(id: &str, kind: QueueKind) -> QueueItem {
        QueueItem {
            files: vec![],
            id: id.into(),
            project: crate::protocol::QueueProject {
                id: "h/u/claude".into(),
                name: "claude".into(),
                path: "/w".into(),
            },
            key: "ship".into(),
            kind,
            title: "Ship it?".into(),
            lines: vec!["one".into(), "two".into()],
            new_lines: Vec::new(),
            links: Vec::new(),
            default: None,
            options: Vec::new(),
            session_id: "0123456789abcdef".into(),
            machine: "box".into(),
            posted_ms: T0,
            updated_ms: T0,
            updates: 0,
            order_ms: T0,
            seen_ms: None,
            done_ms: None,
            done_by: None,
            answer: None,
            cleared_ms: None,
        }
    }

    fn chunk(offset: u64, size: u64, file_id: &str, bytes: &[u8]) -> ServerMsg {
        ServerMsg::QueueFile(QueueFileChunk {
            item_id: "q1".into(),
            index: 1,
            offset,
            size,
            file_id: Some(file_id.into()),
            data: Some(crate::server::images::encode_base64(bytes)),
            reason: None,
        })
    }

    #[test]
    fn queue_file_is_parsed_and_its_chunks_are_asked_and_written() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.bin");
        let mut known = Known::default();
        let line = format!("queue-file q1 1 {}", out.display());
        assert_eq!(
            known.parse(&line, "c1").unwrap(),
            Ok(ClientMsg::QueueFile {
                item_id: "q1".into(),
                index: 1,
                offset: 0
            })
        );
        for bad in ["queue-file", "queue-file q1 x out", "queue-file q1 1"] {
            assert!(known.parse(bad, "c1").unwrap().is_err(), "{bad}");
        }
        let (send, print) = known.note(&chunk(0, 7, "f", b"abc"));
        assert_eq!(
            send,
            [ClientMsg::QueueFile {
                item_id: "q1".into(),
                index: 1,
                offset: 3
            }]
        );
        assert!(print.is_empty());
        let (send, _) = known.note(&chunk(3, 7, "f", b"def"));
        assert_eq!(send.len(), 1);
        let (send, print) = known.note(&chunk(6, 7, "f", b"g"));
        assert!(send.is_empty());
        assert_eq!(
            print,
            [format!("file q1[1] saved {} (7 bytes)", out.display())]
        );
        assert_eq!(std::fs::read(&out).unwrap(), b"abcdefg");
        // Nothing is asked for after the end.
        assert_eq!(known.note(&chunk(7, 7, "f", b"")), (vec![], vec![]));
    }

    #[test]
    fn a_refusal_or_a_changed_file_stops_the_transfer() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.bin");
        let mut known = Known::default();
        let line = format!("queue-file q1 1 {}", out.display());
        known.parse(&line, "c1").unwrap().unwrap();
        known.note(&chunk(0, 6, "f", b"abc"));
        let (send, print) = known.note(&chunk(3, 6, "other", b"def"));
        assert!(send.is_empty());
        assert_eq!(print, ["file q1[1] refused: changed"]);

        known.parse(&line, "c1").unwrap().unwrap();
        let refusal = ServerMsg::QueueFile(QueueFileChunk {
            item_id: "q1".into(),
            index: 1,
            offset: 0,
            size: 0,
            file_id: None,
            data: None,
            reason: Some("unknown_file".into()),
        });
        let (send, print) = known.note(&refusal);
        assert!(send.is_empty());
        assert_eq!(print, ["file q1[1] refused: unknown_file"]);
    }

    #[test]
    fn items_list_their_files() {
        let mut item = queue_item("q1", QueueKind::Done);
        item.files = vec![
            crate::protocol::QueueFile {
                id: "a".into(),
                name: "shot.png".into(),
                label: Some("before".into()),
                size: 12,
                media_type: "image/png".into(),
            },
            crate::protocol::QueueFile {
                id: "b".into(),
                name: "app.apk".into(),
                label: None,
                size: 3,
                media_type: "x".into(),
            },
        ];
        assert_eq!(
            item_lines(&item)[1..],
            ["file 0: shot.png 12 (before)", "file 1: app.apk 3"]
        );
    }

    #[test]
    fn the_queue_prints_a_head_and_a_line_per_item() {
        let mut seen = queue_item("q2", QueueKind::Action);
        seen.seen_ms = Some(T0);
        let mut updated = queue_item("q3", QueueKind::Decision);
        updated.new_lines = vec![0, 2];
        updated.answer = Some(crate::protocol::QueueAnswer {
            text: "yes".into(),
            by: "phone".into(),
            at_ms: T0,
            session_id: Some("fedcba9876543210".into()),
        });
        let mut done = queue_item("q4", QueueKind::Action);
        done.done_ms = Some(T0);
        done.cleared_ms = Some(T0);
        let mut cleared = queue_item("q5", QueueKind::Problem);
        cleared.seen_ms = Some(T0);
        cleared.cleared_ms = Some(T0);
        let msg = ServerMsg::Queue(crate::protocol::QueueList {
            items: vec![
                queue_item("q1", QueueKind::Problem),
                seen,
                updated,
                done,
                cleared,
            ],
            last_opened_ms: Some(T0),
        });
        assert_eq!(
            lines(&msg, T0, &TimeZone::UTC),
            vec![
                "queue 5 items, last opened 22:13",
                r#"item q1 problem unseen [claude] ship "Ship it?": one / two"#,
                r#"item q2 action open [claude] ship "Ship it?": one / two"#,
                r#"item q3 decision unseen [claude] ship "Ship it?": one / two new 0,2 answer "yes" by phone to fedcba98"#,
                r#"item q4 action done [claude] ship "Ship it?": one / two"#,
                r#"item q5 problem cleared [claude] ship "Ship it?": one / two"#,
            ]
        );
        let never = ServerMsg::Queue(crate::protocol::QueueList {
            items: Vec::new(),
            last_opened_ms: None,
        });
        assert_eq!(
            lines(&never, T0, &TimeZone::UTC),
            vec!["queue 0 items, last opened never"]
        );
    }

    #[test]
    fn queue_changes_and_results_print() {
        let changed = ServerMsg::QueueChanged {
            items: vec![queue_item("q1", QueueKind::Done)],
            removed: vec!["q0".into()],
            last_opened_ms: Some(T0),
        };
        assert_eq!(
            lines(&changed, T0, &TimeZone::UTC),
            vec![
                r#"item q1 done unseen [claude] ship "Ship it?": one / two"#,
                "item removed q0"
            ]
        );
        let opened = ServerMsg::QueueChanged {
            items: Vec::new(),
            removed: Vec::new(),
            last_opened_ms: Some(T0),
        };
        assert_eq!(
            lines(&opened, T0, &TimeZone::UTC),
            vec!["queue opened 22:13"]
        );
        let result =
            |accepted, reason: Option<&str>, session: Option<&str>| ServerMsg::QueueResult {
                item_id: "q1".into(),
                accepted,
                reason: reason.map(Into::into),
                session_id: session.map(Into::into),
            };
        let tz = TimeZone::UTC;
        assert_eq!(
            lines(&result(true, None, None), T0, &tz),
            vec!["queue q1 accepted"]
        );
        assert_eq!(
            lines(&result(true, None, Some("0123456789abcdef")), T0, &tz),
            vec!["queue q1 accepted to 01234567"]
        );
        assert_eq!(
            lines(&result(false, Some("no_session"), None), T0, &tz),
            vec!["queue q1 refused no_session"]
        );
    }

    #[test]
    fn queue_commands_parse() {
        let known = Known::default();
        let parse = |line: &str| known.parse(line, "c1").unwrap();
        for (line, mark) in [
            ("seen q1", QueueMark::Seen),
            ("back q1", QueueMark::Back),
            ("done q1", QueueMark::Done),
        ] {
            assert_eq!(
                parse(line),
                Ok(ClientMsg::QueueMark {
                    item_id: "q1".into(),
                    mark
                })
            );
        }
        assert_eq!(parse("queue-opened"), Ok(ClientMsg::QueueOpened));
        assert_eq!(
            parse("decide q3  go ahead, but slowly "),
            Ok(ClientMsg::QueueAnswer {
                item_id: "q3".into(),
                text: "go ahead, but slowly".into()
            })
        );
        assert!(parse("seen").unwrap_err().contains("usage: seen"));
        assert!(parse("done q1 q2").unwrap_err().contains("usage: done"));
        assert!(parse("decide q3").unwrap_err().contains("usage: decide"));
        assert!(parse("decide").unwrap_err().contains("usage: decide"));
        assert!(known.parse("queue-opened now", "c1").is_none());
    }
}
