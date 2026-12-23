//! What the app shows as Android notifications: the hub's notifications turned into posts and
//! cancels, and the set already shown, kept on disk so a restart neither shows one twice nor loses
//! track of one that went while the app was away.

use std::path::{Path, PathBuf};

use claude_hub::protocol::{Event, Notification, NotificationKind, ServerMsg};
use serde::{Deserialize, Serialize};

/// Shown notifications kept, the oldest dropped first.
const KEPT: usize = 200;

/// The longest question a notification answers.
const MAX_ANSWERED_TEXT: usize = 300;
/// The most answer buttons Android shows on a notification.
const MAX_BUTTONS: usize = 3;

/// The link of a notification that opens the review queue.
pub const QUEUE_LINK: &str = "claude-app://queue";

/// The tag of the one notification that counts what waited through the quiet hours.
pub const QUIET_TAG: &str = "queue/quiet";

/// One Android notification, as the plugin draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Post {
    /// `<hub_id>/<notification_id>`: the Android notification's tag.
    pub tag: String,
    pub hub_id: String,
    pub session_id: String,
    pub notification_id: String,
    /// `question`, `turn`, `notify` or `review`.
    pub kind: String,
    pub title: String,
    pub text: String,
    /// The hub's machine name.
    pub sub_text: String,
    pub at_ms: u64,
    pub link: String,
    pub question_id: Option<String>,
    /// Answer buttons, one per option.
    pub buttons: Vec<String>,
    /// A reply field for an answer outside the options.
    pub reply: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "change", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum Change {
    Post(Post),
    Cancel { tag: String },
}

/// What a message from a hub asks for.
#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    pub changes: Vec<Change>,
    /// Sessions to send `Opened` for.
    pub opened: Vec<String>,
}

pub fn tag_of(hub_id: &str, notification_id: &str) -> String {
    format!("{hub_id}/{notification_id}")
}

/// The notification that says how many review items are waiting once the quiet hours end.
/// `at_ms` is left 0 for the caller to fill.
pub fn count_post(n: usize) -> Post {
    Post {
        tag: QUIET_TAG.into(),
        hub_id: String::new(),
        session_id: String::new(),
        notification_id: String::new(),
        kind: "review".into(),
        title: format!("{n} {} to review", if n == 1 { "item" } else { "items" }),
        text: String::new(),
        sub_text: String::new(),
        at_ms: 0,
        link: QUEUE_LINK.into(),
        question_id: None,
        buttons: Vec::new(),
        reply: false,
        error: None,
    }
}

pub fn post_of(hub_id: &str, machine: &str, n: &Notification) -> Post {
    let kind = match n.kind {
        NotificationKind::Question => "question",
        NotificationKind::Turn => "turn",
        NotificationKind::Review => "review",
        NotificationKind::Notify | NotificationKind::Other => "notify",
    };
    let mut link = match (n.kind, &n.item_id) {
        (NotificationKind::Review, Some(item)) => format!("claude-app://queue/{hub_id}/{item}"),
        (NotificationKind::Review, None) => QUEUE_LINK.to_string(),
        _ => format!("claude-app://session/{}", n.session_id),
    };
    let mut question_id = None;
    let mut buttons = Vec::new();
    let mut reply = false;
    if let (NotificationKind::Question, Some(q)) = (n.kind, &n.question) {
        link.push_str("?q=");
        link.push_str(&q.question_id);
        question_id = Some(q.question_id.clone());
        let count = q.options.len();
        // Android may cut a long text without a sign, and an approval is allowed by what it
        // says: such a question is answered in its card.
        let whole = !n.text.contains('\n') && n.text.chars().count() <= MAX_ANSWERED_TEXT;
        if whole && !q.multi_select && (1..=MAX_BUTTONS).contains(&count) {
            buttons = q.options.clone();
            reply = count < MAX_BUTTONS;
        }
    }
    Post {
        tag: tag_of(hub_id, &n.id),
        hub_id: hub_id.to_string(),
        session_id: n.session_id.clone(),
        notification_id: n.id.clone(),
        kind: kind.to_string(),
        title: n.title.clone(),
        text: n.text.clone(),
        sub_text: machine.to_string(),
        at_ms: n.at_ms,
        link,
        question_id,
        buttons,
        reply,
        error: None,
    }
}

/// The notifications shown, oldest first.
pub struct Shown {
    path: PathBuf,
    posts: Vec<Post>,
}

impl Shown {
    /// Loads the store; a missing or unreadable file is an empty one.
    pub fn load(path: &Path) -> Self {
        let posts = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path: path.to_path_buf(),
            posts,
        }
    }

    pub fn len(&self) -> usize {
        self.posts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.posts.is_empty()
    }

    pub fn contains(&self, tag: &str) -> bool {
        self.posts.iter().any(|p| p.tag == tag)
    }

    /// Applies a message from hub `hub_id` (named `machine`). `looking` is the session whose
    /// conversation is on screen with the app in the foreground: its new notifications are marked
    /// shown without a post. `hold` is asked about each new review notification (no other kind):
    /// when it says yes the notification is marked shown without a post, as for `looking`.
    pub fn apply(
        &mut self,
        hub_id: &str,
        machine: &str,
        msg: &ServerMsg,
        looking: Option<&str>,
        hold: &mut dyn FnMut(&Notification) -> bool,
    ) -> Applied {
        let mut out = Applied::default();
        let mut dirty = false;
        match msg {
            ServerMsg::Event { event, .. } => match event {
                Event::Notification(n) => {
                    dirty |= self.show(hub_id, machine, n, looking, hold, &mut out);
                }
                Event::NotificationWithdrawn {
                    notification_id, ..
                } => {
                    let tag = tag_of(hub_id, notification_id);
                    if let Some(i) = self.posts.iter().position(|p| p.tag == tag) {
                        self.posts.remove(i);
                        out.changes.push(Change::Cancel { tag });
                        dirty = true;
                    }
                }
                Event::SessionRemoved { session_id } => {
                    let gone = self.take(|p| {
                        p.hub_id == hub_id && p.session_id == *session_id && p.kind != "review"
                    });
                    dirty |= !gone.is_empty();
                    out.changes.extend(gone);
                }
                _ => {}
            },
            ServerMsg::Snapshot {
                sessions,
                notifications,
                ..
            } => {
                let mut listed = Vec::new();
                for n in sessions
                    .iter()
                    .flat_map(|s| &s.notifications)
                    .chain(notifications)
                {
                    listed.push(tag_of(hub_id, &n.id));
                    dirty |= self.show(hub_id, machine, n, looking, hold, &mut out);
                }
                let gone = self.take(|p| p.hub_id == hub_id && !listed.contains(&p.tag));
                dirty |= !gone.is_empty();
                out.changes.extend(gone);
            }
            _ => {}
        }
        if dirty {
            self.cap();
            self.save();
        }
        out
    }

    /// Cancels everything shown for a hub that is gone.
    pub fn forget_hub(&mut self, hub_id: &str) -> Vec<Change> {
        let gone = self.take(|p| p.hub_id == hub_id);
        if !gone.is_empty() {
            self.save();
        }
        gone
    }

    /// The shown post of `tag`.
    pub fn post_of_tag(&self, tag: &str) -> Option<Post> {
        self.posts.iter().find(|p| p.tag == tag).cloned()
    }

    /// The tag of the shown notification of a question on a hub.
    pub fn tag_of_question(&self, hub_id: &str, question_id: &str) -> Option<String> {
        self.posts
            .iter()
            .find(|p| p.hub_id == hub_id && p.question_id.as_deref() == Some(question_id))
            .map(|p| p.tag.clone())
    }

    /// Forgets the posts whose tag is in neither `active` (what Android still shows) nor `held`
    /// (held back by the quiet hours, never posted), so the next snapshot posts them again.
    /// Returns how many were dropped.
    pub fn keep_only(&mut self, active: &[String], held: &[String]) -> usize {
        let before = self.posts.len();
        self.posts
            .retain(|p| active.contains(&p.tag) || held.contains(&p.tag));
        let dropped = before - self.posts.len();
        if dropped > 0 {
            self.save();
        }
        dropped
    }

    /// The shown notification again, with `error` as its sub text, after an answer that failed.
    pub fn repost(&mut self, tag: &str, error: &str) -> Option<Change> {
        let post = self.posts.iter_mut().find(|p| p.tag == tag)?;
        post.error = Some(error.to_string());
        let post = post.clone();
        self.save();
        Some(Change::Post(post))
    }

    fn show(
        &mut self,
        hub_id: &str,
        machine: &str,
        n: &Notification,
        looking: Option<&str>,
        hold: &mut dyn FnMut(&Notification) -> bool,
        out: &mut Applied,
    ) -> bool {
        let post = post_of(hub_id, machine, n);
        if self.contains(&post.tag) {
            return false;
        }
        if looking == Some(n.session_id.as_str()) {
            if n.kind != NotificationKind::Question && !out.opened.contains(&n.session_id) {
                out.opened.push(n.session_id.clone());
            }
        } else if n.kind != NotificationKind::Review || !hold(n) {
            out.changes.push(Change::Post(post.clone()));
        }
        self.posts.push(post);
        true
    }

    fn take(&mut self, mut pick: impl FnMut(&Post) -> bool) -> Vec<Change> {
        let mut gone = Vec::new();
        self.posts.retain(|p| {
            if pick(p) {
                gone.push(Change::Cancel { tag: p.tag.clone() });
                false
            } else {
                true
            }
        });
        gone
    }

    fn cap(&mut self) {
        if self.posts.len() > KEPT {
            let extra = self.posts.len() - KEPT;
            self.posts.drain(..extra);
        }
    }

    /// Writes through a temporary file in the same folder, so a crash leaves the old store or the
    /// new one.
    fn save(&self) {
        if let Err(e) = self.write() {
            crate::keepalive::log(&format!("saving {}: {e}", self.path.display()));
        }
    }

    fn write(&self) -> std::io::Result<()> {
        let tmp = self.path.with_extension("json.tmp");
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&tmp, serde_json::to_vec(&self.posts)?)?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::{HubInfo, NotificationQuestion, SessionInfo, SessionState};
    use serde_json::json;

    use super::*;

    fn note(id: &str, session: &str, kind: NotificationKind) -> Notification {
        Notification {
            id: id.into(),
            session_id: session.into(),
            kind,
            title: "title".into(),
            text: "text".into(),
            at_ms: 5,
            question: None,
            item_id: None,
            devices: Vec::new(),
        }
    }

    fn question(id: &str, session: &str, options: &[&str], multi: bool) -> Notification {
        Notification {
            question: Some(NotificationQuestion {
                question_id: format!("q-{id}"),
                options: options.iter().map(|s| s.to_string()).collect(),
                multi_select: multi,
            }),
            ..note(id, session, NotificationKind::Question)
        }
    }

    fn event(event: Event) -> ServerMsg {
        ServerMsg::Event { seq: 1, event }
    }

    fn shown(dir: &Path) -> Shown {
        Shown::load(&dir.join("notifications.json"))
    }

    fn session(id: &str, notifications: Vec<Notification>) -> SessionState {
        let info: SessionInfo = serde_json::from_value(json!({
            "session_id": id, "machine": "m", "cwd": "/x", "repo_root": null, "repo_remote": null,
            "branch": null, "tmux_pane": null, "tmux": null, "name": null, "model": null,
            "agent_type": null, "first_seen_ms": 0, "last_hello_ms": 0, "hellos": 1,
            "connected": true, "busy": false, "ended": null,
        }))
        .unwrap();
        SessionState {
            info,
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications,
        }
    }

    fn snapshot(sessions: Vec<SessionState>) -> ServerMsg {
        let hub: HubInfo = serde_json::from_value(json!({
            "machine": "m", "hub_id": "h", "run_id": "r", "started_ms": 0, "version": "0",
        }))
        .unwrap();
        ServerMsg::Snapshot {
            hub,
            seq: 1,
            sessions,
            notifications: Vec::new(),
        }
    }

    fn cancel(tag: &str) -> Change {
        Change::Cancel { tag: tag.into() }
    }

    fn posted(a: &Applied) -> Vec<&str> {
        a.changes
            .iter()
            .filter_map(|c| match c {
                Change::Post(p) => Some(p.tag.as_str()),
                Change::Cancel { .. } => None,
            })
            .collect()
    }

    #[test]
    fn a_new_notification_posts_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        let msg = event(Event::Notification(note(
            "n1",
            "s1",
            NotificationKind::Turn,
        )));
        let a = s.apply("h", "box", &msg, None, &mut |_| false);
        assert_eq!(posted(&a), ["h/n1"]);
        let Change::Post(p) = &a.changes[0] else {
            panic!()
        };
        assert_eq!(p.sub_text, "box");
        assert_eq!(p.kind, "turn");
        assert_eq!(
            s.apply("h", "box", &msg, None, &mut |_| false),
            Applied::default()
        );
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn withdrawn_cancels_a_shown_one_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        s.apply(
            "h",
            "m",
            &event(Event::Notification(note(
                "n1",
                "s1",
                NotificationKind::Notify,
            ))),
            None,
            &mut |_| false,
        );
        let gone = |id: &str| {
            event(Event::NotificationWithdrawn {
                session_id: "s1".into(),
                notification_id: id.into(),
                reason: "opened".into(),
            })
        };
        assert_eq!(
            s.apply("h", "m", &gone("nope"), None, &mut |_| false),
            Applied::default()
        );
        assert_eq!(
            s.apply("h", "m", &gone("n1"), None, &mut |_| false).changes,
            [cancel("h/n1")]
        );
        assert!(s.is_empty());
    }

    #[test]
    fn session_removed_cancels_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        for (id, sess) in [("a", "s1"), ("b", "s2"), ("c", "s1")] {
            s.apply(
                "h",
                "m",
                &event(Event::Notification(note(id, sess, NotificationKind::Turn))),
                None,
                &mut |_| false,
            );
        }
        let a = s.apply(
            "h",
            "m",
            &event(Event::SessionRemoved {
                session_id: "s1".into(),
            }),
            None,
            &mut |_| false,
        );
        assert_eq!(a.changes, [cancel("h/a"), cancel("h/c")]);
        assert!(s.contains("h/b"));
    }

    #[test]
    fn session_removed_leaves_review_posts_and_cancels_other_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        for (id, kind) in [
            ("a", NotificationKind::Turn),
            ("r", NotificationKind::Review),
            ("q", NotificationKind::Question),
        ] {
            s.apply(
                "h",
                "m",
                &event(Event::Notification(note(id, "s1", kind))),
                None,
                &mut |_| false,
            );
        }
        let a = s.apply(
            "h",
            "m",
            &event(Event::SessionRemoved {
                session_id: "s1".into(),
            }),
            None,
            &mut |_| false,
        );
        assert_eq!(a.changes, [cancel("h/a"), cancel("h/q")]);
        assert!(s.contains("h/r"));
    }

    #[test]
    fn a_hub_level_review_in_a_snapshot_counts_as_listed() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        let review = note("review-q1-0", "s1", NotificationKind::Review);
        let a = s.apply(
            "h",
            "m",
            &event(Event::Notification(review.clone())),
            None,
            &mut |_| false,
        );
        assert_eq!(posted(&a), ["h/review-q1-0"]);
        let ServerMsg::Snapshot {
            hub, seq, sessions, ..
        } = snapshot(Vec::new())
        else {
            unreachable!()
        };
        let with = ServerMsg::Snapshot {
            hub: hub.clone(),
            seq,
            sessions: sessions.clone(),
            notifications: vec![review],
        };
        assert_eq!(
            s.apply("h", "m", &with, None, &mut |_| false),
            Applied::default()
        );
        assert!(s.contains("h/review-q1-0"));
        let without = ServerMsg::Snapshot {
            hub,
            seq,
            sessions,
            notifications: Vec::new(),
        };
        let a = s.apply("h", "m", &without, None, &mut |_| false);
        assert_eq!(a.changes, [cancel("h/review-q1-0")]);
    }

    #[test]
    fn snapshot_posts_unshown_and_cancels_missing_for_its_hub_only() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        for (hub, id) in [("h", "old"), ("h", "kept"), ("other", "x")] {
            s.apply(
                hub,
                "m",
                &event(Event::Notification(note(id, "s1", NotificationKind::Turn))),
                None,
                &mut |_| false,
            );
        }
        let snap = snapshot(vec![session(
            "s1",
            vec![
                note("kept", "s1", NotificationKind::Turn),
                note("new", "s1", NotificationKind::Notify),
            ],
        )]);
        let a = s.apply("h", "m", &snap, None, &mut |_| false);
        assert_eq!(posted(&a), ["h/new"]);
        assert!(a.changes.contains(&cancel("h/old")));
        assert_eq!(a.changes.len(), 2);
        assert!(s.contains("other/x") && s.contains("h/kept") && s.contains("h/new"));
    }

    #[test]
    fn a_reload_keeps_what_was_shown() {
        let dir = tempfile::tempdir().unwrap();
        let snap = snapshot(vec![session(
            "s1",
            vec![question("n1", "s1", &["a", "b"], false)],
        )]);
        let mut s = shown(dir.path());
        assert_eq!(
            posted(&s.apply("h", "m", &snap, None, &mut |_| false)),
            ["h/n1"]
        );
        let mut again = shown(dir.path());
        assert_eq!(again.len(), 1);
        assert_eq!(
            again.apply("h", "m", &snap, None, &mut |_| false),
            Applied::default()
        );
        let empty = snapshot(vec![session("s1", Vec::new())]);
        assert_eq!(
            again.apply("h", "m", &empty, None, &mut |_| false).changes,
            [cancel("h/n1")]
        );
        assert!(shown(dir.path()).is_empty());
    }

    #[test]
    fn a_missing_or_broken_store_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(shown(dir.path()).is_empty());
        std::fs::write(dir.path().join("notifications.json"), b"{nope").unwrap();
        assert!(shown(dir.path()).is_empty());
    }

    #[test]
    fn looking_suppresses_and_asks_opened_for_turn_and_notify() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        let turn = event(Event::Notification(note("t", "s1", NotificationKind::Turn)));
        let a = s.apply("h", "m", &turn, Some("s1"), &mut |_| false);
        assert!(a.changes.is_empty());
        assert_eq!(a.opened, ["s1"]);
        assert!(s.contains("h/t"));
        let n = event(Event::Notification(note(
            "n",
            "s1",
            NotificationKind::Notify,
        )));
        assert_eq!(
            s.apply("h", "m", &n, Some("s1"), &mut |_| false).opened,
            ["s1"]
        );
        let q = event(Event::Notification(question("q", "s1", &["a"], false)));
        let a = s.apply("h", "m", &q, Some("s1"), &mut |_| false);
        assert_eq!(a, Applied::default());
        assert!(s.contains("h/q"));
        let other = event(Event::Notification(note("o", "s2", NotificationKind::Turn)));
        let a = s.apply("h", "m", &other, Some("s1"), &mut |_| false);
        assert_eq!(posted(&a), ["h/o"]);
        assert!(a.opened.is_empty());
    }

    #[test]
    fn a_text_android_may_cut_is_not_answered_from_the_notification() {
        let answers = |text: String| {
            let mut n = question("n", "s", &["Allow", "Refuse"], false);
            n.text = text;
            let p = post_of("h", "m", &n);
            assert_eq!(p.question_id.as_deref(), Some("q-n"));
            (p.buttons.len(), p.reply)
        };
        assert_eq!(
            answers("Run this command?\n\nrm -rf target\n\nin /work".into()),
            (0, false)
        );
        assert_eq!(answers("é".repeat(301)), (0, false));
        assert_eq!(answers("é".repeat(300)), (2, true));
        assert_eq!(answers("Which colour?".into()), (2, true));
    }

    #[test]
    fn button_rules() {
        let post =
            |options: &[&str], multi: bool| post_of("h", "m", &question("n", "s", options, multi));
        let p = post(&["a"], false);
        assert_eq!((p.buttons.len(), p.reply), (1, true));
        let p = post(&["a", "b"], false);
        assert_eq!((p.buttons, p.reply), (vec!["a".into(), "b".into()], true));
        let p = post(&["a", "b", "c"], false);
        assert_eq!((p.buttons.len(), p.reply), (3, false));
        let p = post(&["a", "b", "c", "d"], false);
        assert_eq!((p.buttons.len(), p.reply), (0, false));
        let p = post(&["a", "b"], true);
        assert_eq!((p.buttons.len(), p.reply), (0, false));
        let p = post(&[], false);
        assert_eq!((p.buttons.len(), p.reply), (0, false));
        assert_eq!(p.question_id.as_deref(), Some("q-n"));
        let t = post_of("h", "m", &note("t", "s", NotificationKind::Turn));
        assert_eq!((t.buttons.len(), t.reply, t.question_id), (0, false, None));
    }

    #[test]
    fn links_carry_the_question_only_for_questions() {
        let q = post_of("h", "m", &question("n", "s1", &["a"], false));
        assert_eq!(q.link, "claude-app://session/s1?q=q-n");
        let t = post_of("h", "m", &note("t", "s1", NotificationKind::Notify));
        assert_eq!(t.link, "claude-app://session/s1");
        let other = post_of("h", "m", &note("o", "s1", NotificationKind::Other));
        assert_eq!(other.kind, "notify");
    }

    #[test]
    fn the_store_keeps_the_newest_200() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        for i in 0..205 {
            let msg = event(Event::Notification(note(
                &format!("n{i}"),
                "s",
                NotificationKind::Turn,
            )));
            s.apply("h", "m", &msg, None, &mut |_| false);
        }
        assert_eq!(s.len(), 200);
        assert!(!s.contains("h/n4") && s.contains("h/n5") && s.contains("h/n204"));
        assert_eq!(shown(dir.path()).len(), 200);
    }

    #[test]
    fn forget_hub_cancels_its_notifications() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        for (hub, id) in [("h", "a"), ("g", "b"), ("h", "c")] {
            s.apply(
                hub,
                "m",
                &event(Event::Notification(note(id, "s", NotificationKind::Turn))),
                None,
                &mut |_| false,
            );
        }
        assert_eq!(s.forget_hub("h"), [cancel("h/a"), cancel("h/c")]);
        assert!(s.forget_hub("h").is_empty());
        assert_eq!(shown(dir.path()).len(), 1);
    }

    #[test]
    fn repost_returns_the_post_with_the_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        s.apply(
            "h",
            "m",
            &event(Event::Notification(question("n", "s", &["a"], false))),
            None,
            &mut |_| false,
        );
        let Some(Change::Post(p)) = s.repost("h/n", "offline") else {
            panic!()
        };
        assert_eq!(p.error.as_deref(), Some("offline"));
        assert_eq!(p.buttons, ["a"]);
        assert!(s.repost("h/zzz", "x").is_none());
    }

    #[test]
    fn keep_only_drops_posts_android_no_longer_shows() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        for id in ["a", "b", "c"] {
            let msg = event(Event::Notification(note(id, "s", NotificationKind::Turn)));
            s.apply("h", "m", &msg, None, &mut |_| false);
        }
        let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(s.keep_only(&tags(&["h/a"]), &tags(&["h/c"])), 1);
        assert!(s.contains("h/a") && !s.contains("h/b") && s.contains("h/c"));
        assert_eq!(shown(dir.path()).len(), 2);
        // The next snapshot posts the dropped one again.
        let snap = snapshot(vec![session(
            "s",
            vec![
                note("a", "s", NotificationKind::Turn),
                note("b", "s", NotificationKind::Turn),
                note("c", "s", NotificationKind::Turn),
            ],
        )]);
        assert_eq!(
            posted(&s.apply("h", "m", &snap, None, &mut |_| false)),
            ["h/b"]
        );
        assert_eq!(s.keep_only(&tags(&["h/a", "h/b"]), &[]), 1);
    }

    #[test]
    fn a_question_is_found_by_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        let msg = event(Event::Notification(question("n", "s", &["a"], false)));
        s.apply("h", "m", &msg, None, &mut |_| false);
        assert_eq!(s.tag_of_question("h", "q-n").as_deref(), Some("h/n"));
        assert_eq!(s.tag_of_question("g", "q-n"), None);
        assert_eq!(s.post_of_tag("h/n").unwrap().notification_id, "n");
    }

    #[test]
    fn review_notifications_link_to_the_queue() {
        let mut n = note("r", "s1", NotificationKind::Review);
        let bare = post_of("h", "m", &n);
        assert_eq!(
            (bare.kind.as_str(), bare.link.as_str()),
            ("review", "claude-app://queue")
        );
        n.item_id = Some("i7".into());
        let p = post_of("h", "m", &n);
        assert_eq!(p.link, "claude-app://queue/h/i7");
        assert!(p.buttons.is_empty() && p.question_id.is_none());
    }

    #[test]
    fn a_held_review_notification_is_shown_without_a_post() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        let msg = event(Event::Notification(note(
            "r",
            "s1",
            NotificationKind::Review,
        )));
        let mut asked = 0;
        let a = s.apply("h", "m", &msg, None, &mut |_| {
            asked += 1;
            true
        });
        assert_eq!((asked, a), (1, Applied::default()));
        assert!(s.contains("h/r"));
        // The snapshot after it posts nothing.
        let snap = snapshot(vec![session(
            "s1",
            vec![note("r", "s1", NotificationKind::Review)],
        )]);
        assert_eq!(
            s.apply("h", "m", &snap, None, &mut |_| false),
            Applied::default()
        );
    }

    #[test]
    fn a_review_notification_not_held_posts_and_others_are_never_asked() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = shown(dir.path());
        let mut asked = Vec::new();
        let mut hold = |n: &Notification| {
            asked.push(n.id.clone());
            false
        };
        let r = event(Event::Notification(note(
            "r",
            "s1",
            NotificationKind::Review,
        )));
        assert_eq!(posted(&s.apply("h", "m", &r, None, &mut hold)), ["h/r"]);
        for (id, kind) in [
            ("q", NotificationKind::Question),
            ("t", NotificationKind::Turn),
            ("n", NotificationKind::Notify),
        ] {
            let msg = event(Event::Notification(note(id, "s1", kind)));
            s.apply("h", "m", &msg, None, &mut hold);
        }
        assert_eq!(asked, ["r"]);

        let mut always = |_: &Notification| true;
        let q = event(Event::Notification(question("q2", "s1", &["a"], false)));
        assert_eq!(posted(&s.apply("h", "m", &q, None, &mut always)), ["h/q2"]);
    }
}
