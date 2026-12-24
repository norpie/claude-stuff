//! The paired hubs: their credentials on disk (one file per hub), one connection task per hub,
//! and the board they feed. Nothing here knows about Tauri.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use anyhow::{Context, bail};
use claude_hub::client::{self, Client, Credentials, Update};
use claude_hub::pairing::Pairing;
use claude_hub::protocol::{
    Action, Answers, ClientMsg, FolderCreated, FolderListing, GitCommitInfo, GitDiffRef, GitHead,
    GitStatusInfo, LocksInfo, ProjectList, ProjectSessions, QueueFile, QueueMark, ServerMsg,
    SlashCommandList, StartOptions, ToolImageRef,
};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::board::{self, HubBoard, HubKey, InboxItem, OlderAsk, SessionView, TranscriptHead};
use crate::git::{GitDiffView, GitLogView, Graph, parse_diff};
use crate::locks::{self, HubLocks, LocksView};
use crate::notifications::{Change, QUIET_TAG, Shown, tag_of};
use crate::queue::{self, HubQueue, QueueSource, QueueView};
use crate::settings::{Held, Quiet, Settings};
use crate::starts::{StartView, Starts, Waiting, Want};
use crate::usage::{self, HubUsage, Reading, UsageView};
use claude_transcript::transcript::Item;

/// How long a request for older rows waits for its page. A hub from before history pages
/// ignores the request.
const OLDER_WAIT: std::time::Duration = std::time::Duration::from_secs(20);
/// How long a request for roots, a folder or a new folder waits. A hub from before starting
/// sessions ignores them.
const REQUEST_WAIT: std::time::Duration = std::time::Duration::from_secs(20);
/// How long one part of a file may take, reconnects included, before the download fails.
const PART_WAIT: std::time::Duration = std::time::Duration::from_secs(45);

/// A queue item's file fetched from a hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    pub name: String,
    pub media_type: String,
    pub size: u64,
}

fn queue_file_refusal(reason: &str) -> String {
    match reason {
        "unknown_item" => "the item is gone".to_string(),
        "unknown_file" => "the file is gone".to_string(),
        "bad_offset" => "the hub lost its place in the file; try again".to_string(),
        "read_failed" => "the hub couldn't read the file".to_string(),
        other => format!("the hub refused the file: {other}"),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Connecting,
    Connected {
        address: String,
    },
    Disconnected {
        error: String,
        retry_in_s: u64,
    },
    /// The hub turned the device away (revoked, or its token is unknown); it must pair again.
    Refused {
        reason: String,
    },
}

struct Hub {
    machine: String,
    addresses: Vec<String>,
    status: Status,
    /// When the hub was first found unreachable, kept across retries; None while connected.
    down_since_ms: Option<u64>,
    board: HubBoard,
    starts: Starts,
    waiting: Waiting,
    /// The last usage the hub sent; kept while it is offline.
    usage: Option<Reading>,
    /// The last locks the hub sent; kept while it is offline.
    locks: Option<LocksInfo>,
    kick: Arc<Notify>,
    /// Counts the connections made, for a download that has to ask again on a new one.
    connects: watch::Sender<u64>,
    outbox: UnboundedSender<ClientMsg>,
    task: Option<JoinHandle<()>>,
    /// Tells this hub's task from one it replaced, which may still deliver an update.
    generation: u64,
    /// The hub's run, to tell a restart (which forgets the watches) from a reconnect.
    run_id: Option<String>,
    /// The sessions the hub says this device watches.
    watching: Vec<String>,
    queue: HubQueue,
}

/// The one open git log: which it is, where its pages stop and the lanes there.
struct OpenLog {
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
    /// Tells this log from the one that replaced it, for a reply that comes back late.
    epoch: u64,
    /// The first page's tips; empty until that page has come.
    tips: Vec<String>,
    /// The first page's HEAD; what `git_log_moved` compares.
    head: Option<GitHead>,
    held: u32,
    graph: Graph,
    more: bool,
}

/// How a notification's question is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// One of the question's option labels.
    Label(String),
    /// Free text, for "Other".
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HubView {
    pub hub_id: String,
    pub machine: String,
    pub addresses: Vec<String>,
    pub status: Status,
    pub down_since_ms: Option<u64>,
    /// What the hub offers beyond the base protocol (`busy`, `image`, `stop`, `clear`).
    pub features: Vec<String>,
}

/// A hub that offers an orchestrator.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OrchestratorView {
    pub hub_id: String,
    pub machine: String,
    /// The hub is connected.
    pub live: bool,
    /// The orchestrator that runs.
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardView {
    pub hubs: Vec<HubView>,
    /// In the machines' order.
    pub orchestrators: Vec<OrchestratorView>,
    /// Running sessions first (by project, then age), then the ended and disconnected ones,
    /// the latest first.
    pub sessions: Vec<SessionView>,
    /// Open questions across the hubs, oldest first.
    pub inbox: Vec<InboxItem>,
    /// This app's starts on each hub, oldest first.
    pub starts: Vec<StartView>,
    /// The review queue merged across the hubs.
    pub queue: QueueView,
}

/// A conversation: a session's own (`agent_id` None) or one of its agents'.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptKey {
    pub hub_id: String,
    pub session_id: String,
    pub agent_id: Option<String>,
}

/// Markdown as HTML for the page. Raw HTML in the text is shown as text, and links and images keep
/// only their text, so nothing from a session becomes markup the page acts on.
pub fn markdown_html(text: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let events = Parser::new_ext(text, options).filter_map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Some(Event::Text(raw)),
        Event::Start(Tag::Link { .. } | Tag::Image { .. })
        | Event::End(TagEnd::Link | TagEnd::Image) => None,
        other => Some(other),
    });
    let mut out = String::with_capacity(text.len() * 5 / 4);
    html::push_html(&mut out, events);
    out
}

/// An item as the page gets it: Markdown comes rendered.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemOut {
    #[serde(flatten)]
    pub item: Item,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
}

impl From<&Item> for ItemOut {
    fn from(item: &Item) -> ItemOut {
        ItemOut {
            html: item.markdown().map(markdown_html),
            item: item.clone(),
        }
    }
}

/// A change to the open transcript: its items from `from` up to the last `tail` are replaced by
/// `items`, and it has `len` items after. `base` is the `rev` it applies to (0: none, it is the
/// whole transcript); a page that has another `rev` asks for the whole transcript again.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TranscriptDelta {
    pub key: TranscriptKey,
    pub rev: u64,
    pub base: u64,
    pub from: usize,
    pub tail: usize,
    pub len: usize,
    pub items: Vec<ItemOut>,
    /// None when the hub no longer has the session.
    pub head: Option<TranscriptHead>,
}

/// The transcript the page shows, and what it was last sent of it.
struct Watched {
    key: TranscriptKey,
    rev: u64,
    /// Nothing sent yet since it was opened: the next delta is the whole transcript.
    fresh: bool,
    items: Vec<Item>,
    head: Option<TranscriptHead>,
}

pub struct Hubs {
    dir: PathBuf,
    device_name: String,
    hubs: Mutex<BTreeMap<String, Hub>>,
    next_generation: Mutex<u64>,
    changed: Notify,
    board_dirty: AtomicBool,
    transcript_dirty: AtomicBool,
    usage_dirty: AtomicBool,
    locks_dirty: AtomicBool,
    watched: Mutex<Option<Watched>>,
    shown: Mutex<Shown>,
    notification_changes: Mutex<Vec<Change>>,
    /// Whether the app is in the foreground; true until the platform says otherwise.
    foreground: AtomicBool,
    /// Makes this app's command ids unique within a millisecond.
    command_counter: AtomicU64,
    settings: Mutex<Settings>,
    held: Mutex<Held>,
    /// Notification answers sent and not yet settled: (hub id, question id) to the tag.
    answering: Mutex<BTreeMap<(String, String), String>>,
    /// A minute of the day standing in for the clock, for tests.
    clock: Mutex<Option<u32>>,
    /// When `QueueOpened` was last sent, to send it at most once a minute.
    opened_sent_ms: Mutex<Option<u64>>,
    /// The count notification is showing.
    quiet_standing: AtomicBool,
    git: Mutex<Option<OpenLog>>,
    git_epoch: AtomicU64,
    /// Commits asked per log page.
    git_page: AtomicU32,
}

/// `QueueOpened` goes out at most this often.
const OPENED_EVERY_MS: u64 = 60_000;

impl Hubs {
    /// `dir` holds one credentials file per hub, `<hub id>.json`.
    pub fn new(dir: PathBuf, device_name: String) -> Arc<Hubs> {
        let shown = Shown::load(&dir.with_file_name("notifications.json"));
        let settings = Settings::load(&dir.with_file_name("settings.json"));
        let held = Held::load(&dir.with_file_name("held.json"));
        Arc::new(Hubs {
            dir,
            device_name,
            hubs: Mutex::new(BTreeMap::new()),
            next_generation: Mutex::new(0),
            changed: Notify::new(),
            board_dirty: AtomicBool::new(true),
            transcript_dirty: AtomicBool::new(false),
            usage_dirty: AtomicBool::new(true),
            locks_dirty: AtomicBool::new(true),
            watched: Mutex::new(None),
            shown: Mutex::new(shown),
            notification_changes: Mutex::new(Vec::new()),
            foreground: AtomicBool::new(true),
            command_counter: AtomicU64::new(0),
            settings: Mutex::new(settings),
            held: Mutex::new(held),
            answering: Mutex::new(BTreeMap::new()),
            clock: Mutex::new(None),
            opened_sent_ms: Mutex::new(None),
            quiet_standing: AtomicBool::new(false),
            git: Mutex::new(None),
            git_epoch: AtomicU64::new(0),
            git_page: AtomicU32::new(200),
        })
    }

    /// Marks what changed and wakes whoever waits in [`Hubs::changed`].
    fn touch(&self, changed: board::Changed) {
        if changed.board {
            self.board_dirty.store(true, Ordering::Relaxed);
        }
        if changed.transcript {
            self.transcript_dirty.store(true, Ordering::Relaxed);
        }
        if changed.board || changed.transcript {
            self.changed.notify_one();
        }
    }

    fn touch_usage(&self) {
        self.usage_dirty.store(true, Ordering::Relaxed);
        self.changed.notify_one();
    }

    /// Whether the usage changed since the last call.
    pub fn take_usage_change(&self) -> bool {
        self.usage_dirty.swap(false, Ordering::Relaxed)
    }

    /// What the page shows of the hubs' usage: the freshest reading per account.
    pub fn usage(&self) -> UsageView {
        let hubs = self.lock();
        let mut list: Vec<HubUsage<'_>> = hubs
            .iter()
            .map(|(id, hub)| HubUsage {
                hub_id: id,
                machine: &hub.machine,
                reading: hub.usage.as_ref(),
            })
            .collect();
        list.sort_by(|a, b| a.machine.cmp(b.machine).then(a.hub_id.cmp(b.hub_id)));
        usage::choose(&list, now_ms() as i64)
    }

    fn touch_locks(&self) {
        self.locks_dirty.store(true, Ordering::Relaxed);
        self.changed.notify_one();
    }

    /// Whether the locks changed since the last call.
    pub fn take_locks_change(&self) -> bool {
        self.locks_dirty.swap(false, Ordering::Relaxed)
    }

    /// What the page shows of the hubs' locks.
    pub fn locks(&self) -> LocksView {
        let hubs = self.lock();
        let list: Vec<HubLocks<'_>> = hubs
            .iter()
            .map(|(id, hub)| HubLocks {
                hub_id: id,
                machine: &hub.machine,
                reachable: matches!(hub.status, Status::Connected { .. }),
                features: hub.board.features(),
                info: hub.locks.as_ref(),
            })
            .collect();
        locks::view(&list)
    }

    /// Whether the board changed since the last call.
    pub fn take_board_change(&self) -> bool {
        self.board_dirty.swap(false, Ordering::Relaxed)
    }

    fn watched(&self) -> MutexGuard<'_, Option<Watched>> {
        self.watched.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Shows `key`'s transcript from now on: the next [`Hubs::transcript_delta`] sends all of it.
    pub fn open_transcript(&self, key: TranscriptKey) {
        let mut watched = self.watched();
        let rev = watched.as_ref().map_or(0, |w| w.rev);
        if let Some(old) = watched.as_ref().filter(|w| w.key != key) {
            self.trim(&old.key);
        }
        let opened = (key.hub_id.clone(), key.session_id.clone());
        *watched = Some(Watched {
            key,
            rev,
            fresh: true,
            items: Vec::new(),
            head: None,
        });
        drop(watched);
        self.send_opened(&opened.0, &opened.1);
        self.touch(board::Changed::TRANSCRIPT);
    }

    /// Tells the hub the user is looking at the session, which withdraws its turn and notify
    /// notifications. An older hub ignores the message.
    fn send_opened(&self, hub_id: &str, session_id: &str) {
        if let Some(hub) = self.lock().get(hub_id) {
            let _ = hub.outbox.send(ClientMsg::Opened {
                session_id: session_id.to_string(),
            });
        }
    }

    /// The app came to the foreground or left it. Coming back with a transcript open tells the hub
    /// the session is being looked at.
    pub fn set_foreground(&self, on: bool) {
        self.foreground.store(on, Ordering::Relaxed);
        if on {
            let key = self.watched().as_ref().map(|w| w.key.clone());
            if let Some(key) = key {
                self.send_opened(&key.hub_id, &key.session_id);
            }
        }
    }

    /// Whether the app is in the foreground now.
    pub fn foreground(&self) -> bool {
        self.foreground.load(Ordering::Relaxed)
    }

    /// The notifications to post or cancel since the last call.
    pub fn take_notification_changes(&self) -> Vec<Change> {
        std::mem::take(
            &mut *self
                .notification_changes
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        )
    }

    fn queue_changes(&self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        self.notification_changes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(changes);
        self.changed.notify_one();
    }

    pub fn settings(&self) -> Settings {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Takes new settings after checking them, and saves them. A save that fails is logged: the
    /// settings hold until the app restarts.
    pub fn set_settings(&self, settings: Settings) -> anyhow::Result<()> {
        Quiet::new(
            settings.quiet.on,
            &settings.quiet.start,
            &settings.quiet.end,
        )
        .map_err(anyhow::Error::msg)?;
        let path = self.dir.with_file_name("settings.json");
        if let Err(e) = settings.save(&path) {
            crate::keepalive::log(&format!("saving {}: {e}", path.display()));
        }
        *self.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
        Ok(())
    }

    /// Makes `minute` (of the day) the time the quiet hours see, instead of the clock; `None`
    /// goes back to the clock. For tests.
    pub fn set_clock(&self, minute: Option<u32>) {
        *self.clock.lock().unwrap_or_else(|e| e.into_inner()) = minute;
    }

    fn minute(&self) -> u32 {
        let fixed = *self.clock.lock().unwrap_or_else(|e| e.into_inner());
        fixed.unwrap_or_else(local_minute)
    }

    /// The once-a-minute check at `minute`: when the quiet hours have just ended after holding a
    /// review notification and items are still unseen, queues one notification with their count.
    pub fn quiet_tick(&self, minute: u32) {
        let loaded = self
            .hubs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|h| h.queue.loaded());
        let unseen = loaded.then(|| self.view().queue.unseen.len());
        let quiet = self.settings().quiet;
        let post = {
            let shown = self.shown();
            self.held.lock().unwrap_or_else(|e| e.into_inner()).tick(
                &quiet,
                minute,
                unseen,
                &|tag| shown.post_of_tag(tag),
            )
        };
        if let Some(mut post) = post {
            post.at_ms = now_ms();
            if post.tag == QUIET_TAG {
                self.quiet_standing.store(true, Ordering::Relaxed);
            }
            self.queue_changes(vec![Change::Post(post)]);
        }
    }

    /// `quiet_tick` at the time on the clock.
    pub fn quiet_tick_now(&self) {
        self.quiet_tick(self.minute());
    }

    fn queue_hub<'a>(
        hubs: &'a mut BTreeMap<String, Hub>,
        hub_id: &str,
    ) -> anyhow::Result<&'a mut Hub> {
        let hub = hubs.get_mut(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        if !hub.board.features().iter().any(|f| f == "queue") {
            bail!("{}'s hub has no review queue", hub.machine);
        }
        Ok(hub)
    }

    /// Marks a review item seen, sends it to the back, or marks an action done.
    pub fn queue_mark(&self, hub_id: &str, item_id: &str, mark: QueueMark) -> anyhow::Result<()> {
        {
            let mut hubs = self.lock();
            let hub = Self::queue_hub(&mut hubs, hub_id)?;
            if !hub.queue.has_item(item_id) {
                bail!("that item is gone");
            }
            let msg = ClientMsg::QueueMark {
                item_id: item_id.to_string(),
                mark,
            };
            if hub.outbox.send(msg).is_err() {
                bail!("the connection to {} has stopped", hub.machine);
            }
            hub.queue.sending_mark(item_id, mark, now_ms());
        }
        self.touch(board::Changed {
            board: true,
            transcript: false,
        });
        Ok(())
    }

    /// Answers a decision. The hub routes it to a live session of the item's project.
    pub fn queue_answer(&self, hub_id: &str, item_id: &str, text: &str) -> anyhow::Result<()> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 4000 {
            bail!("an answer is 1 to 4000 characters");
        }
        {
            let mut hubs = self.lock();
            let hub = Self::queue_hub(&mut hubs, hub_id)?;
            if !hub.queue.has_item(item_id) {
                bail!("that item is gone");
            }
            let msg = ClientMsg::QueueAnswer {
                item_id: item_id.to_string(),
                text: text.to_string(),
            };
            if hub.outbox.send(msg).is_err() {
                bail!("the connection to {} has stopped", hub.machine);
            }
            hub.queue.sending_answer(item_id);
        }
        self.touch(board::Changed {
            board: true,
            transcript: false,
        });
        Ok(())
    }

    /// The page shows the queue: tells every connected hub with a queue, at most once a minute,
    /// and takes down the quiet hours' count notification.
    pub fn queue_opened(&self, now_ms: u64) {
        if self.quiet_standing.swap(false, Ordering::Relaxed) {
            self.queue_changes(vec![Change::Cancel {
                tag: QUIET_TAG.into(),
            }]);
        }
        {
            let mut sent = self
                .opened_sent_ms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if sent.is_some_and(|at| now_ms.saturating_sub(at) < OPENED_EVERY_MS) {
                return;
            }
            *sent = Some(now_ms);
        }
        for hub in self.lock().values() {
            if matches!(hub.status, Status::Connected { .. })
                && hub.board.features().iter().any(|f| f == "queue")
            {
                let _ = hub.outbox.send(ClientMsg::QueueOpened);
            }
        }
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues the notification again with `error` on it, after an answer from it failed.
    pub fn repost(&self, tag: &str, error: &str) {
        let change = self.shown().repost(tag, error);
        self.queue_changes(change.into_iter().collect());
    }

    /// Answers the single question a notification stands for.
    pub fn answer_choice(
        &self,
        hub_id: &str,
        session_id: &str,
        question_id: &str,
        choice: Choice,
    ) -> anyhow::Result<()> {
        let text = {
            let hubs = self.lock();
            let hub = hubs.get(hub_id).context("that machine isn't paired")?;
            let open = hub
                .board
                .open_question(session_id, question_id)
                .context("the question is no longer open")?;
            let [question] = open.questions.as_slice() else {
                bail!("the question has several parts; answer it in the app");
            };
            question.question.clone()
        };
        let (Choice::Label(answer) | Choice::Text(answer)) = choice;
        let key = (hub_id.to_string(), question_id.to_string());
        let tag = self.shown().tag_of_question(hub_id, question_id);
        if let Some(tag) = tag {
            self.answering
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key.clone(), tag);
        }
        let sent = self.answer(
            hub_id,
            session_id,
            question_id,
            Answers::from([(text, answer)]),
        );
        if sent.is_err() {
            self.answering
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
        }
        sent
    }

    /// The hub's verdict on an answer given from a notification: a refused one puts the
    /// notification back with the reason.
    fn answer_settled(&self, hub_id: &str, question_id: &str, accepted: bool, reason: &str) {
        let tag = self
            .answering
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(hub_id.to_string(), question_id.to_string()));
        if let (Some(tag), false) = (tag, accepted) {
            self.repost(&tag, reason);
        }
    }

    /// Drops the shown posts Android no longer has (`active`: the tags it shows), except those the
    /// quiet hours are holding.
    pub fn keep_only_active(&self, active: &[String]) {
        let held = self
            .held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tags()
            .to_vec();
        let dropped = self.shown().keep_only(active, &held);
        if dropped > 0 {
            crate::keepalive::log(&format!("{dropped} notifications are gone from Android"));
        }
    }

    /// Starts or stops watching a session: its turn ends notify this device while watched.
    pub fn watch(&self, hub_id: &str, session_id: &str, on: bool) -> anyhow::Result<()> {
        let hubs = self.lock();
        let hub = hubs.get(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        if !hub.board.features().iter().any(|f| f == "notifications") {
            bail!("{}'s hub doesn't send notifications", hub.machine);
        }
        let sent = hub.outbox.send(ClientMsg::Watch {
            session_id: session_id.to_string(),
            watch: on,
        });
        if sent.is_err() {
            bail!("the connection to {} has stopped", hub.machine);
        }
        Ok(())
    }

    /// The session in view with the app in the foreground, if it is on `hub_id`.
    fn looking_on(&self, hub_id: &str) -> Option<String> {
        if !self.foreground.load(Ordering::Relaxed) {
            return None;
        }
        self.watched()
            .as_ref()
            .filter(|w| w.key.hub_id == hub_id)
            .map(|w| w.key.session_id.clone())
    }

    pub fn close_transcript(&self) {
        if let Some(old) = self.watched().take() {
            self.trim(&old.key);
        }
    }

    fn trim(&self, key: &TranscriptKey) {
        if let Some(hub) = self.lock().get_mut(&key.hub_id) {
            hub.board.trim(&key.session_id, key.agent_id.as_deref());
        }
    }

    /// Asks the hub for the conversation's next older page, unless one is out or its start is
    /// here. Must run inside a tokio runtime.
    pub fn load_older(self: &Arc<Self>, key: &TranscriptKey) -> anyhow::Result<()> {
        let mut hubs = self.lock();
        let hub = hubs
            .get_mut(&key.hub_id)
            .context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        let Some(ask) = hub
            .board
            .ask_older(&key.session_id, key.agent_id.as_deref())
        else {
            return Ok(());
        };
        self.send_ask(&key.hub_id, hub, ask);
        drop(hubs);
        self.touch(board::Changed::TRANSCRIPT);
        Ok(())
    }

    fn send_ask(self: &Arc<Self>, hub_id: &str, hub: &mut Hub, ask: OlderAsk) {
        if hub.outbox.send(ask.msg()).is_err() {
            hub.board.no_answer(&ask, None);
            return;
        }
        let hubs = Arc::clone(self);
        let hub_id = hub_id.to_string();
        let generation = hub.generation;
        tokio::spawn(async move {
            tokio::time::sleep(OLDER_WAIT).await;
            let mut all = hubs.lock();
            let Some(hub) = all.get_mut(&hub_id).filter(|h| h.generation == generation) else {
                return;
            };
            if hub.board.no_answer(&ask, Some("no_answer")) {
                drop(all);
                hubs.touch(board::Changed::TRANSCRIPT);
            }
        });
    }

    /// What changed in the open transcript since the last call, if anything.
    pub fn transcript_delta(&self) -> Option<TranscriptDelta> {
        let fresh = self.watched().as_ref().is_some_and(|w| w.fresh);
        if !self.transcript_dirty.swap(false, Ordering::Relaxed) && !fresh {
            return None;
        }
        let key = self.watched().as_ref()?.key.clone();
        let view = {
            let hubs = self.lock();
            hubs.get(&key.hub_id).and_then(|hub| {
                let hub_key = HubKey {
                    hub_id: &key.hub_id,
                    connected: matches!(hub.status, Status::Connected { .. }),
                    watching: &hub.watching,
                };
                hub.board
                    .transcript(&hub_key, &key.session_id, key.agent_id.as_deref())
            })
        };
        let (head, items) = match view {
            Some(view) => (Some(view.head), view.items),
            None => (None, Vec::new()),
        };
        let mut watched = self.watched();
        // The page may have opened another transcript meanwhile; that one gets its own delta.
        let w = watched.as_mut().filter(|w| w.key == key)?;
        let base = if w.fresh { 0 } else { w.rev };
        let (from, tail) = if w.fresh {
            (0, 0)
        } else {
            let from = w
                .items
                .iter()
                .zip(&items)
                .position(|(a, b)| a != b)
                .unwrap_or(w.items.len().min(items.len()));
            // Rows added above (older pages) leave the items below as they were.
            let tail = w.items[from..]
                .iter()
                .rev()
                .zip(items[from..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            (from, tail)
        };
        if !w.fresh && from == items.len() && items.len() == w.items.len() && head == w.head {
            return None;
        }
        w.rev += 1;
        w.fresh = false;
        let delta = TranscriptDelta {
            key,
            rev: w.rev,
            base,
            from,
            tail,
            len: items.len(),
            items: items[from..items.len() - tail]
                .iter()
                .map(ItemOut::from)
                .collect(),
            head: head.clone(),
        };
        w.items = items;
        w.head = head;
        Some(delta)
    }

    /// Sends an answer to an open question. The hub's reply shows in the transcript.
    pub fn answer(
        &self,
        hub_id: &str,
        session_id: &str,
        question_id: &str,
        answers: Answers,
    ) -> anyhow::Result<()> {
        let mut hubs = self.lock();
        let hub = hubs.get_mut(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!(
                "{} is offline; the answer can go once it is back",
                hub.machine
            );
        }
        let open = hub
            .board
            .open_question(session_id, question_id)
            .context("the question is no longer open")?;
        board::check_answers(open, &answers).map_err(anyhow::Error::msg)?;
        hub.board.sending(session_id, question_id);
        let sent = hub.outbox.send(ClientMsg::Answer {
            session_id: session_id.to_string(),
            question_id: question_id.to_string(),
            answers,
        });
        if sent.is_err() {
            hub.board.not_sent(session_id, question_id);
            bail!("the connection to {} has stopped", hub.machine);
        }
        drop(hubs);
        self.touch(board::Changed::BOTH);
        Ok(())
    }

    /// Sends a command to a session: a prompt, an abort, or a note to one of its agents. Returns
    /// the command's id; where it stands shows in the transcript as the hub reports it.
    pub fn command(
        &self,
        hub_id: &str,
        session_id: &str,
        action: Action,
    ) -> anyhow::Result<String> {
        let mut hubs = self.lock();
        let hub = hubs.get_mut(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        hub.board
            .check_command(session_id, &action)
            .map_err(anyhow::Error::msg)?;
        let now = now_ms();
        let n = self.command_counter.fetch_add(1, Ordering::Relaxed);
        let command_id = format!("app-{now}-{n}");
        hub.board
            .command_sending(session_id, &command_id, action.clone(), now);
        let sent = hub.outbox.send(ClientMsg::Command {
            session_id: session_id.to_string(),
            command_id: command_id.clone(),
            action,
        });
        if sent.is_err() {
            hub.board.command_not_sent(session_id, &command_id);
            bail!("the connection to {} has stopped", hub.machine);
        }
        drop(hubs);
        self.touch(board::Changed::TRANSCRIPT);
        Ok(command_id)
    }

    /// Asks a hub for something it answers to this app alone, and waits for the answer.
    async fn request(&self, hub_id: &str, want: Want) -> anyhow::Result<ServerMsg> {
        let (reply, machine) = {
            let mut hubs = self.lock();
            let hub = hubs.get_mut(hub_id).context("that machine isn't paired")?;
            if !matches!(hub.status, Status::Connected { .. }) {
                bail!("{} is offline", hub.machine);
            }
            let reply = hub.waiting.add(want.clone());
            if hub.outbox.send(want.msg()).is_err() {
                bail!("the connection to {} has stopped", hub.machine);
            }
            (reply, hub.machine.clone())
        };
        match tokio::time::timeout(REQUEST_WAIT, reply).await {
            Ok(Ok(msg)) => Ok(msg),
            Ok(Err(_)) => bail!("the connection to {machine} dropped; try again"),
            Err(_) => {
                bail!("{machine}'s hub didn't answer; it may be an older version")
            }
        }
    }

    /// [`Hubs::request`] for a part of a file, asked again when the connection is replaced: the
    /// app drops it itself on each return to the foreground. `resume` also waits for a hub that
    /// has gone offline.
    async fn file_part(&self, hub_id: &str, want: Want, resume: bool) -> anyhow::Result<ServerMsg> {
        let (mut connects, machine) = {
            let hubs = self.lock();
            let hub = hubs.get(hub_id).context("that machine isn't paired")?;
            (hub.connects.subscribe(), hub.machine.clone())
        };
        let ask = async {
            loop {
                connects.borrow_and_update();
                let error = tokio::select! {
                    reply = self.request(hub_id, want.clone()) => match reply {
                        Ok(msg) => return Ok(msg),
                        Err(e) => e,
                    },
                    Ok(()) = connects.changed() => continue,
                };
                if connects.has_changed().unwrap_or(false) {
                    continue;
                }
                if !resume {
                    return Err(error);
                }
                let offline = self
                    .lock()
                    .get(hub_id)
                    .is_none_or(|h| !matches!(h.status, Status::Connected { .. }));
                if !offline {
                    bail!("{machine}'s hub stopped answering; try again");
                }
                if connects.changed().await.is_err() {
                    return Err(error);
                }
            }
        };
        match tokio::time::timeout(PART_WAIT, ask).await {
            Ok(reply) => reply,
            Err(_) => bail!("the connection to {machine} dropped; try again"),
        }
    }

    /// The hub's roots and models for starting sessions.
    pub async fn start_options(&self, hub_id: &str) -> anyhow::Result<StartOptions> {
        match self.request(hub_id, Want::Roots).await? {
            ServerMsg::Roots(options) => Ok(options),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// A folder under one of the hub's roots; a refusal is in its `reason`.
    pub async fn list_folder(
        &self,
        hub_id: &str,
        root: &str,
        path: &str,
    ) -> anyhow::Result<FolderListing> {
        let want = Want::Folder {
            root: root.to_string(),
            path: path.to_string(),
        };
        match self.request(hub_id, want).await? {
            ServerMsg::Folder(listing) => Ok(listing),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// Makes a folder under one of the hub's roots; a refusal is in the answer's `reason`.
    pub async fn create_folder(
        &self,
        hub_id: &str,
        root: &str,
        path: &str,
        name: &str,
    ) -> anyhow::Result<FolderCreated> {
        let want = Want::Created {
            root: root.to_string(),
            path: path.to_string(),
            name: name.to_string(),
        };
        match self.request(hub_id, want).await? {
            ServerMsg::FolderCreated(created) => Ok(created),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// The folders under the hub's roots that have past sessions, most recent first.
    pub async fn projects(&self, hub_id: &str) -> anyhow::Result<ProjectList> {
        match self.request(hub_id, Want::Projects).await? {
            ServerMsg::Projects(list) => Ok(list),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// A project's past sessions, most recent first; a refusal is in the answer's `reason`.
    pub async fn project_sessions(
        &self,
        hub_id: &str,
        root: &str,
        path: &str,
    ) -> anyhow::Result<ProjectSessions> {
        let want = Want::ProjectSessions {
            root: root.to_string(),
            path: path.to_string(),
        };
        match self.request(hub_id, want).await? {
            ServerMsg::ProjectSessions(list) => Ok(list),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// The slash commands a session can run; `reason` says why when there is no list.
    pub async fn slash_commands(
        &self,
        hub_id: &str,
        session_id: &str,
    ) -> anyhow::Result<SlashCommandList> {
        let want = Want::SlashCommands {
            session_id: session_id.to_string(),
        };
        match self.request(hub_id, want).await? {
            ServerMsg::SlashCommands(list) => Ok(list),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// A prompt's stored image as a `data:` URL; a refusal is an error naming the reason.
    pub async fn prompt_image(&self, hub_id: &str, path: &str) -> anyhow::Result<String> {
        let want = Want::Image {
            path: path.to_string(),
        };
        self.image_url(hub_id, want).await
    }

    /// An image of a tool call as a `data:` URL; a refusal is an error naming the reason.
    pub async fn tool_image(&self, hub_id: &str, tool: ToolImageRef) -> anyhow::Result<String> {
        self.image_url(hub_id, Want::ToolImage(tool)).await
    }

    async fn image_url(&self, hub_id: &str, want: Want) -> anyhow::Result<String> {
        match self.request(hub_id, want).await? {
            ServerMsg::Image(image) => match (image.reason, image.media_type, image.data) {
                (Some(reason), _, _) => bail!("the hub refused the image: {reason}"),
                (None, Some(media_type), Some(data)) => {
                    Ok(format!("data:{media_type};base64,{data}"))
                }
                _ => bail!("the hub sent no image"),
            },
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// The file at `index` of a queue item, from a connected hub that can send files.
    pub fn queue_file_info(
        &self,
        hub_id: &str,
        item_id: &str,
        index: u32,
    ) -> anyhow::Result<QueueFile> {
        let hubs = self.lock();
        let hub = hubs.get(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        if !hub.board.features().iter().any(|f| f == "queue_files") {
            bail!("{}'s hub can't send files; update it", hub.machine);
        }
        hub.queue
            .file(item_id, index)
            .context("the item is gone or has no such file")
    }

    /// Fetches a queue item's file into `dest_dir/<file id>/<name>`, chunk after chunk. A file
    /// already there with the full size is returned as it is. `dest_dir` is kept within
    /// `QUEUE_CACHE_MAX`, apart from the file just fetched. `progress` gets the bytes written so
    /// far after each chunk.
    pub async fn queue_file(
        &self,
        hub_id: &str,
        item_id: &str,
        index: u32,
        dest_dir: &Path,
        progress: &(dyn Fn(u64) + Sync),
    ) -> anyhow::Result<SavedFile> {
        use base64::Engine;
        let file = self.queue_file_info(hub_id, item_id, index)?;
        if file.id.is_empty() || !file.id.chars().all(|c| c.is_ascii_alphanumeric()) {
            bail!("the hub sent a bad file id");
        }
        let name = crate::files::safe_name(&file.name);
        let folder = dest_dir.join(&file.id);
        let target = folder.join(&name);
        let saved = SavedFile {
            path: target.clone(),
            name,
            media_type: file.media_type.clone(),
            size: file.size,
        };
        if std::fs::metadata(&target).is_ok_and(|m| m.is_file() && m.len() == file.size) {
            // The mtime is what `prune` goes by.
            let _ = std::fs::File::options()
                .write(true)
                .open(&target)
                .and_then(|f| f.set_modified(SystemTime::now()));
            return Ok(saved);
        }
        std::fs::create_dir_all(&folder).context("can't make the folder for the file")?;
        // A thumbnail and a Download of the same file may run at once, so each writes its own part.
        static PARTS: AtomicU64 = AtomicU64::new(0);
        let n = PARTS.fetch_add(1, Ordering::Relaxed);
        let part = dest_dir.join(format!("{}.{n}.part", file.id));
        let result = async {
            let mut out = std::fs::File::create(&part).context("can't write the file")?;
            let mut offset = 0u64;
            loop {
                let want = Want::QueueFile {
                    item_id: item_id.to_string(),
                    index,
                    offset,
                };
                let ServerMsg::QueueFile(chunk) = self.file_part(hub_id, want, offset > 0).await?
                else {
                    bail!("unexpected answer from the hub");
                };
                if let Some(reason) = &chunk.reason {
                    bail!("{}", queue_file_refusal(reason));
                }
                if chunk.file_id.as_deref() != Some(file.id.as_str()) || chunk.size != file.size {
                    bail!("the file changed on the hub; try again");
                }
                let bytes = chunk
                    .data
                    .as_deref()
                    .and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok())
                    .context("the hub sent no data")?;
                if chunk.offset != offset {
                    bail!("the hub sent the wrong part of the file; try again");
                }
                std::io::Write::write_all(&mut out, &bytes).context("can't write the file")?;
                offset += bytes.len() as u64;
                progress(offset);
                if offset >= file.size {
                    break;
                }
                if bytes.is_empty() {
                    bail!("the hub's file ended early; try again");
                }
            }
            if offset != file.size {
                bail!("the file came out the wrong size; try again");
            }
            drop(out);
            std::fs::rename(&part, &target).context("can't save the file")?;
            anyhow::Ok(())
        }
        .await;
        if let Err(e) = result {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        crate::files::prune(dest_dir, crate::files::QUEUE_CACHE_MAX, Some(&folder));
        Ok(saved)
    }

    /// How many commits a log page asks for; tests use a small one.
    pub fn set_git_page(&self, n: u32) {
        self.git_page.store(n, Ordering::Relaxed);
    }

    /// Fails unless the hub is paired, connected and can read git; returns its machine.
    fn git_hub(&self, hub_id: &str) -> anyhow::Result<String> {
        let hubs = self.lock();
        let hub = hubs.get(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        if !hub.board.features().iter().any(|f| f == "git") {
            bail!("{}'s hub can't read git; update it", hub.machine);
        }
        Ok(hub.machine.clone())
    }

    /// The first page of a session's (or agent's) repo log, or with `more` the next one of the
    /// open log. A `more` the open log can't continue starts the log over (`reset`).
    pub async fn git_log(
        &self,
        hub_id: &str,
        session_id: &str,
        agent_id: Option<String>,
        more: bool,
    ) -> anyhow::Result<GitLogView> {
        let machine = self.git_hub(hub_id)?;
        let limit = Some(self.git_page.load(Ordering::Relaxed));
        let mut reset = more;
        if more {
            let next = {
                let open = self.git.lock().unwrap();
                match open.as_ref() {
                    Some(o)
                        if o.hub_id == hub_id
                            && o.session_id == session_id
                            && o.agent_id == agent_id
                            && !o.tips.is_empty() =>
                    {
                        Some((o.epoch, o.held, o.tips.clone(), o.more))
                    }
                    _ => None,
                }
            };
            if let Some((epoch, held, tips, has_more)) = next {
                if !has_more {
                    return Ok(GitLogView {
                        hub_id: hub_id.to_string(),
                        machine,
                        session_id: session_id.to_string(),
                        agent_id,
                        folder: None,
                        head: None,
                        rows: Vec::new(),
                        from: held,
                        more: false,
                        reset: false,
                        reason: None,
                    });
                }
                let want = Want::GitLog {
                    session_id: session_id.to_string(),
                    agent_id: agent_id.clone(),
                    skip: held,
                    tips,
                    limit,
                };
                let ServerMsg::GitLog(page) = self.request(hub_id, want).await? else {
                    bail!("unexpected answer");
                };
                if page.reason.as_deref() != Some("unknown_commit") {
                    let mut open = self.git.lock().unwrap();
                    let Some(o) = open.as_mut().filter(|o| o.epoch == epoch && o.held == held)
                    else {
                        bail!("superseded");
                    };
                    let rows = if page.reason.is_none() {
                        o.held += page.commits.len() as u32;
                        o.more = page.more;
                        o.graph.add(&page.commits)
                    } else {
                        Vec::new()
                    };
                    return Ok(GitLogView {
                        hub_id: hub_id.to_string(),
                        machine,
                        session_id: page.session_id,
                        agent_id: page.agent_id,
                        folder: page.folder,
                        head: page.head,
                        rows,
                        from: held,
                        more: o.more && page.reason.is_none(),
                        reset: false,
                        reason: page.reason,
                    });
                }
            }
            reset = true;
        }

        let epoch = self.git_epoch.fetch_add(1, Ordering::Relaxed) + 1;
        *self.git.lock().unwrap() = Some(OpenLog {
            hub_id: hub_id.to_string(),
            session_id: session_id.to_string(),
            agent_id: agent_id.clone(),
            epoch,
            tips: Vec::new(),
            head: None,
            held: 0,
            graph: Graph::default(),
            more: false,
        });
        let want = Want::GitLog {
            session_id: session_id.to_string(),
            agent_id: agent_id.clone(),
            skip: 0,
            tips: Vec::new(),
            limit,
        };
        let ServerMsg::GitLog(page) = self.request(hub_id, want).await? else {
            bail!("unexpected answer");
        };
        let mut open = self.git.lock().unwrap();
        let Some(o) = open.as_mut().filter(|o| o.epoch == epoch) else {
            bail!("superseded");
        };
        let rows = if page.reason.is_none() {
            o.tips = page.tips.clone();
            o.head = page.head.clone();
            o.held = page.commits.len() as u32;
            o.more = page.more;
            o.graph.add(&page.commits)
        } else {
            Vec::new()
        };
        Ok(GitLogView {
            hub_id: hub_id.to_string(),
            machine,
            session_id: page.session_id,
            agent_id: page.agent_id,
            folder: page.folder,
            head: page.head,
            rows,
            from: 0,
            more: page.reason.is_none() && page.more,
            reset,
            reason: page.reason,
        })
    }

    /// Whether the log has moved since its first page was read: true when the open log is another
    /// one or has no first page yet, when the hub refuses, or when the tips (as a set) or HEAD
    /// differ. Asks a first page of one commit and leaves the open log alone, so paging goes on.
    pub async fn git_log_moved(
        &self,
        hub_id: &str,
        session_id: &str,
        agent_id: Option<String>,
    ) -> anyhow::Result<bool> {
        self.git_hub(hub_id)?;
        let open = {
            let open = self.git.lock().unwrap();
            match open.as_ref() {
                Some(o)
                    if o.hub_id == hub_id
                        && o.session_id == session_id
                        && o.agent_id == agent_id
                        && !o.tips.is_empty() =>
                {
                    Some((o.tips.clone(), o.head.clone()))
                }
                _ => None,
            }
        };
        let Some((tips, head)) = open else {
            return Ok(true);
        };
        let want = Want::GitLog {
            session_id: session_id.to_string(),
            agent_id,
            skip: 0,
            tips: Vec::new(),
            limit: Some(1),
        };
        let ServerMsg::GitLog(page) = self.request(hub_id, want).await? else {
            bail!("unexpected answer");
        };
        if page.reason.is_some() {
            return Ok(true);
        }
        let set = |v: &[String]| v.iter().cloned().collect::<std::collections::BTreeSet<_>>();
        Ok(set(&page.tips) != set(&tips) || page.head != head)
    }

    /// A commit's message and files; a refusal is in the answer's `reason`.
    pub async fn git_commit(
        &self,
        hub_id: &str,
        session_id: &str,
        agent_id: Option<String>,
        oid: &str,
    ) -> anyhow::Result<GitCommitInfo> {
        self.git_hub(hub_id)?;
        let want = Want::GitCommit {
            session_id: session_id.to_string(),
            agent_id,
            oid: oid.to_string(),
        };
        match self.request(hub_id, want).await? {
            ServerMsg::GitCommit(info) => Ok(info),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// The uncommitted changes; a refusal is in the answer's `reason`.
    pub async fn git_status(
        &self,
        hub_id: &str,
        session_id: &str,
        agent_id: Option<String>,
    ) -> anyhow::Result<GitStatusInfo> {
        self.git_hub(hub_id)?;
        let want = Want::GitStatus {
            session_id: session_id.to_string(),
            agent_id,
        };
        match self.request(hub_id, want).await? {
            ServerMsg::GitStatus(info) => Ok(info),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// One file's diff split into lines; a refusal is in the answer's `reason`.
    pub async fn git_diff(&self, hub_id: &str, diff: GitDiffRef) -> anyhow::Result<GitDiffView> {
        self.git_hub(hub_id)?;
        match self.request(hub_id, Want::GitDiff(diff)).await? {
            ServerMsg::GitDiff(d) => Ok(GitDiffView {
                lines: parse_diff(&d.text),
                diff: d.diff,
                total: d.lines,
                cut: d.cut,
                binary: d.binary,
                reason: d.reason,
            }),
            other => bail!("unexpected answer {other:?}"),
        }
    }

    /// Asks the hub to start a session in a folder, or to resume a past one of it (`resume`, no
    /// agent). Returns the start's id; how it goes shows in the board's `starts`.
    pub fn start_session(
        &self,
        hub_id: &str,
        root: &str,
        path: &str,
        model: Option<String>,
        agent: Option<String>,
        resume: Option<String>,
    ) -> anyhow::Result<String> {
        self.start_session_on(hub_id, root, path, model, agent, resume, None)
    }

    /// [`Hubs::start_session`] on the named backend (None: Claude).
    #[allow(clippy::too_many_arguments)]
    pub fn start_session_on(
        &self,
        hub_id: &str,
        root: &str,
        path: &str,
        model: Option<String>,
        agent: Option<String>,
        resume: Option<String>,
        backend: Option<String>,
    ) -> anyhow::Result<String> {
        let mut hubs = self.lock();
        let hub = hubs.get_mut(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        let now = now_ms();
        let n = self.command_counter.fetch_add(1, Ordering::Relaxed);
        let start_id = format!("app-start-{now}-{n}");
        let mut msg = hub
            .starts
            .sending(&start_id, root, path, model, agent, resume, now);
        if let Some(backend) = &backend
            && let Some(named) = hub.starts.on_backend(&start_id, backend)
        {
            msg = named;
        }
        if hub.outbox.send(msg).is_err() {
            hub.starts.not_sent(&start_id);
            bail!("the connection to {} has stopped", hub.machine);
        }
        drop(hubs);
        self.touch(board::Changed::BOTH);
        Ok(start_id)
    }

    /// Asks the hub to start its orchestrator. Returns the start's id, like
    /// [`Hubs::start_session`].
    pub fn start_orchestrator(&self, hub_id: &str) -> anyhow::Result<String> {
        let mut hubs = self.lock();
        let hub = hubs.get_mut(hub_id).context("that machine isn't paired")?;
        if !matches!(hub.status, Status::Connected { .. }) {
            bail!("{} is offline", hub.machine);
        }
        let now = now_ms();
        let n = self.command_counter.fetch_add(1, Ordering::Relaxed);
        let start_id = format!("app-start-{now}-{n}");
        let msg = hub.starts.sending_orchestrator(&start_id, now);
        if hub.outbox.send(msg).is_err() {
            hub.starts.not_sent(&start_id);
            bail!("the connection to {} has stopped", hub.machine);
        }
        drop(hubs);
        self.touch(board::Changed::BOTH);
        Ok(start_id)
    }

    /// The hub that has the session, for a link that names only the session.
    pub fn hub_of_session(&self, session_id: &str) -> Option<String> {
        self.lock()
            .iter()
            .find(|(_, hub)| hub.board.has_session(session_id))
            .map(|(id, _)| id.clone())
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Hub>> {
        self.hubs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn path_of(&self, hub_id: &str) -> anyhow::Result<PathBuf> {
        let safe = !hub_id.is_empty()
            && hub_id.len() <= 64
            && hub_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !safe {
            bail!("unusable hub id {hub_id:?}");
        }
        Ok(self.dir.join(format!("{hub_id}.json")))
    }

    /// Starts a connection for every saved hub. Must run inside a tokio runtime. Returns the
    /// files it couldn't read.
    pub fn start_saved(self: &Arc<Self>) -> Vec<String> {
        let mut errors = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return errors;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        paths.sort();
        for path in paths {
            match Credentials::load(&path) {
                Ok(creds)
                    if self.path_of(&creds.hub_id).ok().as_deref() == Some(path.as_path()) =>
                {
                    let client = Client::new(creds.clone(), saver(path));
                    self.start(creds, client, Status::Connecting, None);
                }
                Ok(_) => errors.push(format!("{}: names another hub", path.display())),
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        errors
    }

    /// Pairs with the hub in `payload` (the text of `claude-hub pair`'s QR code), saves its
    /// credentials and starts its connection. Pairing again with a hub already here replaces it.
    /// Returns the hub's machine name. The hub lists this device under `name`, trimmed; when it is
    /// `None` or empty, under the default name.
    pub async fn pair(
        self: &Arc<Self>,
        payload: &str,
        name: Option<&str>,
    ) -> anyhow::Result<String> {
        let pairing = Pairing::parse(payload.trim()).context("not a claude-hub pairing code")?;
        let path = self.path_of(&pairing.hub_id)?;
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        let (creds, connection) = client::pair(&pairing, name.unwrap_or(&self.device_name)).await?;
        creds.save(&path)?;
        let machine = connection.hub.machine.clone();
        let address = connection.address.clone();
        let run_id = connection.hub.run_id.clone();
        let client = Client::with_connection(creds.clone(), connection, saver(path));
        self.start(creds, client, Status::Connected { address }, Some(run_id));
        Ok(machine)
    }

    fn start(
        self: &Arc<Self>,
        creds: Credentials,
        client: Client,
        status: Status,
        run_id: Option<String>,
    ) {
        let generation = {
            let mut next = self
                .next_generation
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *next += 1;
            *next
        };
        let kick = Arc::new(Notify::new());
        let outbox = client.outbox();
        let hub_id = creds.hub_id.clone();
        let mut hubs = self.lock();
        if let Some(old) = hubs.get_mut(&hub_id)
            && let Some(task) = old.task.take()
        {
            task.abort();
        }
        let task = tokio::spawn(run(
            Arc::clone(self),
            hub_id.clone(),
            generation,
            client,
            Arc::clone(&kick),
        ));
        let mut starts = Starts::default();
        if let Some(run_id) = &run_id {
            starts.set_run(run_id);
        }
        hubs.insert(
            hub_id,
            Hub {
                machine: creds.machine,
                addresses: creds.addresses,
                status,
                down_since_ms: None,
                board: HubBoard::default(),
                starts,
                waiting: Waiting::default(),
                usage: None,
                locks: None,
                kick,
                connects: watch::Sender::new(0),
                outbox,
                task: Some(task),
                generation,
                run_id,
                watching: Vec::new(),
                queue: HubQueue::default(),
            },
        );
        drop(hubs);
        self.touch(board::Changed::BOTH);
        self.touch_usage();
        self.touch_locks();
    }

    /// Forgets a hub: stops its connection and deletes its credentials. The hub still lists the
    /// device until `claude-hub clients revoke` removes it.
    pub fn remove(&self, hub_id: &str) -> anyhow::Result<bool> {
        let path = self.path_of(hub_id)?;
        let removed = self.lock().remove(hub_id);
        let cancels = self.shown().forget_hub(hub_id);
        self.queue_changes(cancels);
        if let Some(task) = removed.as_ref().and_then(|h| h.task.as_ref()) {
            task.abort();
        }
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("can't delete {}", path.display())),
        }
        self.touch(board::Changed::BOTH);
        self.touch_usage();
        self.touch_locks();
        Ok(removed.is_some())
    }

    /// Drops every hub's connection and connects again at once, resuming where it left off: for
    /// when the app returns to the foreground or the network comes back, when a connection may
    /// have died without a word or a retry may be waiting out its backoff.
    pub fn reconnect(&self) {
        for hub in self.lock().values() {
            hub.kick.notify_one();
        }
    }

    /// Like [`Hubs::reconnect`], for one hub.
    pub fn reconnect_one(&self, hub_id: &str) {
        if let Some(hub) = self.lock().get(hub_id) {
            hub.kick.notify_one();
        }
    }

    /// Waits until something on the board may have changed since the last call.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    pub fn view(&self) -> BoardView {
        let hubs = self.lock();
        let mut sessions = Vec::new();
        let mut inbox = Vec::new();
        let mut views = Vec::new();
        let mut orchestrators = Vec::new();
        let mut starts = Vec::new();
        let live: Vec<_> = hubs.values().map(|h| h.board.live_projects()).collect();
        for (id, hub) in hubs.iter() {
            starts.extend(hub.starts.views(id, |s| hub.board.has_session(s)));
            let key = HubKey {
                hub_id: id,
                connected: matches!(hub.status, Status::Connected { .. }),
                watching: &hub.watching,
            };
            if let Some(session) = hub.board.orchestrator() {
                orchestrators.push(OrchestratorView {
                    hub_id: id.clone(),
                    machine: hub.machine.clone(),
                    live: key.connected,
                    session_id: session.map(str::to_string),
                });
            }
            sessions.extend(hub.board.views(&key));
            inbox.extend(hub.board.inbox(&key));
            views.push(HubView {
                hub_id: id.clone(),
                machine: hub.machine.clone(),
                addresses: hub.addresses.clone(),
                status: hub.status.clone(),
                down_since_ms: hub.down_since_ms,
                features: hub.board.features().to_vec(),
            });
        }
        views.sort_by(|a, b| a.machine.cmp(&b.machine).then(a.hub_id.cmp(&b.hub_id)));
        orchestrators.sort_by(|a, b| a.machine.cmp(&b.machine).then(a.hub_id.cmp(&b.hub_id)));
        let sessions = order_sessions(sessions);
        inbox.sort_by_key(|q| q.asked_ms);
        starts.sort_by_key(|s| s.sent_ms);
        let sources: Vec<QueueSource<'_>> = hubs
            .iter()
            .zip(&live)
            .map(|((id, hub), live_projects)| QueueSource {
                hub_id: id,
                machine: &hub.machine,
                connected: matches!(hub.status, Status::Connected { .. }),
                live_projects,
                queue: &hub.queue,
            })
            .collect();
        let queue = queue::view(&sources, now_ms());
        BoardView {
            hubs: views,
            orchestrators,
            sessions,
            inbox,
            starts,
            queue,
        }
    }

    fn on_update(self: &Arc<Self>, hub_id: &str, generation: u64, update: Update) {
        // Before the hubs lock: `open_transcript` takes the two in the other order.
        let looking = self.looking_on(hub_id);
        let mut hubs = self.lock();
        let Some(hub) = hubs.get_mut(hub_id).filter(|h| h.generation == generation) else {
            return;
        };
        let hub_info_or_status = match &update {
            Update::Message(ServerMsg::Welcome { .. } | ServerMsg::Snapshot { .. }) => true,
            Update::Message(_) => false,
            _ => true,
        };
        let changed = match update {
            Update::Connected { address } => {
                hub.status = Status::Connected { address };
                hub.down_since_ms = None;
                hub.connects.send_modify(|n| *n += 1);
                for msg in hub.board.unheard_commands() {
                    let _ = hub.outbox.send(msg);
                }
                board::Changed::BOTH
            }
            Update::Message(msg) => {
                if let ServerMsg::Welcome { hub: info, .. }
                | ServerMsg::Snapshot { hub: info, .. } = &msg
                {
                    hub.machine.clone_from(&info.machine);
                }
                if let ServerMsg::Welcome { hub: info, .. } = &msg {
                    for again in hub.starts.logged_in(&info.run_id) {
                        let _ = hub.outbox.send(again);
                    }
                }
                if let ServerMsg::Welcome { hub: info, .. } = &msg
                    && hub.run_id.as_deref() != Some(info.run_id.as_str())
                {
                    if hub.run_id.is_some() {
                        // The hub restarted and forgot its watches.
                        for session_id in &hub.watching {
                            let _ = hub.outbox.send(ClientMsg::Watch {
                                session_id: session_id.clone(),
                                watch: true,
                            });
                        }
                    }
                    hub.run_id = Some(info.run_id.clone());
                }
                if let ServerMsg::AnswerResult {
                    question_id,
                    accepted,
                    reason,
                    ..
                } = &msg
                {
                    let why = reason.as_deref().unwrap_or("refused");
                    self.answer_settled(hub_id, question_id, *accepted, why);
                }
                let queue_changed = hub.queue.apply(&msg);
                let minute = self.minute();
                let quiet = self.settings().quiet;
                let applied =
                    self.shown()
                        .apply(hub_id, &hub.machine, &msg, looking.as_deref(), &mut |n| {
                            self.held.lock().unwrap_or_else(|e| e.into_inner()).hold(
                                &quiet,
                                minute,
                                &tag_of(hub_id, &n.id),
                            )
                        });
                for session_id in applied.opened {
                    let _ = hub.outbox.send(ClientMsg::Opened { session_id });
                }
                self.queue_changes(applied.changes);
                if let ServerMsg::Watching { session_ids } = &msg {
                    hub.watching.clone_from(session_ids);
                    drop(hubs);
                    self.touch(board::Changed::BOTH);
                    return;
                }
                if queue_changed {
                    drop(hubs);
                    self.touch(board::Changed {
                        board: true,
                        transcript: false,
                    });
                    return;
                }
                if let ServerMsg::Roots(_) = &msg {
                    let changed = hub.board.apply(&msg);
                    hub.waiting.answer(&msg);
                    drop(hubs);
                    self.touch(changed);
                    return;
                }
                if hub.waiting.answer(&msg) {
                    return;
                }
                if let ServerMsg::Usage(info) = msg {
                    let reading = Reading::new(info);
                    if hub.usage.as_ref() != Some(&reading) {
                        hub.usage = Some(reading);
                        drop(hubs);
                        self.touch_usage();
                    }
                    return;
                }
                if let ServerMsg::Locks(info) = msg {
                    let same = hub.locks.as_ref().is_some_and(|old| {
                        LocksInfo {
                            updated_ms: info.updated_ms,
                            ..old.clone()
                        } == info
                    });
                    if !same {
                        hub.locks = Some(info);
                        drop(hubs);
                        self.touch_locks();
                    }
                    return;
                }
                let started = match &msg {
                    ServerMsg::Start(info) => hub.starts.apply(info),
                    _ => false,
                };
                let mut changed = hub.board.apply(&msg);
                changed.board |= started;
                for ask in hub.board.take_asks() {
                    self.send_ask(hub_id, hub, ask);
                }
                if hub.board.wants_backend_names() {
                    let _ = hub.outbox.send(ClientMsg::Roots);
                }
                changed
            }
            Update::Disconnected { error, retry_in } => {
                hub.down_since_ms.get_or_insert_with(now_ms);
                hub.status = Status::Disconnected {
                    error,
                    retry_in_s: retry_in.as_secs(),
                };
                hub.waiting.clear();
                hub.board.connection_lost();
                hub.queue.connection_lost();
                board::Changed::BOTH
            }
            Update::Refused { reason } => {
                hub.down_since_ms.get_or_insert_with(now_ms);
                hub.status = Status::Refused { reason };
                hub.waiting.clear();
                hub.board.connection_lost();
                hub.queue.connection_lost();
                board::Changed::BOTH
            }
        };
        drop(hubs);
        if hub_info_or_status {
            self.touch_locks();
        }
        self.touch(changed);
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn saver(path: PathBuf) -> impl FnMut(&Credentials) -> anyhow::Result<()> + Send + 'static {
    move |creds: &Credentials| creds.save(&path)
}

async fn run(
    hubs: Arc<Hubs>,
    hub_id: String,
    generation: u64,
    mut client: Client,
    kick: Arc<Notify>,
) {
    loop {
        // `Client::next` can be dropped at any await: a login cut short leaves the saved token
        // valid (the hub keeps it until the new one is used), and a dropped backoff just ends early.
        let update = tokio::select! {
            update = client.next() => update,
            () = kick.notified() => {
                client.disconnect();
                continue;
            }
        };
        let last = matches!(update, Update::Refused { .. });
        hubs.on_update(&hub_id, generation, update);
        if last {
            return;
        }
    }
}

/// The name the hub lists this device under.
pub fn device_name() -> String {
    #[cfg(target_os = "android")]
    {
        let model = std::process::Command::new("getprop")
            .arg("ro.product.model")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        match model {
            Some(model) => format!("phone ({model})"),
            None => "phone".to_string(),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "desktop".to_string());
        format!("claude-app@{host}")
    }
}

/// Where the credentials go under the app's data directory.
pub fn hubs_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("hubs")
}

/// The local minute of the day, for the quiet hours.
pub fn local_minute() -> u32 {
    let now = jiff::Timestamp::now().to_zoned(system_zone().clone());
    (now.hour() as u32) * 60 + now.minute() as u32
}

/// The system's time zone. Android's zone can read as UTC through jiff, so there it is looked up
/// by the name the system property holds.
fn system_zone() -> &'static jiff::tz::TimeZone {
    static ZONE: std::sync::OnceLock<jiff::tz::TimeZone> = std::sync::OnceLock::new();
    ZONE.get_or_init(|| {
        let zone = jiff::tz::TimeZone::system();
        #[cfg(target_os = "android")]
        if matches!(zone.iana_name(), None | Some("UTC" | "Etc/UTC")) {
            let name = std::process::Command::new("getprop")
                .arg("persist.sys.timezone")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(found) = name.and_then(|n| jiff::tz::TimeZone::get(&n).ok()) {
                return found;
            }
        }
        zone
    })
}

/// The zone the quiet hours use, for the log.
pub fn local_zone_name() -> String {
    system_zone()
        .iana_name()
        .map_or_else(|| "unnamed zone".to_string(), str::to_string)
}

/// The board's order: live sessions of reachable hubs, then those of unreachable ones, each by
/// activity (running first, then the most recently active, a project's sessions together); then
/// the ended and disconnected ones, the latest first.
fn order_sessions(sessions: Vec<SessionView>) -> Vec<SessionView> {
    let (mut gone, current): (Vec<_>, Vec<_>) =
        sessions.into_iter().partition(|s| s.ended || !s.connected);
    let (reachable, stale): (Vec<_>, Vec<_>) = current.into_iter().partition(|s| s.live);
    gone.sort_by_key(|s| std::cmp::Reverse(s.last_ms));
    let by_activity = |part: Vec<SessionView>| {
        claude_transcript::order::by_activity(
            part,
            |s| s.project.as_str(),
            |s| s.running,
            |s| s.active_ms,
        )
    };
    let mut out = by_activity(reachable);
    out.extend(by_activity(stale));
    out.extend(gone);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(id: &str, project: &str, running: bool, active_ms: u64) -> SessionView {
        SessionView {
            hub_id: "h".into(),
            session_id: id.into(),
            machine: "m".into(),
            project: project.into(),
            cwd: String::new(),
            branch: None,
            name: None,
            connected: true,
            busy: running,
            ended: false,
            live: true,
            first_seen_ms: 0,
            last_ms: active_ms,
            active_ms,
            running,
            tasks: Vec::new(),
            crons: Vec::new(),
            agents: Vec::new(),
            model: None,
            model_label: None,
            effort: None,
            controls: None,
            context: None,
            tree: Vec::new(),
            cleared_to: None,
            watched: false,
            spend: None,
            backend: None,
            limits: None,
            end_why: None,
            notes: true,
            tool_images: true,
            orchestrator: false,
        }
    }

    fn ids(sessions: Vec<SessionView>) -> Vec<String> {
        order_sessions(sessions)
            .into_iter()
            .map(|s| s.session_id)
            .collect()
    }

    #[test]
    fn running_sessions_first_then_the_most_recently_active() {
        let got = ids(vec![
            view("old", "a", false, 5),
            view("new", "b", false, 50),
            view("run", "c", true, 1),
        ]);
        assert_eq!(got, ["run", "new", "old"]);
    }

    #[test]
    fn a_project_stays_together_behind_its_first_session() {
        let got = ids(vec![
            view("a1", "a", false, 40),
            view("b1", "b", false, 30),
            view("a2", "a", false, 10),
        ]);
        assert_eq!(got, ["a1", "a2", "b1"]);
    }

    #[test]
    fn stale_hubs_and_gone_sessions_come_after_the_live_ones() {
        let mut stale = view("stale", "a", true, 99);
        stale.live = false;
        let mut ended = view("ended", "a", false, 200);
        ended.ended = true;
        ended.connected = false;
        let mut away = view("away", "a", false, 100);
        away.connected = false;
        let got = ids(vec![ended, away, stale, view("live", "b", false, 1)]);
        assert_eq!(got, ["live", "stale", "ended", "away"]);
    }

    #[test]
    fn markdown_keeps_no_markup_from_the_text() {
        let html = markdown_html(
            "# T\n\n<script>alert(1)</script>\n\n[link](javascript:x) ![img](http://x/y.png) `a<b`\n\n| a | b |\n|---|---|\n| 1 | 2 |",
        );
        assert!(html.contains("<h1>T</h1>"));
        assert!(!html.contains("<script"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("href") && !html.contains("<img"));
        assert!(html.contains("link"));
        assert!(html.contains("<code>a&lt;b</code>"));
        assert!(html.contains("<table>"));
    }
}
