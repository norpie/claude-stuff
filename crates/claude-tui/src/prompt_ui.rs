//! The prompt box under the transcript: its text and drafts, sending a prompt, a note or an action
//! to the session, and the `/` menu above it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{Action, ClientMsg, ServerMsg, SlashCommand};
use claude_transcript::commands::check_text;
use claude_transcript::starts::Want;
use tuidom::Document;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom_ui::{NodeRef, Signal, node_ref, state, untracked};

use crate::hubs::{self, Links, SharedSessions};
use crate::nav;
use crate::requests::Reply;
use crate::session_ui::Target;
use crate::slash_menu::{line, query_of, rank};
use crate::toasts::Toasts;

/// How long to wait before asking again for a session's commands that failed or weren't there.
const RETRY_MS: u64 = 30_000;

/// A conversation's draft is kept under its hub, session and agent.
type DraftKey = (String, String, Option<String>);

/// What the `/` menu shows above the box.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Menu {
    #[default]
    Hidden,
    Loading,
    Message(String),
    Items(Vec<SlashCommand>),
}

impl Menu {
    pub fn lines(&self) -> Vec<String> {
        match self {
            Menu::Hidden => Vec::new(),
            Menu::Loading => vec!["Loading commands…".to_string()],
            Menu::Message(m) => vec![m.clone()],
            Menu::Items(items) => items.iter().map(line).collect(),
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
    /// The box's wrapper; the keyboard is the box's while it is somewhere under it.
    pub wrap: NodeRef,
    toasts: Toasts,
    menu_sel: Signal<usize>,
    drafts: Arc<Mutex<BTreeMap<DraftKey, String>>>,
    current: Arc<Mutex<Option<DraftKey>>>,
    last_query: Arc<Mutex<Option<String>>>,
    counter: Arc<AtomicU64>,
    /// When each session's commands were last asked for.
    asked: Arc<Mutex<BTreeMap<(String, String), u64>>>,
}

impl PromptBox {
    pub fn new(
        sessions: SharedSessions,
        links: Links,
        doc: Option<Document>,
        toasts: Toasts,
    ) -> PromptBox {
        PromptBox {
            sessions,
            links,
            doc,
            text: state(String::new()),
            focused: state(false),
            wrap: node_ref(),
            toasts,
            menu_sel: state(0),
            drafts: Arc::new(Mutex::new(BTreeMap::new())),
            current: Arc::new(Mutex::new(None)),
            last_query: Arc::new(Mutex::new(None)),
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
            self.toasts.fail("Not sent", &e);
            return;
        }
        if self.act(target, agent, action) {
            self.text.set(String::new());
        }
    }

    /// Sends an action to the session (to an agent's note when `agent` is set). False, with a
    /// toast saying why, when it wasn't handed over.
    pub fn act(&self, target: &Target, agent: Option<&str>, action: Action) -> bool {
        let (hub, session) = (target.hub_id.as_str(), target.session_id.as_str());
        if let Err(reason) = self.sessions.read(|s| s.can_send(hub, session, agent)) {
            self.toasts.fail("Not sent", reason);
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
            self.toasts.fail("Not sent", "machine offline");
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
        {
            let mut last = self.last_query.lock().unwrap_or_else(|e| e.into_inner());
            if last.as_deref() != query {
                *last = query.map(str::to_string);
                self.menu_sel.set(0);
            }
        }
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
        let Some(query) = query_of(&text).filter(|_| agent.is_none()) else {
            return Menu::Hidden;
        };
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
                    None => {
                        let items: Vec<SlashCommand> =
                            rank(&list.commands, query).into_iter().cloned().collect();
                        if items.is_empty() {
                            Menu::Message("No matching commands".to_string())
                        } else {
                            Menu::Items(items)
                        }
                    }
                },
                _ => Menu::Hidden,
            },
        }
    }

    /// The menu's selection, which the menu's list shows and picks a row into.
    pub fn menu_signal(&self) -> Signal<usize> {
        self.menu_sel
    }

    /// The menu's selected line, kept within its items.
    pub fn selected(&self, menu: &Menu) -> usize {
        match menu {
            Menu::Items(items) => self.menu_sel.get().min(items.len() - 1),
            _ => 0,
        }
    }

    /// Handles a key while the box has the keyboard. True when it was taken here; the rest goes to
    /// the input (typing, newlines, the cursor) or on to the screen's own keys.
    pub fn key(&self, key: &mut KeyEvent, target: &Target, agent: Option<&str>) -> bool {
        let menu = untracked(|| self.menu(target, agent));
        let items = match &menu {
            Menu::Items(items) => Some(items),
            _ => None,
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let selected = items.map(|i| i[untracked(|| self.selected(&menu))].clone());
        match key.code {
            KeyCode::Esc => {
                key.prevent_default();
                self.focused.set(false);
                if let Some(doc) = &self.doc {
                    doc.blur();
                }
                true
            }
            KeyCode::Enter
                if !key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::SHIFT) =>
            {
                key.prevent_default();
                let text = untracked(|| self.text.get());
                match selected {
                    Some(c) if text.trim_end() != format!("/{}", c.name) => {
                        self.text.set(format!("/{} ", c.name));
                    }
                    _ => self.send_text(target, agent),
                }
                true
            }
            KeyCode::Tab => {
                let Some(c) = selected else {
                    return false;
                };
                key.prevent_default();
                self.text.set(format!("/{} ", c.name));
                true
            }
            KeyCode::Down | KeyCode::Char('n')
                if items.is_some() && (ctrl || key.code == KeyCode::Down) =>
            {
                key.prevent_default();
                let max = items.map_or(0, |i| i.len() - 1);
                self.menu_sel
                    .set((untracked(|| self.menu_sel.get()) + 1).min(max));
                true
            }
            KeyCode::Up | KeyCode::Char('p')
                if items.is_some() && (ctrl || key.code == KeyCode::Up) =>
            {
                key.prevent_default();
                self.menu_sel
                    .set(untracked(|| self.menu_sel.get()).saturating_sub(1));
                true
            }
            _ => false,
        }
    }
}
