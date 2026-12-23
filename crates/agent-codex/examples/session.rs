//! One short real session against `codex app-server`, spending the account's plan:
//! `session <dir> [--model M] [--config KEY=VALUE]...`. Every approval is accepted.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use agent_codex::server::{AppServer, Approvals, Sandbox, ServerConfig, StartOptions};
use agent_codex::session::{Answer, Approval, Decision, Event, Session, What};
use anyhow::{Context, Result, bail, ensure};
use claude_hub::protocol::{Block, ModEvent, Role, Row};
use tokio::sync::mpsc::UnboundedReceiver;

const DEFAULT_MODEL: &str = "gpt-6-luna";
const FIRST_EFFORT: &str = "low";
const SECOND_EFFORT: &str = "medium";
const WAIT: Duration = Duration::from_secs(120);
/// Time for an approved command to start.
const SETTLE: Duration = Duration::from_secs(1);
const PAGE: usize = 2;
const LINE_MAX: usize = 300;

struct Args {
    dir: PathBuf,
    model: String,
    server: ServerConfig,
}

fn args() -> Result<Args> {
    let mut args = std::env::args().skip(1);
    let mut dir = None;
    let mut model = DEFAULT_MODEL.to_string();
    let mut server = ServerConfig::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--model" => model = args.next().context("--model takes a name")?,
            "--config" => {
                let setting = args.next().context("--config takes KEY=VALUE")?;
                server.args.extend(["-c".to_string(), setting]);
            }
            _ if dir.is_none() && !arg.starts_with('-') => dir = Some(PathBuf::from(arg)),
            _ => bail!("unexpected argument {arg}"),
        }
    }
    let dir = dir.context("usage: session <dir> [--model M] [--config KEY=VALUE]...")?;
    let dir = dir
        .canonicalize()
        .with_context(|| format!("no directory {}", dir.display()))?;
    Ok(Args { dir, model, server })
}

fn options(dir: &Path) -> StartOptions {
    StartOptions {
        cwd: Some(dir.to_path_buf()),
        approvals: Some(Approvals::Untrusted),
        sandbox: Some(Sandbox::WorkspaceWrite),
        ..StartOptions::default()
    }
}

/// An open session and what its events showed so far.
struct Run {
    session: Session,
    events: UnboundedReceiver<Event>,
    /// The main conversation's rows, one per id, in the order they came.
    rows: Vec<Row>,
    tokens: u64,
}

impl Run {
    async fn next(&mut self) -> Result<Event> {
        let event = self.events.recv().await.context("the events ended")?;
        self.seen(&event);
        match &event {
            Event::Approval(approval) => self.accept(approval).await?,
            Event::Closed { reason } => bail!("the server went away: {reason}"),
            _ => {}
        }
        Ok(event)
    }

    fn seen(&mut self, event: &Event) {
        let line = format!("{event:?}");
        match line.char_indices().nth(LINE_MAX) {
            Some((end, _)) => println!("{}...", &line[..end]),
            None => println!("{line}"),
        }
        match event {
            Event::Hub(ModEvent::Row(row)) if row.agent_id.is_none() => {
                match self.rows.iter_mut().find(|r| r.uuid == row.uuid) {
                    Some(old) => old.clone_from(row),
                    None => self.rows.push(row.clone()),
                }
            }
            Event::Context {
                agent_id: None,
                context,
            } => self.tokens = context.tokens,
            _ => {}
        }
    }

    async fn accept(&self, approval: &Approval) -> Result<()> {
        self.session
            .answer(&approval.id, Answer::Decision(Decision::Accept))
            .await?;
        println!("accepted approval {}", approval.id);
        Ok(())
    }

    /// Waits for the approval of a command holding `script`, which `next` accepts.
    async fn approved(&mut self, script: &str) -> Result<()> {
        loop {
            match self.next().await? {
                Event::Approval(Approval {
                    what: What::Command { command, .. },
                    ..
                }) if command.contains(script) => return Ok(()),
                Event::Hub(ModEvent::TurnEnd { agent_id: None, .. }) => {
                    bail!("the turn ended without asking to run {script}")
                }
                _ => {}
            }
        }
    }

    async fn turn_end(&mut self, expected: &str) -> Result<()> {
        loop {
            if let Event::Hub(ModEvent::TurnEnd {
                agent_id: None,
                reason,
                ..
            }) = self.next().await?
            {
                ensure!(
                    reason.as_deref() == Some(expected),
                    "the turn ended {reason:?}, not {expected}"
                );
                return Ok(());
            }
        }
    }

    async fn settings(&mut self) -> Result<(String, Option<String>)> {
        loop {
            if let Event::Settings { model, effort } = self.next().await? {
                return Ok((model, effort));
            }
        }
    }

    fn drain(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.seen(&event);
        }
    }
}

fn blocks(rows: &[Row]) -> impl Iterator<Item = &Block> {
    rows.iter().flat_map(|r| &r.blocks)
}

async fn approve(run: &mut Run) -> Result<()> {
    let from = run.rows.len();
    run.session
        .prompt(
            "Run the shell command `touch made-by-session && ls`, then reply with the word done.",
            &[],
        )
        .await?;
    run.approved("touch made-by-session").await?;
    run.turn_end("completed").await?;
    ensure!(
        blocks(&run.rows[from..]).any(|b| matches!(
            b,
            Block::ToolResult {
                is_error: false,
                ..
            }
        )),
        "no successful result of the command"
    );
    Ok(())
}

async fn steer(run: &mut Run) -> Result<()> {
    let first = run
        .session
        .prompt(
            "Run the shell command `sleep 8`, then reply with one word: red.",
            &[],
        )
        .await?;
    ensure!(!first.steered, "the first prompt steered a turn");
    run.approved("sleep 8").await?;
    tokio::time::sleep(SETTLE).await;
    let from = run.rows.len();
    let second = run
        .session
        .prompt("Reply with blue instead of red.", &[])
        .await?;
    ensure!(
        second.steered && second.turn_id == first.turn_id,
        "the second prompt didn't steer: {second:?} after {first:?}"
    );
    run.turn_end("completed").await?;
    ensure!(
        run.rows[from..].iter().any(|r| r.role == Role::User
            && r.uuid.starts_with(&first.turn_id)
            && matches!(&r.blocks[..], [Block::Text { text, .. }] if text.contains("blue"))),
        "no row of the steering prompt"
    );
    Ok(())
}

async fn interrupt(run: &mut Run) -> Result<()> {
    let prompted = run
        .session
        .prompt("Run the shell command `sleep 60`, then reply ok.", &[])
        .await?;
    run.approved("sleep 60").await?;
    tokio::time::sleep(SETTLE).await;
    ensure!(run.session.interrupt().await?, "nothing to interrupt");
    run.turn_end("aborted").await?;
    let end = format!("{}/end", prompted.turn_id);
    ensure!(
        run.rows.iter().any(|r| r.uuid == end),
        "no row for the interrupt"
    );
    ensure!(
        !run.session.interrupt().await?,
        "a second interrupt stopped something"
    );
    Ok(())
}

async fn effort(run: &mut Run, model: &str) -> Result<()> {
    run.session.set_effort(SECOND_EFFORT).await?;
    loop {
        let (now, effort) = run.settings().await?;
        if effort.as_deref() == Some(SECOND_EFFORT) {
            ensure!(now == model, "the model is {now}, not {model}");
            return Ok(());
        }
    }
}

async fn compact(run: &mut Run) -> Result<()> {
    let from = run.rows.len();
    run.session.compact().await?;
    run.turn_end("completed").await?;
    ensure!(
        blocks(&run.rows[from..]).any(|b| matches!(
            b,
            Block::Text { text, .. } if text.starts_with("This session is being continued")
        )),
        "no row for the compaction"
    );
    Ok(())
}

fn turn_of(row: &Row) -> &str {
    row.uuid.split_once('/').map_or("", |(turn, _)| turn)
}

/// A turn and its rows' ids and blocks.
type TurnRows<'a> = (&'a str, Vec<(&'a str, &'a [Block])>);

/// The turns in the order they come, the ids sorted within each.
fn by_turn(rows: &[Row]) -> Vec<TurnRows<'_>> {
    let mut turns: Vec<TurnRows<'_>> = Vec::new();
    for row in rows {
        let turn = turn_of(row);
        let entry = (row.uuid.as_str(), row.blocks.as_slice());
        match turns.iter_mut().find(|(t, _)| *t == turn) {
            Some((_, entries)) => entries.push(entry),
            None => turns.push((turn, vec![entry])),
        }
    }
    for (_, entries) in &mut turns {
        entries.sort_by_key(|(id, _)| *id);
    }
    turns
}

/// The id of a row's call when it has no result yet, as a command an interrupt left running.
fn open_call<'a>(rows: &[Row], row: &'a Row) -> Option<&'a str> {
    let result = format!("{}/result", row.uuid);
    let call = matches!(row.blocks.first(), Some(Block::ToolUse { .. }));
    (call && !rows.iter().any(|r| r.uuid == result)).then_some(row.uuid.as_str())
}

async fn paged(app: &AppServer, thread: &str) -> Result<Vec<Row>> {
    let mut history: Vec<Row> = Vec::new();
    let mut before = None::<String>;
    loop {
        let page = app.history(thread, before.as_deref(), PAGE).await?;
        println!(
            "history before {before:?}: {:?}, start {}",
            page.rows.iter().map(|r| &r.uuid).collect::<Vec<_>>(),
            page.start
        );
        ensure!(
            page.rows.len() <= PAGE,
            "a page of {} rows",
            page.rows.len()
        );
        before = page.rows.first().map(|r| r.uuid.clone());
        history.splice(0..0, page.rows);
        if page.start {
            break;
        }
        ensure!(before.is_some(), "an empty page that isn't the start");
    }
    Ok(history)
}

async fn history(app: &AppServer, run: &mut Run) -> Result<()> {
    run.drain();
    let history = paged(app, run.session.thread_id()).await?;
    // Codex files a command when it ends.
    let mut live = run.rows.clone();
    live.retain(|r| open_call(&run.rows, r).is_none());
    let (live, paged) = (by_turn(&live), by_turn(&history));
    if live != paged {
        println!("live: {live:#?}");
        println!("history: {paged:#?}");
        bail!("the history isn't the rows sent live");
    }
    Ok(())
}

/// The stages that passed, and what they leave for the totals.
#[derive(Default)]
struct Report {
    passed: Vec<&'static str>,
    turns: usize,
    rows: usize,
    tokens: u64,
    limits: Option<(f64, f64)>,
}

impl Report {
    /// Runs one stage, which fails when it takes longer than `WAIT`.
    async fn stage<T>(
        &mut self,
        name: &'static str,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        println!("== {name}");
        let done = tokio::time::timeout(WAIT, work)
            .await
            .with_context(|| format!("stage {name}: nothing after {} s", WAIT.as_secs()))?
            .with_context(|| format!("stage {name}"))?;
        self.passed.push(name);
        Ok(done)
    }

    fn count(&mut self, run: &Run) {
        self.turns = by_turn(&run.rows).len();
        self.rows = run.rows.len();
        self.tokens = run.tokens;
    }
}

/// Every stage. `server` holds the running server, for the caller to shut down.
async fn stages(args: &Args, server: &mut Option<AppServer>, report: &mut Report) -> Result<()> {
    let app = report
        .stage("spawn", async { Ok(AppServer::spawn(&args.server).await?) })
        .await?;
    *server = Some(app.clone());

    let mut run = report
        .stage("start", async {
            let start = StartOptions {
                model: Some(args.model.clone()),
                effort: Some(FIRST_EFFORT.to_string()),
                ..options(&args.dir)
            };
            let (session, events) = app.start(start).await?;
            println!("thread {}", session.thread_id());
            let mut run = Run {
                session,
                events,
                rows: Vec::new(),
                tokens: 0,
            };
            let (model, effort) = run.settings().await?;
            ensure!(
                model == args.model && effort.as_deref() == Some(FIRST_EFFORT),
                "started with {model} at {effort:?}"
            );
            Ok(run)
        })
        .await?;

    let result = async {
        report.stage("approve", approve(&mut run)).await?;
        report.stage("steer", steer(&mut run)).await?;
        report.stage("interrupt", interrupt(&mut run)).await?;
        report
            .stage("effort", effort(&mut run, &args.model))
            .await?;
        report.stage("compact", compact(&mut run)).await?;
        report.stage("history", history(&app, &mut run)).await?;
        let limits = report
            .stage("limits", async {
                let limits = app.limits().await?;
                println!("{limits:?}");
                let primary = limits.primary.context("no primary limit")?;
                let secondary = limits.secondary.context("no secondary limit")?;
                Ok((primary.used_percent, secondary.used_percent))
            })
            .await?;
        report.limits = Some(limits);
        anyhow::Ok(())
    }
    .await;
    report.count(&run);
    result?;

    report
        .stage("shutdown", async {
            app.shutdown().await;
            Ok(())
        })
        .await?;
    *server = None;

    let thread = run.session.thread_id().to_string();
    let app = report
        .stage("respawn", async {
            Ok(AppServer::spawn(&args.server).await?)
        })
        .await?;
    *server = Some(app.clone());

    let result = report
        .stage("resume", async {
            let (session, events) = app.resume(&thread, options(&args.dir)).await?;
            run.session = session;
            run.events = events;
            let (model, effort) = run.settings().await?;
            ensure!(
                model == args.model && effort.as_deref() == Some(SECOND_EFFORT),
                "resumed with {model} at {effort:?}"
            );
            run.session
                .prompt("Reply with one word: back.", &[])
                .await?;
            run.turn_end("completed").await?;
            // The shutdown ended the interrupted command.
            let history = paged(&app, &thread).await?;
            for id in run.rows.iter().filter_map(|r| open_call(&run.rows, r)) {
                let result = format!("{id}/result");
                ensure!(
                    history.iter().any(|r| r.uuid == result),
                    "no result of {id} after the shutdown"
                );
            }
            Ok(())
        })
        .await;
    report.count(&run);
    result
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    let args = match args() {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e:#}");
            return ExitCode::FAILURE;
        }
    };
    let mut server = None;
    let mut report = Report::default();
    let result = stages(&args, &mut server, &mut report).await;
    if let Some(app) = server {
        app.shutdown().await;
    }

    for stage in &report.passed {
        println!("{stage}: ok");
    }
    let limits = report.limits.map_or_else(
        || "not read".to_string(),
        |(primary, secondary)| format!("{primary}% and {secondary}%"),
    );
    println!(
        "turns {}, rows {}, tokens {}, limits {limits}",
        report.turns, report.rows, report.tokens
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("failed: {e:#}");
            ExitCode::FAILURE
        }
    }
}
