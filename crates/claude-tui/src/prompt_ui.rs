//! The prompt box under the transcript: its text and drafts, sending a prompt, a note or an action
//! to the session, and the `/` menu above it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_hub::protocol::{Action, ClientMsg, ServerMsg, SlashCommand};
use claude_transcript::commands::check_text;
use claude_transcript::starts::Want;
use tuidom::Document;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom_components::VimMode;
use tuidom_ui::{NodeRef, Signal, node_ref, state, untracked};

use crate::hubs::{self, Links, SharedSessions};
use crate::images;
use crate::nav;
use crate::render::Line;
use crate::requests::Reply;
use crate::session_ui::Target;
use crate::slash_menu::{query_of as slash_query_of, with_pickers};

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
    /// Images pasted from the clipboard, kept with the draft they were attached to.
    pub clips: Signal<Vec<Clip>>,
    clip_drafts: Arc<Mutex<BTreeMap<DraftKey, Vec<Clip>>>>,
    clip_count: Arc<AtomicU64>,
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
            clips: state(Vec::new()),
            clip_drafts: Arc::new(Mutex::new(BTreeMap::new())),
            clip_count: Arc::new(AtomicU64::new(0)),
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

    /// Gives the box the keyboard in vim's normal mode, which types nothing: `i` types at once
    /// and the global keys work at once.
    pub fn focus_normal(&self) {
        self.focus();
        self.vim_mode.set(VimMode::Normal);
    }

    /// Moves to another conversation's draft (None: no conversation is open): the text typed so
    /// far is kept for the one left.
    pub fn switch(&self, to: Option<DraftKey>) {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if *current == to {
            return;
        }
        let typed = untracked(|| self.text.get());
        let clips = untracked(|| self.clips.get());
        {
            let mut drafts = self.drafts.lock().unwrap_or_else(|e| e.into_inner());
            let mut kept = self.clip_drafts.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(from) = current.take() {
                if clips.is_empty() {
                    kept.remove(&from);
                } else {
                    kept.insert(from.clone(), clips);
                }
                if typed.is_empty() {
                    drafts.remove(&from);
                } else {
                    drafts.insert(from, typed);
                }
            }
        }
        let clips_next = to
            .as_ref()
            .and_then(|k| {
                self.clip_drafts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(k)
                    .cloned()
            })
            .unwrap_or_default();
        self.clips.set(clips_next);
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
        let clips = untracked(|| self.clips.get());
        let (rest, entries) = entries(&text, &clips);
        let text = rest.trim_end();
        if text.trim().is_empty() && entries.is_empty() {
            return;
        }
        let action = match agent {
            None => {
                let mut images = Vec::new();
                for entry in &entries {
                    match entry.prepared() {
                        Ok(image) => images.push(image),
                        Err(why) => {
                            self.error
                                .set(format!("Not sent · {} · {why}", entry.label));
                            return;
                        }
                    }
                }
                Action::Prompt {
                    text: text.to_string(),
                    images,
                }
            }
            Some(agent_id) => {
                if !entries.is_empty() {
                    self.error
                        .set("Not sent · images go to the main conversation".to_string());
                    return;
                }
                Action::Note {
                    agent_id: agent_id.to_string(),
                    text: text.to_string(),
                }
            }
        };
        if !text.trim().is_empty()
            && let Err(e) = check_text(text)
        {
            self.error.set(format!("Not sent · {e}"));
            return;
        }
        if self.act(target, agent, action) {
            self.text.set(String::new());
            self.clips.set(Vec::new());
        }
    }

    /// The chips under the box: the image files named by its lines, then the clipboard's images.
    pub fn strip(&self) -> Vec<Line> {
        let text = self.text.get();
        let clips = self.clips.get();
        entries(&text, &clips)
            .1
            .iter()
            .map(|e| images::chip_text(&e.label, e.media, e.len, e.refusal.as_deref()))
            .collect()
    }

    /// Ctrl-V: attaches the clipboard's image.
    fn attach_clipboard(&self) {
        self.error.set(String::new());
        let bytes = match images::clipboard_image() {
            Ok(bytes) => bytes,
            Err(why) => {
                self.error.set(format!("Not attached · {why}"));
                return;
            }
        };
        if let Err(why) = images::attachment(&bytes) {
            self.error.set(format!("Not attached · {why}"));
            return;
        }
        let text = untracked(|| self.text.get());
        let clips = untracked(|| self.clips.get());
        let taken = entries(&text, &clips)
            .1
            .iter()
            .filter(|e| e.refusal.is_none())
            .count();
        if taken >= images::MAX_IMAGES {
            self.error.set(format!(
                "Not attached · {} images at most",
                images::MAX_IMAGES
            ));
            return;
        }
        let n = self.clip_count.fetch_add(1, Ordering::Relaxed) + 1;
        let clip = Clip {
            label: format!("clipboard {n}"),
            bytes: Arc::new(bytes),
        };
        self.clips.update(|c| c.push(clip));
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
        let (reply, switches) = self.sessions.read(|s| {
            let switching = s.switching(&target.hub_id, &target.session_id);
            (s.request(&target.hub_id, &want).cloned(), switching.is_ok())
        });
        let menu = match reply {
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
        };
        match menu {
            Menu::Items(list) if switches => Menu::Items(with_pickers(list)),
            Menu::Message(_) if switches => Menu::Items(with_pickers(Vec::new())),
            menu => menu,
        }
    }

    /// Handles a key while the box has the keyboard: Esc in normal mode leaves it, keeping the
    /// draft; in the other modes the `TextArea` takes it (back to normal). True when it was taken
    /// here; the rest goes to the input (typing, newlines, the cursor, Enter's send) or on to the
    /// screen's own keys.
    pub fn key(&self, key: &mut KeyEvent) -> bool {
        if key.code == KeyCode::Char('v') && key.modifiers.contains(KeyModifiers::CONTROL) {
            key.prevent_default();
            self.attach_clipboard();
            return true;
        }
        if key.code == KeyCode::Backspace
            && untracked(|| self.text.get()).is_empty()
            && untracked(|| !self.clips.get().is_empty())
        {
            key.prevent_default();
            self.clips.update(|c| {
                c.pop();
            });
            return true;
        }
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

/// The `/` menu's query, none while the box starts with the path of an image.
fn query_of(text: &str) -> Option<&str> {
    slash_query_of(text).filter(|_| !images::first_line_is_image_path(text))
}

/// An image pasted from the clipboard.
#[derive(Debug, Clone)]
pub struct Clip {
    pub label: String,
    pub bytes: Arc<Vec<u8>>,
}

impl PartialEq for Clip {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && Arc::ptr_eq(&self.bytes, &other.bytes)
    }
}

enum Source {
    Path(PathBuf),
    Clip(Arc<Vec<u8>>),
}

/// An image about to go with the prompt, or the reason it can't.
struct Entry {
    label: String,
    media: Option<&'static str>,
    len: usize,
    refusal: Option<String>,
    source: Source,
}

impl Entry {
    /// The attachment to send: a file is read now.
    fn prepared(&self) -> Result<claude_hub::protocol::PromptImage, String> {
        if let Some(why) = &self.refusal {
            return Err(why.clone());
        }
        match &self.source {
            Source::Clip(bytes) => images::attachment(bytes),
            Source::Path(path) => {
                images::attachment(&std::fs::read(path).map_err(|_| "can't read".to_string())?)
            }
        }
    }
}

fn refusal(media: Option<&str>, len: usize) -> Option<String> {
    if len > images::MAX_BYTES {
        Some("too big".into())
    } else if media.is_none() {
        Some("not an image".into())
    } else {
        None
    }
}

/// The text without its image path lines, and the images it names and `clips` hold. Those past
/// the fourth are refused.
fn entries(text: &str, clips: &[Clip]) -> (String, Vec<Entry>) {
    let (rest, paths) = images::prompt_image_paths(text);
    let mut out = Vec::new();
    for path in paths {
        let label = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let entry = match images::file_head(&path) {
            Ok((media, len)) => Entry {
                label,
                media,
                len,
                refusal: refusal(media, len),
                source: Source::Path(path),
            },
            Err(_) => Entry {
                label,
                media: None,
                len: 0,
                refusal: Some("can't read".into()),
                source: Source::Path(path),
            },
        };
        out.push(entry);
    }
    for clip in clips {
        let media = images::sniff(&clip.bytes);
        out.push(Entry {
            label: clip.label.clone(),
            media,
            len: clip.bytes.len(),
            refusal: refusal(media, clip.bytes.len()),
            source: Source::Clip(clip.bytes.clone()),
        });
    }
    let mut taken = 0;
    for entry in &mut out {
        if entry.refusal.is_some() {
            continue;
        }
        if taken == images::MAX_IMAGES {
            entry.refusal = Some("too many".into());
        } else {
            taken += 1;
        }
    }
    (rest, out)
}
