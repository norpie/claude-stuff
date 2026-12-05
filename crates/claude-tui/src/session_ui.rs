//! The session screen: a head line, the session's agent tree and the selected conversation's
//! transcript.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use claude_transcript::transcript::Older;
use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::spans::{Span, SpanStyle};
use tuidom::style::{Color, FlexGap, Length, Overflow, Style};
use tuidom_components::{KeyHint, KeyHintProps, StatusBar, StatusBarProps};
use tuidom_ui::{Signal, View, derived, dyn_spans, effect, fragment, state, untracked, view};

use crate::hubs::{self, Link, SharedSessions};
use crate::sessions::TreeRow;
use crate::ui::{bold, cell, column, fixed, grow, muted, state_word};
use crate::viewport::Viewport;

/// The width of the agent tree, with its selection bar.
pub const TREE_WIDTH: usize = 40;

/// The session on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub hub_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    Tree,
    #[default]
    Transcript,
}

/// The session and agent the viewport was last fed with.
type Fed = (Target, Option<String>);

/// What the session screen keeps: which session and agent are open, the focused pane and the
/// viewport over the open conversation.
#[derive(Clone)]
pub struct Session {
    sessions: SharedSessions,
    links: Arc<Vec<Link>>,
    tz: Arc<TimeZone>,
    pub open: Signal<Option<Target>>,
    agent: Signal<Option<String>>,
    focus: Signal<Pane>,
    /// The transcript pane's and the tree pane's size, in cells.
    size: Signal<(u16, u16)>,
    tree_size: Signal<(u16, u16)>,
    viewport: Arc<Mutex<Viewport>>,
    /// What the viewport was last fed with, to start a fresh one on another conversation.
    fed: Arc<Mutex<Option<Fed>>>,
    /// Bumped after each change to the viewport, so the pane redraws.
    paint: Signal<u64>,
    painted: Arc<AtomicU64>,
}

impl Session {
    pub fn new(sessions: SharedSessions, links: Arc<Vec<Link>>, tz: Arc<TimeZone>) -> Session {
        let session = Session {
            viewport: Arc::new(Mutex::new(Viewport::new((*tz).clone()))),
            sessions,
            links,
            tz,
            open: state(None),
            agent: state(None),
            focus: state(Pane::Transcript),
            size: state((0, 0)),
            tree_size: state((0, 0)),
            fed: Arc::new(Mutex::new(None)),
            paint: state(0),
            painted: Arc::new(AtomicU64::new(0)),
        };
        let fed = session.clone();
        effect(move || fed.feed());
        session
    }

    pub fn is_open(&self) -> bool {
        self.open.get().is_some()
    }

    /// Opens a session on `agent`'s conversation (the session's own when None).
    pub fn show(&self, hub_id: &str, session_id: &str, agent: Option<String>) {
        self.agent.set(agent);
        self.focus.set(Pane::Transcript);
        self.open.set(Some(Target {
            hub_id: hub_id.to_string(),
            session_id: session_id.to_string(),
        }));
    }

    pub fn back(&self) {
        self.open.set(None);
    }

    fn repaint(&self) {
        let n = self.painted.fetch_add(1, Ordering::Relaxed) + 1;
        self.paint.set(n);
    }

    /// Fills the viewport from the store; run again when the store, the session, the agent or the
    /// pane's size changes.
    fn feed(&self) {
        self.sessions.revision().get();
        let agent = self.agent.get();
        let (width, height) = self.size.get();
        let Some(target) = self.open.get() else {
            return;
        };
        let (items, older) = self.sessions.read(|s| {
            (
                s.items(&target.hub_id, &target.session_id, agent.as_deref()),
                s.older(&target.hub_id, &target.session_id, agent.as_deref()),
            )
        });
        {
            let mut vp = self.viewport.lock().unwrap_or_else(|e| e.into_inner());
            let mut fed = self.fed.lock().unwrap_or_else(|e| e.into_inner());
            let now = (target.clone(), agent.clone());
            if fed.as_ref() != Some(&now) {
                *vp = Viewport::new((*self.tz).clone());
                *fed = Some(now);
            }
            vp.set_size(usize::from(width), usize::from(height));
            vp.set_items(items.unwrap_or_default());
            vp.set_at_start(older == Older::Start);
        }
        self.ask_older(&target, agent.as_deref(), false);
        self.repaint();
    }

    /// Asks the hub for older rows when the view is near the top and there may be some. After an
    /// ask that got no answer, only the user's own move (`user`) asks again, so a dead hub isn't
    /// asked in a loop.
    fn ask_older(&self, target: &Target, agent: Option<&str>, user: bool) {
        let wants = self
            .viewport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .wants_older();
        if !wants {
            return;
        }
        let ask = self.sessions.change(|s| {
            let may = match s.older(&target.hub_id, &target.session_id, agent) {
                Older::More => true,
                Older::Refused { reason } => user && reason == "no_answer",
                _ => false,
            };
            let ask = if may {
                s.ask_older(&target.hub_id, &target.session_id, agent, hubs::now_ms())
            } else {
                None
            };
            (false, ask)
        });
        if let Some(ask) = ask
            && let Some(link) = self.links.iter().find(|l| l.hub_id == target.hub_id)
        {
            let _ = link.outbox.send(ask.msg());
        }
    }

    fn tree(&self) -> Vec<TreeRow> {
        self.sessions.revision().get();
        match self.open.get() {
            Some(t) => self.sessions.read(|s| s.tree(&t.hub_id, &t.session_id)),
            None => Vec::new(),
        }
    }

    fn agent_index(rows: &[TreeRow], agent: Option<&str>) -> usize {
        rows.iter()
            .position(|r| r.agent_id.as_deref() == agent)
            .unwrap_or(0)
    }

    /// The tree's lines at `height` rows, the selection kept in view.
    fn tree_lines(&self, height: usize) -> Vec<Vec<Span>> {
        let rows = self.tree();
        let selected = Self::agent_index(&rows, self.agent.get().as_deref());
        let focused = self.focus.get() == Pane::Tree;
        let first = (selected + 1).saturating_sub(height.max(1));
        rows.iter()
            .enumerate()
            .skip(first)
            .take(height)
            .map(|(i, row)| {
                let mut style = SpanStyle::default();
                if row.ended {
                    style = style.color(Color::var("--muted-foreground"));
                }
                if i == selected {
                    style =
                        style.background(Color::var(if focused { "--accent" } else { "--muted" }));
                }
                let marker = if i == selected { "> " } else { "  " };
                vec![Span::new(
                    // Two cells short of the pane, so a long line never touches the transcript beside it.
                    cell(&format!("{marker}{}", tree_text(row)), TREE_WIDTH - 2),
                    style,
                )]
            })
            .collect()
    }

    fn head_text(&self) -> String {
        self.sessions.revision().get();
        let Some(t) = self.open.get() else {
            return String::new();
        };
        match self.sessions.read(|s| s.head(&t.hub_id, &t.session_id)) {
            Some(h) => format!(
                "{}  {}  {}  {}  {}",
                h.project,
                h.branch.as_deref().unwrap_or("-"),
                h.machine,
                state_word(h.state),
                h.name.as_deref().unwrap_or("")
            )
            .trim_end()
            .to_string(),
            None => "Session not on this hub".to_string(),
        }
    }

    /// `Loading older…`, `Start of the conversation`, why older rows can't come, or nothing.
    fn older_text(&self) -> String {
        self.paint.get();
        let Some(t) = self.open.get() else {
            return String::new();
        };
        let agent = self.agent.get();
        match self
            .sessions
            .read(|s| s.older(&t.hub_id, &t.session_id, agent.as_deref()))
        {
            Older::More => String::new(),
            Older::Loading { .. } => "Loading older…".to_string(),
            Older::Start => "Start of the conversation".to_string(),
            Older::Refused { reason } if reason == "no_answer" => {
                "Older history didn't come: move up to ask again".to_string()
            }
            Older::Refused { reason } => format!("Older history unavailable ({reason})"),
        }
    }

    fn transcript_title(&self) -> String {
        self.paint.get();
        let rows = self.tree();
        let at = Self::agent_index(&rows, self.agent.get().as_deref());
        let who = rows.get(at).map_or_else(String::new, tree_title);
        let vp = self.viewport.lock().unwrap_or_else(|e| e.into_inner());
        let place = if vp.following() {
            "following".to_string()
        } else {
            format!("line {}/{}", vp.top_line() + 1, vp.total_lines())
        };
        format!("Transcript  {who}  {place}")
    }

    fn visible_lines(&self) -> Vec<Vec<Span>> {
        self.paint.get();
        self.viewport
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .visible()
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    /// Handles a key on the session screen.
    pub fn key(&self, key: &KeyEvent, palette: Signal<bool>, help: Signal<bool>) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl {
            match key.code {
                KeyCode::Char('p') => palette.set(true),
                KeyCode::Char('d') if self.focus.get() == Pane::Transcript => {
                    self.on_viewport(Viewport::half_down)
                }
                KeyCode::Char('u') if self.focus.get() == Pane::Transcript => {
                    self.on_viewport(Viewport::half_up)
                }
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => self.back(),
            KeyCode::Char(':') => palette.set(true),
            KeyCode::Char('?') => help.set(true),
            KeyCode::Tab => self.focus.set(match self.focus.get() {
                Pane::Tree => Pane::Transcript,
                Pane::Transcript => Pane::Tree,
            }),
            KeyCode::Char('h') | KeyCode::Left => self.focus.set(Pane::Tree),
            KeyCode::Char('l') | KeyCode::Right => self.focus.set(Pane::Transcript),
            code => match self.focus.get() {
                Pane::Tree => self.tree_key(code),
                Pane::Transcript => self.transcript_key(code),
            },
        }
    }

    fn tree_key(&self, code: KeyCode) {
        let rows = self.tree();
        if rows.is_empty() {
            return;
        }
        let at = Self::agent_index(&rows, self.agent.get().as_deref());
        let target = match code {
            KeyCode::Char('j') | KeyCode::Down => (at + 1).min(rows.len() - 1),
            KeyCode::Char('k') | KeyCode::Up => at.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => 0,
            KeyCode::Char('G') | KeyCode::End => rows.len() - 1,
            KeyCode::Enter => {
                self.focus.set(Pane::Transcript);
                return;
            }
            _ => return,
        };
        self.agent.set(rows[target].agent_id.clone());
    }

    fn transcript_key(&self, code: KeyCode) {
        match code {
            KeyCode::Char('j') | KeyCode::Down => self.on_viewport(Viewport::down),
            KeyCode::Char('k') | KeyCode::Up => self.on_viewport(Viewport::up),
            KeyCode::Char('g') | KeyCode::Home => self.on_viewport(Viewport::first),
            KeyCode::Char('G') | KeyCode::End => self.on_viewport(Viewport::last),
            KeyCode::Enter | KeyCode::Char(' ') => self.on_viewport(Viewport::toggle),
            _ => {}
        }
    }

    fn on_viewport(&self, f: impl FnOnce(&mut Viewport)) {
        f(&mut self.viewport.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(t) = untracked(|| self.open.get()) {
            let agent = untracked(|| self.agent.get());
            self.ask_older(&t, agent.as_deref(), true);
        }
        self.repaint();
    }

    /// The screen: the head, the two panes and the status bar.
    pub fn view(&self) -> View {
        let this = self.clone();
        let size = self.size;
        let tree_size = self.tree_size;
        let head = {
            let this = this.clone();
            derived(move || this.head_text())
        };
        let tree_rows = {
            let this = this.clone();
            derived(move || (0..usize::from(this.tree_size.get().1)).collect::<Vec<_>>())
        };
        let tree_lines = {
            let this = this.clone();
            derived(move || this.tree_lines(usize::from(this.tree_size.get().1)))
        };
        let rows = derived(move || (0..usize::from(size.get().1)).collect::<Vec<_>>());
        let tree_title = {
            let this = this.clone();
            derived(move || {
                if this.focus.get() == Pane::Tree {
                    "Agents  (focused)".to_string()
                } else {
                    "Agents".to_string()
                }
            })
        };
        let title = {
            let this = this.clone();
            derived(move || this.transcript_title())
        };
        let older = {
            let this = this.clone();
            derived(move || this.older_text())
        };
        let visible = {
            let this = this.clone();
            derived(move || this.visible_lines())
        };
        let focus = self.focus;
        view! {
            box {
                style: grow(),
                box {
                    style: fixed(),
                    text(head.get()) { style: bold() },
                },
                box {
                    style: panes(),
                    box {
                        style: tree_pane(),
                        text(tree_title.get()) {
                            style: pane_title(focus.get() == Pane::Tree),
                        },
                        box {
                            style: lines_area(),
                            on_size_change: move |ev| tree_size.set((ev.width, ev.height)),
                            each _, i in tree_rows.get() key = i {
                                box {
                                    style: one_line(),
                                    { dyn_spans(move || {
                                        tree_lines.with(|l| l.get(i).cloned().unwrap_or_default())
                                    }) },
                                }
                            },
                        },
                    },
                    box {
                        style: grow(),
                        text(title.get()) {
                            style: pane_title(focus.get() == Pane::Transcript),
                        },
                        text(older.get()) { style: muted() },
                        box {
                            style: lines_area(),
                            on_size_change: move |ev| size.set((ev.width, ev.height)),
                            each _, i in rows.get() key = i {
                                box {
                                    style: one_line(),
                                    { dyn_spans(move || visible.with(|v| v.get(i).cloned().unwrap_or_default())) },
                                }
                            },
                        },
                    },
                },
                StatusBar {
                    left: fragment([
                        view! { KeyHint { key: "j/k".to_string(), label: "move".to_string() } },
                        view! { KeyHint { key: "Enter".to_string(), label: "expand".to_string() } },
                        view! { KeyHint { key: "Tab".to_string(), label: "pane".to_string() } },
                        view! { KeyHint { key: "Esc".to_string(), label: "board".to_string() } },
                        view! { KeyHint { key: "?".to_string(), label: "keys".to_string() } },
                    ]),
                },
            }
        }
    }
}

fn tree_text(row: &TreeRow) -> String {
    let state = if row.ended {
        "ended"
    } else if row.busy {
        "busy"
    } else {
        "idle"
    };
    let indent = "  ".repeat(row.depth.saturating_sub(1));
    match row.agent_id {
        None => format!("main  {state}"),
        Some(_) => format!("{indent}{}  {}  {state}", row.agent_type, row.description),
    }
}

fn tree_title(row: &TreeRow) -> String {
    match row.agent_id {
        None => "main".to_string(),
        Some(_) => format!("{}  {}", row.agent_type, row.description),
    }
}

fn panes() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.gap(FlexGap::new(2, 0));
    style.padding(tuidom::style::EdgeInsets::symmetric(1, 0));
    style
}

fn tree_pane() -> Style {
    let mut style = column();
    style.width(Length::Cells(TREE_WIDTH as u16));
    style.flex_shrink(0.0);
    style
}

fn lines_area() -> Style {
    let mut style = Style::new();
    style.flex_grow(1.0);
    style.flex_basis(Length::Cells(0));
    style.min_height(Length::Cells(0));
    style.min_width(Length::Cells(0));
    style.flex_direction(tuidom::style::FlexDirection::Column);
    style.overflow(Overflow::Clip);
    style
}

fn one_line() -> Style {
    let mut style = Style::new();
    style.height(Length::Cells(1));
    style.flex_shrink(0.0);
    style.overflow(Overflow::Clip);
    style
}

fn pane_title(focused: bool) -> Style {
    let mut style = Style::new();
    style.bold(true);
    if focused {
        style.color(Color::var("--primary"));
    } else {
        style.color(Color::var("--muted-foreground"));
    }
    style
}
