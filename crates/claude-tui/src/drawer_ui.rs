//! The drawer on the right edge: the questions, the review queue and the notifications as three tabs.

use tuidom::event::{KeyCode, KeyEvent};
use tuidom::style::{Color, EdgeInsets, FlexDirection, Length, Style};
use tuidom_components::{
    Drawer, DrawerProps, Edge, Fact, FactLine, FactLineProps, Tabs, TabsProps,
};
use tuidom_ui::{Signal, View, component, derived, effect, state, untracked, view};

use crate::overlay::{Layers, Overlay, Tab};
use unicode_width::UnicodeWidthStr;

use crate::ui::{cell, centered, group, grow, muted};

const TABS: [Tab; 3] = [Tab::Questions, Tab::Review, Tab::Notifications];

pub fn tab_index(tab: Tab) -> usize {
    TABS.iter().position(|t| *t == tab).unwrap_or(0)
}

/// The drawer is 60 cells wide, the screen less 20 when narrower.
pub fn drawer_size(width: u16) -> u16 {
    60.min(width.saturating_sub(20)).max(20)
}

/// The tab labels: the name and the count of what it holds.
pub fn tab_labels(questions: usize, review: usize, notices: usize) -> Vec<String> {
    vec![
        format!("Questions {questions}"),
        format!("Review {review}"),
        format!("Notifications {notices}"),
    ]
}

/// The hint line under the pane.
pub fn hint_text(tab: Tab, form: bool) -> &'static str {
    match (tab, form) {
        (Tab::Review, true) => "ctrl+s send  tab next  esc cancel",
        (Tab::Review, false) => "enter open  h l tabs  s seen  b back  d done  esc close",
        _ => "enter open  h l tabs  esc close",
    }
}

/// `text` cut to `width` cells with an ellipsis, without padding.
pub(crate) fn fit(text: &str, width: usize) -> String {
    cell(text, width).trim_end().to_string()
}

/// `facts` cut to `width` cells with their ` · ` separators: the first that doesn't fit is cut
/// with an ellipsis and the rest are left out.
pub(crate) fn fit_facts(facts: Vec<Fact>, width: usize) -> Vec<Fact> {
    let mut left = width;
    let mut out = Vec::new();
    for (i, mut fact) in facts.into_iter().enumerate() {
        let sep = if i == 0 { 0 } else { 3 };
        let need = UnicodeWidthStr::width(fact.text.as_str());
        if left < sep + 2 {
            break;
        }
        left -= sep;
        if need <= left {
            left -= need;
            out.push(fact);
        } else {
            fact.text = fit(&fact.text, left);
            out.push(fact);
            break;
        }
    }
    out
}

/// The keys the open drawer takes: `h` and `l` (and the arrows) between tabs, else the tab's own.
/// Esc, `q` and Backspace are the caller's.
pub fn key(layers: &Layers, tab: Tab, key: &KeyEvent) -> bool {
    if tab == Tab::Review && layers.queue.form_open() {
        return layers.queue.key(key);
    }
    if key.modifiers.is_empty() {
        let step = match key.code {
            KeyCode::Char('h') | KeyCode::Left => Some(-1i32),
            KeyCode::Char('l') | KeyCode::Right => Some(1),
            _ => None,
        };
        if let Some(step) = step {
            let at = (tab_index(tab) as i32 + step).clamp(0, 2) as usize;
            if at != tab_index(tab) {
                layers.open_overlay(Overlay::Drawer(TABS[at]));
            }
            return true;
        }
    }
    match tab {
        Tab::Questions => layers.inbox.key(key),
        Tab::Review => layers.queue.key(key),
        Tab::Notifications => layers.notices.key(key),
    }
}

/// The drawer, open while an overlay is a tab of it; `width` is the screen's.
pub fn view(layers: &Layers, width: Signal<u16>) -> View {
    let open = state(false);
    {
        let layers = layers.clone();
        effect(move || open.set(matches!(layers.overlay(), Overlay::Drawer(_))));
    }
    let handle = state(Some(layers.clone()));
    let close = layers.clone();
    view! {
        Drawer {
            open: open,
            edge: Edge::Right,
            size: drawer_size(width.get()),
            title: "Inbox".to_string(),
            on_dismiss: move |_| close.close_overlay(),
            DrawerBody { layers: handle },
        }
    }
}

#[component]
fn DrawerBody(layers: Signal<Option<Layers>>) -> View {
    let layers = layers
        .get()
        .expect("the drawer's layers are set before it is built");
    let tab = state(0usize);
    {
        let layers = layers.clone();
        effect(move || {
            if let Overlay::Drawer(t) = layers.overlay() {
                let i = tab_index(t);
                if tab.get() != i {
                    tab.set(i);
                }
            }
        });
    }
    {
        let layers = layers.clone();
        effect(move || {
            let i = tab.get();
            if let Overlay::Drawer(t) = untracked(|| layers.overlay())
                && tab_index(t) != i
            {
                layers.open_overlay(Overlay::Drawer(TABS[i]));
            }
        });
    }
    let labels = {
        let layers = layers.clone();
        derived(move || {
            tab_labels(
                layers.inbox.count(),
                layers.queue.review_count(),
                layers.notices.count(),
            )
        })
    };
    let hint = {
        let layers = layers.clone();
        derived(move || hint_text(TABS[tab.get().min(2)], layers.queue.answering_now()))
    };
    let handle = state(Some(layers));
    view! {
        box {
            style: grow(),
            Tabs {
                tabs: labels.get(),
                selected: tab,
                style: grow(),
                box {
                    style: grow(),
                    match tab.get() {
                        0 => { handle.get().expect("set").inbox.pane() },
                        1 => { handle.get().expect("set").queue.pane() },
                        _ => { handle.get().expect("set").notices.pane() },
                    },
                    text(hint.get()) { style: faint() },
                },
            },
        }
    }
}

pub(crate) fn faint() -> Style {
    let mut style = Style::new();
    style.color(Color::var("--faint-foreground"));
    style
}

pub(crate) fn indented() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.width(Length::Percent(100.0));
    style.flex_shrink(0.0);
    style.padding(EdgeInsets::new(0, 0, 0, 2));
    style
}

pub(crate) fn line() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.width(Length::Percent(100.0));
    style.flex_shrink(0.0);
    style
}

/// One row of a list in the drawer: a title over a line of facts; a `stale` row reads muted.
pub(crate) fn row2(title: String, facts: Vec<Fact>, stale: bool) -> View {
    let title_style = if stale { muted() } else { Style::new() };
    view! {
        box {
            style: group(),
            box {
                style: line(),
                text(title.clone()) { style: title_style.clone() },
            },
            box {
                style: indented(),
                FactLine { facts: facts.clone() },
            },
        }
    }
}

/// A pane with nothing in it: a muted line and the key that opens the tab, faint.
pub(crate) fn empty(what: &str, key: &str) -> View {
    let (what, key) = (what.to_string(), key.to_string());
    view! {
        box {
            style: centered(),
            text(what.clone()) { style: muted() },
            text(key.clone()) { style: faint() },
        }
    }
}
