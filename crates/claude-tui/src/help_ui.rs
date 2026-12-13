//! The Keys and Locks full views.

use tuidom::event::KeyCode;
use tuidom::style::{FlexDirection, Length, Overflow, Style};
use tuidom_components::{Fact, Label, LabelProps, LabelTone};
use tuidom_ui::{View, component, node_ref, on_mount, view};
use unicode_width::UnicodeWidthStr;

use crate::keys;
use crate::nav;
use crate::style::{
    self, bold, centered, columns, full_footer, full_header, group, main_column, muted,
};

fn key_cell(width: u16) -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(width));
    style.flex_shrink(0.0);
    style
}

/// Every key by scope, scrolling when it is taller than the screen.
#[component]
pub fn KeysView() -> View {
    let area = node_ref();
    on_mount(move || {
        if let (Some(doc), Some(node)) = (area.document(), area.node()) {
            nav::focus_in(&doc, node);
        }
    });
    let groups = keys::help_groups();
    let mut frame = Style::new();
    frame.flex_grow(1.0);
    frame.flex_basis(Length::Cells(0));
    frame.min_height(Length::Cells(0));
    frame.flex_direction(FlexDirection::Column);
    frame.overflow_y(Overflow::Scroll);
    view! {
        box {
            style: main_column(),
            { full_header("Keys", vec![Fact::new("every key, by scope")]) },
            box {
                ref: area,
                focusable: true,
                style: frame.clone(),
                on_key_press: move |ev| {
                    let page = area
                        .screen_rect()
                        .map_or(10, |rect| i32::from(rect.height) / 2)
                        .max(1);
                    let by = match ev.code {
                        KeyCode::Char('j') | KeyCode::Down => 1,
                        KeyCode::Char('k') | KeyCode::Up => -1,
                        KeyCode::PageDown | KeyCode::Char(' ') => page,
                        KeyCode::PageUp => -page,
                        _ => return,
                    };
                    ev.stop_propagation();
                    ev.prevent_default();
                    area.scroll_by(0, by);
                },
                box {
                    style: columns(),
                    each i, group in groups.clone() key = i {
                        { column(group.clone()) },
                    },
                },
            },
            { full_footer(&[], false) },
        }
    }
}

fn column((title, lines): (String, Vec<(String, String)>)) -> View {
    let width = lines
        .iter()
        .map(|(k, _)| UnicodeWidthStr::width(k.as_str()))
        .max()
        .unwrap_or(0);
    let width = u16::try_from(width).unwrap_or(u16::MAX);
    view! {
        box {
            style: group(),
            text(title.clone()) { style: bold() },
            each i, row in lines.clone() key = i {
                box {
                    style: style::row(),
                    box {
                        style: key_cell(width),
                        text(row.0.clone()) { style: bold() },
                    },
                    text(format!("  {}", row.1)) { style: muted() },
                },
            },
        }
    }
}

/// Locks and landings, until `lockview` fills it.
#[component]
pub fn LocksView() -> View {
    view! {
        box {
            style: main_column(),
            { full_header("Locks", vec![Fact::new("not tracked yet")]) },
            box {
                style: centered(),
                Label {
                    text: "No locks held — lockview fills this view".to_string(),
                    tone: LabelTone::Muted,
                },
            },
            { full_footer(&[], true) },
        }
    }
}
