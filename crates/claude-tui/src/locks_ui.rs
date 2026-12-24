//! The locks and landings the hubs report: the text the locks view and the side pane's Locks
//! line show. The pure part: no screen state.

use claude_hub::protocol::{LockRun, ordinal};
use tuidom::style::Style;
use tuidom_components::{Fact, LabelTone, List};
use tuidom_ui::{
    Callback, NodeRef, Signal, View, derived, node_ref, on_mount, state, untracked, view,
};
use unicode_width::UnicodeWidthStr;

use crate::hubs::SharedSessions;
use crate::nav;
use crate::session_ui::Session;
use crate::sessions::MachineLocks;
use crate::style::{
    accent, bold, empty, full_footer, full_header, grow, main_column, muted, row, warning,
};
use crate::ui::cell;

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
/// Cells of the state and of the held time in a run row.
const STATE_CELLS: usize = 7;
const HELD_CELLS: usize = 7;
/// Cells of a landing's step.
const STEP_CELLS: usize = 16;

/// The lock options `workflow-lock` takes before the command.
const FLAGS: [&str; 4] = ["--build", "--quiet", "--load", "--first"];

/// What a view lists, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Machine {
        name: String,
        note: String,
    },
    Resource {
        label: String,
        /// How many wait for it.
        queued: usize,
        /// How many of those have no place: they wait behind an older `workflow-lock`.
        unordered: usize,
        /// Whether builds share a place among them.
        together: bool,
    },
    Run {
        state: String,
        repo: String,
        session: String,
        link: Option<(String, String)>,
        command: String,
        held: String,
        long: bool,
    },
    /// The resources with nothing held or waiting.
    Free {
        labels: Vec<String>,
    },
    Landings,
    Landing {
        repo: String,
        branch: String,
        step: String,
        session: String,
        link: Option<(String, String)>,
        held: String,
    },
    Blank,
}

impl Line {
    /// The hub and session id a Run or Landing opens.
    pub fn link(&self) -> Option<&(String, String)> {
        match self {
            Line::Run { link, .. } | Line::Landing { link, .. } => link.as_ref(),
            _ => None,
        }
    }
}

/// How long a hold may last before it stands out: 30 minutes for a build, else 10.
pub fn limit_ms(run: &LockRun) -> u64 {
    if run.command.split_whitespace().next() == Some("--build") {
        30 * MINUTE_MS
    } else {
        10 * MINUTE_MS
    }
}

/// Whether a holder has held past its limit.
pub fn long(run: &LockRun, now_ms: u64) -> bool {
    now_ms.saturating_sub(run.since_ms) > limit_ms(run)
}

/// The command without the lock options before it.
pub fn command_text(command: &str) -> String {
    let mut rest = command.trim_start();
    loop {
        let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let after = after.trim_start();
        // lock.sh records `--need=<name>` and `--limit=<min>`.
        if FLAGS.contains(&word) || word.starts_with("--need=") || word.starts_with("--limit=") {
            rest = after;
        } else if word == "--need" {
            rest = after
                .split_once(char::is_whitespace)
                .map_or("", |(_, tail)| tail.trim_start());
        } else if word == "--" {
            return after.to_string();
        } else {
            return rest.to_string();
        }
    }
}

/// `machine` stays, `need-x` is `x`.
pub fn resource_label(name: &str) -> String {
    name.strip_prefix("need-").unwrap_or(name).to_string()
}

/// `12s`, `12m`, `1h 05m`, and days past 48 hours.
pub fn held_text(since_ms: u64, now_ms: u64) -> String {
    let ms = now_ms.saturating_sub(since_ms);
    if ms < MINUTE_MS {
        format!("{}s", ms / 1000)
    } else if ms < HOUR_MS {
        format!("{}m", ms / MINUTE_MS)
    } else if ms < 48 * HOUR_MS {
        format!("{}h {:02}m", ms / HOUR_MS, ms % HOUR_MS / MINUTE_MS)
    } else {
        format!("{}d", ms / (24 * HOUR_MS))
    }
}

fn session_link(hub_id: &str, session_id: &Option<String>) -> Option<(String, String)> {
    session_id
        .as_ref()
        .map(|sid| (hub_id.to_string(), sid.clone()))
}

fn note(machine: &MachineLocks) -> &'static str {
    if !machine.tracked {
        "not tracked"
    } else if !machine.connected {
        "offline"
    } else if machine.info.is_none() {
        "waiting for the hub"
    } else {
        ""
    }
}

/// The lines the view lists for `machines` at `now_ms`.
pub fn lines(machines: &[MachineLocks], now_ms: u64) -> Vec<Line> {
    let mut out = Vec::new();
    for (i, machine) in machines.iter().enumerate() {
        if i > 0 {
            out.push(Line::Blank);
        }
        out.push(Line::Machine {
            name: machine.machine.clone(),
            note: note(machine).to_string(),
        });
        let Some(info) = machine.info.as_ref().filter(|_| machine.tracked) else {
            continue;
        };
        let run_line = |run: &LockRun, state: String, long: bool| Line::Run {
            state,
            repo: run.repo.clone(),
            session: run.session.clone(),
            link: session_link(&machine.hub_id, &run.session_id),
            command: if run.first {
                format!("--first {}", command_text(&run.command))
            } else {
                command_text(&run.command)
            },
            held: held_text(run.since_ms, now_ms),
            long,
        };
        let mut free = Vec::new();
        for resource in &info.resources {
            let label = resource_label(&resource.name);
            if resource.holders.is_empty() && resource.waiters.is_empty() {
                free.push(label);
                continue;
            }
            out.push(Line::Resource {
                label,
                queued: resource.waiters.len(),
                unordered: resource
                    .waiters
                    .iter()
                    .filter(|w| w.place.is_none())
                    .count(),
                together: resource.waiters.iter().any(|w| w.together),
            });
            for run in &resource.holders {
                let state = if resource.name == "machine" {
                    run.mode.clone()
                } else {
                    None
                };
                out.push(run_line(
                    run,
                    state.unwrap_or_else(|| "held".into()),
                    long(run, now_ms),
                ));
            }
            for run in &resource.waiters {
                let state = run.place.map_or_else(|| "queued".into(), ordinal);
                out.push(run_line(run, state, false));
            }
        }
        if !free.is_empty() {
            out.push(Line::Free { labels: free });
        }
        if !info.landings.is_empty() {
            out.push(Line::Landings);
            for landing in &info.landings {
                out.push(Line::Landing {
                    repo: landing.repo.clone(),
                    branch: landing.branch.clone(),
                    step: landing.step.clone(),
                    session: landing.session.clone(),
                    link: session_link(&machine.hub_id, &landing.session_id),
                    held: held_text(landing.since_ms, now_ms),
                });
            }
        }
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

struct Totals {
    held: usize,
    waiting: usize,
    landings: usize,
    long: usize,
}

fn totals(machines: &[MachineLocks], now_ms: u64) -> Totals {
    let mut t = Totals {
        held: 0,
        waiting: 0,
        landings: 0,
        long: 0,
    };
    for info in machines
        .iter()
        .filter(|m| m.tracked)
        .filter_map(|m| m.info.as_ref())
    {
        for resource in &info.resources {
            t.held += resource.holders.len();
            t.waiting += resource.waiters.len();
            t.long += resource
                .holders
                .iter()
                .filter(|run| long(run, now_ms))
                .count();
        }
        t.landings += info.landings.len();
    }
    t
}

/// The side pane's Locks line and whether a hold is long. Parts are dropped from the end until
/// it fits `room` cells.
pub fn summary(machines: &[MachineLocks], now_ms: u64, room: usize) -> (String, bool) {
    if !machines.iter().any(|m| m.tracked) {
        return ("not tracked".into(), false);
    }
    let t = totals(machines, now_ms);
    let infos: Vec<_> = machines
        .iter()
        .filter(|m| m.tracked)
        .filter_map(|m| m.info.as_ref())
        .collect();
    let holders_of = |info: &claude_hub::protocol::LocksInfo| -> Vec<LockRun> {
        info.resources
            .iter()
            .filter(|r| r.name == "machine")
            .flat_map(|r| r.holders.iter().cloned())
            .collect()
    };
    let holding: Vec<Vec<LockRun>> = infos
        .iter()
        .map(|info| holders_of(info))
        .filter(|h| !h.is_empty())
        .collect();
    let mut parts = Vec::new();
    if holding.len() > 1 {
        parts.push(format!("{} machines", holding.len()));
    } else if let Some(run) = holding.first().and_then(|h| h.first()) {
        parts.push(format!(
            "{} {}",
            run.mode.as_deref().unwrap_or("held"),
            held_text(run.since_ms, now_ms)
        ));
    } else if t.held > 0 {
        parts.push(format!("{} held", t.held));
    } else {
        parts.push("none held".into());
    }
    if t.waiting > 0 {
        parts.push(format!("{} wait", t.waiting));
    }
    if t.landings > 0 {
        parts.push(plural(t.landings, "landing", "landings"));
    }
    while parts.len() > 1 && parts.join(" · ").width() > room {
        parts.pop();
    }
    (
        cell(&parts.join(" · "), room).trim_end().to_string(),
        t.long > 0,
    )
}

/// The header's facts.
pub fn facts(machines: &[MachineLocks], now_ms: u64) -> Vec<Fact> {
    let t = totals(machines, now_ms);
    if t.held == 0 && t.waiting == 0 && t.landings == 0 {
        return vec![Fact::new("none held")];
    }
    let mut facts = vec![Fact::new(format!("{} held", t.held))];
    if t.waiting > 0 {
        facts.push(Fact::new(format!("{} queued", t.waiting)));
    }
    if t.landings > 0 {
        facts.push(Fact::new(plural(t.landings, "landing", "landings")));
    }
    if t.long > 0 {
        facts.push(Fact::new(format!("{} long", t.long)).tone(LabelTone::Warning));
    }
    facts
}

/// `text` cut to `width` cells and padded on the left.
fn right(text: &str, width: usize) -> String {
    let cut = cell(text, width);
    let cut = cut.trim_end();
    format!("{}{cut}", " ".repeat(width.saturating_sub(cut.width())))
}

/// A run row's cells for `width` cells in all, one space between them: state, repo, session,
/// command, held. Empty for a line that isn't a run.
pub fn run_cells(line: &Line, width: usize) -> Vec<String> {
    let Line::Run {
        state,
        repo,
        session,
        command,
        held,
        long,
        ..
    } = line
    else {
        return Vec::new();
    };
    let rest = width.saturating_sub(STATE_CELLS + HELD_CELLS + 4);
    let repo_cells = rest * 30 / 100;
    let session_cells = rest * 25 / 100;
    let command_cells = rest - repo_cells - session_cells;
    let held = if *long {
        format!("!{held}")
    } else {
        held.clone()
    };
    vec![
        cell(state, STATE_CELLS),
        cell(repo, repo_cells),
        cell(session, session_cells),
        cell(command, command_cells),
        right(&held, HELD_CELLS),
    ]
}

/// A landing row's cells: repo, branch, step, session, held.
pub fn landing_cells(line: &Line, width: usize) -> Vec<String> {
    let Line::Landing {
        repo,
        branch,
        step,
        session,
        held,
        ..
    } = line
    else {
        return Vec::new();
    };
    let rest = width.saturating_sub(STEP_CELLS + HELD_CELLS + 4);
    let repo_cells = rest * 30 / 100;
    let branch_cells = rest * 35 / 100;
    let session_cells = rest - repo_cells - branch_cells;
    vec![
        cell(repo, repo_cells),
        cell(branch, branch_cells),
        cell(step, STEP_CELLS),
        cell(session, session_cells),
        right(held, HELD_CELLS),
    ]
}

/// The locks view: what every machine holds, who waits and which landings run.
#[derive(Clone)]
pub struct LocksScreen {
    sessions: SharedSessions,
    session: Session,
    pub open: Signal<bool>,
    /// Now in ms, set once a second.
    clock: Signal<u64>,
    selected: Signal<usize>,
    width: Signal<u16>,
    wrap: NodeRef,
}

impl LocksScreen {
    pub fn new(sessions: SharedSessions, session: Session, clock: Signal<u64>) -> LocksScreen {
        LocksScreen {
            sessions,
            session,
            open: state(false),
            clock,
            selected: state(0),
            width: state(80),
            wrap: node_ref(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.open.set(true);
    }

    fn machines(&self) -> Vec<MachineLocks> {
        self.sessions.revision().get();
        self.sessions.read(|s| s.locks_view())
    }

    /// Opens the session of the row at `at`, when it has one.
    fn activate(&self, lines: &[Line], at: usize) {
        if let Some((hub, session)) = lines.get(at).and_then(Line::link) {
            self.open.set(false);
            self.session.show(hub, session, None);
        }
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let machines = {
            let this = this.clone();
            derived(move || this.machines())
        };
        let clock = self.clock;
        let lines = derived(move || {
            let now = clock.get();
            machines.with(|m| lines(m, now))
        });
        let facts = derived(move || {
            let now = clock.get();
            machines.with(|m| {
                if m.iter().any(|m| m.tracked) {
                    facts(m, now)
                } else {
                    vec![Fact::new("not tracked")]
                }
            })
        });
        let tracked = derived(move || machines.with(|m| m.iter().any(|m| m.tracked)));
        let busy = derived(move || {
            lines.with(|l| {
                l.iter()
                    .any(|l| matches!(l, Line::Run { .. } | Line::Landing { .. }))
            })
        });
        let count = derived(move || lines.with(|l| l.len()));
        let selected = self.selected;
        let wrap = self.wrap;
        let width = self.width;
        let handle = state(Some(self.clone()));
        let list = move || {
            on_mount(move || nav::focus_wrapped(wrap));
            let render = Callback::new(move |at: usize| -> View {
                let line = lines.with(|l| l.get(at).cloned());
                let room = usize::from(width.get()).saturating_sub(2);
                match line {
                    Some(line) => segments_row(segments(&line, room)),
                    None => view! { box {} },
                }
            });
            let activate = Callback::new(move |at: usize| {
                let all = untracked(|| lines.get());
                handle
                    .get()
                    .expect("the locks handle is set")
                    .activate(&all, at);
            });
            view! {
                box {
                    ref: wrap,
                    style: grow(),
                    on_size_change: move |ev| width.set(ev.width),
                    List {
                        count: count.get(),
                        selected: selected,
                        render: render,
                        on_activate: activate,
                        style: grow(),
                    },
                }
            }
        };
        // 0: no hub reports locks; 1: nothing held, queued or landing; 2: the list.
        let shown = derived(move || {
            if !tracked.get() {
                0
            } else if !busy.get() {
                1
            } else {
                2
            }
        });
        view! {
            box {
                style: main_column(),
                { full_header("Locks and landings", facts.get()) },
                box {
                    style: grow(),
                    match shown.get() {
                        0 => { { empty("No paired hub reports its locks", None) } },
                        1 => { { empty("No locks held and no landings running", None) } },
                        _ => { { list() } },
                    },
                },
                { full_footer(&[("enter", "open session")], true) },
            }
        }
    }
}

fn plain_cell(text: String) -> (String, Style) {
    (text, Style::new())
}

/// What a resource's header says about its queue, if anything.
fn queue_note(queued: usize, unordered: usize, together: bool) -> Option<String> {
    if queued <= 1 && unordered == 0 {
        return None;
    }
    if unordered >= queued {
        return Some(format!("{queued} queued, served in no fixed order"));
    }
    let mut notes = Vec::new();
    if unordered > 0 {
        notes.push(format!(
            "{queued} queued, the last {unordered} not in order (older workflow-lock)"
        ));
    }
    if together {
        let together = "builds at one place start together";
        notes.push(if notes.is_empty() {
            format!("{queued} queued, {together}")
        } else {
            together.to_string()
        });
    }
    if notes.is_empty() {
        notes.push(format!("{queued} queued"));
    }
    Some(notes.join("; "))
}

/// A line's text with the style of each part, `room` cells wide.
fn segments(line: &Line, room: usize) -> Vec<(String, Style)> {
    let gap = || plain_cell(" ".into());
    match line {
        Line::Blank => Vec::new(),
        Line::Machine { name, note } => {
            let mut parts = vec![(name.clone(), bold())];
            if !note.is_empty() {
                parts.push(("  ".into(), Style::new()));
                parts.push((note.clone(), muted()));
            }
            parts
        }
        Line::Resource {
            label,
            queued,
            unordered,
            together,
        } => {
            let mut parts = vec![("  ".into(), Style::new()), (label.clone(), bold())];
            if let Some(note) = queue_note(*queued, *unordered, *together) {
                parts.push((format!("  {note}"), muted()));
            }
            parts
        }
        Line::Free { labels } => vec![
            ("  ".into(), Style::new()),
            (format!("free  {}", labels.join(", ")), muted()),
        ],
        Line::Landings => vec![("  ".into(), Style::new()), ("Landings".into(), bold())],
        Line::Run {
            state, link, long, ..
        } => {
            let cells = run_cells(line, room.saturating_sub(4));
            let state_style = if *long {
                warning()
            } else if state == "queued" || state.starts_with(|c: char| c.is_ascii_digit()) {
                muted()
            } else {
                Style::new()
            };
            let held_style = if *long { warning() } else { Style::new() };
            let session_style = if link.is_some() {
                accent()
            } else {
                Style::new()
            };
            vec![
                plain_cell("    ".into()),
                (cells[0].clone(), state_style),
                gap(),
                plain_cell(cells[1].clone()),
                gap(),
                (cells[2].clone(), session_style),
                gap(),
                plain_cell(cells[3].clone()),
                gap(),
                (cells[4].clone(), held_style),
            ]
        }
        Line::Landing { link, .. } => {
            let cells = landing_cells(line, room.saturating_sub(4));
            let session_style = if link.is_some() {
                accent()
            } else {
                Style::new()
            };
            vec![
                plain_cell("    ".into()),
                plain_cell(cells[0].clone()),
                gap(),
                plain_cell(cells[1].clone()),
                gap(),
                plain_cell(cells[2].clone()),
                gap(),
                (cells[3].clone(), session_style),
                gap(),
                plain_cell(cells[4].clone()),
            ]
        }
    }
}

fn segments_row(parts: Vec<(String, Style)>) -> View {
    view! {
        box {
            style: row(),
            each i, part in parts.clone() key = format!("{i}") {
                text(part.0.clone()) { style: part.1.clone() }
            },
        }
    }
}

/// The side pane's Locks line text and the style it takes.
pub fn side_style(long: bool) -> Style {
    if long { warning() } else { muted() }
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::{LandingRun, LockResource, LocksInfo};

    use super::*;

    const NOW: u64 = 1_000_000_000;

    fn run(command: &str, age_ms: u64) -> LockRun {
        LockRun {
            pid: 1,
            repo: "claude".into(),
            session: "worker".into(),
            session_id: None,
            command: command.into(),
            since_ms: NOW - age_ms,
            mode: None,
            place: None,
            first: false,
            together: false,
        }
    }

    fn resource(name: &str, holders: Vec<LockRun>, waiters: Vec<LockRun>) -> LockResource {
        LockResource {
            name: name.into(),
            holders,
            waiters,
        }
    }

    fn machine(
        name: &str,
        resources: Vec<LockResource>,
        landings: Vec<LandingRun>,
    ) -> MachineLocks {
        MachineLocks {
            hub_id: "h1".into(),
            machine: name.into(),
            tracked: true,
            connected: true,
            info: Some(LocksInfo {
                machine: name.into(),
                resources,
                landings,
                updated_ms: NOW,
            }),
        }
    }

    fn landing(step: &str) -> LandingRun {
        LandingRun {
            pid: 9,
            repo: "claude".into(),
            session: "lead".into(),
            session_id: Some("s9".into()),
            command: "workflow-land x".into(),
            since_ms: NOW - 5000,
            branch: "worktree-x".into(),
            step: step.into(),
        }
    }

    #[test]
    fn limit_is_thirty_minutes_for_a_build_only() {
        assert_eq!(limit_ms(&run("--build cargo test", 0)), 30 * MINUTE_MS);
        assert_eq!(limit_ms(&run("--quiet cargo bench", 0)), 10 * MINUTE_MS);
        assert_eq!(limit_ms(&run("cargo --build", 0)), 10 * MINUTE_MS);
    }

    #[test]
    fn long_is_past_the_limit() {
        assert!(!long(&run("cargo test", 10 * MINUTE_MS), NOW));
        assert!(long(&run("cargo test", 10 * MINUTE_MS + 1), NOW));
        assert!(!long(&run("--build cargo test", 12 * MINUTE_MS), NOW));
        assert!(long(&run("--build cargo test", 31 * MINUTE_MS), NOW));
    }

    #[test]
    fn command_text_drops_the_lock_options() {
        assert_eq!(command_text("--build cargo test"), "cargo test");
        assert_eq!(command_text("--quiet --first cargo bench"), "cargo bench");
        assert_eq!(command_text("--need note20 adb devices"), "adb devices");
        assert_eq!(
            command_text("--build --limit=30 --need=db --need=gpu cargo test"),
            "cargo test"
        );
        assert_eq!(command_text("--load -- stress --cpu 4"), "stress --cpu 4");
        assert_eq!(command_text("cargo --build"), "cargo --build");
        assert_eq!(command_text("--build"), "");
    }

    #[test]
    fn resource_label_drops_the_need_prefix() {
        assert_eq!(resource_label("machine"), "machine");
        assert_eq!(resource_label("need-note20"), "note20");
    }

    #[test]
    fn held_text_steps_through_units() {
        let at = |ms: u64| held_text(NOW - ms, NOW);
        assert_eq!(at(0), "0s");
        assert_eq!(at(12_000), "12s");
        assert_eq!(at(12 * MINUTE_MS), "12m");
        assert_eq!(at(65 * MINUTE_MS), "1h 05m");
        assert_eq!(at(47 * HOUR_MS + 59 * MINUTE_MS), "47h 59m");
        assert_eq!(at(72 * HOUR_MS), "3d");
        assert_eq!(held_text(NOW + 5, NOW), "0s");
    }

    #[test]
    fn lines_list_holders_waiters_free_and_landings() {
        let mut holder = run("--build cargo test", 12 * MINUTE_MS);
        holder.mode = Some("build".into());
        holder.session_id = Some("s1".into());
        let m = machine(
            "jupiter",
            vec![
                resource(
                    "machine",
                    vec![holder],
                    vec![run("--quiet cargo bench", 3000)],
                ),
                resource("need-note20", vec![], vec![]),
                resource("need-db", vec![], vec![]),
            ],
            vec![landing("rebasing")],
        );
        let out = lines(&[m], NOW);
        assert_eq!(
            out[0],
            Line::Machine {
                name: "jupiter".into(),
                note: String::new()
            }
        );
        assert_eq!(
            out[1],
            Line::Resource {
                label: "machine".into(),
                queued: 1,
                unordered: 1,
                together: false,
            }
        );
        assert_eq!(
            out[2],
            Line::Run {
                state: "build".into(),
                repo: "claude".into(),
                session: "worker".into(),
                link: Some(("h1".into(), "s1".into())),
                command: "cargo test".into(),
                held: "12m".into(),
                long: false,
            }
        );
        assert!(matches!(&out[3], Line::Run { state, held, long: false, .. }
            if state == "queued" && held == "3s"));
        assert_eq!(
            out[4],
            Line::Free {
                labels: vec!["note20".into(), "db".into()]
            }
        );
        assert_eq!(out[5], Line::Landings);
        assert!(matches!(&out[6], Line::Landing { step, held, .. }
            if step == "rebasing" && held == "5s"));
        assert_eq!(out[6].link(), Some(&("h1".to_string(), "s9".to_string())));
        assert_eq!(out[2].link(), Some(&("h1".to_string(), "s1".to_string())));
        assert_eq!(out[0].link(), None);
        assert_eq!(out.len(), 7);
    }

    #[test]
    fn lines_mark_a_long_hold_and_fall_back_to_held() {
        let m = machine(
            "jupiter",
            vec![resource(
                "need-x",
                vec![run("cargo test", 11 * MINUTE_MS)],
                vec![],
            )],
            vec![],
        );
        let out = lines(&[m], NOW);
        assert_eq!(out.len(), 3);
        assert!(matches!(&out[2], Line::Run { state, long: true, .. } if state == "held"));
    }

    #[test]
    fn lines_separate_machines_and_note_their_state() {
        let mut offline = machine("earth", vec![], vec![]);
        offline.connected = false;
        let mut untracked = machine("mars", vec![], vec![]);
        untracked.tracked = false;
        untracked.info = None;
        let mut waiting = machine("venus", vec![], vec![]);
        waiting.info = None;
        let out = lines(
            &[offline, untracked, waiting, machine("zed", vec![], vec![])],
            NOW,
        );
        let notes: Vec<&str> = out
            .iter()
            .filter_map(|l| match l {
                Line::Machine { note, .. } => Some(note.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(notes, ["offline", "not tracked", "waiting for the hub", ""]);
        assert_eq!(out.iter().filter(|l| **l == Line::Blank).count(), 3);
        assert_eq!(
            out.last(),
            Some(&Line::Machine {
                name: "zed".into(),
                note: String::new()
            })
        );
    }

    #[test]
    fn summary_names_the_holder_and_the_waiters() {
        let mut holder = run("cargo test", 12 * MINUTE_MS);
        holder.mode = Some("build".into());
        let m = machine(
            "jupiter",
            vec![resource(
                "machine",
                vec![holder],
                vec![run("a", 1), run("b", 2)],
            )],
            vec![landing("checking")],
        );
        let (text, long) = summary(std::slice::from_ref(&m), NOW, 80);
        assert_eq!(text, "build 12m · 2 wait · 1 landing");
        assert!(long);
        assert_eq!(
            summary(std::slice::from_ref(&m), NOW, 20).0,
            "build 12m · 2 wait"
        );
        assert_eq!(summary(std::slice::from_ref(&m), NOW, 9).0, "build 12m");
        assert_eq!(summary(&[m], NOW, 5).0, "buil…");
    }

    #[test]
    fn summary_without_a_machine_holder() {
        let none = machine("jupiter", vec![resource("machine", vec![], vec![])], vec![]);
        assert_eq!(summary(&[none], NOW, 40), ("none held".into(), false));
        let need = machine(
            "jupiter",
            vec![resource(
                "need-x",
                vec![run("adb", 1000), run("adb2", 1000)],
                vec![],
            )],
            vec![],
        );
        assert_eq!(summary(&[need], NOW, 40), ("2 held".into(), false));
    }

    #[test]
    fn summary_counts_machines_when_several_hold() {
        let held = |name: &str| {
            machine(
                name,
                vec![resource("machine", vec![run("cargo", 1000)], vec![])],
                vec![],
            )
        };
        let (text, _) = summary(&[held("a"), held("b")], NOW, 40);
        assert_eq!(text, "2 machines");
    }

    #[test]
    fn summary_is_not_tracked_without_a_tracked_hub() {
        let mut m = machine("mars", vec![], vec![]);
        m.tracked = false;
        assert_eq!(summary(&[m], NOW, 40), ("not tracked".into(), false));
        assert_eq!(summary(&[], NOW, 40), ("not tracked".into(), false));
    }

    fn waiter(command: &str, place: Option<u32>, first: bool, together: bool) -> LockRun {
        LockRun {
            place,
            first,
            together,
            ..run(command, 1000)
        }
    }

    fn queue_lines(waiters: Vec<LockRun>) -> Vec<Line> {
        let m = machine(
            "jupiter",
            vec![resource("machine", vec![], waiters)],
            vec![],
        );
        lines(&[m], NOW)
    }

    fn states(lines: &[Line]) -> Vec<(String, String)> {
        lines
            .iter()
            .filter_map(|l| match l {
                Line::Run { state, command, .. } => Some((state.clone(), command.clone())),
                _ => None,
            })
            .collect()
    }

    fn st(state: &str, command: &str) -> (String, String) {
        (state.to_string(), command.to_string())
    }

    #[test]
    fn a_ticketed_queue_shows_places_and_first() {
        let out = queue_lines(vec![
            waiter("--first --need x a", Some(1), true, false),
            waiter("--quiet b", Some(2), false, false),
            waiter("--quiet c", Some(3), false, false),
        ]);
        assert_eq!(
            states(&out),
            [st("1st", "--first a"), st("2nd", "b"), st("3rd", "c")]
        );
        assert!(matches!(
            out[1],
            Line::Resource {
                queued: 3,
                unordered: 0,
                together: false,
                ..
            }
        ));
    }

    #[test]
    fn builds_sharing_a_place_show_it_twice_and_flag_the_group() {
        let out = queue_lines(vec![
            waiter("--build a", Some(1), false, true),
            waiter("--build b", Some(1), false, true),
            waiter("--quiet c", Some(3), false, false),
        ]);
        let got: Vec<String> = states(&out).into_iter().map(|s| s.0).collect();
        assert_eq!(got, ["1st", "1st", "3rd"]);
        assert!(matches!(out[1], Line::Resource { together: true, .. }));
    }

    #[test]
    fn a_mixed_queue_lists_the_unordered_last() {
        let out = queue_lines(vec![
            waiter("--quiet a", Some(1), false, false),
            waiter("--quiet b", None, false, false),
        ]);
        let got: Vec<String> = states(&out).into_iter().map(|s| s.0).collect();
        assert_eq!(got, ["1st", "queued"]);
        assert!(matches!(
            out[1],
            Line::Resource {
                queued: 2,
                unordered: 1,
                ..
            }
        ));
    }

    #[test]
    fn the_header_says_how_far_the_order_goes() {
        assert_eq!(queue_note(1, 0, false), None);
        assert_eq!(queue_note(3, 0, false).as_deref(), Some("3 queued"));
        assert_eq!(
            queue_note(3, 0, true).as_deref(),
            Some("3 queued, builds at one place start together")
        );
        assert_eq!(
            queue_note(3, 1, false).as_deref(),
            Some("3 queued, the last 1 not in order (older workflow-lock)")
        );
        assert_eq!(
            queue_note(3, 2, true).as_deref(),
            Some(
                "3 queued, the last 2 not in order (older workflow-lock); \
                 builds at one place start together"
            )
        );
        assert_eq!(
            queue_note(2, 2, false).as_deref(),
            Some("2 queued, served in no fixed order")
        );
    }

    #[test]
    fn facts_count_held_queued_landings_and_long() {
        let m = machine(
            "jupiter",
            vec![resource(
                "machine",
                vec![run("cargo test", 11 * MINUTE_MS)],
                vec![run("a", 1)],
            )],
            vec![landing("checking"), landing("rebasing")],
        );
        let facts = facts(&[m], NOW);
        let texts: Vec<&str> = facts.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(texts, ["1 held", "1 queued", "2 landings", "1 long"]);
        assert_eq!(facts[3].tone, LabelTone::Warning);
    }

    #[test]
    fn facts_say_none_held_alone() {
        let m = machine("jupiter", vec![resource("machine", vec![], vec![])], vec![]);
        let facts = facts(&[m], NOW);
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].text, "none held");
    }

    #[test]
    fn run_cells_fill_the_width_and_mark_a_long_hold() {
        let line = Line::Run {
            state: "build".into(),
            repo: "claude".into(),
            session: "worker".into(),
            link: None,
            command: "cargo nextest run --workspace".into(),
            held: "12m".into(),
            long: true,
        };
        for width in [80, 160] {
            let cells = run_cells(&line, width);
            assert_eq!(cells.len(), 5);
            let total: usize = cells.iter().map(|c| c.width()).sum::<usize>() + 4;
            assert_eq!(total, width);
            assert_eq!(cells[0].width(), 7);
            assert_eq!(cells[4], "   !12m");
        }
        let narrow = run_cells(&line, 40);
        assert!(narrow[3].ends_with('…'));
        assert!(run_cells(&Line::Blank, 80).is_empty());
    }

    #[test]
    fn landing_cells_fill_the_width() {
        let line = lines(&[machine("j", vec![], vec![landing("rebasing")])], NOW)
            .into_iter()
            .find(|l| matches!(l, Line::Landing { .. }))
            .unwrap();
        for width in [80, 160] {
            let cells = landing_cells(&line, width);
            assert_eq!(cells.len(), 5);
            let total: usize = cells.iter().map(|c| c.width()).sum::<usize>() + 4;
            assert_eq!(total, width);
            assert_eq!(cells[2], "rebasing        ");
            assert_eq!(cells[4], "     5s");
        }
        assert!(landing_cells(&Line::Blank, 80).is_empty());
    }
}
