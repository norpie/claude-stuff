//! Vim keys and focus helpers over tuidom's components.

use tuidom::{Document, NodeId};
use tuidom_ui::{NodeRef, Signal, effect, state, untracked};

/// Whether `node` is `ancestor` or below it.
pub fn within(doc: &Document, node: NodeId, ancestor: NodeId) -> bool {
    let mut at = Some(node);
    while let Some(id) = at {
        if id == ancestor {
            return true;
        }
        at = doc.node(id).and_then(|n| n.parent);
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
        if let Some(node) = doc.node(id) {
            stack.extend(node.children.iter().rev());
        }
    }
    false
}

/// The focusable component (a list, table or tree) directly under `wrapper`.
fn frame_under(doc: &Document, wrapper: NodeRef) -> Option<NodeId> {
    let node = wrapper.node()?;
    doc.node(node)?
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

/// A condition for an `if` or `match` in a view whose content can hold the focus.
///
/// tuidom (d50143e) reruns a block that reads a derived although the derived's value stayed the
/// same, when another thread writes one of its sources while the block's read computes it for the
/// first time. The block then builds its content anew and the focus in it is lost. A signal reruns
/// its readers only on a new value.
pub fn steady<T, F>(compute: F) -> Signal<T>
where
    T: PartialEq + Send + Sync + 'static,
    F: Fn() -> T + Send + Sync + 'static,
{
    let value = state(untracked(&compute));
    effect(move || value.set(compute()));
    value
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use tuidom_ui::testing::Harness;
    use tuidom_ui::{View, component, derived, view};

    use super::*;

    static BUILDS: AtomicUsize = AtomicUsize::new(0);

    #[component]
    fn Content() -> View {
        BUILDS.fetch_add(1, Ordering::Relaxed);
        view! { text("content".to_string()) }
    }

    #[test]
    fn a_derived_condition_keeps_its_content_when_another_thread_writes_during_a_flush() {
        let armed = Arc::new(AtomicBool::new(false));
        let source = Arc::new(Mutex::new(None));
        let mut h = {
            let (armed, source) = (armed.clone(), source.clone());
            Harness::new(10, 2, move || {
                let revision = state(0u64);
                *source.lock().unwrap() = Some(revision);
                let label = derived(move || revision.get().to_string());
                let shown = derived(move || {
                    let shown = !label.get().is_empty();
                    if armed.swap(false, Ordering::Relaxed) {
                        std::thread::spawn(move || revision.set(2)).join().unwrap();
                    }
                    shown
                });
                view! {
                    if shown.get() {
                        Content {},
                    }
                }
            })
        };
        let revision = source.lock().unwrap().take().unwrap();
        armed.store(true, Ordering::Relaxed);
        revision.set(1);
        assert!(h.screen().contains("content"));
        assert!(!armed.load(Ordering::Relaxed), "the second write was made");
        assert_eq!(BUILDS.load(Ordering::Relaxed), 1);
    }

    static FIRST_BUILDS: AtomicUsize = AtomicUsize::new(0);

    #[component]
    fn FirstContent() -> View {
        FIRST_BUILDS.fetch_add(1, Ordering::Relaxed);
        view! { text("content".to_string()) }
    }

    #[test]
    fn a_steady_condition_keeps_its_content_when_another_thread_writes_during_its_first_compute() {
        let writes = Arc::new(AtomicUsize::new(0));
        let mut h = {
            let writes = writes.clone();
            Harness::new(10, 2, move || {
                let revision = state(0usize);
                let label = derived(move || {
                    let label = revision.get().to_string();
                    let n = writes.fetch_add(1, Ordering::Relaxed) + 1;
                    if n < 4 {
                        std::thread::spawn(move || revision.set(n)).join().unwrap();
                    }
                    label
                });
                let shown = steady(move || !label.get().is_empty());
                view! {
                    if shown.get() {
                        FirstContent {},
                    }
                }
            })
        };
        assert!(h.screen().contains("content"));
        assert!(writes.load(Ordering::Relaxed) >= 4, "the writes were made");
        assert_eq!(FIRST_BUILDS.load(Ordering::Relaxed), 1);
    }
}
