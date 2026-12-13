//! The Keys and Locks full views.

use tuidom::event::KeyCode;
use tuidom::style::{Color, FlexDirection, FlexGap, FlexWrap, Length, Overflow, Style};
use tuidom_components::{
    KeyHint, KeyHintProps, Label, LabelProps, LabelTone, StatusBar, StatusBarProps,
};
use tuidom_ui::{View, component, fragment, node_ref, on_mount, view};
use unicode_width::UnicodeWidthStr;

use crate::keys;
use crate::nav;
use crate::ui::{bold, centered, group, main_column, no_padding};

fn columns() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.flex_wrap(FlexWrap::Wrap);
    style.gap(FlexGap::new(1, 4));
    style.flex_grow(1.0);
    style.min_height(Length::Cells(0));
    style
}

fn line() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.width(Length::Percent(100.0));
    style.flex_shrink(0.0);
    style
}

fn key_cell(width: u16) -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(width));
    style.flex_shrink(0.0);
    style
}

fn muted() -> Style {
    let mut style = Style::new();
    style.color(Color::var("--muted-foreground"));
    style
}

/// The footer both views share: back at the left, the palette at the right.
fn footer() -> View {
    view! {
        StatusBar {
            left: fragment([
                view! { KeyHint { key: "esc".to_string(), label: "back".to_string() } },
            ]),
            right: fragment([
                view! { KeyHint { key: "ctrl+p".to_string(), label: "commands".to_string() } },
            ]),
            style: no_padding(),
        }
    }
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
            text("Keys") { style: bold() },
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
            { footer() },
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
                    style: line(),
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
            text("Locks and landings") { style: bold() },
            box {
                style: centered(),
                Label {
                    text: "No locks held — lockview fills this view".to_string(),
                    tone: LabelTone::Muted,
                },
            },
            { footer() },
        }
    }
}
