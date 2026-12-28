//! Core domain models and validated value types for `study-core`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    InvalidClipId(String),
    InvalidSegmentId(u32),
    InvalidRange { start_id: u32, end_id: u32 },
    InvalidParameter(String),
    NotFound(String),
    AlreadyExists(String),
    Conflict(String),
    PartialDeletion { deleted: Vec<ClipId>, reason: String },
    Io(String),
    Parse(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidClipId(v) => {
                write!(f, "invalid clip id '{v}': must match [a-z0-9-]+ without leading/trailing hyphen")
            }
            Self::InvalidSegmentId(id) => write!(f, "segment {id} not found"),
            Self::InvalidRange { start_id, end_id } => {
                write!(f, "invalid segment range {start_id}..={end_id}")
            }
            Self::InvalidParameter(msg) => write!(f, "invalid parameter: {msg}"),
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::AlreadyExists(msg) => write!(f, "already exists: {msg}"),
            Self::Conflict(msg) => write!(f, "conflict: {msg}"),
            Self::PartialDeletion { reason, .. } => write!(f, "{reason}"),
            Self::Io(msg) => write!(f, "i/o error: {msg}"),
            Self::Parse(msg) => write!(f, "parse error: {msg}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<std::io::Error> for CoreError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// Validated URL-safe and filesystem-safe clip slug matching `[a-z0-9-]+`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClipId(String);

impl ClipId {
    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        let valid = !raw.is_empty()
            && raw.len() <= 96
            && !raw.starts_with('-')
            && !raw.ends_with('-')
            && raw
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if valid {
            Ok(Self(raw.to_string()))
        } else {
            Err(CoreError::InvalidClipId(raw.to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ClipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ClipId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for ClipId {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<&str> for ClipId {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl TryFrom<String> for ClipId {
    type Error = CoreError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl Serialize for ClipId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ClipId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StudyStage {
    #[serde(alias = "select_clip")]
    SelectClip,
    #[serde(alias = "blind_dictation")]
    BlindDictation,
    #[serde(alias = "deep_understanding")]
    DeepUnderstanding,
    #[serde(alias = "extreme_recitation")]
    ExtremeRecitation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpoilerState {
    /// Complete blank — never weak blur.
    Hidden,
    /// Ephemeral 4-step hold-to-peek ladder (1..=4).
    EphemeralHint(u8),
    /// Explicitly unlocked (Stage 3 or user soft-gate override).
    Revealed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopWindow {
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    #[serde(default)]
    pub revision: u32,
    pub id: u32,
    pub original_start_ms: u32,
    pub original_end_ms: u32,
    #[serde(default)]
    pub padded_start_ms: u32,
    #[serde(default)]
    pub padded_end_ms: u32,
    pub text: String,
}

/// Computes padded loop bounds clamped to neighbor midpoints so audio never bleeds across segments.
pub fn compute_loop_window(
    segments: &[Segment],
    idx: usize,
    clip_duration_ms: u32,
    pad_start_ms: u32,
    pad_end_ms: u32,
) -> Option<LoopWindow> {
    let cur = segments.get(idx)?;
    let mid_prev = if idx > 0 {
        let prev_end = segments[idx - 1].original_end_ms;
        prev_end.saturating_add(cur.original_start_ms) / 2
    } else {
        0
    };
    let mid_next = if idx + 1 < segments.len() {
        let next_start = segments[idx + 1].original_start_ms;
        cur.original_end_ms.saturating_add(next_start) / 2
    } else {
        clip_duration_ms.max(cur.original_end_ms)
    };

    let start_ms = cur
        .original_start_ms
        .saturating_sub(pad_start_ms)
        .max(mid_prev)
        .min(cur.original_start_ms);
    let end_ms = cur
        .original_end_ms
        .saturating_add(pad_end_ms)
        .min(mid_next)
        .max(cur.original_end_ms);

    Some(LoopWindow { start_ms, end_ms })
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ProgressSummary {
    pub total: Option<usize>,
    pub blind_dictation: usize,
    pub deep_understanding: usize,
    pub extreme_recitation: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterInfo {
    pub title: String,
    pub start_sec: u32,
    pub end_sec: u32,
}

/// Present only for a complete source. A slice has no claim on the full video.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YoutubeSource {
    pub video_id: String,
    pub url: String,
    pub title: String,
    pub channel: String,
    pub duration_sec: u32,
    pub thumbnail: Option<String>,
    pub thumbnail_data: Option<String>,
    #[serde(default)]
    pub chapters: Vec<ChapterInfo>,
    pub has_video: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedWord {
    pub text: String,
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcription {
    pub batch_ms: u32,
    pub completed: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription: Option<Transcription>,
    #[serde(default)]
    pub progress: Option<ProgressSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube: Option<YoutubeSource>,
    pub id: ClipId,
    pub title: String,
    pub source: String,
    pub kind: String,
    pub duration_ms: u32,
    pub segment_count: usize,
    pub blindspot_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentOrigin {
    pub source_id: String,
    pub offset_ms: u32,
}

fn complete() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription: Option<Transcription>,
    #[serde(default)]
    pub origin: Option<SegmentOrigin>,
    #[serde(default = "complete")]
    pub transcript_complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube: Option<YoutubeSource>,
    pub id: ClipId,
    pub title: String,
    pub source: String,
    pub kind: String,
    pub duration_ms: u32,
    #[serde(default)]
    pub proper_nouns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<TimedWord>,
    pub segments: Vec<Segment>,
}

impl ClipDetail {
    pub fn to_meta(&self, blindspot_count: usize) -> ClipMeta {
        ClipMeta {
            transcription: self.transcription.clone(),
            progress: None,
            youtube: self.youtube.clone(),
            id: self.id.clone(),
            title: self.title.clone(),
            source: self.source.clone(),
            kind: self.kind.clone(),
            duration_ms: self.duration_ms,
            segment_count: self.segments.len(),
            blindspot_count,
        }
    }

    pub fn segment_index(&self, seg_id: u32) -> Result<usize, CoreError> {
        self.segments
            .iter()
            .position(|s| s.id == seg_id)
            .ok_or(CoreError::InvalidSegmentId(seg_id))
    }

    pub fn segment(&self, seg_id: u32) -> Result<&Segment, CoreError> {
        let idx = self.segment_index(seg_id)?;
        Ok(&self.segments[idx])
    }

    pub fn loop_window_for_segment(
        &self,
        seg_id: u32,
        pad_start_ms: u32,
        pad_end_ms: u32,
    ) -> Result<LoopWindow, CoreError> {
        let idx = self.segment_index(seg_id)?;
        compute_loop_window(
            &self.segments,
            idx,
            self.duration_ms,
            pad_start_ms,
            pad_end_ms,
        )
        .ok_or(CoreError::InvalidSegmentId(seg_id))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffTier {
    #[serde(alias = "equivalent_note")]
    EquivalentNote,
    #[serde(alias = "inflection_miss")]
    InflectionMiss,
    #[serde(alias = "homophone_or_phonetic")]
    HomophoneOrPhonetic,
    #[serde(alias = "weak_form_omission")]
    WeakFormOmission,
    #[serde(alias = "content_miss")]
    ContentMiss,
    #[serde(alias = "extra_word")]
    ExtraWord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffIssue {
    pub tier: DiffTier,
    /// Zero-based word in the whitespace-split transcript. A normal insertion
    /// goes before this word or at the end if it equals the transcript length.
    pub ref_index: usize,
    /// Number of normalized tokens in that word, e.g. two for "we're".
    /// Zero for an insertion, which occupies a gap rather than a word.
    pub ref_word_parts: usize,
    /// Inside an expanded word, the answer word indices of the previous,
    /// extra and next tokens. Hyphenated tokens can share a word.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_word_extra: Option<[usize; 3]>,
    pub ref_tokens: Vec<String>,
    pub hyp_tokens: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradeReport {
    pub passed: bool,
    pub accuracy: f32,
    pub hard_token_errors: usize,
    pub total_ref_tokens: usize,
    pub issues: Vec<DiffIssue>,
    pub accepted_notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BlindSpotKind {
    #[serde(alias = "weak_form")]
    WeakForm,
    #[serde(alias = "vocabulary")]
    Vocabulary,
    #[serde(alias = "inflection")]
    Inflection,
    #[serde(alias = "homophone")]
    Homophone,
    #[serde(alias = "pragmatic")]
    Pragmatic,
}

impl BlindSpotKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::WeakForm => "WeakForm",
            Self::Vocabulary => "Vocabulary",
            Self::Inflection => "Inflection",
            Self::Homophone => "Homophone",
            Self::Pragmatic => "Pragmatic",
        }
    }

    pub fn slug(&self) -> &'static str {
        match self {
            Self::WeakForm => "weak-form",
            Self::Vocabulary => "vocabulary",
            Self::Inflection => "inflection",
            Self::Homophone => "homophone",
            Self::Pragmatic => "pragmatic",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw.trim() {
            "WeakForm" | "weak_form" | "weak-form" => Ok(Self::WeakForm),
            "Vocabulary" | "vocabulary" => Ok(Self::Vocabulary),
            "Inflection" | "inflection" => Ok(Self::Inflection),
            "Homophone" | "homophone" => Ok(Self::Homophone),
            "Pragmatic" | "pragmatic" => Ok(Self::Pragmatic),
            other => Err(CoreError::Parse(format!("unknown BlindSpotKind: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlindSpot {
    pub id: String,
    pub segment_id: u32,
    pub kind: BlindSpotKind,
    pub phrase: String,
    pub note: String,
}

impl BlindSpot {
    /// Deterministic, URL-safe ID derived from `(segment_id, kind, normalized phrase)`.
    pub fn stable_id(segment_id: u32, kind: BlindSpotKind, phrase: &str) -> String {
        let norm_phrase = phrase.trim().to_ascii_lowercase();
        let key = format!("{segment_id}|{}|{norm_phrase}", kind.slug());
        let hash = fnv1a64(key.as_bytes());
        format!("bs-s{segment_id:02}-{}-{:08x}", kind.slug(), (hash & 0xffff_ffff) as u32)
    }
}

pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecallCues {
    pub segment_id: u32,
    pub l0_full: String,
    pub l1_content_only: String,
    pub l2_keywords: String,
    pub l3_blind: String,
    pub keywords: Vec<String>,
    pub weak_forms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredTip {
    pub code: String,
    pub args: Vec<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachNote {
    pub kind: BlindSpotKind,
    pub phrase: String,
    pub explanation: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachReport {
    pub segment_id: u32,
    pub provider: String,
    pub text: String,
    pub word_count: usize,
    pub estimated_wpm: u32,
    pub weak_forms: Vec<String>,
    pub contractions: Vec<CoachNote>,
    pub chunks: Vec<CoachNote>,
    pub cadence_tips: Vec<String>,
    #[serde(default)]
    pub cadence_items: Vec<StructuredTip>,
    pub notes: Vec<CoachNote>,
    pub byok_configured: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FluencyReport {
    pub pace_ratio: f32,
    pub ref_articulation_ratio: f32,
    pub hyp_articulation_ratio: f32,
    pub extra_stalls: usize,
    pub extra_micro_pauses: usize,
    pub rhythm_dtw: f32,
    pub passed: bool,
    pub flags: Vec<String>,
    #[serde(default)]
    pub structured_flags: Vec<StructuredTip>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_id_rejects_traversal_and_accepts_valid_slugs() {
        assert!(ClipId::parse("demo-news-brief-2").is_ok());
        assert!(ClipId::parse("clip1").is_ok());
        assert!(ClipId::parse("").is_err());
        assert!(ClipId::parse("../etc").is_err());
        assert!(ClipId::parse("a/b").is_err());
        assert!(ClipId::parse("Clip_Upper").is_err());
        assert!(ClipId::parse("-leading").is_err());
        assert!(ClipId::parse("trailing-").is_err());
    }

    #[test]
    fn blindspot_id_is_deterministic_and_url_safe() {
        let a = BlindSpot::stable_id(2, BlindSpotKind::WeakForm, " About ");
        let b = BlindSpot::stable_id(2, BlindSpotKind::WeakForm, "about");
        assert_eq!(a, b);
        assert!(a.bytes().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'-'));
    }

    #[test]
    fn legacy_json_deserializes_with_default_structured_fields() {
        let legacy_coach = r#"{
            "segment_id": 1,
            "provider": "offline-heuristic",
            "text": "Hello world.",
            "word_count": 2,
            "estimated_wpm": 120,
            "weak_forms": [],
            "contractions": [],
            "chunks": [],
            "cadence_tips": ["tip"],
            "notes": [{"kind": "WeakForm", "phrase": "to", "explanation": "reduced"}],
            "byok_configured": false
        }"#;
        let report: CoachReport = serde_json::from_str(legacy_coach).expect("legacy coach json");
        assert!(report.cadence_items.is_empty());
        assert_eq!(report.notes[0].code, "");
        assert!(report.notes[0].args.is_empty());

        let legacy_fluency = r#"{
            "pace_ratio": 1.0,
            "ref_articulation_ratio": 0.9,
            "hyp_articulation_ratio": 0.9,
            "extra_stalls": 0,
            "extra_micro_pauses": 0,
            "rhythm_dtw": 0.1,
            "passed": true,
            "flags": []
        }"#;
        let fluency: FluencyReport =
            serde_json::from_str(legacy_fluency).expect("legacy fluency json");
        assert!(fluency.structured_flags.is_empty());
    }
}
