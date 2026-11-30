//! Questions on the phone: the message with one button per option, and reading the chosen option
//! back from the question's reply topic.

use std::collections::BTreeMap;
use std::io::Read;
use std::time::Duration;

use anyhow::Context;
use jiff::{SignedDuration, Timestamp};

use crate::config::Config;
use crate::ntfy::{self, Action, Message};
use crate::origin::Origin;
use crate::store::{Question, Status, Store};

pub const DEFAULT_TIMEOUT_SECS: u64 = 1800;
/// ntfy keeps messages 12 h by default, so a later reply could be gone before it is read.
pub const MAX_TIMEOUT_SECS: u64 = 12 * 3600;
pub const MAX_WAIT_SECS: u64 = 300;
/// ntfy shows at most 3 action buttons.
pub const MAX_OPTIONS: usize = 3;
pub const POLL_TIMEOUT: Duration = Duration::from_secs(10);
/// `ask` deletes questions settled longer ago than this.
pub const KEEP_SETTLED: SignedDuration = SignedDuration::from_hours(7 * 24);

/// A question checked and trimmed, ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub question: String,
    pub options: Vec<String>,
    pub timeout_secs: u64,
}

pub fn check(
    question: &str,
    options: &[String],
    timeout_secs: Option<u64>,
) -> Result<Checked, String> {
    let question = question.trim();
    if question.is_empty() {
        return Err("the question is empty".into());
    }
    let options: Vec<String> = options.iter().map(|o| o.trim().to_owned()).collect();
    if options.is_empty() || options.len() > MAX_OPTIONS {
        return Err(format!(
            "give 1 to {MAX_OPTIONS} options (the phone shows at most {MAX_OPTIONS} buttons), got {}",
            options.len()
        ));
    }
    if options.iter().any(|o| o.is_empty()) {
        return Err("an option is empty".into());
    }
    for (i, o) in options.iter().enumerate() {
        if options[..i].contains(o) {
            return Err(format!("option {o:?} is given twice"));
        }
    }
    let timeout_secs = timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
    if !(1..=MAX_TIMEOUT_SECS).contains(&timeout_secs) {
        return Err(format!(
            "timeout_secs must be 1 to {MAX_TIMEOUT_SECS} (ntfy's cache time), got {timeout_secs}"
        ));
    }
    Ok(Checked {
        question: question.to_owned(),
        options,
        timeout_secs,
    })
}

/// 12 random lower-case letters and digits: the reply topic is named after it, and ntfy topics
/// can't be listed, so it shouldn't be guessable.
pub fn new_id() -> anyhow::Result<String> {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0u8; 12];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .context("reading /dev/urandom")?;
    Ok(bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect())
}

/// The notification: the question as the body, and a button per option that publishes the
/// option to `reply_topic` with the reply token.
pub fn message(config: &Config, origin: &Origin, q: &Checked, reply_topic: &str) -> Message {
    let url = format!("{}/{reply_topic}", config.server.trim_end_matches('/'));
    let headers: BTreeMap<String, String> = config
        .reply_token
        .iter()
        .map(|t| ("Authorization".to_owned(), t.bearer()))
        .collect();
    Message {
        title: Some(origin.title("question")),
        body: q.question.clone(),
        priority: Some(4),
        tags: vec!["question".into()],
        actions: q
            .options
            .iter()
            .map(|o| Action::Http {
                label: o.clone(),
                url: url.clone(),
                method: None,
                headers: headers.clone(),
                body: Some(o.clone()),
                clear: true,
            })
            .collect(),
        ..Message::default()
    }
}

/// Reads the reply topics of `questions` and records each reply that is one of its question's
/// options. Returns how many answers were recorded; replies that aren't an option are logged and
/// ignored.
pub fn sync(
    config: &Config,
    store: &Store,
    questions: &[Question],
    now: Timestamp,
) -> anyhow::Result<usize> {
    let open: Vec<&Question> = questions
        .iter()
        .filter(|q| q.status(now) == Status::Open)
        .collect();
    let Some(since) = open.iter().map(|q| q.asked_at).min() else {
        return Ok(0);
    };
    let topics: Vec<&str> = open.iter().map(|q| q.reply_topic.as_str()).collect();
    let received = ntfy::poll(
        &config.server,
        &topics,
        config.token.as_ref(),
        since,
        POLL_TIMEOUT,
    )?;
    let mut recorded = 0;
    for m in received {
        let Some(q) = open.iter().find(|q| q.reply_topic == m.topic) else {
            continue;
        };
        let reply = m.message.trim();
        if !q.options.iter().any(|o| o == reply) {
            eprintln!(
                "claude-notify: ignored a reply to question {} that isn't one of its options: {reply:?}",
                q.id
            );
            continue;
        }
        if store.record_answer(&q.id, reply, now)? {
            recorded += 1;
        }
    }
    Ok(recorded)
}
