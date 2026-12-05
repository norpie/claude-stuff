//! Starting sessions: the requests a hub answers to this app alone (its roots and models, a
//! folder's listing, a new folder), matched to their replies, and this app's own starts as the hub
//! reports them.

use claude_hub::protocol::{
    ClientMsg, GitDiffRef, ServerMsg, StartInfo, StartStatus, ToolImageRef,
};
use serde::Serialize;
use tokio::sync::oneshot;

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

    fn answered_by(&self, msg: &ServerMsg) -> bool {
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

/// Requests sent and not yet answered.
#[derive(Debug, Default)]
pub struct Waiting {
    waiters: Vec<(Want, oneshot::Sender<ServerMsg>)>,
}

impl Waiting {
    pub fn add(&mut self, want: Want) -> oneshot::Receiver<ServerMsg> {
        self.waiters.retain(|(_, tx)| !tx.is_closed());
        let (tx, rx) = oneshot::channel();
        self.waiters.push((want, tx));
        rx
    }

    /// Hands a reply to the oldest request it answers. False when it answers none.
    pub fn answer(&mut self, msg: &ServerMsg) -> bool {
        let Some(i) = self
            .waiters
            .iter()
            .position(|(want, tx)| !tx.is_closed() && want.answered_by(msg))
        else {
            return false;
        };
        let (_, tx) = self.waiters.remove(i);
        let _ = tx.send(msg.clone());
        true
    }

    /// The connection dropped: no request out will be answered.
    pub fn clear(&mut self) {
        self.waiters.clear();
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
    root: String,
    path: String,
    model: Option<String>,
    agent: Option<String>,
    /// The past session it resumes.
    resume: Option<String>,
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
        ClientMsg::Start {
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
    pub root: String,
    pub path: String,
    pub model: Option<String>,
    pub agent: Option<String>,
    pub resume: Option<String>,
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
        let start = OwnStart {
            start_id: start_id.to_string(),
            root: root.to_string(),
            path: path.to_string(),
            model,
            agent,
            resume,
            sent_ms: now_ms,
            run_id: self.run_id.clone(),
            info: None,
            lost: false,
        };
        let msg = start.msg();
        self.list.push(start);
        while self.list.len() > KEPT {
            let drop = self.list.iter().position(OwnStart::settled).unwrap_or(0);
            self.list.remove(drop);
        }
        msg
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
                    root: s.root.clone(),
                    path: s.path.clone(),
                    model: s.model.clone(),
                    agent: s.agent.clone(),
                    resume: s.resume.clone(),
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
    use claude_hub::protocol::{
        FolderCreated, FolderListing, GitCommitInfo, GitDiffSource, GitDiffText, GitLogPage,
        GitStatusInfo, StartOptions,
    };

    fn info(id: &str, status: StartStatus, updated_ms: u64) -> StartInfo {
        StartInfo {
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

    fn listing(root: &str, path: &str) -> ServerMsg {
        ServerMsg::Folder(FolderListing {
            root: root.into(),
            path: path.into(),
            folders: Vec::new(),
            git: false,
            branch: None,
            agents: Vec::new(),
            reason: None,
        })
    }

    #[test]
    fn replies_go_to_the_request_they_echo() {
        let mut waiting = Waiting::default();
        let mut a = waiting.add(Want::Folder {
            root: "/r".into(),
            path: "a".into(),
        });
        let mut b = waiting.add(Want::Folder {
            root: "/r".into(),
            path: "b".into(),
        });
        let mut made = waiting.add(Want::Created {
            root: "/r".into(),
            path: "".into(),
            name: "new".into(),
        });
        let mut roots = waiting.add(Want::Roots);

        assert!(waiting.answer(&listing("/r", "b")));
        assert!(matches!(b.try_recv(), Ok(ServerMsg::Folder(l)) if l.path == "b"));
        assert!(a.try_recv().is_err(), "a has no answer yet");
        assert!(!waiting.answer(&listing("/other", "a")), "another root");
        assert!(!waiting.answer(&ServerMsg::FolderCreated(FolderCreated {
            root: "/r".into(),
            path: "".into(),
            name: "other".into(),
            reason: None,
        })));
        assert!(waiting.answer(&ServerMsg::FolderCreated(FolderCreated {
            root: "/r".into(),
            path: "".into(),
            name: "new".into(),
            reason: Some("exists".into()),
        })));
        assert!(
            matches!(made.try_recv(), Ok(ServerMsg::FolderCreated(c)) if c.reason.as_deref() == Some("exists"))
        );
        let options = ServerMsg::Roots(StartOptions {
            roots: vec!["/r".into()],
            models: vec!["haiku".into()],
            default_model: None,
        });
        assert!(waiting.answer(&options));
        assert!(roots.try_recv().is_ok());
        assert!(!waiting.answer(&options), "answered once");

        // A dropped connection ends the waits; a page that gave up leaves no waiter behind.
        waiting.clear();
        assert!(matches!(
            a.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        let gave_up = waiting.add(Want::Roots);
        drop(gave_up);
        assert!(!waiting.answer(&options));
    }

    fn log_page(agent: Option<&str>, skip: u32, tips: &[&str]) -> ServerMsg {
        ServerMsg::GitLog(GitLogPage {
            session_id: "s".into(),
            agent_id: agent.map(String::from),
            skip,
            tips: tips.iter().map(|t| t.to_string()).collect(),
            folder: None,
            head: None,
            commits: Vec::new(),
            more: false,
            reason: None,
        })
    }

    fn diff_ref(agent: Option<&str>, oid: &str, path: &str) -> GitDiffRef {
        GitDiffRef {
            session_id: "s".into(),
            agent_id: agent.map(String::from),
            source: GitDiffSource::Commit,
            oid: Some(oid.into()),
            path: path.into(),
            old_path: None,
        }
    }

    #[test]
    fn git_replies_match_on_everything_they_echo() {
        let mut waiting = Waiting::default();
        let first = |agent: Option<&str>, skip, tips: &[&str]| Want::GitLog {
            session_id: "s".into(),
            agent_id: agent.map(String::from),
            skip,
            tips: tips.iter().map(|t| t.to_string()).collect(),
            limit: Some(3),
        };
        let mut a = waiting.add(first(None, 0, &[]));
        assert!(
            !waiting.answer(&log_page(Some("ag"), 0, &["t"])),
            "another agent"
        );
        assert!(!waiting.answer(&log_page(None, 3, &["t"])), "another skip");
        assert!(
            waiting.answer(&log_page(None, 0, &["t"])),
            "the hub chose the tips"
        );
        assert!(a.try_recv().is_ok());

        let mut next = waiting.add(first(None, 3, &["t"]));
        assert!(!waiting.answer(&log_page(None, 3, &["u"])), "other tips");
        assert!(waiting.answer(&log_page(None, 3, &["t"])));
        assert!(next.try_recv().is_ok());

        let commit = |agent: Option<&str>, oid: &str| {
            ServerMsg::GitCommit(GitCommitInfo {
                session_id: "s".into(),
                agent_id: agent.map(String::from),
                oid: oid.into(),
                folder: None,
                commit: None,
                committer: None,
                committer_time_ms: None,
                message: String::new(),
                files: Vec::new(),
                files_cut: false,
                reason: None,
            })
        };
        let mut c = waiting.add(Want::GitCommit {
            session_id: "s".into(),
            agent_id: None,
            oid: "abc".into(),
        });
        assert!(!waiting.answer(&commit(None, "abd")), "another oid");
        assert!(!waiting.answer(&commit(Some("ag"), "abc")), "another agent");
        assert!(waiting.answer(&commit(None, "abc")));
        assert!(c.try_recv().is_ok());

        let status = |agent: Option<&str>| {
            ServerMsg::GitStatus(GitStatusInfo {
                session_id: "s".into(),
                agent_id: agent.map(String::from),
                folder: None,
                branch: None,
                oid: None,
                upstream: None,
                ahead: None,
                behind: None,
                staged: Vec::new(),
                unstaged: Vec::new(),
                untracked: Vec::new(),
                files_cut: false,
                reason: None,
            })
        };
        let mut st = waiting.add(Want::GitStatus {
            session_id: "s".into(),
            agent_id: Some("ag".into()),
        });
        assert!(!waiting.answer(&status(None)));
        assert!(waiting.answer(&status(Some("ag"))));
        assert!(st.try_recv().is_ok());

        let text = |diff: GitDiffRef| {
            ServerMsg::GitDiff(GitDiffText {
                diff,
                folder: None,
                text: String::new(),
                lines: 0,
                cut: false,
                binary: false,
                reason: None,
            })
        };
        let mut d = waiting.add(Want::GitDiff(diff_ref(None, "abc", "a.rs")));
        assert!(
            !waiting.answer(&text(diff_ref(None, "abc", "b.rs"))),
            "another path"
        );
        assert!(
            !waiting.answer(&text(diff_ref(None, "abd", "a.rs"))),
            "another oid"
        );
        assert!(!waiting.answer(&text(diff_ref(Some("ag"), "abc", "a.rs"))));
        assert!(waiting.answer(&text(diff_ref(None, "abc", "a.rs"))));
        assert!(d.try_recv().is_ok());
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
