//! The two overlays: the drawer (questions, review, notifications) and the start modal.

use std::sync::Arc;

use claude_transcript::transcript::{Item, QuestionState};
use claude_tui::nav;
use tuidom::event::{KeyCode, KeyModifiers};
use tuidom_components::{
    Button, ButtonProps, ButtonVariant, Combobox, ComboboxProps, Fact, FactLine, FactLineProps,
    LabelTone, List, ListProps, SegmentedControl, SegmentedControlProps, Tabs, TabsProps,
    TextInput, TextInputProps,
};
use tuidom_ui::{Callback, View, component, effect, node_ref, on_mount, state, untracked, view};

use crate::data::{Demo, Folder, NoticeKind, Standing, age};
use crate::keys::{self, Action, Overlay, Started, Tab, Ui};
use crate::question::{Qn, QuestionCard, QuestionCardProps};
use crate::style;

/// One line of a list in the drawer: a title over its facts.
fn row2(title: String, facts: Vec<Fact>, fresh: bool) -> View {
    view! {
        box {
            style: style::group(),
            box {
                style: style::row(),
                if fresh {
                    text("● ") { style: style::warning() },
                },
                if !fresh {
                    text("  "),
                },
                text(title.clone()),
            },
            box {
                style: style::indented(),
                FactLine { facts: facts.clone() },
            },
        }
    }
}

fn empty(text_: &str, key: &str) -> View {
    let (line, key) = (text_.to_string(), key.to_string());
    view! {
        box {
            style: style::centered(),
            text(line.clone()) { style: style::muted() },
            text(key.clone()) { style: style::faint() },
        }
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match out.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => out.push(word.to_string()),
        }
    }
    out
}

/// The open questions, oldest first: the session, the question and when it was asked.
fn open_questions(ui: &Ui) -> Vec<(usize, String, u64)> {
    let demo = ui.demo();
    let mut out: Vec<(usize, String, u64)> = Vec::new();
    for (i, s) in demo.sessions.iter().enumerate() {
        let open = ui.open_ids(i);
        for item in &s.transcript {
            if let Item::Question {
                id,
                questions,
                state: QuestionState::Open,
                at_ms,
                ..
            } = item
                && open.contains(id)
                && let Some(q) = questions.first()
            {
                out.push((i, q.question.clone(), *at_ms));
            }
        }
    }
    out.sort_by_key(|q| q.2);
    out
}

fn place(demo: &Demo, session: usize) -> String {
    let s = &demo.sessions[session];
    format!("{} › {}", demo.projects[s.project].name, s.name)
}

fn counts(ui: &Ui) -> [usize; 3] {
    let demo = ui.demo();
    [
        open_questions(ui).len(),
        ui.review
            .get()
            .iter()
            .filter(|s| **s != Standing::History)
            .count(),
        demo.notices.len(),
    ]
}

fn tab_index(tab: Tab) -> usize {
    Tab::ALL.iter().position(|t| *t == tab).unwrap_or(0)
}

#[component]
pub fn DrawerBody() -> View {
    let ui = keys::ui();
    let tab = state(0usize);
    effect(move || {
        if let Overlay::Drawer(t) = ui.overlay.get() {
            let i = tab_index(t);
            if tab.get() != i {
                tab.set(i);
            }
        }
    });
    effect(move || {
        let i = tab.get();
        if let Overlay::Drawer(t) = untracked(|| ui.overlay.get())
            && tab_index(t) != i
        {
            ui.overlay.set(Overlay::Drawer(Tab::ALL[i]));
        }
    });
    let review_sel = state(0usize);
    view! {
        box {
            style: style::grow(),
            Tabs {
                tabs: tab_labels(&ui),
                selected: tab,
                style: style::grow(),
                { pane(&ui, tab.get(), review_sel) },
            },
        }
    }
}

fn tab_labels(ui: &Ui) -> Vec<String> {
    let counts = counts(ui);
    Tab::ALL
        .iter()
        .zip(counts)
        .map(|(t, n)| format!("{} {n}", t.name()))
        .collect()
}

fn pane(ui: &Ui, tab: usize, review_sel: tuidom_ui::Signal<usize>) -> View {
    match Tab::ALL[tab.min(2)] {
        Tab::Questions => questions_pane(ui),
        Tab::Review => review_pane(ui, review_sel),
        Tab::Notifications => notifications_pane(ui),
    }
}

/// Takes the keyboard for the list a pane draws, which is built again whenever its rows change.
pub fn take_focus(wrap: tuidom_ui::NodeRef) {
    on_mount(move || {
        if let (Some(doc), Some(node)) = (wrap.document(), wrap.node()) {
            nav::focus_in(&doc, node);
        }
    });
}

fn questions_pane(ui: &Ui) -> View {
    let ui = *ui;
    let demo = ui.demo();
    let items = Arc::new(open_questions(&ui));
    if items.is_empty() {
        return empty("No open questions", "A");
    }
    let sel = state(0usize);
    let wrap_ref = node_ref();
    take_focus(wrap_ref);
    let rows = items.len();
    let render = {
        let items = Arc::clone(&items);
        let demo = Arc::clone(&demo);
        Callback::new(move |i: usize| -> View {
            let (session, text, at) = items[i].clone();
            let facts = vec![
                Fact::new(place(&demo, session)),
                Fact::new(demo.hubs[demo.sessions[session].hub].name),
                Fact::new(age(at)),
            ];
            row2(text, facts, true)
        })
    };
    let open = {
        let items = Arc::clone(&items);
        Callback::new(move |i: usize| keys::run(&ui, Action::Show(items[i].0)))
    };
    view! {
        box {
            ref: wrap_ref,
            style: style::grow(),
            List { count: rows, selected: sel, render: render, on_activate: open, row_height: 2, style: style::grow() },
        }
    }
}

fn notifications_pane(ui: &Ui) -> View {
    let ui = *ui;
    let demo = ui.demo();
    if demo.notices.is_empty() {
        return empty("No notifications", "N");
    }
    let sel = state(0usize);
    let wrap_ref = node_ref();
    take_focus(wrap_ref);
    let rows = demo.notices.len();
    let render = {
        let demo = Arc::clone(&demo);
        Callback::new(move |i: usize| -> View {
            let n = &demo.notices[i];
            let kind = match n.kind {
                NoticeKind::Question => Fact::new("question").tone(LabelTone::Warning),
                NoticeKind::Turn => Fact::new("turn ended"),
                NoticeKind::Notify => Fact::new("notify"),
                NoticeKind::Review => Fact::new("review").tone(LabelTone::Warning),
            };
            let facts = vec![kind, Fact::new(n.session), Fact::new(n.age)];
            row2(n.title.to_string(), facts, i < 2)
        })
    };
    let open = {
        let demo = Arc::clone(&demo);
        Callback::new(move |i: usize| {
            let n = &demo.notices[i];
            match (n.kind, n.review_idx) {
                (NoticeKind::Review, Some(r)) => {
                    ui.review_open.set(Some(r));
                    ui.overlay.set(Overlay::Drawer(Tab::Review));
                }
                _ => keys::run(&ui, Action::Show(n.session_idx)),
            }
        })
    };
    view! {
        box {
            ref: wrap_ref,
            style: style::grow(),
            List { count: rows, selected: sel, render: render, on_activate: open, row_height: 2, style: style::grow() },
        }
    }
}

#[derive(Clone)]
enum Row {
    Heading(&'static str),
    Title(usize),
    Facts(usize),
    Text(String),
    Link(String),
    Options(Vec<String>),
    Keys,
}

fn review_rows(ui: &Ui) -> (Vec<Row>, Vec<Option<usize>>) {
    let demo = ui.demo();
    let standing = ui.review.get();
    let open = ui.review_open.get();
    let mut rows = Vec::new();
    let mut owner = Vec::new();
    for (group, heading) in [
        (Standing::Unseen, "Unseen"),
        (Standing::Open, "Open"),
        (Standing::History, "Earlier"),
    ] {
        let items: Vec<usize> = (0..demo.review.len())
            .filter(|i| standing.get(*i) == Some(&group))
            .collect();
        if items.is_empty() {
            continue;
        }
        rows.push(Row::Heading(heading));
        owner.push(None);
        for i in items {
            let r = &demo.review[i];
            let mut add = |row: Row| {
                rows.push(row);
                owner.push(Some(i));
            };
            add(Row::Title(i));
            add(Row::Facts(i));
            if open == Some(i) {
                for line in wrap(r.text, 50) {
                    add(Row::Text(line));
                }
                for link in &r.links {
                    add(Row::Link(link.to_string()));
                }
                add(Row::Keys);
            }
        }
    }
    (rows, owner)
}

fn review_pane(ui: &Ui, sel: tuidom_ui::Signal<usize>) -> View {
    let ui = *ui;
    let demo = ui.demo();
    let (rows, owner) = review_rows(&ui);
    if rows.is_empty() {
        return empty("Nothing to review", "R");
    }
    let owner = Arc::new(owner);
    {
        let owner = Arc::clone(&owner);
        effect(move || {
            let at = sel.get().min(owner.len().saturating_sub(1));
            ui.review_cur.set(owner.get(at).copied().flatten());
        });
    }
    let wrap_ref = node_ref();
    take_focus(wrap_ref);
    let count = rows.len();
    let rows = Arc::new(rows);
    let render = {
        let rows = Arc::clone(&rows);
        let demo = Arc::clone(&demo);
        let standing = ui.review.get();
        Callback::new(move |i: usize| -> View {
            match rows[i].clone() {
                Row::Heading(h) => view! {
                    box { style: style::row(), text(h) { style: style::heading() } }
                },
                Row::Title(r) => {
                    let unseen = standing.get(r) == Some(&Standing::Unseen);
                    let title = demo.review[r].title.to_string();
                    view! {
                        box {
                            style: style::row(),
                            if unseen {
                                text("● ") { style: style::warning() },
                            },
                            if !unseen {
                                text("  "),
                            },
                            text(title.clone()),
                        }
                    }
                }
                Row::Facts(r) => {
                    let item = &demo.review[r];
                    let kind = Fact::new(item.kind.word()).tone(match item.kind {
                        crate::data::Kind::Problem => LabelTone::Destructive,
                        crate::data::Kind::Done => LabelTone::Success,
                        _ => LabelTone::Warning,
                    });
                    let facts = vec![kind, Fact::new(item.project), Fact::new(item.age)];
                    view! {
                        box { style: style::indented(), FactLine { facts: facts.clone() } }
                    }
                }
                Row::Text(t) => view! {
                    box { style: style::indented(), text(t.clone()) }
                },
                Row::Link(l) => view! {
                    box { style: style::indented(), text(format!("→ {l}")) { style: style::muted() } }
                },
                Row::Options(options) => view! {
                    box { style: style::indented(), text(options.join("  ")) }
                },
                Row::Keys => view! {
                    box { style: style::indented(), text("s seen  b back  d done") { style: style::faint() } }
                },
            }
        })
    };
    let open = {
        let owner = Arc::clone(&owner);
        let rows = Arc::clone(&rows);
        Callback::new(move |i: usize| {
            if matches!(rows[i], Row::Title(_) | Row::Facts(_))
                && let Some(Some(r)) = owner.get(i)
            {
                ui.review_open.update(|o| {
                    *o = if *o == Some(*r) { None } else { Some(*r) };
                });
            }
        })
    };
    let decision = ui.review_open.get().filter(|r| {
        !demo.review[*r].options.is_empty() && standing_of(&ui, *r) != Standing::History
    });
    view! {
        box {
            ref: wrap_ref,
            style: style::grow(),
            List { count: count, selected: sel, render: render, on_activate: open, style: style::grow() },
            each _, r in decision.into_iter().collect::<Vec<_>>() key = r {
                { decision_card(&ui, r) },
            },
        }
    }
}

fn standing_of(ui: &Ui, r: usize) -> Standing {
    ui.review.get().get(r).copied().unwrap_or(Standing::Open)
}

/// A review decision answers with the question card; sending moves the item to Earlier.
fn decision_card(ui: &Ui, r: usize) -> View {
    let ui = *ui;
    let item = &ui.demo().review[r];
    let question = Qn {
        header: item.key.to_string(),
        text: item.title.to_string(),
        multi: false,
        options: item
            .options
            .iter()
            .map(|o| (o.to_string(), String::new()))
            .collect(),
    };
    let on_send = Callback::new(move |_: Vec<(String, String)>| {
        ui.review.update(|s| s[r] = Standing::History);
        ui.review_open.set(None);
    });
    let on_escape = Callback::new(move |_: ()| ui.review_open.set(None));
    view! {
        QuestionCard {
            questions: vec![question.clone()],
            on_send: on_send.clone(),
            on_escape: on_escape.clone(),
            escapable: true,
            grab: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Step {
    #[default]
    Hub,
    Folder,
    Form,
    NewFolder,
}

const MODELS: [&str; 3] = ["opus", "sonnet", "haiku"];
const AGENTS: [&str; 3] = ["none", "worker", "explorer"];

#[derive(Clone, Copy)]
struct Sx {
    step: tuidom_ui::Signal<Step>,
    hub_sel: tuidom_ui::Signal<usize>,
    folder_sel: tuidom_ui::Signal<usize>,
    folders: tuidom_ui::Signal<Vec<Folder>>,
    chosen: tuidom_ui::Signal<usize>,
    model: tuidom_ui::Signal<usize>,
    agent: tuidom_ui::Signal<Option<usize>>,
    name: tuidom_ui::Signal<String>,
}

static SX: std::sync::Mutex<Option<Sx>> = std::sync::Mutex::new(None);

fn sx() -> Sx {
    SX.lock().unwrap().expect("set by StartBody")
}

fn begin_start(ui: Ui, sx: Sx) {
    let folder = sx.chosen.get();
    let project = sx.folders.get()[folder].project;
    ui.overlay.set(Overlay::None);
    ui.started.set(Started::Starting { project, folder });
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        ui.started.set(Started::Ready { project });
        ui.shown.set(crate::data::FRESH);
    });
}

#[component]
fn HubStep() -> View {
    step_view(Step::Hub)
}

#[component]
fn FolderStep() -> View {
    step_view(Step::Folder)
}

#[component]
fn FormStep() -> View {
    step_view(Step::Form)
}

#[component]
fn NewFolderStep() -> View {
    step_view(Step::NewFolder)
}

fn step_view(step: Step) -> View {
    let sx = sx();
    let ui = keys::ui();
    let begin = move || begin_start(ui, sx);
    let choose = move |i: usize| {
        sx.chosen.set(i);
        sx.step.set(Step::Form);
    };
    start_step(
        step,
        sx.step,
        sx.hub_sel,
        sx.folder_sel,
        sx.folders,
        sx.chosen,
        sx.model,
        sx.agent,
        sx.name,
        begin,
        choose,
    )
}

#[component]
pub fn StartBody() -> View {
    let ui = keys::ui();
    let step = state(Step::Hub);
    let hub_sel = state(0usize);
    let folder_sel = state(0usize);
    let folders = state(ui.demo().folders.clone());
    let chosen = state(0usize);
    let model = state(0usize);
    let agent = state(Some(0usize));
    let name = state(String::new());
    effect(move || {
        if ui.overlay.get() == Overlay::Start {
            match untracked(|| ui.start_at.get()) {
                Some(f) => {
                    chosen.set(f);
                    step.set(Step::Form);
                }
                None => {
                    step.set(Step::Hub);
                    hub_sel.set(0);
                }
            }
            model.set(0);
            agent.set(Some(0));
            name.set(String::new());
        }
    });
    let begin = move || {
        let folder = chosen.get();
        let project = folders.get()[folder].project;
        ui.overlay.set(Overlay::None);
        ui.started.set(Started::Starting { project, folder });
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            ui.started.set(Started::Ready { project });
            ui.shown.set(crate::data::FRESH);
        });
    };
    let choose = move |i: usize| {
        chosen.set(i);
        step.set(Step::Form);
    };
    *SX.lock().unwrap() = Some(Sx {
        step,
        hub_sel,
        folder_sel,
        folders,
        chosen,
        model,
        agent,
        name,
    });

    view! {
        box {
            style: style::group(),
            on_key_press: move |ev| {
                let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
                match (ev.code, ctrl) {
                    (KeyCode::Esc, _) => {
                        ev.stop_propagation();
                        ev.prevent_default();
                        match step.get() {
                            Step::Hub => ui.overlay.set(Overlay::None),
                            Step::Folder => step.set(Step::Hub),
                            Step::Form => step.set(Step::Folder),
                            Step::NewFolder => step.set(Step::Folder),
                        }
                    }
                    (KeyCode::Char('s'), true) if step.get() == Step::Form => {
                        ev.prevent_default();
                        begin();
                    }
                    (KeyCode::Char('s' | 'l'), false)
                        if step.get() == Step::Folder && !ev.edits_input() =>
                    {
                        ev.prevent_default();
                        choose(folder_sel.get());
                    }
                    (KeyCode::Char('h'), false) if step.get() == Step::Folder => {
                        ev.prevent_default();
                        step.set(Step::Hub);
                    }
                    (KeyCode::Char('N'), false) if step.get() == Step::Folder => {
                        ev.prevent_default();
                        name.set(String::new());
                        step.set(Step::NewFolder);
                    }
                    _ => {}
                }
            },
            text(step_title(step.get())) { style: style::muted() },
            if step.get() == Step::Hub {
                HubStep {},
            },
            if step.get() == Step::Folder {
                FolderStep {},
            },
            if step.get() == Step::Form {
                FormStep {},
            },
            if step.get() == Step::NewFolder {
                NewFolderStep {},
            },
        }
    }
}

fn step_title(step: Step) -> String {
    match step {
        Step::Hub => "1 of 3 · machine",
        Step::Folder => "2 of 3 · folder under ~/repos",
        Step::Form => "3 of 3 · session",
        Step::NewFolder => "2 of 3 · new folder",
    }
    .to_string()
}

#[allow(clippy::too_many_arguments)]
fn start_step(
    step: Step,
    to: tuidom_ui::Signal<Step>,
    hub_sel: tuidom_ui::Signal<usize>,
    folder_sel: tuidom_ui::Signal<usize>,
    folders: tuidom_ui::Signal<Vec<Folder>>,
    chosen: tuidom_ui::Signal<usize>,
    model: tuidom_ui::Signal<usize>,
    agent: tuidom_ui::Signal<Option<usize>>,
    name: tuidom_ui::Signal<String>,
    begin: impl Fn() + Clone + Send + Sync + 'static,
    choose: impl Fn(usize) + Clone + Send + Sync + 'static,
) -> View {
    let ui = keys::ui();
    let demo = ui.demo();
    let wrap = node_ref();
    take_focus(wrap);
    match step {
        Step::Hub => {
            let render = {
                let demo = Arc::clone(&demo);
                Callback::new(move |i: usize| -> View {
                    let hub = &demo.hubs[i];
                    let line = state(format!("{}  {}", hub.name, hub.status));
                    let online = hub.online;
                    view! {
                        box {
                            style: style::row(),
                            if online {
                                text("● ") { style: style::success() },
                                text(line.get()),
                            },
                            if !online {
                                text("○ ") { style: style::muted() },
                                text(line.get()) { style: style::muted() },
                            },
                        }
                    }
                })
            };
            let open = {
                let demo = Arc::clone(&demo);
                Callback::new(move |i: usize| {
                    if demo.hubs[i].online {
                        folder_sel.set(0);
                        to.set(Step::Folder);
                    }
                })
            };
            view! {
                box {
                    ref: wrap,
                    style: style::list_box(),
                    List { count: demo.hubs.len(), selected: hub_sel, render: render, on_activate: open, style: style::grow() },
                }
            }
        }
        Step::Folder => {
            let list = folders.get();
            let render = Callback::new(move |i: usize| -> View {
                let f = folders.get()[i].clone();
                view! {
                    box {
                        style: style::row(),
                        text(format!("  {}", f.name)),
                        text(format!("  {}", f.branch)) { style: style::muted() },
                    }
                }
            });
            let open = Callback::new(move |i: usize| choose(i));
            view! {
                box {
                    ref: wrap,
                    style: style::list_box(),
                    List { count: list.len(), selected: folder_sel, render: render, on_activate: open, style: style::grow() },
                    text("enter open  h back  N new folder  esc back") { style: style::faint() },
                }
            }
        }
        Step::Form => {
            let folder = folders.get()[chosen.get()].clone();
            let models: Vec<String> = MODELS.iter().map(|m| m.to_string()).collect();
            let agents: Vec<String> = AGENTS.iter().map(|m| m.to_string()).collect();
            let start = begin.clone();
            view! {
                box {
                    ref: wrap,
                    style: style::form(),
                    box {
                        style: style::row(),
                        text(format!("~/repos/{}", folder.name)),
                        text(format!("  {}", folder.branch)) { style: style::muted() },
                    },
                    box {
                        style: style::group(),
                        text("Model") { style: style::muted() },
                        SegmentedControl { options: models.clone(), selected: model },
                    },
                    Combobox { options: agents.clone(), selected: agent, label: "Agent".to_string(), placeholder: "none".to_string() },
                    box {
                        style: style::row(),
                        Button {
                            label: "Start".to_string(),
                            variant: ButtonVariant::Primary,
                            on_press: Callback::new({
                                let start = start.clone();
                                move |_: ()| start()
                            }),
                        },
                        text("  ctrl+s") { style: style::faint() },
                    },
                }
            }
        }
        Step::NewFolder => view! {
            box {
                ref: wrap,
                style: style::form(),
                TextInput {
                    value: name,
                    label: "New folder under ~/repos".to_string(),
                    placeholder: "name".to_string(),
                    mask: None,
                    on_submit: move |_| {
                        let n = name.get();
                        if !n.trim().is_empty() {
                            folders.update(|f| {
                                f.push(Folder { name: n.trim().to_string(), branch: "main".into(), project: 0 })
                            });
                            folder_sel.set(folders.get().len() - 1);
                            to.set(Step::Folder);
                        }
                    },
                },
            }
        },
    }
}
