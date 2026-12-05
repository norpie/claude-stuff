//! Vim keys and focus helpers over tuidom's components.

use tuidom::{Document, NodeId};
use tuidom_ui::NodeRef;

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

/// Gives the keyboard to the component under `wrapper`.
pub fn focus_wrapped(wrapper: NodeRef) {
    if let Some(doc) = wrapper.document()
        && let Some(frame) = frame_under(&doc, wrapper)
    {
        let _ = doc.focus(frame);
    }
}
