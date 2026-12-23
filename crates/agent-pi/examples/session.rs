//! One short real session against `little-coder --mode rpc` on its configured model, with every
//! command and write asking first: `session <dir> [--agent-dir D]`. It works in `<dir>`, which
//! should be an empty scratch directory.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use agent_pi::pi::{Config, Pi, StartOptions};
use agent_pi::session::{Answer, Decision, Event, Interrupted, Prompted, Session, When};
use anyhow::{Context, Result, bail, ensure};
use claude_hub::protocol::{Answers, Block, ModEvent, Question, Row};
use tokio::sync::mpsc::UnboundedReceiver;

const WAIT: Duration = Duration::from_secs(180);
/// Time for an approved command to start.
const SETTLE: Duration = Duration::from_secs(1);
/// An extension's timers of up to 3 s after its start may end pi when the session was replaced
/// before they fire.
const TIMERS: Duration = Duration::from_secs(4);
const PAGE: usize = 2;
const LINE_MAX: usize = 300;

struct Args {
    dir: PathBuf,
    agent_dir: Option<PathBuf>,
}

fn args() -> Result<Args> {
    let mut args = std::env::args().skip(1);
    let mut dir = None;
    let mut agent_dir = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--agent-dir" => {
                let path = args.next().context("--agent-dir takes a directory")?;
                agent_dir = Some(PathBuf::from(path));
            }
            _ if dir.is_none() && !arg.starts_with('-') => dir = Some(PathBuf::from(arg)),
            _ => bail!("unexpected argument {arg}"),
        }
    }
    let dir = dir.context("usage: session <dir> [--agent-dir D]")?;
    let dir = dir
        .canonicalize()
        .with_context(|| format!("no directory {}", dir.display()))?;
    // Pi runs in `dir`, so a relative path would name another directory there.
    let agent_dir = agent_dir
        .map(|d| {
            std::fs::create_dir_all(&d)?;
            d.canonicalize()
        })
        .transpose()
        .context("the agent directory")?;
    Ok(Args { dir, agent_dir })
}

fn config(args: &Args) -> Config {
    Config {
        env: vec![
            ("LITTLE_CODER_PERMISSION_MODE".into(), "manual".into()),
            ("PI_OFFLINE".into(), "1".into()),
        ],
        agent_dir: args.agent_dir.clone(),
        ..Config::default()
    }
}

/// What a dialog that comes is answered with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answering {
    Accept,
    Decline,
    /// Left open.
    Leave,
}

/// An open session and what its events showed so far.
struct Run {
    session: Session,
    events: UnboundedReceiver<Event>,
    /// One row per id, in the order they came.
    rows: Vec<Row>,
    tokens: u64,
    answering: Answering,
    /// The approvals and questions that came.
    dialogs: usize,
}

impl Run {
    fn new(session: Session, events: UnboundedReceiver<Event>) -> Self {
        Self {
            session,
            events,
            rows: Vec::new(),
            tokens: 0,
            answering: Answering::Accept,
            dialogs: 0,
        }
    }

    /// The next event, its dialog answered.
    async fn next(&mut self) -> Result<Event> {
        let event = self.events.recv().await.context("the events ended")?;
        self.seen(&event);
        match &event {
            Event::Approval(approval) => {
                self.dialogs += 1;
                self.confirm(&approval.id).await?;
            }
            Event::Question { id, question } => {
                self.dialogs += 1;
                self.choose(id, question).await?;
            }
            Event::Closed { reason } => bail!("pi went away: {reason}"),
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
            Event::Hub(ModEvent::Row(row)) => {
                match self.rows.iter_mut().find(|r| r.uuid == row.uuid) {
                    Some(old) => old.clone_from(row),
                    None => self.rows.push(row.clone()),
                }
            }
            Event::Context(context) => self.tokens = context.tokens,
            _ => {}
        }
    }

    async fn confirm(&self, id: &str) -> Result<()> {
        let decision = match self.answering {
            Answering::Accept => Decision::Accept,
            Answering::Decline => Decision::Decline,
            Answering::Leave => return Ok(()),
        };
        self.session.answer(id, Answer::Decision(decision)).await?;
        println!("answered approval {id} with {decision:?}");
        Ok(())
    }

    /// The gate's `select` for a write; a question without options is cancelled.
    async fn choose(&self, id: &str, question: &Question) -> Result<()> {
        let wanted = match self.answering {
            Answering::Accept => "Apply",
            Answering::Decline => "Deny",
            Answering::Leave => return Ok(()),
        };
        let mut answers = Answers::new();
        if question.options.iter().any(|o| o.label == wanted) {
            answers.insert(question.question.clone(), wanted.to_string());
        }
        println!("answered question {id} with {answers:?}");
        self.session.answer(id, Answer::Answers(answers)).await?;
        Ok(())
    }

    /// Waits for a dialog, which `next` answers.
    async fn asked(&mut self) -> Result<()> {
        loop {
            match self.next().await? {
                Event::Approval(_) | Event::Question { .. } => return Ok(()),
                Event::Hub(ModEvent::TurnEnd { .. }) => bail!("the turn ended without asking"),
                _ => {}
            }
        }
    }

    async fn turn_end(&mut self, expected: &str) -> Result<()> {
        loop {
            if let Event::Hub(ModEvent::TurnEnd { reason, .. }) = self.next().await? {
                ensure!(
                    reason.as_deref() == Some(expected),
                    "the turn ended {reason:?}, not {expected}"
                );
                return Ok(());
            }
        }
    }

    /// The opening events: `Settings` first, up to `SlashCommands`.
    async fn opening(&mut self) -> Result<(String, Option<String>)> {
        let Event::Settings { model, effort } = self.next().await? else {
            bail!("the first event isn't the settings");
        };
        loop {
            match self.next().await? {
                Event::Name(_) => {}
                Event::Hub(ModEvent::SlashCommands { .. }) => return Ok((model, effort)),
                other => bail!("before the slash commands: {other:?}"),
            }
        }
    }

    async fn effort_is(&mut self, expected: &str) -> Result<()> {
        loop {
            if let Event::Settings { effort, .. } = self.next().await?
                && effort.as_deref() == Some(expected)
            {
                return Ok(());
            }
        }
    }

    /// Closes the session and prints what still comes, up to the reason pi went away.
    async fn wind_up(&mut self) {
        self.session.close().await;
        while let Ok(Some(event)) = tokio::time::timeout(SETTLE * 2, self.events.recv()).await {
            if let Event::Closed { reason } = event {
                println!("pi went away: {reason}");
                return;
            }
            self.seen(&event);
        }
    }

    fn drain(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.seen(&event);
        }
    }

    async fn start_turn(&mut self, text: &str, answering: Answering) -> Result<()> {
        self.answering = answering;
        self.dialogs = 0;
        let prompted = self.session.prompt(text, &[], When::Steer).await?;
        ensure!(prompted == Prompted::Started, "the prompt was {prompted:?}");
        Ok(())
    }
}

async fn approve(run: &mut Run, dir: &Path) -> Result<()> {
    run.start_turn(
        "Use the write tool to create notes.txt containing the word alpha. Then run \
         `touch made-by-session` with bash. Then reply with the word done.",
        Answering::Accept,
    )
    .await?;
    run.turn_end("completed").await?;
    ensure!(run.dialogs >= 2, "{} dialogs, not two", run.dialogs);
    for file in ["notes.txt", "made-by-session"] {
        ensure!(dir.join(file).exists(), "{file} wasn't made");
    }
    Ok(())
}

async fn refuse(run: &mut Run, dir: &Path) -> Result<()> {
    run.start_turn(
        "Run `touch refused.txt` with bash once. If it is refused, say so and stop.",
        Answering::Decline,
    )
    .await?;
    run.turn_end("completed").await?;
    ensure!(run.dialogs >= 1, "nothing asked");
    ensure!(
        !dir.join("refused.txt").exists(),
        "refused.txt was made all the same"
    );
    Ok(())
}

async fn steer(run: &mut Run) -> Result<()> {
    run.start_turn(
        "Run `sleep 4` with bash, then reply with one word: red.",
        Answering::Accept,
    )
    .await?;
    run.asked().await?;
    tokio::time::sleep(SETTLE).await;
    let from = run.rows.len();
    let queued = [
        ("Also say the word pineapple.", When::Steer),
        ("Now say the word walnut and nothing else.", When::FollowUp),
    ];
    for (text, when) in queued {
        let prompted = run.session.prompt(text, &[], when).await?;
        ensure!(prompted == Prompted::Queued, "{text:?} was {prompted:?}");
    }
    run.turn_end("completed").await?;
    for (text, _) in queued {
        ensure!(
            run.rows[from..].iter().any(
                |r| matches!(&r.blocks[..], [Block::Text { text: t, .. }] if t.as_str() == text)
            ),
            "no row of {text:?}"
        );
    }
    Ok(())
}

/// Interrupts the turn and waits for its end.
async fn stop(run: &mut Run) -> Result<()> {
    let interrupted = run.session.interrupt().await?;
    ensure!(
        matches!(interrupted, Interrupted::Stopped { .. }),
        "the interrupt gave {interrupted:?}"
    );
    run.turn_end("aborted").await
}

async fn interrupt_dialog(run: &mut Run, dir: &Path) -> Result<()> {
    run.start_turn("Run `touch never.txt` with bash.", Answering::Leave)
        .await?;
    run.asked().await?;
    let interrupted = run.session.interrupt().await?;
    ensure!(
        matches!(interrupted, Interrupted::Stopped { .. }),
        "the interrupt gave {interrupted:?}"
    );
    let mut closed = false;
    loop {
        match run.next().await? {
            Event::RequestClosed { .. } => closed = true,
            Event::Hub(ModEvent::TurnEnd { reason, .. }) => {
                ensure!(
                    reason.as_deref() == Some("aborted"),
                    "the turn ended {reason:?}, not aborted"
                );
                break;
            }
            _ => {}
        }
    }
    ensure!(closed, "the dialog wasn't closed");
    ensure!(!dir.join("never.txt").exists(), "never.txt was made");
    Ok(())
}

async fn interrupt_command(run: &mut Run, dir: &Path) -> Result<()> {
    run.start_turn(
        "Run `sleep 30; touch late.txt` with bash.",
        Answering::Accept,
    )
    .await?;
    run.asked().await?;
    tokio::time::sleep(SETTLE).await;
    stop(run).await?;
    ensure!(!dir.join("late.txt").exists(), "late.txt was made");
    let again = run.session.interrupt().await?;
    ensure!(
        again == Interrupted::NotBusy,
        "a second interrupt gave {again:?}"
    );
    Ok(())
}

async fn effort(run: &mut Run, current: &str) -> Result<()> {
    let efforts = run.session.efforts().await?;
    println!("efforts {efforts:?}, now {current}");
    let other = efforts
        .iter()
        .find(|e| *e != current)
        .context("no other effort")?;
    run.session.set_effort(other).await?;
    run.effort_is(other).await?;
    run.session.set_effort(current).await?;
    run.effort_is(current).await
}

async fn compact(run: &mut Run) -> Result<()> {
    let from = run.rows.len();
    run.answering = Answering::Accept;
    run.session.compact().await?;
    run.turn_end("completed").await?;
    ensure!(
        run.rows[from..]
            .iter()
            .flat_map(|r| &r.blocks)
            .any(|b| matches!(
                b,
                Block::Text { text, .. } if text.starts_with("This session is being continued")
            )),
        "no row for the compaction"
    );
    Ok(())
}

/// A row without its door, which differs between live and history.
fn content(rows: &[Row]) -> Vec<(&str, &[Block])> {
    rows.iter()
        .map(|r| (r.uuid.as_str(), r.blocks.as_slice()))
        .collect()
}

/// The whole history, a page at a time: the open session's, or else the file's.
async fn paged(pi: &Pi, open: Option<&Session>, id: &str) -> Result<Vec<Row>> {
    let mut history: Vec<Row> = Vec::new();
    let mut before = None::<String>;
    loop {
        let page = match open {
            Some(session) => session.history(before.as_deref(), PAGE).await?,
            None => pi.history(id, before.as_deref(), PAGE).await?,
        };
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
            return Ok(history);
        }
        ensure!(before.is_some(), "an empty page that isn't the start");
    }
}

fn differs(live: &[Row], history: &[Row]) -> anyhow::Error {
    println!("live: {:#?}", content(live));
    println!("history: {:#?}", content(history));
    anyhow::anyhow!("the history isn't the rows sent live")
}

async fn history(pi: &Pi, run: &mut Run) -> Result<()> {
    run.drain();
    let history = paged(pi, Some(&run.session), &run.session.session_id()).await?;
    if content(&run.rows) != content(&history) {
        return Err(differs(&run.rows, &history));
    }
    Ok(())
}

async fn stats(run: &mut Run) -> Result<()> {
    let stats = run.session.stats().await?;
    println!("{stats:?}");
    ensure!(
        stats.user_messages > 0 && stats.tokens.total > 0,
        "nothing counted"
    );
    Ok(())
}

async fn close(run: &mut Run) -> Result<()> {
    run.start_turn("Run `sleep 60` with bash.", Answering::Accept)
        .await?;
    run.asked().await?;
    tokio::time::sleep(SETTLE).await;
    run.session.close().await;
    loop {
        let event = run.events.recv().await.context("no `Closed` event")?;
        run.seen(&event);
        if matches!(event, Event::Closed { .. }) {
            return Ok(());
        }
    }
}

/// The closed session's rows from its file, which may go on past what was sent live: pi writes
/// the stopped command's result as it ends.
async fn closed_history(pi: &Pi, run: &Run, id: &str) -> Result<Vec<Row>> {
    let history = paged(pi, None, id).await?;
    let Some((head, rest)) = history.split_at_checked(run.rows.len()) else {
        return Err(differs(&run.rows, &history));
    };
    if content(&run.rows) != content(head) {
        return Err(differs(&run.rows, &history));
    }
    println!("rows written at the end: {:?}", content(rest));
    Ok(history)
}

/// The resumed session's last prompt. `old` holds the rows from before, none of which may come.
async fn last_prompt(run: &mut Run, old: &[Row]) -> Result<()> {
    run.start_turn("Reply with one word: back.", Answering::Accept)
        .await?;
    run.turn_end("completed").await?;
    ensure!(!run.rows.is_empty(), "no row of the last prompt");
    if let Some(row) = run
        .rows
        .iter()
        .find(|r| old.iter().any(|o| o.uuid == r.uuid))
    {
        bail!("an old row came again: {}", row.uuid);
    }
    Ok(())
}

async fn clear(run: &mut Run) -> Result<()> {
    tokio::time::sleep(TIMERS).await;
    let old = run.session.session_id();
    let prompted = run.session.prompt("/clear", &[], When::Steer).await?;
    ensure!(prompted == Prompted::Handled, "`/clear` was {prompted:?}");
    loop {
        if let Event::Replaced { session_id } = run.next().await? {
            ensure!(session_id != old, "the same session replaced itself");
            ensure!(
                run.session.session_id() == session_id,
                "the session still has the old id"
            );
            break;
        }
    }
    tokio::time::sleep(TIMERS).await;
    run.session.stats().await.context("after `/clear`")?;
    Ok(())
}

/// The stages that passed, and what they leave for the totals.
#[derive(Default)]
struct Report {
    passed: Vec<&'static str>,
    rows: usize,
    tokens: u64,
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
        self.rows = run.rows.len();
        self.tokens = run.tokens;
    }
}

/// Every stage. `open` holds the last session started, for the caller to close.
async fn stages(args: &Args, open: &mut Option<Session>, report: &mut Report) -> Result<()> {
    let pi = Pi::new(config(args));
    let dir = args.dir.as_path();
    let options = StartOptions {
        cwd: Some(args.dir.clone()),
        ..StartOptions::default()
    };

    let (mut run, model, effort_now) = report
        .stage("start", async {
            let (session, events) = pi.start(options.clone()).await?;
            *open = Some(session.clone());
            println!("session {}", session.session_id());
            let mut run = Run::new(session, events);
            let (model, effort) = run.opening().await?;
            let effort = effort.context("no effort")?;
            Ok((run, model, effort))
        })
        .await?;

    let result = async {
        report
            .stage("models", async {
                let models = pi.models().await?;
                println!("{models:?}");
                ensure!(
                    models
                        .iter()
                        .any(|m| format!("{}/{}", m.provider, m.id) == model),
                    "{model} isn't listed"
                );
                Ok(())
            })
            .await?;
        report.stage("approve", approve(&mut run, dir)).await?;
        report.stage("refuse", refuse(&mut run, dir)).await?;
        report.stage("steer", steer(&mut run)).await?;
        report
            .stage("interrupt a dialog", interrupt_dialog(&mut run, dir))
            .await?;
        report
            .stage("interrupt a command", interrupt_command(&mut run, dir))
            .await?;
        report
            .stage("effort", effort(&mut run, &effort_now))
            .await?;
        report.stage("compact", compact(&mut run)).await?;
        report.stage("history", history(&pi, &mut run)).await?;
        report.stage("stats", stats(&mut run)).await?;
        report.stage("close", close(&mut run)).await
    }
    .await;
    report.count(&run);
    if result.is_err() {
        run.wind_up().await;
    }
    result?;

    let id = run.session.session_id();
    report
        .stage("sessions", async {
            let sessions = pi.sessions(Some(dir), 10).await?;
            println!("{sessions:?}");
            ensure!(sessions.iter().any(|s| s.id == id), "{id} isn't listed");
            Ok(())
        })
        .await?;
    let old = report
        .stage("closed history", closed_history(&pi, &run, &id))
        .await?;

    let mut run = report
        .stage("resume", async {
            let (session, events) = pi.resume(&id, options.clone()).await?;
            *open = Some(session.clone());
            ensure!(
                session.session_id() == id,
                "resumed {}",
                session.session_id()
            );
            let mut run = Run::new(session, events);
            run.opening().await?;
            last_prompt(&mut run, &old).await?;
            Ok(run)
        })
        .await?;
    let result = report.stage("clear", clear(&mut run)).await;
    report.count(&run);
    if result.is_err() {
        run.wind_up().await;
    }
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
    let mut open = None;
    let mut report = Report::default();
    let result = stages(&args, &mut open, &mut report).await;
    // Closing one that is closed does nothing.
    if let Some(session) = open {
        session.close().await;
    }

    for stage in &report.passed {
        println!("{stage}: ok");
    }
    println!("rows {}, tokens {}", report.rows, report.tokens);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("failed: {e:#}");
            ExitCode::FAILURE
        }
    }
}
