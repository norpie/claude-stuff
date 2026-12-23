//! The question card: answers an `AskUserQuestion` where it is asked. It keeps no session state
//! of its own, so the session view and the review tab both mount it.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use claude_hub::protocol::Answers;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};

use tuidom::style::Style;
use tuidom_components::{TextInput, TextInputProps};
use tuidom_ui::{Callback, Signal, View, component, node_ref, on_mount, state, untracked, view};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::answer::{AnswerForm, Step, answer_of};
use crate::nav;
use crate::style::{
    self, accent, bare_field, bold, destructive, faint, group, muted, one_line, warning,
};

fn cells(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// `text` broken into lines of at most `width` cells at spaces.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && cells(&line) + 1 + cells(word) > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// A question's text in lines of at most `width` cells. Its line breaks and spaces stay, since
/// an approval's command is read from it: a long line breaks at a space where it has one, else
/// inside the word.
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out = Vec::new();
    for source in text.replace('\t', "    ").lines() {
        let mut rest = source;
        loop {
            let mut used = 0;
            let fits = rest
                .char_indices()
                .find(|(_, c)| {
                    used += c.width().unwrap_or(0);
                    used > width
                })
                .map(|(at, _)| at);
            let Some(end) = fits else {
                out.push(rest.to_string());
                break;
            };
            // The space at the break is the one thing left out; indentation is no break.
            let indent = rest.len() - rest.trim_start_matches(' ').len();
            let space = rest[..end + usize::from(rest[end..].starts_with(' '))]
                .rfind(' ')
                .filter(|at| *at > indent);
            let (line, next) = match space {
                Some(at) => (&rest[..at], &rest[at + 1..]),
                None => rest.split_at(end),
            };
            out.push(line.to_string());
            rest = next;
            if rest.is_empty() {
                break;
            }
        }
    }
    out
}

/// The hints that fit in `width`, most useful first.
fn fit_hints(hints: &[(&str, &str)], width: usize) -> String {
    let mut out = String::new();
    for (key, label) in hints {
        let item = format!("{key} {label}");
        let next = if out.is_empty() {
            item
        } else {
            format!("{out}  {item}")
        };
        if cells(&next) > width {
            break;
        }
        out = next;
    }
    out
}

/// Question `q`'s answer as the app words it, if it has one.
fn answer_text(form: &AnswerForm, q: usize) -> Option<String> {
    let question = &form.questions()[q];
    let picked: BTreeSet<String> = (0..question.options.len())
        .filter(|&o| form.is_picked(q, o))
        .map(|o| question.options[o].label.clone())
        .collect();
    let other = form.other_on(q).then(|| form.other_text(q));
    let text = answer_of(question, &picked, other);
    (!text.is_empty()).then_some(text)
}

/// Runs `f` on the card's form and tells the owner.
fn apply(
    form: Signal<AnswerForm>,
    on_change: &Callback<AnswerForm>,
    f: impl FnOnce(&mut AnswerForm) -> Step,
) -> Step {
    let mut next = untracked(|| form.get());
    let step = f(&mut next);
    form.set(next.clone());
    on_change.call(next);
    step
}

#[derive(Clone)]
struct Card {
    form: Signal<AnswerForm>,
    other: Signal<String>,
    on_change: Callback<AnswerForm>,
    on_send: Callback<Answers>,
    /// The first line of the question shown, when the card is too low for all of it, with the
    /// page it was scrolled on.
    scroll: Signal<(usize, usize)>,
    /// How many of its lines the last draw showed, and the last line it could start on.
    window: Arc<(AtomicUsize, AtomicUsize)>,
}

impl Card {
    /// Moves the question's text by what is on screen, towards its end or its start.
    fn scroll_by(&self, down: bool) {
        let (show, last) = (
            self.window.0.load(Ordering::Relaxed),
            self.window.1.load(Ordering::Relaxed),
        );
        let page = untracked(|| self.form.get()).page();
        let (on, at) = untracked(|| self.scroll.get());
        let at = if on == page { at.min(last) } else { 0 };
        let next = match down {
            true => (at + show).min(last),
            false => at.saturating_sub(show),
        };
        self.scroll.set((page, next));
    }

    /// Carries out what a key's step asks for.
    fn follow(&self, step: Step) {
        match step {
            Step::Stay => {}
            Step::Typing => {
                let form = untracked(|| self.form.get());
                let page = form.page();
                self.other.set(form.other_text(page).to_string());
            }
            Step::Send => self.send(),
        }
    }

    fn send(&self) {
        let form = untracked(|| self.form.get());
        match form.answers() {
            Ok(answers) => self.on_send.call(answers),
            Err(_) => {
                if let Some(q) = form.first_unanswered() {
                    apply(self.form, &self.on_change, |f| {
                        f.set_page(q);
                        Step::Stay
                    });
                }
            }
        }
    }

    fn act(&self, f: impl FnOnce(&mut AnswerForm) -> Step) {
        let step = apply(self.form, &self.on_change, f);
        self.follow(step);
    }
}

#[component]
pub fn QuestionCard(
    form: AnswerForm,
    on_change: Callback<AnswerForm>,
    on_send: Callback<Answers>,
    #[prop(default)] asker: String,
    #[prop(default)] note: String,
    #[prop(default)] note_error: bool,
    #[prop(default)] grab: bool,
    #[prop(default)] max_rows: u16,
    #[prop(default)] escapable: bool,
    #[prop(default)] on_escape: Callback<()>,
) -> View {
    let seed = untracked(|| form.get());
    let card = Card {
        form: state(seed),
        other: state(String::new()),
        on_change,
        on_send,
        scroll: state((0, 0)),
        window: Arc::default(),
    };
    let width = state(40usize);
    let root = node_ref();
    let want = grab.get();
    on_mount(move || {
        if want && let (Some(doc), Some(node)) = (root.document(), root.node()) {
            nav::focus_in(&doc, node);
        }
    });
    let focus_card = move || {
        if let (Some(doc), Some(node)) = (root.document(), root.node()) {
            nav::focus_in(&doc, node);
        }
    };
    let confirm = {
        let card = card.clone();
        Callback::new(move |_: ()| {
            focus_card();
            let text = untracked(|| card.other.get());
            card.act(|f| f.confirm_other(&text));
        })
    };
    let escapes = escapable.get();
    let key_card = card.clone();
    let body_card = card.clone();
    view! {
        box {
            ref: root,
            focusable: true,
            style: style::card(max_rows.get()),
            on_size_change: move |ev| width.set(usize::from(ev.width)),
            on_key_press: move |ev| {
                key_press(ev, &key_card, escapes, &on_escape, focus_card);
            },
            { card_body(&body_card, (width.get(), max_rows.get()), &asker.get(), &note.get(), note_error.get(), confirm.clone()) },
        }
    }
}

fn stop(ev: &mut KeyEvent) {
    ev.stop_propagation();
    ev.prevent_default();
}

fn key_press(
    ev: &mut KeyEvent,
    card: &Card,
    escapable: bool,
    on_escape: &Callback<()>,
    focus_card: impl Fn(),
) {
    let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
    let alt = ev.modifiers.contains(KeyModifiers::ALT);
    let form = untracked(|| card.form.get());
    if ctrl && ev.code == KeyCode::Char('s') {
        stop(ev);
        if form.typing() {
            let text = untracked(|| card.other.get());
            apply(card.form, &card.on_change, |f| {
                f.confirm_other(&text);
                Step::Stay
            });
            focus_card();
        }
        card.send();
        return;
    }
    if ctrl || alt {
        return;
    }
    if form.typing() {
        if ev.code == KeyCode::Esc {
            stop(ev);
            apply(card.form, &card.on_change, |f| {
                f.cancel_other();
                Step::Stay
            });
            focus_card();
        }
        return;
    }
    match ev.code {
        KeyCode::PageDown | KeyCode::PageUp => {
            stop(ev);
            card.scroll_by(ev.code == KeyCode::PageDown);
        }
        KeyCode::Char(c @ '1'..='9') => {
            stop(ev);
            let idx = usize::from(c as u8 - b'1');
            card.act(|f| f.choose(idx));
        }
        KeyCode::Char('j') | KeyCode::Down => {
            stop(ev);
            card.act(|f| {
                f.move_highlight(1);
                Step::Stay
            });
        }
        KeyCode::Char('k') | KeyCode::Up => {
            stop(ev);
            card.act(|f| {
                f.move_highlight(-1);
                Step::Stay
            });
        }
        KeyCode::Char(' ') => {
            stop(ev);
            card.act(|f| {
                if f.on_submit_page() {
                    return Step::Stay;
                }
                let row = f.highlight(f.page());
                f.choose(row)
            });
        }
        KeyCode::Enter => {
            stop(ev);
            card.act(|f| f.enter());
        }
        KeyCode::Tab | KeyCode::Right if form.page() + 1 < form.pages() => {
            stop(ev);
            card.act(|f| {
                f.next_page();
                Step::Stay
            });
        }
        KeyCode::BackTab | KeyCode::Left if form.page() > 0 => {
            stop(ev);
            card.act(|f| {
                f.prev_page();
                Step::Stay
            });
        }
        KeyCode::Esc if escapable => {
            stop(ev);
            on_escape.call(());
        }
        _ => {}
    }
}

fn card_body(
    card: &Card,
    (width, max_rows): (usize, u16),
    asker: &str,
    note: &str,
    note_error: bool,
    confirm: Callback<()>,
) -> View {
    let form = card.form.get();
    let questions = form.questions();
    let n = questions.len();
    let page = form.page();
    let inner = width.saturating_sub(4).max(12);
    let mut lines: Vec<(String, Style)> = Vec::new();
    if !asker.is_empty() {
        lines.push((format!("{asker} asks"), muted()));
    }
    if n > 1 {
        let strip: Vec<String> = (0..n)
            .map(|i| {
                let header = &questions[i].header;
                let name = if header.is_empty() {
                    format!("Q{}", i + 1)
                } else {
                    header.clone()
                };
                let mark = if answer_text(&form, i).is_some() {
                    " ✓"
                } else {
                    ""
                };
                let label = format!("{name}{mark}");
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
        for line in wrap_words(&strip.join(" · "), inner) {
            lines.push((line, muted()));
        }
    }
    let typing = form.typing();
    let mut options: Vec<(String, Style)> = Vec::new();
    let mut preview: Vec<(String, Style)> = Vec::new();
    let mut hints: Vec<(&str, &str)>;
    let top;
    let multi = page < n && questions[page].multi_select;
    let mut asked: Vec<String> = Vec::new();
    if page < n {
        let question = &questions[page];
        asked = wrap_text(&question.question, inner);
        let hi = form.highlight(page);
        let other = question.options.len();
        for (i, option) in question
            .options
            .iter()
            .map(Some)
            .chain(std::iter::once(None))
            .enumerate()
        {
            let marker = if i == hi { "▸" } else { " " };
            let on = if i == other {
                form.other_on(page)
            } else {
                form.is_picked(page, i)
            };
            let mark = match (multi, on) {
                (true, true) => "[x] ",
                (true, false) => "[ ] ",
                (false, true) => "● ",
                (false, false) => "",
            };
            let (label, desc) = match option {
                Some(option) => (
                    option.label.clone(),
                    option.description.clone().unwrap_or_default(),
                ),
                None => {
                    let text = form.other_text(page);
                    let label = if on && !text.is_empty() {
                        format!("Other: {text}")
                    } else {
                        "Other…".to_string()
                    };
                    (label, String::new())
                }
            };
            let head = format!("{marker} {mark}{} {label}", i + 1);
            let style = if i == hi { accent() } else { Style::new() };
            if desc.is_empty() {
                options.push((head, style));
            } else if cells(&head) + 2 + cells(&desc) <= inner {
                options.push((format!("{head}  {desc}"), style));
            } else {
                options.push((head, style));
                let pad = if multi { "      " } else { "    " };
                for line in wrap_words(&desc, inner.saturating_sub(cells(pad))) {
                    options.push((format!("{pad}{line}"), muted()));
                }
            }
        }
        if let Some(text) = question.options.get(hi).and_then(|o| o.preview.as_ref()) {
            for line in text.lines() {
                preview.push((line.to_string(), muted()));
            }
        }
        top = (other + 1).min(9);
        hints = vec![
            ("enter", if multi { "next" } else { "choose" }),
            ("j k", "move"),
            ("tab", "page"),
        ];
    } else {
        lines.push(("Submit".to_string(), bold()));
        for (i, question) in questions.iter().enumerate() {
            let name = if question.header.is_empty() {
                format!("Q{}", i + 1)
            } else {
                question.header.clone()
            };
            match answer_text(&form, i) {
                Some(a) => options.push((format!("{name}  {a}"), Style::new())),
                None => options.push((format!("{name}  not answered"), warning())),
            }
        }
        top = 0;
        hints = vec![("enter", "send"), ("shift+tab", "back")];
    }
    hints.retain(|h| n > 1 || h.0 != "tab");
    let range = format!("1-{top}");
    let mut all: Vec<(&str, &str)> = Vec::new();
    if top > 0 {
        all.push((range.as_str(), if multi { "toggle" } else { "pick" }));
    }
    all.extend(hints);
    let hint = fit_hints(&all, inner);
    let other = card.other;
    let footer: Vec<(String, Style)> = (!note.is_empty())
        .then(|| {
            let tone = if note_error { destructive() } else { muted() };
            (note.to_string(), tone)
        })
        .into_iter()
        .collect();
    // The options stay in view: a question too long for the card shows a part of its text.
    let others =
        lines.len() + options.len() + preview.len() + footer.len() + usize::from(typing) + 1;
    let room = usize::from(max_rows).saturating_sub(others);
    if max_rows > 0 && asked.len() > room {
        let show = room.saturating_sub(1).max(1);
        let last = asked.len() - show;
        card.window.0.store(show, Ordering::Relaxed);
        card.window.1.store(last, Ordering::Relaxed);
        let (on, at) = card.scroll.get();
        let at = if on == page { at.min(last) } else { 0 };
        let of = asked.len();
        let more = format!("lines {}-{} of {of} · pgup pgdn", at + 1, at + show);
        lines.extend(asked.drain(at..at + show).map(|l| (l, bold())));
        lines.push((more, warning()));
    } else {
        card.window.1.store(0, Ordering::Relaxed);
        lines.extend(asked.into_iter().map(|l| (l, bold())));
    }
    let confirm = state(confirm);
    view! {
        box {
            style: group(),
            each i, line in lines.clone() key = i {
                box { style: one_line(), text(line.0.clone()) { style: line.1.clone() } },
            },
            each i, line in options.clone() key = i {
                box { style: one_line(), text(line.0.clone()) { style: line.1.clone() } },
            },
            each i, line in preview.clone() key = i {
                box { style: one_line(), text(line.0.clone()) { style: line.1.clone() } },
            },
            if typing {
                OtherField { value: other, on_submit: confirm.get() },
            },
            each i, line in footer.clone() key = i {
                box { style: one_line(), text(line.0.clone()) { style: line.1.clone() } },
            },
            box { style: one_line(), text(hint.clone()) { style: faint() } },
        }
    }
}

#[component]
fn OtherField(value: Signal<String>, on_submit: Callback<()>) -> View {
    let wrap = node_ref();
    on_mount(move || {
        if let (Some(doc), Some(node)) = (wrap.document(), wrap.node()) {
            nav::focus_in(&doc, node);
        }
    });
    view! {
        box {
            ref: wrap,
            style: group(),
            TextInput {
                value: value,
                placeholder: "type the answer".to_string(),
                mask: None,
                on_submit: on_submit,
                style: bare_field(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use claude_hub::protocol::{Question, QuestionOption};
    use tuidom_ui::testing::Harness;

    use super::*;

    fn question(text: &str, header: &str, multi: bool, labels: &[&str]) -> Question {
        Question {
            question: text.into(),
            header: header.into(),
            options: labels
                .iter()
                .map(|l| QuestionOption {
                    label: (*l).into(),
                    description: None,
                    preview: None,
                })
                .collect(),
            multi_select: multi,
            extra: Default::default(),
        }
    }

    type Sent = Arc<Mutex<Option<Answers>>>;

    fn mount(questions: Vec<Question>) -> (Harness, Sent) {
        let sent: Sent = Arc::default();
        let out = Arc::clone(&sent);
        let form = AnswerForm::new(&questions);
        let h = Harness::new(60, 20, move || {
            let out = Arc::clone(&out);
            let on_send = Callback::new(move |a: Answers| *out.lock().unwrap() = Some(a));
            view! {
                QuestionCard { form: form.clone(), on_change: Callback::default(), on_send: on_send, grab: true }
            }
        });
        (h, sent)
    }

    /// An approval as the hub words it.
    fn approval() -> Question {
        let long = format!("--include={}", "x".repeat(200));
        let text = format!(
            "Run this command?\n\nfor f in *; do\n    rm  \"$f\" {long}\ndone\n\nin /work/alpha\n\n\
             Reason: cleaning up"
        );
        question(
            &text,
            "Approval",
            false,
            &["Allow", "Refuse", "Refuse and stop"],
        )
    }

    fn mount_low(q: Question, width: u16, height: u16, max_rows: u16) -> Harness {
        let form = AnswerForm::new(&[q]);
        Harness::new(width, height, move || {
            view! {
                QuestionCard {
                    form: form.clone(),
                    on_change: Callback::default(),
                    on_send: Callback::default(),
                    max_rows: max_rows,
                    grab: true,
                }
            }
        })
    }

    #[test]
    fn an_approval_keeps_its_lines_and_breaks_a_long_word() {
        for width in [80, 170] {
            let mut h = mount_low(approval(), width, 40, 30);
            let screen = h.screen();
            assert!(screen.contains("    rm  \"$f\""), "{width}:\n{screen}");
            let rows: Vec<&str> = screen.lines().map(str::trim_end).collect();
            let at = |needle: &str| {
                rows.iter()
                    .position(|r| r.ends_with(needle))
                    .unwrap_or_else(|| panic!("{needle} at {width}:\n{screen}"))
            };
            assert!(
                at("Run this command?") + 2 == at("for f in *; do"),
                "{screen}"
            );
            assert!(at("for f in *; do") < at("done"), "{screen}");
            assert!(at("done") < at("in /work/alpha"), "{screen}");
            assert!(at("in /work/alpha") < at("Reason: cleaning up"), "{screen}");
            assert_eq!(screen.matches('x').count(), 200, "{width}:\n{screen}");
            assert!(!screen.contains("pgdn"), "{screen}");
        }
    }

    #[test]
    fn a_long_approval_scrolls_and_its_options_stay() {
        let mut h = mount_low(approval(), 80, 12, 10);
        let screen = h.screen();
        for shown in ["Run this command?", "1 Allow", "3 Refuse and stop", "pgdn"] {
            assert!(screen.contains(shown), "{shown}:\n{screen}");
        }
        assert!(!screen.contains("Reason:"), "{screen}");
        for _ in 0..8 {
            h.press(KeyCode::PageDown);
        }
        let screen = h.screen();
        assert!(screen.contains("Reason: cleaning up"), "{screen}");
        assert!(screen.contains("3 Refuse and stop"), "{screen}");
        assert!(!screen.contains("Run this command?"), "{screen}");
        for _ in 0..8 {
            h.press(KeyCode::PageUp);
        }
        assert!(h.screen().contains("Run this command?"), "{}", h.screen());
    }

    #[test]
    fn wrapping_leaves_out_only_the_space_it_breaks_at() {
        assert_eq!(wrap_text("aaaa bbbb cccc", 9), ["aaaa bbbb", "cccc"]);
        assert_eq!(wrap_text("a  b\n\n  c", 20), ["a  b", "", "  c"]);
        assert_eq!(wrap_text("    abcdefghij", 8), ["    abcd", "efghij"]);
        assert_eq!(wrap_text("abcdefgh ij", 8), ["abcdefgh", "ij"]);
    }

    #[test]
    fn a_digit_sends_a_single_question() {
        let (mut h, sent) = mount(vec![question("Colour?", "Colour", false, &["Red", "Blue"])]);
        assert!(h.screen().contains("Colour?"), "{}", h.screen());
        assert!(h.screen().contains("1 Red"), "{}", h.screen());
        h.type_text("2");
        assert_eq!(sent.lock().unwrap().as_ref().unwrap()["Colour?"], "Blue");
    }

    #[test]
    fn multi_toggles_and_enter_sends() {
        let (mut h, sent) = mount(vec![question("Which?", "Which", true, &["A", "B", "C"])]);
        h.type_text("1");
        h.type_text("3");
        assert!(h.screen().contains("[x] 1 A"), "{}", h.screen());
        assert!(sent.lock().unwrap().is_none());
        h.press(KeyCode::Enter);
        assert_eq!(sent.lock().unwrap().as_ref().unwrap()["Which?"], "A, C");
    }

    #[test]
    fn other_typed_then_enter_sends_the_text() {
        let (mut h, sent) = mount(vec![question("Colour?", "Colour", false, &["Red"])]);
        h.type_text("2");
        assert!(h.screen().contains("type the answer"), "{}", h.screen());
        h.type_text("teal");
        h.press(KeyCode::Enter);
        assert_eq!(sent.lock().unwrap().as_ref().unwrap()["Colour?"], "teal");
    }

    #[test]
    fn two_questions_walk_to_submit_and_enter_sends() {
        let (mut h, sent) = mount(vec![
            question("One?", "Model", false, &["a", "b"]),
            question("Two?", "Scope", false, &["c", "d"]),
        ]);
        assert!(h.screen().contains("[Model]"), "{}", h.screen());
        h.type_text("1");
        assert!(h.screen().contains("Two?"), "{}", h.screen());
        h.type_text("2");
        assert!(h.screen().contains("Submit"), "{}", h.screen());
        assert!(h.screen().contains("Model  a"), "{}", h.screen());
        assert!(sent.lock().unwrap().is_none());
        h.press(KeyCode::Enter);
        let answers = sent.lock().unwrap().clone().unwrap();
        assert_eq!(answers["One?"], "a");
        assert_eq!(answers["Two?"], "d");
    }

    #[test]
    fn the_note_and_asker_follow_the_owner_after_mount() {
        let questions = vec![question("Colour?", "Colour", false, &["Red"])];
        let form = AnswerForm::new(&questions);
        let note: Arc<Mutex<Option<Signal<String>>>> = Arc::default();
        let slot = Arc::clone(&note);
        let mut h = Harness::new(60, 20, move || {
            let text = state(String::new());
            *slot.lock().unwrap() = Some(text);
            let who = state(String::new());
            view! {
                QuestionCard {
                    form: form.clone(),
                    on_change: Callback::default(),
                    on_send: Callback::default(),
                    note: text.get(),
                    asker: who.get(),
                }
            }
        });
        assert!(!h.screen().contains("Sending"), "{}", h.screen());
        let text = note.lock().unwrap().unwrap();
        text.set("Sending…".to_string());
        assert!(h.screen().contains("Sending…"), "{}", h.screen());
        text.set("Machine offline".to_string());
        assert!(h.screen().contains("Machine offline"), "{}", h.screen());
        assert!(!h.screen().contains("Sending"), "{}", h.screen());
    }

    #[test]
    fn sending_with_a_gap_goes_to_the_unanswered_page() {
        let (mut h, sent) = mount(vec![
            question("One?", "Model", false, &["a"]),
            question("Two?", "Scope", false, &["c"]),
        ]);
        h.press(KeyCode::Tab);
        h.press(KeyCode::Tab);
        assert!(h.screen().contains("Model  not answered"), "{}", h.screen());
        h.press(KeyCode::Enter);
        assert!(sent.lock().unwrap().is_none());
        assert!(h.screen().contains("One?"), "{}", h.screen());
    }
}
