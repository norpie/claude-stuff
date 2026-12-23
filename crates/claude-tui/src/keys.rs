//! The key layer: one table of every key, read by the dispatcher and by the help view, and the
//! actions that keys, the palette and clicks share.

use std::sync::{Arc, Mutex};

use tuidom::Document;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom_ui::{Signal, untracked};

use crate::board::group_rows;
use crate::drawer_ui;
use crate::hubs::{Links, SharedBoard, SharedSessions};
use crate::overlay::{FullView, Layers, Overlay, Tab};
use crate::toasts::Toasts;
use tuidom_components::LabelTone;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Palette,
    Keys,
    New,
    NextQuestion,
    Drawer(Tab),
    Open(FullView),
    Prev,
    Next,
    Back,
    Quit,
    Write,
    Stop,
    Clear,
    End,
    Watch,
    OpenCleared,
    LoadEarlier,
    Images,
    Model,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bind {
    Char(char),
    Ctrl(char),
    Esc,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    /// From anywhere.
    Global,
    /// At home, on the shown session.
    Session,
    /// The focused list, table, tree or transcript.
    Element,
    /// In a text field.
    Typing,
    /// An overlay, a full view or a confirmation, by its name.
    Place(&'static str),
}

impl Scope {
    pub fn title(self) -> &'static str {
        match self {
            Scope::Global => "Global",
            Scope::Session => "The shown session (home)",
            Scope::Element => "The focused element",
            Scope::Typing => "Typing",
            Scope::Place(name) => name,
        }
    }
}

pub struct KeyDef {
    /// The keys as a hint writes them.
    pub text: &'static str,
    pub does: &'static str,
    pub scope: Scope,
    /// What the dispatcher listens for; empty for keys that something else handles.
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

const fn place(name: &'static str, text: &'static str, does: &'static str) -> KeyDef {
    def(text, does, Scope::Place(name), &[])
}

pub const KEYS: &[KeyDef] = &[
    def(
        "ctrl+p  :",
        "the palette (ctrl+p also while typing)",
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
            (Char('P'), A::Open(FullView::Projects)),
            (Char('U'), A::Open(FullView::Usage)),
            (Char('H'), A::Open(FullView::Hubs)),
        ],
    ),
    def(
        "K",
        "locks and landings",
        Scope::Global,
        &[(Char('K'), A::Open(FullView::Locks))],
    ),
    def(
        "L",
        "git of the shown session",
        Scope::Global,
        &[(Char('L'), A::Open(FullView::Git))],
    ),
    def(
        "[  ]",
        "previous, next session",
        Scope::Global,
        &[(Char('['), A::Prev), (Char(']'), A::Next)],
    ),
    def(
        "esc",
        "back one level: the overlay, the view's level, then home",
        Scope::Global,
        &[(Esc, A::Back)],
    ),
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
        "stop the turn (asks)",
        Scope::Session,
        &[(Char('s'), A::Stop)],
    ),
    def(
        "C  E",
        "clear, end the session (asks)",
        Scope::Session,
        &[(Char('C'), A::Clear), (Char('E'), A::End)],
    ),
    def(
        "w",
        "watch or unwatch",
        Scope::Session,
        &[(Char('w'), A::Watch)],
    ),
    def(
        "m",
        "model and effort",
        Scope::Session,
        &[(Char('m'), A::Model)],
    ),
    def(
        "o",
        "open the session a /clear started",
        Scope::Session,
        &[(Char('o'), A::OpenCleared)],
    ),
    def(
        "v",
        "open the images of the selected item",
        Scope::Session,
        &[(Char('v'), A::Images)],
    ),
    def(
        "r",
        "load earlier rows again",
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
        "esc  backspace",
        "from the transcript or agents to the list",
        Scope::Element,
        &[],
    ),
    def(
        "alt+key",
        "any global or session key while typing",
        Scope::Typing,
        &[],
    ),
    def("ctrl+p", "the palette", Scope::Typing, &[]),
    def(
        "esc",
        "insert to normal mode, then out of the box",
        Scope::Typing,
        &[],
    ),
    def("enter", "send", Scope::Typing, &[]),
    def("alt+enter  shift+enter", "a new line", Scope::Typing, &[]),
    def(
        "/",
        "the command menu: up down, enter completes, esc closes",
        Scope::Typing,
        &[],
    ),
    def("ctrl+v", "paste an image", Scope::Typing, &[]),
    place("Start", "(hubs, roots) j  k  enter  l", "move, choose"),
    place("Start", "(hubs, roots) r", "reload the roots"),
    place("Start", "(folders) j  k", "move"),
    place(
        "Start",
        "(folders) l  right  h  left",
        "open, close a folder",
    ),
    place("Start", "(folders) enter", "pick the folder: the form"),
    place(
        "Start",
        "(folders) s",
        "start in the selected folder, or the root",
    ),
    place(
        "Start",
        "(folders) N",
        "name a new folder beside it; enter makes it, esc drops it",
    ),
    place("Start", "(folders) .", "show or hide hidden folders"),
    place(
        "Start",
        "(folders) backspace",
        "show the folders above the root (the hub refuses them)",
    ),
    place("Start", "(folders) r", "reload the folders"),
    place(
        "Start",
        "(form) tab  shift+tab  j  k",
        "move between the controls",
    ),
    place("Start", "(form) enter", "press the control"),
    place("Start", "ctrl+s", "start, from any control of the form"),
    place("Start", "esc  q", "back one step"),
    place("Start", "(hubs, roots) h  backspace", "back one step"),
    place("Questions", "j  k", "next or previous question"),
    place("Questions", "g  G", "first or last"),
    place("Questions", "h  l", "the drawer's other tabs"),
    place("Questions", "enter", "show its session"),
    place("Questions", "esc  q", "close the drawer"),
    place("Review queue", "j  k", "next or previous row"),
    place("Review queue", "h  l", "the drawer's other tabs"),
    place(
        "Review queue",
        "enter",
        "open or close the item (a decision takes digits, enter sends, esc closes), or open a link",
    ),
    place(
        "Review queue",
        "s  b",
        "mark seen, or send to the back (on any row of the item)",
    ),
    place("Review queue", "d", "mark an open action done"),
    place(
        "Review queue",
        "f  1-9  enter",
        "save an open item's file (the first, the n-th, or the row's) and open it",
    ),
    place(
        "Review queue",
        "n",
        "start a session where a decision can't be answered",
    ),
    place("Review queue", "esc  q", "close the drawer"),
    place("Notifications", "j  k", "next or previous (newest first)"),
    place("Notifications", "h  l", "the drawer's other tabs"),
    place(
        "Notifications",
        "enter",
        "open what it is about: a question's answer, the session or the queue item",
    ),
    place("Notifications", "esc  q", "close the drawer"),
    place("Projects", "j  k", "next or previous"),
    place(
        "Projects",
        "enter",
        "past sessions of the project, then open or resume one",
    ),
    place("Projects", "n", "start a session in the project"),
    place("Projects", "r", "reload"),
    place("Projects", "esc  q  h", "back"),
    place("Git", "j  k", "next or previous line"),
    place("Git", "h  l  1 2", "log or changes"),
    place("Git", "enter", "open the commit, then a file's diff"),
    place("Git", "r", "reload"),
    place("Git", "esc", "back one level, then to the session"),
    place("Usage", "j  k  pgup  pgdn", "scroll"),
    place("Usage", "[  ]", "older, newer window"),
    place("Usage", "esc  q", "back"),
    place("Hubs", "j  k", "next or previous hub"),
    place("Hubs", "p", "pair a hub from its pairing code"),
    place("Hubs", "x", "remove the selected hub"),
    place("Hubs", "r", "reconnect the selected hub"),
    place("Hubs", "esc  q", "back"),
    place("Confirmations", "y  n", "confirm, cancel"),
    place(
        "Confirmations",
        "+",
        "in End: end it and start a new one here",
    ),
];

/// The first bind of `action`, as a hint writes it.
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
    let mut scopes = vec![Scope::Global, Scope::Session, Scope::Element, Scope::Typing];
    for def in KEYS {
        if matches!(def.scope, Scope::Place(_)) && !scopes.contains(&def.scope) {
            scopes.push(def.scope);
        }
    }
    scopes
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

/// What a key event stands for and whether alt was held. Alt is folded away: a shifted lower
/// case letter is the capital, ctrl and a letter is `Ctrl`.
pub fn bind_of(key: &KeyEvent) -> Option<(Bind, bool)> {
    fold(key.code, key.modifiers)
}

fn fold(code: KeyCode, m: KeyModifiers) -> Option<(Bind, bool)> {
    let alt = m.contains(KeyModifiers::ALT);
    let ctrl = m.contains(KeyModifiers::CONTROL);
    match code {
        KeyCode::Esc => Some((Esc, alt)),
        KeyCode::Char(c) if ctrl => Some((Ctrl(c.to_ascii_lowercase()), alt)),
        KeyCode::Char(c) => {
            let c = if m.contains(KeyModifiers::SHIFT) && c.is_ascii_lowercase() {
                c.to_ascii_uppercase()
            } else {
                c
            };
            Some((Char(c), alt))
        }
        _ => None,
    }
}

/// Everything a key, the palette or a click may act on.
#[derive(Clone)]
pub struct App {
    pub layers: Layers,
    pub sessions: SharedSessions,
    pub board: SharedBoard,
    pub links: Links,
    pub toasts: Toasts,
    pub palette: Signal<bool>,
    pub doc: Document,
    /// The hub, session and question `a` went to last.
    last_question: Arc<Mutex<Option<(String, String, String)>>>,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        layers: Layers,
        sessions: SharedSessions,
        board: SharedBoard,
        links: Links,
        toasts: Toasts,
        palette: Signal<bool>,
        doc: Document,
    ) -> App {
        App {
            layers,
            sessions,
            board,
            links,
            toasts,
            palette,
            doc,
            last_question: Arc::new(Mutex::new(None)),
        }
    }
}

/// Handles a key from the root: the narrowest scope that has it acts.
pub fn on_key(app: &App, key: &mut KeyEvent) {
    let layers = &app.layers;
    let session = &layers.session;
    if app.palette.get() || session.model_menu_open() {
        return;
    }
    let overlay = layers.overlay();
    let view = layers.view();
    let home = overlay == Overlay::None && view == FullView::Home;
    if home && session.dialog_open() {
        session.dialog_key(key);
        return;
    }
    if overlay == Overlay::Start && layers.starter.modal_open() {
        return;
    }
    if overlay == Overlay::None && view == FullView::Hubs && layers.hubs.modal_open() {
        layers.hubs.dialog_key(key);
        return;
    }
    let ctrl_p = key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT)
        && key.code == KeyCode::Char('p');
    if ctrl_p {
        key.prevent_default();
        run(app, Action::Palette);
        return;
    }
    if home && session.prompt_key(key) {
        return;
    }
    if key.edits_input() {
        return;
    }
    let in_form = overlay == Overlay::Start && layers.starter.in_form();
    if !in_form
        && view != FullView::Git
        && key.modifiers.is_empty()
        && matches!(key.code, KeyCode::Char('j' | 'k') | KeyCode::Esc)
    {
        key.prevent_default();
    }
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    if !alt && element_key(app, key, overlay, view) {
        return;
    }
    let Some((bind, _)) = bind_of(key) else {
        return;
    };
    let session_scope = KEYS.iter().filter(|d| d.scope == Scope::Session && home);
    let global_scope = KEYS.iter().filter(|d| d.scope == Scope::Global);
    let found = session_scope
        .chain(global_scope)
        .find_map(|d| d.binds.iter().find(|(b, _)| *b == bind).map(|(_, a)| *a));
    if let Some(action) = found {
        key.prevent_default();
        run(app, action);
    }
}

/// The open overlay's or full view's own keys, or the session's at home. True when one acted.
fn element_key(app: &App, key: &mut KeyEvent, overlay: Overlay, view: FullView) -> bool {
    let layers = &app.layers;
    match overlay {
        Overlay::Drawer(tab) => {
            let back = key.modifiers.is_empty()
                && matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace
                )
                && !(tab == Tab::Review && layers.queue.form_open());
            if back {
                key.prevent_default();
                layers.close_overlay();
                return true;
            }
            drawer_ui::key(layers, tab, key)
        }
        Overlay::Start => {
            let mut acted = false;
            layers.closing_back(|| acted = layers.starter.key(key));
            acted
        }
        Overlay::None => match view {
            FullView::Home => layers.session.key(key),
            FullView::Git => layers.git.key(key),
            FullView::Usage => layers.usage.key(key),
            FullView::Projects => layers.projects.key(key),
            FullView::Hubs => layers.hubs.key(key),
            FullView::Locks | FullView::Keys => false,
        },
    }
}

/// Does what `action` says. Keys, the palette and clicks all come here.
pub fn run(app: &App, action: Action) {
    let layers = &app.layers;
    let session = &layers.session;
    match action {
        Action::Palette => app.palette.set(true),
        Action::Keys => layers.open_view(FullView::Keys),
        Action::New => {
            if untracked(|| layers.overlay()) == Overlay::Start {
                layers.close_overlay();
            } else {
                layers.open_overlay(Overlay::Start);
            }
        }
        Action::NextQuestion => next_question(app),
        Action::Drawer(tab) => {
            if untracked(|| layers.overlay()) == Overlay::Drawer(tab) {
                layers.close_overlay();
            } else {
                layers.open_overlay(Overlay::Drawer(tab));
            }
        }
        Action::Open(view) => layers.open_view(view),
        Action::Prev => neighbour(app, -1),
        Action::Next => neighbour(app, 1),
        Action::Back => {
            if untracked(|| layers.overlay()) != Overlay::None {
                layers.close_overlay();
            } else {
                layers.home();
            }
        }
        Action::Quit => {
            if untracked(|| layers.at_home()) {
                app.doc.quit();
            } else {
                run(app, Action::Back);
            }
        }
        Action::Write => {
            go_home(app);
            session.focus_prompt();
        }
        Action::Stop => {
            go_home(app);
            session.stop_turn();
        }
        Action::Clear => {
            go_home(app);
            session.ask_clear();
        }
        Action::End => {
            go_home(app);
            session.ask_end();
        }
        Action::Watch => {
            go_home(app);
            session.toggle_watch();
        }
        Action::OpenCleared => {
            go_home(app);
            session.open_cleared();
        }
        Action::Images => {
            go_home(app);
            session.open_images();
        }
        Action::Model => {
            go_home(app);
            session.open_models();
        }
        Action::LoadEarlier => {
            go_home(app);
            session.retry_older();
        }
    }
}

fn go_home(app: &App) {
    if !untracked(|| app.layers.at_home()) {
        app.layers.home();
    }
}

/// Shows the open question after the one `a` went to last (the first when there was none or it
/// has settled), with its card holding the keys.
fn next_question(app: &App) {
    let rows = app.sessions.read(|s| s.inbox());
    if rows.is_empty() {
        app.layers
            .session
            .say("No open questions", LabelTone::Muted);
        return;
    }
    let mut last = app.last_question.lock().unwrap_or_else(|e| e.into_inner());
    let after = last.as_ref().and_then(|(hub, session, question)| {
        rows.iter().position(|r| {
            r.hub_id == *hub && r.session_id == *session && r.question_id == *question
        })
    });
    let row = &rows[after.map_or(0, |at| (at + 1) % rows.len())];
    *last = Some((
        row.hub_id.clone(),
        row.session_id.clone(),
        row.question_id.clone(),
    ));
    drop(last);
    app.layers.home();
    app.layers.session.answer_question(
        &row.hub_id,
        &row.session_id,
        row.agent_id.clone(),
        &row.question_id,
    );
}

/// Shows the live session `step` places from the shown one in the list's order, wrapping.
fn neighbour(app: &App, step: isize) {
    let rows: Vec<_> = app
        .board
        .read(|b| group_rows(b.rows()))
        .into_iter()
        .flat_map(|g| g.rows)
        .collect();
    if rows.is_empty() {
        return;
    }
    let shown = untracked(|| app.layers.session.open.get());
    let at = shown.and_then(|t| {
        rows.iter()
            .position(|r| r.hub_id == t.hub_id && r.session_id == t.session_id)
    });
    let len = rows.len() as isize;
    let to = match at {
        Some(at) => (at as isize + step).rem_euclid(len),
        None if step > 0 => 0,
        None => len - 1,
    } as usize;
    app.layers
        .session
        .show(&rows[to].hub_id, &rows[to].session_id, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{self, PaletteState, QuestionRef, SessionRef, Shown};

    #[test]
    fn no_bind_is_in_two_rows_of_the_scopes_live_at_home() {
        let mut seen: Vec<(Bind, &str)> = Vec::new();
        for def in KEYS
            .iter()
            .filter(|d| matches!(d.scope, Scope::Global | Scope::Session))
        {
            for (bind, _) in def.binds {
                assert!(
                    !seen.iter().any(|(b, _)| b == bind),
                    "{bind:?} is bound twice (again in {:?})",
                    def.text
                );
                seen.push((*bind, def.text));
            }
        }
    }

    #[test]
    fn every_key_action_in_a_palette_entry_has_a_hint() {
        let state = PaletteState {
            questions: vec![QuestionRef {
                hub: "h".into(),
                session: "s".into(),
                agent: None,
                question: "q".into(),
                project: "p".into(),
                label: "l".into(),
                text: "t".into(),
            }],
            sessions: vec![SessionRef {
                hub: "h".into(),
                session: "s".into(),
                project: "p".into(),
                label: "l".into(),
                machine: "m".into(),
            }],
            hubs: 2,
            unseen: 1,
            shown: Some(Shown {
                ended: false,
                busy: true,
                watch_offered: true,
                watched: false,
                cleared_to: true,
                images: true,
            }),
        };
        let mut keyed = 0;
        for entry in palette::entries(&state) {
            if let palette::Command::Key(action) = entry.command {
                keyed += 1;
                assert!(
                    !hint_for(action).is_empty(),
                    "{} has no key",
                    entry.item.label
                );
                assert_eq!(entry.item.hint, hint_for(action), "{}", entry.item.label);
            }
        }
        assert!(keyed > 10, "{keyed}");
    }

    #[test]
    fn alt_is_folded_away_and_shift_makes_a_capital() {
        let none = KeyModifiers::empty();
        assert_eq!(fold(KeyCode::Char('n'), none), Some((Char('n'), false)));
        assert_eq!(
            fold(KeyCode::Char('n'), KeyModifiers::ALT),
            Some((Char('n'), true))
        );
        assert_eq!(
            fold(KeyCode::Char('r'), KeyModifiers::ALT | KeyModifiers::SHIFT),
            Some((Char('R'), true))
        );
        assert_eq!(
            fold(KeyCode::Char('R'), KeyModifiers::ALT),
            Some((Char('R'), true))
        );
        assert_eq!(
            fold(KeyCode::Char('R'), KeyModifiers::SHIFT),
            Some((Char('R'), false))
        );
        assert_eq!(
            fold(KeyCode::Char('p'), KeyModifiers::CONTROL),
            Some((Ctrl('p'), false))
        );
        assert_eq!(fold(KeyCode::Esc, KeyModifiers::ALT), Some((Esc, true)));
        assert_eq!(fold(KeyCode::Tab, none), None);
    }

    #[test]
    fn the_help_has_a_group_for_every_scope_and_place() {
        let titles: Vec<String> = help_groups().into_iter().map(|(t, _)| t).collect();
        for want in [
            "Global",
            "The shown session (home)",
            "The focused element",
            "Typing",
            "Start",
            "Questions",
            "Review queue",
            "Notifications",
            "Projects",
            "Git",
            "Usage",
            "Hubs",
            "Confirmations",
        ] {
            assert!(titles.iter().any(|t| t == want), "{want}: {titles:?}");
        }
    }
}
