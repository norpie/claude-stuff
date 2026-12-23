//! Commands to a session (a prompt, an abort, a note to a subagent) and where each stands: this
//! app's own from the moment it sends one, and every client's as the hub reports them with
//! `ServerMsg::Command`. They aren't in the hub's numbered event log, so they live here and not in
//! the transcript's rows.

use std::collections::BTreeMap;

use crate::{CommandState, slash};
use claude_hub::protocol::{
    Action, ClientMsg, CommandInfo, CommandStatus, PromptImage, model_label,
};

use crate::transcript::{Item, Via};

/// The longest text the hub takes (`claude_hub::state::COMMAND_TEXT_MAX`, behind the library's
/// `server` feature).
pub const TEXT_MAX: usize = 100_000;
/// Images in one prompt, and the most one may be once decoded: the hub's limits
/// (`claude_hub::server::images`, behind the library's `server` feature).
pub const IMAGES_MAX: usize = 4;
pub const IMAGE_BYTES_MAX: usize = 5 * 1024 * 1024;
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
/// Commands kept per session; the oldest settled ones go first.
const KEPT: usize = 64;

#[derive(Debug, Clone, PartialEq)]
struct Command {
    info: CommandInfo,
    /// The hub has said something about it.
    heard: bool,
    /// Sent by this app.
    mine: bool,
    /// Arrival order here, for commands with the same time.
    order: u64,
}

impl Command {
    fn state(&self) -> CommandState {
        if self.heard {
            self.info.status.into()
        } else {
            CommandState::Sending
        }
    }

    fn settled(&self) -> bool {
        self.heard && self.info.status.is_final()
    }

    /// The conversation it shows in: the session's own, or the agent's for a note.
    fn conversation(&self) -> Option<&str> {
        match &self.info.action {
            Action::Note { agent_id, .. } => Some(agent_id),
            Action::Prompt { .. } | Action::Abort | Action::Stop | Action::SetModel { .. } => None,
        }
    }

    fn item(&self) -> Item {
        let slash = match &self.info.action {
            Action::Prompt { text, .. } => slash::parse(text).map(|(n, a)| slash::describe(n, a)),
            _ => None,
        };
        let (action, text) = match &self.info.action {
            Action::Prompt { text, images } => ("prompt", Some(prompt_row_text(text, images))),
            Action::Abort => ("abort", None),
            Action::Stop => ("stop", None),
            Action::Note { text, .. } => ("note", Some(text.clone())),
            Action::SetModel { model, effort } => {
                let asked: Vec<String> = model
                    .as_deref()
                    .map(model_label)
                    .into_iter()
                    .chain(effort.clone())
                    .collect();
                ("set_model", Some(asked.join(" · ")))
            }
        };
        Item::Command {
            id: format!("cmd:{}", self.info.command_id),
            at_ms: self.info.sent_ms,
            action,
            text,
            slash,
            state: self.state(),
            reason: self.info.reason.clone(),
            by: self.info.by.clone(),
            mine: self.mine,
            updated_ms: self.info.updated_ms,
        }
    }
}

/// One session's commands by id.
#[derive(Debug, Clone, Default)]
pub struct Commands {
    by_id: BTreeMap<String, Command>,
    next_order: u64,
}

impl Commands {
    /// Notes a command this app is about to send. `now` is the phone's clock, used only until the
    /// hub's word gives the command its time.
    pub fn sending(&mut self, session_id: &str, command_id: &str, action: Action, now: u64) {
        let order = self.bump();
        self.by_id.insert(
            command_id.to_string(),
            Command {
                info: CommandInfo {
                    session_id: session_id.to_string(),
                    command_id: command_id.to_string(),
                    action,
                    status: CommandStatus::Pending,
                    reason: None,
                    by: None,
                    sent_ms: now,
                    updated_ms: 0,
                },
                heard: false,
                mine: true,
                order,
            },
        );
        self.trim();
    }

    /// Takes back a command that couldn't be handed to the connection.
    pub fn not_sent(&mut self, command_id: &str) {
        if self.by_id.get(command_id).is_some_and(|c| !c.heard) {
            self.by_id.remove(command_id);
        }
    }

    /// The hub's word on a command. An older word than the one held (by `updated_ms`) is ignored;
    /// a settled command is only changed by a later word (the hub may correct a `lost`).
    pub fn apply(&mut self, info: &CommandInfo) -> bool {
        if let Some(c) = self.by_id.get_mut(&info.command_id) {
            if c.heard && info.updated_ms < c.info.updated_ms {
                return false;
            }
            if c.heard && c.info == *info {
                return false;
            }
            c.info = info.clone();
            c.heard = true;
            return true;
        }
        let order = self.bump();
        self.by_id.insert(
            info.command_id.clone(),
            Command {
                info: info.clone(),
                heard: true,
                mine: false,
                order,
            },
        );
        self.trim();
        true
    }

    /// This app's commands the hub hasn't acknowledged, to send again after a reconnect: one sent
    /// just before a connection died may never have reached the hub, and the hub answers a repeated
    /// id with the command's state instead of running it twice.
    pub fn unheard(&self) -> Vec<ClientMsg> {
        self.by_id
            .values()
            .filter(|c| c.mine && !c.heard)
            .map(|c| ClientMsg::Command {
                session_id: c.info.session_id.clone(),
                command_id: c.info.command_id.clone(),
                action: c.info.action.clone(),
            })
            .collect()
    }

    /// The hub restarted: it no longer knows the commands it had, so the unsettled ones it heard
    /// will get no more word.
    pub fn hub_restarted(&mut self) -> bool {
        let mut changed = false;
        for c in self.by_id.values_mut() {
            if c.heard && !c.info.status.is_final() {
                c.info.status = CommandStatus::Lost;
                c.info.reason = Some("hub_restarted".into());
                changed = true;
            }
        }
        changed
    }

    /// Places the commands of one conversation among its items: each after the last item from
    /// no later than it was sent. Those the hub hasn't heard of yet go at the end. A prompt whose
    /// row is there marks that row instead of showing twice, whatever the hub last said of it: a
    /// prompt queued behind a turn can be taken into that turn, so its row comes while the hub
    /// still has it as queued.
    pub fn place(&self, items: &mut Vec<Item>, agent_id: Option<&str>) {
        let mut mine: Vec<&Command> = self
            .by_id
            .values()
            .filter(|c| c.conversation() == agent_id)
            .collect();
        mine.sort_by_key(|c| (!c.heard, c.info.sent_ms, c.order));
        for c in mine {
            let at = if c.heard {
                items
                    .iter()
                    .rposition(|i| i.at_ms() <= c.info.sent_ms)
                    .map_or(0, |i| i + 1)
            } else {
                items.len()
            };
            if let Action::Prompt { text, images } = &c.info.action
                && c.heard
                && c.info.status != CommandStatus::Refused
                && let want = prompt_row_text(text, images)
                && let typed = slash::parse(&want).map(|(n, a)| slash::line(n, a))
                && let Some(via) = items[at..].iter_mut().find_map(|i| match i {
                    Item::Prompt {
                        text: t,
                        via: v @ None,
                        ..
                    } if t.trim() == want.trim() => Some(v),
                    Item::Slash {
                        line,
                        via: v @ None,
                        ..
                    } if typed.as_deref() == Some(line.as_str()) => Some(v),
                    _ => None,
                })
            {
                *via = Some(Via {
                    by: c.info.by.clone(),
                    mine: c.mine,
                });
                continue;
            }
            items.insert(at, c.item());
        }
    }

    fn bump(&mut self) -> u64 {
        self.next_order += 1;
        self.next_order
    }

    /// Keeps the last [`KEPT`], dropping the oldest settled first.
    fn trim(&mut self) {
        while self.by_id.len() > KEPT {
            let oldest = self
                .by_id
                .values()
                .filter(|c| c.settled())
                .min_by_key(|c| (c.info.updated_ms, c.order))
                .or_else(|| self.by_id.values().min_by_key(|c| c.order))
                .map(|c| c.info.command_id.clone());
            match oldest {
                Some(id) => self.by_id.remove(&id),
                None => break,
            };
        }
    }
}

/// The prompts among a conversation's placed items still waiting behind the running turn or not
/// yet taken by the session. One whose row has come gave way to it and isn't counted.
pub fn waiting_prompts(items: &[Item]) -> usize {
    items
        .iter()
        .filter(|i| {
            matches!(
                i,
                Item::Command {
                    action: "prompt",
                    state: CommandState::Sending
                        | CommandState::Pending
                        | CommandState::Delivered
                        | CommandState::Queued,
                    ..
                }
            )
        })
        .count()
}

/// The text of the row a prompt becomes in the transcript: the prompt, then a line
/// `[Image: <path>]` per image the hub stored (as the hub hands it to the session). A typed
/// command (`/x a`) is its own row text.
pub fn prompt_row_text(text: &str, images: &[PromptImage]) -> String {
    let mut out = text.trim_end().to_string();
    for path in images.iter().filter_map(|i| i.path.as_deref()) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("[Image: {path}]"));
    }
    out
}

/// Checks a prompt as the hub will: a text, or images alone; at most [`IMAGES_MAX`] of the allowed
/// types, each at most [`IMAGE_BYTES_MAX`] decoded.
pub fn check_prompt(text: &str, images: &[PromptImage]) -> Result<(), String> {
    if images.is_empty() {
        return check_text(text);
    }
    if text.len() > TEXT_MAX {
        return check_text(text);
    }
    if images.len() > IMAGES_MAX {
        return Err(format!("at most {IMAGES_MAX} images"));
    }
    for image in images {
        if !IMAGE_TYPES.contains(&image.media_type.as_str()) {
            return Err(format!(
                "{} isn't an image type the hub takes",
                image.media_type
            ));
        }
        let data = image.data.as_deref().ok_or("an image has no data")?;
        let padding = data.bytes().rev().take_while(|b| *b == b'=').count();
        let decoded = (data.len() / 4 * 3).saturating_sub(padding);
        if decoded == 0 {
            return Err("an image is empty".into());
        }
        if decoded > IMAGE_BYTES_MAX {
            return Err(format!("an image is over {} MB", IMAGE_BYTES_MAX >> 20));
        }
    }
    Ok(())
}

/// Checks a command's text as the hub will.
pub fn check_text(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("nothing to send".into());
    }
    if text.len() > TEXT_MAX {
        return Err(format!(
            "too long: {} bytes, the hub takes {TEXT_MAX}",
            text.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(
        id: &str,
        action: Action,
        status: CommandStatus,
        sent: u64,
        updated: u64,
    ) -> CommandInfo {
        CommandInfo {
            session_id: "s1".into(),
            command_id: id.into(),
            action,
            status,
            reason: None,
            by: Some("phone".into()),
            sent_ms: sent,
            updated_ms: updated,
        }
    }

    fn prompt(text: &str) -> Action {
        Action::Prompt {
            text: text.into(),
            images: Vec::new(),
        }
    }

    fn image(path: Option<&str>, data: Option<&str>) -> PromptImage {
        PromptImage {
            media_type: "image/png".into(),
            data: data.map(Into::into),
            path: path.map(Into::into),
        }
    }

    #[test]
    fn a_prompt_with_images_gives_way_to_its_row_with_the_image_lines() {
        let with = Action::Prompt {
            text: "what is this\n".into(),
            images: vec![
                image(Some("/run/a-1.png"), None),
                image(Some("/run/a-2.png"), None),
            ],
        };
        let mut c = Commands::default();
        c.apply(&info("c1", with, CommandStatus::Done, 5, 6));
        c.apply(&info("c2", prompt("/ping a b"), CommandStatus::Done, 7, 8));
        let row = |text: &str, at: u64| Item::Prompt {
            id: format!("r{at}"),
            at_ms: at,
            text: text.into(),
            from: None,
            via: None,
        };
        let mut items = vec![
            row(
                "what is this\n[Image: /run/a-1.png]\n[Image: /run/a-2.png]",
                6,
            ),
            row("/ping a b", 8),
        ];
        c.place(&mut items, None);
        assert_eq!(items.len(), 2, "both gave way to their rows: {items:?}");
        assert!(
            items
                .iter()
                .all(|i| matches!(i, Item::Prompt { via: Some(_), .. }))
        );
        // Without its row, the command shows with the same text.
        let mut none = Vec::new();
        c.place(&mut none, None);
        assert!(matches!(&none[0], Item::Command { text: Some(t), .. }
            if t == "what is this\n[Image: /run/a-1.png]\n[Image: /run/a-2.png]"));
    }

    #[test]
    fn a_sent_command_line_marks_its_slash_row_or_shows_as_the_event() {
        let slash_row = |at: u64| Item::Slash {
            id: "r1".into(),
            at_ms: at,
            line: "/compact keep notes".into(),
            text: "Requested compaction: keep notes".into(),
            via: None,
        };
        let mut c = Commands::default();
        c.apply(&info(
            "c1",
            prompt("/compact  keep notes "),
            CommandStatus::Done,
            10,
            12,
        ));
        let mut items = vec![slash_row(12)];
        c.place(&mut items, None);
        assert_eq!(items.len(), 1);
        assert!(matches!(&items[0], Item::Slash { via: Some(_), .. }));
        // A row after it was sent is its row; one from before isn't.
        let mut same = vec![slash_row(11)];
        c.place(&mut same, None);
        assert_eq!(same.len(), 1);
        let mut before = vec![slash_row(5)];
        c.place(&mut before, None);
        assert_eq!(before.len(), 2);
        let mut none = Vec::new();
        c.place(&mut none, None);
        assert!(matches!(&none[0], Item::Command { slash: Some(s), .. }
            if s == "Requested compaction: keep notes"));
    }

    #[test]
    fn a_prompt_is_checked_for_images_as_the_hub_will() {
        let ok = image(None, Some("aGk="));
        assert_eq!(check_prompt("", std::slice::from_ref(&ok)), Ok(()));
        assert!(check_prompt(" ", &[]).is_err());
        assert!(check_prompt("x", &vec![ok.clone(); 5]).is_err());
        let svg = PromptImage {
            media_type: "image/svg+xml".into(),
            ..ok.clone()
        };
        assert!(check_prompt("x", &[svg]).is_err());
        assert!(check_prompt("x", &[image(None, None)]).is_err());
        let big = "A".repeat((IMAGE_BYTES_MAX + 3) / 3 * 4 + 4);
        assert!(check_prompt("x", &[image(None, Some(&big))]).is_err());
        let edge = "A".repeat(IMAGE_BYTES_MAX / 3 * 4);
        assert_eq!(check_prompt("x", &[image(None, Some(&edge))]), Ok(()));
    }

    fn waiting(c: &Commands) -> usize {
        let mut items = Vec::new();
        c.place(&mut items, None);
        waiting_prompts(&items)
    }

    fn states(c: &Commands, agent: Option<&str>) -> Vec<(String, CommandState)> {
        let mut items = Vec::new();
        c.place(&mut items, agent);
        items
            .into_iter()
            .map(|i| match i {
                Item::Command { id, state, .. } => (id, state),
                other => panic!("not a command: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_command_goes_from_sending_through_the_hubs_word() {
        let mut c = Commands::default();
        c.sending("s1", "c1", prompt("go"), 5);
        assert_eq!(states(&c, None), [("cmd:c1".into(), CommandState::Sending)]);
        assert_eq!(c.unheard().len(), 1);
        assert_eq!(waiting(&c), 1);

        for (status, at) in [
            (CommandStatus::Pending, 10),
            (CommandStatus::Delivered, 11),
            (CommandStatus::Queued, 12),
        ] {
            assert!(c.apply(&info("c1", prompt("go"), status, 10, at)));
        }
        assert_eq!(states(&c, None)[0].1, CommandState::Queued);
        assert!(c.unheard().is_empty());
        // The same word again (the catch-up after a reconnect) changes nothing; an older one is
        // ignored.
        assert!(!c.apply(&info("c1", prompt("go"), CommandStatus::Queued, 10, 12)));
        assert!(!c.apply(&info("c1", prompt("go"), CommandStatus::Pending, 10, 10)));
        assert!(c.apply(&info("c1", prompt("go"), CommandStatus::Done, 10, 20)));
        assert_eq!(states(&c, None)[0].1, CommandState::Done);
        assert_eq!(waiting(&c), 0);
        // A later word corrects a settled one.
        let mut lost = info("c1", prompt("go"), CommandStatus::Lost, 10, 30);
        lost.reason = Some("reload".into());
        assert!(c.apply(&lost));
        assert_eq!(states(&c, None)[0].1, CommandState::Lost);
    }

    #[test]
    fn a_refusal_keeps_its_reason_and_other_clients_commands_show() {
        let mut c = Commands::default();
        c.sending("s1", "c1", Action::Abort, 5);
        let mut refused = info("c1", Action::Abort, CommandStatus::Refused, 10, 10);
        refused.reason = Some("not_busy".into());
        c.apply(&refused);
        c.apply(&info("other", prompt("hi"), CommandStatus::Pending, 11, 11));
        let mut items = Vec::new();
        c.place(&mut items, None);
        let summary: Vec<_> = items
            .iter()
            .map(|i| match i {
                Item::Command {
                    action,
                    state,
                    reason,
                    mine,
                    ..
                } => (*action, *state, reason.clone(), *mine),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    "abort",
                    CommandState::Refused,
                    Some("not_busy".into()),
                    true
                ),
                ("prompt", CommandState::Pending, None, false),
            ]
        );
    }

    #[test]
    fn a_model_switch_shows_what_it_asked_for() {
        let mut c = Commands::default();
        let switch = Action::SetModel {
            model: Some("claude-opus-5-6".into()),
            effort: Some("high".into()),
        };
        c.sending("s1", "m1", switch, 5);
        let mut items = Vec::new();
        c.place(&mut items, None);
        assert!(matches!(
            &items[0],
            Item::Command { action: "set_model", text: Some(t), .. } if t == "Opus 5.6 · high"
        ));
    }

    #[test]
    fn notes_show_in_their_agents_conversation() {
        let mut c = Commands::default();
        let note = Action::Note {
            agent_id: "a1".into(),
            text: "also check the tests".into(),
        };
        c.sending("s1", "n1", note, 5);
        c.sending("s1", "p1", prompt("go"), 6);
        assert_eq!(
            states(&c, Some("a1")),
            [("cmd:n1".into(), CommandState::Sending)]
        );
        assert_eq!(states(&c, None), [("cmd:p1".into(), CommandState::Sending)]);
        assert!(states(&c, Some("a2")).is_empty());
    }

    #[test]
    fn commands_go_by_their_time_among_the_items() {
        let notice = |id: &str, at: u64| Item::Notice {
            id: id.into(),
            at_ms: at,
            text: String::new(),
        };
        let mut c = Commands::default();
        c.apply(&info("c1", prompt("a"), CommandStatus::Done, 15, 15));
        c.apply(&info("c2", prompt("b"), CommandStatus::Queued, 15, 16));
        c.apply(&info("c0", prompt("z"), CommandStatus::Done, 1, 2));
        c.sending("s1", "c3", prompt("c"), 999_999);
        let mut items = vec![notice("n10", 10), notice("n20", 20), notice("n30", 30)];
        c.place(&mut items, None);
        let ids: Vec<&str> = items.iter().map(Item::id).collect();
        assert_eq!(
            ids,
            ["cmd:c0", "n10", "cmd:c1", "cmd:c2", "n20", "n30", "cmd:c3"]
        );
    }

    #[test]
    fn a_started_prompt_marks_its_row() {
        let prompt_item = |id: &str, at: u64, text: &str| Item::Prompt {
            id: id.into(),
            at_ms: at,
            text: text.into(),
            from: None,
            via: None,
        };
        let mut c = Commands::default();
        c.sending("s1", "c1", prompt(" go on\n"), 0);
        c.apply(&info("c1", prompt(" go on\n"), CommandStatus::Done, 10, 12));
        c.apply(&info("c2", prompt("later"), CommandStatus::Queued, 11, 11));
        c.apply(&info("c3", prompt("gone"), CommandStatus::Done, 11, 11));
        let mut items = vec![
            prompt_item("p0", 5, "go on"),
            prompt_item("p1", 12, "go on"),
        ];
        c.place(&mut items, None);
        let ids: Vec<&str> = items.iter().map(Item::id).collect();
        // c1 marks the row after it, not the earlier one with the same text; c3's row isn't kept.
        assert_eq!(ids, ["p0", "cmd:c2", "cmd:c3", "p1"]);
        assert!(matches!(&items[0], Item::Prompt { via: None, .. }));
        assert!(matches!(
            &items[3],
            Item::Prompt {
                via: Some(Via { mine: true, .. }),
                ..
            }
        ));
    }

    #[test]
    fn a_queued_prompt_gives_way_to_its_row() {
        let prompt_item = |id: &str, at: u64, text: &str| Item::Prompt {
            id: id.into(),
            at_ms: at,
            text: text.into(),
            from: None,
            via: None,
        };
        let notice = |id: &str, at: u64| Item::Notice {
            id: id.into(),
            at_ms: at,
            text: String::new(),
        };
        let mut c = Commands::default();
        c.sending("s1", "c1", prompt("hi"), 0);
        c.apply(&info("c1", prompt("hi"), CommandStatus::Queued, 15, 15));
        let mut refused = info("c2", prompt("again"), CommandStatus::Refused, 16, 16);
        refused.reason = Some("session_ended".into());
        c.apply(&refused);
        let mut items = vec![
            notice("tool1", 10),
            notice("tool2", 20),
            prompt_item("p1", 30, "hi"),
            prompt_item("p2", 40, "again"),
        ];
        c.place(&mut items, None);
        assert_eq!(waiting_prompts(&items), 0);
        let ids: Vec<&str> = items.iter().map(Item::id).collect();
        // The queued one shows once, as its row; a refused one never ran, so a row with its text
        // is someone else's.
        assert_eq!(ids, ["tool1", "cmd:c2", "tool2", "p1", "p2"]);
        assert!(matches!(
            &items[3],
            Item::Prompt {
                via: Some(Via { mine: true, .. }),
                ..
            }
        ));
        assert!(matches!(&items[4], Item::Prompt { via: None, .. }));
    }

    #[test]
    fn a_hub_restart_loses_what_it_held_and_resends_go_for_unheard_ones() {
        let mut c = Commands::default();
        c.apply(&info("c1", prompt("a"), CommandStatus::Queued, 1, 1));
        c.apply(&info("c2", prompt("b"), CommandStatus::Done, 1, 1));
        c.sending("s1", "c3", prompt("c"), 2);
        c.sending("s1", "gone", prompt("d"), 2);
        c.not_sent("gone");
        assert!(c.hub_restarted());
        let got = states(&c, None);
        assert_eq!(
            got,
            [
                ("cmd:c1".into(), CommandState::Lost),
                ("cmd:c2".into(), CommandState::Done),
                ("cmd:c3".into(), CommandState::Sending),
            ]
        );
        assert_eq!(
            c.unheard(),
            [ClientMsg::Command {
                session_id: "s1".into(),
                command_id: "c3".into(),
                action: prompt("c"),
            }]
        );
    }

    #[test]
    fn settled_commands_go_first_past_the_cap() {
        let mut c = Commands::default();
        c.sending("s1", "open", prompt("keep me"), 0);
        for i in 0..KEPT as u64 + 5 {
            c.apply(&info(
                &format!("c{i}"),
                Action::Abort,
                CommandStatus::Done,
                i,
                i,
            ));
        }
        let mut items = Vec::new();
        c.place(&mut items, None);
        assert_eq!(items.len(), KEPT);
        assert_eq!(items.last().unwrap().id(), "cmd:open");
        assert_eq!(items[0].id(), "cmd:c6");
    }

    #[test]
    fn texts_are_checked_as_the_hub_does() {
        assert!(check_text("  \n").is_err());
        assert!(check_text(&"x".repeat(TEXT_MAX + 1)).is_err());
        assert!(check_text("go").is_ok());
    }
}
