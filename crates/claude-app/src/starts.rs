//! Requests waiting for their replies. The matching rules and this app's own starts live in
//! `claude_transcript::starts`.

use claude_hub::protocol::ServerMsg;
use tokio::sync::oneshot;

pub use claude_transcript::starts::*;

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

#[cfg(test)]
mod tests {
    use super::*;
    use claude_hub::protocol::{
        FolderCreated, FolderListing, GitCommitInfo, GitDiffRef, GitDiffSource, GitDiffText,
        GitLogPage, GitStatusInfo, StartOptions,
    };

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
            backends: Vec::new(),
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
}
