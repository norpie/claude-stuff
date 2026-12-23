//! Claude Code: its transcripts, which the hub reads history, titles and past sessions from. Its
//! commands are carried out by the mod in the session.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::super::projects;
use crate::history::{self, Anchors, HistoryError, Page};
use crate::protocol::{Block, EventBatch, ModEvent, Role};
use crate::title::TitleReader;

/// A cheap clone, so its disk reads can go to blocking threads.
#[derive(Clone)]
pub(in crate::server) struct Claude(Arc<Inner>);

struct Inner {
    /// Each session's transcript file, from its hellos or found under `projects_dir`.
    transcripts: Mutex<HashMap<String, PathBuf>>,
    /// Where Claude Code keeps transcripts, one folder per project.
    projects_dir: Option<PathBuf>,
    anchors: Mutex<Anchors>,
    /// Past sessions read from `projects_dir`.
    projects: Mutex<projects::Cache>,
    titles: Mutex<HashMap<String, TitleReader>>,
}

impl Claude {
    pub(in crate::server) fn new(projects_dir: Option<PathBuf>) -> Claude {
        Claude(Arc::new(Inner {
            transcripts: Mutex::new(HashMap::new()),
            projects_dir,
            anchors: Mutex::new(Anchors::default()),
            projects: Mutex::new(projects::Cache::default()),
            titles: Mutex::new(HashMap::new()),
        }))
    }

    pub(in crate::server) fn transcripts(&self) -> MutexGuard<'_, HashMap<String, PathBuf>> {
        self.0
            .transcripts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(in crate::server) fn projects_dir(&self) -> Option<&Path> {
        self.0.projects_dir.as_deref()
    }

    fn anchors(&self) -> MutexGuard<'_, Anchors> {
        self.0
            .anchors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn titles(&self) -> MutexGuard<'_, HashMap<String, TitleReader>> {
        self.0.titles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A hello named the session's transcript.
    pub(in crate::server) fn transcript(&self, session_id: &str, path: &str) {
        self.transcripts()
            .insert(session_id.to_string(), PathBuf::from(path));
        let mut titles = self.titles();
        if titles
            .get(session_id)
            .is_none_or(|r| r.path() != Path::new(path))
        {
            titles.insert(session_id.to_string(), TitleReader::new(path));
        }
    }

    pub(in crate::server) fn forget_title(&self, session_id: &str) {
        self.titles().remove(session_id);
    }

    /// The titles that changed since the last call; reads the disk.
    pub(in crate::server) fn poll_titles(&self) -> Vec<(String, String)> {
        self.titles()
            .iter_mut()
            .filter_map(|(id, reader)| {
                let title = reader.poll().ok().flatten()?.to_string();
                Some((id.clone(), title))
            })
            .collect()
    }

    /// Every past session; reads the disk.
    pub(in crate::server) fn found(&self) -> Vec<projects::Found> {
        match self.projects_dir() {
            Some(dir) => self
                .0
                .projects
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .scan(dir),
            None => Vec::new(),
        }
    }

    /// Whether `id` has a transcript whose `cwd` is `folder`; reads the disk.
    pub(in crate::server) fn check_resume(
        &self,
        folder: &Path,
        id: &str,
    ) -> Result<(), &'static str> {
        if !history::is_plain_id(id) {
            return Err("bad_resume");
        }
        let known = self.transcripts().get(id).cloned().filter(|p| p.is_file());
        let path = known
            .or_else(|| {
                self.projects_dir()
                    .and_then(|dir| history::find_transcript(dir, id))
            })
            .ok_or("bad_resume")?;
        let cwd = projects::read_cwd(&path).ok_or("bad_resume")?;
        if Path::new(&cwd).canonicalize().ok().as_deref() != Some(folder) {
            return Err("bad_resume");
        }
        Ok(())
    }

    /// Runs on a blocking thread: the transcript file of a session, or of one of its agents.
    pub(in crate::server) fn conversation_file(
        &self,
        session_id: &str,
        agent_id: Option<&str>,
    ) -> Result<PathBuf, &'static str> {
        if !history::is_plain_id(session_id) || agent_id.is_some_and(|a| !history::is_plain_id(a)) {
            return Err("bad_request");
        }
        let known = self
            .transcripts()
            .get(session_id)
            .cloned()
            .filter(|p| p.is_file());
        let main = match known {
            Some(path) => path,
            None => {
                let found = self
                    .projects_dir()
                    .and_then(|dir| history::find_transcript(dir, session_id))
                    .ok_or("unknown_session")?;
                self.transcripts()
                    .insert(session_id.to_string(), found.clone());
                found
            }
        };
        match agent_id {
            None => Ok(main),
            Some(agent) => history::agent_path(&main, agent)
                .filter(|p| p.is_file())
                .ok_or("unknown_agent"),
        }
    }

    /// Runs on a blocking thread: finds the conversation's file and reads the page from it.
    pub(in crate::server) fn read_history(
        &self,
        session_id: &str,
        agent_id: Option<&str>,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Page, &'static str> {
        let path = self.conversation_file(session_id, agent_id)?;
        self.anchors()
            .page(&path, agent_id, before, limit)
            .map_err(|e| match e {
                HistoryError::UnknownRow => "unknown_row",
                HistoryError::Io(err) => {
                    eprintln!("can't read {}: {err}", path.display());
                    "read_failed"
                }
            })
    }

    /// Gives bare rows their blocks from the transcript. Those it can't find stay as they are.
    pub(in crate::server) fn fill_bare_rows(&self, batch: &mut EventBatch) {
        let mut pages: HashMap<Option<String>, HashMap<String, Vec<Block>>> = HashMap::new();
        for event in batch.events.iter_mut().filter(|e| is_bare(e)) {
            let ModEvent::Row(row) = event else { continue };
            let page = pages.entry(row.agent_id.clone()).or_insert_with(|| {
                let agent = row.agent_id.as_deref();
                self.conversation_file(&batch.session_id, agent)
                    .ok()
                    .and_then(|path| {
                        let limit = history::DEFAULT_LIMIT;
                        self.anchors().page(&path, agent, None, limit).ok()
                    })
                    .map(|page| page.rows.into_iter().map(|r| (r.uuid, r.blocks)).collect())
                    .unwrap_or_default()
            });
            if let Some(blocks) = page.remove(&row.uuid) {
                row.blocks = blocks;
            }
        }
    }
}

/// A row the mod read back when it loaded and that came without blocks: the API it reads leaves
/// thinking out, and with it the summaries.
pub(in crate::server) fn is_bare(event: &ModEvent) -> bool {
    matches!(event, ModEvent::Row(r)
        if r.door == "backfill" && r.role == Role::Assistant && r.blocks.is_empty())
}
