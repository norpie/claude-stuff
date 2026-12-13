//! The question card: answers a question where it is asked, in the prompt box's place (and in
//! the drawer, for a review decision).

use claude_hub::protocol::Question;
use claude_tui::nav;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom::style::{BackgroundClip, Color, EdgeInsets, Style};
use tuidom_components::{TextInput, TextInputProps, accent_bar};
use tuidom_ui::{
    Callback, Signal, View, component, node_ref, on_cleanup, on_mount, state, untracked, view,
};

use crate::keys;
use crate::overlays::take_focus;
use crate::style;

/// One question as the card shows it.
#[derive(Clone, PartialEq, Default)]
pub struct Qn {
    pub header: String,
    pub text: String,
    pub multi: bool,
    pub options: Vec<(String, String)>,
}

pub fn qns(questions: &[Question]) -> Vec<Qn> {
    questions
        .iter()
        .map(|q| Qn {
            header: q.header.clone(),
            text: q.question.clone(),
            multi: q.multi_select,
            options: q
                .options
                .iter()
                .map(|o| (o.label.clone(), o.description.clone().unwrap_or_default()))
                .collect(),
        })
        .collect()
}

/// The shown session's card, for `i`, `a` and the like to focus.
static CARD: std::sync::Mutex<Option<tuidom_ui::NodeRef>> = std::sync::Mutex::new(None);

pub fn card_ref() -> Option<tuidom_ui::NodeRef> {
    *CARD.lock().unwrap()
}

fn card_style() -> Style {
    let mut style = style::group();
    style.width(tuidom::style::Length::Percent(100.0));
    style.min_width(tuidom::style::Length::Cells(0));
    style.background(Color::var("--input"));
    style.border(accent_bar());
    style.border_color(Color::var("--primary"));
    style.background_clip(BackgroundClip::PaddingBox);
    style.padding(EdgeInsets::new(0, 1, 0, 1));
    style
}

/// The card's picks: per question one flag per option, the last being `Other…`.
#[derive(Clone, Copy)]
struct Form {
    page: Signal<usize>,
    picks: Signal<Vec<Vec<bool>>>,
    texts: Signal<Vec<String>>,
    hi: Signal<Vec<usize>>,
    typing: Signal<bool>,
    other: Signal<String>,
}

fn answer_of(qn: &Qn, picks: &[bool], text: &str) -> Option<String> {
    let mut parts: Vec<String> = qn
        .options
        .iter()
        .enumerate()
        .filter(|(i, _)| picks.get(*i).copied().unwrap_or(false))
        .map(|(_, o)| o.0.clone())
        .collect();
    if picks.get(qn.options.len()).copied().unwrap_or(false) {
        parts.push(if text.is_empty() {
            "Other".to_string()
        } else {
            text.to_string()
        });
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

impl Form {
    fn answers(&self, qs: &[Qn]) -> Vec<Option<String>> {
        let picks = self.picks.get();
        let texts = self.texts.get();
        qs.iter()
            .enumerate()
            .map(|(i, q)| answer_of(q, &picks[i], &texts[i]))
            .collect()
    }

    fn q(&self) -> usize {
        self.page.get()
    }

    /// Picks (or toggles) option `idx` of the question on the page.
    fn choose(&self, qs: &[Qn], idx: usize, send: &impl Fn()) {
        let q = self.q();
        let Some(qn) = qs.get(q) else {
            return;
        };
        let other = qn.options.len();
        if idx > other {
            return;
        }
        let was = self.picks.get()[q][idx];
        self.picks.update(|p| {
            if qn.multi {
                p[q][idx] = !was;
            } else {
                p[q].iter_mut().for_each(|f| *f = false);
                p[q][idx] = true;
            }
        });
        self.hi.update(|h| h[q] = idx);
        if idx == other && self.picks.get()[q][other] {
            self.other.set(self.texts.get()[q].clone());
            self.typing.set(true);
        } else if !qn.multi {
            self.advance(qs, send);
        }
    }

    fn advance(&self, qs: &[Qn], send: &impl Fn()) {
        if qs.len() == 1 {
            send();
        } else if self.q() < qs.len() {
            self.page.update(|p| *p += 1);
        }
    }

    /// Keeps the Other text and goes on, as Enter does in the text field.
    fn confirm_other(&self, qs: &[Qn], send: &impl Fn()) {
        let q = self.q();
        let text = self.other.get();
        self.texts.update(|t| t[q] = text.clone());
        self.typing.set(false);
        if text.is_empty() {
            let other = qs[q].options.len();
            self.picks.update(|p| p[q][other] = false);
        } else if !qs[q].multi {
            self.advance(qs, send);
        }
    }
}

#[component]
pub fn QuestionCard(
    questions: Vec<Qn>,
    #[prop(default)] asker: String,
    #[prop(default)] on_send: Callback<Vec<(String, String)>>,
    #[prop(default)] on_escape: Callback<()>,
    #[prop(default)] escapable: bool,
    #[prop(default)] grab: bool,
    #[prop(default)] main: bool,
) -> View {
    let qs = questions.get();
    let n = qs.len();
    let form = Form {
        page: state(0usize),
        picks: state(
            qs.iter()
                .map(|q| vec![false; q.options.len() + 1])
                .collect(),
        ),
        texts: state(vec![String::new(); n]),
        hi: state(vec![0usize; n]),
        typing: state(false),
        other: state(String::new()),
    };
    let root = node_ref();
    let ui = keys::ui();
    let main = main.get();
    if main {
        *CARD.lock().unwrap() = Some(root);
        ui.card.set(true);
        on_cleanup(move || {
            *CARD.lock().unwrap() = None;
            ui.card.set(false);
        });
    }
    let want = grab.get() || (main && untracked(|| ui.want_card.get()));
    on_mount(move || {
        if want {
            ui.want_card.set(false);
            if let (Some(doc), Some(node)) = (root.document(), root.node()) {
                nav::focus_in(&doc, node);
            }
        }
    });
    let send = {
        let qs = qs.clone();
        move || {
            let answers = form.answers(&qs);
            if let Some(missing) = answers.iter().position(Option::is_none) {
                form.page.set(missing);
                return;
            }
            let out = qs
                .iter()
                .zip(answers)
                .map(|(q, a)| (q.text.clone(), a.unwrap_or_default()))
                .collect();
            on_send.call(out);
        }
    };
    let escapes = escapable.get();
    let confirm = {
        let qs = qs.clone();
        let send = send.clone();
        Callback::new(move |_: ()| {
            if let (Some(doc), Some(node)) = (root.document(), root.node()) {
                nav::focus_in(&doc, node);
            }
            form.confirm_other(&qs, &send);
        })
    };
    let key_qs = qs.clone();
    view! {
        box {
            ref: root,
            focusable: true,
            style: card_style(),
            on_key_press: move |ev| {
                let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
                let alt = ev.modifiers.contains(KeyModifiers::ALT);
                let pages = if n > 1 { n + 1 } else { 1 };
                let on_submit = n > 1 && form.page.get() == n;
                let stop = |ev: &mut tuidom::event::KeyEvent| {
                    ev.stop_propagation();
                    ev.prevent_default();
                };
                if ctrl && ev.code == KeyCode::Char('s') {
                    stop(ev);
                    if form.typing.get() {
                        let q = form.q();
                        let text = form.other.get();
                        form.texts.update(|t| t[q] = text);
                        form.typing.set(false);
                    }
                    send();
                    return;
                }
                if ctrl || alt {
                    return;
                }
                if form.typing.get() {
                    if ev.code == KeyCode::Esc {
                        stop(ev);
                        let q = form.q();
                        form.typing.set(false);
                        if form.texts.get()[q].is_empty() {
                            let other = key_qs[q].options.len();
                            form.picks.update(|p| p[q][other] = false);
                        }
                        if let (Some(doc), Some(node)) = (root.document(), root.node()) {
                            nav::focus_in(&doc, node);
                        }
                    }
                    return;
                }
                let q = form.page.get();
                let count = key_qs.get(q).map_or(0, |qn| qn.options.len() + 1);
                match ev.code {
                    KeyCode::Char(c @ '1'..='9') if !on_submit => {
                        stop(ev);
                        form.choose(&key_qs, usize::from(c as u8 - b'1'), &send);
                    }
                    KeyCode::Char('j') | KeyCode::Down if !on_submit => {
                        stop(ev);
                        form.hi.update(|h| h[q] = (h[q] + 1).min(count - 1));
                    }
                    KeyCode::Char('k') | KeyCode::Up if !on_submit => {
                        stop(ev);
                        form.hi.update(|h| h[q] = h[q].saturating_sub(1));
                    }
                    KeyCode::Char(' ') if !on_submit => {
                        stop(ev);
                        form.choose(&key_qs, form.hi.get()[q], &send);
                    }
                    KeyCode::Enter => {
                        stop(ev);
                        if on_submit {
                            send();
                        } else if key_qs[q].multi {
                            form.advance(&key_qs, &send);
                        } else {
                            form.choose(&key_qs, form.hi.get()[q], &send);
                        }
                    }
                    KeyCode::Tab | KeyCode::Right if pages > 1 && form.page.get() + 1 < pages => {
                        stop(ev);
                        form.page.update(|p| *p += 1);
                    }
                    KeyCode::BackTab | KeyCode::Left if pages > 1 && form.page.get() > 0 => {
                        stop(ev);
                        form.page.update(|p| *p -= 1);
                    }
                    KeyCode::Esc if escapes => {
                        stop(ev);
                        on_escape.call(());
                    }
                    _ => {}
                }
            },
            { card_body(&qs, form, asker.get(), confirm.clone()) },
        }
    }
}

fn card_body(qs: &[Qn], form: Form, asker: String, confirm: Callback<()>) -> View {
    let n = qs.len();
    let page = form.page.get();
    let answers = form.answers(qs);
    let mut lines: Vec<(String, Style)> = Vec::new();
    if !asker.is_empty() {
        lines.push((format!("{asker} asks"), style::muted()));
    }
    if n > 1 {
        let strip: Vec<String> = qs
            .iter()
            .zip(&answers)
            .enumerate()
            .map(|(i, (q, a))| {
                let mark = if a.is_some() { " ✓" } else { "" };
                let label = format!("{}{mark}", q.header);
                if i == page {
                    format!("[{label}]")
                } else {
                    label
                }
            })
            .chain(std::iter::once(if page == n {
                "[Submit]".to_string()
            } else {
                "Submit".to_string()
            }))
            .collect();
        lines.push((strip.join(" · "), style::muted()));
    }
    let typing = form.typing.get();
    let mut options: Vec<(String, Style)> = Vec::new();
    #[allow(clippy::needless_late_init)]
    let hint;
    if page < n {
        let qn = &qs[page];
        lines.push((qn.text.clone(), style::heading()));
        let picks = form.picks.get()[page].clone();
        let text = form.texts.get()[page].clone();
        let hi = form.hi.get()[page];
        let other = qn.options.len();
        for i in 0..=other {
            let marker = if i == hi { "▸" } else { " " };
            let mark = match (qn.multi, picks[i]) {
                (true, true) => "[x] ",
                (true, false) => "[ ] ",
                (false, true) => "● ",
                (false, false) => "",
            };
            let (label, desc) = if i == other {
                let label = if picks[i] && !text.is_empty() {
                    format!("Other: {text}")
                } else {
                    "Other…".to_string()
                };
                (label, String::new())
            } else {
                qn.options[i].clone()
            };
            let mut line = format!("{marker} {mark}{} {label}", i + 1);
            if !desc.is_empty() {
                line.push_str(&format!("  {desc}"));
            }
            let style = if i == hi {
                style::colored("--primary")
            } else {
                Style::new()
            };
            options.push((line, style));
        }
        let top = other + 1;
        hint = if qn.multi {
            format!("1-{top} toggle  j k move  space toggle  enter next")
        } else {
            format!("1-{top} pick  j k move  enter choose")
        };
    } else {
        lines.push(("Submit".to_string(), style::heading()));
        for (q, a) in qs.iter().zip(&answers) {
            let line = match a {
                Some(a) => format!("{}  {a}", q.header),
                None => format!("{}  not answered", q.header),
            };
            let style = if a.is_some() {
                Style::new()
            } else {
                style::warning()
            };
            options.push((line, style));
        }
        hint = "enter send  shift+tab back".to_string();
    }
    let hint = if n > 1 && page < n {
        format!("{hint}  tab next")
    } else {
        hint
    };
    let other = form.other;
    let confirm = state(confirm);
    view! {
        box {
            style: style::group(),
            each i, line in lines.clone() key = i {
                box { style: style::one_line(), text(line.0.clone()) { style: line.1.clone() } },
            },
            each i, line in options.clone() key = i {
                box { style: style::one_line(), text(line.0.clone()) { style: line.1.clone() } },
            },
            if typing {
                OtherField { value: other, on_submit: confirm.get() },
            },
            box { style: style::one_line(), text(hint.clone()) { style: style::faint() } },
        }
    }
}

#[component]
fn OtherField(value: Signal<String>, on_submit: Callback<()>) -> View {
    let wrap = node_ref();
    take_focus(wrap);
    view! {
        box {
            ref: wrap,
            style: style::group(),
            TextInput {
                value: value,
                placeholder: "type the answer".to_string(),
                mask: None,
                on_submit: on_submit,
            },
        }
    }
}
