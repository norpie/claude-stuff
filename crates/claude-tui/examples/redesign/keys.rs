//! The key layer: one table of every key, read by the dispatcher and by the Keys view, and the
//! actions that keys, the palette and clicks share.

use std::sync::{Arc, OnceLock};

use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom_components::{Toast, ToasterHandle};
use tuidom_ui::{NodeRef, Signal};

use claude_transcript::transcript::{Item, QuestionState};

use crate::data::{Demo, FRESH, Standing, Status};

/// What covers the whole screen. `Home` is the session screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Screen {
    #[default]
    Home,
    Git,
    Usage,
    Projects,
    Hubs,
    Locks,
    Keys,
}

impl Screen {
    pub fn name(self) -> &'static str {
        match self {
            Screen::Home => "Home",
            Screen::Git => "Git",
            Screen::Usage => "Usage",
            Screen::Projects => "Projects",
            Screen::Hubs => "Hubs",
            Screen::Locks => "Locks and landings",
            Screen::Keys => "Keys",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Questions,
    Review,
    Notifications,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Questions, Tab::Review, Tab::Notifications];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Questions => "Questions",
            Tab::Review => "Review",
            Tab::Notifications => "Notifications",
        }
    }

    fn step(self, by: isize) -> Tab {
        let at = Tab::ALL.iter().position(|t| *t == self).unwrap_or(0) as isize;
        Tab::ALL[(at + by).rem_euclid(3) as usize]
    }
}

/// What is open over the screen. Only one at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Overlay {
    #[default]
    None,
    Start,
    Drawer(Tab),
}

/// A confirmation waiting for `y` or `n`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Confirm {
    Stop,
    Clear,
    End,
    RemoveHub,
}

/// The session a start is making: a `starting` row in the list, then the fresh session.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Started {
    #[default]
    No,
    Starting {
        project: usize,
        folder: usize,
    },
    Ready {
        project: usize,
    },
}

impl Confirm {
    pub fn title(self) -> &'static str {
        match self {
            Confirm::Stop => "Stop the turn?",
            Confirm::Clear => "Clear the conversation?",
            Confirm::End => "End the session?",
            Confirm::RemoveHub => "Remove the hub?",
        }
    }

    fn done(self) -> &'static str {
        match self {
            Confirm::Stop => "prototype: would stop the turn",
            Confirm::Clear => "prototype: would clear the session",
            Confirm::End => "prototype: would end the session",
            Confirm::RemoveHub => "prototype: would remove the hub",
        }
    }
}

/// Everything a key, the palette or a click may act on. All of it is `Copy`.
#[derive(Clone, Copy)]
pub struct Ui {
    pub demo: Signal<Option<Arc<Demo>>>,
    pub shown: Signal<usize>,
    pub view: Signal<Screen>,
    pub overlay: Signal<Overlay>,
    pub palette: Signal<bool>,
    pub confirm: Signal<Option<Confirm>>,
    pub confirm_open: Signal<bool>,
    pub watched: Signal<Vec<bool>>,
    pub width: Signal<u16>,
    pub height: Signal<u16>,
    pub toaster: Option<ToasterHandle>,
    pub root: NodeRef,
    pub prompt: NodeRef,
    /// The review items' standing, changed by `s`, `b` and `d`.
    pub review: Signal<Vec<Standing>>,
    /// The review item shown open in place.
    pub review_open: Signal<Option<usize>>,
    pub started: Signal<Started>,
    /// A folder the start modal opens at, for the projects view.
    pub start_at: Signal<Option<usize>>,
    /// How far into a full view the user is: the git view's commit and file, a project's sessions.
    pub level: Signal<u8>,
    /// The review item under the drawer's cursor.
    pub review_cur: Signal<Option<usize>>,
    /// Questions answered in the card, which no longer count as open.
    pub settled: Signal<Vec<Settled>>,
    /// The shown session's question card, while it is on screen.
    pub card: Signal<bool>,
    /// The card that mounts next takes the keys.
    pub want_card: Signal<bool>,
    /// The muted line in the footer after an answer.
    pub note: Signal<String>,
}

/// A question answered here: the session, the call's id and the answers by question.
#[derive(Clone)]
pub struct Settled {
    pub session: usize,
    pub id: String,
    pub answers: std::collections::BTreeMap<String, String>,
}

static UI: OnceLock<Ui> = OnceLock::new();

/// The prototype's one `Ui`, for components that take no props.
pub fn ui() -> Ui {
    *UI.get().expect("set by Home")
}

pub fn set_ui(ui: Ui) {
    UI.get_or_init(|| ui);
}

impl Ui {
    /// The ids of session `i`'s open questions, those not answered here.
    pub fn open_ids(&self, i: usize) -> Vec<String> {
        let settled = self.settled.get();
        self.demo().sessions[i]
            .transcript
            .iter()
            .filter_map(|item| match item {
                Item::Question {
                    id,
                    state: QuestionState::Open,
                    ..
                } if !settled.iter().any(|s| s.session == i && s.id == *id) => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn open_in(&self, i: usize) -> usize {
        self.open_ids(i).len()
    }

    /// The status to show: a session whose questions were all answered here is no longer waiting.
    pub fn status(&self, i: usize) -> Status {
        let status = self.demo().sessions[i].status;
        if status == Status::Waiting && self.open_in(i) == 0 {
            Status::Idle
        } else {
            status
        }
    }

    /// Gives the keys to the question card, now or when it mounts.
    pub fn focus_card(&self, moved: bool) {
        match crate::question::card_ref().filter(|_| !moved) {
            Some(card) => {
                if let (Some(doc), Some(node)) = (card.document(), card.node()) {
                    claude_tui::nav::focus_in(&doc, node);
                }
            }
            None => self.want_card.set(true),
        }
    }

    /// Whether session `i` is in the list.
    pub fn listed(&self, i: usize) -> bool {
        i != FRESH || matches!(self.started.get(), Started::Ready { .. })
    }

    pub fn demo(&self) -> Arc<Demo> {
        self.demo.get().expect("set at the start")
    }

    pub fn toast(&self, text: &str) {
        if let Some(toaster) = self.toaster {
            toaster.show(Toast {
                title: text.to_string(),
                ..Toast::default()
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Palette,
    Keys,
    New,
    NextQuestion,
    Drawer(Tab),
    Open(Screen),
    Prev,
    Next,
    Back,
    Quit,
    Write,
    Ask(Confirm),
    Watch,
    OpenCleared,
    LoadEarlier,
    TabPrev,
    TabNext,
    ReviewMark(char),
    Show(usize),
    Info(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bind {
    Char(char),
    Ctrl(char),
    Esc,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Global,
    Session,
    Element,
    Drawer,
}

impl Scope {
    pub fn title(self) -> &'static str {
        match self {
            Scope::Global => "Global",
            Scope::Session => "The shown session (home)",
            Scope::Element => "The focused element",
            Scope::Drawer => "Overlays and views",
        }
    }
}

pub struct KeyDef {
    /// The keys as a hint writes them.
    pub text: &'static str,
    pub does: &'static str,
    pub scope: Scope,
    /// What the dispatcher listens for; empty for keys the focused element handles itself.
    pub binds: &'static [(Bind, Action)],
}

use Action as A;
use Bind::{Char, Ctrl, Esc};

const fn def(
    text: &'static str,
    does: &'static str,
    scope: Scope,
    binds: &'static [(Bind, Action)],
) -> KeyDef {
    KeyDef {
        text,
        does,
        scope,
        binds,
    }
}

pub const KEYS: &[KeyDef] = &[
    def(
        "ctrl+p  :",
        "the palette",
        Scope::Global,
        &[(Ctrl('p'), A::Palette), (Char(':'), A::Palette)],
    ),
    def("?", "keys", Scope::Global, &[(Char('?'), A::Keys)]),
    def("n", "new session", Scope::Global, &[(Char('n'), A::New)]),
    def(
        "a",
        "the next open question",
        Scope::Global,
        &[(Char('a'), A::NextQuestion)],
    ),
    def(
        "A",
        "drawer: questions",
        Scope::Global,
        &[(Char('A'), A::Drawer(Tab::Questions))],
    ),
    def(
        "R",
        "drawer: review",
        Scope::Global,
        &[(Char('R'), A::Drawer(Tab::Review))],
    ),
    def(
        "N",
        "drawer: notifications",
        Scope::Global,
        &[(Char('N'), A::Drawer(Tab::Notifications))],
    ),
    def(
        "P  U  H",
        "projects, usage, hubs",
        Scope::Global,
        &[
            (Char('P'), A::Open(Screen::Projects)),
            (Char('U'), A::Open(Screen::Usage)),
            (Char('H'), A::Open(Screen::Hubs)),
        ],
    ),
    def(
        "K",
        "locks and landings",
        Scope::Global,
        &[(Char('K'), A::Open(Screen::Locks))],
    ),
    def(
        "L",
        "git of the shown session",
        Scope::Global,
        &[(Char('L'), A::Open(Screen::Git))],
    ),
    def(
        "[  ]",
        "previous, next session",
        Scope::Global,
        &[(Char('['), A::Prev), (Char(']'), A::Next)],
    ),
    def("esc", "back one level", Scope::Global, &[(Esc, A::Back)]),
    def(
        "q",
        "quit at home, else back",
        Scope::Global,
        &[(Char('q'), A::Quit)],
    ),
    def(
        "i",
        "write in the prompt",
        Scope::Session,
        &[(Char('i'), A::Write)],
    ),
    def(
        "s",
        "stop the turn",
        Scope::Session,
        &[(Char('s'), A::Ask(Confirm::Stop))],
    ),
    def(
        "C  E",
        "clear, end the session",
        Scope::Session,
        &[
            (Char('C'), A::Ask(Confirm::Clear)),
            (Char('E'), A::Ask(Confirm::End)),
        ],
    ),
    def(
        "w",
        "watch or unwatch",
        Scope::Session,
        &[(Char('w'), A::Watch)],
    ),
    def(
        "o",
        "open the session a /clear started",
        Scope::Session,
        &[(Char('o'), A::OpenCleared)],
    ),
    def(
        "r",
        "load earlier rows",
        Scope::Session,
        &[(Char('r'), A::LoadEarlier)],
    ),
    def("tab  shift+tab", "next, previous pane", Scope::Session, &[]),
    def("h  l", "one pane left or right", Scope::Session, &[]),
    def(
        "j  k  g  G",
        "move in a list, table or tree",
        Scope::Element,
        &[],
    ),
    def(
        "ctrl+d  ctrl+u",
        "half a page down, up",
        Scope::Element,
        &[],
    ),
    def("enter  space", "open, toggle", Scope::Element, &[]),
    def(
        "h  l",
        "the drawer's previous, next tab",
        Scope::Drawer,
        &[(Char('h'), A::TabPrev), (Char('l'), A::TabNext)],
    ),
    def(
        "s  b  d",
        "review: seen, back, done",
        Scope::Drawer,
        &[
            (Char('s'), A::ReviewMark('s')),
            (Char('b'), A::ReviewMark('b')),
            (Char('d'), A::ReviewMark('d')),
        ],
    ),
    def(
        "enter",
        "open the row in place or show its session",
        Scope::Drawer,
        &[],
    ),
    def(
        "n  p  x",
        "projects: new here; hubs: pair, remove",
        Scope::Drawer,
        &[],
    ),
    def("y  n", "confirm, cancel a confirmation", Scope::Drawer, &[]),
    def("esc  q", "close the overlay", Scope::Drawer, &[]),
];

/// The first plain key bound to `action`, for a hint.
pub fn hint_for(action: Action) -> String {
    KEYS.iter()
        .flat_map(|d| d.binds.iter())
        .find(|(_, a)| *a == action)
        .map(|(b, _)| match b {
            Char(c) => c.to_string(),
            Ctrl(c) => format!("ctrl+{c}"),
            Esc => "esc".to_string(),
        })
        .unwrap_or_default()
}

/// The help view's groups: each scope's title over its `(keys, does)` lines.
pub fn help_groups() -> Vec<(String, Vec<(String, String)>)> {
    [Scope::Global, Scope::Session, Scope::Element, Scope::Drawer]
        .into_iter()
        .map(|scope| {
            (
                scope.title().to_string(),
                KEYS.iter()
                    .filter(|d| d.scope == scope)
                    .map(|d| (d.text.to_string(), d.does.to_string()))
                    .collect(),
            )
        })
        .collect()
}

/// What a key event stands for, with the alt forms folded onto the plain ones.
fn bind_of(key: &KeyEvent) -> Option<Bind> {
    let m = key.modifiers;
    let alt = m.contains(KeyModifiers::ALT);
    let ctrl = m.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Esc => Some(Esc),
        KeyCode::Char(c) if ctrl && !alt => Some(Ctrl(c.to_ascii_lowercase())),
        KeyCode::Char(c) if !ctrl => {
            let c = if m.contains(KeyModifiers::SHIFT) && c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else {
                c
            };
            Some(Char(c))
        }
        _ => None,
    }
}

/// Handles a key from the root. Plain keys act only outside text fields, and the same keys act
/// with alt held inside them.
pub fn on_key(ui: &Ui, key: &mut KeyEvent) {
    if ui.palette.get() {
        return;
    }
    if ui.overlay.get() == Overlay::Start {
        return;
    }
    if ui.confirm_open.get() {
        let answer = match key.code {
            KeyCode::Char('y') => Some(true),
            KeyCode::Char('n') => Some(false),
            _ => None,
        };
        if let Some(yes) = answer {
            key.prevent_default();
            ui.confirm_open.set(false);
            answered(ui, yes);
        }
        return;
    }
    if key.edits_input() {
        return;
    }
    let Some(bind) = bind_of(key) else {
        return;
    };
    let home = ui.view.get() == Screen::Home && ui.overlay.get() == Overlay::None;
    let drawer = matches!(ui.overlay.get(), Overlay::Drawer(_));
    let allowed = |scope: Scope| match scope {
        Scope::Global => true,
        Scope::Session => home,
        Scope::Drawer => drawer,
        Scope::Element => false,
    };
    let found = KEYS
        .iter()
        .filter(|d| allowed(d.scope))
        .find_map(|d| d.binds.iter().find(|(b, _)| *b == bind).map(|(_, a)| *a));
    if let Some(action) = found {
        key.prevent_default();
        run(ui, action);
    }
}

/// The result of a confirmation.
pub fn answered(ui: &Ui, yes: bool) {
    if let Some(what) = ui.confirm.get()
        && yes
    {
        ui.toast(what.done());
    }
    ui.confirm.set(None);
}

/// Does what `action` says. Keys, the palette and clicks all come here.
pub fn run(ui: &Ui, action: Action) {
    let count = ui.demo().sessions.len();
    match action {
        Action::Palette => {
            ui.palette.set(true);
        }
        Action::Keys => open_screen(ui, Screen::Keys),
        Action::New => {
            ui.start_at.set(None);
            ui.overlay.set(Overlay::Start);
        }
        Action::NextQuestion => {
            let from = ui.shown.get();
            let next = (1..=count)
                .map(|step| (from + step) % count)
                .find(|i| ui.listed(*i) && ui.open_in(*i) > 0);
            match next {
                Some(i) => {
                    ui.overlay.set(Overlay::None);
                    ui.view.set(Screen::Home);
                    let moved = ui.shown.get() != i;
                    ui.shown.set(i);
                    ui.focus_card(moved);
                }
                None => ui.toast("No open questions"),
            }
        }
        Action::Drawer(tab) => {
            let now = ui.overlay.get();
            ui.overlay.set(if now == Overlay::Drawer(tab) {
                Overlay::None
            } else {
                Overlay::Drawer(tab)
            });
        }
        Action::Open(screen) => open_screen(ui, screen),
        Action::Prev | Action::Next => {
            let step = if action == Action::Prev { count - 1 } else { 1 };
            let mut at = ui.shown.get();
            for _ in 0..count {
                at = (at + step) % count;
                if ui.listed(at) {
                    break;
                }
            }
            ui.shown.set(at);
        }
        Action::Back => {
            if ui.overlay.get() != Overlay::None {
                ui.overlay.set(Overlay::None);
            } else if ui.level.get() > 0 {
                ui.level.update(|l| *l -= 1);
            } else if ui.view.get() != Screen::Home {
                ui.view.set(Screen::Home);
            }
        }
        Action::Quit => {
            if ui.view.get() == Screen::Home && ui.overlay.get() == Overlay::None {
                if let Some(doc) = ui.root.document() {
                    doc.quit();
                }
            } else {
                run(ui, Action::Back);
            }
        }
        Action::Write => {
            home(ui);
            if ui.card.get() {
                ui.focus_card(false);
            } else if let (Some(doc), Some(node)) = (ui.prompt.document(), ui.prompt.node()) {
                claude_tui::nav::focus_in(&doc, node);
            }
        }
        Action::Ask(what) => {
            home(ui);
            if what == Confirm::Stop && ui.demo().sessions[ui.shown.get()].status != Status::Running
            {
                ui.toast("Nothing running");
                return;
            }
            ui.confirm.set(Some(what));
            ui.confirm_open.set(true);
        }
        Action::Watch => {
            let at = ui.shown.get();
            let mut now = false;
            ui.watched.update(|w| {
                if w.len() <= at {
                    w.resize(at + 1, false);
                }
                w[at] = !w[at];
                now = w[at];
            });
            ui.toast(if now {
                "Watching"
            } else {
                "No longer watching"
            });
        }
        Action::OpenCleared => ui.toast("prototype: would open the session /clear started"),
        Action::LoadEarlier => ui.toast("prototype: would load earlier rows"),
        Action::TabPrev | Action::TabNext => {
            if let Overlay::Drawer(tab) = ui.overlay.get() {
                let by = if action == Action::TabPrev { -1 } else { 1 };
                ui.overlay.set(Overlay::Drawer(tab.step(by)));
            }
        }
        Action::ReviewMark(c) => {
            if ui.overlay.get() == Overlay::Drawer(Tab::Review)
                && let Some(i) = ui.review_cur.get()
            {
                ui.review.update(|r| {
                    r[i] = match (c, r[i]) {
                        ('s', Standing::Unseen) => Standing::Open,
                        ('b', Standing::Open) => Standing::Unseen,
                        ('d', _) => Standing::History,
                        (_, now) => now,
                    };
                });
            }
        }
        Action::Show(i) => {
            home(ui);
            let moved = ui.shown.get() != i;
            ui.shown.set(i);
            if ui.open_in(i) > 0 {
                ui.focus_card(moved);
            }
        }
        Action::Info(text) => ui.toast(text),
    }
}

fn home(ui: &Ui) {
    ui.overlay.set(Overlay::None);
    ui.view.set(Screen::Home);
}

fn open_screen(ui: &Ui, screen: Screen) {
    if ui.view.get() != screen {
        ui.level.set(0);
    }
    ui.overlay.set(Overlay::None);
    ui.view.set(screen);
}

/// Whether the shown session can take the session actions at all.
pub fn live(demo: &Demo, shown: usize) -> bool {
    demo.sessions[shown].status != Status::Ended
}
