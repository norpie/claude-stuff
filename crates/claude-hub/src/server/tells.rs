//! Tells a poster which of its actions the user marked done: the marks for one session are gathered
//! into one prompt, and each stays on its item until a session has it.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use super::{Shared, now_ms, short};
use crate::protocol::{Action, CommandStatus, QueueItem};
use crate::state::State;

const MIN_TICK: Duration = Duration::from_millis(50);
const MAX_TICK: Duration = Duration::from_secs(5);
/// How long a session that refused or lost a prompt is left alone.
const RETRY_AFTER_MS: u64 = 5 * 60 * 1000;
const PER_PROMPT: usize = 20;

/// A prompt whose fate is still open.
struct Sent {
    session: String,
    command_id: String,
    /// Item ids with the times of their marks.
    items: Vec<(String, u64)>,
    queued: bool,
}

#[derive(Default)]
struct Tells {
    inflight: Vec<Sent>,
    /// Session to the time before which nothing is sent to it.
    retry_at: HashMap<String, u64>,
}

pub(super) async fn run(sh: Arc<Shared>, tell_after: Duration) {
    let mut tick = tokio::time::interval((tell_after / 10).clamp(MIN_TICK, MAX_TICK));
    let mut tells = Tells::default();
    loop {
        tick.tick().await;
        tells.tick(&sh, tell_after.as_millis() as u64);
    }
}

impl Tells {
    fn tick(&mut self, sh: &Shared, after_ms: u64) {
        let mut state = sh.state();
        let mut queue = sh.queue();
        let now = now_ms();
        let mut changed = false;
        self.retry_at.retain(|_, at| *at > now);

        self.inflight.retain_mut(|sent| {
            let (status, reason) = state
                .command_outcome(&sent.session, &sent.command_id)
                .unwrap_or((CommandStatus::Lost, None));
            // Claude Code keeps its own queue over a plugin reload, which loses the command.
            let told = status == CommandStatus::Done
                || (status == CommandStatus::Lost
                    && sent.queued
                    && reason.as_deref() != Some("session_ended"));
            let ids = ids(&sent.items);
            let to = short(&sent.session);
            match status {
                CommandStatus::Pending | CommandStatus::Delivered => true,
                CommandStatus::Queued => {
                    if !sent.queued {
                        sent.queued = true;
                        for (id, at_ms) in &sent.items {
                            changed |= queue.tell_sent(id, *at_ms, true);
                        }
                    }
                    true
                }
                _ if told => {
                    for (id, at_ms) in &sent.items {
                        changed |= queue.told(id, *at_ms);
                    }
                    eprintln!("queue {ids} done marks told to {to}");
                    false
                }
                CommandStatus::Done | CommandStatus::Lost | CommandStatus::Refused => {
                    for (id, at_ms) in &sent.items {
                        changed |= queue.tell_sent(id, *at_ms, false);
                    }
                    eprintln!(
                        "queue {ids} done marks not told to {to}: {status:?} ({})",
                        reason.as_deref().unwrap_or("no reason")
                    );
                    self.retry_at
                        .insert(sent.session.clone(), now + RETRY_AFTER_MS);
                    false
                }
            }
        });

        for (session, items) in self.gather(&state, queue.untold()) {
            // After a restart the sessions need a moment to say hello, the poster among them.
            if items[0].1.max(sh.hub.started_ms) + after_ms > now {
                continue;
            }
            self.send(sh, &mut state, session, &items, now);
        }
        if changed {
            sh.save_queue(&queue);
        }
    }

    /// The untold marks that aren't on their way, by the session each would go to, oldest first.
    fn gather(
        &self,
        state: &State,
        untold: Vec<(QueueItem, u64)>,
    ) -> BTreeMap<String, Vec<(QueueItem, u64)>> {
        let mut out: BTreeMap<String, Vec<(QueueItem, u64)>> = BTreeMap::new();
        for (item, at_ms) in untold {
            let inflight = self.inflight.iter().any(|s| {
                s.items
                    .iter()
                    .any(|(id, at)| *id == item.id && *at == at_ms)
            });
            if inflight {
                continue;
            }
            let Some(session) = state.answer_target(&item.project.id, &item.session_id) else {
                continue;
            };
            if self.retry_at.contains_key(&session) {
                continue;
            }
            let items = out.entry(session).or_default();
            if items.len() < PER_PROMPT {
                items.push((item, at_ms));
            }
        }
        out
    }

    fn send(
        &mut self,
        sh: &Shared,
        state: &mut State,
        session: String,
        items: &[(QueueItem, u64)],
        now: u64,
    ) {
        let first = &items[0].0;
        let command_id = format!("queue-done-{}-{now}", first.id);
        let by = first.done_by.clone().unwrap_or_default();
        let marks: Vec<(String, u64)> = items
            .iter()
            .map(|(item, at_ms)| (item.id.clone(), *at_ms))
            .collect();
        let action = Action::Prompt {
            text: prompt(items),
            images: Vec::new(),
        };
        let refused = match state.command(&session, &command_id, action, &by, now) {
            Ok((sent, _)) if sent.status != CommandStatus::Refused => None,
            Ok((sent, _)) => Some(sent.reason.unwrap_or_else(|| "refused".to_string())),
            Err(e) => Some(e.as_str().to_string()),
        };
        sh.publish_commands(state);
        let ids = ids(&marks);
        match refused {
            Some(reason) => {
                eprintln!(
                    "queue {ids} done marks refused by {}: {reason}",
                    short(&session)
                );
                self.retry_at.insert(session, now + RETRY_AFTER_MS);
            }
            None => {
                eprintln!("queue {ids} done marks sent to {}", short(&session));
                self.inflight.push(Sent {
                    session,
                    command_id,
                    items: marks,
                    queued: false,
                });
            }
        }
    }
}

fn ids(items: &[(String, u64)]) -> String {
    let ids: Vec<&str> = items.iter().map(|(id, _)| id.as_str()).collect();
    ids.join(" ")
}

fn prompt(items: &[(QueueItem, u64)]) -> String {
    let named: Vec<String> = items
        .iter()
        .map(|(item, _)| format!("{} (\"{}\")", item.key, item.title))
        .collect();
    match &named[..] {
        [one] => format!("The user marked the review item {one} done."),
        _ => format!(
            "The user marked these review items done: {}.",
            named.join(", ")
        ),
    }
}
