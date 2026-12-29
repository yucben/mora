//! Process-isolated YouTube probe and import worker manager per ADR-0002.
//!
//! Keeps heavy download/ASR runtimes (`yt-dlp`, `ffmpeg`, `faster-whisper`) completely
//! outside `study-host` and `study-core` by spawning short-lived, killable worker
//! subprocesses and tracking job progress in memory without holding locks across I/O.

pub use crate::import_log::ErrorCode;
use crate::import_log::Failure;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
pub use study_core::model::ChapterInfo;
use study_core::model::{ClipId, ClipMeta, CoreError};
use study_core::store::ClipStore;

pub const DEFAULT_WORKER_SCRIPT: &str = "./scripts/ingest_worker.py";
pub const DEFAULT_PROBE_TIMEOUT_SECS: u64 = 45;
/// Maximum time without a progress report, independent of source length.
pub const DEFAULT_IMPORT_TIMEOUT_SECS: u64 = 1800;

const MIN_WINDOW_SECS: f64 = 10.0;
const MAX_URL_BYTES: usize = 512;
const MAX_TITLE_CHARS: usize = 160;
const MAX_ERROR_CHARS: usize = 300;
const MAX_PIPE_BYTES: u64 = 2 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(50);

const ALLOWED_YOUTUBE_HOSTS: &[&str] = &[
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "music.youtube.com",
    "youtu.be",
];

const ALLOWED_KINDS: &[&str] = &[
    "podcast",
    "interview",
    "news",
    "speech",
    "lecture",
    "dialogue",
];

pub(crate) struct WorkerProcess {
    pub(crate) child: Child,
    tree: ProcessTree,
}

impl WorkerProcess {
    pub(crate) fn spawn(cmd: &mut Command) -> std::io::Result<Self> {
        let (child, tree) = ProcessTree::spawn(cmd)?;
        Ok(Self { child, tree })
    }

    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    fn close_tree(&mut self) {
        self.tree.close();
    }

    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        self.child.wait()
    }
}

impl Drop for WorkerProcess {
    fn drop(&mut self) {
        self.tree.close();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
#[path = "unix_group.rs"]
mod process_tree;

#[cfg(unix)]
pub use process_tree::install_signal_handlers;

#[cfg(windows)]
#[path = "windows_job.rs"]
mod process_tree;

use process_tree::ProcessTree;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportConfig {
    pub worker_script: PathBuf,
    pub worker_cmd: Option<PathBuf>,
    pub desktop_data: Option<PathBuf>,
    pub desktop_scratch: Option<PathBuf>,
    pub probe_timeout: Duration,
    pub import_timeout: Duration,
}

impl Default for ImportConfig {
    fn default() -> Self {
        Self {
            worker_script: PathBuf::from(DEFAULT_WORKER_SCRIPT),
            worker_cmd: None,
            desktop_data: None,
            desktop_scratch: None,
            probe_timeout: Duration::from_secs(DEFAULT_PROBE_TIMEOUT_SECS),
            import_timeout: Duration::from_secs(DEFAULT_IMPORT_TIMEOUT_SECS),
        }
    }
}

impl ImportConfig {
    fn log_root<'a>(&'a self, store: &'a ClipStore) -> &'a Path {
        self.desktop_data.as_deref().unwrap_or(store.clips_root())
    }

    pub fn from_worker_settings(worker_script: PathBuf, worker_cmd: Option<PathBuf>) -> Self {
        Self {
            worker_script,
            worker_cmd,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeResult {
    pub video_id: String,
    pub title: String,
    pub channel: String,
    pub duration_sec: u32,
    pub default_start_sec: u32,
    pub default_end_sec: u32,
    pub suggested_clip_id: String,
    #[serde(default)]
    pub saved: bool,
    #[serde(default)]
    pub chapters: Vec<ChapterInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportClipRequest {
    pub url: String,
    pub library_key: Option<String>,
    pub operation_id: Option<String>,
    pub start_sec: Option<f64>,
    pub end_sec: Option<f64>,
    pub video_id: Option<String>,
    #[serde(default)]
    pub keep_video: bool,
    /// Opening a saved source must never fall back to a network import.
    #[serde(default)]
    pub reuse_only: bool,
    pub title: String,
    #[serde(default)]
    pub clip_id: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportJobStatus {
    Running,
    Done,
    Error,
}

/// Bind a client-generated job ID to a single, immutable import intent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportOptions {
    library_key: String,
    video_id: String,
    title: String,
    kind: String,
    keep_video: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportJobSnapshot {
    pub job_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<ImportOptions>,
    pub clip_id: String,
    pub status: ImportJobStatus,
    pub stage: String,
    pub progress_pct: u8,
    #[serde(default)]
    pub published_batches: usize,
    pub clip: Option<ClipMeta>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
}

impl ImportJobSnapshot {
    fn replay(&self, options: &ImportOptions) -> Result<Self, ImportError> {
        if self.options.as_ref() != Some(options) {
            return Err(ImportError::Conflict("Import settings changed".into()));
        }
        Ok(self.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    BadRequest(String),
    Conflict(String),
    Busy(String),
    WorkerFailed(String),
    Timeout(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadRequest(msg)
            | Self::Conflict(msg)
            | Self::Busy(msg)
            | Self::WorkerFailed(msg)
            | Self::Timeout(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ImportError {}

impl ImportError {
    pub(crate) fn code(&self) -> ErrorCode {
        match self {
            Self::Busy(_) => ErrorCode::Busy,
            Self::Timeout(_) => ErrorCode::Timeout,
            Self::WorkerFailed(msg) => Failure::classify("probe", msg).reason,
            _ => ErrorCode::Unknown,
        }
    }
}

#[derive(Debug, Clone)]
enum ImportScope {
    Whole { video_id: String, keep_video: bool },
    Window { start: f64, end: f64 },
}

#[derive(Debug, Clone)]
struct ValidatedImportRequest {
    url: String,
    scope: ImportScope,
    resume: bool,
    title: String,
    clip_id: ClipId,
    kind: String,
}

#[derive(Debug, Deserialize)]
struct ProgressUpdate {
    #[serde(default)]
    published_batches: usize,
    stage: String,
    progress_pct: u8,
}

pub struct ImportManager {
    store: ClipStore,
    config: ImportConfig,
    jobs: Arc<Mutex<HashMap<String, ImportJobSnapshot>>>,
    next_seq: AtomicU64,
    probe_slot: Mutex<()>,
}

impl ImportManager {
    pub fn new(store: ClipStore, config: ImportConfig) -> Self {
        Self {
            store,
            config,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            next_seq: AtomicU64::new(1),
            probe_slot: Mutex::new(()),
        }
    }

    pub(crate) fn storage(&self) -> std::io::Result<crate::storage::Usage> {
        crate::storage::usage(&self.store, self.config.desktop_data.as_deref())
    }

    pub(crate) fn clean_storage(&self, target: crate::storage::Target) -> Result<(), ImportError> {
        let desktop = self.config.desktop_data.as_deref();
        if desktop.is_none() && matches!(target, crate::storage::Target::Model) {
            return Err(ImportError::BadRequest("Only desktop models can be managed".into()));
        }
        let busy = || ImportError::Busy("Wait for the current import or lookup to finish".into());
        // Hold both gates through cleanup so a worker cannot start mid-delete.
        let _probe = self.probe_slot.try_lock().map_err(|_| busy())?;
        let jobs = self.jobs.try_lock().map_err(|_| busy())?;
        if jobs.values().any(|job| job.status == ImportJobStatus::Running) {
            return Err(busy());
        }
        crate::storage::clean(desktop.unwrap_or(self.store.clips_root()), target, desktop.is_some())
            .map_err(|_| ImportError::Conflict("Storage changed or unavailable".into()))
    }

    pub fn get_job(&self, job_id: &str) -> Option<ImportJobSnapshot> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.get(job_id).cloned()
    }

    fn saved_video(&self, id: &str) -> Result<Option<ClipMeta>, ImportError> {
        self.store.youtube_source(id).map_err(|error| match error {
            CoreError::AlreadyExists(_) => ImportError::Conflict("video in Trash".into()),
            _ => ImportError::Conflict("Cannot read the saved video".into()),
        })
    }

    pub fn probe_url(&self, raw_url: &str) -> Result<ProbeResult, ImportError> {
        self.try_probe_url(raw_url).inspect_err(|err| {
            if let ImportError::WorkerFailed(msg) | ImportError::Timeout(msg) = err {
                Failure::classify("probe", msg).record(self.config.log_root(&self.store));
            }
        })
    }

    fn try_probe_url(&self, raw_url: &str) -> Result<ProbeResult, ImportError> {
        let url = validate_youtube_url(raw_url).map_err(ImportError::BadRequest)?;
        if let Some(meta) = self.saved_video(&extract_video_slug(&url))? {
            if let Some(source) = meta.youtube {
                return Ok(ProbeResult {
                    video_id: source.video_id,
                    title: meta.title,
                    channel: source.channel,
                    duration_sec: source.duration_sec,
                    chapters: source.chapters,
                    default_start_sec: 0,
                    default_end_sec: source.duration_sec,
                    suggested_clip_id: meta.id.to_string(),
                    saved: true,
                });
            }
        }
        // A changed link can invalidate a pending UI request before yt-dlp exits.
        let _slot = self.probe_slot.try_lock().map_err(|_| {
            ImportError::Busy("A video lookup is in progress. Try again shortly.".into())
        })?;
        let mut cmd = build_probe_command(&self.config, &url);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut worker = WorkerProcess::spawn(&mut cmd)
            .map_err(|e| ImportError::WorkerFailed(format!("failed to spawn probe worker: {e}")))?;

        let stdout_handle = spawn_bounded_reader(worker.child.stdout.take(), MAX_PIPE_BYTES);
        let stderr_handle = spawn_bounded_reader(worker.child.stderr.take(), MAX_PIPE_BYTES);

        let deadline = Instant::now() + self.config.probe_timeout;
        let exit_status = loop {
            match worker.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        worker.close_tree();
                        let _ = worker.wait();
                        let _ = join_reader(stdout_handle);
                        let _ = join_reader(stderr_handle);
                        return Err(ImportError::Timeout(format!(
                            "probe timed out after {}s",
                            self.config.probe_timeout.as_secs()
                        )));
                    }
                    thread::sleep(POLL_INTERVAL);
                }
                Err(e) => {
                    worker.close_tree();
                    let _ = worker.wait();
                    let _ = join_reader(stdout_handle);
                    let _ = join_reader(stderr_handle);
                    return Err(ImportError::WorkerFailed(format!(
                        "failed while waiting for probe worker: {e}"
                    )));
                }
            }
        };
        worker.close_tree();

        let stdout_bytes = join_reader(stdout_handle);
        let stderr_bytes = join_reader(stderr_handle);

        if !exit_status.success() {
            let stderr_text = String::from_utf8_lossy(&stderr_bytes);
            let msg = extract_last_stderr_line(&stderr_text)
                .unwrap_or_else(|| format!("probe worker exited with status {exit_status}"));
            return Err(ImportError::WorkerFailed(msg));
        }

        let stdout_text = String::from_utf8_lossy(&stdout_bytes);
        serde_json::from_str::<ProbeResult>(stdout_text.trim()).map_err(|e| {
            ImportError::WorkerFailed(format!(
                "invalid probe output from worker: {}",
                sanitize_text(&e.to_string(), MAX_ERROR_CHARS)
            ))
        })
    }

    pub fn start_import(
        &self,
        mut req: ImportClipRequest,
    ) -> Result<ImportJobSnapshot, ImportError> {
        let reuse_only = req.reuse_only;
        let library_key = req.library_key.take();
        if library_key
            .as_ref()
            .is_some_and(|key| *key != self.store.library_key())
        {
            return Err(ImportError::Conflict("study library changed".into()));
        }
        let operation_id = req.operation_id.take();
        let validated = validate_import_request(req)?;
        // The browser records this ID before sending the request, so it can
        // poll the same job even if the 202 response never reaches the page.
        let operation = if let Some(id) = operation_id {
            let valid = id.strip_prefix("web-").is_some_and(|s|
                s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            let (Some(library_key), ImportScope::Whole { video_id, keep_video }) =
                (library_key, &validated.scope) else {
                return Err(ImportError::BadRequest("Expected a whole-video library import".into()));
            };
            if !valid || reuse_only {
                return Err(ImportError::BadRequest("Invalid import operation".into()));
            }
            let options = ImportOptions {
                library_key,
                video_id: video_id.clone(),
                title: validated.title.clone(),
                kind: validated.kind.clone(),
                keep_video: *keep_video,
            };
            if let Some(existing) = self.get_job(&id) {
                return existing.replay(&options);
            }
            Some((id, options))
        } else {
            None
        };
        if let ImportScope::Whole { video_id, keep_video } = &validated.scope {
            if let Some(clip) = self.saved_video(video_id)? {
                if *keep_video && !clip.youtube.as_ref().is_some_and(|y| y.has_video) {
                    return Err(ImportError::Conflict("Already saved as audio and transcript".into()));
                }
                let mut saved = ImportJobSnapshot {
                    job_id: String::new(),
                    options: None,
                    clip_id: clip.id.to_string(),
                    status: ImportJobStatus::Done,
                    stage: "saved".into(),
                    progress_pct: 100,
                    published_batches: 0,
                    clip: Some(clip),
                    error: None,
                    error_code: None,
                };
                if let Some((id, options)) = operation {
                    let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(existing) = jobs.get(&id) {
                        return existing.replay(&options);
                    }
                    saved.job_id = id.clone();
                    saved.options = Some(options);
                    jobs.insert(id, saved.clone());
                }
                return Ok(saved);
            }
        }

        if reuse_only {
            return Err(ImportError::Conflict("video no longer saved".into()));
        }

        self.launch(validated, operation)
    }

    /// Attach to an active worker or continue its durable checkpoint after restart.
    pub fn transcribe(&self, id: ClipId, priority_ms: Option<u32>) -> Result<ImportJobSnapshot, ImportError> {
        let clip = self.store.load_transcription_source(&id)
            .map_err(|_| ImportError::Conflict("Video unavailable".into()))?;
        let source = clip.youtube.as_ref().filter(|_| clip.id == id && clip.transcription.is_some())
            .ok_or_else(|| ImportError::BadRequest("Expected a saved transcription".into()))?;
        if clip.transcript_complete {
            return Ok(ImportJobSnapshot {
                job_id: String::new(), options: None, clip_id: id.to_string(), status: ImportJobStatus::Done,
                stage: "ready".into(), progress_pct: 100, published_batches: 0,
                clip: Some(clip.to_meta(0)), error: None, error_code: None,
            });
        }
        if let Some(ms) = priority_ms {
            if ms >= clip.duration_ms {
                return Err(ImportError::BadRequest("Position outside video".into()));
            }
            self.store.prioritize_transcription(&id, ms)
                .map_err(|_| ImportError::Conflict("Cannot schedule passage".into()))?;
        }
        self.launch(ValidatedImportRequest {
            clip_id: id, title: clip.title, url: source.url.clone(), kind: clip.kind, resume: true,
            scope: ImportScope::Whole { video_id: source.video_id.clone(), keep_video: source.has_video },
        }, None)
    }

    fn launch(
        &self,
        validated: ValidatedImportRequest,
        operation: Option<(String, ImportOptions)>,
    ) -> Result<ImportJobSnapshot, ImportError> {
        let initial = {
            let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            // A simultaneous delivery may have won the race during the saved-source lookup.
            if let Some((id, options)) = &operation {
                if let Some(existing) = jobs.get(id) {
                    return existing.replay(options);
                }
            }
            if !validated.resume && self.store.clip_dir(&validated.clip_id).exists() {
                return Err(ImportError::Conflict(format!(
                    "clip '{}' already exists",
                    validated.clip_id.as_str()
                )));
            }
            for existing in jobs.values() {
                if existing.status == ImportJobStatus::Running {
                    if existing.clip_id == validated.clip_id.as_str() {
                        if validated.resume {
                            return Ok(existing.clone());
                        }
                        if matches!(validated.scope, ImportScope::Whole { .. }) {
                            return Err(ImportError::Busy(
                                "This video is already being imported".into(),
                            ));
                        }
                        return Err(ImportError::Conflict(format!(
                            "an import job is already running for clip '{}'",
                            validated.clip_id.as_str()
                        )));
                    }
                    return Err(ImportError::Busy(format!(
                        "another import job ('{}') is already running; wait for it to finish",
                        existing.job_id
                    )));
                }
            }

            let (job_id, options) = if let Some((id, options)) = operation {
                (id, Some(options))
            } else {
                let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
                // A tab may still be watching the first job of the previous host.
                let started = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                (
                    format!("imp-{:x}-{started:x}-{seq:x}", std::process::id()),
                    None,
                )
            };
            let snapshot = ImportJobSnapshot {
                job_id: job_id.clone(),
                options,
                clip_id: validated.clip_id.as_str().to_string(),
                status: ImportJobStatus::Running,
                stage: "starting".to_string(),
                progress_pct: 5,
                published_batches: 0,
                clip: None,
                error: None,
                error_code: None,
            };
            jobs.insert(job_id, snapshot.clone());
            snapshot
        };

        let jobs_ref = Arc::clone(&self.jobs);
        let config = self.config.clone();
        let store = self.store.clone();
        let job_id = initial.job_id.clone();

        let spawn_result = thread::Builder::new()
            .name(format!("import-{}", initial.job_id))
            .spawn(move || {
                run_import_job(jobs_ref, config, store, validated, job_id);
            });

        if let Err(e) = spawn_result {
            let msg = format!("failed to launch import worker thread: {e}");
            mark_job_error(&self.jobs, &initial.job_id, self.config.log_root(&self.store), msg.clone());
            return Err(ImportError::WorkerFailed(msg));
        }

        Ok(initial)
    }
}

fn run_import_job(
    jobs: Arc<Mutex<HashMap<String, ImportJobSnapshot>>>,
    config: ImportConfig,
    store: ClipStore,
    req: ValidatedImportRequest,
    job_id: String,
) {
    let fail = |message| mark_job_error(&jobs, &job_id, config.log_root(&store), message);
    if let Err(e) = fs::create_dir_all(store.clips_root()) {
        fail(format!("failed to prepare clips directory: {e}"));
        return;
    }

    // Serialize checkpoint writers even if two desktop windows restart together.
    let path = store.clips_root().join(format!(".transcribing-{}.lock", req.clip_id));
    let Ok(lock) = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path) else {
        fail("Cannot open transcription lock".into());
        return;
    };
    if lock.try_lock().is_err() {
        fail("Video is already being transcribed".into());
        return;
    }
    let mut cmd = build_import_command(&config, &req, store.clips_root());
    if config.desktop_data.is_none() {
        cmd.env_remove("MORA_IMPORT_TEMP");
        if !req.resume && matches!(req.scope, ImportScope::Whole { .. }) {
            if let Some(dir) = crate::scratch::web_cache(store.clips_root()) {
                cmd.env("MORA_IMPORT_TEMP", dir);
            }
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut worker = match WorkerProcess::spawn(&mut cmd) {
        Ok(worker) => worker,
        Err(e) => {
            fail(format!("failed to spawn import worker: {e}"));
            return;
        }
    };

    let stdout_handle = spawn_bounded_reader(worker.child.stdout.take(), MAX_PIPE_BYTES);
    let activity = Arc::new(Mutex::new(Instant::now()));
    let stderr_handle = spawn_progress_stderr_reader(
        Arc::clone(&activity),
        worker.child.stderr.take(),
        Arc::clone(&jobs),
        job_id.clone(),
    );

    let exit_status = loop {
        match worker.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if activity.lock().unwrap_or_else(|e| e.into_inner()).elapsed() >= config.import_timeout {
                    worker.close_tree();
                    let _ = worker.wait();
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    fail(format!(
                        "import timed out after {}s",
                        config.import_timeout.as_secs()
                    ));
                    return;
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(e) => {
                worker.close_tree();
                let _ = worker.wait();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                fail(format!("failed while waiting for import worker: {e}"));
                return;
            }
        }
    };
    worker.close_tree();

    let stderr_tail = stderr_handle.join().unwrap_or_default();
    let stdout_bytes = join_reader(stdout_handle);

    if !exit_status.success() {
        let msg = stderr_tail
            .iter()
            .rev()
            .find(|line| !line.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("import worker exited with status {exit_status}"));
        fail(msg);
        return;
    }

    let stdout_text = String::from_utf8_lossy(&stdout_bytes);
    let meta: ClipMeta = match serde_json::from_str(stdout_text.trim()) {
        Ok(m) => m,
        Err(e) => {
            fail(format!(
                "invalid import output from worker: {}",
                sanitize_text(&e.to_string(), MAX_ERROR_CHARS)
            ));
            return;
        }
    };

    if meta.id != req.clip_id {
        fail(format!(
            "worker returned clip id '{}' instead of expected '{}'",
            meta.id.as_str(),
            req.clip_id.as_str()
        ));
        return;
    }

    let integrity = store.load_clip(&req.clip_id).and_then(|detail| {
        if let ImportScope::Whole { video_id, keep_video } = &req.scope {
            let valid = detail.transcript_complete && detail.id == req.clip_id
                && detail.youtube == meta.youtube
                && detail.youtube.as_ref().is_some_and(|y| {
                    y.video_id == *video_id && y.has_video == *keep_video
                })
                && (!keep_video || store.clip_dir(&req.clip_id).join("video.mp4").is_file())
                && !detail.segments.is_empty();
            if !valid {
                return Err(CoreError::Parse("incomplete or mismatched video".into()));
            }
        }
        Ok(())
    });
    if let Err(e) = integrity {
        fail(format!(
            "imported clip failed integrity check: {}",
            sanitize_text(&e.to_string(), MAX_ERROR_CHARS)
        ));
        return;
    }

    if !store.clip_dir(&req.clip_id).join("audio.wav").is_file() {
        fail(format!(
            "imported clip '{}' is missing audio.wav",
            req.clip_id.as_str()
        ));
        return;
    }

    let mut map = jobs.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = map.get_mut(&job_id) {
        job.status = ImportJobStatus::Done;
        job.stage = "ready".to_string();
        job.progress_pct = 100;
        job.clip = Some(meta);
        job.error = None;
    }
}

fn mark_job_error(
    jobs: &Arc<Mutex<HashMap<String, ImportJobSnapshot>>>,
    job_id: &str,
    log_root: &Path,
    message: String,
) {
    // Capture the last worker stage before publishing "failed". Keep I/O outside the jobs lock.
    let failure = {
        let map = jobs.lock().unwrap_or_else(|e| e.into_inner());
        let Some(job) = map.get(job_id) else { return };
        Failure::classify(&job.stage, &message)
    };
    failure.record(log_root);
    let clean = sanitize_text(&message, MAX_ERROR_CHARS);
    let mut map = jobs.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = map.get_mut(job_id) {
        job.status = ImportJobStatus::Error;
        job.stage = "failed".to_string();
        job.error = Some(clean);
        job.error_code = Some(failure.reason);
    }
}

fn spawn_bounded_reader<R: Read + Send + 'static>(
    stream: Option<R>,
    max_bytes: u64,
) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(reader) = stream {
            let _ = reader.take(max_bytes).read_to_end(&mut buf);
        }
        buf
    })
}

fn join_reader(handle: thread::JoinHandle<Vec<u8>>) -> Vec<u8> {
    handle.join().unwrap_or_default()
}

fn spawn_progress_stderr_reader<R: Read + Send + 'static>(
    activity: Arc<Mutex<Instant>>,
    stream: Option<R>,
    jobs: Arc<Mutex<HashMap<String, ImportJobSnapshot>>>,
    job_id: String,
) -> thread::JoinHandle<Vec<String>> {
    thread::spawn(move || {
        let mut tail: Vec<String> = Vec::new();
        let Some(reader) = stream else {
            return tail;
        };
        let buf_reader = BufReader::new(reader);
        // A non-UTF-8 diagnostic must not close the pipe on subsequent progress writes.
        for line_res in buf_reader.split(b'\n') {
            let Ok(line) = line_res else {
                break;
            };
            let line = String::from_utf8_lossy(&line);
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(payload) = trimmed.strip_prefix("PROGRESS:") {
                if let Ok(update) = serde_json::from_str::<ProgressUpdate>(payload.trim()) {
                    *activity.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
                    let stage = sanitize_text(&update.stage, 64);
                    let pct = update.progress_pct.min(100);
                    let mut map = jobs.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = map.get_mut(&job_id) {
                        if job.status == ImportJobStatus::Running {
                            if !stage.is_empty() {
                                job.stage = stage;
                            }
                            job.progress_pct = pct;
                            job.published_batches = job.published_batches.max(update.published_batches);
                        }
                    }
                    continue;
                }
            }
            let clean = sanitize_text(trimmed, MAX_ERROR_CHARS);
            if !clean.is_empty() {
                if tail.len() >= 8 {
                    tail.remove(0);
                }
                tail.push(clean);
            }
        }
        tail
    })
}

pub fn resolve_uv_bin() -> PathBuf {
    let local_uv = std::env::home_dir().map(|home| home.join(".local/bin/uv"));
    resolve_uv_bin_with(std::env::var("STUDY_UV_BIN").ok(), local_uv.as_deref())
}

fn resolve_uv_bin_with(env_val: Option<String>, fallback_path: Option<&Path>) -> PathBuf {
    if let Some(raw) = env_val {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(path) = fallback_path.filter(|path| path.is_file()) {
        return path.to_path_buf();
    }
    PathBuf::from("uv")
}

fn desktop_command(config: &ImportConfig, executable: &Path) -> Command {
    let mut cmd = Command::new(executable);
    if let Some(root) = &config.desktop_data {
        cmd.env_remove("WHISPER_MODEL_DIR")
            .env("MORA_MODEL_CACHE", root.join("models"))
            .env_remove("MORA_IMPORT_TEMP")
            .env("YTDLP_NO_PLUGINS", "1");
        if let Some(dir) = &config.desktop_scratch {
            cmd.env("MORA_IMPORT_TEMP", dir);
        }
    }
    cmd
}

fn build_probe_command(config: &ImportConfig, url: &str) -> Command {
    if let Some(worker_cmd) = &config.worker_cmd {
        let mut cmd = desktop_command(config, worker_cmd);
        cmd.args(["probe", "--url", url]);
        cmd
    } else {
        let mut cmd = Command::new(resolve_uv_bin());
        cmd.args(["run", "--with", "yt-dlp==2026.12.12", "python3"])
            .arg(&config.worker_script)
            .args(["probe", "--url", url]);
        cmd
    }
}

fn build_import_command(
    config: &ImportConfig,
    req: &ValidatedImportRequest,
    clips_dir: &Path,
) -> Command {
    let mut cmd = if let Some(worker_cmd) = &config.worker_cmd {
        desktop_command(config, worker_cmd)
    } else {
        let mut cmd = Command::new(resolve_uv_bin());
        cmd.args([
            "run", "--with", "yt-dlp==2026.12.12", "--with", "imageio-ffmpeg",
            "--with", "faster-whisper", "--with", "numpy", "python3",
        ])
        .arg(&config.worker_script);
        cmd
    };
    if req.resume {
        cmd.args(["resume", "--clip-id", req.clip_id.as_str(), "--clips-dir"]).arg(clips_dir);
        return cmd;
    }
    cmd.args(["import", "--url", &req.url]);
    match &req.scope {
        ImportScope::Whole { video_id, keep_video } => {
            // IDs can start with a dash.
            cmd.arg(format!("--video-id={video_id}"));
            if *keep_video {
                cmd.arg("--keep-video");
            }
        }
        ImportScope::Window { start, end } => {
            cmd.args(["--start", &start.to_string(), "--end", &end.to_string()]);
        }
    }
    cmd.args(["--clip-id", req.clip_id.as_str()]);
    if req.title.starts_with('-') {
        cmd.arg(format!("--title={}", req.title));
    } else {
        cmd.args(["--title", &req.title]);
    }
    cmd.arg("--clips-dir").arg(clips_dir)
        .args(["--kind", &req.kind]);
    cmd
}

pub fn validate_youtube_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("YouTube URL must not be empty".to_string());
    }
    if trimmed.len() > MAX_URL_BYTES {
        return Err(format!(
            "YouTube URL must be at most {MAX_URL_BYTES} bytes"
        ));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("YouTube URL must not contain whitespace or control characters".to_string());
    }

    let rest = trimmed
        .strip_prefix("https://")
        .ok_or_else(|| "YouTube URL must start with https://".to_string())?;

    let split_idx = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..split_idx];
    let after_host = &rest[split_idx..];

    if authority.is_empty() {
        return Err("YouTube URL is missing a host".to_string());
    }
    if authority.contains('@') {
        return Err("YouTube URL must not contain userinfo (@)".to_string());
    }
    if authority.contains('\\') {
        return Err("YouTube URL host must not contain backslash".to_string());
    }

    let host = authority.to_ascii_lowercase();
    if !ALLOWED_YOUTUBE_HOSTS.contains(&host.as_str()) {
        return Err(format!("unsupported YouTube host '{host}'"));
    }

    let path_and_query = after_host
        .split_once('#')
        .map(|(pq, _)| pq)
        .unwrap_or(after_host);
    let (path, query) = path_and_query
        .split_once('?')
        .unwrap_or((path_and_query, ""));
    let has_path = !path.trim_matches('/').is_empty();
    let has_query = !query.is_empty();
    if !has_path && !has_query {
        return Err("YouTube URL must include a non-empty path or query".to_string());
    }

    let url = format!("https://{host}{after_host}");
    // Parse structure before decoding. Decode only the video ID, once, so
    // probe, saved-source lookup and import agree with the worker's parse_qs.
    let slug = extract_video_slug(&url);
    if slug.contains('%') {
        let id = decode_video_id(&slug).ok_or("invalid encoded YouTube video ID")?;
        return Ok(format!("https://www.youtube.com/watch?v={id}"));
    }
    Ok(url)
}

fn decode_video_id(raw: &str) -> Option<String> {
    let mut chars = raw.chars();
    let mut id = String::new();
    while let Some(ch) = chars.next() {
        let decoded = if ch == '%' {
            char::from_u32(chars.next()?.to_digit(16)? * 16 + chars.next()?.to_digit(16)?)?
        } else {
            ch
        };
        if !decoded.is_ascii_alphanumeric() && !matches!(decoded, '-' | '_') {
            return None;
        }
        id.push(decoded);
    }
    Some(id)
}

fn validate_import_request(req: ImportClipRequest) -> Result<ValidatedImportRequest, ImportError> {
    let url = validate_youtube_url(&req.url).map_err(ImportError::BadRequest)?;

    let title = req.title.trim();
    if title.is_empty() {
        return Err(ImportError::BadRequest("title must not be empty".to_string()));
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(ImportError::BadRequest(format!(
            "title must be at most {MAX_TITLE_CHARS} characters"
        )));
    }
    if title.chars().any(|c| c.is_control()) {
        return Err(ImportError::BadRequest(
            "title must not contain control characters".to_string(),
        ));
    }

    let kind = match req.kind.as_deref().map(str::trim) {
        None | Some("") => "podcast".to_string(),
        Some(k) if ALLOWED_KINDS.contains(&k) => k.to_string(),
        Some(other) => {
            return Err(ImportError::BadRequest(format!(
                "unsupported kind '{other}': expected one of {}",
                ALLOWED_KINDS.join(", ")
            )));
        }
    };

    let (scope, clip_id) = match (req.start_sec, req.end_sec) {
        (None, None) => {
            let video_id = extract_video_slug(&url);
            if !(3..=44).contains(&video_id.len())
                || !video_id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                || req.video_id.as_ref().is_some_and(|id| id != &video_id)
            {
                return Err(ImportError::BadRequest("invalid or mismatched video ID".into()));
            }
            // Hex is reversible, URL-safe and distinct even on case-insensitive filesystems.
            let hex: String = video_id.bytes().map(|b| format!("{b:02x}")).collect();
            let id = ClipId::parse(&format!("yt-full-{hex}"))
                .map_err(|e| ImportError::BadRequest(e.to_string()))?;
            (ImportScope::Whole { video_id, keep_video: req.keep_video }, id)
        }
        (Some(start), Some(end)) if !req.keep_video && req.video_id.is_none() => {
            if !start.is_finite() || start < 0.0 || !end.is_finite() || end - start < MIN_WINDOW_SECS {
                return Err(ImportError::BadRequest("invalid import window".into()));
            }
            let id = match req.clip_id.as_deref().map(str::trim) {
                Some(raw) if !raw.is_empty() => {
                    ClipId::parse(raw).map_err(|e| ImportError::BadRequest(e.to_string()))?
                }
                _ => derive_clip_id(&url, start, end),
            };
            (ImportScope::Window { start, end }, id)
        }
        _ => return Err(ImportError::BadRequest("expected a whole video or a start/end window".into())),
    };

    Ok(ValidatedImportRequest {
        url,
        scope,
        resume: false,
        title: title.to_string(),
        clip_id,
        kind,
    })
}

pub fn derive_clip_id(validated_url: &str, start_sec: f64, end_sec: f64) -> ClipId {
    let raw_slug = extract_video_slug(validated_url);
    let mut slug = sanitize_slug(&raw_slug, 48);
    if slug.is_empty() {
        slug = format!("{:08x}", (fnv1a64(validated_url.as_bytes()) & 0xffff_ffff) as u32);
    }

    let start_s = start_sec.max(0.0).floor() as u64;
    let end_s = end_sec.max(0.0).floor() as u64;
    let start_mmss = format!("{:02}{:02}", start_s / 60, start_s % 60);
    let end_mmss = format!("{:02}{:02}", end_s / 60, end_s % 60);

    let candidate = format!("yt-{slug}-{start_mmss}-{end_mmss}");
    ClipId::parse(&candidate).unwrap_or_else(|_| {
        let hash = (fnv1a64(validated_url.as_bytes()) & 0xffff_ffff) as u32;
        ClipId::parse(&format!("yt-{hash:08x}-{start_mmss}-{end_mmss}"))
            .expect("derived fallback clip id is always valid")
    })
}

fn extract_video_slug(url: &str) -> String {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let split_idx = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..split_idx];
    let after_host = &rest[split_idx..];
    let path_and_query = after_host
        .split_once('#')
        .map(|(pq, _)| pq)
        .unwrap_or(after_host);
    let (path, query) = path_and_query
        .split_once('?')
        .unwrap_or((path_and_query, ""));

    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if host.eq_ignore_ascii_case("youtu.be") {
        return if segments.len() == 1 {
            segments[0].into()
        } else {
            String::new()
        };
    }
    if segments.len() >= 2 && matches!(segments[0], "shorts" | "embed" | "live" | "v") {
        return segments[1].to_string();
    }
    if segments.first() == Some(&"watch") {
        for pair in query.split('&') {
            if let Some(("v" | "%76", v)) = pair.split_once('=') {
                if !v.is_empty() {
                    return v.to_string();
                }
            }
        }
    }
    String::new()
}

fn sanitize_slug(raw: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= max_len {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn extract_last_stderr_line(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("PROGRESS:"))
        .map(|line| sanitize_text(line, MAX_ERROR_CHARS))
        .filter(|s| !s.is_empty())
}

fn sanitize_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = true;
    for ch in raw.chars() {
        let normalized = if ch.is_control() || ch.is_whitespace() {
            ' '
        } else {
            ch
        };
        if normalized == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(normalized);
            prev_space = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.trim().to_string()
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_waits_for_workers() {
        let manager = ImportManager::new(ClipStore::new("unused"), ImportConfig {
            desktop_data: Some("unused".into()), ..ImportConfig::default()
        });
        let clean = || manager.clean_storage(crate::storage::Target::Cache);
        let probe = manager.probe_slot.lock().unwrap();
        assert!(matches!(clean(), Err(ImportError::Busy(_))));
        drop(probe);
        manager.jobs.lock().unwrap().insert("id".into(), ImportJobSnapshot {
            job_id: "id".into(), options: None, clip_id: "clip".into(), status: ImportJobStatus::Running,
            stage: "starting".into(), progress_pct: 5, published_batches: 0, clip: None, error: None, error_code: None,
        });
        assert!(matches!(clean(), Err(ImportError::Busy(_))));
    }

    #[test]
    fn a_second_probe_cannot_start_a_worker() {
        let manager = ImportManager::new(ClipStore::new("unused"), ImportConfig::default());
        let _pending = manager.probe_slot.lock().unwrap();
        assert!(matches!(
            manager.probe_url(&valid_import_req().url),
            Err(ImportError::Busy(_))
        ));
    }

    fn valid_import_req() -> ImportClipRequest {
        ImportClipRequest {
            url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            library_key: None,
            operation_id: None,
            start_sec: Some(30.0),
            end_sec: Some(90.0),
            video_id: None,
            keep_video: false,
            reuse_only: false,
            title: "Sample Podcast Segment".into(),
            clip_id: None,
            kind: None,
        }
    }

    #[test]
    fn youtube_url_allowlist_accepts_valid_and_rejects_unsafe_urls() {
        assert_eq!(
            validate_youtube_url("  https://www.youtube.com/watch?v=dQw4w9WgXcQ  ").unwrap(),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
        assert_eq!(
            validate_youtube_url("https://WWW.YOUTUBE.COM/watch?v=AbCdEf12345").unwrap(),
            "https://www.youtube.com/watch?v=AbCdEf12345"
        );
        assert!(validate_youtube_url("https://youtube.com/watch?v=abc123&t=42").is_ok());
        assert!(validate_youtube_url("https://m.youtube.com/watch?v=abc123").is_ok());
        assert!(validate_youtube_url("https://music.youtube.com/watch?v=abc123").is_ok());
        assert!(validate_youtube_url("https://youtu.be/dQw4w9WgXcQ").is_ok());
        assert!(validate_youtube_url("https://www.youtube.com/shorts/abc123").is_ok());

        // Reject invalid schemes, hosts, userinfo, whitespace, empty path/query, oversized URLs.
        for bad in [
            "",
            "   ",
            "http://www.youtube.com/watch?v=abc",
            "file:///etc/passwd",
            "https://evil.com/watch?v=abc",
            "https://notyoutube.com/watch?v=abc",
            "https://youtube.com.evil.com/watch?v=abc",
            "https://youtube.com@evil.com/watch?v=abc",
            "https://user:pass@www.youtube.com/watch?v=abc",
            "https://www.youtube.com\\@evil.com/watch?v=abc",
            "https://www.youtube.com/watch?v=abc def",
            "https://www.youtube.com/watch?v=abc\nfoo",
            "https://www.youtube.com",
            "https://www.youtube.com/",
            "https://www.youtube.com/#section",
            "https://www.youtube.com/?",
        ] {
            assert!(
                validate_youtube_url(bad).is_err(),
                "expected URL to be rejected: {bad:?}"
            );
        }

        let oversized = format!("https://www.youtube.com/watch?v={}", "a".repeat(600));
        assert!(validate_youtube_url(&oversized).is_err());
    }

    #[test]
    fn import_request_validation_enforces_range_kind_title_and_clip_id() {
        // Default kind + deterministic derived clip_id.
        let ok = validate_import_request(valid_import_req()).unwrap();
        assert_eq!(ok.kind, "podcast");
        assert_eq!(ok.clip_id.as_str(), "yt-dqw4w9wgxcq-0030-0130");

        // Legacy windows still enforce a minimum, without a six-minute cap.
        let mut min_dur = valid_import_req();
        min_dur.start_sec = Some(0.0);
        min_dur.end_sec = Some(10.0);
        assert!(validate_import_request(min_dur).is_ok());

        let mut max_dur = valid_import_req();
        max_dur.start_sec = Some(10.0);
        max_dur.end_sec = Some(370.0);
        assert!(validate_import_request(max_dur).is_ok());

        // Duration < 10s rejected.
        let mut too_short = valid_import_req();
        too_short.start_sec = Some(10.0);
        too_short.end_sec = Some(19.9);
        assert!(matches!(
            validate_import_request(too_short),
            Err(ImportError::BadRequest(_))
        ));

        let mut long = valid_import_req();
        long.start_sec = Some(0.0);
        long.end_sec = Some(7200.0);
        assert!(validate_import_request(long).is_ok());

        // start >= end or negative / non-finite rejected.
        for (s, e) in [
            (20.0, 20.0),
            (30.0, 10.0),
            (-1.0, 20.0),
            (f64::NAN, 20.0),
            (0.0, f64::INFINITY),
        ] {
            let mut req = valid_import_req();
            req.start_sec = Some(s);
            req.end_sec = Some(e);
            assert!(
                matches!(validate_import_request(req), Err(ImportError::BadRequest(_))),
                "expected ({s}, {e}) to fail"
            );
        }

        // Invalid ClipId rejected.
        let mut bad_id = valid_import_req();
        bad_id.clip_id = Some("../escape".into());
        assert!(matches!(
            validate_import_request(bad_id),
            Err(ImportError::BadRequest(_))
        ));

        // Invalid kind rejected; allowlisted kind accepted.
        let mut bad_kind = valid_import_req();
        bad_kind.kind = Some("audiobook".into());
        assert!(matches!(
            validate_import_request(bad_kind),
            Err(ImportError::BadRequest(_))
        ));

        let mut good_kind = valid_import_req();
        good_kind.kind = Some("lecture".into());
        assert_eq!(validate_import_request(good_kind).unwrap().kind, "lecture");

        // Empty or oversized title rejected.
        let mut empty_title = valid_import_req();
        empty_title.title = "   ".into();
        assert!(matches!(
            validate_import_request(empty_title),
            Err(ImportError::BadRequest(_))
        ));

        let mut huge_title = valid_import_req();
        huge_title.title = "x".repeat(161);
        assert!(matches!(
            validate_import_request(huge_title),
            Err(ImportError::BadRequest(_))
        ));
    }

    #[test]
    fn whole_imports_preserve_identity_and_ignore_timestamps() {
        let whole = |url: &str| ImportClipRequest {
            url: url.into(),
            title: "-Demo title".into(),
            start_sec: None,
            end_sec: None,
            ..valid_import_req()
        };
        let original = validate_import_request(whole("https://youtu.be/-Ab_cd12345?t=60")).unwrap();
        let second = validate_import_request(whole(
            "https://www.youtube.com/watch?t=3000&v=-Ab_cd12345#t=1"
        )).unwrap();
        assert_eq!(original.clip_id, second.clip_id);
        for url in [
            "https://www.youtube.com/watch?v=%2DAb%5Fcd1234%35&t=1",
            "https://youtu.be/-Ab_cd1234%35",
            "https://youtube.com/shorts/-Ab_cd1234%35",
        ] {
            let mut request = whole(url);
            request.video_id = Some("-Ab_cd12345".into());
            let encoded = validate_import_request(request).unwrap();
            assert_eq!(encoded.clip_id, original.clip_id);
            assert_eq!(extract_video_slug(&encoded.url), "-Ab_cd12345");
        }
        for bad in ["abc%2Fdef", "abc%26def", "abc%252Ddef", "abc%3", "abc%zz"] {
            assert!(
                validate_import_request(whole(&format!("https://youtube.com/watch?v={bad}")))
                    .is_err()
            );
        }
        for alias in ["-ab_cd12345", "-Ab-cd12345", "_Ab_cd12345"] {
            let req = whole(&format!("https://youtube.com/shorts/{alias}"));
            assert_ne!(original.clip_id, validate_import_request(req).unwrap().clip_id);
        }
        let mut mismatch = whole("https://youtu.be/-Ab_cd12345");
        mismatch.video_id = Some("-ab_cd12345".into());
        assert!(validate_import_request(mismatch).is_err());

        let cmd = build_import_command(&ImportConfig::default(), &original, Path::new("clips"));
        assert!(cmd.get_args().any(|a| a == "--video-id=-Ab_cd12345"));
        assert!(cmd.get_args().any(|a| a == "--title=-Demo title"));
        assert!(!cmd.get_args().any(|a| a == "--keep-video" || a == "--end"));
    }

    #[test]
    fn saved_video_registers_the_operation_and_rejects_changed_options() {
        let root = std::env::temp_dir().join(format!("mora-saved-import-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let store = ClipStore::new(&root);
        let id = "web-0123456789abcdef0123456789abcdef";
        let request = ImportClipRequest {
            url: "https://youtu.be/studio00001".into(),
            library_key: Some(store.library_key()),
            operation_id: Some(id.into()),
            start_sec: None,
            end_sec: None,
            ..valid_import_req()
        };
        let dir = root.join("saved");
        fs::create_dir(&dir).unwrap();
        let detail = serde_json::json!({
            "id": "saved", "title": "Original", "source": request.url, "kind": "podcast",
            "duration_ms": 1000,
            "youtube": {
                "video_id": "studio00001", "url": request.url, "title": "Original",
                "channel": "Studio", "duration_sec": 1, "has_video": false
            },
            "segments": [{"id": 1, "original_start_ms": 0, "original_end_ms": 1000, "text": "Hello."}]
        });
        fs::write(dir.join("segments.json"), detail.to_string()).unwrap();
        let wav = study_core::audio::encode_wav_16bit(&[0.0; 16000], 16000);
        fs::write(dir.join("audio.wav"), wav).unwrap();
        let manager = ImportManager::new(store, ImportConfig::default());
        let reopen = manager.start_import(ImportClipRequest {
            operation_id: None, reuse_only: true, ..request.clone()
        }).unwrap();
        assert!(reopen.job_id.is_empty() && reopen.options.is_none());
        let saved = manager.start_import(request.clone()).unwrap();
        assert_eq!(saved.job_id, id);
        assert_eq!(saved.status, ImportJobStatus::Done);
        assert_eq!(saved.stage, "saved");
        assert_eq!(saved.options.as_ref().unwrap().title, request.title);
        assert_eq!(manager.get_job(id).as_ref(), Some(&saved));
        assert_eq!(manager.start_import(request.clone()).unwrap(), saved);
        let changed = ImportClipRequest { title: "Different".into(), ..request };
        assert!(matches!(manager.start_import(changed), Err(ImportError::Conflict(_))));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn uv_bin_resolution_follows_priority_order() {
        let tmp_uv = std::env::temp_dir().join(format!(
            "study-host-uv-test-{}",
            std::process::id()
        ));
        fs::write(&tmp_uv, "#!/bin/sh\n").unwrap();

        assert_eq!(
            resolve_uv_bin_with(Some("  /custom/uv  ".into()), Some(&tmp_uv)),
            PathBuf::from("/custom/uv")
        );
        assert_eq!(resolve_uv_bin_with(Some("   ".into()), Some(&tmp_uv)), tmp_uv);
        assert_eq!(resolve_uv_bin_with(None, Some(&tmp_uv)), tmp_uv);
        assert_eq!(
            resolve_uv_bin_with(None, Some(Path::new("/nonexistent/path/to/uv-binary"))),
            PathBuf::from("uv")
        );

        let _ = fs::remove_file(&tmp_uv);
    }

    #[test]
    fn default_and_override_worker_commands_have_exact_arguments() {
        let req = validate_import_request(valid_import_req()).unwrap();
        let clips_dir = Path::new("/tmp/clips");

        let default_cfg = ImportConfig::default();
        let probe_cmd = build_probe_command(&default_cfg, &req.url);
        let probe_args: Vec<String> = probe_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            probe_args,
            vec![
                "run",
                "--with",
                "yt-dlp==2026.12.12",
                "python3",
                "./scripts/ingest_worker.py",
                "probe",
                "--url",
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            ]
        );

        let import_cmd = build_import_command(&default_cfg, &req, clips_dir);
        let import_args: Vec<String> = import_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            import_args,
            vec![
                "run",
                "--with",
                "yt-dlp==2026.12.12",
                "--with",
                "imageio-ffmpeg",
                "--with",
                "faster-whisper",
                "--with",
                "numpy",
                "python3",
                "./scripts/ingest_worker.py",
                "import",
                "--url",
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                "--start",
                "30",
                "--end",
                "90",
                "--clip-id",
                "yt-dqw4w9wgxcq-0030-0130",
                "--title",
                "Sample Podcast Segment",
                "--clips-dir",
                "/tmp/clips",
                "--kind",
                "podcast",
            ]
        );

        let override_cfg = ImportConfig::from_worker_settings(
            PathBuf::from("./ignored.py"),
            Some(PathBuf::from("/tmp/mock-worker")),
        );
        let custom_probe = build_probe_command(&override_cfg, &req.url);
        assert_eq!(custom_probe.get_program(), "/tmp/mock-worker");
        let custom_probe_args: Vec<String> = custom_probe
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            custom_probe_args,
            vec![
                "probe",
                "--url",
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            ]
        );
    }

    #[test]
    fn derive_clip_id_handles_youtu_be_shorts_and_special_chars() {
        assert_eq!(
            derive_clip_id("https://youtu.be/AbC_123-xyz?t=10", 65.0, 125.0).as_str(),
            "yt-abc-123-xyz-0105-0205"
        );
        assert_eq!(
            derive_clip_id("https://www.youtube.com/shorts/HelloWorld9", 0.0, 30.0).as_str(),
            "yt-helloworld9-0000-0030"
        );
        let fallback = derive_clip_id("https://www.youtube.com/watch?v=___", 0.0, 30.0);
        assert!(fallback.as_str().starts_with("yt-"));
        assert!(fallback.as_str().ends_with("-0000-0030"));
    }
}
