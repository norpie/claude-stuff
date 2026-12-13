//! Answering an `AskUserQuestion` card: what each question's answer is, and what the form holds
//! for them. Pure.

use std::collections::BTreeSet;

use claude_hub::protocol::{Answers, Question};

/// One question's answer, as the app words it: a multi-select question joins the picked labels
/// (in option order) and the other text with `, `; a single-select question takes the other text
/// if there is any, else the pick. `other` is None when the free-text answer is off.
pub fn answer_of(q: &Question, picked: &BTreeSet<String>, other: Option<&str>) -> String {
    let other = other.map(str::trim).unwrap_or_default();
    let mut labels: Vec<&str> = q
        .options
        .iter()
        .map(|o| o.label.as_str())
        .filter(|l| picked.contains(*l))
        .collect();
    if q.multi_select {
        if !other.is_empty() {
            labels.push(other);
        }
        return labels.join(", ");
    }
    if !other.is_empty() {
        return other.to_string();
    }
    labels.first().map(|l| l.to_string()).unwrap_or_default()
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Pick {
    picked: BTreeSet<String>,
    other_on: bool,
    other: String,
}

/// What the card does after a key: nothing more, open Other's text field, or send the answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Stay,
    Typing,
    Send,
}

/// The answers being given to one card, and where the user is in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnswerForm {
    questions: Vec<Question>,
    picks: Vec<Pick>,
    page: usize,
    highlights: Vec<usize>,
    typing: bool,
}

impl AnswerForm {
    pub fn new(questions: &[Question]) -> AnswerForm {
        AnswerForm {
            questions: questions.to_vec(),
            picks: vec![Pick::default(); questions.len()],
            page: 0,
            highlights: vec![0; questions.len()],
            typing: false,
        }
    }

    /// The number of pages: one per question, plus Submit when there are several questions.
    pub fn pages(&self) -> usize {
        let n = self.questions.len();
        if n > 1 { n + 1 } else { n }
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn set_page(&mut self, page: usize) {
        self.page = page.min(self.pages().saturating_sub(1));
    }

    pub fn next_page(&mut self) -> bool {
        let before = self.page;
        self.set_page(before + 1);
        self.page != before
    }

    pub fn prev_page(&mut self) -> bool {
        let before = self.page;
        self.page = before.saturating_sub(1);
        self.page != before
    }

    pub fn on_submit_page(&self) -> bool {
        self.questions.len() > 1 && self.page == self.questions.len()
    }

    pub fn typing(&self) -> bool {
        self.typing
    }

    /// The highlighted row of a question; the last row, after its options, is Other.
    pub fn highlight(&self, question: usize) -> usize {
        self.highlights[question]
    }

    /// Moves the highlight on the current page, clamped to the rows.
    pub fn move_highlight(&mut self, delta: isize) {
        if self.on_submit_page() || self.questions.is_empty() {
            return;
        }
        let last = self.questions[self.page].options.len();
        let row = &mut self.highlights[self.page];
        *row = row.saturating_add_signed(delta).min(last);
    }

    /// Picks or toggles row `idx` (the options, then Other) of the current page.
    pub fn choose(&mut self, idx: usize) -> Step {
        if self.on_submit_page() || self.questions.is_empty() {
            return Step::Stay;
        }
        let q = self.page;
        let other = self.questions[q].options.len();
        if idx > other {
            return Step::Stay;
        }
        self.highlights[q] = idx;
        let multi = self.questions[q].multi_select;
        if idx == other {
            let on = !multi || !self.picks[q].other_on;
            self.set_other_on(q, on);
            if on {
                self.typing = true;
                return Step::Typing;
            }
            return Step::Stay;
        }
        if multi {
            let on = !self.is_picked(q, idx);
            self.set_picked(q, idx, on);
            Step::Stay
        } else {
            self.pick_one(q, idx);
            self.advance()
        }
    }

    fn advance(&mut self) -> Step {
        if self.questions.len() == 1 || self.on_submit_page() {
            Step::Send
        } else {
            self.next_page();
            Step::Stay
        }
    }

    /// Enter outside the text field.
    pub fn enter(&mut self) -> Step {
        if self.questions.is_empty() {
            return Step::Stay;
        }
        if self.on_submit_page() {
            return Step::Send;
        }
        if self.questions[self.page].multi_select {
            self.advance()
        } else {
            self.choose(self.highlights[self.page])
        }
    }

    /// Enter in Other's text field: keeps the text and goes on; empty text turns Other off.
    pub fn confirm_other(&mut self, text: &str) -> Step {
        self.typing = false;
        if self.page >= self.questions.len() {
            return Step::Stay;
        }
        let q = self.page;
        self.set_other_text(q, text);
        if text.is_empty() {
            self.picks[q].other_on = false;
            Step::Stay
        } else if self.questions[q].multi_select {
            Step::Stay
        } else {
            self.advance()
        }
    }

    /// Esc in Other's text field: Other goes off if it has no stored text.
    pub fn cancel_other(&mut self) {
        self.typing = false;
        if let Some(pick) = self.picks.get_mut(self.page)
            && pick.other.is_empty()
        {
            pick.other_on = false;
        }
    }

    /// The first question without an answer.
    pub fn first_unanswered(&self) -> Option<usize> {
        self.questions
            .iter()
            .zip(&self.picks)
            .position(|(q, pick)| {
                let other = pick.other_on.then_some(pick.other.as_str());
                answer_of(q, &pick.picked, other).is_empty()
            })
    }

    pub fn questions(&self) -> &[Question] {
        &self.questions
    }

    /// Picks `option` of a single-select question, replacing its pick and turning `Other` off.
    pub fn pick_one(&mut self, question: usize, option: usize) {
        let label = self.questions[question].options[option].label.clone();
        let pick = &mut self.picks[question];
        pick.picked.clear();
        pick.picked.insert(label);
        pick.other_on = false;
    }

    /// Picks or unpicks `option` of a multi-select question.
    pub fn set_picked(&mut self, question: usize, option: usize, on: bool) {
        let label = self.questions[question].options[option].label.clone();
        let picked = &mut self.picks[question].picked;
        if on {
            picked.insert(label);
        } else {
            picked.remove(&label);
        }
    }

    /// Turns `Other` on or off. On a single-select question, turning it on clears the pick.
    pub fn set_other_on(&mut self, question: usize, on: bool) {
        let multi = self.questions[question].multi_select;
        let pick = &mut self.picks[question];
        pick.other_on = on;
        if on && !multi {
            pick.picked.clear();
        }
    }

    pub fn set_other_text(&mut self, question: usize, text: &str) {
        self.picks[question].other = text.to_string();
    }

    pub fn is_picked(&self, question: usize, option: usize) -> bool {
        self.picks[question]
            .picked
            .contains(&self.questions[question].options[option].label)
    }

    pub fn other_on(&self, question: usize) -> bool {
        self.picks[question].other_on
    }

    pub fn other_text(&self, question: usize) -> &str {
        &self.picks[question].other
    }

    /// The answers keyed by question text, or why they can't be sent yet.
    pub fn answers(&self) -> Result<Answers, String> {
        let mut out = Answers::new();
        for (q, pick) in self.questions.iter().zip(&self.picks) {
            let other = pick.other_on.then_some(pick.other.as_str());
            let answer = answer_of(q, &pick.picked, other);
            if answer.is_empty() {
                return Err("Answer every question".to_string());
            }
            out.insert(q.question.clone(), answer);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use claude_hub::protocol::QuestionOption;

    use super::*;

    fn question(text: &str, multi: bool, labels: &[&str]) -> Question {
        Question {
            question: text.into(),
            header: String::new(),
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

    fn set(labels: &[&str]) -> BTreeSet<String> {
        labels.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn a_single_select_answer_is_the_other_text_else_the_pick() {
        let q = question("Colour?", false, &["Red", "Blue"]);
        assert_eq!(answer_of(&q, &set(&["Blue"]), None), "Blue");
        assert_eq!(answer_of(&q, &set(&["Blue"]), Some("  Green ")), "Green");
        assert_eq!(answer_of(&q, &set(&["Blue"]), Some("  ")), "Blue");
        assert_eq!(answer_of(&q, &set(&[]), None), "");
    }

    #[test]
    fn a_multi_select_answer_joins_the_picks_in_option_order_then_the_other_text() {
        let q = question("Which?", true, &["A", "B", "C"]);
        assert_eq!(answer_of(&q, &set(&["C", "A"]), None), "A, C");
        assert_eq!(answer_of(&q, &set(&["C", "A"]), Some("mine")), "A, C, mine");
        assert_eq!(answer_of(&q, &set(&[]), Some("only")), "only");
        assert_eq!(answer_of(&q, &set(&["Z"]), None), "", "not an option");
    }

    #[test]
    fn a_single_select_question_keeps_one_pick_and_other_replaces_it() {
        let mut form = AnswerForm::new(&[question("One?", false, &["a", "b"])]);
        form.pick_one(0, 0);
        form.pick_one(0, 1);
        assert!(!form.is_picked(0, 0));
        assert!(form.is_picked(0, 1));
        form.set_other_on(0, true);
        assert!(form.other_on(0));
        assert!(
            !form.is_picked(0, 1),
            "other clears a single question's pick"
        );
        form.set_other_text(0, "mine");
        assert_eq!(form.answers().unwrap()["One?"], "mine");
        form.pick_one(0, 1);
        assert!(!form.other_on(0), "an option turns other off");
        assert_eq!(form.answers().unwrap()["One?"], "b");
    }

    #[test]
    fn a_multi_select_question_flips_each_row() {
        let mut form = AnswerForm::new(&[question("Any?", true, &["a", "b"])]);
        form.set_picked(0, 0, true);
        form.set_picked(0, 1, true);
        form.set_picked(0, 1, false);
        assert!(form.is_picked(0, 0));
        assert!(!form.is_picked(0, 1));
        form.set_other_on(0, true);
        form.set_other_text(0, "x");
        assert_eq!(form.answers().unwrap()["Any?"], "a, x");
        form.set_other_on(0, false);
        assert_eq!(form.answers().unwrap()["Any?"], "a");
    }

    #[test]
    fn every_question_needs_an_answer() {
        let mut form = AnswerForm::new(&[
            question("One?", false, &["a"]),
            question("Two?", false, &["b"]),
        ]);
        form.pick_one(0, 0);
        assert_eq!(form.answers(), Err("Answer every question".to_string()));
        form.pick_one(1, 0);
        let answers = form.answers().unwrap();
        assert_eq!(answers["One?"], "a");
        assert_eq!(answers["Two?"], "b");
    }

    fn multi_form() -> AnswerForm {
        AnswerForm::new(&[
            question("One?", false, &["a", "b"]),
            question("Two?", true, &["c", "d"]),
        ])
    }

    #[test]
    fn one_question_sends_at_once_and_has_no_submit_page() {
        let mut form = AnswerForm::new(&[question("One?", false, &["a", "b"])]);
        assert_eq!(form.pages(), 1);
        assert!(!form.on_submit_page());
        assert!(!form.next_page());
        assert_eq!(form.choose(1), Step::Send);
        assert_eq!(form.answers().unwrap()["One?"], "b");
    }

    #[test]
    fn several_questions_walk_to_submit() {
        let mut form = multi_form();
        assert_eq!(form.pages(), 3);
        assert_eq!(form.choose(0), Step::Stay);
        assert_eq!(form.page(), 1);
        assert_eq!(form.choose(1), Step::Stay, "multi never advances");
        assert_eq!(form.page(), 1);
        assert_eq!(form.enter(), Step::Stay);
        assert!(form.on_submit_page());
        assert_eq!(form.choose(0), Step::Stay);
        assert_eq!(form.enter(), Step::Send);
        assert!(form.prev_page());
        assert_eq!(form.page(), 1);
        form.set_page(9);
        assert_eq!(form.page(), 2);
        assert!(!form.next_page());
    }

    #[test]
    fn multi_toggles_and_enter_advances() {
        let mut form = multi_form();
        form.set_page(1);
        form.choose(0);
        form.choose(1);
        form.choose(0);
        assert!(!form.is_picked(1, 0));
        assert!(form.is_picked(1, 1));
        assert_eq!(form.highlight(1), 0);
        form.move_highlight(1);
        assert_eq!(form.enter(), Step::Stay, "enter on a multi page advances");
        assert!(form.on_submit_page());
        let mut one = AnswerForm::new(&[question("M?", true, &["x"])]);
        assert_eq!(one.enter(), Step::Send);
    }

    #[test]
    fn enter_on_a_single_page_picks_the_highlighted_row() {
        let mut form = multi_form();
        form.move_highlight(1);
        assert_eq!(form.enter(), Step::Stay);
        assert!(form.is_picked(0, 1));
        assert_eq!(form.page(), 1);
    }

    #[test]
    fn highlight_clamps_to_the_rows_with_other_last() {
        let mut form = multi_form();
        form.move_highlight(-3);
        assert_eq!(form.highlight(0), 0);
        form.move_highlight(10);
        assert_eq!(form.highlight(0), 2);
        assert_eq!(form.choose(3), Step::Stay, "out of range");
        form.set_page(2);
        form.move_highlight(1);
        assert_eq!(form.highlight(1), 0);
    }

    #[test]
    fn other_opens_the_text_field_and_confirm_advances() {
        let mut form = multi_form();
        assert_eq!(form.choose(2), Step::Typing);
        assert!(form.typing());
        assert!(form.other_on(0));
        assert_eq!(form.confirm_other("mine"), Step::Stay);
        assert!(!form.typing());
        assert_eq!(form.page(), 1);
        assert_eq!(form.answers().unwrap_err(), "Answer every question");
        assert_eq!(form.other_text(0), "mine");
    }

    #[test]
    fn confirming_empty_text_or_cancelling_turns_other_off() {
        let mut form = AnswerForm::new(&[question("One?", false, &["a"])]);
        form.choose(1);
        assert_eq!(form.confirm_other(""), Step::Stay);
        assert!(!form.other_on(0));
        form.choose(1);
        form.cancel_other();
        assert!(!form.typing());
        assert!(!form.other_on(0));
        form.choose(1);
        assert_eq!(form.confirm_other("x"), Step::Send);
        form.choose(1);
        form.cancel_other();
        assert!(form.other_on(0), "stored text keeps Other on");
    }

    #[test]
    fn multi_other_toggles_and_confirm_stays() {
        let mut form = AnswerForm::new(&[question("M?", true, &["a"])]);
        assert_eq!(form.choose(1), Step::Typing);
        assert_eq!(form.confirm_other("z"), Step::Stay);
        assert_eq!(form.choose(1), Step::Stay);
        assert!(!form.other_on(0));
    }

    #[test]
    fn first_unanswered_finds_the_gap() {
        let mut form = multi_form();
        assert_eq!(form.first_unanswered(), Some(0));
        form.choose(0);
        assert_eq!(form.first_unanswered(), Some(1));
        form.choose(0);
        assert_eq!(form.first_unanswered(), None);
    }

    #[test]
    fn an_other_that_is_on_but_empty_is_no_answer() {
        let mut form = AnswerForm::new(&[question("One?", false, &["a"])]);
        form.set_other_on(0, true);
        assert!(form.answers().is_err());
    }
}
