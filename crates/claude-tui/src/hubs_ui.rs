//! The hubs screen: the paired hubs and their state, pairing another from its code, removing one
//! and reconnecting one.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use claude_hub::client::Credentials;
use jiff::tz::TimeZone;
use tuidom::event::{KeyCode, KeyEvent, KeyModifiers};
use tuidom::style::{Length, Style};
use tuidom_components::{Column, ConfirmDialog, LabelTone, Modal, Table, TextInput};
use tuidom_ui::{Signal, View, derived, effect, state, untracked, view};

use crate::board::HubStatus;
use crate::hubs::{self, Links, SharedBoard, SharedSessions};
use crate::style::{empty, full_footer, full_header, grow, main_column, modal, modal_width};
use crate::toasts::Toasts;
use crate::ui::{hub_text, hub_tone};

/// One paired hub as the table shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct HubRow {
    pub hub_id: String,
    pub machine: String,
    pub status: String,
    pub tone: LabelTone,
    pub addresses: String,
    pub device: String,
}

/// The columns for a table `width` cells wide: the status takes what the others leave, at least
/// 16 cells (`Table` columns can't grow, tuidom ISSUES).
pub fn columns(width: u16) -> Vec<Column> {
    const FIXED: u16 = 12 + 22 + 8;
    // The three separators and the row bar's cell.
    const AROUND: u16 = 3 * 3 + 1;
    let status = width.saturating_sub(FIXED + AROUND).max(16);
    vec![
        Column::new("Machine", 12),
        Column::new("Status", status),
        Column::new("Addresses", 22).grow(),
        Column::new("Device", 8),
    ]
}

pub fn cell_text(row: &HubRow, column: usize) -> String {
    match column {
        0 => row.machine.clone(),
        1 => row.status.clone(),
        2 => row.addresses.clone(),
        _ => row.device.clone(),
    }
}

/// The status in words, without the machine's name (it has a column of its own).
pub fn status_text(status: &HubStatus, tz: &TimeZone) -> String {
    let text = hub_text("", status, tz);
    text.strip_prefix("hub ").unwrap_or(&text).to_string()
}

/// The first eight characters of a device id.
pub fn device_text(creds: Option<&Credentials>) -> String {
    creds
        .map(|c| c.device_id.chars().take(8).collect())
        .unwrap_or_default()
}

pub fn count_text(n: usize) -> String {
    match n {
        0 => "no hubs paired".to_string(),
        1 => "1 hub".to_string(),
        n => format!("{n} hubs"),
    }
}

/// How a pairing ended, and the number of the dialog it was started from.
struct PairingEnd {
    dialog: u64,
    error: Option<String>,
}

/// The pairings that ended, on their way from their tasks to the UI thread. A
/// list, since two can end before an effect runs.
#[derive(Clone)]
struct Ended {
    list: Arc<Mutex<Vec<PairingEnd>>>,
    count: Arc<AtomicU64>,
    revision: Signal<u64>,
}

impl Ended {
    fn new() -> Ended {
        Ended {
            list: Arc::default(),
            count: Arc::default(),
            revision: state(0),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<PairingEnd>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, dialog: u64, error: Option<String>) {
        self.lock().push(PairingEnd { dialog, error });
        self.revision
            .set(self.count.fetch_add(1, Ordering::Relaxed) + 1);
    }

    /// Those not taken yet; an effect that calls it runs again at the next one.
    fn take(&self) -> Vec<PairingEnd> {
        self.revision.get();
        std::mem::take(&mut *self.lock())
    }
}

#[derive(Clone)]
pub struct HubsScreen {
    dir: PathBuf,
    board: SharedBoard,
    sessions: SharedSessions,
    links: Links,
    toasts: Toasts,
    tz: Arc<TimeZone>,
    pub open: Signal<bool>,
    selected: Signal<usize>,
    pairing: Signal<bool>,
    payload: Signal<String>,
    name: Signal<String>,
    error: Signal<String>,
    busy: Signal<bool>,
    /// Counts the pairing dialogs opened, so a pairing knows whether its own is still the one shown.
    dialog: Signal<u64>,
    ended: Ended,
    confirm: Signal<bool>,
    confirm_text: Signal<String>,
    /// The hub the confirm dialog is about.
    removing: Signal<Option<String>>,
    /// The screen's width, for the pairing modal's.
    pub width: Signal<u16>,
    /// Why the last removal failed, in the header until the next one.
    failed: Signal<String>,
}

impl HubsScreen {
    pub fn new(
        dir: PathBuf,
        board: SharedBoard,
        sessions: SharedSessions,
        links: Links,
        toasts: Toasts,
    ) -> HubsScreen {
        let screen = HubsScreen {
            dir,
            board,
            sessions,
            links,
            toasts,
            tz: Arc::new(TimeZone::system()),
            open: state(false),
            selected: state(0),
            pairing: state(false),
            payload: state(String::new()),
            name: state(String::new()),
            error: state(String::new()),
            busy: state(false),
            dialog: state(0),
            ended: Ended::new(),
            confirm: state(false),
            confirm_text: state(String::new()),
            removing: state(None),
            width: state(80),
            failed: state(String::new()),
        };
        let this = screen.clone();
        effect(move || this.settle_ended());
        screen
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    /// A dialog is up, so the keys belong to it.
    pub fn modal_open(&self) -> bool {
        self.pairing.get() || self.confirm.get()
    }

    /// While a dialog is up: `y` removes the hub and `n` leaves it, as in the session's
    /// confirmations, and ctrl+s sends the pairing form. True when the key was used.
    pub fn dialog_key(&self, key: &mut KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('s') && untracked(|| self.pairing.get()) {
                key.prevent_default();
                self.pair();
                return true;
            }
            return false;
        }
        if key.modifiers.contains(KeyModifiers::ALT) || !untracked(|| self.confirm.get()) {
            return false;
        }
        match key.code {
            KeyCode::Char('y') => {
                key.prevent_default();
                self.confirm.set(false);
                self.remove();
                true
            }
            KeyCode::Char('n') => {
                key.prevent_default();
                self.confirm.set(false);
                true
            }
            _ => false,
        }
    }

    pub fn show(&self) {
        self.selected.set(0);
        self.open.set(true);
    }

    fn rows(&self) -> Vec<HubRow> {
        let (saved, _) = hubs::load_credentials(&self.dir);
        let mut rows = self.board.read(|b| {
            b.hubs()
                .map(|(id, hub)| {
                    let creds = saved.iter().find(|c| c.hub_id == id);
                    HubRow {
                        hub_id: id.to_string(),
                        machine: hub.machine.clone(),
                        status: status_text(&hub.status, &self.tz),
                        tone: hub_tone(&hub.status),
                        addresses: creds.map(|c| c.addresses.join(", ")).unwrap_or_default(),
                        device: device_text(creds),
                    }
                })
                .collect::<Vec<_>>()
        });
        rows.sort_by(|a, b| (&a.machine, &a.hub_id).cmp(&(&b.machine, &b.hub_id)));
        rows
    }

    fn selected_row(&self) -> Option<HubRow> {
        let at = untracked(|| self.selected.get());
        self.rows().into_iter().nth(at)
    }

    /// Shows how pairings ended in the dialog each was started from, if that is still open. Run as
    /// an effect, so on the UI thread: no key can close or open a dialog between the check and the
    /// writes.
    fn settle_ended(&self) {
        for PairingEnd { dialog, error } in self.ended.take() {
            let shown = untracked(|| self.pairing.get() && self.dialog.get() == dialog);
            match error {
                Some(e) if shown => {
                    self.error.set(e);
                    self.busy.set(false);
                }
                Some(e) => self.toasts.fail("Couldn't pair", &e),
                None if shown => self.pairing.set(false),
                None => {}
            }
        }
    }

    fn begin_pairing(&self) {
        self.dialog.set(untracked(|| self.dialog.get()) + 1);
        self.payload.set(String::new());
        self.name.set(hubs::default_device_name(&self.dir));
        self.error.set(String::new());
        self.busy.set(false);
        self.pairing.set(true);
    }

    /// Pairs with the hub in the payload field, in a task: the connection takes a moment and
    /// can fail.
    fn pair(&self) {
        if untracked(|| self.busy.get()) {
            return;
        }
        let payload = untracked(|| self.payload.get());
        let name = untracked(|| self.name.get()).trim().to_string();
        let name = if name.is_empty() {
            hubs::default_device_name(&self.dir)
        } else {
            name
        };
        self.busy.set(true);
        self.error.set(String::new());
        let dialog = untracked(|| self.dialog.get());
        let this = self.clone();
        tokio::spawn(async move {
            match hubs::pair(&this.dir, &payload, &name).await {
                Ok(client) => {
                    let machine = client.credentials().machine.clone();
                    let hub_id = client.credentials().hub_id.clone();
                    // A hub paired before is replaced: its old connection goes first.
                    this.links.remove(&hub_id);
                    let link = hubs::connect(&this.board, &this.sessions, client);
                    this.links.add(link);
                    this.ended.push(dialog, None);
                    this.toasts.info(&format!("Paired with {machine}"));
                }
                Err(e) => this.ended.push(dialog, Some(format!("{e:#}"))),
            }
        });
    }

    fn ask_remove(&self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        self.confirm_text.set(format!(
            "Remove {}? Its credentials are deleted; pair again to come back. The hub keeps this device listed until it revokes it.",
            row.machine
        ));
        self.removing.set(Some(row.hub_id));
        self.confirm.set(true);
    }

    fn remove(&self) {
        let Some(hub_id) = untracked(|| self.removing.get()) else {
            return;
        };
        self.failed.set(String::new());
        self.links.remove(&hub_id);
        match hubs::path_of(&self.dir, &hub_id) {
            Ok(path) => {
                if let Err(e) = std::fs::remove_file(&path)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    self.failed
                        .set(format!("Couldn't delete the credentials: {e}"));
                }
            }
            Err(e) => self.failed.set(format!("Couldn't remove the hub: {e}")),
        }
        self.board.change(|b| b.remove_hub(&hub_id));
        self.sessions.change(|s| {
            s.forget_hub(&hub_id);
            (true, ())
        });
        let left = self.rows().len();
        if untracked(|| self.selected.get()) >= left {
            self.selected.set(left.saturating_sub(1));
        }
    }

    fn reconnect(&self) {
        if let Some(row) = self.selected_row() {
            self.links.reconnect(&row.hub_id);
        }
    }

    pub fn key(&self, key: &KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.open.set(false),
            KeyCode::Char('p') => self.begin_pairing(),
            KeyCode::Char('x') => self.ask_remove(),
            KeyCode::Char('r') => self.reconnect(),
            _ => return false,
        }
        true
    }

    pub fn view(&self) -> View {
        let this = self.clone();
        let rows = {
            let this = this.clone();
            derived(move || {
                this.board.read(|_| ());
                this.rows()
            })
        };
        let count = derived(move || rows.with(|r| r.len()));
        let failed = self.failed;
        let width = self.width;
        let facts = derived(move || {
            let n = count.get();
            let mut facts = vec![tuidom_components::Fact::new(count_text(n)).tone(if n == 0 {
                LabelTone::Muted
            } else {
                LabelTone::Default
            })];
            let why = failed.get();
            if !why.is_empty() {
                facts.push(tuidom_components::Fact::new(why).tone(LabelTone::Destructive));
            }
            facts
        });
        let handle = state(Some(this.clone()));
        let selected = self.selected;
        let table_width = state(0u16);
        let table = move || {
            view! {
                box {
                    style: grow(),
                    on_size_change: move |ev| table_width.set(ev.width),
                    Table {
                        autofocus: true,
                        columns: columns(table_width.get()),
                        count: count.get(),
                        cell: move |(row, column): (usize, usize)| {
                            rows.with(|r| r.get(row).map(|r| cell_text(r, column)).unwrap_or_default())
                        },
                        row_tone: move |row: usize| {
                            rows.with(|r| r.get(row).map_or(LabelTone::Default, |r| r.tone))
                        },
                        selected: selected,
                        style: grow(),
                    },
                }
            }
        };
        let empty = move || empty("No hub paired", Some(("p", "pair")));
        let pairing = self.pairing;
        let payload = self.payload;
        let name = self.name;
        let error = self.error;
        let confirm = self.confirm;
        let confirm_text = self.confirm_text;
        let submit = handle;
        let result = handle;
        let has_rows = derived(move || count.get() > 0);
        view! {
            box {
                style: main_column(),
                { full_header("Hubs", facts.get()) },
                match has_rows.get() {
                    true => { { table() } },
                    false => { { empty() } },
                },
                { full_footer(HINTS, true) },
                Modal {
                    open: pairing,
                    title: "Pair a hub".to_string(),
                    style: dialog(modal_width(width.get())),
                    on_submit: move |()| submit.get().expect("the hubs handle is set").pair(),
                    TextInput {
                        value: payload,
                        label: "Pairing code".to_string(),
                        placeholder: "claude-hub pair prints it".to_string(),
                        error: error.get(),
                    },
                    TextInput {
                        value: name,
                        label: "Device name".to_string(),
                    },
                },
                ConfirmDialog {
                    open: confirm,
                    title: "Remove hub".to_string(),
                    message: confirm_text.get(),
                    confirm_label: "Remove".to_string(),
                    destructive: true,
                    on_result: move |ok: bool| {
                        if ok {
                            result.get().expect("the hubs handle is set").remove();
                        }
                    },
                },
            }
        }
    }
}

const HINTS: &[(&str, &str)] = &[("p", "pair"), ("x", "remove"), ("r", "reconnect")];

fn dialog(width: u16) -> Style {
    let mut style = modal(width);
    style.min_height(Length::Cells(0));
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_is_said_without_the_machine() {
        let tz = TimeZone::UTC;
        assert_eq!(status_text(&HubStatus::Connecting, &tz), "connecting");
        assert_eq!(
            status_text(
                &HubStatus::Connected {
                    address: "a".into()
                },
                &tz
            ),
            "connected via a"
        );
        assert_eq!(
            status_text(
                &HubStatus::Refused {
                    reason: "revoked".into()
                },
                &tz
            ),
            "refused (revoked): pair again"
        );
    }

    #[test]
    fn counts_read_in_words() {
        assert_eq!(count_text(0), "no hubs paired");
        assert_eq!(count_text(1), "1 hub");
        assert_eq!(count_text(3), "3 hubs");
    }
}
