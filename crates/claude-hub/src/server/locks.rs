//! `workflow-lock`'s and `workflow-land`'s records on this machine, read for clients: who holds and
//! waits for the machine and the `need-<name>` locks, and which landings run. The files are in a
//! runtime directory, each written by rename; a record whose process is gone is ignored, never
//! deleted.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

use super::usage::settle;
use super::{Shared, now_ms};
use crate::protocol::{LandingRun, LockResource, LockRun, LocksInfo};

#[derive(Debug, Clone)]
pub struct LocksConfig {
    /// The records' directory; none: locks are off.
    pub dir: Option<PathBuf>,
    /// Claude's `sessions` directory, whose `<pid>.json` files name a process's session.
    pub sessions_dir: Option<PathBuf>,
    /// Read again at least this often: a process dying changes nothing in the directory.
    pub tick: Duration,
    /// After a change, wait until the directory has been quiet this long...
    pub quiet: Duration,
    /// ...but no longer than this after the first change.
    pub max_wait: Duration,
}

impl Default for LocksConfig {
    fn default() -> LocksConfig {
        LocksConfig {
            dir: None,
            sessions_dir: None,
            tick: Duration::from_secs(2),
            quiet: Duration::from_millis(100),
            max_wait: Duration::from_millis(500),
        }
    }
}

/// `$XDG_RUNTIME_DIR/workflow-locks`, else `/run/user/<uid>/workflow-locks`.
pub fn default_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        Some(runtime) => PathBuf::from(runtime).join("workflow-locks"),
        None => {
            let uid = std::fs::metadata("/proc/self").map_or(0, |m| m.uid());
            PathBuf::from(format!("/run/user/{uid}/workflow-locks"))
        }
    }
}

/// `$CLAUDE_CONFIG_DIR/sessions`, else `$HOME/.claude/sessions`.
pub fn default_sessions_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir).join("sessions"));
    }
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(home).join(".claude/sessions"))
}

/// The hub's live sessions, to link a record to one.
#[derive(Debug, Clone, Default)]
pub struct Known {
    pub ids: HashSet<String>,
    /// A live session's `info.name` to the ids that carry it.
    pub names: HashMap<String, Vec<String>>,
}

/// The fields of `/proc/<pid>/stat` after the command name, starting with the state (field 0).
fn stat_fields(pid: u32) -> Option<Vec<String>> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(") ")?;
    Some(rest.split_whitespace().map(str::to_string).collect())
}

/// The process's start time in clock ticks since boot, as `lock.sh` records it.
pub fn start_ticks(pid: u32) -> Option<String> {
    stat_fields(pid)?.get(19).cloned()
}

pub fn parent(pid: u32) -> Option<u32> {
    stat_fields(pid)?.get(1)?.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Holder,
    Waiter,
    GateWaiter,
    Landing,
    Ticket,
}

/// The builds that start freely, for a `lock.sh` that doesn't write `machine.free`.
const FREE_BUILDS: usize = 6;
/// `lock.sh`'s figures: how long a batch of runs that take the machine alone goes on, and how long
/// after one the next is due. Times are centiseconds of uptime.
const BATCH_LENGTH: u64 = 600 * 100;
const BATCH_EVERY: u64 = 1200 * 100;

/// What a ticket's file name and lines say about its place in the queue.
struct Ticket {
    /// The 13 digits of the name: the class (`0` for `--first`), then the sequence number.
    key: String,
    first: bool,
    /// `build`, `alone` or `need`.
    kind: String,
    /// Written by a `lock.sh` that batches and paces, which marks its tickets with a 9th line.
    new: bool,
}

impl Ticket {
    fn is_build(&self) -> bool {
        self.kind == "build"
    }
}

struct Record {
    resource: Option<String>,
    kind: Kind,
    run: LockRun,
    branch: String,
    step: String,
    ticket: Option<Ticket>,
}

fn parse_local_ms(text: &str) -> Option<u64> {
    let civil = DateTime::strptime("%Y-%m-%d %H:%M:%S", text.trim()).ok()?;
    let zoned = civil.to_zoned(TimeZone::system()).ok()?;
    u64::try_from(zoned.timestamp().as_millisecond()).ok()
}

fn mtime_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or_else(now_ms, |d| d.as_millis() as u64)
}

/// The resource and kind a record's file name stands for, with its pid; a ticket's pid is in its
/// first line, not its name, so it is 0 here.
fn classify(name: &str) -> Option<(Option<String>, Kind, u32)> {
    if name.starts_with('.') {
        return None;
    }
    if let Some(rest) = name.strip_prefix("land.") {
        let pid = rest.strip_suffix(".run")?.parse().ok()?;
        return Some((None, Kind::Landing, pid));
    }
    if let Some((resource, _)) = ticket_name(name) {
        return Some((Some(resource), Kind::Ticket, 0));
    }
    let (is_holder, stem) = match name.strip_suffix(".holder") {
        Some(s) => (true, s),
        None => (false, name.strip_suffix(".waiter")?),
    };
    let (base, pid) = stem.rsplit_once('.')?;
    let pid: u32 = pid.parse().ok()?;
    let need = |x: &str| format!("need-{x}");
    if let Some(x) = base.strip_suffix(".lock") {
        let resource = if x == "machine" {
            x.to_string()
        } else {
            need(x.strip_prefix("need-")?)
        };
        let kind = if is_holder {
            Kind::Holder
        } else {
            Kind::Waiter
        };
        return Some((Some(resource), kind, pid));
    }
    if !is_holder {
        return None;
    }
    let resource = if base == "machine.gate" {
        "machine".to_string()
    } else {
        let x = base
            .strip_suffix(".gate")
            .or_else(|| base.strip_suffix(".first"))?;
        need(x.strip_prefix("need-")?)
    };
    Some((Some(resource), Kind::GateWaiter, pid))
}

/// `<base>.<class><12-digit seq>.ticket`: the resource and the 13 digits.
fn ticket_name(name: &str) -> Option<(String, String)> {
    let stem = name.strip_suffix(".ticket")?;
    let (base, key) = stem.rsplit_once('.')?;
    let valid_key = key.len() == 13
        && key.bytes().all(|b| b.is_ascii_digit())
        && matches!(key.as_bytes()[0], b'0' | b'1');
    let valid_base = base == "machine" || base.strip_prefix("need-").is_some_and(|x| !x.is_empty());
    (valid_key && valid_base).then(|| (base.to_string(), key.to_string()))
}

fn command_of(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    // An old `--need`-only run writes an empty first word (`''`).
    let skip = words.iter().take_while(|w| **w == "''").count();
    words[skip..].join(" ")
}

fn mode_of(command: &str) -> Option<String> {
    command
        .split_whitespace()
        .take_while(|w| w.starts_with("--"))
        .find_map(|w| match w {
            "--build" => Some("build".to_string()),
            "--quiet" => Some("quiet".to_string()),
            "--load" => Some("load".to_string()),
            _ => None,
        })
}

fn read_record(path: &Path, name: &str) -> Option<Record> {
    let (resource, kind, file_pid) = classify(name)?;
    let text = std::fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    let ticket = ticket_name(name).map(|(_, key)| Ticket {
        first: key.starts_with('0'),
        key,
        kind: lines.get(7).map_or("", |l| l.trim()).to_string(),
        new: lines.get(8).is_some_and(|l| !l.trim().is_empty()),
    });
    if lines.len() < if ticket.is_some() { 8 } else { 6 } {
        return None;
    }
    let pid: u32 = lines[0].trim().parse().ok()?;
    if (ticket.is_none() && pid != file_pid) || start_ticks(pid)? != lines[1].trim() {
        return None;
    }
    let since_ms = match lines.get(6).and_then(|l| parse_local_ms(l)) {
        Some(ms) => ms,
        None if kind == Kind::Waiter => parse_local_ms(lines[4]).unwrap_or_else(|| mtime_ms(path)),
        None => mtime_ms(path),
    };
    let command = command_of(lines[5]);
    let mode = resource
        .as_deref()
        .filter(|r| *r == "machine")
        .and_then(|_| mode_of(&command));
    Some(Record {
        resource,
        kind,
        run: LockRun {
            pid,
            repo: lines[2].trim().to_string(),
            session: lines[3].trim().to_string(),
            session_id: None,
            command,
            since_ms,
            mode,
            place: None,
            first: false,
            together: false,
        },
        branch: lines.get(7).map_or("", |l| l.trim()).to_string(),
        step: lines.get(8).map_or("", |l| l.trim()).to_string(),
        ticket,
    })
}

/// A claude session's file for the process: `Some(None)` when it has no readable id.
fn session_id_of(sessions_dir: &Path, pid: u32) -> Option<Option<String>> {
    let text = std::fs::read_to_string(sessions_dir.join(format!("{pid}.json"))).ok()?;
    let id = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v["sessionId"].as_str().map(str::to_string));
    Some(id)
}

/// The claude sessions with a file in `sessions_dir` whose process still runs: (pid, session id).
pub fn running_sessions(sessions_dir: &Path) -> Vec<(u32, String)> {
    let Ok(entries) = std::fs::read_dir(sessions_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let pid: u32 = name.to_str()?.strip_suffix(".json")?.parse().ok()?;
            let text = std::fs::read_to_string(entry.path()).ok()?;
            let file: serde_json::Value = serde_json::from_str(&text).ok()?;
            // A file left behind may name a pid that another process has since taken.
            if file["procStart"].as_str()? != start_ticks(pid)? {
                return None;
            }
            Some((pid, file["sessionId"].as_str()?.to_string()))
        })
        .collect()
}

/// The hub session a record belongs to: by the nearest process above it that is a claude
/// session, else by the record's session text as an id, else as a name only one session has.
fn link(pid: u32, session: &str, sessions_dir: Option<&Path>, known: &Known) -> Option<String> {
    if let Some(dir) = sessions_dir {
        let mut at = pid;
        for _ in 0..64 {
            if at <= 1 {
                break;
            }
            if let Some(id) = session_id_of(dir, at) {
                if let Some(id) = id.filter(|id| known.ids.contains(id)) {
                    return Some(id);
                }
                break;
            }
            match parent(at) {
                Some(p) => at = p,
                None => break,
            }
        }
    }
    if known.ids.contains(session) {
        return Some(session.to_string());
    }
    match known.names.get(session).map(Vec::as_slice) {
        Some([only]) => Some(only.clone()),
        _ => None,
    }
}

type Waiting = BTreeMap<u32, (Kind, LockRun)>;

/// Reads the directory; blocks.
pub fn load(dir: &Path, machine: &str, sessions_dir: Option<&Path>, known: &Known) -> LocksInfo {
    let mut records = Vec::new();
    let mut found: BTreeSet<String> = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let file = entry.file_name();
            let Some(name) = file.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            if let Some(x) = name
                .strip_suffix(".lock")
                .and_then(|n| n.strip_prefix("need-"))
            {
                found.insert(format!("need-{x}"));
            }
            if let Some(mut record) = read_record(&entry.path(), name) {
                record.run.session_id =
                    link(record.run.pid, &record.run.session, sessions_dir, known);
                if let Some(r) = &record.resource {
                    found.insert(r.clone());
                }
                records.push(record);
            }
        }
    }
    found.remove("machine");
    let mut names = vec!["machine".to_string()];
    names.extend(found);

    let mut holding: HashMap<String, Vec<LockRun>> = HashMap::new();
    let mut waiting: HashMap<String, Waiting> = HashMap::new();
    let mut ticketed: HashMap<String, Vec<(Ticket, LockRun)>> = HashMap::new();
    let mut landings = Vec::new();
    let mut gate: HashSet<u32> = HashSet::new();
    for record in records {
        let Record {
            resource,
            kind,
            run,
            branch,
            step,
            ticket,
        } = record;
        match (kind, resource) {
            (Kind::Ticket, Some(r)) => {
                if let Some(ticket) = ticket {
                    ticketed.entry(r).or_default().push((ticket, run));
                }
            }
            (Kind::Landing, _) => landings.push(LandingRun {
                pid: run.pid,
                repo: run.repo,
                session: run.session,
                session_id: run.session_id,
                command: run.command,
                since_ms: run.since_ms,
                branch,
                step,
            }),
            (Kind::Holder, Some(r)) => holding.entry(r).or_default().push(run),
            (kind, Some(r)) => {
                // Noted here since a `.waiter` of the same pid replaces the gate's record below.
                if kind == Kind::GateWaiter && r == "machine" {
                    gate.insert(run.pid);
                }
                let waiters = waiting.entry(r).or_default();
                // A `.waiter` wins over a gate's record of the same pid.
                if kind == Kind::Waiter || !waiters.contains_key(&run.pid) {
                    waiters.insert(run.pid, (kind, run));
                }
            }
            (_, None) => {}
        }
    }
    landings.sort_by_key(|l| (l.since_ms, l.pid));
    let resources = names
        .into_iter()
        .map(|name| {
            let mut holders = holding.remove(&name).unwrap_or_default();
            let held: HashSet<u32> = holders.iter().map(|h| h.pid).collect();
            let mut tickets = ticketed.remove(&name).unwrap_or_default();
            tickets.sort_by(|a, b| a.0.key.cmp(&b.0.key));
            let with_ticket: HashSet<u32> = tickets.iter().map(|(_, run)| run.pid).collect();
            let mut seen = HashSet::new();
            let queue: Vec<(Ticket, LockRun)> = tickets
                .into_iter()
                .filter(|(_, run)| !held.contains(&run.pid) && seen.insert(run.pid))
                .collect();
            let mut legacy: Vec<LockRun> = waiting
                .remove(&name)
                .unwrap_or_default()
                .into_values()
                .map(|(_, run)| run)
                .filter(|run| !held.contains(&run.pid) && !with_ticket.contains(&run.pid))
                .collect();
            holders.sort_by_key(|r| (r.since_ms, r.pid));
            legacy.sort_by_key(|r| (r.since_ms, r.pid));
            let mut waiters = if name == "machine" {
                let builds = holders
                    .iter()
                    .filter(|h| h.mode.as_deref() == Some("build"));
                machine_order(
                    queue,
                    &gate,
                    alone_turn(dir),
                    builds.count(),
                    free_builds(dir),
                )
            } else {
                ticket_order(queue)
            };
            waiters.extend(legacy);
            LockResource {
                name,
                holders,
                waiters,
            }
        })
        .collect();
    LocksInfo {
        machine: machine.to_string(),
        resources,
        landings,
        updated_ms: now_ms(),
    }
}

/// Gives a resource's queue its places, in ticket order.
fn ticket_order(queue: Vec<(Ticket, LockRun)>) -> Vec<LockRun> {
    (1..)
        .zip(queue)
        .map(|(place, (ticket, mut run))| {
            run.place = Some(place);
            run.first = ticket.first;
            run
        })
        .collect()
}

/// The time since boot in centiseconds, as `lock.sh` counts it.
fn uptime() -> u64 {
    std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|t| t.split_whitespace().next()?.replace('.', "").parse().ok())
        .unwrap_or(0)
}

/// The four numbers of a `machine.state` line that `lock.sh` would accept.
fn parse_state(line: &str, now: u64) -> Option<[u64; 4]> {
    let number = |word: &str| {
        let valid = word.len() <= 15
            && word.bytes().all(|b| b.is_ascii_digit())
            && (word == "0" || !word.starts_with('0'));
        valid.then(|| word.parse::<u64>().ok()).flatten()
    };
    let words = line.trim_matches([' ', '\t']).split(' ');
    let numbers: Vec<u64> = words.map(number).collect::<Option<_>>()?;
    let state: [u64; 4] = numbers.try_into().ok()?;
    let [batch_start, last_end, _, last_build] = state;
    (batch_start.max(last_end).max(last_build) <= now).then_some(state)
}

/// Whether a run that takes the machine alone goes before the waiting builds: a batch of such runs
/// is going on, or the next one is due.
fn alone_turn(dir: &Path) -> bool {
    let text = std::fs::read_to_string(dir.join("machine.state")).unwrap_or_default();
    let now = uptime();
    let line = text.lines().next().unwrap_or_default();
    let [batch_start, last_end, alone_pid, _] = parse_state(line, now).unwrap_or_default();
    let open = batch_start > 0 && now.saturating_sub(batch_start) < BATCH_LENGTH;
    // While one holds the machine, its end sets `last_end` anew.
    let due = alone_pid == 0 && (last_end == 0 || now.saturating_sub(last_end) >= BATCH_EVERY);
    open || due
}

/// The builds that start freely on this machine, as the last run to queue for it left them.
fn free_builds(dir: &Path) -> usize {
    let text = std::fs::read_to_string(dir.join("machine.free")).unwrap_or_default();
    let line = text.lines().next().unwrap_or_default();
    line.trim().parse().unwrap_or(FREE_BUILDS)
}

/// Which of the machine's waiting tickets, in ticket order, starts next.
fn next_start(
    left: &[(Ticket, LockRun)],
    gate: &HashSet<u32>,
    alone_first: bool,
    free: usize,
) -> usize {
    if let Some(at) = left.iter().position(|(t, _)| t.first && t.is_build()) {
        return at;
    }
    // Its holder waits for the running builds to end, and nobody else starts meanwhile.
    if let Some(at) = left.iter().position(|(_, run)| gate.contains(&run.pid)) {
        return at;
    }
    if left.first().is_some_and(|(t, _)| !t.new && !t.is_build()) {
        return 0;
    }
    let alone = left.iter().position(|(t, _)| t.new && t.kind == "alone");
    if let Some(at) = alone.filter(|_| alone_first) {
        return at;
    }
    // An old build passes nothing but builds, and doesn't pace.
    let leading = left.iter().take_while(|(t, _)| t.is_build()).count();
    let unpaced = (free == 0)
        .then(|| left[..leading].iter().position(|(t, _)| !t.new))
        .flatten();
    let build = || {
        left.iter()
            .enumerate()
            .position(|(i, (t, _))| t.is_build() && (t.new || i < leading))
    };
    unpaced.or_else(build).or(alone).unwrap_or(0)
}

/// Puts the machine's queue in the order it starts in. Places are 1-based, except that builds that
/// start freely one after another share the place of the first.
fn machine_order(
    mut left: Vec<(Ticket, LockRun)>,
    gate: &HashSet<u32>,
    mut alone_first: bool,
    running_builds: usize,
    free_builds: usize,
) -> Vec<LockRun> {
    let mut free = free_builds.saturating_sub(running_builds);
    let mut out: Vec<LockRun> = Vec::with_capacity(left.len());
    let mut last_freely = false;
    while !left.is_empty() {
        let at = next_start(&left, gate, alone_first, free);
        let (ticket, mut run) = left.remove(at);
        let freely = ticket.is_build() && (free > 0 || !ticket.new || ticket.first);
        if ticket.is_build() {
            free = free.saturating_sub(1);
        } else {
            free = free_builds;
            // It opens a batch, unless it only held the gate.
            alone_first |= ticket.new && !gate.contains(&run.pid);
        }
        run.place = Some(out.len() as u32 + 1);
        run.first = ticket.first;
        if let Some(last) = out.last_mut().filter(|_| freely && last_freely) {
            last.together = true;
            run.together = true;
            run.place = last.place;
        }
        last_freely = freely;
        out.push(run);
    }
    out
}

/// Whether two readings say the same, leaving out when they were read.
pub fn same(a: &LocksInfo, b: &LocksInfo) -> bool {
    a.machine == b.machine && a.resources == b.resources && a.landings == b.landings
}

/// The first reading, before the hub takes clients, with no sessions known; `None` when off.
pub async fn first(cfg: &LocksConfig, machine: &str) -> Option<LocksInfo> {
    let dir = cfg.dir.clone()?;
    let sessions_dir = cfg.sessions_dir.clone();
    let machine = machine.to_string();
    let read = tokio::task::spawn_blocking(move || {
        load(&dir, &machine, sessions_dir.as_deref(), &Known::default())
    })
    .await;
    read.ok()
}

fn known(shared: &Shared) -> Known {
    let state = shared.state();
    let mut known = Known::default();
    for (id, _) in state.live_sessions() {
        known.ids.insert(id.to_string());
        if let Some(name) = state.session_info(id).and_then(|i| i.name.clone()) {
            known.names.entry(name).or_default().push(id.to_string());
        }
    }
    known
}

/// Reads again after each change in the directory (debounced) and every tick, and puts a reading
/// that differs from the last into `shared.locks`.
pub(super) async fn run(cfg: LocksConfig, shared: Arc<Shared>) {
    let Some(dir) = cfg.dir.clone() else {
        return;
    };
    let (events, mut changed) = mpsc::unbounded_channel();
    let mut watcher: Option<(RecommendedWatcher, bool)> = None;
    loop {
        // While the directory is missing the watch is on its parent; move it once it exists.
        if watcher.as_ref().is_none_or(|(_, on_dir)| !on_dir) {
            watcher = watch_dir(&dir, events.clone()).ok();
        }
        let (d, sessions_dir, machine) = (
            dir.clone(),
            cfg.sessions_dir.clone(),
            shared.hub.machine.clone(),
        );
        let known = known(&shared);
        let fresh = tokio::task::spawn_blocking(move || {
            load(&d, &machine, sessions_dir.as_deref(), &known)
        })
        .await;
        if let Ok(fresh) = fresh {
            shared.locks.send_if_modified(|last| {
                if last.as_ref().is_some_and(|last| same(last, &fresh)) {
                    return false;
                }
                *last = Some(fresh);
                true
            });
        }
        tokio::select! {
            got = changed.recv() => {
                if got.is_none() {
                    return;
                }
                settle(&mut changed, cfg.quiet, cfg.max_wait).await;
            }
            () = tokio::time::sleep(cfg.tick) => {}
        }
    }
}

/// Watches `dir` for any change; while it doesn't exist, its parent for it being made. The flag
/// says the watch is on `dir` itself.
fn watch_dir(
    dir: &Path,
    tx: mpsc::UnboundedSender<()>,
) -> notify::Result<(RecommendedWatcher, bool)> {
    let under = dir.to_path_buf();
    let mut w = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
        if let Ok(ev) = ev
            && !ev.kind.is_access()
            && ev.paths.iter().any(|p| p.starts_with(&under))
        {
            let _ = tx.send(());
        }
    })?;
    match w.watch(dir, RecursiveMode::NonRecursive) {
        Ok(()) => Ok((w, true)),
        Err(e) => {
            let parent = dir.parent().ok_or(e)?;
            w.watch(parent, RecursiveMode::NonRecursive)?;
            Ok((w, false))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Child, Command, Stdio};

    use super::*;

    /// Live pids for records; killed when it drops, even after a failed assertion.
    struct Children(Vec<Child>);

    impl Children {
        fn spawn(&mut self) -> u32 {
            let child = Command::new("sleep")
                .arg("60")
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let pid = child.id();
            self.0.push(child);
            pid
        }

        fn kill(&mut self, pid: u32) {
            let child = self.0.iter_mut().find(|c| c.id() == pid).unwrap();
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    impl Drop for Children {
        fn drop(&mut self) {
            for child in &mut self.0 {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn write(dir: &Path, name: &str, lines: &[&str]) {
        let tmp = dir.join(format!(".{name}.tmp"));
        std::fs::write(&tmp, lines.join("\n") + "\n").unwrap();
        std::fs::rename(&tmp, dir.join(name)).unwrap();
    }

    fn record(dir: &Path, name: &str, pid: u32, session: &str, command: &str, since: Option<&str>) {
        let ticks = start_ticks(pid).unwrap();
        let pid = pid.to_string();
        let mut lines = vec![
            pid.as_str(),
            ticks.as_str(),
            "claude",
            session,
            "2026-12-14 10:00:00",
            command,
        ];
        lines.extend(since);
        write(dir, name, &lines);
    }

    fn read(dir: &Path) -> LocksInfo {
        load(dir, "m", None, &Known::default())
    }

    fn resource<'a>(info: &'a LocksInfo, name: &str) -> &'a LockResource {
        info.resources.iter().find(|r| r.name == name).unwrap()
    }

    fn pids(runs: &[LockRun]) -> Vec<u32> {
        runs.iter().map(|r| r.pid).collect()
    }

    #[test]
    fn holders_with_six_and_seven_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let (a, b) = (kids.spawn(), kids.spawn());
        let d = dir.path();
        record(
            d,
            &format!("machine.lock.{a}.holder"),
            a,
            "w1",
            "--build cargo test",
            None,
        );
        record(
            d,
            &format!("machine.lock.{b}.holder"),
            b,
            "w2",
            "--quiet sleep 3",
            Some("2026-12-14 11:30:00"),
        );
        let info = read(d);
        assert_eq!(info.machine, "m");
        let machine = resource(&info, "machine");
        assert_eq!(machine.holders.len(), 2);
        let six = machine.holders.iter().find(|h| h.pid == a).unwrap();
        assert_eq!(six.mode.as_deref(), Some("build"));
        assert_eq!(six.command, "--build cargo test");
        assert_eq!(six.session, "w1");
        assert!(
            six.since_ms.abs_diff(now_ms()) < 60_000,
            "six lines: the mtime"
        );
        let seven = machine.holders.iter().find(|h| h.pid == b).unwrap();
        assert_eq!(seven.mode.as_deref(), Some("quiet"));
        assert_eq!(
            seven.since_ms,
            parse_local_ms("2026-12-14 11:30:00").unwrap()
        );
    }

    #[test]
    fn a_need_lock_has_no_mode_and_old_empty_words_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let a = kids.spawn();
        std::fs::write(dir.path().join("need-note20.lock"), "").unwrap();
        record(
            dir.path(),
            &format!("need-note20.lock.{a}.holder"),
            a,
            "w1",
            "'' '' --need note20 adb",
            None,
        );
        let info = read(dir.path());
        assert_eq!(info.resources[0].name, "machine");
        let need = resource(&info, "need-note20");
        assert_eq!(need.holders[0].command, "--need note20 adb");
        assert_eq!(need.holders[0].mode, None);
    }

    #[test]
    fn gates_and_waiters() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let (a, b, c) = (kids.spawn(), kids.spawn(), kids.spawn());
        let d = dir.path();
        let t = |name: String, pid, time| record(d, &name, pid, "s", "--build x", Some(time));
        t(format!("machine.lock.{a}.holder"), a, "2026-12-14 10:00:00");
        // a holds the lock, so its gate record doesn't make it a waiter.
        t(format!("machine.gate.{a}.holder"), a, "2026-12-14 10:00:00");
        // b holds the gate and has a .waiter too: listed once, with the .waiter's time.
        t(format!("machine.gate.{b}.holder"), b, "2026-12-14 10:05:00");
        t(format!("machine.lock.{b}.waiter"), b, "2026-12-14 10:02:00");
        t(format!("need-x.first.{c}.holder"), c, "2026-12-14 09:00:00");
        t(format!("need-x.gate.{b}.holder"), b, "2026-12-14 08:00:00");
        let info = read(d);
        let machine = resource(&info, "machine");
        assert_eq!(pids(&machine.holders), [a]);
        assert_eq!(pids(&machine.waiters), [b]);
        assert_eq!(
            machine.waiters[0].since_ms,
            parse_local_ms("2026-12-14 10:02:00").unwrap()
        );
        let need = resource(&info, "need-x");
        assert!(need.holders.is_empty());
        assert_eq!(pids(&need.waiters), [b, c], "sorted by when they started");
    }

    #[test]
    fn stale_records_dotfiles_and_missing_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let (a, b) = (kids.spawn(), kids.spawn());
        let d = dir.path();
        record(
            d,
            &format!("machine.lock.{a}.holder"),
            a,
            "a",
            "--build x",
            None,
        );
        record(
            d,
            &format!("machine.lock.{b}.holder"),
            b,
            "b",
            "--build x",
            None,
        );
        let own = std::process::id();
        write(
            d,
            &format!("machine.lock.{own}.holder"),
            &[&own.to_string(), "1", "r", "s", "2026-12-14 10:00:00", "x"],
        );
        record(
            d,
            &format!(".machine.lock.{own}.holder"),
            own,
            "s",
            "x",
            None,
        );
        record(d, "unrelated.txt", own, "s", "x", None);
        kids.kill(b);
        let info = read(d);
        assert_eq!(pids(&resource(&info, "machine").holders), [a]);
        assert!(
            d.join(format!("machine.lock.{b}.holder")).exists(),
            "never deleted"
        );

        let gone = read(&d.join("missing"));
        assert_eq!(gone.resources.len(), 1);
        assert!(gone.resources[0].holders.is_empty() && gone.landings.is_empty());
    }

    /// A ticket of the old version, 8 lines.
    fn ticket(dir: &Path, base: &str, class: u8, seq: u32, pid: u32, kind: &str, time: &str) {
        let ticks = start_ticks(pid).unwrap();
        let pid = pid.to_string();
        let command = match (base, kind) {
            ("machine", "build") => "--build x",
            ("machine", _) => "--quiet x",
            _ if class == 0 => "--first --need n x",
            _ => "--need n x",
        };
        write(
            dir,
            &format!("{base}.{class}{seq:012}.ticket"),
            &[
                &pid,
                &ticks,
                "claude",
                "s",
                "2026-12-14 10:00:00",
                command,
                time,
                kind,
            ],
        );
    }

    fn places(runs: &[LockRun]) -> Vec<Option<u32>> {
        runs.iter().map(|r| r.place).collect()
    }

    const T: &str = "2026-12-14 10:00:00";

    #[test]
    fn tickets_are_in_order_by_number_and_first_goes_before() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let (a, b, c) = (kids.spawn(), kids.spawn(), kids.spawn());
        let d = dir.path();
        ticket(d, "need-n", 1, 12, c, "need", T);
        ticket(d, "need-n", 1, 3, b, "need", T);
        ticket(d, "need-n", 0, 20, a, "need", T);
        let info = read(d);
        let need = resource(&info, "need-n");
        assert_eq!(pids(&need.waiters), [a, b, c]);
        assert_eq!(places(&need.waiters), [Some(1), Some(2), Some(3)]);
        let flags: Vec<(bool, bool)> = need.waiters.iter().map(|w| (w.first, w.together)).collect();
        assert_eq!(flags, [(true, false), (false, false), (false, false)]);
        assert_eq!(need.waiters[0].since_ms, parse_local_ms(T).unwrap());
    }

    #[test]
    fn stale_tickets_are_dropped_and_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let (a, b, c) = (kids.spawn(), kids.spawn(), kids.spawn());
        let d = dir.path();
        ticket(d, "machine", 1, 1, a, "alone", T);
        ticket(d, "machine", 1, 2, b, "alone", T);
        ticket(d, "machine", 1, 3, c, "alone", T);
        kids.kill(b);
        let own = std::process::id().to_string();
        write(
            d,
            &format!("machine.1{:012}.ticket", 4),
            &[&own, "1", "r", "s", T, "--quiet x", T, "alone"],
        );
        let info = read(d);
        let machine = resource(&info, "machine");
        assert_eq!(pids(&machine.waiters), [a, c]);
        assert_eq!(places(&machine.waiters), [Some(1), Some(2)]);
    }

    #[test]
    fn a_holder_with_its_ticket_is_shown_once_as_a_holder() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let (a, b) = (kids.spawn(), kids.spawn());
        let d = dir.path();
        ticket(d, "machine", 1, 1, a, "alone", T);
        ticket(d, "machine", 1, 2, b, "alone", T);
        record(
            d,
            &format!("machine.lock.{a}.holder"),
            a,
            "s",
            "--quiet x",
            None,
        );
        let info = read(d);
        let machine = resource(&info, "machine");
        assert_eq!(pids(&machine.holders), [a]);
        assert_eq!(pids(&machine.waiters), [b]);
        assert_eq!(machine.waiters[0].place, Some(1));
    }

    #[test]
    fn a_mixed_queue_lists_the_old_copies_after_the_tickets() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let (a, b, c, e) = (kids.spawn(), kids.spawn(), kids.spawn(), kids.spawn());
        let d = dir.path();
        ticket(d, "machine", 1, 5, a, "alone", T);
        ticket(d, "machine", 1, 6, b, "alone", T);
        let waiter = |pid: u32, time| {
            record(
                d,
                &format!("machine.lock.{pid}.waiter"),
                pid,
                "s",
                "--quiet x",
                Some(time),
            )
        };
        waiter(c, "2026-12-14 09:00:00");
        waiter(a, "2026-12-14 08:00:00");
        record(
            d,
            &format!("machine.gate.{e}.holder"),
            e,
            "s",
            "--quiet x",
            Some("2026-12-14 08:30:00"),
        );
        let info = read(d);
        let machine = resource(&info, "machine");
        assert_eq!(pids(&machine.waiters), [a, b, e, c]);
        assert_eq!(
            places(&machine.waiters),
            [Some(1), Some(2), None, None],
            "a's .waiter is not listed twice"
        );
    }

    #[test]
    fn builds_in_a_row_share_a_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let pids4: Vec<u32> = (0..4).map(|_| kids.spawn()).collect();
        let d = dir.path();
        for (i, (pid, kind)) in pids4
            .iter()
            .zip(["build", "build", "alone", "build"])
            .enumerate()
        {
            ticket(d, "machine", 1, i as u32 + 1, *pid, kind, T);
        }
        let info = read(d);
        let w = &resource(&info, "machine").waiters;
        assert_eq!(places(w), [Some(1), Some(1), Some(3), Some(4)]);
        let together: Vec<bool> = w.iter().map(|r| r.together).collect();
        assert_eq!(together, [true, true, false, false]);
        assert_eq!(w[0].mode.as_deref(), Some("build"));

        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for (i, (pid, kind)) in pids4.iter().zip(["alone", "build", "build"]).enumerate() {
            ticket(d, "machine", 1, i as u32 + 1, *pid, kind, T);
        }
        let info = read(d);
        let w = &resource(&info, "machine").waiters;
        assert_eq!(places(w), [Some(1), Some(2), Some(2)]);
        let together: Vec<bool> = w.iter().map(|r| r.together).collect();
        assert_eq!(together, [false, true, true]);
    }

    /// A machine ticket of this version, with its 9th line.
    fn new_ticket(dir: &Path, seq: u32, pid: u32, kind: &str) {
        ticket(dir, "machine", 1, seq, pid, kind, T);
        let name = dir.join(format!("machine.1{seq:012}.ticket"));
        let mut text = std::fs::read_to_string(&name).unwrap();
        text.push_str("2\n");
        std::fs::write(name, text).unwrap();
    }

    /// Writes `machine.state` with each time given as how many seconds ago it was; none is 0.
    fn state(dir: &Path, batch_start: Option<u64>, last_end: Option<u64>, alone_pid: u32) {
        let now = uptime();
        let at = |ago: Option<u64>| ago.map_or(0, |s| now.saturating_sub(s * 100));
        let line = format!("{} {} {alone_pid} 0", at(batch_start), at(last_end));
        write(dir, "machine.state", &[&line]);
    }

    fn running_build(dir: &Path, pid: u32) {
        let name = format!("machine.lock.{pid}.holder");
        record(dir, &name, pid, "s", "--build x", None);
    }

    /// A directory with new tickets of these kinds, in this order, and their pids.
    fn queue(kids: &mut Children, kinds: &[&str]) -> (tempfile::TempDir, Vec<u32>) {
        let dir = tempfile::tempdir().unwrap();
        let pids = (1..)
            .zip(kinds)
            .map(|(seq, kind)| {
                let pid = kids.spawn();
                new_ticket(dir.path(), seq, pid, kind);
                pid
            })
            .collect();
        (dir, pids)
    }

    /// The machine's waiters as (pid, place, together).
    fn order(dir: &Path) -> Vec<(u32, u32, bool)> {
        resource(&read(dir), "machine")
            .waiters
            .iter()
            .map(|w| (w.pid, w.place.unwrap(), w.together))
            .collect()
    }

    fn started(dir: &Path) -> Vec<u32> {
        pids(&resource(&read(dir), "machine").waiters)
    }

    #[test]
    fn a_deferred_quiet_run_is_listed_after_the_builds() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["alone", "build"]);
        let d = dir.path();
        state(d, None, Some(60), 0);
        assert_eq!(order(d), [(p[1], 1, false), (p[0], 2, false)]);
        running_build(d, kids.spawn());
        assert_eq!(order(d), [(p[1], 1, false), (p[0], 2, false)]);
    }

    #[test]
    fn a_due_quiet_run_is_listed_first() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["build", "alone"]);
        let d = dir.path();
        assert_eq!(started(d), [p[1], p[0]], "no state");
        state(d, None, Some(60), 0);
        assert_eq!(started(d), p, "not due");
        state(d, None, Some(1260), 0);
        assert_eq!(started(d), [p[1], p[0]]);
        let now = uptime();
        for line in [
            "garbage".to_string(),
            format!("0 {now} 0"),
            format!("0 0{now} 0 0"),
            format!("0 {} 0 0", now + 100_000),
        ] {
            write(d, "machine.state", &[&line]);
            assert_eq!(started(d), [p[1], p[0]], "{line}");
        }
    }

    #[test]
    fn an_open_batch_lets_quiet_runs_go_before_builds() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["build", "alone", "alone"]);
        let d = dir.path();
        state(d, Some(60), Some(30), 0);
        assert_eq!(started(d), [p[1], p[2], p[0]]);
        state(d, Some(660), Some(30), 0);
        assert_eq!(started(d), p, "the batch is over");
    }

    #[test]
    fn a_quiet_run_holding_the_machine_leaves_none_due() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["alone", "build"]);
        let d = dir.path();
        let holder = kids.spawn();
        let name = format!("machine.lock.{holder}.holder");
        record(d, &name, holder, "s", "--quiet x", None);
        state(d, None, Some(3000), holder);
        assert_eq!(started(d), [p[1], p[0]]);
    }

    #[test]
    fn a_first_build_is_listed_before_a_due_quiet_run() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["alone", "build"]);
        let d = dir.path();
        let first = kids.spawn();
        ticket(d, "machine", 0, 3, first, "build", T);
        let name = d.join("machine.0000000000003.ticket");
        let text = std::fs::read_to_string(&name).unwrap();
        std::fs::write(name, text + "2\n").unwrap();
        state(d, None, Some(3000), 0);
        assert_eq!(started(d), [first, p[0], p[1]]);
    }

    #[test]
    fn the_gates_holder_is_listed_first() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["build", "alone"]);
        let d = dir.path();
        state(d, None, Some(60), 0);
        for file in ["gate", "lock"] {
            let kind = if file == "gate" { "holder" } else { "waiter" };
            let name = format!("machine.{file}.{}.{kind}", p[1]);
            record(d, &name, p[1], "s", "--quiet x", Some(T));
        }
        assert_eq!(started(d), [p[1], p[0]]);
    }

    #[test]
    fn six_builds_start_together_and_further_ones_one_at_a_time() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["build"; 9]);
        let places: Vec<(u32, bool)> = order(dir.path()).iter().map(|w| (w.1, w.2)).collect();
        let free = [(1, true); 6];
        let paced = [(7, false), (8, false), (9, false)];
        assert_eq!(places, [&free[..], &paced[..]].concat());
        assert_eq!(started(dir.path()), p);

        let (dir, p) = queue(&mut kids, &["build"; 2]);
        let d = dir.path();
        for running in 1..=7 {
            running_build(d, kids.spawn());
            if running >= 5 {
                let apart = [(p[0], 1, false), (p[1], 2, false)];
                assert_eq!(order(d), apart, "{running} running");
            }
        }
    }

    #[test]
    fn the_free_builds_are_those_the_lock_wrote() {
        let mut kids = Children(vec![]);
        let (dir, p) = queue(&mut kids, &["build"; 5]);
        let d = dir.path();
        write(d, "machine.free", &["2"]);
        let expected = [
            (p[0], 1, true),
            (p[1], 1, true),
            (p[2], 3, false),
            (p[3], 4, false),
            (p[4], 5, false),
        ];
        assert_eq!(order(d), expected);

        let (dir, p) = queue(&mut kids, &["alone", "build", "build", "build"]);
        let d = dir.path();
        write(d, "machine.free", &["2"]);
        let first = kids.spawn();
        ticket(d, "machine", 0, 5, first, "build", T);
        let expected = [
            (first, 1, false),
            (p[0], 2, false),
            (p[1], 3, true),
            (p[2], 3, true),
            (p[3], 5, false),
        ];
        assert_eq!(order(d), expected, "an alone run between builds");

        let (dir, _) = queue(&mut kids, &["build"; 7]);
        let d = dir.path();
        write(d, "machine.free", &["two"]);
        let places: Vec<u32> = order(d).iter().map(|w| w.1).collect();
        assert_eq!(places, [1, 1, 1, 1, 1, 1, 7]);
    }

    #[test]
    fn old_tickets_among_new_ones() {
        let mut kids = Children(vec![]);
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let (quiet, old_build) = (kids.spawn(), kids.spawn());
        new_ticket(d, 1, quiet, "alone");
        ticket(d, "machine", 1, 2, old_build, "build", T);
        state(d, None, Some(60), 0);
        assert_eq!(started(d), [quiet, old_build], "deferred, yet not passed");

        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let (quiet, old_quiet, build) = (kids.spawn(), kids.spawn(), kids.spawn());
        new_ticket(d, 1, quiet, "alone");
        ticket(d, "machine", 1, 2, old_quiet, "alone", T);
        new_ticket(d, 3, build, "build");
        state(d, None, Some(60), 0);
        assert_eq!(started(d), [build, quiet, old_quiet]);

        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let (build, old_build) = (kids.spawn(), kids.spawn());
        new_ticket(d, 1, build, "build");
        ticket(d, "machine", 1, 2, old_build, "build", T);
        for _ in 0..FREE_BUILDS {
            running_build(d, kids.spawn());
        }
        assert_eq!(started(d), [old_build, build], "old copies don't pace");
    }

    #[test]
    fn a_need_base_with_only_a_ticket_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let a = kids.spawn();
        ticket(dir.path(), "need-z", 1, 1, a, "need", T);
        let info = read(dir.path());
        assert_eq!(pids(&resource(&info, "need-z").waiters), [a]);
    }

    #[test]
    fn landings() {
        let dir = tempfile::tempdir().unwrap();
        let own = std::process::id();
        let pid = own.to_string();
        let ticks = start_ticks(own).unwrap();
        write(
            dir.path(),
            &format!("land.{own}.run"),
            &[
                &pid,
                &ticks,
                "claude",
                "w",
                "2026-12-14 10:00:00",
                "workflow-land b",
                "2026-12-14 10:01:00",
                "b",
                "checking",
            ],
        );
        let info = read(dir.path());
        let l = &info.landings[0];
        assert_eq!((l.branch.as_str(), l.step.as_str()), ("b", "checking"));
        assert_eq!(l.since_ms, parse_local_ms("2026-12-14 10:01:00").unwrap());
        assert_eq!(l.repo, "claude");
    }

    #[test]
    fn sessions_link_by_ancestry_id_and_unique_name() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = tempfile::tempdir().unwrap();
        let mut kids = Children(vec![]);
        let a = kids.spawn();
        let own = std::process::id();
        std::fs::write(
            sessions.path().join(format!("{own}.json")),
            r#"{"sessionId":"sid-1"}"#,
        )
        .unwrap();
        let d = dir.path();
        let known = Known {
            ids: HashSet::from(["sid-1".to_string(), "sid-2".to_string()]),
            names: HashMap::from([
                ("alone".to_string(), vec!["sid-3".to_string()]),
                (
                    "twin".to_string(),
                    vec!["sid-4".to_string(), "sid-5".to_string()],
                ),
            ]),
        };
        let linked = |session: &str, sessions_dir: Option<&Path>| {
            record(
                d,
                &format!("machine.lock.{a}.holder"),
                a,
                session,
                "--build x",
                None,
            );
            load(d, "m", sessions_dir, &known).resources[0].holders[0]
                .session_id
                .clone()
        };
        let by_ancestry = Some("sid-1".to_string());
        assert_eq!(linked("none", Some(sessions.path())), by_ancestry);
        assert_eq!(linked("none", None), None);
        assert_eq!(linked("sid-2", None), Some("sid-2".to_string()));
        assert_eq!(linked("sid-2", Some(sessions.path())), by_ancestry);
        assert_eq!(linked("alone", None), Some("sid-3".to_string()));
        assert_eq!(linked("twin", None), None);
    }

    #[test]
    fn running_sessions_are_the_files_of_live_processes() {
        let dir = tempfile::tempdir().unwrap();
        let mut children = Children(Vec::new());
        let file = |pid: u32, start: &str, session: &str| {
            let text = serde_json::json!({"sessionId": session, "procStart": start});
            std::fs::write(dir.path().join(format!("{pid}.json")), text.to_string()).unwrap();
        };
        let (live, reused, dead) = (children.spawn(), children.spawn(), children.spawn());
        file(live, &start_ticks(live).unwrap(), "live");
        file(reused, "1", "reused");
        file(dead, &start_ticks(dead).unwrap(), "dead");
        children.kill(dead);
        assert_eq!(running_sessions(dir.path()), [(live, "live".to_string())]);
    }

    #[test]
    fn same_ignores_when_it_was_read() {
        let dir = tempfile::tempdir().unwrap();
        let a = read(dir.path());
        let mut b = a.clone();
        b.updated_ms += 5;
        assert!(same(&a, &b));
        b.machine = "other".into();
        assert!(!same(&a, &b));
    }
}
