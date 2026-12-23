//! Starting sessions: the requests a hub answers to this app alone (its roots and models, a
//! folder's listing, a new folder), matched to their replies, and this app's own starts as the hub
//! reports them.

use claude_hub::protocol::{
    ClientMsg, GitDiffRef, ServerMsg, StartInfo, StartStatus, ToolImageRef,
};
use serde::Serialize;

use crate::backends;

/// This app's starts kept per hub, the oldest dropped first.
const KEPT: usize = 16;

/// A request whose reply goes to this app alone and carries no id: the reply is known by what it
/// echoes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Want {
    Roots,
    Folder {
        root: String,
        path: String,
    },
    Created {
        root: String,
        path: String,
        name: String,
    },
    Projects,
    ProjectSessions {
        root: String,
        path: String,
    },
    SlashCommands {
        session_id: String,
    },
    Image {
        path: String,
    },
    ToolImage(ToolImageRef),
    QueueFile {
        item_id: String,
        index: u32,
        offset: u64,
    },
    GitLog {
        session_id: String,
        agent_id: Option<String>,
        skip: u32,
        /// Empty for a first page.
        tips: Vec<String>,
        limit: Option<u32>,
    },
    GitCommit {
        session_id: String,
        agent_id: Option<String>,
        oid: String,
    },
    GitStatus {
        session_id: String,
        agent_id: Option<String>,
    },
    GitDiff(GitDiffRef),
}

impl Want {
    pub fn msg(&self) -> ClientMsg {
        match self.clone() {
            Want::Roots => ClientMsg::Roots,
            Want::Folder { root, path } => ClientMsg::Folder { root, path },
            Want::Created { root, path, name } => ClientMsg::CreateFolder { root, path, name },
            Want::Projects => ClientMsg::Projects,
            Want::ProjectSessions { root, path } => ClientMsg::ProjectSessions { root, path },
            Want::SlashCommands { session_id } => ClientMsg::SlashCommands { session_id },
            Want::Image { path } => ClientMsg::Image { path },
            Want::ToolImage(tool) => ClientMsg::ToolImage(tool),
            Want::QueueFile {
                item_id,
                index,
                offset,
            } => ClientMsg::QueueFile {
                item_id,
                index,
                offset,
            },
            Want::GitLog {
                session_id,
                agent_id,
                skip,
                tips,
                limit,
            } => ClientMsg::GitLog {
                session_id,
                agent_id,
                skip,
                tips,
                limit,
            },
            Want::GitCommit {
                session_id,
                agent_id,
                oid,
            } => ClientMsg::GitCommit {
                session_id,
                agent_id,
                oid,
            },
            Want::GitStatus {
                session_id,
                agent_id,
            } => ClientMsg::GitStatus {
                session_id,
                agent_id,
            },
            Want::GitDiff(diff) => ClientMsg::GitDiff(diff),
        }
    }

    pub fn answered_by(&self, msg: &ServerMsg) -> bool {
        match (self, msg) {
            (Want::Roots, ServerMsg::Roots(_)) => true,
            (Want::Folder { root, path }, ServerMsg::Folder(l)) => {
                l.root == *root && l.path == *path
            }
            (Want::Created { root, path, name }, ServerMsg::FolderCreated(c)) => {
                c.root == *root && c.path == *path && c.name == *name
            }
            (Want::Projects, ServerMsg::Projects(_)) => true,
            (Want::ProjectSessions { root, path }, ServerMsg::ProjectSessions(p)) => {
                p.root == *root && p.path == *path
            }
            (Want::SlashCommands { session_id }, ServerMsg::SlashCommands(l)) => {
                l.session_id == *session_id
            }
            (Want::Image { path }, ServerMsg::Image(i)) => i.tool.is_none() && i.path == *path,
            (Want::ToolImage(tool), ServerMsg::Image(i)) => i.tool.as_ref() == Some(tool),
            (
                Want::QueueFile {
                    item_id,
                    index,
                    offset,
                },
                ServerMsg::QueueFile(c),
            ) => c.item_id == *item_id && c.index == *index && c.offset == *offset,
            // A first page's reply carries the tips the hub chose, so they are compared only
            // when the request named them.
            (
                Want::GitLog {
                    session_id,
                    agent_id,
                    skip,
                    tips,
                    ..
                },
                ServerMsg::GitLog(p),
            ) => {
                p.session_id == *session_id
                    && p.agent_id == *agent_id
                    && p.skip == *skip
                    && (tips.is_empty() || p.tips == *tips)
            }
            (
                Want::GitCommit {
                    session_id,
                    agent_id,
                    oid,
                },
                ServerMsg::GitCommit(c),
            ) => c.session_id == *session_id && c.agent_id == *agent_id && c.oid == *oid,
            (
                Want::GitStatus {
                    session_id,
                    agent_id,
                },
                ServerMsg::GitStatus(st),
            ) => st.session_id == *session_id && st.agent_id == *agent_id,
            (Want::GitDiff(diff), ServerMsg::GitDiff(d)) => d.diff == *diff,
            _ => false,
        }
    }
}

/// Where one of this app's starts stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartState {
    /// Sent; the hub hasn't answered yet.
    Sending,
    Starting,
    Launched,
    Ready,
    Failed,
    /// The hub restarted before the start settled, so it no longer knows it. The session still
    /// shows on the board if it came up.
    Lost,
}

#[derive(Debug, Clone)]
struct OwnStart {
    start_id: String,
    /// Sent as `StartOrchestrator`, which names no folder.
    orchestrator: bool,
    root: String,
    path: String,
    model: Option<String>,
    agent: Option<String>,
    /// The past session it resumes.
    resume: Option<String>,
    /// None: Claude.
    backend: Option<String>,
    sent_ms: u64,
    /// The hub run it was sent to; None when not known.
    run_id: Option<String>,
    /// The hub's last word on it.
    info: Option<StartInfo>,
    lost: bool,
}

impl OwnStart {
    fn state(&self) -> StartState {
        if self.lost {
            return StartState::Lost;
        }
        match self.info.as_ref().map(|i| i.status) {
            None => StartState::Sending,
            Some(StartStatus::Starting) => StartState::Starting,
            Some(StartStatus::Launched) => StartState::Launched,
            Some(StartStatus::Ready) => StartState::Ready,
            Some(StartStatus::Failed) => StartState::Failed,
        }
    }

    /// Nothing more will come of it: ready, lost, or failed for good. A start that failed for
    /// want of a hello, or waits on the trust dialog, turns ready if the session comes up.
    fn settled(&self) -> bool {
        match self.state() {
            StartState::Ready | StartState::Lost => true,
            StartState::Failed => !matches!(
                self.info.as_ref().and_then(|i| i.reason.as_deref()),
                Some("untrusted" | "no_hello")
            ),
            _ => false,
        }
    }

    fn msg(&self) -> ClientMsg {
        if self.orchestrator {
            return ClientMsg::StartOrchestrator {
                start_id: self.start_id.clone(),
            };
        }
        ClientMsg::Start {
            backend: self.backend.clone(),
            start_id: self.start_id.clone(),
            root: self.root.clone(),
            path: self.path.clone(),
            model: self.model.clone(),
            agent: self.agent.clone(),
            resume: self.resume.clone(),
        }
    }
}

/// One of this app's starts as the page gets it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StartView {
    pub hub_id: String,
    pub start_id: String,
    /// A start of the machine's orchestrator.
    pub orchestrator: bool,
    /// An orchestrator's is empty until the hub has answered.
    pub root: String,
    pub path: String,
    pub model: Option<String>,
    pub agent: Option<String>,
    pub resume: Option<String>,
    /// None: Claude.
    pub backend: Option<String>,
    pub state: StartState,
    pub session_id: Option<String>,
    pub tmux_pane: Option<String>,
    pub reason: Option<String>,
    pub output: Option<String>,
    /// The hub answered claude's trust dialog for the folder.
    pub trusted: bool,
    /// Its session is on the board, so its transcript can open.
    pub on_board: bool,
    pub sent_ms: u64,
}

/// This app's starts on one hub.
#[derive(Debug, Default)]
pub struct Starts {
    list: Vec<OwnStart>,
    /// The hub run the connection is on.
    run_id: Option<String>,
}

impl Starts {
    /// Notes a start about to be sent and returns its message.
    #[allow(clippy::too_many_arguments)]
    pub fn sending(
        &mut self,
        start_id: &str,
        root: &str,
        path: &str,
        model: Option<String>,
        agent: Option<String>,
        resume: Option<String>,
        now_ms: u64,
    ) -> ClientMsg {
        self.add(OwnStart {
            start_id: start_id.to_string(),
            orchestrator: false,
            root: root.to_string(),
            path: path.to_string(),
            model,
            agent,
            resume,
            backend: None,
            sent_ms: now_ms,
            run_id: self.run_id.clone(),
            info: None,
            lost: false,
        })
    }

    /// Notes a start of the orchestrator about to be sent and returns its message.
    pub fn sending_orchestrator(&mut self, start_id: &str, now_ms: u64) -> ClientMsg {
        self.add(OwnStart {
            start_id: start_id.to_string(),
            orchestrator: true,
            root: String::new(),
            path: String::new(),
            model: None,
            agent: Some("orchestrator".to_string()),
            resume: None,
            backend: None,
            sent_ms: now_ms,
            run_id: self.run_id.clone(),
            info: None,
            lost: false,
        })
    }

    fn add(&mut self, start: OwnStart) -> ClientMsg {
        let msg = start.msg();
        self.list.push(start);
        while self.list.len() > KEPT {
            let drop = self.list.iter().position(OwnStart::settled).unwrap_or(0);
            self.list.remove(drop);
        }
        msg
    }

    /// Names the backend of a start about to be sent, and returns its message anew; None when
    /// there is no such start.
    pub fn on_backend(&mut self, start_id: &str, backend: &str) -> Option<ClientMsg> {
        let start = self.list.iter_mut().find(|s| s.start_id == start_id)?;
        start.backend = Some(backend.to_string());
        Some(start.msg())
    }

    /// The start couldn't be handed to the connection.
    pub fn not_sent(&mut self, start_id: &str) {
        self.list.retain(|s| s.start_id != start_id);
    }

    /// Takes the hub's word on a start; false when it isn't one of this app's or is older than
    /// the word held.
    pub fn apply(&mut self, info: &StartInfo) -> bool {
        let Some(start) = self.list.iter_mut().find(|s| s.start_id == info.start_id) else {
            return false;
        };
        if start
            .info
            .as_ref()
            .is_some_and(|held| held.updated_ms > info.updated_ms)
        {
            return false;
        }
        // An answer to a start sent again after a restart comes from the new run: it was started
        // there, so it isn't lost.
        start.lost = false;
        start.info = Some(info.clone());
        true
    }

    /// The connection logged in to the hub run `run_id`. Returns the starts to send again: the
    /// hub doesn't replay starts, and answers a repeated id with its state. One sent to an earlier
    /// run is lost instead, since sending it again would start a second session.
    pub fn logged_in(&mut self, run_id: &str) -> Vec<ClientMsg> {
        self.run_id = Some(run_id.to_string());
        let mut again = Vec::new();
        for start in &mut self.list {
            if start.settled() {
                // A session that isn't Claude's ended with the hub that ran it.
                start.lost |= start.run_id.as_deref() != Some(run_id)
                    && start.state() == StartState::Ready
                    && backends::other(start.backend.as_deref()).is_some();
                continue;
            }
            if start.run_id.as_deref() == Some(run_id) {
                again.push(start.msg());
            } else {
                start.lost = true;
            }
        }
        again
    }

    /// The run a fresh pairing's connection is on.
    pub fn set_run(&mut self, run_id: &str) {
        self.run_id = Some(run_id.to_string());
    }

    /// The starts, oldest first. `on_board` says whether a session is on the board.
    pub fn views(&self, hub_id: &str, on_board: impl Fn(&str) -> bool) -> Vec<StartView> {
        self.list
            .iter()
            .map(|s| {
                let info = s.info.as_ref();
                let session_id = info.and_then(|i| i.session_id.clone());
                StartView {
                    hub_id: hub_id.to_string(),
                    start_id: s.start_id.clone(),
                    orchestrator: s.orchestrator,
                    root: info
                        .filter(|_| s.orchestrator)
                        .map_or_else(|| s.root.clone(), |i| i.root.clone()),
                    path: s.path.clone(),
                    model: s.model.clone(),
                    agent: s.agent.clone(),
                    resume: s.resume.clone(),
                    backend: s.backend.clone(),
                    state: s.state(),
                    on_board: session_id.as_deref().is_some_and(&on_board),
                    session_id,
                    tmux_pane: info.and_then(|i| i.tmux_pane.clone()),
                    reason: info.and_then(|i| i.reason.clone()),
                    output: info.and_then(|i| i.output.clone()),
                    trusted: info.is_some_and(|i| i.trusted),
                    sent_ms: s.sent_ms,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_start_is_lost_with_the_hub_that_ran_its_session() {
        let mut starts = Starts::default();
        starts.set_run("one");
        for (id, backend) in [("codex", Some("codex")), ("claude", None)] {
            starts.sending(id, "/r", "p", None, None, None, 1);
            if let Some(backend) = backend {
                starts.on_backend(id, backend);
            }
            starts.apply(&info(id, StartStatus::Ready, 2));
        }
        let states = |starts: &Starts| -> Vec<StartState> {
            starts
                .views("h", |_| false)
                .into_iter()
                .map(|v| v.state)
                .collect()
        };
        assert!(starts.logged_in("one").is_empty());
        assert_eq!(states(&starts), [StartState::Ready, StartState::Ready]);
        assert!(starts.logged_in("two").is_empty());
        assert_eq!(states(&starts), [StartState::Lost, StartState::Ready]);
    }

    fn info(id: &str, status: StartStatus, updated_ms: u64) -> StartInfo {
        StartInfo {
            backend: None,
            start_id: id.into(),
            root: "/r".into(),
            path: "p".into(),
            model: Some("haiku".into()),
            resume: None,
            agent: None,
            status,
            session_id: Some(format!("sess-{id}")),
            tmux_pane: (status != StartStatus::Starting).then(|| "%3".into()),
            reason: None,
            output: None,
            trusted: false,
            by: Some("phone".into()),
            sent_ms: 1,
            updated_ms,
        }
    }

    fn failed(id: &str, reason: &str, updated_ms: u64) -> StartInfo {
        StartInfo {
            reason: Some(reason.into()),
            output: Some("pane".into()),
            ..info(id, StartStatus::Failed, updated_ms)
        }
    }

    fn states(starts: &Starts) -> Vec<StartState> {
        starts
            .views("h", |_| false)
            .into_iter()
            .map(|v| v.state)
            .collect()
    }

    #[test]
    fn a_start_follows_the_hubs_word() {
        let mut starts = Starts::default();
        starts.set_run("run1");
        let msg = starts.sending("s1", "/r", "p", Some("haiku".into()), None, None, 5);
        assert!(matches!(msg, ClientMsg::Start { ref start_id, .. } if start_id == "s1"));
        assert_eq!(states(&starts), [StartState::Sending]);

        assert!(starts.apply(&info("s1", StartStatus::Starting, 10)));
        assert!(starts.apply(&StartInfo {
            trusted: true,
            ..info("s1", StartStatus::Launched, 20)
        }));
        assert!(
            !starts.apply(&info("s1", StartStatus::Starting, 15)),
            "an older word is ignored"
        );
        assert!(
            !starts.apply(&info("other", StartStatus::Ready, 30)),
            "another client's start"
        );
        let view = &starts.views("h", |_| false)[0];
        assert_eq!(view.state, StartState::Launched);
        assert_eq!(view.tmux_pane.as_deref(), Some("%3"));
        assert!(view.trusted);
        assert_eq!(view.session_id.as_deref(), Some("sess-s1"));
        assert!(!view.on_board);
        assert!(starts.views("h", |id| id == "sess-s1")[0].on_board);

        assert!(starts.apply(&info("s1", StartStatus::Ready, 30)));
        assert_eq!(states(&starts), [StartState::Ready]);
    }

    #[test]
    fn unsettled_starts_are_sent_again_to_the_same_run_and_lost_after_a_restart() {
        let mut starts = Starts::default();
        starts.set_run("run1");
        starts.sending("ready", "/r", "", None, None, None, 1);
        starts.sending("refused", "/r", "", None, None, None, 1);
        starts.sending("untrusted", "/r", "", None, None, None, 1);
        starts.sending("launched", "/r", "", None, None, None, 1);
        starts.sending("unheard", "/r", "", None, None, None, 1);
        starts.apply(&info("ready", StartStatus::Ready, 2));
        starts.apply(&failed("refused", "unknown_model", 2));
        starts.apply(&failed("untrusted", "untrusted", 2));
        starts.apply(&info("launched", StartStatus::Launched, 2));

        let ids = |msgs: Vec<ClientMsg>| -> Vec<String> {
            msgs.into_iter()
                .map(|m| match m {
                    ClientMsg::Start { start_id, .. } => start_id,
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(
            ids(starts.logged_in("run1")),
            ["untrusted", "launched", "unheard"]
        );

        // A new run: none is sent again, since the hub would start them a second time.
        assert!(starts.logged_in("run2").is_empty());
        assert_eq!(
            states(&starts),
            [
                StartState::Ready,
                StartState::Failed,
                StartState::Lost,
                StartState::Lost,
                StartState::Lost
            ]
        );
        assert!(starts.logged_in("run2").is_empty(), "lost stays lost");

        // One sent to the new run is sent again to it.
        starts.sending("new", "/r", "", None, None, None, 3);
        assert_eq!(ids(starts.logged_in("run2")), ["new"]);
    }

    #[test]
    fn an_orchestrator_start_is_sent_again_as_itself_and_running_settles_it() {
        let mut starts = Starts::default();
        starts.set_run("run1");
        let msg = starts.sending_orchestrator("o1", 1);
        let wanted = ClientMsg::StartOrchestrator {
            start_id: "o1".into(),
        };
        assert_eq!(msg, wanted);
        let view = &starts.views("h", |_| false)[0];
        assert!(view.orchestrator);
        assert_eq!(
            (view.root.as_str(), view.agent.as_deref()),
            ("", Some("orchestrator"))
        );
        assert_eq!(starts.logged_in("run1"), [wanted]);

        starts.apply(&failed("o1", "running", 2));
        let view = &starts.views("h", |_| false)[0];
        assert_eq!(view.root, "/r", "the hub's");
        assert_eq!(view.session_id.as_deref(), Some("sess-o1"));
        assert!(starts.logged_in("run1").is_empty(), "settled");
        assert!(starts.logged_in("run2").is_empty());
        assert_eq!(states(&starts), [StartState::Failed]);
    }

    #[test]
    fn a_start_on_a_backend_is_sent_again_on_it() {
        let mut starts = Starts::default();
        starts.set_run("run1");
        starts.sending("s1", "/r", "", None, None, None, 1);
        let msg = starts.on_backend("s1", "codex").unwrap();
        let backend = |msg: &ClientMsg| match msg {
            ClientMsg::Start { backend, .. } => backend.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(backend(&msg).as_deref(), Some("codex"));
        let again = starts.logged_in("run1");
        assert_eq!(backend(&again[0]).as_deref(), Some("codex"));
        assert_eq!(
            starts.views("h", |_| false)[0].backend.as_deref(),
            Some("codex")
        );
        assert_eq!(starts.on_backend("none", "codex"), None);
    }

    #[test]
    fn a_start_not_handed_over_is_forgotten_and_old_settled_ones_go_first() {
        let mut starts = Starts::default();
        starts.sending("gone", "/r", "", None, None, None, 1);
        starts.not_sent("gone");
        assert!(starts.views("h", |_| false).is_empty());

        starts.sending("open", "/r", "", None, None, None, 1);
        for n in 0..KEPT {
            let id = format!("done{n}");
            starts.sending(&id, "/r", "", None, None, None, 2);
            starts.apply(&info(&id, StartStatus::Ready, 3));
        }
        let views = starts.views("h", |_| false);
        assert_eq!(views.len(), KEPT);
        assert_eq!(views[0].start_id, "open", "the unsettled one is kept");
        assert_eq!(views[1].start_id, "done1");
    }
}
