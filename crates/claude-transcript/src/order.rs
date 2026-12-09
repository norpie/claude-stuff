//! The order of the board: sessions with a turn running first, then the rest by last activity,
//! newest first, with each project's sessions kept together.

/// `items` ordered by activity: running ones first, then by `active_ms`, newest first (ties keep
/// the input order). Each project's items then follow the first of them, in that order, so the
/// projects are ordered by their first item.
pub fn by_activity<T>(
    mut items: Vec<T>,
    project: impl Fn(&T) -> &str,
    running: impl Fn(&T) -> bool,
    active_ms: impl Fn(&T) -> u64,
) -> Vec<T> {
    items.sort_by_key(|i| (!running(i), std::cmp::Reverse(active_ms(i))));
    let mut groups: Vec<(String, Vec<T>)> = Vec::new();
    for item in items {
        let name = project(&item);
        match groups.iter_mut().find(|(p, _)| p == name) {
            Some((_, group)) => group.push(item),
            None => groups.push((name.to_string(), vec![item])),
        }
    }
    groups.into_iter().flat_map(|(_, group)| group).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // (name, project, running, active_ms)
    type S = (&'static str, &'static str, bool, u64);

    fn order(items: Vec<S>) -> Vec<&'static str> {
        by_activity(items, |i| i.1, |i| i.2, |i| i.3)
            .into_iter()
            .map(|i| i.0)
            .collect()
    }

    #[test]
    fn running_first_then_newest_first() {
        let got = order(vec![
            ("old", "a", false, 1),
            ("new", "b", false, 9),
            ("run", "c", true, 0),
        ]);
        assert_eq!(got, ["run", "new", "old"]);
    }

    #[test]
    fn ties_keep_the_input_order() {
        let got = order(vec![
            ("x", "a", false, 5),
            ("y", "b", false, 5),
            ("z", "c", false, 5),
        ]);
        assert_eq!(got, ["x", "y", "z"]);
    }

    #[test]
    fn a_project_follows_its_first_session() {
        let got = order(vec![
            ("a1", "a", true, 10),
            ("b1", "b", false, 8),
            ("a2", "a", false, 1),
            ("b2", "b", false, 7),
        ]);
        assert_eq!(got, ["a1", "a2", "b1", "b2"]);
    }

    #[test]
    fn a_running_session_pulls_its_project_to_the_top() {
        let got = order(vec![
            ("a1", "a", false, 100),
            ("b1", "b", false, 50),
            ("b2", "b", true, 1),
        ]);
        assert_eq!(got, ["b2", "b1", "a1"]);
    }
}
