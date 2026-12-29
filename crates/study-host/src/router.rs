//! Thin HTTP boundary router: validates paths, query params, headers, and payloads,
//! then delegates all domain logic directly to `study-core`.

use crate::importer::{ImportClipRequest, ImportConfig, ImportError, ImportManager};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use study_core::audio::{
    analyze_fluency_with_rates, extract_waveform_peaks, render_loop_wav,
};
use study_core::cues::{build_recall_cues, count_words, hint_for_level, OfflineHeuristicCoach};
use study_core::diff::grade_dictation;
use study_core::model::{BlindSpot, BlindSpotKind, ClipDetail, ClipId, ClipMeta, CoreError, GradeReport, LoopWindow};
use study_core::store::{ClipStore, TrashItem};
use study_core::notes::{NoteDraft, ReviewStatus, StudyNote};

pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

pub struct AppContext {
    pub store: ClipStore,
    pub ui_dir: PathBuf,
    pub coach: OfflineHeuristicCoach,
    pub(crate) online: crate::coach::Coach,
    pub importer: ImportManager,
}

impl AppContext {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(data_dir: PathBuf, ui_dir: PathBuf) -> Self {
        Self::with_import_config(data_dir, ui_dir, ImportConfig::default())
    }

    pub fn with_import_config(
        data_dir: PathBuf,
        ui_dir: PathBuf,
        import_config: ImportConfig,
    ) -> Self {
        let config_path = data_dir
            .parent()
            .map(|p| p.join("config.toml"))
            .unwrap_or_else(|| PathBuf::from("data/config.toml"));
        let store = ClipStore::new(data_dir);
        let importer = ImportManager::new(store.clone(), import_config);
        Self {
            online: crate::coach::Coach::new(store.clips_root()),
            store,
            ui_dir,
            coach: OfflineHeuristicCoach::from_optional_config(config_path),
            importer,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
    Options,
    Other(String),
}

impl HttpMethod {
    pub fn parse(raw: &str) -> Self {
        match raw.to_ascii_uppercase().as_str() {
            "GET" => Self::Get,
            "POST" => Self::Post,
            "PUT" => Self::Put,
            "DELETE" => Self::Delete,
            "OPTIONS" => Self::Options,
            other => Self::Other(other.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    StaticAsset(String),
    Health,
    ListClips,
    Storage,
    CleanStorage,
    ListTrash,
    EmptyTrash,
    SetTrashed { id: ClipId, trashed: bool },
    GetClip {
        id: ClipId,
        context_id: Option<u32>,
    },
    SegmentAudio {
        id: ClipId,
        seg_id: u32,
        speed: f32,
        pad_start_ms: u32,
        pad_end_ms: u32,
    },
    PassageAudio {
        id: ClipId,
        seg_id: u32,
        window: LoopWindow,
        speed: f32,
    },
    SegmentWaveform {
        id: ClipId,
        seg_id: u32,
        bars: usize,
        pad_start_ms: u32,
        pad_end_ms: u32,
    },
    SegmentHint {
        id: ClipId,
        seg_id: u32,
        level: u8,
    },
    Transcribe { id: ClipId },
    RememberPractice { id: ClipId },
    SetProgress { id: ClipId },
    GradeSegment {
        id: ClipId,
        seg_id: u32,
    },
    SegmentCues {
        id: ClipId,
        seg_id: u32,
    },
    CoachSettings,
    Ask { id: ClipId, seg_id: u32 },
    SegmentCoach {
        id: ClipId,
        seg_id: u32,
    },
    ListNotes,
    CreateNote {
        id: ClipId,
        seg_id: u32,
    },
    UpdateNote(String),
    DeleteNote(String),
    NoteAudio(String),
    ListBlindSpots {
        id: ClipId,
    },
    CreateBlindSpot {
        id: ClipId,
    },
    DeleteBlindSpot {
        id: ClipId,
        bs_id: String,
    },
    SegmentFluency {
        id: ClipId,
        seg_id: u32,
    },
    SliceClip {
        id: ClipId,
    },
    ImportProbe,
    ImportClip,
    GetImportJob {
        job_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn json<T: Serialize>(status: u16, value: &T) -> Self {
        match serde_json::to_vec(value) {
            Ok(body) => Self {
                status,
                content_type: "application/json; charset=utf-8",
                body,
            },
            Err(e) => Self::error(500, format!("serialization failed: {e}")),
        }
    }

    pub fn error(status: u16, message: impl Into<String>) -> Self {
        #[derive(Serialize)]
        struct ErrBody {
            error: String,
        }
        let body = serde_json::to_vec(&ErrBody {
            error: message.into(),
        })
        .unwrap_or_else(|_| b"{\"error\":\"internal error\"}".to_vec());
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body,
        }
    }

    pub fn from_core_error(err: CoreError) -> Self {
        let status = match err {
            CoreError::InvalidClipId(_)
            | CoreError::InvalidParameter(_)
            | CoreError::InvalidRange { .. } => 400,
            CoreError::NotFound(_) | CoreError::InvalidSegmentId(_) => 404,
            CoreError::AlreadyExists(_) | CoreError::Conflict(_) => 409,
            CoreError::PartialDeletion { deleted, reason } => {
                return Self::json(500, &serde_json::json!({ "error": reason, "deleted": deleted }));
            }
            CoreError::Parse(_) | CoreError::Io(_) => 500,
        };
        Self::error(status, err.to_string())
    }

    pub fn from_import_error(err: ImportError) -> Self {
        let status = match err {
            ImportError::BadRequest(_) => 400,
            ImportError::Conflict(_) => 409,
            ImportError::Busy(_) => 429,
            ImportError::WorkerFailed(_) => 502,
            ImportError::Timeout(_) => 504,
        };
        Self::json(status, &serde_json::json!({ "error": err.to_string(), "error_code": err.code() }))
    }
}

fn parse_query(raw_query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if raw_query.is_empty() {
        return map;
    }
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(k.to_string(), v.to_string());
    }
    map
}

fn parse_u32_bounded(
    q: &HashMap<String, String>,
    key: &str,
    default: u32,
    max: u32,
) -> Result<u32, HttpResponse> {
    match q.get(key) {
        None => Ok(default),
        Some(raw) => {
            let v: u32 = raw
                .parse()
                .map_err(|_| HttpResponse::error(400, format!("invalid integer query param '{key}'")))?;
            if v > max {
                return Err(HttpResponse::error(
                    400,
                    format!("query param '{key}' must be <= {max}"),
                ));
            }
            Ok(v)
        }
    }
}

fn parse_speed_param(q: &HashMap<String, String>) -> Result<f32, HttpResponse> {
    match q.get("speed") {
        None => Ok(1.0),
        Some(raw) => {
            let v: f32 = raw
                .parse()
                .map_err(|_| HttpResponse::error(400, "invalid 'speed' query param"))?;
            if !v.is_finite() || !(0.7..=1.3).contains(&v) {
                return Err(HttpResponse::error(
                    400,
                    "query param 'speed' must be within 0.7..=1.3",
                ));
            }
            Ok(v)
        }
    }
}

fn parse_u8_range(
    q: &HashMap<String, String>,
    key: &str,
    default: u8,
    min: u8,
    max: u8,
) -> Result<u8, HttpResponse> {
    match q.get(key) {
        None => Ok(default),
        Some(raw) => {
            let v: u8 = raw
                .parse()
                .map_err(|_| HttpResponse::error(400, format!("invalid integer query param '{key}'")))?;
            if !(min..=max).contains(&v) {
                return Err(HttpResponse::error(
                    400,
                    format!("query param '{key}' must be within {min}..={max}"),
                ));
            }
            Ok(v)
        }
    }
}

fn parse_usize_range(
    q: &HashMap<String, String>,
    key: &str,
    default: usize,
    min: usize,
    max: usize,
) -> Result<usize, HttpResponse> {
    match q.get(key) {
        None => Ok(default),
        Some(raw) => {
            let v: usize = raw
                .parse()
                .map_err(|_| HttpResponse::error(400, format!("invalid integer query param '{key}'")))?;
            if !(min..=max).contains(&v) {
                return Err(HttpResponse::error(
                    400,
                    format!("query param '{key}' must be within {min}..={max}"),
                ));
            }
            Ok(v)
        }
    }
}

fn parse_clip_id(raw: &str) -> Result<ClipId, HttpResponse> {
    ClipId::parse(raw).map_err(HttpResponse::from_core_error)
}

fn parse_seg_id(raw: &str) -> Result<u32, HttpResponse> {
    raw.parse::<u32>()
        .map_err(|_| HttpResponse::error(400, format!("invalid segment id '{raw}'")))
}

fn is_valid_bs_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 96
        && raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_valid_job_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn dictionary_asset_type(path: &str) -> Option<&'static str> {
    match path {
        "assets/dictionary.json" => Some("application/json; charset=utf-8"),
        "assets/dictionary.txt" => Some("text/plain; charset=utf-8"),
        _ => None,
    }
}

fn static_content_type(filename: &str) -> Option<&'static str> {
    if let Some(mime) = dictionary_asset_type(filename) {
        Some(mime)
    } else if filename.ends_with(".html") {
        Some("text/html; charset=utf-8")
    } else if filename.ends_with(".css") {
        Some("text/css; charset=utf-8")
    } else if filename.ends_with(".js") {
        Some("application/javascript; charset=utf-8")
    } else if filename.ends_with(".svg") {
        Some("image/svg+xml")
    } else if filename.ends_with(".png") {
        Some("image/png")
    } else if filename.ends_with(".json") {
        Some("application/json; charset=utf-8")
    } else if filename.ends_with(".ico") {
        Some("image/x-icon")
    } else if filename.ends_with(".woff2") {
        Some("font/woff2")
    } else {
        None
    }
}

fn is_safe_static_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 96
        && !segment.starts_with('.')
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn is_safe_static_path(rel_path: &str) -> bool {
    if rel_path.is_empty()
        || rel_path.starts_with('/')
        || rel_path.ends_with('/')
        || rel_path.contains('\\')
        || rel_path.contains('\0')
        || rel_path.contains("..")
        || rel_path == "api"
        || rel_path.starts_with("api/")
    {
        return false;
    }

    let mut segments = rel_path.split('/');
    let Some(first) = segments.next() else {
        return false;
    };
    let filename = match (segments.next(), segments.next()) {
        (None, _) => first,
        (Some(second), None) if matches!(first, "assets" | "fonts") => second,
        _ => return false,
    };

    is_safe_static_segment(first)
        && is_safe_static_segment(filename)
        && static_content_type(rel_path).is_some()
}

/// Parses and validates an HTTP method + raw URL into a strongly typed `Route`.
pub fn parse_route(method: &HttpMethod, raw_url: &str) -> Result<Route, HttpResponse> {
    let (path, query_str) = raw_url.split_once('?').unwrap_or((raw_url, ""));
    let query = parse_query(query_str);

    if *method == HttpMethod::Get {
        if path == "/" || path == "/index.html" {
            return Ok(Route::StaticAsset("index.html".to_string()));
        }
        if let Some(rel) = path.strip_prefix('/') {
            if is_safe_static_path(rel) {
                return Ok(Route::StaticAsset(rel.to_string()));
            }
        }
    }

    let parts: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();

    match (method, parts.as_slice()) {
        (HttpMethod::Get, ["api", "storage"]) => Ok(Route::Storage),
        (HttpMethod::Delete, ["api", "storage"]) => Ok(Route::CleanStorage),
        (HttpMethod::Get, ["api", "trash"]) => Ok(Route::ListTrash),
        (HttpMethod::Delete, ["api", "trash"]) => Ok(Route::EmptyTrash),
        (HttpMethod::Put | HttpMethod::Delete, ["api", "trash", id]) => Ok(Route::SetTrashed {
            id: parse_clip_id(id)?,
            trashed: *method == HttpMethod::Put,
        }),
        (HttpMethod::Get, ["api", "health"]) => Ok(Route::Health),
        (HttpMethod::Get, ["api", "clips"]) => Ok(Route::ListClips),
        (HttpMethod::Get, ["api", "clips", id]) => Ok(Route::GetClip {
            id: parse_clip_id(id)?,
            context_id: query.get("context_id").map(|raw| parse_seg_id(raw)).transpose()?,
        }),
        (HttpMethod::Get, ["api", "clips", id, "segments", seg_id, "audio.wav"]) => {
            Ok(Route::SegmentAudio {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
                speed: parse_speed_param(&query)?,
                pad_start_ms: parse_u32_bounded(&query, "pad_start_ms", 100, 2000)?,
                pad_end_ms: parse_u32_bounded(&query, "pad_end_ms", 180, 2000)?,
            })
        }
        (HttpMethod::Get, ["api", "clips", id, "segments", seg_id, "passage.wav"]) => {
            Ok(Route::PassageAudio {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
                speed: parse_speed_param(&query)?,
                window: LoopWindow {
                    start_ms: parse_u32_bounded(&query, "start_ms", 0, u32::MAX)?,
                    end_ms: parse_u32_bounded(&query, "end_ms", 0, u32::MAX)?,
                },
            })
        }
        (HttpMethod::Get, ["api", "clips", id, "segments", seg_id, "waveform"]) => {
            Ok(Route::SegmentWaveform {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
                bars: parse_usize_range(&query, "bars", 120, 1, 1024)?,
                pad_start_ms: parse_u32_bounded(&query, "pad_start_ms", 100, 2000)?,
                pad_end_ms: parse_u32_bounded(&query, "pad_end_ms", 180, 2000)?,
            })
        }
        (HttpMethod::Get, ["api", "clips", id, "segments", seg_id, "hint"]) => {
            Ok(Route::SegmentHint {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
                level: parse_u8_range(&query, "level", 1, 1, 4)?,
            })
        }
        (HttpMethod::Post, ["api", "clips", id, "transcription"]) => Ok(Route::Transcribe {
            id: parse_clip_id(id)?,
        }),
        (HttpMethod::Put, ["api", "clips", id, "practice"]) => Ok(Route::RememberPractice {
            id: parse_clip_id(id)?,
        }),
        (HttpMethod::Put, ["api", "clips", id, "progress"]) => Ok(Route::SetProgress {
            id: parse_clip_id(id)?,
        }),
        (HttpMethod::Post, ["api", "clips", id, "segments", seg_id, "grade"]) => {
            Ok(Route::GradeSegment {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
            })
        }
        (HttpMethod::Get, ["api", "clips", id, "segments", seg_id, "cues"]) => {
            Ok(Route::SegmentCues {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
            })
        }
        (HttpMethod::Get | HttpMethod::Put, ["api", "coach"]) => Ok(Route::CoachSettings),
        (HttpMethod::Post, ["api", "clips", id, "segments", seg_id, "ask"]) => Ok(Route::Ask {
            id: parse_clip_id(id)?,
            seg_id: parse_seg_id(seg_id)?,
        }),
        (HttpMethod::Get | HttpMethod::Post, ["api", "clips", id, "segments", seg_id, "coach"]) => {
            Ok(Route::SegmentCoach {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
            })
        }
        (HttpMethod::Get, ["api", "notes"]) => Ok(Route::ListNotes),
        (HttpMethod::Post, ["api", "clips", id, "segments", seg_id, "notes"]) => {
            Ok(Route::CreateNote {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
            })
        }
        (HttpMethod::Post, ["api", "notes", id]) => Ok(Route::UpdateNote((*id).into())),
        (HttpMethod::Delete, ["api", "notes", id]) => Ok(Route::DeleteNote((*id).into())),
        (HttpMethod::Get, ["api", "notes", id, "audio.wav"]) => Ok(Route::NoteAudio((*id).into())),
        (HttpMethod::Get, ["api", "clips", id, "blindspots"]) => Ok(Route::ListBlindSpots {
            id: parse_clip_id(id)?,
        }),
        (HttpMethod::Post, ["api", "clips", id, "blindspots"]) => Ok(Route::CreateBlindSpot {
            id: parse_clip_id(id)?,
        }),
        (HttpMethod::Delete, ["api", "clips", id, "blindspots", bs_id]) => {
            if !is_valid_bs_id(bs_id) {
                return Err(HttpResponse::error(
                    400,
                    format!("invalid blindspot id '{bs_id}'"),
                ));
            }
            Ok(Route::DeleteBlindSpot {
                id: parse_clip_id(id)?,
                bs_id: (*bs_id).to_string(),
            })
        }
        (HttpMethod::Post, ["api", "clips", id, "segments", seg_id, "fluency"]) => {
            Ok(Route::SegmentFluency {
                id: parse_clip_id(id)?,
                seg_id: parse_seg_id(seg_id)?,
            })
        }
        (HttpMethod::Post, ["api", "clips", id, "slice"]) => Ok(Route::SliceClip {
            id: parse_clip_id(id)?,
        }),
        (HttpMethod::Post, ["api", "import", "probe"]) => Ok(Route::ImportProbe),
        (HttpMethod::Post, ["api", "import", "clip"]) => Ok(Route::ImportClip),
        (HttpMethod::Get, ["api", "import", "jobs", job_id]) => {
            if !is_valid_job_id(job_id) {
                return Err(HttpResponse::error(
                    400,
                    format!("invalid job id '{job_id}'"),
                ));
            }
            Ok(Route::GetImportJob {
                job_id: (*job_id).to_string(),
            })
        }
        _ => Err(HttpResponse::error(404, format!("route not found: {path}"))),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyTrashRequest {
    items: Vec<TrashItem>,
}

#[derive(Deserialize)]
struct GradeRequest {
    hypothesis: String,
    #[serde(default)]
    auto_record_blindspots: bool,
}

#[derive(Deserialize)]
struct UpdateNoteRequest {
    comment: Option<String>,
    expected_comment: Option<String>,
    status: Option<ReviewStatus>,
    expected_status: Option<ReviewStatus>,
}

#[derive(Serialize)]
struct NotesResponse {
    library_key: String,
    notes: Vec<StudyNote>,
}

#[derive(Deserialize)]
struct CreateBlindSpotRequest {
    segment_id: u32,
    kind: BlindSpotKind,
    phrase: String,
    #[serde(default)]
    note: String,
    expected_note: Option<String>,
}

#[derive(Deserialize)]
struct SliceRequest {
    new_id: String,
    title: String,
    start_segment_id: u32,
    end_segment_id: u32,
}

#[derive(Deserialize)]
struct ProbeRequest {
    url: String,
}

#[derive(Serialize)]
struct HealthResponse {
    ok: bool,
    version: &'static str,
    core: &'static str,
}

#[derive(Serialize)]
struct ClipsListResponse {
    library_key: String,
    clips: Vec<ClipMeta>,
    unreadable: Vec<ClipId>,
}

#[derive(Serialize)]
struct ClipDetailResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<study_core::context::SentenceContext>,
    progress: Option<study_core::store::ClipProgress>,
    library_key: String,
    clip: ClipDetail,
    waveform_peaks: Vec<f32>,
    blindspots: Vec<BlindSpot>,
}

#[derive(Serialize)]
struct SegmentWaveformResponse {
    peaks: Vec<f32>,
    start_ms: u32,
    end_ms: u32,
    duration_ms: u32,
}

#[derive(Serialize)]
struct HintResponse {
    level: u8,
    hint_text: String,
    word_count: usize,
}

#[derive(Serialize)]
struct GradeResponse {
    report: GradeReport,
    blindspots: Vec<BlindSpot>,
}

#[derive(Serialize)]
struct BlindSpotsMarkdownResponse {
    blindspots: Vec<BlindSpot>,
    markdown: String,
}

#[derive(Serialize)]
struct BlindSpotsListResponse {
    blindspots: Vec<BlindSpot>,
}

#[derive(Serialize)]
struct SliceResponse {
    clip: ClipMeta,
}

pub fn parse_sample_rate_header(raw: Option<&str>) -> Result<u32, HttpResponse> {
    match raw {
        None => Ok(16_000),
        Some(s) => {
            let sr: u32 = s
                .trim()
                .parse()
                .map_err(|_| HttpResponse::error(400, "invalid X-Sample-Rate header"))?;
            if !(8_000..=192_000).contains(&sr) {
                return Err(HttpResponse::error(
                    400,
                    "X-Sample-Rate must be within 8000..=192000",
                ));
            }
            Ok(sr)
        }
    }
}

pub fn decode_f32_le_pcm(body: &[u8]) -> Result<Vec<f32>, HttpResponse> {
    if body.is_empty() {
        return Err(HttpResponse::error(400, "empty PCM body"));
    }
    if body.len() % 4 != 0 {
        return Err(HttpResponse::error(
            400,
            "PCM f32 body length must be a multiple of 4 bytes",
        ));
    }
    let mut samples = Vec::with_capacity(body.len() / 4);
    for chunk in body.chunks_exact(4) {
        let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if !v.is_finite() {
            return Err(HttpResponse::error(
                400,
                "PCM body contains non-finite f32 sample",
            ));
        }
        samples.push(v);
    }
    Ok(samples)
}

pub fn dispatch(
    ctx: &AppContext,
    method: &HttpMethod,
    raw_url: &str,
    body: &[u8],
    x_sample_rate: Option<&str>,
) -> HttpResponse {
    if *method == HttpMethod::Options {
        return HttpResponse {
            status: 204,
            content_type: "text/plain; charset=utf-8",
            body: vec![],
        };
    }

    let route = match parse_route(method, raw_url) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    // A host restart can put another library (including a copy with the same
    // IDs) behind an open page. Reject older pages that cannot identify it.
    if matches!(route,
        Route::SetTrashed { .. } | Route::CreateNote { .. } | Route::UpdateNote(_) | Route::DeleteNote(_)
    ) {
        #[derive(Deserialize)]
        struct LibraryCheck {
            library_key: String,
        }
        let Ok(check) = serde_json::from_slice::<LibraryCheck>(body) else {
            return HttpResponse::error(400, "Invalid library request");
        };
        if check.library_key != ctx.store.library_key() {
            return HttpResponse::error(409, "study library changed");
        }
    }

    match route {
        Route::StaticAsset(rel_path) => {
            let mut path = ctx.ui_dir.clone();
            for segment in rel_path.split('/') {
                path.push(segment);
            }
            let Some(ct) = static_content_type(&rel_path) else {
                return HttpResponse::error(404, "asset not found");
            };
            match fs::read(&path) {
                Ok(bytes) => HttpResponse {
                    status: 200,
                    content_type: ct,
                    body: bytes,
                },
                Err(_) => HttpResponse::error(404, format!("static asset '{rel_path}' not found")),
            }
        }
        Route::Storage => match ctx.importer.storage() {
            Ok(usage) => HttpResponse::json(200, &usage),
            Err(_) => HttpResponse::error(500, "Cannot measure storage"),
        },
        Route::CleanStorage => {
            let Ok(target) = serde_json::from_slice(body) else {
                return HttpResponse::error(400, "Expected a storage category");
            };
            match ctx.importer.clean_storage(target) {
                Ok(()) => HttpResponse::json(200, &serde_json::json!({"cleaned": true})),
                Err(e) => HttpResponse::from_import_error(e),
            }
        }
        Route::ListTrash => match ctx.store.list_trash() {
            Ok(items) => HttpResponse::json(200, &items),
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::EmptyTrash => {
            let req: EmptyTrashRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            match ctx.store.empty_trash(req.items) {
                Ok(deleted) => HttpResponse::json(200, &serde_json::json!({ "deleted": deleted })),
                Err(e) => HttpResponse::from_core_error(e),
            }
        }
        Route::SetTrashed { id, trashed } => match ctx.store.set_trashed(&id, trashed) {
            Ok(()) => HttpResponse::json(200, &serde_json::json!({ "trashed": trashed })),
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::Health => HttpResponse::json(
            200,
            &HealthResponse {
                ok: true,
                version: env!("CARGO_PKG_VERSION"),
                core: "study-core",
            },
        ),
        Route::ListClips => match ctx.store.list_clips() {
            Ok(listing) => HttpResponse::json(200, &ClipsListResponse {
                library_key: ctx.store.library_key(),
                clips: listing.clips,
                unreadable: listing.unreadable,
            }),
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::GetClip { id, context_id } => {
            let clip = match ctx.store.load_clip(&id) {
                Ok(c) => c,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let waveform_peaks = match ctx.store.overview(&id, 240) {
                Ok(a) => a,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let (blindspots, _) = match ctx.store.load_blindspots(&id) {
                Ok(b) => b,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            HttpResponse::json(
                200,
                &ClipDetailResponse {
                    // Compare against the same snapshot the browser will display.
                    context: context_id.and_then(|seg| clip.sentence_context(seg).ok()),
                    progress: ctx.store.progress(&clip).ok(),
                    library_key: ctx.store.library_key(),
                    clip,
                    waveform_peaks,
                    blindspots,
                },
            )
        }
        Route::SegmentAudio {
            id,
            seg_id,
            speed,
            pad_start_ms,
            pad_end_ms,
        } => {
            let audio = match ctx.store.load_segment_audio(&id, seg_id, pad_start_ms, pad_end_ms) {
                Ok(a) => a,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            HttpResponse {
                status: 200,
                content_type: "audio/wav",
                body: render_loop_wav(&audio.samples, speed, audio.sample_rate),
            }
        }
        Route::PassageAudio { id, seg_id, speed, window } => {
            let passage = ctx.store.load_clip(&id).and_then(|clip| clip.sentence_context(seg_id));
            let context = match passage {
                Ok(c) => c,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            if window.start_ms < context.start_ms || window.end_ms > context.end_ms
                || window.start_ms >= window.end_ms
            {
                return HttpResponse::error(400, "invalid sentence audio range");
            }
            let audio = match ctx.store.load_window(&id, window) {
                Ok(a) => a,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            HttpResponse {
                status: 200,
                content_type: "audio/wav",
                body: render_loop_wav(&audio.samples, speed, audio.sample_rate),
            }
        }
        Route::SegmentWaveform {
            id,
            seg_id,
            bars,
            pad_start_ms,
            pad_end_ms,
        } => {
            let clip = match ctx.store.load_clip(&id) {
                Ok(c) => c,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let win = match clip.loop_window_for_segment(seg_id, pad_start_ms, pad_end_ms) {
                Ok(w) => w,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let audio = match ctx.store.load_window(&id, win) {
                Ok(a) => a,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let peaks = extract_waveform_peaks(&audio.samples, bars);
            HttpResponse::json(
                200,
                &SegmentWaveformResponse {
                    peaks,
                    start_ms: win.start_ms,
                    end_ms: win.end_ms,
                    duration_ms: win.end_ms.saturating_sub(win.start_ms),
                },
            )
        }
        Route::SegmentHint { id, seg_id, level } => {
            let clip = match ctx.store.load_clip(&id) {
                Ok(c) => c,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let seg = match clip.segment(seg_id) {
                Ok(s) => s,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            HttpResponse::json(
                200,
                &HintResponse {
                    level,
                    hint_text: hint_for_level(&seg.text, level),
                    word_count: count_words(&seg.text),
                },
            )
        }
        Route::Transcribe { id } => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Request {
                library_key: String,
                priority_ms: Option<u32>,
            }
            let Ok(req) = serde_json::from_slice::<Request>(body) else {
                return HttpResponse::error(400, "Invalid transcription request");
            };
            if req.library_key != ctx.store.library_key() {
                return HttpResponse::error(409, "study library changed");
            }
            match ctx.importer.transcribe(id, req.priority_ms) {
                Ok(job) => HttpResponse::json(202, &job),
                Err(e) => HttpResponse::from_import_error(e),
            }
        }
        Route::RememberPractice { id } => {
            #[derive(Deserialize)]
            struct Request {
                library_key: String,
                key: String,
            }
            let Ok(req) = serde_json::from_slice::<Request>(body) else {
                return HttpResponse::error(400, "Expected a segment key");
            };
            if req.library_key != ctx.store.library_key() {
                return HttpResponse::error(409, "study library changed");
            }
            match ctx.store.remember_practice(&id, &req.key) {
                Ok(()) => HttpResponse::json(200, &true),
                Err(e) => HttpResponse::from_core_error(e),
            }
        }
        Route::SetProgress { id } => {
            #[derive(Deserialize)]
            struct Change {
                library_key: String,
                key: String,
                stage: study_core::model::StudyStage,
                complete: bool,
            }
            let req: Change = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            if req.library_key != ctx.store.library_key() {
                return HttpResponse::error(409, "study library changed");
            }
            match ctx.store.set_complete(&id, &req.key, req.stage, req.complete) {
                Ok(progress) => HttpResponse::json(200, &progress),
                Err(e) => HttpResponse::from_core_error(e),
            }
        }
        Route::GradeSegment { id, seg_id } => {
            let req: GradeRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            let clip = match ctx.store.load_clip(&id) {
                Ok(c) => c,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let seg = match clip.segment(seg_id) {
                Ok(s) => s,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let proper_refs: Vec<&str> = clip.proper_nouns.iter().map(String::as_str).collect();
            let report = grade_dictation(&seg.text, &req.hypothesis, &proper_refs);
            let blindspots = if req.auto_record_blindspots {
                match ctx.store.record_grade_blindspots(&id, seg_id, &report) {
                    Ok(bs) => bs,
                    Err(e) => return HttpResponse::from_core_error(e),
                }
            } else {
                match ctx.store.load_blindspots(&id) {
                    Ok((bs, _)) => bs,
                    Err(e) => return HttpResponse::from_core_error(e),
                }
            };
            HttpResponse::json(200, &GradeResponse { report, blindspots })
        }
        Route::SegmentCues { id, seg_id } => {
            let clip = match ctx.store.load_clip(&id) {
                Ok(c) => c,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let seg = match clip.segment(seg_id) {
                Ok(s) => s,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            HttpResponse::json(200, &build_recall_cues(seg))
        }
        Route::CoachSettings => ctx.online.settings((*method == HttpMethod::Put).then_some(body)),
        Route::Ask { id, seg_id } => crate::coach::respond(ctx, id, seg_id, false, Some(body)),
        Route::SegmentCoach { id, seg_id } => crate::coach::respond(ctx, id, seg_id, *method == HttpMethod::Post, None),
        Route::ListNotes => match ctx.store.list_notes() {
            Ok(notes) => HttpResponse::json(200, &NotesResponse { library_key: ctx.store.library_key(), notes }),
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::CreateNote { id, seg_id } => {
            let req: NoteDraft = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            match ctx.store.save_note(&id, seg_id, req) {
                Ok(note) => HttpResponse::json(201, &note),
                Err(e) => HttpResponse::from_core_error(e),
            }
        }
        Route::UpdateNote(id) => {
            let req: UpdateNoteRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            match ctx.store.update_note_checked(
                &id,
                req.comment.as_deref(),
                req.status,
                req.expected_comment.as_deref(),
                req.expected_status,
            ) {
                Ok(note) => HttpResponse::json(200, &note),
                Err(e) => HttpResponse::from_core_error(e),
            }
        }
        Route::DeleteNote(id) => match ctx.store.delete_note(&id) {
            Ok(()) => HttpResponse::json(200, &serde_json::json!({ "deleted": true })),
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::NoteAudio(id) => match ctx.store.note_audio(&id) {
            Ok(body) => HttpResponse { status: 200, content_type: "audio/wav", body },
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::ListBlindSpots { id } => match ctx.store.load_blindspots(&id) {
            Ok((blindspots, markdown)) => {
                HttpResponse::json(200, &BlindSpotsMarkdownResponse { blindspots, markdown })
            }
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::CreateBlindSpot { id } => {
            let req: CreateBlindSpotRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            match ctx.store.upsert_blindspot(
                &id,
                req.segment_id,
                req.kind,
                &req.phrase,
                &req.note,
                req.expected_note.as_deref(),
            ) {
                Ok(blindspots) => HttpResponse::json(200, &BlindSpotsListResponse { blindspots }),
                Err(e) => HttpResponse::from_core_error(e),
            }
        }
        Route::DeleteBlindSpot { id, bs_id } => match ctx.store.delete_blindspot(&id, &bs_id) {
            Ok(blindspots) => HttpResponse::json(200, &BlindSpotsListResponse { blindspots }),
            Err(e) => HttpResponse::from_core_error(e),
        },
        Route::SegmentFluency { id, seg_id } => {
            let hyp_sr = match parse_sample_rate_header(x_sample_rate) {
                Ok(sr) => sr,
                Err(resp) => return resp,
            };
            let hyp_pcm = match decode_f32_le_pcm(body) {
                Ok(p) => p,
                Err(resp) => return resp,
            };
            let clip = match ctx.store.load_clip(&id) {
                Ok(c) => c,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let seg = match clip.segment(seg_id) {
                Ok(s) => s,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let win = LoopWindow { start_ms: seg.original_start_ms, end_ms: seg.original_end_ms };
            let audio = match ctx.store.load_window(&id, win) {
                Ok(a) => a,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            let report = analyze_fluency_with_rates(&audio.samples, audio.sample_rate, &hyp_pcm, hyp_sr);
            HttpResponse::json(200, &report)
        }
        Route::SliceClip { id } => {
            let req: SliceRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            let new_id = match ClipId::parse(&req.new_id) {
                Ok(cid) => cid,
                Err(e) => return HttpResponse::from_core_error(e),
            };
            match ctx.store.slice_subclip(
                &id,
                &new_id,
                &req.title,
                req.start_segment_id,
                req.end_segment_id,
            ) {
                Ok(clip) => HttpResponse::json(201, &SliceResponse { clip }),
                Err(e) => HttpResponse::from_core_error(e),
            }
        }
        Route::ImportProbe => {
            let req: ProbeRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            match ctx.importer.probe_url(&req.url) {
                Ok(res) => HttpResponse::json(200, &res),
                Err(e) => HttpResponse::from_import_error(e),
            }
        }
        Route::ImportClip => {
            let req: ImportClipRequest = match serde_json::from_slice(body) {
                Ok(r) => r,
                Err(e) => return HttpResponse::error(400, format!("invalid JSON body: {e}")),
            };
            match ctx.importer.start_import(req) {
                Ok(job) => HttpResponse::json(202, &job),
                Err(e) => HttpResponse::from_import_error(e),
            }
        }
        Route::GetImportJob { job_id } => match ctx.importer.get_job(&job_id) {
            Some(job) => HttpResponse::json(200, &job),
            None => HttpResponse::error(404, format!("import job '{job_id}' not found")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::f32::consts::PI;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use study_core::audio::{encode_wav_16bit, WavAudio};
    use study_core::model::{FluencyReport, Segment};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);


    const TREE_WORKER_PY: &str = r##"#!/usr/bin/env python3
import argparse
import json
import os
import subprocess
import sys
import time
import wave

def spawn_sleeper():
    subprocess.Popen([sys.executable, "-c", "import time; time.sleep(10)"], stdin=subprocess.DEVNULL)

parser = argparse.ArgumentParser()
sub = parser.add_subparsers(dest="cmd", required=True)
p_probe = sub.add_parser("probe")
p_probe.add_argument("--url", required=True)
p_imp = sub.add_parser("import")
p_imp.add_argument("--url", required=True)
p_imp.add_argument("--start", type=float, required=True)
p_imp.add_argument("--end", type=float, required=True)
p_imp.add_argument("--clip-id", required=True)
p_imp.add_argument("--title", required=True)
p_imp.add_argument("--clips-dir", required=True)
p_imp.add_argument("--kind", required=True)
args = parser.parse_args()

if args.cmd == "probe":
    if "hangtree" in args.url:
        spawn_sleeper()
        time.sleep(10)
        sys.exit(0)
    spawn_sleeper()
    print(json.dumps({
        "video_id": "dQw4w9WgXcQ",
        "title": "Demo Interview",
        "channel": "Demo Channel",
        "duration_sec": 420,
        "default_start_sec": 30,
        "default_end_sec": 120,
        "suggested_clip_id": "yt-demo-0030-0200",
        "chapters": [{"title": "Intro", "start_sec": 0, "end_sec": 45}]
    }))
    sys.exit(0)

if args.clip_id.startswith("hangtree"):
    spawn_sleeper()
    time.sleep(10)
    sys.exit(0)
spawn_sleeper()
clip_dir = os.path.join(args.clips_dir, args.clip_id)
os.makedirs(clip_dir, exist_ok=True)
with wave.open(os.path.join(clip_dir, "audio.wav"), "wb") as wf:
    wf.setnchannels(1)
    wf.setsampwidth(2)
    wf.setframerate(16000)
    wf.writeframes(b"\x00\x00" * 16000)
detail = {
    "id": args.clip_id,
    "title": args.title,
    "source": args.url,
    "kind": args.kind,
    "duration_ms": 1000,
    "proper_nouns": [],
    "segments": [{
        "id": 1,
        "original_start_ms": 0,
        "original_end_ms": 900,
        "padded_start_ms": 0,
        "padded_end_ms": 1000,
        "text": "Hello world."
    }]
}
with open(os.path.join(clip_dir, "segments.json"), "w", encoding="utf-8") as f:
    json.dump(detail, f)
with open(os.path.join(clip_dir, "blindspots.md"), "w", encoding="utf-8") as f:
    f.write("# Blind Spots — " + args.title + "\n")
print(json.dumps({
    "id": args.clip_id,
    "title": args.title,
    "source": args.url,
    "kind": args.kind,
    "duration_ms": 1000,
    "segment_count": 1,
    "blindspot_count": 0
}))
"##;

    fn setup_fixture(tag: &str) -> (PathBuf, AppContext) {
        let base = std::env::temp_dir().join(format!(
            "study-host-test-{}-{}-{}",
            tag,
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&base);
        let data_dir = base.join("data/clips");
        let ui_dir = base.join("ui");
        fs::create_dir_all(data_dir.join("sample-clip")).unwrap();
        fs::create_dir_all(&ui_dir).unwrap();

        fs::write(ui_dir.join("index.html"), "<!doctype html><h1>OK</h1>").unwrap();
        fs::write(ui_dir.join("style.css"), "body{}").unwrap();
        fs::write(ui_dir.join("app.js"), "console.log('ok');").unwrap();

        let sr = 16_000u32;
        let samples: Vec<f32> = (0..sr * 5)
            .map(|i| (2.0 * PI * 240.0 * (i as f32) / (sr as f32)).sin() * 0.5)
            .collect();
        fs::write(
            data_dir.join("sample-clip/audio.wav"),
            encode_wav_16bit(&samples, sr),
        )
        .unwrap();

        let detail = ClipDetail {
            transcription: None,
            origin: None,
            transcript_complete: true,
            youtube: None,
            words: vec![],
            id: ClipId::parse("sample-clip").unwrap(),
            title: "Sample Clip".into(),
            source: "Test Feed".into(),
            kind: "interview".into(),
            duration_ms: 5000,
            proper_nouns: vec!["Robin".into()],
            segments: vec![
                Segment {
                    revision: 0,
                    id: 1,
                    original_start_ms: 0,
                    original_end_ms: 1500,
                    padded_start_ms: 0,
                    padded_end_ms: 1680,
                    text: "for having me.".into(),
                },
                Segment {
                    revision: 0,
                    id: 2,
                    original_start_ms: 2000,
                    original_end_ms: 4200,
                    padded_start_ms: 1900,
                    padded_end_ms: 4380,
                    text: "There's something so demoralizing about that attitude.".into(),
                },
            ],
        };
        fs::write(
            data_dir.join("sample-clip/segments.json"),
            serde_json::to_string_pretty(&detail).unwrap(),
        )
        .unwrap();
        fs::write(
            data_dir.join("sample-clip/blindspots.md"),
            "# Blind Spots — Sample Clip\n",
        )
        .unwrap();

        let ctx = AppContext::new(data_dir, ui_dir);
        (base, ctx)
    }

    fn library_write(ctx: &AppContext, method: HttpMethod, url: &str, mut body: serde_json::Value) -> HttpResponse {
        body["library_key"] = ctx.store.library_key().into();
        dispatch(ctx, &method, url, &serde_json::to_vec(&body).unwrap(), None)
    }

    fn sample_trash_confirmation(ctx: &AppContext) -> Vec<u8> {
        let list = dispatch(ctx, &HttpMethod::Get, "/api/trash", &[], None);
        assert_eq!(list.status, 200);
        let items: Vec<serde_json::Value> = serde_json::from_slice(&list.body).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "sample-clip");
        assert_eq!(items[0]["library_key"], ctx.store.library_key());
        assert!(items[0]["token"].is_string());
        serde_json::to_vec(&serde_json::json!({
            "items": [{"id": items[0]["id"], "token": items[0]["token"]}]
        })).unwrap()
    }

    #[test]
    fn damaged_trash_marker_blocks_emptying_but_not_restoring_other_clips() {
        let (base, ctx) = setup_fixture("damaged-marker");
        let marker = ctx.store.clips_root().join("broken/.mora-trashed-v1");
        fs::create_dir_all(&marker).unwrap();
        fs::write(marker.join("token-0123456789abcdef"), b"").unwrap();
        fs::write(marker.join("extra"), b"keep").unwrap();

        let url = "/api/trash/sample-clip";
        assert_eq!(library_write(&ctx, HttpMethod::Put, url, json!({})).status, 200);
        let body = sample_trash_confirmation(&ctx);
        assert_eq!(dispatch(&ctx, &HttpMethod::Delete, "/api/trash", &body, None).status, 400);
        assert_eq!(library_write(&ctx, HttpMethod::Delete, url, json!({})).status, 200);
        assert_eq!(dispatch(&ctx, &HttpMethod::Get, "/api/clips/sample-clip", &[], None).status, 200);
        assert_eq!(fs::read(marker.join("extra")).unwrap(), b"keep");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn progress_rejects_marks_and_undo_from_another_library_with_the_same_clip() {
        let (base_a, a) = setup_fixture("progress-a");
        let (base_b, b) = setup_fixture("progress-b");
        let detail = |ctx: &AppContext| {
            let response = dispatch(ctx, &HttpMethod::Get, "/api/clips/sample-clip", &[], None);
            serde_json::from_slice::<serde_json::Value>(&response.body).unwrap()
        };
        let old = detail(&a);
        let current = detail(&b);
        assert_eq!(old["progress"]["keys"], current["progress"]["keys"]);
        assert_ne!(old["library_key"], current["library_key"]);

        for (method, path, mut request) in [
            (HttpMethod::Put, "/api/clips/sample-clip/practice",
                serde_json::json!({"key": old["progress"]["keys"][0]})),
            (HttpMethod::Post, "/api/clips/sample-clip/transcription",
                serde_json::json!({"priority_ms": 100})),
        ] {
            let send = |body: &serde_json::Value| {
                dispatch(&b, &method, path, &serde_json::to_vec(body).unwrap(), None).status
            };
            assert_eq!(send(&request), 400);
            request["library_key"] = old["library_key"].clone();
            assert_eq!(send(&request), 409);
        }

        let put = |request: &serde_json::Value| {
            let body = serde_json::to_vec(request).unwrap();
            dispatch(&b, &HttpMethod::Put, "/api/clips/sample-clip/progress", &body, None).status
        };
        let path = b.store.clips_root().join(".mora-progress-v1.json");
        let mut request = serde_json::json!({
            "key": old["progress"]["keys"][0], "stage": "BlindDictation", "complete": true
        });
        request["library_key"] = old["library_key"].clone();
        assert_eq!(put(&request), 409);
        request.as_object_mut().unwrap().remove("library_key");
        assert_eq!(put(&request), 400);
        assert!(!path.exists());

        request["library_key"] = current["library_key"].clone();
        assert_eq!(put(&request), 200);
        let before = fs::read(&path).unwrap();
        request["library_key"] = old["library_key"].clone();
        request["complete"] = false.into();
        assert_eq!(put(&request), 409);
        assert_eq!(fs::read(&path).unwrap(), before);
        request["complete"] = true.into();
        request["key"] = old["progress"]["keys"][1].clone();
        assert_eq!(put(&request), 409);
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_dir_all(base_a).unwrap();
        fs::remove_dir_all(base_b).unwrap();
    }

    #[test]
    fn stale_page_cannot_move_clips_or_change_notes_in_a_different_library() {
        let (base, ctx) = setup_fixture("stale-writes");
        let trash = "/api/trash/sample-clip";
        let create = "/api/clips/sample-clip/segments/2/notes";
        let draft = json!({"selected_text":"so demoralizing"});
        let created = library_write(&ctx, HttpMethod::Post, create, draft);
        assert_eq!(created.status, 201);
        let note: serde_json::Value = serde_json::from_slice(&created.body).unwrap();
        let url = format!("/api/notes/{}", note["id"].as_str().unwrap());
        let stale = br#"{"library_key":"old","selected_text":"so demoralizing","comment":"other"}"#;
        // Pages opened before the upgrade omit the library key altogether.
        let reject = |method, path: &str, legacy: &[u8]| {
            assert_eq!(dispatch(&ctx, &method, path, legacy, None).status, 400, "{path}");
            assert_eq!(dispatch(&ctx, &method, path, stale, None).status, 409, "{path}");
        };
        reject(HttpMethod::Post, create, br#"{"selected_text":"so demoralizing"}"#);
        reject(HttpMethod::Post, &url, br#"{"comment":"other"}"#);
        reject(HttpMethod::Delete, &url, &[]);
        reject(HttpMethod::Put, trash, &[]);
        assert!(ctx.store.list_trash().unwrap().is_empty());
        assert_eq!(library_write(&ctx, HttpMethod::Put, trash, json!({})).status, 200);
        reject(HttpMethod::Delete, trash, &[]);
        assert_eq!(ctx.store.list_trash().unwrap().len(), 1);
        assert_eq!(serde_json::to_value(ctx.store.list_notes().unwrap()).unwrap(), serde_json::json!([note]));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn trash_confirmation_does_not_follow_a_library_to_another_directory() {
        let (base, ctx) = setup_fixture("moved-trash");
        let url = "/api/trash/sample-clip";
        assert_eq!(library_write(&ctx, HttpMethod::Put, url, json!({})).status, 200);
        let body = sample_trash_confirmation(&ctx);
        let moved = base.join("moved");
        fs::rename(ctx.store.clips_root(), &moved).unwrap();
        let other = AppContext::new(moved.clone(), ctx.ui_dir.clone());
        assert_eq!(dispatch(&other, &HttpMethod::Delete, "/api/trash", &body, None).status, 409);
        assert!(moved.join("sample-clip/audio.wav").is_file());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn trash_survives_restart_without_rewriting_study_files() {
        let (base, ctx) = setup_fixture("trash");
        let root = ctx.store.clips_root().to_owned();
        let clip = root.join("sample-clip");
        let snapshot = || ["audio.wav", "segments.json", "blindspots.md"]
            .map(|name| fs::read(clip.join(name)).unwrap());
        let before = snapshot();
        let url = "/api/trash/sample-clip";
        let request = |ctx, method, url: &str| library_write(ctx, method, url, json!({}));
        assert_eq!(request(&ctx, HttpMethod::Put, "/api/trash/..").status, 400);
        assert_eq!(request(&ctx, HttpMethod::Put, "/api/trash/missing").status, 404);
        for _ in 0..2 {
            assert_eq!(request(&ctx, HttpMethod::Put, url).status, 200);
        }
        let restarted = AppContext::new(root, ctx.ui_dir.clone());
        let get = |url| dispatch(&restarted, &HttpMethod::Get, url, &[], None);
        let list = || serde_json::from_slice::<serde_json::Value>(&get("/api/clips").body).unwrap();
        assert_eq!(list()["clips"], serde_json::json!([]));
        assert_eq!(get("/api/clips/sample-clip").status, 404);
        let trash: serde_json::Value = serde_json::from_slice(&get("/api/trash").body).unwrap();
        assert_eq!(trash[0]["id"], "sample-clip");
        assert_eq!(trash[0]["bytes"], before.iter().map(Vec::len).sum::<usize>());
        assert_eq!(snapshot(), before);
        let descriptor = clip.join("segments.json");
        fs::write(&descriptor, b"{").unwrap();
        assert_ne!(request(&restarted, HttpMethod::Delete, url).status, 200);
        assert_eq!(list()["clips"], serde_json::json!([]));
        assert_eq!(get("/api/trash").status, 200);
        assert!(clip.join(".mora-trashed-v1").is_dir());
        fs::write(descriptor, &before[1]).unwrap();
        let audio = clip.join("audio.wav");
        fs::write(&audio, &before[0][..100]).unwrap();
        assert_ne!(request(&restarted, HttpMethod::Delete, url).status, 200);
        assert!(clip.join(".mora-trashed-v1").is_dir());
        // Valid RIFF envelope, but the detail and audio readers require PCM.
        let mut invalid = before[0].clone();
        invalid[20..22].copy_from_slice(&0u16.to_le_bytes());
        fs::write(&audio, invalid).unwrap();
        assert_ne!(request(&restarted, HttpMethod::Delete, url).status, 200);
        assert!(clip.join(".mora-trashed-v1").is_dir());
        assert_eq!(get("/api/clips/sample-clip").status, 404);
        // The second sentence occupies 2000..4200 ms at 16 kHz.
        let start = 2000 * 16;
        let end = 4200 * 16;
        for frames in [0, 1, start, start + 1, end - 1, before[0].len() as u32 / 2] {
            let mut invalid = before[0].clone();
            invalid[40..44].copy_from_slice(&(frames * 2).to_le_bytes());
            fs::write(&audio, invalid).unwrap();
            assert_ne!(request(&restarted, HttpMethod::Delete, url).status, 200);
            assert!(clip.join(".mora-trashed-v1").is_dir());
        }
        // Streamed WAVs can have unknown lengths, but must end on a frame.
        let mut streamed = before[0].clone();
        streamed[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        streamed[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        for size in [47, streamed.len() - 1] {
            fs::write(&audio, &streamed[..size]).unwrap();
            assert_ne!(request(&restarted, HttpMethod::Delete, url).status, 200);
            assert!(clip.join(".mora-trashed-v1").is_dir());
        }
        // Trailing silence is optional. Saving a note needs the full sentence.
        fs::write(&audio, &streamed[..44 + end as usize * 2]).unwrap();
        assert_eq!(request(&restarted, HttpMethod::Delete, url).status, 200);
        let notes = "/api/clips/sample-clip/segments/2/notes";
        let body = json!({"selected_text":"so demoralizing"});
        assert_eq!(library_write(&restarted, HttpMethod::Post, notes, body).status, 201);
        assert_eq!(request(&restarted, HttpMethod::Put, url).status, 200);
        fs::write(audio, &before[0]).unwrap();
        for _ in 0..2 {
            assert_eq!(request(&restarted, HttpMethod::Delete, url).status, 200);
        }
        assert_eq!(get("/api/trash").body, b"[]");
        assert_eq!(get("/api/clips/sample-clip").status, 200);
        assert_eq!(list()["clips"][0]["id"], "sample-clip");
        assert_eq!(snapshot(), before);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn route_parser_validates_boundary_inputs_strictly() {
        // Traversal and invalid slugs must be rejected with 400.
        assert_eq!(
            parse_route(&HttpMethod::Get, "/api/clips/..%2Fetc").unwrap_err().status,
            400
        );
        assert_eq!(
            parse_route(&HttpMethod::Get, "/api/clips/BAD_SLUG").unwrap_err().status,
            400
        );
        // Invalid speed / hint level / bars rejected with 400.
        assert_eq!(
            parse_route(
                &HttpMethod::Get,
                "/api/clips/sample-clip/segments/1/audio.wav?speed=2.5"
            )
            .unwrap_err()
            .status,
            400
        );
        assert_eq!(
            parse_route(
                &HttpMethod::Get,
                "/api/clips/sample-clip/segments/1/hint?level=5"
            )
            .unwrap_err()
            .status,
            400
        );
        assert_eq!(
            parse_route(
                &HttpMethod::Get,
                "/api/clips/sample-clip/segments/1/waveform?bars=0"
            )
            .unwrap_err()
            .status,
            400
        );
        assert_eq!(
            parse_route(&HttpMethod::Get, "/api/clips/sample-clip/segments/abc/cues")
                .unwrap_err()
                .status,
            400
        );
        // Valid static assets & audio query parse cleanly.
        assert_eq!(
            parse_route(&HttpMethod::Get, "/").unwrap(),
            Route::StaticAsset("index.html".into())
        );
        assert_eq!(
            parse_route(&HttpMethod::Get, "/style.css").unwrap(),
            Route::StaticAsset("style.css".into())
        );
        let audio = parse_route(
            &HttpMethod::Get,
            "/api/clips/sample-clip/segments/2/audio.wav?speed=0.85&pad_start_ms=80&pad_end_ms=150",
        )
        .unwrap();
        assert!(matches!(
            audio,
            Route::SegmentAudio {
                seg_id: 2,
                pad_start_ms: 80,
                pad_end_ms: 150,
                ..
            }
        ));
    }

    #[test]
    fn incomplete_clips_do_not_block_the_library() {
        let (base, ctx) = setup_fixture("incomplete");
        let root = ctx.store.clips_root();
        let list = || {
            let response = dispatch(&ctx, &HttpMethod::Get, "/api/clips", &[], None);
            assert_eq!(response.status, 200);
            serde_json::from_slice::<serde_json::Value>(&response.body).unwrap()
        };
        let before = list();
        let broken = root.join("partial/segments.json");
        fs::create_dir(root.join("partial")).unwrap();
        fs::write(&broken, r#"{"segments":["#).unwrap();
        let during = list();
        assert_eq!(during["clips"], before["clips"]);
        assert_eq!(during["unreadable"], serde_json::json!(["partial"]));
        assert_eq!(fs::read_to_string(&broken).unwrap(), r#"{"segments":["#);

        let notes = root.join("sample-clip/blindspots.md");
        let original = fs::read(&notes).unwrap();
        fs::write(&notes, [0xff]).unwrap();
        assert_eq!(list()["unreadable"], serde_json::json!(["partial", "sample-clip"]));
        fs::write(notes, original).unwrap();
        fs::remove_file(broken).unwrap();
        assert_eq!(list(), before);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn full_http_dispatch_contract_works_end_to_end() {
        let (base, ctx) = setup_fixture("e2e");

        // 1. Static files + health
        let idx = dispatch(&ctx, &HttpMethod::Get, "/", &[], None);
        assert_eq!(idx.status, 200);
        assert_eq!(idx.content_type, "text/html; charset=utf-8");

        let health = dispatch(&ctx, &HttpMethod::Get, "/api/health", &[], None);
        assert_eq!(health.status, 200);
        let hv: serde_json::Value = serde_json::from_slice(&health.body).unwrap();
        assert_eq!(hv["ok"], true);
        assert_eq!(hv["core"], "study-core");

        // 2. List & get clip
        let clips = dispatch(&ctx, &HttpMethod::Get, "/api/clips", &[], None);
        assert_eq!(clips.status, 200);
        let cv: serde_json::Value = serde_json::from_slice(&clips.body).unwrap();
        assert_eq!(cv["clips"].as_array().unwrap().len(), 1);
        let key = ctx.store.library_key();
        assert_eq!(cv["library_key"], key);
        assert_eq!(key, ClipStore::new(ctx.store.clips_root()).library_key());
        assert_ne!(key, ClipStore::new(base.join("elsewhere")).library_key());

        let detail = dispatch(&ctx, &HttpMethod::Get, "/api/clips/sample-clip", &[], None);
        assert_eq!(detail.status, 200);
        let dv: serde_json::Value = serde_json::from_slice(&detail.body).unwrap();
        assert_eq!(dv["library_key"], key);
        assert_eq!(dv["waveform_peaks"].as_array().unwrap().len(), 240);

        // 3. Segment WAV at 1.0x and 0.8x WSOLA
        let wav_resp = dispatch(
            &ctx,
            &HttpMethod::Get,
            "/api/clips/sample-clip/segments/2/audio.wav?speed=0.8",
            &[],
            None,
        );
        assert_eq!(wav_resp.status, 200);
        assert_eq!(wav_resp.content_type, "audio/wav");
        let decoded = WavAudio::from_bytes(&wav_resp.body).unwrap();
        assert!(decoded.duration_ms() > 2600);

        // 4. Waveform, Hint, Cues, Coach
        let wf = dispatch(
            &ctx,
            &HttpMethod::Get,
            "/api/clips/sample-clip/segments/2/waveform?bars=120",
            &[],
            None,
        );
        assert_eq!(wf.status, 200);
        let wfv: serde_json::Value = serde_json::from_slice(&wf.body).unwrap();
        assert_eq!(wfv["peaks"].as_array().unwrap().len(), 120);

        let hint = dispatch(
            &ctx,
            &HttpMethod::Get,
            "/api/clips/sample-clip/segments/2/hint?level=2",
            &[],
            None,
        );
        assert_eq!(hint.status, 200);
        let htv: serde_json::Value = serde_json::from_slice(&hint.body).unwrap();
        assert_eq!(htv["level"], 2);
        assert_eq!(htv["word_count"], 7);

        let cues = dispatch(
            &ctx,
            &HttpMethod::Get,
            "/api/clips/sample-clip/segments/2/cues",
            &[],
            None,
        );
        assert_eq!(cues.status, 200);

        let coach = dispatch(
            &ctx,
            &HttpMethod::Get,
            "/api/clips/sample-clip/segments/2/coach",
            &[],
            None,
        );
        assert_eq!(coach.status, 200);
        let data: serde_json::Value = serde_json::from_slice(&coach.body).unwrap();
        assert_eq!(data["context"]["start_ms"], 2000);
        assert_eq!(data["context"]["end_ms"], 4200);
        let passage = |query| dispatch(&ctx, &HttpMethod::Get,
            &format!("/api/clips/sample-clip/segments/2/passage.wav?{query}"), &[], None);
        let clip = passage("start_ms=2300&end_ms=2600");
        assert_eq!(clip.status, 200);
        assert_eq!(WavAudio::from_bytes(&clip.body).unwrap().duration_ms(), 300);
        for invalid in ["", "start_ms=0&end_ms=2100", "start_ms=2000&end_ms=4201", "start_ms=3000&end_ms=2500"] {
            assert_eq!(passage(invalid).status, 400);
        }

        // 5. Grade with auto_record_blindspots + manual blindspot + delete
        let grade_body = br#"{"hypothesis":"there's something so about attitude","auto_record_blindspots":true}"#;
        let grade = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/clips/sample-clip/segments/2/grade",
            grade_body,
            None,
        );
        assert_eq!(grade.status, 200);
        let gv: serde_json::Value = serde_json::from_slice(&grade.body).unwrap();
        assert_eq!(gv["report"]["passed"], false);
        assert_eq!(gv["blindspots"].as_array().unwrap().len(), 2);

        let bs_create = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/clips/sample-clip/blindspots",
            br#"{"segment_id":1,"kind":"Pragmatic","phrase":"for having me","note":"polite opener"}"#,
            None,
        );
        assert_eq!(bs_create.status, 200);
        let bsv: serde_json::Value = serde_json::from_slice(&bs_create.body).unwrap();
        assert_eq!(bsv["blindspots"].as_array().unwrap().len(), 3);

        let first_id = bsv["blindspots"][0]["id"].as_str().unwrap();
        let bs_del = dispatch(
            &ctx,
            &HttpMethod::Delete,
            &format!("/api/clips/sample-clip/blindspots/{first_id}"),
            &[],
            None,
        );
        assert_eq!(bs_del.status, 200);
        let bdv: serde_json::Value = serde_json::from_slice(&bs_del.body).unwrap();
        assert_eq!(bdv["blindspots"].as_array().unwrap().len(), 2);

        // 6. Fluency with raw little-endian f32 PCM at 16kHz
        let mut pcm_bytes = Vec::new();
        for i in 0..(16_000 * 22 / 10) {
            let s = (2.0 * PI * 240.0 * (i as f32) / 16_000.0).sin() * 0.5;
            pcm_bytes.extend_from_slice(&s.to_le_bytes());
        }
        let fluency = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/clips/sample-clip/segments/2/fluency",
            &pcm_bytes,
            Some("16000"),
        );
        assert_eq!(fluency.status, 200);
        let rep: FluencyReport = serde_json::from_slice(&fluency.body).unwrap();
        assert!(rep.passed, "matching tone fluency should pass: {:?}", rep.flags);

        // 7. Slice subclip
        let slice = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/clips/sample-clip/slice",
            br#"{"new_id":"sub-one","title":"Sub One","start_segment_id":2,"end_segment_id":2}"#,
            None,
        );
        assert_eq!(slice.status, 201);
        let sv: serde_json::Value = serde_json::from_slice(&slice.body).unwrap();
        assert_eq!(sv["clip"]["id"], "sub-one");

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    fn write_executable_script(path: &std::path::Path, content: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path, content).unwrap();
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }

    #[cfg(unix)]
    fn prepare_test_worker(base: &Path, worker_py: &str) -> PathBuf {
        let worker_path = base.join("mock_worker.py");
        write_executable_script(&worker_path, worker_py);
        worker_path
    }

    #[cfg(windows)]
    fn prepare_test_worker(_base: &Path, _worker_py: &str) -> PathBuf {
        windows_test_worker_exe()
    }

    #[cfg(windows)]
    fn resolve_rustc_for_tests() -> PathBuf {
        if let Some(raw) = std::env::var_os("RUSTC") {
            let path = PathBuf::from(raw);
            if !path.as_os_str().is_empty() {
                return path;
            }
        }
        if let Some(cargo) = option_env!("CARGO") {
            let cargo = PathBuf::from(cargo);
            if let Some(dir) = cargo.parent() {
                for name in ["rustc.exe", "rustc"] {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
        if let Some(cargo_home) = std::env::var_os("CARGO_HOME") {
            let candidate = PathBuf::from(cargo_home).join("bin").join("rustc.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
        PathBuf::from("rustc")
    }

    #[cfg(windows)]
    fn windows_test_worker_exe() -> PathBuf {
        use std::sync::OnceLock;

        static WORKER_EXE: OnceLock<PathBuf> = OnceLock::new();
        WORKER_EXE
            .get_or_init(|| {
                let dir = std::env::temp_dir().join(format!(
                    "study-host-windows-test-worker-{}",
                    std::process::id()
                ));
                fs::create_dir_all(&dir).unwrap();
                let src = dir.join("mock_worker.rs");
                let exe = dir.join("mock_worker.exe");
                fs::write(&src, include_str!("../tests/fixtures/windows_worker.rs")).unwrap();
                let rustc = resolve_rustc_for_tests();
                let output = std::process::Command::new(&rustc)
                    .arg("--edition=2021")
                    .arg("-C")
                    .arg("debuginfo=0")
                    .arg("-o")
                    .arg(&exe)
                    .arg(&src)
                    .output()
                    .unwrap_or_else(|e| panic!("failed to run {:?}: {e}", rustc));
                assert!(
                    output.status.success(),
                    "failed to compile Windows test worker: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                exe
            })
            .clone()
    }

    fn setup_import_fixture(tag: &str, worker_py: &str) -> (PathBuf, AppContext) {
        setup_import_fixture_with_timeouts(
            tag,
            worker_py,
            std::time::Duration::from_secs(10),
            std::time::Duration::from_secs(10),
        )
    }

    fn setup_import_fixture_with_timeouts(
        tag: &str,
        worker_py: &str,
        probe_timeout: std::time::Duration,
        import_timeout: std::time::Duration,
    ) -> (PathBuf, AppContext) {
        let (base, base_ctx) = setup_fixture(tag);
        let worker_path = prepare_test_worker(&base, worker_py);
        let import_cfg = ImportConfig {
            worker_script: PathBuf::from("./scripts/ingest_worker.py"),
            worker_cmd: Some(worker_path),
            desktop_data: None,
            desktop_scratch: None,
            probe_timeout,
            import_timeout,
        };
        let ctx = AppContext::with_import_config(
            base_ctx.store.clips_root().to_path_buf(),
            base_ctx.ui_dir,
            import_cfg,
        );
        (base, ctx)
    }

    fn poll_job_until_terminal(ctx: &AppContext, job_id: &str) -> serde_json::Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let resp = dispatch(
                ctx,
                &HttpMethod::Get,
                &format!("/api/import/jobs/{job_id}"),
                &[],
                None,
            );
            assert_eq!(resp.status, 200);
            let val: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
            if val["status"] != "running" {
                return val;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for job {job_id}: {val}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn notes_api_survives_removing_the_clip_and_restarting() {
        let (base, ctx) = setup_fixture("study-notes");
        let create = "/api/clips/sample-clip/segments/2/notes";
        let post = |body| library_write(&ctx, HttpMethod::Post, create, body);
        assert_eq!(post(json!({})).status, 400);
        let res = post(json!({"selected_text":"so demoralizing","translation":"真让人泄气"}));
        assert_eq!(res.status, 201);
        let note: serde_json::Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(note["translation"], "真让人泄气");
        assert_eq!(note["status"], "pending");
        let url = format!("/api/notes/{}", note["id"].as_str().unwrap());
        let audio_url = format!("{url}/audio.wav");
        let move_clip = |method| library_write(&ctx, method, "/api/trash/sample-clip", json!({}));
        let empty = |body: &[u8]| dispatch(&ctx, &HttpMethod::Delete, "/api/trash", body, None);
        assert_eq!(move_clip(HttpMethod::Put).status, 200);
        let stale = sample_trash_confirmation(&ctx);
        assert_eq!(move_clip(HttpMethod::Delete).status, 200);
        assert_eq!(empty(&stale).status, 409);
        assert_eq!(move_clip(HttpMethod::Put).status, 200);
        assert_eq!(empty(b"").status, 400);
        assert_eq!(empty(br#"{"items":[{"id":"sample-clip"}]}"#).status, 400);
        assert_eq!(empty(br#"{"items":[]}"#).status, 409);
        assert_eq!(empty(&stale).status, 409);
        let current = sample_trash_confirmation(&ctx);
        let result = empty(&current);
        assert_eq!(result.status, 200);
        assert_eq!(result.body, br#"{"deleted":["sample-clip"]}"#);
        assert!(!base.join("data/clips/sample-clip").exists());
        assert_eq!(empty(&current).status, 409);
        drop(ctx);

        let ctx = AppContext::new(base.join("data/clips"), base.join("ui"));
        let get = |url| dispatch(&ctx, &HttpMethod::Get, url, &[], None);
        let update = |body| library_write(&ctx, HttpMethod::Post, &url, body);
        let delete = |url| library_write(&ctx, HttpMethod::Delete, url, json!({}));
        let library: serde_json::Value = serde_json::from_slice(&get("/api/clips").body).unwrap();
        assert_eq!(library["clips"], serde_json::json!([]));
        assert_eq!(get("/api/notes/../audio.wav").status, 400);
        assert_eq!(delete("/api/notes/..%2Fsample-clip").status, 400);
        assert_eq!(update(json!({"comment":"x","status":"unknown"})).status, 400);
        let list: serde_json::Value = serde_json::from_slice(&get("/api/notes").body).unwrap();
        assert_eq!(list["notes"][0], note);
        let audio = get(&audio_url);
        assert_eq!((audio.status, audio.content_type), (200, "audio/wav"));
        assert!(audio.body.starts_with(b"RIFF"));
        assert_eq!(update(json!({})).status, 400);
        assert_eq!(update(json!({"comment":"stress"})).status, 200);
        let edited = update(json!({"status":"reviewing"}));
        assert_eq!(edited.status, 200);
        let mut expected = note;
        expected["status"] = "reviewing".into();
        expected["comment"] = "stress".into();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&edited.body).unwrap(), expected);
        assert_eq!(get(&audio_url).body, audio.body);
        assert_eq!(delete(&url).status, 200);
        assert_eq!(get(&audio_url).status, 404);
        assert_eq!(delete(&url).status, 404);
        let list: serde_json::Value = serde_json::from_slice(&get("/api/notes").body).unwrap();
        assert_eq!(list["notes"], serde_json::json!([]));
        assert_eq!(list["library_key"], ctx.store.library_key());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn import_routes_parse_and_validate_job_ids() {
        assert_eq!(
            parse_route(&HttpMethod::Post, "/api/import/probe").unwrap(),
            Route::ImportProbe
        );
        assert_eq!(
            parse_route(&HttpMethod::Post, "/api/import/clip").unwrap(),
            Route::ImportClip
        );
        assert_eq!(
            parse_route(&HttpMethod::Get, "/api/import/jobs/imp-42").unwrap(),
            Route::GetImportJob {
                job_id: "imp-42".into()
            }
        );
        assert_eq!(
            parse_route(&HttpMethod::Get, "/api/import/jobs/BAD_JOB")
                .unwrap_err()
                .status,
            400
        );
        let oversized = format!("/api/import/jobs/{}", "a".repeat(65));
        assert_eq!(
            parse_route(&HttpMethod::Get, &oversized)
                .unwrap_err()
                .status,
            400
        );
    }

    #[test]
    fn import_probe_and_async_clip_flow_works_end_to_end() {
        let mock_worker = r##"#!/usr/bin/env python3
import argparse
import json
import os
import sys
import wave

parser = argparse.ArgumentParser()
sub = parser.add_subparsers(dest="cmd", required=True)

p_probe = sub.add_parser("probe")
p_probe.add_argument("--url", required=True)

p_imp = sub.add_parser("import")
p_imp.add_argument("--url", required=True)
p_imp.add_argument("--start", type=float, required=True)
p_imp.add_argument("--end", type=float, required=True)
p_imp.add_argument("--clip-id", required=True)
p_imp.add_argument("--title", required=True)
p_imp.add_argument("--clips-dir", required=True)
p_imp.add_argument("--kind", required=True)

args = parser.parse_args()

if args.cmd == "probe":
    print(json.dumps({
        "video_id": "dQw4w9WgXcQ",
        "title": "Demo Interview",
        "channel": "Demo Channel",
        "duration_sec": 420,
        "default_start_sec": 30,
        "default_end_sec": 120,
        "suggested_clip_id": "yt-demo-0030-0200",
        "chapters": [
            {"title": "Intro", "start_sec": 0, "end_sec": 45},
            {"title": "Main Topic", "start_sec": 45, "end_sec": 210}
        ]
    }))
    sys.exit(0)

if args.cmd == "import":
    print('PROGRESS:{"stage":"downloading","progress_pct":30}', file=sys.stderr, flush=True)
    print('PROGRESS:{"stage":"transcribing","progress_pct":75}', file=sys.stderr, flush=True)

    clip_dir = os.path.join(args.clips_dir, args.clip_id)
    os.makedirs(clip_dir, exist_ok=True)

    with wave.open(os.path.join(clip_dir, "audio.wav"), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(16000)
        wf.writeframes(b"\x00\x00" * 16000 * 2)

    detail = {
        "id": args.clip_id,
        "title": args.title,
        "source": args.url,
        "kind": args.kind,
        "duration_ms": 2000,
        "proper_nouns": [],
        "segments": [
            {
                "id": 1,
                "original_start_ms": 0,
                "original_end_ms": 900,
                "padded_start_ms": 0,
                "padded_end_ms": 1000,
                "text": "Welcome back to the show."
            },
            {
                "id": 2,
                "original_start_ms": 1000,
                "original_end_ms": 1900,
                "padded_start_ms": 950,
                "padded_end_ms": 2000,
                "text": "Today we look at real English speech."
            }
        ]
    }
    with open(os.path.join(clip_dir, "segments.json"), "w", encoding="utf-8") as f:
        json.dump(detail, f)
    with open(os.path.join(clip_dir, "blindspots.md"), "w", encoding="utf-8") as f:
        f.write(f"# Blind Spots — {args.title}\n")

    print(json.dumps({
        "id": args.clip_id,
        "title": args.title,
        "source": args.url,
        "kind": args.kind,
        "duration_ms": 2000,
        "segment_count": 2,
        "blindspot_count": 0
    }))
    sys.exit(0)
"##;

        let (base, ctx) = setup_import_fixture("import-e2e", mock_worker);

        // 1. Probe returns chapters and suggested_clip_id
        let probe = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/probe",
            br#"{"url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ"}"#,
            None,
        );
        assert_eq!(probe.status, 200);
        let pv: serde_json::Value = serde_json::from_slice(&probe.body).unwrap();
        assert_eq!(pv["video_id"], "dQw4w9WgXcQ");
        assert_eq!(pv["suggested_clip_id"], "yt-demo-0030-0200");
        assert_eq!(pv["chapters"].as_array().unwrap().len(), 2);
        assert_eq!(pv["chapters"][1]["title"], "Main Topic");

        // 2. Start async import -> 202 Accepted
        let start = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ","start_sec":30,"end_sec":120,"title":"Demo Interview Clip","clip_id":"yt-demo-0030-0200","kind":"interview"}"#,
            None,
        );
        assert_eq!(start.status, 202);
        let sv: serde_json::Value = serde_json::from_slice(&start.body).unwrap();
        assert_eq!(sv["status"], "running");
        assert_eq!(sv["clip_id"], "yt-demo-0030-0200");
        let job_id = sv["job_id"].as_str().unwrap().to_string();

        // 3. Poll until done
        let done = poll_job_until_terminal(&ctx, &job_id);
        assert_eq!(done["status"], "done", "job failed unexpectedly: {done}");
        assert_eq!(done["stage"], "ready");
        assert_eq!(done["progress_pct"], 100);
        assert_eq!(done["clip"]["id"], "yt-demo-0030-0200");
        assert_eq!(done["clip"]["segment_count"], 2);
        assert!(done["error"].is_null());

        // 4. GET /api/clips lists the newly imported clip
        let clips = dispatch(&ctx, &HttpMethod::Get, "/api/clips", &[], None);
        assert_eq!(clips.status, 200);
        let cv: serde_json::Value = serde_json::from_slice(&clips.body).unwrap();
        let ids: Vec<&str> = cv["clips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"sample-clip"));
        assert!(ids.contains(&"yt-demo-0030-0200"));

        let fetched = dispatch(
            &ctx,
            &HttpMethod::Get,
            "/api/clips/yt-demo-0030-0200",
            &[],
            None,
        );
        assert_eq!(fetched.status, 200);

        // 5. Re-importing same clip_id returns 409 Conflict
        let dup = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ","start_sec":30,"end_sec":120,"title":"Duplicate","clip_id":"yt-demo-0030-0200"}"#,
            None,
        );
        assert_eq!(dup.status, 409);

        // 6. Unknown job returns 404
        let missing = dispatch(&ctx, &HttpMethod::Get, "/api/import/jobs/imp-9999", &[], None);
        assert_eq!(missing.status, 404);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn desktop_probe_uses_desktop_data_and_keeps_error_when_log_unwritable() {
        let (base, ctx) = setup_fixture("desktop-probe-log");
        let root = base.join("data");
        let worker = prepare_test_worker(&base, "#!/usr/bin/env python3\nimport sys\nsys.exit('video unavailable')");
        let ctx = AppContext::with_import_config(
            ctx.store.clips_root().to_path_buf(),
            ctx.ui_dir,
            ImportConfig {
                worker_cmd: Some(worker),
                desktop_data: Some(root.clone()),
                ..ImportConfig::default()
            },
        );
        let probe = || dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/probe",
            br#"{"url":"https://youtu.be/failprobe"}"#,
            None,
        );
        let failure = probe();
        assert_eq!(failure.status, 502);
        assert!(!ctx.store.clips_root().join("import-errors.log").exists());
        let log = root.join("import-errors.log");
        assert!(log.is_file());
        fs::remove_file(&log).unwrap();
        fs::create_dir(&log).unwrap();
        assert_eq!(probe(), failure);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn import_failure_records_only_stage_and_reason_with_http_status() {
        let (base, ctx) = setup_import_fixture("import-log", r#"#!/usr/bin/env python3
import os, sys
assert os.environ["MORA_IMPORT_TEMP"].startswith(sys.argv[sys.argv.index("--clips-dir") + 1])
print('PROGRESS:{"stage":"downloading","progress_pct":23}', file=sys.stderr)
sys.exit("ERROR: Media download failed: HTTP Error 403: Forbidden https://secret /home/user --token=secret")
"#);
        let start = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://youtu.be/secret-video","title":"Secret Title"}"#,
            None,
        );
        assert_eq!(start.status, 202);
        let snapshot: serde_json::Value = serde_json::from_slice(&start.body).unwrap();
        assert!(snapshot.get("error_code").is_none());
        let job = poll_job_until_terminal(&ctx, snapshot["job_id"].as_str().unwrap());
        assert_eq!(job["error_code"], "forbidden", "{job}");
        assert_eq!(job["stage"], "failed");
        let log = fs::read(ctx.store.clips_root().join("import-errors.log")).unwrap();
        let mut record: serde_json::Value = serde_json::from_slice(&log).unwrap();
        assert!(record.as_object_mut().unwrap().remove("unix_seconds").unwrap().is_u64());
        assert_eq!(record, serde_json::json!({
            "stage": "downloading", "reason": "forbidden", "http_status": 403
        }));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn import_enforces_concurrency_cap_streams_progress_and_reports_errors() {
        let mock_worker = r#"#!/usr/bin/env python3
import argparse
import json
import os
import sys
import time
import wave

parser = argparse.ArgumentParser()
sub = parser.add_subparsers(dest="cmd", required=True)

p_probe = sub.add_parser("probe")
p_probe.add_argument("--url", required=True)

p_imp = sub.add_parser("import")
p_imp.add_argument("--url", required=True)
p_imp.add_argument("--start", type=float, required=True)
p_imp.add_argument("--end", type=float, required=True)
p_imp.add_argument("--clip-id", required=True)
p_imp.add_argument("--title", required=True)
p_imp.add_argument("--clips-dir", required=True)
p_imp.add_argument("--kind", required=True)

args = parser.parse_args()

if args.cmd == "probe":
    if "failprobe" in args.url:
        print("yt-dlp stderr: video unavailable", file=sys.stderr, flush=True)
        sys.exit(1)
    if "hangprobe" in args.url:
        time.sleep(5)
        sys.exit(0)

if args.cmd == "import":
    if args.clip_id == "will-fail":
        print("whisper worker boom on bad stream", file=sys.stderr, flush=True)
        sys.exit(2)

    gate_dir = os.path.dirname(args.clips_dir)
    started_flag = os.path.join(gate_dir, "started.flag")
    release_flag = os.path.join(gate_dir, "release.flag")

    # Native diagnostics may use the system encoding before the UTF-8 protocol resumes.
    sys.stderr.buffer.write(b"warning: \xff\n")
    print('PROGRESS:{"stage":"transcribing","progress_pct":55}', file=sys.stderr, flush=True)
    with open(started_flag, "w", encoding="utf-8") as f:
        f.write("ok")

    deadline = time.time() + 5.0
    while not os.path.exists(release_flag) and time.time() < deadline:
        time.sleep(0.02)

    clip_dir = os.path.join(args.clips_dir, args.clip_id)
    os.makedirs(clip_dir, exist_ok=True)
    with wave.open(os.path.join(clip_dir, "audio.wav"), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(16000)
        wf.writeframes(b"\x00\x00" * 16000)
    detail = {
        "id": args.clip_id,
        "title": args.title,
        "source": args.url,
        "kind": args.kind,
        "duration_ms": 1000,
        "proper_nouns": [],
        "segments": [
            {
                "id": 1,
                "original_start_ms": 0,
                "original_end_ms": 900,
                "padded_start_ms": 0,
                "padded_end_ms": 1000,
                "text": "Hello world."
            }
        ]
    }
    with open(os.path.join(clip_dir, "segments.json"), "w", encoding="utf-8") as f:
        json.dump(detail, f)
    print(json.dumps({
        "id": args.clip_id,
        "title": args.title,
        "source": args.url,
        "kind": args.kind,
        "duration_ms": 1000,
        "segment_count": 1,
        "blindspot_count": 0
    }))
"#;

        let (base, ctx) = setup_import_fixture("import-concurrency", mock_worker);

        // Probe error -> 502 with sanitized stderr line; bad URL -> 400; slow probe -> 504
        let bad_url = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/probe",
            br#"{"url":"http://evil.com/watch?v=1"}"#,
            None,
        );
        assert_eq!(bad_url.status, 400);

        let probe_err = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/probe",
            br#"{"url":"https://www.youtube.com/watch?v=failprobe"}"#,
            None,
        );
        assert_eq!(probe_err.status, 502);
        let pev: serde_json::Value = serde_json::from_slice(&probe_err.body).unwrap();
        assert!(pev["error"].as_str().unwrap().contains("video unavailable"));
        assert_eq!(pev["error_code"], "unavailable");
        let log = ctx.store.clips_root().join("import-errors.log");
        let probe_record: serde_json::Value = serde_json::from_slice(&fs::read(&log).unwrap()).unwrap();
        assert_eq!(probe_record["stage"], "probe");
        assert_eq!(probe_record["reason"], "unavailable");
        assert!(probe_record["unix_seconds"].as_u64().unwrap() > 0);
        assert_eq!(probe_record.as_object().unwrap().len(), 3);

        let (timeout_base, timeout_ctx) = setup_import_fixture_with_timeouts(
            "import-hangprobe",
            mock_worker,
            std::time::Duration::from_millis(250),
            std::time::Duration::from_secs(10),
        );
        let t0 = std::time::Instant::now();
        let probe_timeout = dispatch(
            &timeout_ctx,
            &HttpMethod::Post,
            "/api/import/probe",
            br#"{"url":"https://www.youtube.com/watch?v=hangprobe"}"#,
            None,
        );
        assert_eq!(probe_timeout.status, 504);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "probe timeout should kill hung worker promptly"
        );
        let _ = fs::remove_dir_all(&timeout_base);

        // Launch active import job gated by started.flag / release.flag
        let started_flag = base.join("data/started.flag");
        let release_flag = base.join("data/release.flag");

        let start = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=abc12345678","start_sec":0,"end_sec":30,"title":"Gated Clip","clip_id":"gated-clip"}"#,
            None,
        );
        assert_eq!(start.status, 202);
        let sv: serde_json::Value = serde_json::from_slice(&start.body).unwrap();
        let job_id = sv["job_id"].as_str().unwrap().to_string();

        // Wait until worker reports progress and writes started.flag
        let wait_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut saw_progress = false;
        while std::time::Instant::now() < wait_deadline {
            if started_flag.exists() {
                let snap_resp = dispatch(
                    &ctx,
                    &HttpMethod::Get,
                    &format!("/api/import/jobs/{job_id}"),
                    &[],
                    None,
                );
                let snap: serde_json::Value = serde_json::from_slice(&snap_resp.body).unwrap();
                if snap["stage"] == "transcribing" && snap["progress_pct"] == 55 {
                    saw_progress = true;
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(saw_progress, "expected live PROGRESS update while worker was running");

        // While running: duplicate clip_id -> 409; different clip_id -> 429 Busy
        let same_clip = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=abc12345678","start_sec":0,"end_sec":30,"title":"Dup","clip_id":"gated-clip"}"#,
            None,
        );
        assert_eq!(same_clip.status, 409);

        let other_clip = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=xyz98765432","start_sec":0,"end_sec":30,"title":"Other","clip_id":"other-clip"}"#,
            None,
        );
        assert_eq!(other_clip.status, 429);
        let busy: serde_json::Value = serde_json::from_slice(&other_clip.body).unwrap();
        assert_eq!(busy["error_code"], "busy");

        // Release worker and verify clean completion
        fs::write(&release_flag, "go").unwrap();
        let done = poll_job_until_terminal(&ctx, &job_id);
        assert_eq!(done["status"], "done");
        assert_eq!(done["progress_pct"], 100);

        // Failed worker job transitions to error and frees the concurrency slot
        let fail_start = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=abc12345678","start_sec":0,"end_sec":30,"title":"Fail Clip","clip_id":"will-fail"}"#,
            None,
        );
        assert_eq!(fail_start.status, 202);
        let fv: serde_json::Value = serde_json::from_slice(&fail_start.body).unwrap();
        let fail_id = fv["job_id"].as_str().unwrap().to_string();
        let failed = poll_job_until_terminal(&ctx, &fail_id);
        assert_eq!(failed["status"], "error");
        assert_eq!(failed["stage"], "failed");
        assert_eq!(failed["error_code"], "unknown");
        assert!(failed["error"]
            .as_str()
            .unwrap()
            .contains("whisper worker boom"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn probe_timeout_kills_worker_tree_without_leaking_pipes() {
        let (base, ctx) = setup_import_fixture_with_timeouts(
            "import-tree-probe-timeout",
            TREE_WORKER_PY,
            std::time::Duration::from_millis(250),
            std::time::Duration::from_secs(10),
        );

        let started = std::time::Instant::now();
        let resp = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/probe",
            br#"{"url":"https://www.youtube.com/watch?v=hangtree"}"#,
            None,
        );
        assert_eq!(resp.status, 504);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "probe timeout leaked worker descendants or pipe handles: {:?}",
            started.elapsed()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn progress_keeps_long_imports_alive_beyond_the_idle_timeout() {
        let (base, ctx) = setup_import_fixture_with_timeouts(
            "long-import",
            r##"#!/usr/bin/env python3
import sys, time
for _ in range(8):
    print('PROGRESS:{"stage":"transcribing","progress_pct":50}', file=sys.stderr, flush=True)
    time.sleep(0.1)
sys.exit("reached end of recording")
"##,
            std::time::Duration::from_secs(10),
            std::time::Duration::from_millis(500),
        );
        let start = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://youtu.be/-Ab_cd12345?t=90","title":"Full source"}"#,
            None,
        );
        assert_eq!(start.status, 202);
        let job: serde_json::Value = serde_json::from_slice(&start.body).unwrap();
        let done = poll_job_until_terminal(&ctx, job["job_id"].as_str().unwrap());
        assert_eq!(done["error"], "reached end of recording");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn import_timeout_kills_worker_tree_without_leaking_pipes() {
        let (base, ctx) = setup_import_fixture_with_timeouts(
            "import-tree-import-timeout",
            TREE_WORKER_PY,
            std::time::Duration::from_secs(10),
            std::time::Duration::from_millis(250),
        );

        let started = std::time::Instant::now();
        let start = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=hangtree","start_sec":0,"end_sec":30,"title":"Hang Tree","clip_id":"hangtree-clip"}"#,
            None,
        );
        assert_eq!(start.status, 202);
        let sv: serde_json::Value = serde_json::from_slice(&start.body).unwrap();
        let job_id = sv["job_id"].as_str().unwrap().to_string();
        let done = poll_job_until_terminal(&ctx, &job_id);
        assert_eq!(done["status"], "error");
        assert!(done["error"].as_str().unwrap().contains("timed out"));
        assert_eq!(done["error_code"], "timeout");
        let log = fs::read(ctx.store.clips_root().join("import-errors.log")).unwrap();
        let record: serde_json::Value = serde_json::from_slice(&log).unwrap();
        assert_eq!(record["reason"], "timeout");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "import timeout leaked worker descendants or pipe handles: {:?}",
            started.elapsed()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn worker_exit_cleans_up_descendant_processes_and_pipes() {
        let (base, ctx) = setup_import_fixture_with_timeouts(
            "import-tree-exit",
            TREE_WORKER_PY,
            std::time::Duration::from_secs(10),
            std::time::Duration::from_secs(10),
        );

        let started = std::time::Instant::now();
        let probe = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/probe",
            br#"{"url":"https://www.youtube.com/watch?v=spawntree"}"#,
            None,
        );
        assert_eq!(probe.status, 200);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "probe exit leaked descendant pipes: {:?}",
            started.elapsed()
        );

        let import_started = std::time::Instant::now();
        let start = dispatch(
            &ctx,
            &HttpMethod::Post,
            "/api/import/clip",
            br#"{"url":"https://www.youtube.com/watch?v=spawntree","start_sec":0,"end_sec":30,"title":"Spawn Tree","clip_id":"spawntree-clip"}"#,
            None,
        );
        assert_eq!(start.status, 202);
        let sv: serde_json::Value = serde_json::from_slice(&start.body).unwrap();
        let job_id = sv["job_id"].as_str().unwrap().to_string();
        let done = poll_job_until_terminal(&ctx, &job_id);
        assert_eq!(done["status"], "done", "job failed unexpectedly: {done}");
        assert!(
            import_started.elapsed() < std::time::Duration::from_secs(2),
            "import exit leaked descendant pipes: {:?}",
            import_started.elapsed()
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn nested_static_asset_routes_allow_only_safe_assets_and_fonts() {
        assert_eq!(
            parse_route(&HttpMethod::Get, "/assets/favicon-32.png").unwrap(),
            Route::StaticAsset("assets/favicon-32.png".into())
        );
        assert_eq!(
            parse_route(&HttpMethod::Get, "/assets/app-icon-512.svg").unwrap(),
            Route::StaticAsset("assets/app-icon-512.svg".into())
        );
        assert_eq!(
            parse_route(&HttpMethod::Get, "/fonts/geist-latin.woff2").unwrap(),
            Route::StaticAsset("fonts/geist-latin.woff2".into())
        );

        for resource in ["dictionary.json", "dictionary.txt"] {
            let path = format!("assets/{resource}");
            assert_eq!(
                parse_route(&HttpMethod::Get, &format!("/{path}")).unwrap(),
                Route::StaticAsset(path)
            );
        }
        let oversized_path = format!("/assets/{}.png", "a".repeat(93));
        let rejected = [
            "/assets/../index.html",
            "/fonts/..%2Fsecret.woff2",
            "/assets/.hidden.png",
            "/other/foo.png",
            "/assets/sub/deep.png",
            "/api/health.png",
            "/assets/shell.sh",
            "/assets/En-us-running.ogg",
            "/fonts/En-us-run.ogg",
            "/assets/private.txt",
            "/assets/",
            "//assets/favicon-32.png",
            "/assets//favicon-32.png",
            "/.hidden.css",
            "/assets/bad\\name.png",
            "/assets/null\0.png",
            "/api",
            oversized_path.as_str(),
        ];
        for path in rejected {
            assert_eq!(
                parse_route(&HttpMethod::Get, path).unwrap_err().status,
                404,
                "expected 404 for rejected static path {path}"
            );
        }
    }

    #[test]
    fn dispatch_serves_nested_png_and_woff2_assets_and_blocks_traversal() {
        let (base, ctx) = setup_fixture("nested-static");
        let png_bytes = b"\x89PNG\r\n\x1a\nfake-png-payload";
        let woff2_bytes = b"wOF2\x00\x01\x00\x00fake-font-payload";

        fs::create_dir_all(ctx.ui_dir.join("assets")).unwrap();
        fs::create_dir_all(ctx.ui_dir.join("fonts")).unwrap();
        fs::write(ctx.ui_dir.join("assets").join("favicon-32.png"), png_bytes).unwrap();
        fs::write(ctx.ui_dir.join("fonts").join("geist-latin.woff2"), woff2_bytes).unwrap();

        let png_resp = dispatch(&ctx, &HttpMethod::Get, "/assets/favicon-32.png", &[], None);
        assert_eq!(png_resp.status, 200);
        assert_eq!(png_resp.content_type, "image/png");
        assert_eq!(png_resp.body, png_bytes);

        let woff2_resp = dispatch(&ctx, &HttpMethod::Get, "/fonts/geist-latin.woff2", &[], None);
        assert_eq!(woff2_resp.status, 200);
        assert_eq!(woff2_resp.content_type, "font/woff2");
        assert_eq!(woff2_resp.body, woff2_bytes);

        let missing = dispatch(&ctx, &HttpMethod::Get, "/assets/missing.png", &[], None);
        assert_eq!(missing.status, 404);

        let traversal = dispatch(&ctx, &HttpMethod::Get, "/assets/../index.html", &[], None);
        assert_eq!(traversal.status, 404);

        let _ = fs::remove_dir_all(&base);
    }
}
