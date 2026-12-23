//! The machine's orchestrator session, which clients keep in a row of its own.

use claude_hub::protocol::{SessionInfo, SessionRole};

/// Whether a hub with these features starts an orchestrator.
pub fn offered(features: &[String]) -> bool {
    features.iter().any(|f| f == "orchestrator")
}

fn marked(info: &SessionInfo) -> bool {
    info.role == Some(SessionRole::Orchestrator)
}

fn up(info: &SessionInfo) -> bool {
    info.connected && info.ended.is_none()
}

/// The session the row stands for: of the marked ones that are running, the oldest.
pub fn running<'a>(sessions: impl Iterator<Item = &'a SessionInfo>) -> Option<&'a SessionInfo> {
    sessions
        .filter(|s| marked(s) && up(s))
        .min_by_key(|s| (s.first_seen_ms, &s.session_id))
}

/// Whether a session is left out of the ordinary list: the row's own, or a marked one that has
/// ended or lost its connection. A second running one stays listed, so that it can be seen and
/// ended. Only for a hub that offers an orchestrator.
pub fn off_the_list(info: &SessionInfo, row: Option<&str>) -> bool {
    marked(info) && (row == Some(info.session_id.as_str()) || !up(info))
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::Ended;

    use super::*;

    fn info(id: &str, first_seen_ms: u64, role: Option<SessionRole>) -> SessionInfo {
        let mut info: SessionInfo = serde_json::from_value(serde_json::json!({
            "session_id": id,
            "machine": "jupiter",
            "cwd": "/o",
            "first_seen_ms": first_seen_ms,
            "last_hello_ms": first_seen_ms,
            "hellos": 1,
            "connected": true,
            "busy": false,
        }))
        .unwrap();
        info.role = role;
        info
    }

    fn marked_info(id: &str, first_seen_ms: u64) -> SessionInfo {
        info(id, first_seen_ms, Some(SessionRole::Orchestrator))
    }

    #[test]
    fn offered_by_the_feature() {
        assert!(!offered(&["stop".into()]));
        assert!(offered(&["stop".into(), "orchestrator".into()]));
    }

    #[test]
    fn the_oldest_running_marked_one_is_the_rows() {
        let mut ended = marked_info("ended", 1);
        ended.ended = Some(Ended {
            reason: None,
            at_ms: 2,
        });
        let mut away = marked_info("away", 2);
        away.connected = false;
        let all = [
            ended.clone(),
            away.clone(),
            info("plain", 1, None),
            info("newer", 1, Some(SessionRole::Other)),
            marked_info("b", 5),
            marked_info("c", 4),
            marked_info("a", 5),
        ];
        assert_eq!(running(all.iter()).unwrap().session_id, "c");
        assert_eq!(running(all[..5].iter()).unwrap().session_id, "b");
        let tied = [all[4].clone(), all[6].clone()];
        assert_eq!(running(tied.iter()).unwrap().session_id, "a");
        assert_eq!(running(all[..4].iter()), None);

        assert!(off_the_list(&all[5], Some("c")));
        assert!(!off_the_list(&all[4], Some("c")), "a second running one");
        assert!(off_the_list(&ended, Some("c")));
        assert!(off_the_list(&away, None));
        assert!(!off_the_list(&all[2], None));
        assert!(!off_the_list(&all[3], None), "a role from a newer hub");
    }
}
