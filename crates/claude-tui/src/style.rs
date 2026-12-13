//! The style sheet: every style the screens share, and the only place that names a theme variable, a
//! padding, a gap or a border.

use tuidom::spans::SpanStyle;
use tuidom::style::{
    AlignItems, BackgroundClip, Color, EdgeInsets, FlexDirection, FlexGap, FlexWrap,
    JustifyContent, Length, Overflow, ScrollbarCharset, ScrollbarShow, Sides, Style, TextWrap,
};
use tuidom_components::{
    Fact, FactLine, FactLineProps, KeyHint, KeyHintProps, LabelTone, StatusBar, StatusBarProps,
    accent_bar,
};
use tuidom_ui::{View, state, view};

/// Width of the left column, padding included.
pub const LEFT: u16 = 30;
/// Width of the right column, padding included.
pub const RIGHT: u16 = 34;
/// The window width from which the right column shows.
pub const WIDE: u16 = LEFT + RIGHT + 50;
/// A modal's width.
pub const MODAL: u16 = 76;
/// A confirmation's width.
pub const CONFIRM: u16 = 50;
/// The drawer's width.
pub const DRAWER: u16 = 60;

pub const FOREGROUND: &str = "--foreground";
pub const MUTED_FOREGROUND: &str = "--muted-foreground";
pub const FAINT_FOREGROUND: &str = "--faint-foreground";
pub const PRIMARY: &str = "--primary";
pub const SUCCESS: &str = "--success";
pub const WARNING: &str = "--warning";
pub const DESTRUCTIVE: &str = "--destructive";
/// The track of a bar, as a background.
pub const TRACK: &str = "--muted";
/// The colours that tell series, lanes and tags apart.
pub const CHART: [&str; 5] = [
    "--chart-1",
    "--chart-2",
    "--chart-3",
    "--chart-4",
    "--chart-5",
];

/// The colours of a machine's tag, cycling over the sorted machine names.
pub const TAGS: [&str; 3] = [CHART[1], CHART[2], CHART[4]];

/// A modal's width: `MODAL`, the screen less 4 when narrower.
pub fn modal_width(screen: u16) -> u16 {
    MODAL.min(screen.saturating_sub(4))
}

/// The drawer's width: `DRAWER`, the screen less 20 when narrower.
pub fn drawer_size(screen: u16) -> u16 {
    DRAWER.min(screen.saturating_sub(20)).max(20)
}

/// The colour of a theme variable.
pub fn var(variable: &str) -> Color {
    Color::var(variable)
}

/// The colour of a lane (or a series) by its number, cycling through `CHART`.
pub fn lane_colour(number: u16) -> Color {
    var(CHART[usize::from(number) % CHART.len()])
}

pub fn column() -> Style {
    let mut style = Style::new();
    style.width(Length::Percent(100.0));
    style.height(Length::Percent(100.0));
    style.flex_direction(FlexDirection::Column);
    style
}

/// The screen: a sidebar and the main column side by side.
pub fn shell() -> Style {
    let mut style = Style::new();
    style.width(Length::Percent(100.0));
    style.height(Length::Percent(100.0));
    style.flex_direction(FlexDirection::Row);
    style
}

pub fn grow() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
    style
}

/// A screen's main column: two columns at the sides, one row at the top, groups a row apart.
pub fn main_column() -> Style {
    let mut style = grow();
    style.padding(EdgeInsets::new(1, 2, 0, 2));
    style.gap(FlexGap::new(1, 0));
    style
}

/// A side column of `width` cells on `--card`, padded `1 2`, its groups a row apart.
pub fn side_column(width: u16) -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(width));
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style.background(card_fill());
    style.padding(EdgeInsets::symmetric(2, 1));
    style.gap(FlexGap::new(1, 0));
    style
}

pub fn group() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Column);
    style
}

/// A row as wide as its content.
pub fn line() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.flex_shrink(0.0);
    style
}

/// A row across the width of its parent.
pub fn row() -> Style {
    let mut style = line();
    style.width(Length::Percent(100.0));
    style
}

/// A row with something at each end.
pub fn spread() -> Style {
    let mut style = row();
    style.justify_content(JustifyContent::SpaceBetween);
    style
}

/// A row under a row's title, in line with it.
pub fn indented() -> Style {
    let mut style = row();
    style.padding(EdgeInsets::new(0, 0, 0, 2));
    style
}

pub fn one_line() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(1));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
    style
}

pub fn wrapping() -> Style {
    let mut style = Style::new();
    style.text_wrap(TextWrap::Wrap);
    style
}

/// An empty state: one muted line in the middle of the pane.
pub fn centered() -> Style {
    let mut style = grow();
    style.justify_content(JustifyContent::Center);
    style.align_items(AlignItems::Center);
    style
}

pub fn no_padding() -> Style {
    let mut style = Style::new();
    style.padding(EdgeInsets::all(0));
    style
}

/// A box's left padding of `cells`.
pub fn indent(cells: u16) -> Style {
    let mut style = Style::new();
    style.padding(EdgeInsets::new(0, 0, 0, cells));
    style
}

/// The `--card` background colour.
pub fn card_fill() -> Color {
    var("--card")
}

/// Groups side by side, wrapping.
pub fn columns() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.flex_wrap(FlexWrap::Wrap);
    style.gap(FlexGap::new(1, 4));
    style.flex_grow(1.0);
    style.min_height(Length::Cells(0));
    style
}

/// A row of items two cells apart, wrapping.
pub fn wrap_row() -> Style {
    let mut style = Style::new();
    style.flex_shrink(0.0);
    style.flex_direction(FlexDirection::Row);
    style.flex_wrap(FlexWrap::Wrap);
    style.gap(FlexGap::new(0, 2));
    style
}

/// A row of hints, two cells apart.
pub fn hints_row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.gap(FlexGap::new(0, 2));
    style
}

/// A form: its controls keep their own width, a blank row apart.
pub fn form() -> Style {
    let mut style = grow();
    style.gap(FlexGap::new(1, 0));
    style.align_items(AlignItems::FlexStart);
    style
}

/// The scrolling transcript: a column of items a row apart, following the end while it is at it.
pub fn transcript(following: bool) -> Style {
    let mut style = lines();
    style.overflow_y(Overflow::Scroll);
    style.overflow_x(Overflow::Clip);
    style.gap(FlexGap::new(1, 0));
    style.scroll_follow_end(following);
    style.scrollbar_show(ScrollbarShow::WhenScrolling);
    style.scrollbar_charset(ScrollbarCharset::half_block());
    style
}

/// A column of lines that takes the room left and clips what doesn't fit.
pub fn lines() -> Style {
    let mut style = grow();
    style.min_width(Length::Cells(0));
    style.overflow(Overflow::Clip);
    style
}

/// A transcript item: a bar in the gutter while it is `selected` (accent while `focused`, muted
/// otherwise), else a gutter of two cells.
pub fn item(selected: bool, focused: bool) -> Style {
    let mut style = if selected {
        selected_bar(focused)
    } else {
        Style::new()
    };
    style.flex_direction(FlexDirection::Column);
    style.flex_shrink(0.0);
    style.padding(EdgeInsets::new(0, 0, 0, if selected { 1 } else { 2 }));
    style
}

/// The bar of a selected item: accent while `focused`, muted otherwise.
pub fn selected_bar(focused: bool) -> Style {
    let mut style = Style::new();
    style.border(accent_bar());
    style.border_color(var(if focused { PRIMARY } else { MUTED_FOREGROUND }));
    style
}

/// The question card: on `--input` behind the accent bar, scrolling past `max_rows` (half the
/// room when 0).
pub fn card(max_rows: u16) -> Style {
    let mut style = group();
    style.max_height(if max_rows > 0 {
        Length::Cells(max_rows)
    } else {
        Length::Percent(50.0)
    });
    style.overflow_y(Overflow::Scroll);
    style.width(Length::Percent(100.0));
    style.min_width(Length::Cells(0));
    style.background(var("--input"));
    style.border(accent_bar());
    style.border_color(var(PRIMARY));
    style.background_clip(BackgroundClip::PaddingBox);
    style.padding(EdgeInsets::new(0, 1, 0, 1));
    style
}

/// A field inside the card, whose own bar is enough.
pub fn bare_field() -> Style {
    let mut style = Style::new();
    style.border(accent_bar().with_sides(Sides::new(false, false, false, false)));
    style
}

/// Headings are bold, never coloured.
pub fn heading() -> Style {
    let mut style = Style::new();
    style.bold(true);
    style
}

pub fn bold() -> Style {
    heading()
}

pub fn colored(variable: &str) -> Style {
    let mut style = Style::new();
    style.color(var(variable));
    style
}

pub fn muted() -> Style {
    colored(MUTED_FOREGROUND)
}

pub fn faint() -> Style {
    colored(FAINT_FOREGROUND)
}

pub fn accent() -> Style {
    colored(PRIMARY)
}

pub fn success() -> Style {
    colored(SUCCESS)
}

pub fn warning() -> Style {
    colored(WARNING)
}

pub fn destructive() -> Style {
    colored(DESTRUCTIVE)
}

pub fn tone_variable(tone: LabelTone) -> &'static str {
    match tone {
        LabelTone::Default => FOREGROUND,
        LabelTone::Muted => MUTED_FOREGROUND,
        LabelTone::Faint => FAINT_FOREGROUND,
        LabelTone::Accent => PRIMARY,
        LabelTone::Success => SUCCESS,
        LabelTone::Warning => WARNING,
        LabelTone::Destructive => DESTRUCTIVE,
    }
}

pub fn toned(tone: LabelTone) -> Style {
    colored(tone_variable(tone))
}

pub fn span_colour(variable: &str) -> SpanStyle {
    SpanStyle::default().color(var(variable))
}

pub fn span_muted() -> SpanStyle {
    span_colour(MUTED_FOREGROUND)
}

pub fn span_accent() -> SpanStyle {
    span_colour(PRIMARY)
}

pub fn span_success() -> SpanStyle {
    span_colour(SUCCESS)
}

pub fn span_destructive() -> SpanStyle {
    span_colour(DESTRUCTIVE)
}

/// The header of a full view: the title bold, ` · `, then the facts muted, on one row.
pub fn full_header(title: &str, facts: Vec<Fact>) -> View {
    let title = title.to_string();
    view! {
        box {
            style: line(),
            text(title.clone()) { style: bold() },
            text(" · ") { style: faint() },
            FactLine { facts: facts.clone(), style: muted() },
        }
    }
}

/// The footer of a full view: `esc back` at the left; at the right the view's own hints (the
/// first kept longest), `? keys` unless the view is the keys view, and `ctrl+p commands`, which
/// is the last to go.
pub fn full_footer(own: &[(&str, &str)], keys: bool) -> View {
    let mut hints: Vec<(String, String, i32)> = own
        .iter()
        .enumerate()
        .map(|(i, (key, label))| (key.to_string(), label.to_string(), 50 - i as i32))
        .collect();
    if keys {
        hints.push(("?".to_string(), "keys".to_string(), 1));
    }
    hints.push(("ctrl+p".to_string(), "commands".to_string(), 100));
    let hints = state(hints);
    view! {
        StatusBar {
            left: view! {
                KeyHint { key: "esc".to_string(), label: "back".to_string(), priority: 100 }
            },
            right: view! {
                each _, h in hints.get() key = h.0.clone() {
                    KeyHint { key: h.0.clone(), label: h.1.clone(), priority: h.2 }
                }
            },
            style: no_padding(),
        }
    }
}

/// A pane with nothing in it: `lines` muted in the middle, and under them the key that fills it.
pub fn empty_lines(lines: Vec<String>, key: Option<(&str, &str)>) -> View {
    let key = key.map(|(k, l)| (k.to_string(), l.to_string()));
    let keys: Vec<(String, String)> = key.into_iter().collect();
    view! {
        box {
            style: centered(),
            each i, line in lines.clone() key = format!("{i}{line}") {
                text(line.clone()) { style: muted() }
            },
            each _, k in keys.clone() key = k.0.clone() {
                KeyHint { key: k.0.clone(), label: k.1.clone() }
            },
        }
    }
}

pub fn empty(line: &str, key: Option<(&str, &str)>) -> View {
    empty_lines(vec![line.to_string()], key)
}

/// A load that failed, in the place of what it would have shown: its words in `--destructive`,
/// and under them the key that asks again.
pub fn failure(line: &str, key: Option<(&str, &str)>) -> View {
    let line = line.to_string();
    let keys: Vec<(String, String)> = key
        .map(|(k, l)| (k.to_string(), l.to_string()))
        .into_iter()
        .collect();
    view! {
        box {
            style: centered(),
            text(line.clone()) { style: destructive() },
            each _, k in keys.clone() key = k.0.clone() {
                KeyHint { key: k.0.clone(), label: k.1.clone() }
            },
        }
    }
}

/// A bar of key hints at the right, the first kept longest.
pub fn hint_bar(hints: &[(&str, &str)]) -> View {
    let hints: Vec<(String, String, i32)> = hints
        .iter()
        .enumerate()
        .map(|(i, (key, label))| (key.to_string(), label.to_string(), 50 - i as i32))
        .collect();
    let hints = state(hints);
    view! {
        StatusBar {
            right: view! {
                each _, h in hints.get() key = h.0.clone() {
                    KeyHint { key: h.0.clone(), label: h.1.clone(), priority: h.2 }
                }
            },
            style: no_padding(),
        }
    }
}

/// A modal `width` wide (`modal_width` of the screen's width).
pub fn modal(width: u16) -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(width));
    style
}
