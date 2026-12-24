//! One hub's standing notifications, oldest first. Pure.

use claude_hub::protocol::{Notification, NotificationKind, SessionState};

#[derive(Debug, Clone, Default)]
pub struct Notices {
    list: Vec<Notification>,
}

impl Notices {
    /// Replaces the set with the ones the sessions carry and the top-level list holds.
    pub fn snapshot(&mut self, sessions: &[SessionState], top: &[Notification]) {
        self.list = sessions
            .iter()
            .flat_map(|s| s.notifications.iter())
            .chain(top)
            .cloned()
            .collect();
        self.list.sort_by_key(|n| n.at_ms);
    }

    /// Adds a notification, or replaces the one with its id.
    pub fn add(&mut self, n: &Notification) -> bool {
        match self.list.iter_mut().find(|k| k.id == n.id) {
            Some(known) if known == n => return false,
            Some(known) => *known = n.clone(),
            None => self.list.push(n.clone()),
        }
        self.list.sort_by_key(|n| n.at_ms);
        true
    }

    pub fn withdraw(&mut self, id: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|n| n.id != id);
        self.list.len() != before
    }

    /// The session is gone: its notifications go, but a review one stays, since the queue item
    /// it stands for outlives the session.
    pub fn session_removed(&mut self, session_id: &str) -> bool {
        let before = self.list.len();
        self.list
            .retain(|n| n.session_id != session_id || n.kind == NotificationKind::Review);
        self.list.len() != before
    }

    pub fn all(&self) -> &[Notification] {
        &self.list
    }
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::{SessionInfo, SessionState};

    use super::*;

    fn n(id: &str, session: &str, kind: NotificationKind, at_ms: u64) -> Notification {
        Notification {
            id: id.into(),
            session_id: session.into(),
            kind,
            title: format!("title {id}"),
            text: String::new(),
            at_ms,
            question: None,
            item_id: None,
            devices: Vec::new(),
        }
    }

    fn state(id: &str, notifications: Vec<Notification>) -> SessionState {
        SessionState {
            info: SessionInfo {
                backend: "claude".into(),
                capabilities: Default::default(),
                limits: Vec::new(),
                role: None,
                session_id: id.into(),
                machine: "m".into(),
                cwd: "/w".into(),
                repo_root: None,
                repo_remote: None,
                branch: None,
                tmux_pane: None,
                tmux: None,
                name: None,
                model: None,
                agent_type: None,
                first_seen_ms: 0,
                last_hello_ms: 0,
                hellos: 1,
                connected: true,
                busy: false,
                ended: None,
                context: None,
                cleared_from: None,
                effort: None,
                controls: None,
                spend: None,
                active_ms: None,
                tasks: Vec::new(),
                crons: Vec::new(),
                project: None,
            },
            agents: Vec::new(),
            rows: Vec::new(),
            questions: Vec::new(),
            notifications,
        }
    }

    fn ids(notices: &Notices) -> Vec<&str> {
        notices.all().iter().map(|n| n.id.as_str()).collect()
    }

    #[test]
    fn a_snapshot_replaces_the_set_oldest_first() {
        let mut notices = Notices::default();
        notices.add(&n("old", "s1", NotificationKind::Turn, 1));
        notices.snapshot(
            &[
                state("s1", vec![n("b", "s1", NotificationKind::Turn, 30)]),
                state("s2", vec![n("a", "s2", NotificationKind::Notify, 10)]),
            ],
            &[n("top", "gone", NotificationKind::Review, 20)],
        );
        assert_eq!(ids(&notices), ["a", "top", "b"]);
    }

    #[test]
    fn an_added_notification_replaces_the_one_with_its_id() {
        let mut notices = Notices::default();
        assert!(notices.add(&n("a", "s1", NotificationKind::Turn, 5)));
        assert!(notices.add(&n("b", "s1", NotificationKind::Turn, 3)));
        assert_eq!(ids(&notices), ["b", "a"]);
        assert!(!notices.add(&n("a", "s1", NotificationKind::Turn, 5)));
        let mut again = n("a", "s1", NotificationKind::Turn, 5);
        again.text = "new".into();
        assert!(notices.add(&again));
        assert_eq!(notices.all().len(), 2);
        assert_eq!(notices.all()[1].text, "new");
    }

    #[test]
    fn a_withdrawn_notification_goes() {
        let mut notices = Notices::default();
        notices.add(&n("a", "s1", NotificationKind::Turn, 5));
        assert!(!notices.withdraw("zz"));
        assert!(notices.withdraw("a"));
        assert!(notices.all().is_empty());
    }

    #[test]
    fn a_removed_session_takes_its_notifications_but_not_review_ones() {
        let mut notices = Notices::default();
        notices.add(&n("t", "s1", NotificationKind::Turn, 1));
        notices.add(&n("r", "s1", NotificationKind::Review, 2));
        notices.add(&n("o", "s2", NotificationKind::Turn, 3));
        assert!(notices.session_removed("s1"));
        assert_eq!(ids(&notices), ["r", "o"]);
        assert!(!notices.session_removed("s1"));
    }
}
