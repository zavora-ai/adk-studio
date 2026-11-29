//! Projects as files in a workspace directory.
//!
//! The local Studio host keeps every project as two plain files:
//!
//! ```text
//! <workspace>/<project-folder>/studio.project.json   executable document
//! <workspace>/<project-folder>/studio.layout.json    canvas positions
//! ```
//!
//! The files are the source of truth. Studio writes them on every save, and
//! reads them back whenever they change underneath it: an edit made by a
//! coding agent, a text editor or `git checkout` becomes a new revision, with
//! the same validation a save through the API gets. Nothing here is specific
//! to the canvas, so the CLI and the MCP server use the same store.
//!
//! Layout lives in its own file so that moving a node never shows up as a
//! change to what the project *does*.
//!
//! Revision history is held in memory for the session; across sessions, the
//! history is the user's version control.

use crate::store::{
    CanonicalProjectSummary, LoadedProject, MemoryStore, Page, PageRequest, PipelineStrategyState,
    ProjectRevision, ProjectRevisionSummary, RestoreProjectRevision, RevisionedProjectStore,
    SavePipelineStrategy, SaveProjectRevision, StoreError, WorkspaceScope,
};
use adk_studio_core::{
    CanonicalAuthoringProject, ProjectLayoutDocument, StudioProjectBundle, StudioProjectDocument,
};
use async_trait::async_trait;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use uuid::Uuid;

/// The executable project document.
pub const PROJECT_FILE: &str = "studio.project.json";
/// Canvas positions and editor state.
pub const LAYOUT_FILE: &str = "studio.layout.json";
/// Local, uncommitted state: run records, build cache pointers.
pub const STATE_DIR: &str = ".studio";

/// Author recorded on a revision that came from a file changing on disk.
pub const DISK_AUTHOR: Uuid = Uuid::from_u128(0x6469_736b_0000_0000_0000_0000_0000_0001);

/// How often the watcher looks at the workspace.
pub const WATCH_INTERVAL: Duration = Duration::from_millis(500);

/// Something happened to a project file outside the API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskChange {
    /// Absent only when a file could not be read far enough to learn its id.
    pub project_id: Option<Uuid>,
    /// The project's revision after the change, when it has one.
    pub revision: Option<u64>,
    pub kind: DiskChangeKind,
    /// Project folder, relative to the workspace.
    pub path: String,
    /// Why the file was refused, for [`DiskChangeKind::Invalid`].
    pub message: Option<String>,
    /// What made the change: `disk` for a file edited outside Studio, or the
    /// name of a part of Studio that saved a revision on someone's behalf.
    pub source: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskChangeKind {
    /// A project file appeared and was opened as revision 1.
    Opened,
    /// A project file changed and became a new revision.
    Edited,
    /// The project file is gone, and so is the project.
    Removed,
    /// The file on disk is not a valid project; the last good revision stands.
    Invalid,
}

/// A project file the store could not accept, kept so the UI can show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskProblem {
    pub path: String,
    pub project_id: Option<Uuid>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    digest: [u8; 32],
}

impl FileStamp {
    /// Cheap comparison that avoids re-reading an untouched file.
    fn same_metadata(&self, meta: &std::fs::Metadata) -> bool {
        self.len == meta.len() && self.modified == meta.modified().ok()
    }

    fn of(bytes: &[u8], meta: Option<&std::fs::Metadata>) -> Self {
        Self {
            len: bytes.len() as u64,
            modified: meta.and_then(|meta| meta.modified().ok()),
            digest: Sha256::digest(bytes).into(),
        }
    }
}

#[derive(Debug, Clone)]
struct Tracked {
    dir: PathBuf,
    project: FileStamp,
    /// `None` while the project has no layout file yet.
    layout: Option<FileStamp>,
}

/// File-backed project store for one workspace directory.
pub struct FileStore {
    memory: Arc<MemoryStore>,
    root: PathBuf,
    tracked: Mutex<HashMap<Uuid, Tracked>>,
    problems: Mutex<BTreeMap<PathBuf, DiskProblem>>,
    changes: tokio::sync::broadcast::Sender<DiskChange>,
    /// One reconciliation or write at a time, so a save and the watcher never
    /// interleave between "decide" and "write".
    gate: tokio::sync::Mutex<()>,
}

impl FileStore {
    /// Open `root` as a workspace and load every project in it.
    ///
    /// `memory` holds the session's revisions; pass the same store the rest of
    /// the Studio uses so snapshots and evaluations see these projects.
    pub async fn open(root: impl Into<PathBuf>, memory: Arc<MemoryStore>) -> std::io::Result<Self> {
        let root: PathBuf = root.into();
        std::fs::create_dir_all(&root)?;
        let root = root.canonicalize()?;
        let state = root.join(STATE_DIR);
        std::fs::create_dir_all(&state)?;
        let ignore = state.join(".gitignore");
        if !ignore.exists() {
            // Local state is never committed, whatever the repository ignores.
            std::fs::write(&ignore, "*\n")?;
        }
        let (changes, _) = tokio::sync::broadcast::channel(64);
        let store = Self {
            memory,
            root,
            tracked: Mutex::new(HashMap::new()),
            problems: Mutex::new(BTreeMap::new()),
            changes,
            gate: tokio::sync::Mutex::new(()),
        };
        store.sync_from_disk().await;
        Ok(store)
    }

    /// The workspace directory, canonicalised.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory for local, uncommitted state.
    pub fn state_dir(&self) -> PathBuf {
        self.root.join(STATE_DIR)
    }

    /// Changes made to project files outside the API, as they are noticed.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<DiskChange> {
        self.changes.subscribe()
    }

    /// Tell followers about a revision Studio itself saved for someone, such
    /// as the builder, so every open canvas reviews it like a change on disk.
    pub fn announce(&self, change: DiskChange) {
        let _ = self.changes.send(change);
    }

    /// Project files that are currently refused, oldest path first.
    pub fn problems(&self) -> Vec<DiskProblem> {
        self.problems
            .lock()
            .expect("problems lock")
            .values()
            .cloned()
            .collect()
    }

    /// The folder a project's files live in, relative to the workspace.
    pub fn project_path(&self, id: Uuid) -> Option<String> {
        let tracked = self.tracked.lock().expect("tracked lock");
        tracked.get(&id).map(|entry| self.relative(&entry.dir))
    }

    /// Keep reconciling with the disk until the store is dropped.
    pub fn watch(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let store = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(WATCH_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let Some(store) = store.upgrade() else { break };
                store.sync_from_disk().await;
            }
        })
    }

    fn relative(&self, dir: &Path) -> String {
        let relative = dir.strip_prefix(&self.root).unwrap_or(dir);
        if relative.as_os_str().is_empty() {
            ".".into()
        } else {
            relative.to_string_lossy().replace('\\', "/")
        }
    }

    /// Folders that hold a project file: the workspace itself, then its
    /// immediate children. Dependency and build folders are never searched.
    fn project_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if self.root.join(PROJECT_FILE).is_file() {
            dirs.push(self.root.clone());
        }
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return dirs;
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && name != "target" && name != "node_modules"
            })
            .map(|entry| entry.path())
            .filter(|path| path.join(PROJECT_FILE).is_file())
            .collect();
        children.sort();
        dirs.extend(children);
        dirs
    }

    /// Bring the session in line with the files. Returns what changed.
    pub async fn sync_from_disk(&self) -> Vec<DiskChange> {
        let _gate = self.gate.lock().await;
        let changes = self.reconcile().await;
        for change in &changes {
            // No subscriber is fine: the next load sees the new revision anyway.
            let _ = self.changes.send(change.clone());
        }
        changes
    }

    async fn reconcile(&self) -> Vec<DiskChange> {
        let ws = WorkspaceScope::local();
        let mut changes = Vec::new();
        let dirs = self.project_dirs();

        for dir in &dirs {
            let project_path = dir.join(PROJECT_FILE);
            let layout_path = dir.join(LAYOUT_FILE);
            let project_meta = std::fs::metadata(&project_path).ok();
            let layout_meta = std::fs::metadata(&layout_path).ok();

            let known = {
                let tracked = self.tracked.lock().expect("tracked lock");
                tracked
                    .iter()
                    .find(|(_, entry)| &entry.dir == dir)
                    .map(|(id, entry)| (*id, entry.clone()))
            };
            if let Some((_, entry)) = &known {
                let project_same = project_meta
                    .as_ref()
                    .is_some_and(|meta| entry.project.same_metadata(meta));
                let layout_same = match (&entry.layout, &layout_meta) {
                    (Some(stamp), Some(meta)) => stamp.same_metadata(meta),
                    (None, None) => true,
                    _ => false,
                };
                if project_same && layout_same {
                    continue;
                }
            }

            let Ok(project_bytes) = std::fs::read(&project_path) else {
                continue;
            };
            let layout_bytes = std::fs::read(&layout_path).ok();
            let project_stamp = FileStamp::of(&project_bytes, project_meta.as_ref());
            let layout_stamp = layout_bytes
                .as_ref()
                .map(|bytes| FileStamp::of(bytes, layout_meta.as_ref()));

            if let Some((id, entry)) = &known
                && entry.project.digest == project_stamp.digest
                && entry.layout.as_ref().map(|stamp| stamp.digest)
                    == layout_stamp.as_ref().map(|stamp| stamp.digest)
            {
                // Touched, not changed: remember the new timestamps.
                self.track(*id, dir, project_stamp, layout_stamp);
                continue;
            }

            let bundle = match read_bundle(&project_bytes, layout_bytes.as_deref()) {
                Ok(bundle) => bundle,
                Err(message) => {
                    changes.extend(self.refuse(dir, known.as_ref().map(|(id, _)| *id), message));
                    // Remember the stamps so the same bad bytes are reported once.
                    if let Some((id, _)) = known {
                        self.track(id, dir, project_stamp, layout_stamp);
                    }
                    continue;
                }
            };
            let id = bundle.project.project_id;

            if let Some((known_id, _)) = &known
                && *known_id != id
            {
                changes.extend(self.refuse(
                    dir,
                    Some(*known_id),
                    format!(
                        "the project id changed from {known_id} to {id}; a project keeps its id \
                         for life"
                    ),
                ));
                self.track(*known_id, dir, project_stamp, layout_stamp);
                continue;
            }

            let duplicate = {
                let tracked = self.tracked.lock().expect("tracked lock");
                tracked
                    .get(&id)
                    .filter(|entry| &entry.dir != dir)
                    .map(|entry| self.relative(&entry.dir))
            };
            if let Some(other) = duplicate {
                changes.extend(self.refuse(
                    dir,
                    None,
                    format!(
                        "this project has the same id as the one in `{other}`; copy a project \
                         with `adk-studio project copy` so the copy gets its own id"
                    ),
                ));
                continue;
            }

            let outcome = match known {
                None => self
                    .memory
                    .adopt_revisioned(ws, DISK_AUTHOR, &bundle)
                    .map(|loaded| (DiskChangeKind::Opened, loaded)),
                Some(_) => self.append_from_disk(ws, id, bundle).await,
            };
            match outcome {
                Ok((kind, loaded)) => {
                    self.track(id, dir, project_stamp, layout_stamp);
                    self.problems.lock().expect("problems lock").remove(dir);
                    changes.push(DiskChange {
                        project_id: Some(id),
                        revision: Some(loaded.metadata.current_revision),
                        kind,
                        path: self.relative(dir),
                        message: None,
                        source: "disk",
                    });
                }
                Err(error) => {
                    changes.extend(self.refuse(dir, Some(id), error.to_string()));
                    if self.tracked.lock().expect("tracked lock").contains_key(&id) {
                        self.track(id, dir, project_stamp, layout_stamp);
                    }
                }
            }
        }

        // A tracked project whose file is gone was deleted outside the API.
        let gone: Vec<(Uuid, PathBuf)> = {
            let tracked = self.tracked.lock().expect("tracked lock");
            tracked
                .iter()
                .filter(|(_, entry)| !dirs.contains(&entry.dir))
                .map(|(id, entry)| (*id, entry.dir.clone()))
                .collect()
        };
        for (id, dir) in gone {
            self.tracked.lock().expect("tracked lock").remove(&id);
            self.memory.forget_revisioned(ws, id);
            changes.push(DiskChange {
                project_id: Some(id),
                revision: None,
                kind: DiskChangeKind::Removed,
                path: self.relative(&dir),
                message: None,
                source: "disk",
            });
        }
        // A problem for a folder that no longer holds a project file is stale.
        self.problems
            .lock()
            .expect("problems lock")
            .retain(|dir, _| dirs.contains(dir));
        changes
    }

    /// Append the on-disk bundle as the next revision, unless it already is
    /// the current one.
    async fn append_from_disk(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        bundle: StudioProjectBundle,
    ) -> Result<(DiskChangeKind, LoadedProject), StoreError> {
        let current = self.memory.load_revisioned(ws, id).await?;
        if current.revision.bundle == bundle {
            return Ok((DiskChangeKind::Edited, current));
        }
        self.memory
            .save_revisioned(
                ws,
                id,
                SaveProjectRevision {
                    expected_revision: current.metadata.current_revision,
                    author_id: DISK_AUTHOR,
                    bundle,
                },
            )
            .await
            .map(|loaded| (DiskChangeKind::Edited, loaded))
    }

    fn track(&self, id: Uuid, dir: &Path, project: FileStamp, layout: Option<FileStamp>) {
        self.tracked.lock().expect("tracked lock").insert(
            id,
            Tracked {
                dir: dir.to_path_buf(),
                project,
                layout,
            },
        );
    }

    /// Record a refused file. Reported once per distinct message.
    fn refuse(&self, dir: &Path, project_id: Option<Uuid>, message: String) -> Option<DiskChange> {
        let problem = DiskProblem {
            path: self.relative(dir),
            project_id,
            message: message.clone(),
        };
        let mut problems = self.problems.lock().expect("problems lock");
        if problems.get(dir) == Some(&problem) {
            return None;
        }
        problems.insert(dir.to_path_buf(), problem);
        Some(DiskChange {
            project_id,
            revision: None,
            kind: DiskChangeKind::Invalid,
            path: self.relative(dir),
            message: Some(message),
            source: "disk",
        })
    }

    /// Write a revision's documents to the project's folder.
    fn persist(&self, loaded: &LoadedProject) -> Result<(), StoreError> {
        let id = loaded.metadata.id;
        let dir = {
            let tracked = self.tracked.lock().expect("tracked lock");
            tracked.get(&id).map(|entry| entry.dir.clone())
        }
        .unwrap_or_else(|| self.new_project_dir(&loaded.metadata.name));
        let bundle = &loaded.revision.bundle;
        let project = to_file_bytes(&bundle.project)?;
        let layout = to_file_bytes(&bundle.layout)?;
        std::fs::create_dir_all(&dir).map_err(io_error)?;
        write_atomically(&dir.join(PROJECT_FILE), &project)?;
        write_atomically(&dir.join(LAYOUT_FILE), &layout)?;
        let project_meta = std::fs::metadata(dir.join(PROJECT_FILE)).ok();
        let layout_meta = std::fs::metadata(dir.join(LAYOUT_FILE)).ok();
        self.track(
            id,
            &dir,
            FileStamp::of(&project, project_meta.as_ref()),
            Some(FileStamp::of(&layout, layout_meta.as_ref())),
        );
        self.problems.lock().expect("problems lock").remove(&dir);
        Ok(())
    }

    /// A folder for a new project: its name as a slug, made unique.
    fn new_project_dir(&self, name: &str) -> PathBuf {
        let slug = slug(name);
        let mut candidate = self.root.join(&slug);
        let mut suffix = 2;
        while candidate.exists() {
            candidate = self.root.join(format!("{slug}-{suffix}"));
            suffix += 1;
        }
        candidate
    }

    fn remove_files(&self, id: Uuid) {
        let Some(entry) = self.tracked.lock().expect("tracked lock").remove(&id) else {
            return;
        };
        let _ = std::fs::remove_file(entry.dir.join(PROJECT_FILE));
        let _ = std::fs::remove_file(entry.dir.join(LAYOUT_FILE));
        // Only an empty folder goes: anything else in it is the user's.
        if entry.dir != self.root {
            let _ = std::fs::remove_dir(&entry.dir);
        }
    }
}

/// Lower-case, hyphenated folder name for a project.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "project".into()
    } else {
        out
    }
}

/// Parse the two documents into a bundle, with a message a person can act on.
fn read_bundle(project: &[u8], layout: Option<&[u8]>) -> Result<StudioProjectBundle, String> {
    let project: StudioProjectDocument = serde_json::from_slice(project)
        .map_err(|error| format!("{PROJECT_FILE} is not a valid project document: {error}"))?;
    let layout = match layout {
        Some(bytes) => {
            let layout: ProjectLayoutDocument = serde_json::from_slice(bytes).map_err(|error| {
                format!("{LAYOUT_FILE} is not a valid layout document: {error}")
            })?;
            if layout.project_id != project.project_id {
                return Err(format!(
                    "{LAYOUT_FILE} belongs to project {}, not {}",
                    layout.project_id, project.project_id
                ));
            }
            layout
        }
        // A project written by hand or by an agent need not carry a layout;
        // the canvas arranges it on first open.
        None => CanonicalAuthoringProject::blank(project.project_id, project.name.clone()).layout,
    };
    Ok(StudioProjectBundle { project, layout })
}

/// Pretty JSON with a trailing newline: stable, diffable, and what an editor
/// that formats on save would leave alone.
pub fn to_file_bytes<T: Serialize>(document: &T) -> Result<Vec<u8>, StoreError> {
    let mut bytes = serde_json::to_vec_pretty(document)
        .map_err(|error| StoreError::Backend(error.to_string()))?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Replace a file in one step, so a reader never sees half of it.
fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temporary, bytes).map_err(io_error)?;
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        io_error(error)
    })
}

fn io_error(error: std::io::Error) -> StoreError {
    StoreError::Backend(format!("could not write the project files: {error}"))
}

#[async_trait]
impl RevisionedProjectStore for FileStore {
    async fn list_revisioned(
        &self,
        ws: WorkspaceScope,
        page: &PageRequest,
    ) -> Result<Page<CanonicalProjectSummary>, StoreError> {
        self.sync_from_disk().await;
        self.memory.list_revisioned(ws, page).await
    }

    async fn load_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
    ) -> Result<LoadedProject, StoreError> {
        self.sync_from_disk().await;
        self.memory.load_revisioned(ws, id).await
    }

    async fn create_revisioned(
        &self,
        ws: WorkspaceScope,
        author_id: Uuid,
        bundle: &StudioProjectBundle,
    ) -> Result<LoadedProject, StoreError> {
        self.sync_from_disk().await;
        let _gate = self.gate.lock().await;
        let loaded = self.memory.create_revisioned(ws, author_id, bundle).await?;
        if let Err(error) = self.persist(&loaded) {
            // A project that is not on disk does not exist in a file-first
            // workspace: undo rather than leave one only in memory.
            self.memory.forget_revisioned(ws, loaded.metadata.id);
            return Err(error);
        }
        Ok(loaded)
    }

    async fn save_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: SaveProjectRevision,
    ) -> Result<LoadedProject, StoreError> {
        // Reconcile first: if the file changed underneath the editor, the
        // revision moved and this save is refused as a conflict, not applied
        // over someone else's edit.
        self.sync_from_disk().await;
        let _gate = self.gate.lock().await;
        let loaded = self.memory.save_revisioned(ws, id, request).await?;
        self.persist(&loaded)?;
        Ok(loaded)
    }

    async fn revision_history(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        page: &PageRequest,
    ) -> Result<Page<ProjectRevisionSummary>, StoreError> {
        self.memory.revision_history(ws, id, page).await
    }

    async fn get_revision(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        revision: u64,
    ) -> Result<ProjectRevision, StoreError> {
        self.memory.get_revision(ws, id, revision).await
    }

    async fn restore_revisioned(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: RestoreProjectRevision,
    ) -> Result<LoadedProject, StoreError> {
        self.sync_from_disk().await;
        let _gate = self.gate.lock().await;
        let loaded = self.memory.restore_revisioned(ws, id, request).await?;
        self.persist(&loaded)?;
        Ok(loaded)
    }

    async fn load_pipeline_strategy(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
    ) -> Result<PipelineStrategyState, StoreError> {
        self.memory.load_pipeline_strategy(ws, id).await
    }

    async fn save_pipeline_strategy(
        &self,
        ws: WorkspaceScope,
        id: Uuid,
        request: SavePipelineStrategy,
    ) -> Result<PipelineStrategyState, StoreError> {
        self.memory.save_pipeline_strategy(ws, id, request).await
    }

    async fn delete_revisioned(&self, ws: WorkspaceScope, id: Uuid) -> Result<(), StoreError> {
        self.sync_from_disk().await;
        let _gate = self.gate.lock().await;
        self.memory.delete_revisioned(ws, id).await?;
        self.remove_files(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adk_studio_core::CanonicalAuthoringProject;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "adk-studio-workspace-{name}-{}",
            Uuid::now_v7().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn open(dir: &Path) -> FileStore {
        FileStore::open(dir, Arc::new(MemoryStore::new()))
            .await
            .unwrap()
    }

    fn ws() -> WorkspaceScope {
        WorkspaceScope::local()
    }

    async fn create(store: &FileStore, name: &str) -> LoadedProject {
        let bundle = CanonicalAuthoringProject::blank(Uuid::nil(), name);
        store
            .create_revisioned(ws(), Uuid::nil(), &bundle)
            .await
            .unwrap()
    }

    /// Rewrite the project file the way an agent or an editor would.
    fn edit_on_disk(dir: &Path, edit: impl FnOnce(&mut StudioProjectDocument)) {
        let path = dir.join(PROJECT_FILE);
        let mut document: StudioProjectDocument =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        edit(&mut document);
        std::fs::write(&path, to_file_bytes(&document).unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_new_project_is_two_files_in_a_folder_named_for_it() {
        let root = scratch("create");
        let store = open(&root).await;
        let loaded = create(&store, "Support Desk").await;

        let dir = store.root().join("support-desk");
        let document: StudioProjectDocument =
            serde_json::from_slice(&std::fs::read(dir.join(PROJECT_FILE)).unwrap()).unwrap();
        assert_eq!(document.project_id, loaded.metadata.id);
        assert_eq!(document.name, "Support Desk");
        assert!(dir.join(LAYOUT_FILE).is_file());
        assert_eq!(
            store.project_path(loaded.metadata.id).as_deref(),
            Some("support-desk")
        );
        // Local state is ignored without the user configuring anything.
        assert_eq!(
            std::fs::read_to_string(store.state_dir().join(".gitignore")).unwrap(),
            "*\n"
        );
    }

    #[tokio::test]
    async fn projects_survive_a_restart_with_their_identity() {
        let root = scratch("restart");
        let id = {
            let store = open(&root).await;
            create(&store, "Support Desk").await.metadata.id
        };
        let reopened = open(&root).await;
        let loaded = reopened.load_revisioned(ws(), id).await.unwrap();
        assert_eq!(loaded.metadata.name, "Support Desk");
        assert_eq!(loaded.metadata.current_revision, 1);
        assert_eq!(loaded.revision.author_id, DISK_AUTHOR);
    }

    #[tokio::test]
    async fn an_edit_on_disk_becomes_the_next_revision() {
        let root = scratch("edit");
        let store = open(&root).await;
        let id = create(&store, "Support Desk").await.metadata.id;
        let mut events = store.subscribe();

        edit_on_disk(&store.root().join("support-desk"), |document| {
            document.description = "Triage and refunds".into();
        });
        let changes = store.sync_from_disk().await;

        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, DiskChangeKind::Edited);
        assert_eq!(changes[0].revision, Some(2));
        assert_eq!(events.recv().await.unwrap(), changes[0]);
        let loaded = store.load_revisioned(ws(), id).await.unwrap();
        assert_eq!(loaded.metadata.description, "Triage and refunds");
        assert_eq!(loaded.revision.author_id, DISK_AUTHOR);
        // Reading again does not invent a third revision.
        assert!(store.sync_from_disk().await.is_empty());
    }

    #[tokio::test]
    async fn a_save_over_a_disk_edit_is_a_conflict_not_an_overwrite() {
        let root = scratch("conflict");
        let store = open(&root).await;
        let created = create(&store, "Support Desk").await;
        let id = created.metadata.id;

        edit_on_disk(&store.root().join("support-desk"), |document| {
            document.description = "edited by an agent".into();
        });
        let mut stale = created.revision.bundle.clone();
        stale.project.description = "edited on the canvas".into();
        let refused = store
            .save_revisioned(
                ws(),
                id,
                SaveProjectRevision {
                    expected_revision: 1,
                    author_id: Uuid::nil(),
                    bundle: stale,
                },
            )
            .await;

        assert!(matches!(
            refused,
            Err(StoreError::RevisionConflict {
                expected: 1,
                current: 2
            })
        ));
        let loaded = store.load_revisioned(ws(), id).await.unwrap();
        assert_eq!(loaded.metadata.description, "edited by an agent");
    }

    #[tokio::test]
    async fn an_invalid_file_is_reported_once_and_the_last_good_revision_stands() {
        let root = scratch("invalid");
        let store = open(&root).await;
        let id = create(&store, "Support Desk").await.metadata.id;
        let path = store.root().join("support-desk").join(PROJECT_FILE);

        std::fs::write(&path, b"{ not json").unwrap();
        let changes = store.sync_from_disk().await;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, DiskChangeKind::Invalid);
        assert_eq!(changes[0].project_id, Some(id));
        assert!(store.sync_from_disk().await.is_empty());
        assert_eq!(store.problems().len(), 1);
        let loaded = store.load_revisioned(ws(), id).await.unwrap();
        assert_eq!(loaded.metadata.current_revision, 1);

        // Fixing the file clears the problem and moves on.
        let fixed = to_file_bytes(&{
            let mut document = loaded.revision.bundle.project.clone();
            document.description = "fixed".into();
            document
        })
        .unwrap();
        std::fs::write(&path, fixed).unwrap();
        let changes = store.sync_from_disk().await;
        assert_eq!(changes[0].kind, DiskChangeKind::Edited);
        assert!(store.problems().is_empty());
    }

    #[tokio::test]
    async fn a_file_that_disappears_closes_the_project() {
        let root = scratch("removed");
        let store = open(&root).await;
        let id = create(&store, "Support Desk").await.metadata.id;

        std::fs::remove_file(store.root().join("support-desk").join(PROJECT_FILE)).unwrap();
        let changes = store.sync_from_disk().await;
        assert_eq!(changes[0].kind, DiskChangeKind::Removed);
        assert!(matches!(
            store.load_revisioned(ws(), id).await,
            Err(StoreError::NotFound)
        ));
    }

    #[tokio::test]
    async fn a_copied_folder_does_not_shadow_the_original() {
        let root = scratch("copy");
        let store = open(&root).await;
        create(&store, "Support Desk").await;
        let original = store.root().join("support-desk");
        let copy = store.root().join("support-desk-copy");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::copy(original.join(PROJECT_FILE), copy.join(PROJECT_FILE)).unwrap();

        let changes = store.sync_from_disk().await;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, DiskChangeKind::Invalid);
        assert_eq!(changes[0].path, "support-desk-copy");
        assert_eq!(
            store
                .list_revisioned(ws(), &PageRequest::default())
                .await
                .unwrap()
                .items
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn deleting_through_the_api_removes_only_studios_own_files() {
        let root = scratch("delete");
        let store = open(&root).await;
        let id = create(&store, "Support Desk").await.metadata.id;
        let dir = store.root().join("support-desk");
        std::fs::write(dir.join("notes.md"), "mine").unwrap();

        store.delete_revisioned(ws(), id).await.unwrap();
        assert!(!dir.join(PROJECT_FILE).exists());
        assert!(!dir.join(LAYOUT_FILE).exists());
        assert!(dir.join("notes.md").is_file());
    }

    #[test]
    fn slugs_are_safe_folder_names() {
        assert_eq!(slug("Support Desk"), "support-desk");
        assert_eq!(slug("  Q3 / Refunds!  "), "q3-refunds");
        assert_eq!(slug("../../etc"), "etc");
        assert_eq!(slug("日本語"), "project");
    }
}
