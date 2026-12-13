//! The canned state the prototype shows: two hubs, three projects, five sessions with their
//! transcripts, a review queue, notifications and usage. Nothing here reads a file or a hub.

use claude_hub::protocol::{Question, QuestionOption};
use claude_transcript::transcript::{Item, QuestionState, Sent, Speaker, SpeakerKind, ToolState};
use serde_json::Map;

/// 2026-12-13 09:00 UTC; every item's time counts from here.
const BASE_MS: u64 = 1_797_152_400_000;

pub struct Hub {
    pub name: &'static str,
    pub online: bool,
    pub status: &'static str,
    pub addresses: &'static str,
    pub device: &'static str,
}

pub struct Project {
    pub name: &'static str,
    pub machine: &'static str,
    pub last: &'static str,
}

/// A folder under `~/repos` the start modal can open a session in.
#[derive(Clone)]
pub struct Folder {
    pub name: String,
    pub branch: String,
    pub project: usize,
}

pub struct Commit {
    pub lane: &'static str,
    pub hash: &'static str,
    pub subject: &'static str,
    pub author: &'static str,
    pub age: &'static str,
    pub files: Vec<(&'static str, &'static str)>,
}

pub struct Past {
    pub project: usize,
    pub name: &'static str,
    pub ended: &'static str,
}

/// The session that a finished start becomes; it is not in the list until then.
pub const FRESH: usize = 5;

/// The prototype's clock: 40 minutes after the first item of every transcript.
pub const NOW_MS: u64 = BASE_MS + 40 * 60_000;

pub fn age(at_ms: u64) -> String {
    let minutes = NOW_MS.saturating_sub(at_ms) / 60_000;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h", minutes / 60)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Status {
    Running,
    Waiting,
    #[default]
    Idle,
    Ended,
}

impl Status {
    pub fn word(self) -> &'static str {
        match self {
            Status::Running => "running",
            Status::Waiting => "waiting on you",
            Status::Idle => "idle",
            Status::Ended => "ended",
        }
    }
}

pub struct AgentInfo {
    pub id: &'static str,
    pub kind: &'static str,
    pub description: &'static str,
    pub running: bool,
    /// The agent has an open question.
    pub asking: bool,
}

pub struct Session {
    pub name: &'static str,
    pub project: usize,
    pub hub: usize,
    pub status: Status,
    pub model: &'static str,
    pub branch: &'static str,
    /// Tokens in the context, in thousands, of a window of 200.
    pub context_k: u32,
    pub plan: Vec<(&'static str, bool)>,
    pub agents: Vec<AgentInfo>,
    pub transcript: Vec<Item>,
}

impl Session {
    /// How many questions are open, counting each `AskUserQuestion` call once.
    pub fn open_questions(&self) -> usize {
        self.transcript
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Item::Question {
                        state: QuestionState::Open,
                        ..
                    }
                )
            })
            .count()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Done,
    Problem,
    Action,
    Decision,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Done => "done",
            Kind::Problem => "problem",
            Kind::Action => "action",
            Kind::Decision => "decision",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    Unseen,
    Open,
    History,
}

pub struct Review {
    pub key: &'static str,
    pub kind: Kind,
    pub standing: Standing,
    pub title: &'static str,
    pub text: &'static str,
    pub links: Vec<&'static str>,
    pub options: Vec<&'static str>,
    pub project: &'static str,
    pub age: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoticeKind {
    Question,
    Turn,
    Notify,
    Review,
}

pub struct Notice {
    pub kind: NoticeKind,
    pub session_idx: usize,
    pub review_idx: Option<usize>,
    pub title: &'static str,
    pub session: &'static str,
    pub age: &'static str,
}

pub struct Usage {
    pub five_hour: f64,
    pub week: f64,
    pub model_label: &'static str,
    pub model_week: f64,
}

pub struct Locks {
    pub held: usize,
    pub waiting: usize,
}

pub struct Demo {
    pub hubs: Vec<Hub>,
    pub projects: Vec<Project>,
    pub sessions: Vec<Session>,
    pub review: Vec<Review>,
    pub notices: Vec<Notice>,
    pub folders: Vec<Folder>,
    pub commits: Vec<Commit>,
    pub past: Vec<Past>,
    pub usage: Usage,
    pub locks: Locks,
}

pub fn demo() -> Demo {
    Demo {
        hubs: vec![
            Hub {
                name: "jupiter",
                online: true,
                status: "connected",
                addresses: "192.168.1.20:7777",
                device: "tui@laptop",
            },
            Hub {
                name: "mars",
                online: false,
                status: "unreachable since 14:04",
                addresses: "10.0.0.4:7777",
                device: "tui@laptop",
            },
        ],
        projects: vec![
            Project {
                name: "claude",
                machine: "jupiter",
                last: "now",
            },
            Project {
                name: "tuidom",
                machine: "jupiter",
                last: "35 min",
            },
            Project {
                name: "dotfiles",
                machine: "mars",
                last: "2 d",
            },
        ],
        sessions: vec![
            redesign_study(),
            lockview(),
            usage_backtest(),
            list_virtual(),
            nix_cleanup(),
            fresh(),
        ],
        review: review_items(),
        notices: notices(),
        folders: folders(),
        commits: commits(),
        past: past(),
        usage: Usage {
            five_hour: 0.62,
            week: 0.21,
            model_label: "Opus",
            model_week: 0.34,
        },
        locks: Locks {
            held: 0,
            waiting: 0,
        },
    }
}

fn at(minutes: u64) -> u64 {
    BASE_MS + minutes * 60_000
}

fn prompt(id: &str, minutes: u64, text: &str) -> Item {
    Item::Prompt {
        id: id.into(),
        at_ms: at(minutes),
        text: text.into(),
        from: None,
        via: None,
    }
}

fn reply(id: &str, minutes: u64, text: &str) -> Item {
    Item::Reply {
        id: id.into(),
        at_ms: at(minutes),
        text: text.into(),
        truncated: false,
    }
}

fn summary(id: &str, minutes: u64, text: &str) -> Item {
    Item::Summary {
        id: id.into(),
        at_ms: at(minutes),
        text: text.into(),
    }
}

fn tool(id: &str, minutes: u64, name: &str, target: &str, output: &str, state: ToolState) -> Item {
    Item::Tool {
        id: id.into(),
        at_ms: at(minutes),
        name: name.into(),
        target: target.into(),
        input: target.into(),
        output: (!output.is_empty()).then(|| output.to_string()),
        state,
        truncated: false,
        images: Vec::new(),
    }
}

fn agent_call(
    id: &str,
    minutes: u64,
    agent_id: &str,
    kind: &str,
    description: &str,
    report: Option<&str>,
    state: ToolState,
) -> Item {
    Item::Agent {
        id: id.into(),
        at_ms: at(minutes),
        agent_type: kind.into(),
        description: description.into(),
        agent_id: Some(agent_id.into()),
        background: report.is_none(),
        report: report.map(str::to_string),
        state,
    }
}

fn option(label: &str, description: &str) -> QuestionOption {
    QuestionOption {
        label: label.into(),
        description: Some(description.into()),
        preview: None,
    }
}

fn question(text: &str, header: &str, multi: bool, options: Vec<QuestionOption>) -> Question {
    Question {
        question: text.into(),
        header: header.into(),
        options,
        multi_select: multi,
        extra: Map::new(),
    }
}

fn ask(
    id: &str,
    minutes: u64,
    agent: Option<&str>,
    questions: Vec<Question>,
    state: QuestionState,
) -> Item {
    Item::Question {
        id: id.into(),
        at_ms: at(minutes),
        agent_id: agent.map(str::to_string),
        questions,
        state,
        answers: None,
        by: None,
        result: None,
        sent: None::<Sent>,
    }
}

fn redesign_study() -> Session {
    let transcript = vec![
        prompt(
            "p1",
            0,
            "Build the redesign prototype as a cargo example. Fake data only, no hub.",
        ),
        reply(
            "r1",
            1,
            "I'll start from the design in `docs/tui-design.md`.\n\n\
             The plan is three parts:\n\n\
             - the canned **data** (sessions, queue, notifications)\n\
             - the **style sheet** from the design's Style section\n\
             - the **shell**: left column, middle, right column\n\n\
             The transcript is drawn through `transcript_pane::Pane`, so it looks as it does today.",
        ),
        tool(
            "t1",
            2,
            "Read",
            "docs/tui-design.md",
            "250 lines",
            ToolState::Ok,
        ),
        tool(
            "t2",
            2,
            "Read",
            "crates/claude-tui/src/ui.rs",
            "1,204 lines",
            ToolState::Ok,
        ),
        tool(
            "t3",
            3,
            "Grep",
            "pub fn main_column in crates/claude-tui",
            "crates/claude-tui/src/ui.rs:178",
            ToolState::Ok,
        ),
        tool(
            "t4",
            4,
            "Write",
            "crates/claude-tui/examples/redesign/style.rs",
            "",
            ToolState::Ok,
        ),
        tool(
            "t5",
            5,
            "Bash",
            "nix develop -c cargo build -p claude-tui --example redesign",
            "Compiling claude-tui v0.1.0\nFinished `dev` profile in 41.2s",
            ToolState::Running,
        ),
        agent_call(
            "a1",
            6,
            "agent-survey",
            "explorer",
            "Survey how the session list marks states",
            Some("Sessions are marked by a spinner, a dot in a tone or a ring; see `side_ui.rs`."),
            ToolState::Ok,
        ),
        agent_call(
            "a2",
            7,
            "agent-keys",
            "reader",
            "List every key the screens bind today",
            None,
            ToolState::Running,
        ),
        summary(
            "s1",
            8,
            "Read the design and the UI helpers, wrote the style sheet and started the first build.",
        ),
        reply(
            "r2",
            9,
            "The build is running. Next I'll lay out the three columns and check them at 80 and 160 cells.",
        ),
    ];
    Session {
        name: "redesign-study",
        project: 0,
        hub: 0,
        status: Status::Running,
        model: "opus",
        branch: "worktree-redesign-study",
        context_k: 118,
        plan: vec![
            ("Scaffold and the shell", false),
            ("Keys and the palette", false),
            ("Overlays and full views", false),
            ("Answering in place", false),
            ("Renders", false),
        ],
        agents: vec![
            AgentInfo {
                id: "agent-survey",
                kind: "explorer",
                description: "Survey the session list marks",
                running: false,
                asking: false,
            },
            AgentInfo {
                id: "agent-keys",
                kind: "reader",
                description: "List the keys screens bind",
                running: true,
                asking: false,
            },
        ],
        transcript,
    }
}

fn lockview() -> Session {
    let questions = vec![
        question(
            "Where should the locks view read its data from?",
            "Source",
            false,
            vec![
                option("Lock files", "read the `workflow-lock` state directory"),
                option("The daemon", "ask `workflow-lock status` over its socket"),
                option("Both", "files first, the socket for the queue"),
            ],
        ),
        question(
            "Which columns should the table show?",
            "Columns",
            true,
            vec![
                option("Resource", "the lock's name"),
                option("Holder", "the agent or session holding it"),
                option("Waiting", "who is queued behind it"),
                option("Since", "how long it has been held"),
            ],
        ),
    ];
    let transcript = vec![
        prompt(
            "p1",
            0,
            "Plan the `lockview` slot: a view of the locks and landings, and a line in the left column.",
        ),
        reply(
            "r1",
            2,
            "The left column gets one line, `Locks  none held`, and `K` opens the full view.\n\n\
             Before I write the table I need two choices from you.",
        ),
        tool(
            "t1",
            3,
            "Read",
            "scripts/workflow-lock",
            "212 lines",
            ToolState::Ok,
        ),
        tool(
            "t2",
            3,
            "Read",
            "workflow/resources.toml",
            "14 lines",
            ToolState::Ok,
        ),
        tool(
            "t3",
            4,
            "Bash",
            "workflow-lock --status",
            "note20: free\nbuild: free",
            ToolState::Ok,
        ),
        summary(
            "s1",
            5,
            "Read the lock script and its resources; nothing is held right now.",
        ),
        ask("q1", 6, None, questions, QuestionState::Open),
    ];
    Session {
        name: "lockview",
        project: 0,
        hub: 0,
        status: Status::Waiting,
        model: "sonnet",
        branch: "lockview",
        context_k: 46,
        plan: vec![
            ("Read the lock script", true),
            ("Choose the data source", false),
            ("Draw the table", false),
        ],
        agents: Vec::new(),
        transcript,
    }
}

fn usage_backtest() -> Session {
    let transcript = vec![
        prompt(
            "p1",
            0,
            "Backtest the usage forecast against the last two weeks of readings.",
        ),
        tool(
            "t1",
            1,
            "Bash",
            "claude-usage history --days 14 --json",
            "1,344 readings",
            ToolState::Ok,
        ),
        tool(
            "t2",
            2,
            "Bash",
            "nix develop -c cargo run -p claude-usage --example backtest",
            "mean error 3.1 points, worst 9.4",
            ToolState::Ok,
        ),
        reply(
            "r1",
            4,
            "The forecast is off by **3.1 points** on average over the two weeks.\n\n\
             | Window | Mean error | Worst |\n| --- | --- | --- |\n| 5h | 2.4 | 7.8 |\n| week | 3.8 | 9.4 |\n\n\
             The worst case is the week window on Mondays, when the history is shortest.",
        ),
        prompt("p2", 6, "Good. Write that into the plan's log."),
        tool("t3", 7, "Edit", "plans/usage.md", "", ToolState::Ok),
        reply("r2", 8, "Logged under the stage 3 entry, with the table."),
    ];
    Session {
        name: "usage-backtest",
        project: 0,
        hub: 0,
        status: Status::Idle,
        model: "sonnet",
        branch: "usage-backtest",
        context_k: 71,
        plan: vec![("Run the backtest", true), ("Log the result", true)],
        agents: Vec::new(),
        transcript,
    }
}

fn list_virtual() -> Session {
    let questions = vec![question(
        "Should the list keep its rows when the data changes?",
        "Rows",
        false,
        vec![
            option("Keep", "rows stay mounted, keyed by id"),
            option("Rebuild", "drop every row and build them again"),
            option("Only the visible", "rebuild what is on screen"),
        ],
    )];
    let transcript = vec![
        prompt(
            "p1",
            0,
            "Make the virtual list reuse its rows when `count` changes.",
        ),
        reply(
            "r1",
            1,
            "I'll look at how `virtual_list` keys its rows first.",
        ),
        tool(
            "t1",
            2,
            "Read",
            "tuidom-ui/src/view/virtual_list.rs",
            "388 lines",
            ToolState::Ok,
        ),
        tool(
            "t2",
            2,
            "Grep",
            "reuse in tuidom-ui/src",
            "3 matches",
            ToolState::Ok,
        ),
        agent_call(
            "a1",
            3,
            "agent-rows",
            "explorer",
            "How do other lists decide what to keep",
            None,
            ToolState::Running,
        ),
        ask("q1", 5, Some("agent-rows"), questions, QuestionState::Open),
    ];
    Session {
        name: "list-virtual",
        project: 1,
        hub: 0,
        status: Status::Waiting,
        model: "opus",
        branch: "list-virtual",
        context_k: 38,
        plan: vec![("Read the list", true), ("Decide how rows are kept", false)],
        agents: vec![AgentInfo {
            id: "agent-rows",
            kind: "explorer",
            description: "How other lists keep rows",
            running: true,
            asking: true,
        }],
        transcript,
    }
}

fn nix_cleanup() -> Session {
    let mut transcript = vec![
        prompt("p1", 0, "Drop the old overlays from the flake."),
        tool("t1", 1, "Read", "flake.nix", "96 lines", ToolState::Ok),
        tool("t2", 2, "Edit", "flake.nix", "", ToolState::Ok),
        tool(
            "t3",
            3,
            "Bash",
            "nix flake check",
            "all checks passed",
            ToolState::Ok,
        ),
        reply(
            "r1",
            4,
            "Removed the two unused overlays; `nix flake check` passes.",
        ),
    ];
    transcript.push(Item::Notice {
        id: "n1".into(),
        at_ms: at(5),
        text: "The session ended.".into(),
    });
    Session {
        name: "nix-cleanup",
        project: 2,
        hub: 1,
        status: Status::Ended,
        model: "sonnet",
        branch: "main",
        context_k: 22,
        plan: vec![("Drop the overlays", true)],
        agents: Vec::new(),
        transcript,
    }
}

fn review_items() -> Vec<Review> {
    vec![
        Review {
            key: "redesign-study",
            kind: Kind::Decision,
            standing: Standing::Unseen,
            title: "Which look point first?",
            text: "The prototype can be reviewed after the shell or after the overlays.",
            links: vec!["briefs/redesign-study.md"],
            options: vec!["After the shell", "After the overlays", "At the end"],
            project: "claude",
            age: "4 min",
        },
        Review {
            key: "parity-close",
            kind: Kind::Done,
            standing: Standing::Unseen,
            title: "parity closed",
            text: "Six stages landed; the sixel test now waits for both images.",
            links: vec!["plans/parity.md"],
            options: Vec::new(),
            project: "claude",
            age: "1 h",
        },
        Review {
            key: "tuidom-pin",
            kind: Kind::Problem,
            standing: Standing::Open,
            title: "tuidom pin moved, two tests fail",
            text: "The list keys test fails on the new revision; the pin was put back.",
            links: vec!["briefs/tuidom-bump.md"],
            options: Vec::new(),
            project: "tuidom",
            age: "3 h",
        },
        Review {
            key: "deploy-s24",
            kind: Kind::Action,
            standing: Standing::Open,
            title: "Install the build on the tablet",
            text: "The tablet was not reachable over Wi-Fi when the batch landed.",
            links: Vec::new(),
            options: Vec::new(),
            project: "claude",
            age: "5 h",
        },
        Review {
            key: "usage-stage3",
            kind: Kind::Done,
            standing: Standing::History,
            title: "usage stage 3 landed",
            text: "The forecast backtest is in the plan's log.",
            links: vec!["plans/usage.md"],
            options: Vec::new(),
            project: "claude",
            age: "1 d",
        },
        Review {
            key: "flake-update",
            kind: Kind::Problem,
            standing: Standing::History,
            title: "flake update reverted",
            text: "The patched Claude Code no longer matched; the lock was restored.",
            links: Vec::new(),
            options: Vec::new(),
            project: "dotfiles",
            age: "1 d",
        },
    ]
}

fn notices() -> Vec<Notice> {
    vec![
        Notice {
            kind: NoticeKind::Question,
            title: "Where should the locks view read its data from?",
            session_idx: 1,
            review_idx: None,
            session: "claude › lockview",
            age: "2 min",
        },
        Notice {
            kind: NoticeKind::Turn,
            title: "Turn ended",
            session_idx: 2,
            review_idx: None,
            session: "claude › usage-backtest",
            age: "9 min",
        },
        Notice {
            kind: NoticeKind::Notify,
            title: "The build finished in 41 s",
            session_idx: 0,
            review_idx: None,
            session: "claude › redesign-study",
            age: "12 min",
        },
        Notice {
            kind: NoticeKind::Review,
            title: "Which look point first?",
            session_idx: 0,
            review_idx: Some(0),
            session: "claude › redesign-study",
            age: "14 min",
        },
        Notice {
            kind: NoticeKind::Question,
            title: "Should the list keep its rows when the data changes?",
            session_idx: 3,
            review_idx: None,
            session: "tuidom › list-virtual",
            age: "20 min",
        },
    ]
}

fn fresh() -> Session {
    Session {
        name: "new-session",
        project: 0,
        hub: 0,
        status: Status::Idle,
        model: "opus",
        branch: "main",
        context_k: 0,
        plan: Vec::new(),
        agents: Vec::new(),
        transcript: vec![Item::Notice {
            id: "n1".into(),
            at_ms: NOW_MS,
            text: "Session started. Write a message to begin.".into(),
        }],
    }
}

fn folders() -> Vec<Folder> {
    [
        ("claude", "main", 0),
        ("tuidom", "list-virtual", 1),
        ("dotfiles", "main", 2),
        ("tandem", "main", 0),
        ("notes", "main", 0),
        ("website", "redesign", 0),
    ]
    .into_iter()
    .map(|(name, branch, project)| Folder {
        name: name.into(),
        branch: branch.into(),
        project,
    })
    .collect()
}

fn commits() -> Vec<Commit> {
    let c = |lane, hash, subject, author, age, files| Commit {
        lane,
        hash,
        subject,
        author,
        age,
        files,
    };
    vec![
        c(
            "● ",
            "ee26fd9",
            "feat(tui): scaffold the redesign prototype",
            "norpie",
            "12 min",
            vec![
                ("A", "crates/claude-tui/examples/redesign/data.rs"),
                ("A", "crates/claude-tui/examples/redesign/shell.rs"),
                ("A", "crates/claude-tui/examples/redesign/style.rs"),
            ],
        ),
        c(
            "● ",
            "52f3f8f",
            "docs(redesign): say what changes from today",
            "norpie",
            "1 h",
            vec![("M", "docs/tui-design.md")],
        ),
        c(
            "│●",
            "65b5df5",
            "docs(redesign): write the survey into the brief",
            "claude",
            "2 h",
            vec![("M", "briefs/redesign-study.md")],
        ),
        c(
            "●╯",
            "ae8e029",
            "docs(parity): close the milestone, start redesign",
            "norpie",
            "5 h",
            vec![("M", "plans/PLAN.md"), ("M", "STATUS.md")],
        ),
        c(
            "● ",
            "cb4371d",
            "docs(parity): land stage 6",
            "norpie",
            "6 h",
            vec![("M", "plans/parity.md")],
        ),
        c(
            "● ",
            "cce632c",
            "test(tui): wait for both images in the sixel test",
            "claude",
            "1 d",
            vec![("M", "crates/claude-tui/tests/images.rs")],
        ),
    ]
}

fn past() -> Vec<Past> {
    vec![
        Past {
            project: 0,
            name: "parity-stage6",
            ended: "5 h ago",
        },
        Past {
            project: 0,
            name: "usage-stage3",
            ended: "1 d ago",
        },
        Past {
            project: 1,
            name: "tab-focus",
            ended: "2 d ago",
        },
        Past {
            project: 2,
            name: "flake-update",
            ended: "3 d ago",
        },
    ]
}

/// A speaker for an agent's message, for later steps' transcripts.
pub fn agent_speaker(id: &str, kind: &str) -> Speaker {
    Speaker {
        kind: SpeakerKind::Agent,
        agent_id: Some(id.into()),
        agent_type: Some(kind.into()),
        description: None,
        name: None,
    }
}
