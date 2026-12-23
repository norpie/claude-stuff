//! An agent's request for permission, put to the user as one question. Only the exact label of an
//! option that was offered allows anything.

use serde_json::Map;

use crate::protocol::{Answers, Question, QuestionOption};

const HEADER: &str = "Approval";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Allow,
    AllowForSession,
    Refuse,
    RefuseAndStop,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Self::Allow => "Allow",
            Self::AllowForSession => "Allow for this session",
            Self::Refuse => "Refuse",
            Self::RefuseAndStop => "Refuse and stop",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Chosen(Choice),
    /// No offered label: a refusal, with what the user said instead.
    Refused {
        say: Option<String>,
    },
}

pub(super) fn question(text: String, offered: &[Choice]) -> Question {
    Question {
        question: text,
        header: HEADER.to_string(),
        options: offered
            .iter()
            .map(|c| QuestionOption {
                label: c.label().to_string(),
                description: None,
                preview: None,
            })
            .collect(),
        multi_select: false,
        extra: Map::new(),
    }
}

/// What `answers` say to the question with the text `question`.
pub(super) fn verdict(question: &str, offered: &[Choice], answers: &Answers) -> Verdict {
    let given = answers.get(question).map_or("", String::as_str);
    match offered.iter().find(|c| c.label() == given) {
        Some(choice) => Verdict::Chosen(*choice),
        None => Verdict::Refused {
            say: (!given.trim().is_empty()).then(|| given.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Choice; 4] = [
        Choice::Allow,
        Choice::AllowForSession,
        Choice::Refuse,
        Choice::RefuseAndStop,
    ];

    fn said(offered: &[Choice], text: &str) -> Verdict {
        let answers = Answers::from([("Run it?".to_string(), text.to_string())]);
        verdict("Run it?", offered, &answers)
    }

    fn refused(say: Option<&str>) -> Verdict {
        Verdict::Refused {
            say: say.map(String::from),
        }
    }

    #[test]
    fn an_offered_label_is_that_choice() {
        for choice in ALL {
            assert_eq!(said(&ALL, choice.label()), Verdict::Chosen(choice));
        }
    }

    #[test]
    fn anything_but_an_exact_offered_label_refuses() {
        for text in [
            "allow",
            "Allow ",
            " Allow",
            "Allow, please",
            "yes",
            "Allow\n",
        ] {
            assert_eq!(said(&ALL, text), refused(Some(text)), "{text:?}");
        }
        assert_eq!(said(&ALL, ""), refused(None));
        assert_eq!(said(&ALL, "  "), refused(None));
        assert_eq!(verdict("Run it?", &ALL, &Answers::new()), refused(None));
        let other = Answers::from([("Another?".to_string(), "Allow".to_string())]);
        assert_eq!(verdict("Run it?", &ALL, &other), refused(None));
    }

    #[test]
    fn a_label_that_was_not_offered_allows_nothing() {
        let offered = [Choice::Allow];
        assert_eq!(
            said(&offered, "Allow for this session"),
            refused(Some("Allow for this session"))
        );
        assert_eq!(said(&[], "Allow"), refused(Some("Allow")));
    }

    #[test]
    fn the_question_offers_what_it_is_given() {
        let asked = question("Run it?".into(), &[Choice::Allow, Choice::RefuseAndStop]);
        assert_eq!(asked.header, "Approval");
        let labels: Vec<&str> = asked.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Allow", "Refuse and stop"]);
    }
}
