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
}

impl AnswerForm {
    pub fn new(questions: &[Question]) -> AnswerForm {
        AnswerForm {
            questions: questions.to_vec(),
            picks: vec![Pick::default(); questions.len()],
        }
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

    #[test]
    fn an_other_that_is_on_but_empty_is_no_answer() {
        let mut form = AnswerForm::new(&[question("One?", false, &["a"])]);
        form.set_other_on(0, true);
        assert!(form.answers().is_err());
    }
}
