//! The prompt box under the transcript: its text and drafts, sending a prompt, a note or an action
//! to the session, and the `/` menu above it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{Action, ClientMsg, ServerMsg, SlashCommand};
use claude_transcript::commands::check_text;
use claude_transcript::starts::Want;
use tuidom::Document;
use tuidom::event::{KeyCode, KeyEvent};
use tuidom_components::VimMode;
use tuidom_ui::{NodeRef, Signal, node_ref, state, untracked};

use crate::hubs::{self, Links, SharedSessions};
use crate::nav;
use crate::requests::Reply;
use crate::session_ui::Target;
use crate::slash_menu::query_of;

/// How long to wait before asking again for a session's commands that failed or weren't there.
const RETRY_MS: u64 = 30_000;

/// A conversation's draft is kept under its hub, session and agent.
type DraftKey = (String, String, Option<String>);

/// What the `/` menu has: the session's commands once they are known, else why not.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Menu {
    #[default]
    Hidden,
    Loading,
    Message(String),
    Items(Vec<SlashCommand>),
}

impl Menu {
    /// What the box's footer says while the menu has no items.
    pub fn fact(&self) -> Option<&str> {
        match self {
            Menu::Loading => Some("Loading commands…"),
            Menu::Message(m) => Some(m),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct PromptBox {
    sessions: SharedSessions,
    links: Links,
    doc: Option<Document>,
    /// The box's text; the `TextArea` is bound to it.
    pub text: Signal<String>,
    /// The box has the keyboard.
    pub focused: Signal<bool>,
    /// The `TextArea`'s vim mode, two-way.
    pub vim_mode: Signal<VimMode>,
    /// The box's wrapper; the keyboard is the box's while it is somewhere under it.
    pub wrap: NodeRef,
    /// Why the last send didn't go, shown under the box until the next edit or send.
    pub error: Signal<String>,
    /// The text the menu was dismissed at, which keeps it closed until the text changes.
    pub dismissed: Signal<Option<String>>,
    drafts: Arc<Mutex<BTreeMap<DraftKey, String>>>,
    current: Arc<Mutex<Option<DraftKey>>>,
    counter: Arc<AtomicU64>,
    /// When each session's commands were last asked for.
    asked: Arc<Mutex<BTreeMap<(String, String), u64>>>,
}

impl PromptBox {
    pub fn new(sessions: SharedSessions, links: Links, doc: Option<Document>) -> PromptBox {
        PromptBox {
            sessions,
            links,
            doc,
            text: state(String::new()),
            focused: state(false),
            vim_mode: state(VimMode::Normal),
            wrap: node_ref(),
            error: state(String::new()),
            dismissed: state(None),
            drafts: Arc::new(Mutex::new(BTreeMap::new())),
            current: Arc::new(Mutex::new(None)),
            counter: Arc::new(AtomicU64::new(0)),
            asked: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// The box has the keyboard now (by the document, since a click or Tab can take it too).
    pub fn has_focus(&self) -> bool {
        let (Some(doc), Some(wrap)) = (&self.doc, self.wrap.node()) else {
            return false;
        };
        doc.focused().is_some_and(|f| nav::within(doc, f, wrap))
    }

    /// Gives the box the keyboard.
    pub fn focus(&self) {
        self.focused.set(true);
        self.vim_mode.set(VimMode::Insert);
        if let (Some(doc), Some(wrap)) = (&self.doc, self.wrap.node()) {
            nav::focus_in(doc, wrap);
        }
    }

    /// Moves to another conversation's draft (None: no conversation is open): the text typed so
    /// far is kept for the one left.
    pub fn switch(&self, to: Option<DraftKey>) {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if *current == to {
            return;
        }
        let typed = untracked(|| self.text.get());
        {
            let mut drafts = self.drafts.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(from) = current.take() {
                if typed.is_empty() {
                    drafts.remove(&from);
                } else {
                    drafts.insert(from, typed);
                }
            }
        }
        let next = to
            .as_ref()
            .and_then(|k| {
                self.drafts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(k)
                    .cloned()
            })
            .unwrap_or_default();
        *current = to;
        drop(current);
        self.text.set(next);
        self.focused.set(false);
    }

    /// What the box says while empty: the reason nothing can be sent, or what a send does.
    pub fn placeholder(&self, target: &Target, agent: Option<&str>) -> String {
        self.sessions.revision().get();
        self.sessions.read(
            |s| match s.can_send(&target.hub_id, &target.session_id, agent) {
                Err(reason) => reason.to_string(),
                Ok(()) if agent.is_some() => "Note to this agent".to_string(),
                Ok(()) if s.main_busy(&target.hub_id, &target.session_id) => {
                    "Queue a prompt".to_string()
                }
                Ok(()) => "Message the session".to_string(),
            },
        )
    }

    /// Sends the box's text: a prompt to the main conversation, a note to an agent. The box is
    /// cleared once the command is handed over.
    pub fn send_text(&self, target: &Target, agent: Option<&str>) {
        self.error.set(String::new());
        let text = untracked(|| self.text.get());
        let text = text.trim_end();
        if text.trim().is_empty() {
            return;
        }
        let action = match agent {
            None => Action::Prompt {
                text: text.to_string(),
                images: Vec::new(),
            },
            Some(agent_id) => Action::Note {
                agent_id: agent_id.to_string(),
                text: text.to_string(),
            },
        };
        if let Err(e) = check_text(text) {
            self.error.set(format!("Not sent · {e}"));
            return;
        }
        if self.act(target, agent, action) {
            self.text.set(String::new());
        }
    }

    /// Sends an action to the session (to an agent's note when `agent` is set). False, with the
    /// reason in `error`, when it wasn't handed over.
    pub fn act(&self, target: &Target, agent: Option<&str>, action: Action) -> bool {
        let (hub, session) = (target.hub_id.as_str(), target.session_id.as_str());
        if let Err(reason) = self.sessions.read(|s| s.can_send(hub, session, agent)) {
            self.error.set(format!("Not sent · {reason}"));
            return false;
        }
        let n = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        let id = format!("tui-{}-{n}", hubs::now_ms());
        self.sessions.change(|s| {
            s.sending_command(hub, session, &id, action.clone(), hubs::now_ms());
            (true, ())
        });
        let sent = self.links.send(
            hub,
            ClientMsg::Command {
                session_id: session.to_string(),
                command_id: id.clone(),
                action,
            },
        );
        if !sent {
            self.sessions.change(|s| {
                s.command_not_sent(hub, session, &id);
                (true, ())
            });
            self.error.set("Not sent · machine offline".to_string());
            return false;
        }
        true
    }

    /// Asks the hub for the session's commands when the box holds a `/` query on the main
    /// conversation: once, and again after 30 s when it failed or the session had none.
    pub fn ensure_commands(&self, target: &Target, agent: Option<&str>) {
        let text = self.text.get();
        let query = if agent.is_none() {
            query_of(&text)
        } else {
            None
        };
        if query.is_none() {
            return;
        }
        let want = Want::SlashCommands {
            session_id: target.session_id.clone(),
        };
        let now = hubs::now_ms();
        let key = (target.hub_id.clone(), target.session_id.clone());
        let reply = self
            .sessions
            .read(|s| s.request(&target.hub_id, &want).cloned());
        let last = self
            .asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .copied();
        let due = |t: Option<u64>| t.is_none_or(|t| now.saturating_sub(t) >= RETRY_MS);
        let ask = match &reply {
            None => true,
            Some(Reply::Waiting) => false,
            Some(Reply::Failed(_)) => due(last),
            Some(Reply::Answered(msg)) => {
                matches!(
                    &**msg,
                    ServerMsg::SlashCommands(l) if l.reason.is_some()
                ) && due(last)
            }
        };
        if !ask {
            return;
        }
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, now);
        let msg = self
            .sessions
            .change(|s| (false, s.ask(&target.hub_id, want, now, None)));
        if let Some(msg) = msg {
            self.links.send(&target.hub_id, msg);
        }
    }

    /// The menu for what the box holds.
    pub fn menu(&self, target: &Target, agent: Option<&str>) -> Menu {
        self.sessions.revision().get();
        let text = self.text.get();
        if query_of(&text).is_none() || agent.is_some() {
            return Menu::Hidden;
        }
        let want = Want::SlashCommands {
            session_id: target.session_id.clone(),
        };
        match self
            .sessions
            .read(|s| s.request(&target.hub_id, &want).cloned())
        {
            None | Some(Reply::Waiting) => Menu::Loading,
            Some(Reply::Failed(reason)) => Menu::Message(format!("No commands ({reason})")),
            Some(Reply::Answered(msg)) => match *msg {
                ServerMsg::SlashCommands(list) => match list.reason {
                    Some(reason) => Menu::Message(format!("No commands ({reason})")),
                    None if list.commands.is_empty() => Menu::Message("No commands".to_string()),
                    None => Menu::Items(list.commands),
                },
                _ => Menu::Hidden,
            },
        }
    }

    /// Handles a key while the box has the keyboard: Esc in normal mode leaves it, keeping the
    /// draft; in the other modes the `TextArea` takes it (back to normal). True when it was taken
    /// here; the rest goes to the input (typing, newlines, the cursor, Enter's send) or on to the
    /// screen's own keys.
    pub fn key(&self, key: &mut KeyEvent) -> bool {
        if key.code != KeyCode::Esc || untracked(|| self.vim_mode.get()) != VimMode::Normal {
            return false;
        }
        key.prevent_default();
        self.focused.set(false);
        if let Some(doc) = &self.doc {
            doc.blur();
        }
        true
    }
}
