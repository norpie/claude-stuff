//! Answering an `AskUserQuestion` card: what each question's answer is, and the form a user moves
//! through to give them. Pure.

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

/// A line of the form the cursor can stand on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Option { question: usize, option: usize },
    Other { question: usize },
    Send,
}

#[derive(Debug, Clone, Default)]
struct Pick {
    picked: BTreeSet<String>,
    other_on: bool,
    other: String,
}

/// The answers being given to one card.
#[derive(Debug, Clone)]
pub struct AnswerForm {
    questions: Vec<Question>,
    picks: Vec<Pick>,
    cursor: usize,
}

impl AnswerForm {
    pub fn new(questions: &[Question]) -> AnswerForm {
        AnswerForm {
            questions: questions.to_vec(),
            picks: vec![Pick::default(); questions.len()],
            cursor: 0,
        }
    }

    pub fn questions(&self) -> &[Question] {
        &self.questions
    }

    /// Every line the cursor can stand on: each question's options and its `Other`, then `Send`.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (question, q) in self.questions.iter().enumerate() {
            for option in 0..q.options.len() {
                rows.push(Row::Option { question, option });
            }
            rows.push(Row::Other { question });
        }
        rows.push(Row::Send);
        rows
    }

    pub fn cursor(&self) -> Row {
        let rows = self.rows();
        rows[self.cursor.min(rows.len() - 1)]
    }

    pub fn down(&mut self) {
        self.cursor = (self.cursor + 1).min(self.rows().len() - 1);
    }

    pub fn up(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    /// Picks or unpicks what the cursor is on. A single-select question keeps one pick, and
    /// picking an option turns its `Other` off; `Other` turned on clears the picks of a
    /// single-select question. On a multi-select question each row flips. `Send` does nothing.
    pub fn toggle(&mut self) {
        match self.cursor() {
            Row::Option { question, option } => {
                let label = self.questions[question].options[option].label.clone();
                let multi = self.questions[question].multi_select;
                let pick = &mut self.picks[question];
                if multi {
                    if !pick.picked.remove(&label) {
                        pick.picked.insert(label);
                    }
                } else {
                    pick.picked.clear();
                    pick.picked.insert(label);
                    pick.other_on = false;
                }
            }
            Row::Other { question } => {
                let multi = self.questions[question].multi_select;
                let pick = &mut self.picks[question];
                if multi {
                    pick.other_on = !pick.other_on;
                } else {
                    pick.other_on = true;
                    pick.picked.clear();
                }
            }
            Row::Send => {}
        }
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

    pub fn other_text_mut(&mut self, question: usize) -> &mut String {
        &mut self.picks[question].other
    }

    /// Whether the cursor is on an `Other` that is on.
    pub fn on_other(&self) -> Option<usize> {
        match self.cursor() {
            Row::Other { question } if self.picks[question].other_on => Some(question),
            _ => None,
        }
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
    fn the_cursor_walks_every_option_each_other_and_send() {
        let form = AnswerForm::new(&[
            question("One?", false, &["a", "b"]),
            question("Two?", true, &["c"]),
        ]);
        assert_eq!(
            form.rows(),
            [
                Row::Option {
                    question: 0,
                    option: 0
                },
                Row::Option {
                    question: 0,
                    option: 1
                },
                Row::Other { question: 0 },
                Row::Option {
                    question: 1,
                    option: 0
                },
                Row::Other { question: 1 },
                Row::Send,
            ]
        );
        let mut form = form;
        for _ in 0..10 {
            form.down();
        }
        assert_eq!(form.cursor(), Row::Send);
        for _ in 0..10 {
            form.up();
        }
        assert_eq!(
            form.cursor(),
            Row::Option {
                question: 0,
                option: 0
            }
        );
    }

    #[test]
    fn a_single_select_question_keeps_one_pick_and_other_replaces_it() {
        let mut form = AnswerForm::new(&[question("One?", false, &["a", "b"])]);
        form.toggle();
        form.down();
        form.toggle();
        assert!(!form.is_picked(0, 0));
        assert!(form.is_picked(0, 1));
        form.down();
        form.toggle();
        assert!(form.other_on(0));
        assert!(
            !form.is_picked(0, 1),
            "other clears a single question's pick"
        );
        *form.other_text_mut(0) = "mine".into();
        assert_eq!(form.answers().unwrap()["One?"], "mine");
        form.up();
        form.toggle();
        assert!(!form.other_on(0), "an option turns other off");
        assert_eq!(form.answers().unwrap()["One?"], "b");
    }

    #[test]
    fn a_multi_select_question_flips_each_row() {
        let mut form = AnswerForm::new(&[question("Any?", true, &["a", "b"])]);
        form.toggle();
        form.down();
        form.toggle();
        form.toggle();
        assert!(form.is_picked(0, 0));
        assert!(!form.is_picked(0, 1));
        form.down();
        form.toggle();
        *form.other_text_mut(0) = "x".into();
        assert_eq!(form.answers().unwrap()["Any?"], "a, x");
        form.toggle();
        assert_eq!(form.answers().unwrap()["Any?"], "a");
    }

    #[test]
    fn every_question_needs_an_answer() {
        let mut form = AnswerForm::new(&[
            question("One?", false, &["a"]),
            question("Two?", false, &["b"]),
        ]);
        form.toggle();
        assert_eq!(form.answers(), Err("Answer every question".to_string()));
        form.down();
        form.down();
        form.toggle();
        let answers = form.answers().unwrap();
        assert_eq!(answers["One?"], "a");
        assert_eq!(answers["Two?"], "b");
        assert_eq!(
            form.cursor(),
            Row::Option {
                question: 1,
                option: 0
            }
        );
    }

    #[test]
    fn an_other_that_is_on_but_empty_is_no_answer() {
        let mut form = AnswerForm::new(&[question("One?", false, &["a"])]);
        form.down();
        form.toggle();
        assert_eq!(form.on_other(), Some(0));
        assert!(form.answers().is_err());
    }
}
