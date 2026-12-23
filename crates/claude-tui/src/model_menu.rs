//! The model and effort menu: its rows and what a pick sends. Pure.

use claude_hub::protocol::{Action, Controls, model_label};
use tuidom_components::MenuItem;

const WAITS: &str = "A turn is running: the switch waits for it to end";
pub const KEEP_EFFORT: &str = "Don't set an effort";

/// What runs now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Current {
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// Whether a box's text asks for the menu instead of being sent.
pub fn picker_command(text: &str) -> bool {
    matches!(text.split_whitespace().next(), Some("/model" | "/effort"))
}

fn new_model(current: &Current, pick: Option<&str>) -> bool {
    let running = current.model.as_deref().map(model_label);
    pick.is_some_and(|m| Some(model_label(m)) != running)
}

/// The command for what was picked and differs from what runs; None when nothing does. Each model
/// has its own effort, so one picked along with a new model is always sent.
pub fn change(current: &Current, model: Option<&str>, effort: Option<&str>) -> Option<Action> {
    let switches = new_model(current, model);
    let model = model.filter(|_| switches).map(str::to_string);
    let effort = effort
        .filter(|e| switches || current.effort.as_deref() != Some(e))
        .map(str::to_string);
    (model.is_some() || effort.is_some()).then_some(Action::SetModel { model, effort })
}

fn row(label: String, current: bool) -> MenuItem {
    MenuItem::new(label).hint(if current { "current" } else { "" })
}

/// Heads the list and, while a turn runs, ends it with the line that says so, which can't be
/// picked. It goes last so that a row's place stays its choice's.
fn framed(mut rows: Vec<MenuItem>, heading: &str, busy: bool) -> Vec<MenuItem> {
    if let Some(first) = rows.first_mut() {
        first.heading = format!("{heading} · This session only");
    }
    if busy {
        let mut waits = MenuItem::new(WAITS);
        waits.disabled = true;
        waits.separated = true;
        rows.push(waits);
    }
    rows
}

/// The first step's rows, one per model of `controls`, in order.
pub fn model_rows(controls: &Controls, current: &Current, busy: bool) -> Vec<MenuItem> {
    let running = current.model.as_deref().map(model_label);
    let rows = controls
        .models
        .iter()
        .map(|id| {
            let label = model_label(id);
            let is_current = Some(&label) == running.as_ref();
            row(label, is_current)
        })
        .collect();
    framed(rows, "Model", busy)
}

/// The second step's choices after `model` was picked: after a new model, first the choice to set
/// no effort.
pub fn effort_choices(
    controls: &Controls,
    current: &Current,
    model: Option<&str>,
) -> Vec<Option<String>> {
    let keep = new_model(current, model).then_some(None);
    keep.into_iter()
        .chain(controls.efforts.iter().cloned().map(Some))
        .collect()
}

/// The second step's rows, one per choice of `effort_choices`. No level is current once a new
/// model is picked, since its own effort isn't known.
pub fn effort_rows(
    controls: &Controls,
    current: &Current,
    model: Option<&str>,
    busy: bool,
) -> Vec<MenuItem> {
    let switches = new_model(current, model);
    let rows = effort_choices(controls, current, model)
        .into_iter()
        .map(|choice| match choice {
            Some(level) => {
                let is_current = !switches && current.effort.as_ref() == Some(&level);
                row(level, is_current)
            }
            None => row(KEEP_EFFORT.to_string(), false),
        })
        .collect();
    framed(rows, "Effort", busy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controls() -> Controls {
        Controls {
            models: vec!["claude-opus-5-6".into(), "claude-sonnet-5".into()],
            efforts: vec!["low".into(), "high".into()],
        }
    }

    fn current() -> Current {
        Current {
            model: Some("claude-opus-5-6".into()),
            effort: Some("high".into()),
        }
    }

    fn set(model: Option<&str>, effort: Option<&str>) -> Option<Action> {
        Some(Action::SetModel {
            model: model.map(str::to_string),
            effort: effort.map(str::to_string),
        })
    }

    #[test]
    fn only_what_changed_is_sent_and_a_new_models_effort_always() {
        let now = current();
        assert_eq!(change(&now, Some("claude-opus-5-6"), Some("high")), None);
        assert_eq!(change(&now, None, Some("low")), set(None, Some("low")));
        assert_eq!(
            change(&now, Some("claude-sonnet-5"), None),
            set(Some("claude-sonnet-5"), None)
        );
        assert_eq!(
            change(&now, Some("claude-sonnet-5"), Some("high")),
            set(Some("claude-sonnet-5"), Some("high"))
        );
    }

    #[test]
    fn the_current_ones_are_marked_and_no_effort_is_after_a_new_model() {
        let marked = |rows: Vec<MenuItem>| -> Vec<String> {
            rows.into_iter()
                .filter(|r| r.hint == "current")
                .map(|r| r.label)
                .collect()
        };
        let (c, now) = (controls(), current());
        assert_eq!(marked(model_rows(&c, &now, false)), ["Opus 5.6"]);
        let same = Some("claude-opus-5-6");
        assert_eq!(marked(effort_rows(&c, &now, same, false)), ["high"]);
        let other = Some("claude-sonnet-5");
        assert_eq!(
            marked(effort_rows(&c, &now, other, false)),
            Vec::<String>::new()
        );
        assert_eq!(
            effort_choices(&c, &now, other),
            [None, Some("low".into()), Some("high".into())]
        );
    }

    #[test]
    fn a_running_turn_adds_a_last_line_that_cant_be_picked() {
        let rows = model_rows(&controls(), &current(), true);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].heading, "Model · This session only");
        assert!(rows[2].disabled);
        assert_eq!(rows[2].label, WAITS);
    }

    #[test]
    fn model_and_effort_ask_for_the_menu() {
        for t in ["/model", " /effort high ", "/model opus"] {
            assert!(picker_command(t), "{t}");
        }
        for t in ["/models", "/clear", "use /model", "model", ""] {
            assert!(!picker_command(t), "{t}");
        }
    }
}
