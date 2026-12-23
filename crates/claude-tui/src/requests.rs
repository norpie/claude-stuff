//! Requests to one hub whose reply goes to this client alone and carries no id (a folder's
//! listing, the slash commands, a git log): each is matched to its reply by what the reply echoes.
//! Pure.

use claude_hub::protocol::{ClientMsg, ServerMsg};
use claude_transcript::starts::Want;

/// How long a request is waited on.
pub const TIMEOUT_MS: u64 = 20_000;

/// What a request has come to.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Waiting,
    Answered(Box<ServerMsg>),
    /// `no_answer` after the timeout, `disconnected` when the connection dropped.
    Failed(String),
}

#[derive(Debug)]
struct Entry {
    want: Want,
    reply: Reply,
    /// When it was sent, or answered.
    at_ms: u64,
}

#[derive(Debug, Default)]
pub struct Requests {
    list: Vec<Entry>,
    /// The latest time `ask` or `expire` was given: an answer is stamped with it, since the
    /// message that answers carries no clock.
    seen_ms: u64,
}

impl Requests {
    /// Starts a request and returns its message. None while the same request waits (under 20 s),
    /// or when it was answered less than `fresh_ms` ago and the caller passed one.
    pub fn ask(&mut self, want: Want, now_ms: u64, fresh_ms: Option<u64>) -> Option<ClientMsg> {
        self.seen_ms = self.seen_ms.max(now_ms);
        if let Some(entry) = self.list.iter_mut().find(|e| e.want == want) {
            let age = now_ms.saturating_sub(entry.at_ms);
            let hold = match &entry.reply {
                Reply::Waiting => age < TIMEOUT_MS,
                Reply::Answered(_) => fresh_ms.is_some_and(|fresh| age < fresh),
                Reply::Failed(_) => false,
            };
            if hold {
                return None;
            }
            entry.reply = Reply::Waiting;
            entry.at_ms = now_ms;
            return Some(want.msg());
        }
        let msg = want.msg();
        self.list.push(Entry {
            want,
            reply: Reply::Waiting,
            at_ms: now_ms,
        });
        Some(msg)
    }

    /// Hands a message to the oldest waiting request it answers. False when it answers none.
    pub fn apply(&mut self, msg: &ServerMsg) -> bool {
        let seen = self.seen_ms;
        let Some(entry) = self
            .list
            .iter_mut()
            .find(|e| e.reply == Reply::Waiting && e.want.answered_by(msg))
        else {
            return false;
        };
        entry.reply = Reply::Answered(Box::new(msg.clone()));
        entry.at_ms = seen;
        true
    }

    /// Fails the requests that have waited 20 s. Returns whether any did.
    pub fn expire(&mut self, now_ms: u64) -> bool {
        self.seen_ms = self.seen_ms.max(now_ms);
        let mut changed = false;
        for e in &mut self.list {
            if e.reply == Reply::Waiting && now_ms.saturating_sub(e.at_ms) >= TIMEOUT_MS {
                e.reply = Reply::Failed("no_answer".into());
                changed = true;
            }
        }
        changed
    }

    /// The connection dropped: no request out will be answered.
    pub fn lost(&mut self) -> bool {
        let mut changed = false;
        for e in &mut self.list {
            if e.reply == Reply::Waiting {
                e.reply = Reply::Failed("disconnected".into());
                changed = true;
            }
        }
        changed
    }

    /// Drops a request and its reply, so that it is asked anew when it is next needed.
    pub fn forget(&mut self, want: &Want) {
        self.list.retain(|e| e.want != *want);
    }

    pub fn get(&self, want: &Want) -> Option<&Reply> {
        self.list.iter().find(|e| e.want == *want).map(|e| &e.reply)
    }
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::FolderListing;

    use super::*;

    fn folder(path: &str) -> Want {
        Want::Folder {
            root: "/r".into(),
            path: path.into(),
        }
    }

    fn listing(path: &str) -> ServerMsg {
        ServerMsg::Folder(FolderListing {
            root: "/r".into(),
            path: path.into(),
            folders: Vec::new(),
            git: false,
            branch: None,
            agents: Vec::new(),
            reason: None,
        })
    }

    #[test]
    fn a_request_waits_once_and_its_reply_answers_it() {
        let mut r = Requests::default();
        assert_eq!(r.ask(folder("a"), 0, None), Some(folder("a").msg()));
        assert_eq!(r.get(&folder("a")), Some(&Reply::Waiting));
        assert_eq!(r.ask(folder("a"), 5_000, None), None, "same want waiting");
        assert!(r.ask(folder("b"), 5_000, None).is_some(), "another want");
        assert!(!r.apply(&listing("zzz")), "echoes another folder");
        assert!(r.apply(&listing("a")));
        assert_eq!(
            r.get(&folder("a")),
            Some(&Reply::Answered(Box::new(listing("a"))))
        );
        assert_eq!(r.get(&folder("b")), Some(&Reply::Waiting));
        assert!(!r.apply(&listing("a")), "answered once");
    }

    #[test]
    fn an_answered_request_is_asked_again_only_when_stale() {
        let mut r = Requests::default();
        r.ask(folder("a"), 1_000, Some(10_000));
        r.apply(&listing("a"));
        assert_eq!(r.ask(folder("a"), 5_000, Some(10_000)), None, "fresh");
        assert!(r.ask(folder("a"), 11_000, Some(10_000)).is_some(), "stale");
        assert_eq!(r.get(&folder("a")), Some(&Reply::Waiting));
        r.apply(&listing("a"));
        assert!(
            r.ask(folder("a"), 12_000, None).is_some(),
            "no freshness given"
        );
    }

    #[test]
    fn a_request_unanswered_for_twenty_seconds_fails_and_can_be_asked_again() {
        let mut r = Requests::default();
        r.ask(folder("a"), 0, None);
        assert!(!r.expire(19_000));
        assert_eq!(r.get(&folder("a")), Some(&Reply::Waiting));
        assert!(r.expire(20_000));
        assert_eq!(
            r.get(&folder("a")),
            Some(&Reply::Failed("no_answer".into()))
        );
        assert!(!r.expire(40_000), "nothing waits");
        assert!(r.ask(folder("a"), 41_000, None).is_some());
        assert_eq!(r.get(&folder("a")), Some(&Reply::Waiting));
    }

    #[test]
    fn a_waiting_request_asked_again_after_twenty_seconds_is_sent_again() {
        let mut r = Requests::default();
        r.ask(folder("a"), 0, None);
        assert!(r.ask(folder("a"), 20_000, None).is_some());
    }

    #[test]
    fn a_disconnect_fails_what_waits_and_keeps_answers() {
        let mut r = Requests::default();
        r.ask(folder("a"), 0, None);
        r.ask(folder("b"), 0, None);
        r.apply(&listing("b"));
        assert!(r.lost());
        assert_eq!(
            r.get(&folder("a")),
            Some(&Reply::Failed("disconnected".into()))
        );
        assert_eq!(
            r.get(&folder("b")),
            Some(&Reply::Answered(Box::new(listing("b"))))
        );
        assert!(!r.lost());
    }

    #[test]
    fn two_equal_requests_are_one() {
        let mut r = Requests::default();
        r.ask(Want::Roots, 0, None);
        assert_eq!(r.ask(Want::Roots, 1, None), None);
        assert_eq!(r.get(&Want::Roots), Some(&Reply::Waiting));
        assert_eq!(r.get(&Want::Projects), None);
    }
}
