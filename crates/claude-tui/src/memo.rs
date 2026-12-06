//! Values that notify only when they change.

use tuidom_ui::{Signal, effect, state, untracked};

/// `compute` kept in a signal that is written only when its value changes.
///
/// A `Derived` notifies its readers whenever its inputs change, even when its value doesn't, and a
/// template `match` or `if` on one rebuilds its branch each time, losing the scroll and focus of
/// what is inside. Branch on this instead until tuidom compares the value (its ISSUES.md, "A
/// `match` on a derived rebuilds its branch").
pub fn settled<T, F>(compute: F) -> Signal<T>
where
    T: PartialEq + Send + Sync + 'static,
    F: Fn() -> T + Send + Sync + 'static,
{
    let value = state(untracked(&compute));
    // `set` skips a value equal to the current one.
    effect(move || value.set(compute()));
    value
}
