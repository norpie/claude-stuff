//! Vim keys and focus helpers over tuidom's components.

use tuidom::event::{KeyCode, KeyModifiers};
use tuidom::{Document, NodeId};
use tuidom_ui::NodeRef;

/// Where `j`/`k`/`g`/`G` and Ctrl-d/Ctrl-u (half a page of `page` rows) move a selection at
/// `current` among rows `0..=last`. `None` for any other key.
pub fn vim_move(
    code: KeyCode,
    modifiers: KeyModifiers,
    current: usize,
    last: usize,
    page: usize,
) -> Option<usize> {
    let current = current.min(last);
    let half = (page / 2).max(1);
    if modifiers.contains(KeyModifiers::CONTROL) {
        if modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        return match code {
            KeyCode::Char('d') => Some((current + half).min(last)),
            KeyCode::Char('u') => Some(current.saturating_sub(half)),
            _ => None,
        };
    }
    if modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    match code {
        KeyCode::Char('j') => Some((current + 1).min(last)),
        KeyCode::Char('k') => Some(current.saturating_sub(1)),
        KeyCode::Char('g') => Some(0),
        KeyCode::Char('G') => Some(last),
        _ => None,
    }
}

/// Scrolls the list, table or tree whose frame is `frame` the least that shows row `index`.
///
/// Their selection written by the app doesn't scroll; the scroll container is the frame's tallest
/// child (the virtual list leaves empty siblings) and its rows are one cell tall.
pub fn scroll_row_into_view(doc: &Document, frame: NodeId, index: usize) {
    let Some(container) = doc.get_node(frame).and_then(|node| {
        node.children.iter().copied().max_by_key(|c| {
            doc.get_node(*c)
                .and_then(|n| n.layout)
                .map_or(0, |l| l.rect.height)
        })
    }) else {
        return;
    };
    let Some(viewport) = doc
        .get_node(container)
        .and_then(|node| node.layout)
        .map(|layout| usize::from(layout.scrollport.height))
    else {
        return;
    };
    let offset = doc.scroll_offset(container);
    let top = usize::from(offset.y);
    let y = if index < top {
        index
    } else if index + 1 > top + viewport {
        index + 1 - viewport
    } else {
        return;
    };
    let _ = doc.scroll_to(container, offset.x, u16::try_from(y).unwrap_or(u16::MAX));
}

/// Scrolls `container` the least that shows `node`, which is inside it. The engine doesn't scroll
/// a node into view when focus moves onto it.
pub fn reveal(doc: &Document, container: NodeId, node: NodeId) {
    let (Some(frame), Some(rect)) = (doc.screen_rect(container), doc.screen_rect(node)) else {
        return;
    };
    let Some(viewport) = doc
        .get_node(container)
        .and_then(|n| n.layout)
        .map(|l| i32::from(l.scrollport.height))
    else {
        return;
    };
    let top = rect.y - frame.y;
    let bottom = top + i32::from(rect.height);
    let dy = if top < 0 {
        top
    } else if bottom > viewport {
        (bottom - viewport).min(top)
    } else {
        return;
    };
    let _ = doc.scroll_by(container, 0, dy);
}

/// Whether `node` is `ancestor` or below it.
pub fn within(doc: &Document, node: NodeId, ancestor: NodeId) -> bool {
    let mut at = Some(node);
    while let Some(id) = at {
        if id == ancestor {
            return true;
        }
        at = doc.get_node(id).and_then(|n| n.parent);
    }
    false
}

/// Focuses the first focusable node under `wrapper`, depth first. False when there is none.
pub fn focus_in(doc: &Document, wrapper: NodeId) -> bool {
    let mut stack = vec![wrapper];
    while let Some(id) = stack.pop() {
        if doc.is_focusable(id).unwrap_or(false) && doc.focus(id).is_ok() {
            return true;
        }
        if let Some(node) = doc.get_node(id) {
            stack.extend(node.children.iter().rev());
        }
    }
    false
}

/// The focusable component (a list, table or tree) directly under `wrapper`.
fn frame_under(doc: &Document, wrapper: NodeRef) -> Option<NodeId> {
    let node = wrapper.node()?;
    doc.get_node(node)?
        .children
        .into_iter()
        .find(|c| doc.is_focusable(*c).unwrap_or(false))
}

/// Scrolls the list, table or tree directly under `wrapper` to show row `index`.
pub fn scroll_wrapped(wrapper: NodeRef, index: usize) {
    if let Some(doc) = wrapper.document()
        && let Some(frame) = frame_under(&doc, wrapper)
    {
        scroll_row_into_view(&doc, frame, index);
    }
}

/// Gives the keyboard to the component under `wrapper`.
pub fn focus_wrapped(wrapper: NodeRef) {
    if let Some(doc) = wrapper.document()
        && let Some(frame) = frame_under(&doc, wrapper)
    {
        let _ = doc.focus(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: KeyModifiers = KeyModifiers::empty();

    fn mv(code: KeyCode, modifiers: KeyModifiers, current: usize) -> Option<usize> {
        vim_move(code, modifiers, current, 9, 10)
    }

    #[test]
    fn j_k_g_and_capital_g_move_within_the_rows() {
        assert_eq!(mv(KeyCode::Char('j'), NONE, 3), Some(4));
        assert_eq!(mv(KeyCode::Char('j'), NONE, 9), Some(9));
        assert_eq!(mv(KeyCode::Char('k'), NONE, 3), Some(2));
        assert_eq!(mv(KeyCode::Char('k'), NONE, 0), Some(0));
        assert_eq!(mv(KeyCode::Char('g'), NONE, 5), Some(0));
        assert_eq!(mv(KeyCode::Char('G'), KeyModifiers::SHIFT, 5), Some(9));
    }

    #[test]
    fn ctrl_d_and_u_move_half_a_page() {
        assert_eq!(mv(KeyCode::Char('d'), KeyModifiers::CONTROL, 1), Some(6));
        assert_eq!(mv(KeyCode::Char('d'), KeyModifiers::CONTROL, 7), Some(9));
        assert_eq!(mv(KeyCode::Char('u'), KeyModifiers::CONTROL, 7), Some(2));
        assert_eq!(mv(KeyCode::Char('u'), KeyModifiers::CONTROL, 2), Some(0));
        assert_eq!(
            vim_move(KeyCode::Char('d'), KeyModifiers::CONTROL, 0, 9, 1),
            Some(1)
        );
    }

    #[test]
    fn other_keys_and_chords_move_nothing() {
        assert_eq!(mv(KeyCode::Char('x'), NONE, 3), None);
        assert_eq!(mv(KeyCode::Down, NONE, 3), None);
        assert_eq!(mv(KeyCode::Char('j'), KeyModifiers::CONTROL, 3), None);
        assert_eq!(mv(KeyCode::Char('j'), KeyModifiers::ALT, 3), None);
        assert_eq!(mv(KeyCode::Char('d'), NONE, 3), None);
    }

    #[test]
    fn a_selection_past_the_end_is_clamped_first() {
        assert_eq!(mv(KeyCode::Char('k'), NONE, 20), Some(8));
    }
}
