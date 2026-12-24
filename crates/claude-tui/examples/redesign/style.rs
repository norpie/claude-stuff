//! The style sheet of the design's Style section, as small functions over `tuidom::style::Style`.

use tuidom::style::{
    AlignItems, Color, EdgeInsets, FlexDirection, FlexGap, FlexWrap, JustifyContent, Length,
    Overflow, ScrollbarCharset, ScrollbarShow, Style,
};
use tuidom_components::LabelTone;

/// Width of the left column, padding included.
pub const LEFT: u16 = 30;
/// Width of the right column, padding included.
pub const RIGHT: u16 = 34;
/// The window width from which the right column shows.
pub const WIDE: u16 = 114;

pub fn grow() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.flex_direction(FlexDirection::Column);
    style
}

pub fn screen() -> Style {
    let mut style = Style::new();
    style.width(Length::Percent(100.0));
    style.height(Length::Percent(100.0));
    style.flex_direction(FlexDirection::Row);
    style
}

/// A screen's main column: two columns at the sides, one row at the top, groups a row apart.
pub fn main_column() -> Style {
    let mut style = grow();
    style.min_width(Length::Cells(0));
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
    style.background(Color::var("--card"));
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

pub fn row() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Row);
    style.width(Length::Percent(100.0));
    style.flex_shrink(0.0);
    style
}

/// A row with something at each end.
pub fn spread() -> Style {
    let mut style = row();
    style.justify_content(JustifyContent::SpaceBetween);
    style
}

pub fn one_line() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(1));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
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

/// Headings are bold, never coloured.
pub fn heading() -> Style {
    let mut style = Style::new();
    style.bold(true);
    style
}

pub fn colored(variable: &str) -> Style {
    let mut style = Style::new();
    style.color(Color::var(variable));
    style
}

pub fn muted() -> Style {
    colored("--muted-foreground")
}

pub fn faint() -> Style {
    colored("--faint-foreground")
}

pub fn warning() -> Style {
    colored("--warning")
}

pub fn success() -> Style {
    colored("--success")
}

pub fn destructive() -> Style {
    colored("--destructive")
}

pub fn tone_variable(tone: LabelTone) -> &'static str {
    match tone {
        LabelTone::Default => "--foreground",
        LabelTone::Muted => "--muted-foreground",
        LabelTone::Faint => "--faint-foreground",
        LabelTone::Accent => "--primary",
        LabelTone::Success => "--success",
        LabelTone::Warning => "--warning",
        LabelTone::Destructive => "--destructive",
        _ => "--foreground",
    }
}

pub fn toned(tone: LabelTone) -> Style {
    colored(tone_variable(tone))
}

/// The scrolling transcript: a column of items a row apart, following the end.
pub fn transcript(following: bool) -> Style {
    let mut style = grow();
    style.min_width(Length::Cells(0));
    style.overflow_y(Overflow::Scroll);
    style.overflow_x(Overflow::Clip);
    style.gap(FlexGap::new(1, 0));
    style.scroll_follow_end(following);
    style.scrollbar_show(ScrollbarShow::WhenScrolling);
    style.scrollbar_charset(ScrollbarCharset::half_block());
    style
}

/// The box and the footer together, as wide as the main column whatever their text is.
pub fn panel() -> Style {
    let mut style = group();
    style.width(Length::Percent(100.0));
    style.min_width(Length::Cells(0));
    style
}

/// A transcript item: a gutter of two cells before its lines.
pub fn item() -> Style {
    let mut style = Style::new();
    style.flex_direction(FlexDirection::Column);
    style.flex_shrink(0.0);
    style.padding(EdgeInsets::new(0, 0, 0, 2));
    style
}

/// The footer: `StatusBar` with no padding of its own, the column's padding being enough.
pub fn footer() -> Style {
    no_padding()
}

/// The room of a usage bar in the left column: its label of 5, a space, the bar, a space, 6.
pub fn bar_track(inner: u16) -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(inner.saturating_sub(13).max(1)));
    style.flex_shrink(0.0);
    style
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

/// The cell of a key in the keys view, as wide as the widest key of its group.
pub fn key_cell(width: u16) -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(width));
    style.flex_shrink(0.0);
    style
}

/// A tab of a drawer: bold with a rule under it while it is the shown one.
pub fn tab(active: bool) -> Style {
    let mut style = Style::new();
    style.padding(EdgeInsets::new(0, 2, 0, 0));
    style.bold(active);
    if !active {
        style.color(Color::var("--muted-foreground"));
    }
    style
}

/// A line under a row's title, in line with it.
pub fn indented() -> Style {
    let mut style = row();
    style.padding(EdgeInsets::new(0, 0, 0, 2));
    style
}

/// A list with a bounded height inside a modal.
pub fn list_box() -> Style {
    let mut style = group();
    style.height(Length::Cells(12));
    style
}

/// A form: its fields a row apart.
pub fn form() -> Style {
    let mut style = group();
    style.gap(FlexGap::new(1, 0));
    style
}

/// The track of a limit's bar in the usage view.
pub fn usage_bar() -> Style {
    let mut style = Style::new();
    style.width(Length::Cells(40));
    style.flex_shrink(0.0);
    style
}
