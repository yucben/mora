//! Per-clip isolated filesystem store rooted at `data/clips/`.
//!
//! Each clip owns its own directory (`segments.json`,
//! `audio.wav`, `blindspots.md`) and commits mutations atomically via temp file + rename.

use crate::audio::{apply_cosine_fade, encode_wav_16bit, WavAudio};
use crate::model::{
    compute_loop_window, BlindSpot, BlindSpotKind, ClipDetail, ClipId, ClipMeta, CoreError,
    DiffTier, GradeReport, LoopWindow, Segment,
};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

mod lesson;
pub use lesson::{Explanation, LessonCache};
mod overview;
mod progress;
pub use progress::ClipProgress;
mod trash;
pub use trash::{TrashItem, TrashedClip};

// Keep the clip directory in place until permanently deleted, reserving the ID.
const TRASH_MARKER: &str = ".mora-trashed-v1";

#[derive(Debug, Clone)]
pub struct ClipStore {
    clips_root: PathBuf,
}

#[derive(Default)]
pub struct ClipListing {
    pub clips: Vec<ClipMeta>,
    pub unreadable: Vec<ClipId>,
}

impl ClipStore {
    pub fn new(clips_root: impl Into<PathBuf>) -> Self {
        Self {
            clips_root: clips_root.into(),
        }
    }

    pub fn clips_root(&self) -> &Path {
        &self.clips_root
    }

    /// Stable local namespace for browser drafts. Keep the directory path off the wire.
    pub fn library_key(&self) -> String {
        // The first import can create a previously missing directory.
        let path = std::path::absolute(&self.clips_root).unwrap_or_else(|_| self.clips_root.clone());
        let key = crate::model::fnv1a64(path.as_os_str().as_encoded_bytes());
        format!("{key:016x}")
    }

    pub fn clip_dir(&self, id: &ClipId) -> PathBuf {
        self.clips_root.join(id.as_str())
    }

    pub fn list_clips(&self) -> Result<ClipListing, CoreError> {
        let mut listing = ClipListing::default();
        if !self.clips_root.try_exists()? {
            return Ok(listing);
        }
        // A damaged progress file must not hide the library.
        let marks = self.read_marks().ok();
        for entry in fs::read_dir(&self.clips_root)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_dir() || path.join(TRASH_MARKER).is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(id) = ClipId::parse(&name) else {
                continue;
            };
            if !path.join("segments.json").is_file() {
                continue;
            }
            // A partial write in one directory must not hide unrelated lessons.
            match self.load_clip(&id).and_then(|detail| {
                let (notes, _) = self.read_blindspots(&id, &detail.title)?;
                let mut meta = detail.to_meta(notes.len());
                meta.progress = marks.as_ref().map(|m| self.progress_for(&detail, m).summary);
                Ok(meta)
            }) {
                Ok(meta) if meta.id == id && path.join("audio.wav").is_file() => {
                    listing.clips.push(meta);
                }
                _ => listing.unreadable.push(id),
            }
        }
        listing.clips.sort_by(|a, b| a.id.cmp(&b.id));
        listing.unreadable.sort();
        Ok(listing)
    }

    /// Match the original, case-sensitive ID. Include Trash in the lookup
    /// without restoring any material or inferring identity from old filenames.
    pub fn youtube_source(&self, video_id: &str) -> Result<Option<ClipMeta>, CoreError> {
        if !self.clips_root.try_exists()? {
            return Ok(None);
        }
        for entry in fs::read_dir(&self.clips_root)? {
            let entry = entry?;
            let Ok(id) = ClipId::parse(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            let Ok(clip) = self.read_clip(&id) else { continue };
            if clip.youtube.as_ref().map(|y| y.video_id.as_str()) != Some(video_id) {
                continue;
            }
            if self.clip_dir(&id).join(TRASH_MARKER).is_dir() {
                return Err(CoreError::AlreadyExists("video in Trash".into()));
            }
            if clip.id != id || clip.segments.is_empty() {
                return Err(CoreError::Parse("incomplete source".into()));
            }
            WavAudio::validate_file(self.audio_path(&id)?, clip.duration_ms)?;
            let (notes, _) = self.read_blindspots(&id, &clip.title)?;
            return Ok(Some(clip.to_meta(notes.len())));
        }
        Ok(None)
    }

    pub fn load_clip(&self, id: &ClipId) -> Result<ClipDetail, CoreError> {
        if self.clip_dir(id).join(TRASH_MARKER).is_dir() {
            return Err(CoreError::NotFound(format!("clip '{id}'")));
        }
        self.read_clip(id)
    }

    /// A resume request will replace the checkpoint, even without a priority jump.
    pub fn load_transcription_source(&self, id: &ClipId) -> Result<ClipDetail, CoreError> {
        let dir = self.clip_dir(id);
        if !trash::directory(self.clips_root())? || !trash::directory(&dir)? {
            return Err(CoreError::NotFound(format!("clip '{id}'")));
        }
        for name in ["segments.json", "audio.wav"] {
            let meta = dir.join(name).symlink_metadata()?;
            if !trash::ordinary(&meta) || !meta.is_file() {
                return Err(CoreError::InvalidParameter("invalid transcription source".into()));
            }
        }
        self.load_clip(id)
    }

    fn read_clip(&self, id: &ClipId) -> Result<ClipDetail, CoreError> {
        let seg_path = self.clip_dir(id).join("segments.json");
        if !seg_path.is_file() {
            return Err(CoreError::NotFound(format!("clip '{}'", id.as_str())));
        }
        let raw = fs::read_to_string(&seg_path)?;
        let mut detail: ClipDetail =
            serde_json::from_str(&raw).map_err(|e| CoreError::Parse(e.to_string()))?;
        if let Some(source) = &mut detail.youtube {
            // An interrupted deletion may leave just the audio and transcript.
            // Never claim a user's unrelated file as a downloaded video.
            source.has_video = source.has_video && self.clip_dir(id).join("video.mp4")
                .symlink_metadata().is_ok_and(|meta| meta.is_file());
        }
        if detail.id == *id && detail.transcription.is_some() {
            self.restore_practiced(&mut detail);
        }
        Ok(detail)
    }

    fn audio_path(&self, id: &ClipId) -> Result<PathBuf, CoreError> {
        let wav_path = self.clip_dir(id).join("audio.wav");
        if !wav_path.is_file() {
            return Err(CoreError::NotFound(format!(
                "audio.wav for clip '{}'",
                id.as_str()
            )));
        }
        Ok(wav_path)
    }

    pub fn load_audio(&self, id: &ClipId) -> Result<WavAudio, CoreError> {
        WavAudio::from_file(self.audio_path(id)?)
    }

    pub fn load_window(&self, id: &ClipId, win: LoopWindow) -> Result<WavAudio, CoreError> {
        WavAudio::from_window(self.audio_path(id)?, win)
    }

    pub fn load_segment_audio(
        &self,
        id: &ClipId,
        seg_id: u32,
        pad_start_ms: u32,
        pad_end_ms: u32,
    ) -> Result<WavAudio, CoreError> {
        let clip = self.load_clip(id)?;
        let idx = clip.segment_index(seg_id)?;
        let (_, audio) = WavAudio::from_selection(self.audio_path(id)?, |duration| {
            compute_loop_window(&clip.segments, idx, duration, pad_start_ms, pad_end_ms)
                .expect("segment index was checked above")
        })?;
        Ok(audio)
    }

    pub fn load_blindspots(&self, id: &ClipId) -> Result<(Vec<BlindSpot>, String), CoreError> {
        let clip = self.load_clip(id)?;
        self.read_blindspots(id, &clip.title)
    }

    fn read_blindspots(
        &self,
        id: &ClipId,
        title: &str,
    ) -> Result<(Vec<BlindSpot>, String), CoreError> {
        let md_path = self.clip_dir(id).join("blindspots.md");
        if !md_path.is_file() {
            let md = format_blindspots_markdown(title, &[]);
            return Ok((vec![], md));
        }
        let markdown = fs::read_to_string(&md_path)?;
        let entries = parse_blindspots_markdown(&markdown);
        Ok((entries, markdown))
    }

    /// Add a blind spot, or replace a note only if the learner confirmed its current text.
    pub fn upsert_blindspot(
        &self,
        id: &ClipId,
        segment_id: u32,
        kind: BlindSpotKind,
        phrase: &str,
        note: &str,
        expected_note: Option<&str>,
    ) -> Result<Vec<BlindSpot>, CoreError> {
        let _lock = self.lock_blindspots(id)?;
        let clip = self.load_clip(id)?;
        clip.segment(segment_id)?;

        let clean_phrase = sanitize_phrase(phrase);
        if clean_phrase.is_empty() {
            return Err(CoreError::InvalidParameter(
                "blindspot phrase must not be empty".into(),
            ));
        }
        let clean_note = sanitize_note(note);

        let (mut entries, _) = self.read_blindspots(id, &clip.title)?;
        let key = BlindSpot::stable_id(segment_id, kind, &clean_phrase);
        // Prefer the stable ID over a matching legacy Markdown entry.
        let index = entries.iter().position(|b| b.id == key).or_else(|| {
            entries.iter().position(|b| {
                b.segment_id == segment_id
                    && b.kind == kind
                    && b.phrase.trim().eq_ignore_ascii_case(&clean_phrase)
            })
        });
        if let Some(index) = index {
            let existing = &mut entries[index];
            // A repeated Add (including a retry after a lost response) is a no-op.
            if clean_note.is_empty() || existing.note == clean_note {
                return Ok(entries);
            }
            if expected_note.unwrap_or_default() != existing.note {
                return Err(CoreError::Conflict("blind spot note changed".into()));
            }
            existing.note = clean_note;
        } else {
            if expected_note.is_some() {
                return Err(CoreError::Conflict("blind spot was removed".into()));
            }
            entries.push(BlindSpot {
                id: key,
                segment_id,
                kind,
                phrase: clean_phrase,
                note: clean_note,
            });
        }
        self.write_blindspots_atomic(id, &clip.title, &mut entries)?;
        Ok(entries)
    }

    /// Idempotently records actionable dictation diff issues into `{clip}/blindspots.md`.
    pub fn record_grade_blindspots(
        &self,
        id: &ClipId,
        segment_id: u32,
        report: &GradeReport,
    ) -> Result<Vec<BlindSpot>, CoreError> {
        let _lock = self.lock_blindspots(id)?;
        let clip = self.load_clip(id)?;
        clip.segment(segment_id)?;

        let (mut entries, _) = self.load_blindspots(id)?;
        let mut changed = false;

        for issue in &report.issues {
            let Some((kind, phrase, note)) = issue_to_blindspot_parts(issue) else {
                continue;
            };
            let clean_phrase = sanitize_phrase(&phrase);
            if clean_phrase.is_empty() {
                continue;
            }
            let bs = BlindSpot {
                id: BlindSpot::stable_id(segment_id, kind, &clean_phrase),
                segment_id,
                kind,
                phrase: clean_phrase,
                note: sanitize_note(&note),
            };
            if !entries.iter().any(|entry| entry.id == bs.id) {
                entries.push(bs);
                changed = true;
            }
        }

        if changed {
            self.write_blindspots_atomic(id, &clip.title, &mut entries)?;
        }
        Ok(entries)
    }

    /// Idempotently deletes a blind spot by its ID from `{clip}/blindspots.md`.
    pub fn delete_blindspot(&self, id: &ClipId, bs_id: &str) -> Result<Vec<BlindSpot>, CoreError> {
        let _lock = self.lock_blindspots(id)?;
        let clip = self.load_clip(id)?;
        let (mut entries, _) = self.load_blindspots(id)?;
        let before = entries.len();
        entries.retain(|b| b.id != bs_id);
        if entries.len() != before {
            self.write_blindspots_atomic(id, &clip.title, &mut entries)?;
        }
        Ok(entries)
    }

    /// Slices `[start_seg_id..=end_seg_id]` from `parent_id` into a new self-contained clip dir.
    pub fn slice_subclip(
        &self,
        parent_id: &ClipId,
        new_id: &ClipId,
        title: &str,
        start_seg_id: u32,
        end_seg_id: u32,
    ) -> Result<ClipMeta, CoreError> {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return Err(CoreError::InvalidParameter(
                "subclip title must not be empty".into(),
            ));
        }
        if parent_id == new_id {
            return Err(CoreError::AlreadyExists(format!(
                "new_id '{}' cannot equal parent_id",
                new_id.as_str()
            )));
        }

        let target_dir = self.clip_dir(new_id);
        if target_dir.exists() {
            return Err(CoreError::AlreadyExists(format!(
                "clip '{}' already exists",
                new_id.as_str()
            )));
        }

        let parent = self.load_clip(parent_id)?;

        let start_idx = parent.segment_index(start_seg_id)?;
        let end_idx = parent.segment_index(end_seg_id)?;
        if start_idx > end_idx {
            return Err(CoreError::InvalidRange {
                start_id: start_seg_id,
                end_id: end_seg_id,
            });
        }

        // Published segments can be separated by hours of pending audio.
        // The end of the selected speech is exclusive.
        let covered = |start: u32, end: u32| {
            parent.transcript_complete || parent.transcription.as_ref().is_some_and(|plan| {
                let step = plan.batch_ms;
                step > 0 && start < end
                    && (start / step..=(end - 1) / step).all(|i| plan.completed.contains(&i))
            })
        };
        let start = parent.segments[start_idx].original_start_ms;
        let end = parent.segments[end_idx].original_end_ms;
        if !covered(start, end) {
            return Err(CoreError::InvalidParameter("slice includes pending transcription".into()));
        }

        let (window, mut audio) = WavAudio::from_selection(self.audio_path(parent_id)?, |duration| {
            let parent_dur = duration.max(parent.duration_ms);
            let first = compute_loop_window(&parent.segments, start_idx, parent_dur, 100, 180).unwrap();
            let last = compute_loop_window(&parent.segments, end_idx, parent_dur, 100, 180).unwrap();
            // Padding is optional when the next batch is still pending.
            LoopWindow {
                start_ms: if covered(first.start_ms, start) { first.start_ms } else { start },
                end_ms: if covered(end, last.end_ms) { last.end_ms } else { end }.min(parent_dur),
            }
        })?;
        let base_start_ms = window.start_ms;
        apply_cosine_fade(&mut audio.samples, audio.sample_rate, 15);
        let new_duration_ms = audio.duration_ms();

        let mut new_segments: Vec<Segment> = parent.segments[start_idx..=end_idx]
            .iter()
            .enumerate()
            .map(|(i, seg)| Segment {
                revision: seg.revision,
                id: (i + 1) as u32,
                original_start_ms: seg.original_start_ms.saturating_sub(base_start_ms),
                original_end_ms: seg.original_end_ms.saturating_sub(base_start_ms),
                padded_start_ms: 0,
                padded_end_ms: 0,
                text: seg.text.clone(),
            })
            .collect();

        // Populate midpoint-clamped padded bounds on the new segments.
        let snapshot = new_segments.clone();
        for (i, seg) in new_segments.iter_mut().enumerate() {
            if let Some(w) = compute_loop_window(&snapshot, i, new_duration_ms, 100, 180) {
                seg.padded_start_ms = w.start_ms;
                seg.padded_end_ms = w.end_ms;
            }
        }

        let mut origin = self.segment_origin(&parent);
        origin.offset_ms = origin.offset_ms.checked_add(base_start_ms)
            .ok_or_else(|| CoreError::InvalidParameter("invalid source offset".into()))?;
        let new_detail = ClipDetail {
            transcription: None,
            origin: Some(origin),
            transcript_complete: true,
            youtube: None,
            words: parent.words.iter()
                .filter(|word| word.start_ms >= base_start_ms && word.end_ms <= window.end_ms)
                .cloned()
                .map(|mut word| {
                    word.start_ms -= base_start_ms;
                    word.end_ms -= base_start_ms;
                    word
                })
                .collect(),
            id: new_id.clone(),
            title: clean_title.to_string(),
            source: format!("{} (slice S{}-S{})", parent.source, start_seg_id, end_seg_id),
            kind: parent.kind.clone(),
            duration_ms: new_duration_ms,
            proper_nouns: parent.proper_nouns.clone(),
            segments: new_segments,
        };

        let wav_bytes = encode_wav_16bit(&audio.samples, audio.sample_rate);
        let seg_json =
            serde_json::to_string_pretty(&new_detail).map_err(|e| CoreError::Parse(e.to_string()))?;
        let blindspots_md = format_blindspots_markdown(&new_detail.title, &[]);

        fs::create_dir_all(&self.clips_root)?;
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let stage_dir = self.clips_root.join(format!(
            ".slice-{}.tmp.{}.{}",
            new_id.as_str(),
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&stage_dir)?;

        let write_res = (|| -> Result<(), CoreError> {
            fs::write(stage_dir.join("audio.wav"), &wav_bytes)?;
            fs::write(stage_dir.join("segments.json"), seg_json.as_bytes())?;
            fs::write(stage_dir.join("blindspots.md"), blindspots_md.as_bytes())?;
            Ok(())
        })();

        if let Err(err) = write_res {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(err);
        }

        if let Err(err) = fs::rename(&stage_dir, &target_dir) {
            let _ = fs::remove_dir_all(&stage_dir);
            if target_dir.exists() {
                return Err(CoreError::AlreadyExists(format!(
                    "clip '{}' already exists",
                    new_id.as_str()
                )));
            }
            return Err(CoreError::Io(err.to_string()));
        }

        let mut meta = new_detail.to_meta(0);
        meta.progress = self.progress(&new_detail).ok().map(|p| p.summary);
        Ok(meta)
    }

    fn lock_blindspots(&self, id: &ClipId) -> Result<(File, File), CoreError> {
        // Don't archive a file while an in-flight edit can still replace it.
        let trash = self.trash_lock_file()?;
        trash.lock_shared()?;
        let dir = self.clip_dir(id);
        if dir.join(TRASH_MARKER).is_dir() || !dir.join("segments.json").is_file() {
            return Err(CoreError::NotFound(format!("clip '{}'", id.as_str())));
        }
        let lock_path = dir.join(".blindspots.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)?;
        file.lock()?;
        Ok((file, trash))
    }

    fn write_blindspots_atomic(
        &self,
        id: &ClipId,
        clip_title: &str,
        entries: &mut [BlindSpot],
    ) -> Result<(), CoreError> {
        entries.sort_by(|a, b| {
            (a.segment_id, a.kind, a.id.as_str()).cmp(&(b.segment_id, b.kind, b.id.as_str()))
        });
        let md = format_blindspots_markdown(clip_title, entries);
        let dir = self.clip_dir(id);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = dir.join(format!(".blindspots.md.tmp.{}.{}", std::process::id(), seq));
        let final_path = dir.join("blindspots.md");

        if let Err(err) = fs::write(&tmp_path, md.as_bytes()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreError::Io(err.to_string()));
        }
        if let Err(err) = fs::rename(&tmp_path, &final_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(CoreError::Io(err.to_string()));
        }
        Ok(())
    }
}

fn issue_to_blindspot_parts(
    issue: &crate::model::DiffIssue,
) -> Option<(BlindSpotKind, String, String)> {
    let ref_phrase = issue.ref_tokens.join(" ");
    let hyp_phrase = issue.hyp_tokens.join(" ");
    match issue.tier {
        DiffTier::WeakFormOmission => Some((
            BlindSpotKind::WeakForm,
            ref_phrase.clone(),
            format!("Omitted unstressed weak form '{ref_phrase}' in blind dictation."),
        )),
        DiffTier::InflectionMiss => Some((
            BlindSpotKind::Inflection,
            ref_phrase.clone(),
            format!("Heard '{hyp_phrase}' instead of inflected form '{ref_phrase}'."),
        )),
        DiffTier::HomophoneOrPhonetic => Some((
            BlindSpotKind::Homophone,
            ref_phrase.clone(),
            format!("Confused homophone/phonetic pair: wrote '{hyp_phrase}' for '{ref_phrase}'."),
        )),
        DiffTier::ContentMiss => {
            let note = if hyp_phrase.is_empty() {
                format!("Missed content word '{ref_phrase}' in blind dictation.")
            } else {
                format!("Wrote '{hyp_phrase}' instead of '{ref_phrase}' in blind dictation.")
            };
            Some((BlindSpotKind::Vocabulary, ref_phrase, note))
        }
        DiffTier::EquivalentNote | DiffTier::ExtraWord => None,
    }
}

fn sanitize_phrase(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
        .replace("**", "*")
        .trim()
        .to_string()
}

fn sanitize_note(s: &str) -> String {
    s.replace(['\r', '\n'], " ").trim().to_string()
}

pub fn format_blindspots_markdown(clip_title: &str, entries: &[BlindSpot]) -> String {
    let mut out = format!("# Blind Spots — {}\n", clip_title.trim());
    if !entries.is_empty() {
        out.push('\n');
        for bs in entries {
            out.push_str(&format!(
                "- [{}] **S{:02}** · `{}` · **{}** — {}\n",
                bs.id,
                bs.segment_id,
                bs.kind.as_str(),
                sanitize_phrase(&bs.phrase),
                sanitize_note(&bs.note),
            ));
        }
    }
    out
}

pub fn parse_blindspots_markdown(markdown: &str) -> Vec<BlindSpot> {
    let mut out = Vec::new();
    for line in markdown.lines() {
        if let Some(bs) = parse_blindspot_line(line.trim()) {
            if !out.iter().any(|e: &BlindSpot| e.id == bs.id) {
                out.push(bs);
            }
        }
    }
    out
}

fn parse_blindspot_line(line: &str) -> Option<BlindSpot> {
    let rest = line.strip_prefix("- [")?;
    let (id, rest) = rest.split_once("] ")?;
    let rest = rest.strip_prefix("**S")?;
    let (seg_str, rest) = rest.split_once("** · `")?;
    let segment_id: u32 = seg_str.parse().ok()?;
    let (kind_str, rest) = rest.split_once("` · **")?;
    let kind = BlindSpotKind::parse(kind_str).ok()?;
    let (phrase, note) = if let Some((p, n)) = rest.split_once("** — ") {
        (p, n)
    } else if let Some(p) = rest.strip_suffix("** —") {
        (p, "")
    } else if let Some(p) = rest.strip_suffix("**") {
        (p, "")
    } else {
        return None;
    };
    Some(BlindSpot {
        id: id.trim().to_string(),
        segment_id,
        kind,
        phrase: phrase.trim().to_string(),
        note: note.trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::grade_dictation;
    use std::f32::consts::PI;

    fn make_temp_store(tag: &str) -> (PathBuf, ClipStore) {
        let dir = std::env::temp_dir().join(format!(
            "study-core-store-test-{}-{}-{}",
            tag,
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = ClipStore::new(&dir);
        (dir, store)
    }

    fn seed_test_clip(clips_root: &Path, id: &str) {
        let clip_dir = clips_root.join(id);
        fs::create_dir_all(&clip_dir).unwrap();
        let sr = 16_000u32;
        let samples: Vec<f32> = (0..sr * 6)
            .map(|i| (2.0 * PI * 300.0 * (i as f32) / (sr as f32)).sin() * 0.4)
            .collect();
        fs::write(clip_dir.join("audio.wav"), encode_wav_16bit(&samples, sr)).unwrap();

        let detail = ClipDetail {
            transcription: None,
            origin: None,
            transcript_complete: true,
            youtube: None,
            words: vec![],
            id: ClipId::parse(id).unwrap(),
            title: "Test Clip Title".into(),
            source: "Unit Test Source".into(),
            kind: "interview".into(),
            duration_ms: 6000,
            proper_nouns: vec!["Robin".into()],
            segments: vec![
                Segment {
                    revision: 0,
                    id: 1,
                    original_start_ms: 0,
                    original_end_ms: 1500,
                    padded_start_ms: 0,
                    padded_end_ms: 1650,
                    text: "for having me.".into(),
                },
                Segment {
                    revision: 0,
                    id: 2,
                    original_start_ms: 2000,
                    original_end_ms: 4000,
                    padded_start_ms: 1900,
                    padded_end_ms: 4180,
                    text: "There's something so demoralizing about that attitude.".into(),
                },
                Segment {
                    revision: 0,
                    id: 3,
                    original_start_ms: 4400,
                    original_end_ms: 5800,
                    padded_start_ms: 4300,
                    padded_end_ms: 5980,
                    text: "And Robin's learning how to keep it together.".into(),
                },
            ],
        };
        fs::write(
            clip_dir.join("segments.json"),
            serde_json::to_string_pretty(&detail).unwrap(),
        )
        .unwrap();
        fs::write(
            clip_dir.join("blindspots.md"),
            "# Blind Spots — Test Clip Title\n",
        )
        .unwrap();
    }

    fn confirmation(store: &ClipStore) -> Vec<TrashItem> {
        store.list_trash().unwrap().into_iter()
            .map(|clip| TrashItem { id: clip.id, token: clip.token })
            .collect()
    }

    #[test]
    fn only_complete_sources_claim_an_original_id_including_in_trash() {
        let (dir, store) = make_temp_store("youtube");
        let video = "-Ab_cd12345";
        seed_test_clip(&dir, "yt-ab-cd12345-0000-0200");
        assert!(store.youtube_source(video).unwrap().is_none());

        seed_test_clip(&dir, "full");
        let id = ClipId::parse("full").unwrap();
        let mut detail = store.load_clip(&id).unwrap();
        detail.youtube = Some(serde_json::from_value(serde_json::json!({
            "video_id": video, "url": "https://youtu.be/-Ab_cd12345",
            "title": "Full source", "channel": "Channel", "duration_sec": 6,
            "chapters": [{"title": "Intro", "start_sec": 0, "end_sec": 2}],
            "has_video": true
        })).unwrap());
        detail.words = vec![crate::model::TimedWord {
            text: "There's".into(), start_ms: 2000, end_ms: 2200,
        }];
        fs::write(dir.join("full/segments.json"), serde_json::to_vec(&detail).unwrap()).unwrap();
        fs::write(dir.join("full/video.mp4"), b"test media").unwrap();
        assert!(store.youtube_source("-ab_cd12345").unwrap().is_none());
        assert_eq!(store.youtube_source(video).unwrap().unwrap().youtube, detail.youtube);

        let sub = ClipId::parse("practice").unwrap();
        let saved = store.slice_subclip(&id, &sub, "Practice", 2, 3).unwrap();
        assert!(saved.youtube.is_none());
        let slice = store.load_clip(&sub).unwrap();
        assert_eq!(slice.words[0].start_ms, slice.segments[0].original_start_ms);
        assert_eq!(slice.words[0].end_ms, 300);

        store.set_trashed(&id, true).unwrap();
        assert!(matches!(store.youtube_source(video), Err(CoreError::AlreadyExists(_))));
        store.set_trashed(&id, false).unwrap();
        assert_eq!(store.load_clip(&id).unwrap(), detail);

        // Interrupted deletion removed the MP4 but left the WAV and metadata.
        store.set_trashed(&id, true).unwrap();
        fs::remove_file(dir.join("full/video.mp4")).unwrap();
        store.set_trashed(&id, false).unwrap();
        assert!(!store.load_clip(&id).unwrap().youtube.unwrap().has_video);
        assert!(!store.youtube_source(video).unwrap().unwrap().youtube.unwrap().has_video);
        let list = store.list_clips().unwrap();
        let restored = list.clips.iter().find(|c| c.id == id).unwrap();
        assert!(!restored.youtube.as_ref().unwrap().has_video);
        store.set_trashed(&id, true).unwrap();
        store.empty_trash(confirmation(&store)).unwrap();
        assert!(store.youtube_source(video).unwrap().is_none());
        assert!(store.load_clip(&sub).is_ok());

        fs::write(dir.join("practice/video.mp4"), b"personal").unwrap();
        store.set_trashed(&sub, true).unwrap();
        assert!(store.empty_trash(confirmation(&store)).is_err());
        assert_eq!(fs::read(dir.join("practice/video.mp4")).unwrap(), b"personal");
        fs::remove_dir_all(dir).unwrap();
    }

    fn example_lesson() -> Explanation {
        serde_json::from_value(serde_json::json!({
            "translation": "谢谢邀请", "meaning": "an invitation", "structure": "for + gerund",
            "examples": ["Thanks for having us."], "variation": "plural", "pronunciation": "stress"
        })).unwrap()
    }

    #[test]
    fn trash_only_removes_complete_marked_lessons_matching_the_filename() {
        let (root, store) = make_temp_store("lesson-trash");
        seed_test_clip(&root, "sample");
        let id = ClipId::parse("sample").unwrap();
        let key = "a".repeat(64);
        let cache = store.lesson_cache(&id, &key).unwrap();
        let context = store.load_clip(&id).unwrap().sentence_context(1).unwrap();
        let path = store.clip_dir(&id).join(format!(".lesson-{key}.json"));
        let unrelated = serde_json::to_vec(&example_lesson()).unwrap();
        fs::write(&path, &unrelated).unwrap();
        assert!(cache.save(1, &context, example_lesson()).is_err());
        assert_eq!(fs::read(&path).unwrap(), unrelated);
        fs::remove_file(&path).unwrap();
        cache.save(1, &context, example_lesson()).unwrap();
        let valid = fs::read(&path).unwrap();
        store.set_trashed(&id, true).unwrap();
        let mut malformed: serde_json::Value = serde_json::from_slice(&valid).unwrap();
        malformed["explanation"]["examples"] = serde_json::json!([]);
        for bytes in [unrelated, serde_json::to_vec(&malformed).unwrap(), b"{}".to_vec()] {
            fs::write(&path, &bytes).unwrap();
            assert!(store.empty_trash(confirmation(&store)).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::write(&path, &valid).unwrap();
        let fake = store.clip_dir(&id).join(format!(".lesson-{}.json", "b".repeat(64)));
        fs::copy(&path, &fake).unwrap();
        assert!(store.empty_trash(confirmation(&store)).is_err());
        assert_eq!(fs::read(&path).unwrap(), valid);
        fs::remove_file(fake).unwrap();
        #[cfg(unix)]
        {
            let outside = root.join("other.json");
            fs::rename(&path, &outside).unwrap();
            std::os::unix::fs::symlink(&outside, &path).unwrap();
            assert!(store.empty_trash(confirmation(&store)).is_err());
            fs::remove_file(&path).unwrap();
            fs::hard_link(&outside, &path).unwrap();
            assert!(store.empty_trash(confirmation(&store)).is_err());
            fs::remove_file(&path).unwrap();
            fs::rename(&outside, &path).unwrap();
        }
        store.empty_trash(confirmation(&store)).unwrap();
        assert!(!store.clip_dir(&id).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_lesson_survives_backfill_before_its_neighbors() {
        let (root, store) = make_temp_store("lesson-backfill");
        seed_test_clip(&root, "sample");
        let id = ClipId::parse("sample").unwrap();
        let key = "b".repeat(64);
        let cache = store.lesson_cache(&id, &key).unwrap();
        let mut partial = store.load_clip(&id).unwrap();
        partial.segments.remove(0);
        let mut context = partial.sentence_context(3).unwrap();
        assert_ne!(store.load_clip(&id).unwrap().sentence_context(3).unwrap().span, context.span);
        context.previous = None;
        assert!(cache.save(3, &context, example_lesson()).is_err());
        let original = partial.sentence_context(3).unwrap();
        cache.save(3, &original, example_lesson()).unwrap();
        assert!(cache.load().unwrap().is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn late_lesson_cannot_follow_a_deleted_or_replaced_clip() {
        let (root, store) = make_temp_store("lesson-late");
        seed_test_clip(&root, "sample");
        let id = ClipId::parse("sample").unwrap();
        let key = "a".repeat(64);
        let cache = store.lesson_cache(&id, &key).unwrap();
        let context = store.load_clip(&id).unwrap().sentence_context(1).unwrap();
        let save = || cache.save(1, &context, example_lesson());
        store.set_trashed(&id, true).unwrap();
        assert!(save().is_err());
        store.set_trashed(&id, false).unwrap();
        let old = root.join(".old");
        let dir = store.clip_dir(&id);
        fs::rename(&dir, &old).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&old, &dir).unwrap();
            assert!(save().is_err());
            assert!(!old.join(format!(".lesson-{key}.json")).exists());
            fs::remove_file(&dir).unwrap();
        }
        seed_test_clip(&root, "sample");
        assert!(save().is_err());
        assert!(!dir.join(format!(".lesson-{key}.json")).exists());
        store.set_trashed(&id, true).unwrap();
        store.empty_trash(confirmation(&store)).unwrap();
        assert!(save().is_err());
        assert!(!dir.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn empty_trash_checks_the_full_snapshot_before_touching_any_clip() {
        let (root, store) = make_temp_store("empty-trash");
        for name in ["a", "b", "active"] {
            seed_test_clip(&root, name);
        }
        let a = root.join("a");
        let b = root.join("b");
        let old = b"legacy\r\n\xff";
        fs::write(a.join("blindspots.md"), old).unwrap();
        fs::create_dir(a.join(TRASH_MARKER)).unwrap(); // legacy empty marker
        let stale = confirmation(&store);
        let b_id = ClipId::parse("b").unwrap();
        store.set_trashed(&b_id, true).unwrap();
        assert!(store.empty_trash(stale).is_err());
        let mut duplicate = confirmation(&store);
        duplicate[1] = confirmation(&store).remove(0);
        assert!(store.empty_trash(duplicate).is_err());

        let expected = confirmation(&store);
        fs::write(b.join("personal.txt"), b"mine").unwrap();
        assert!(store.empty_trash(expected).is_err());
        assert_eq!(fs::read(b.join("personal.txt")).unwrap(), b"mine");
        assert_eq!(fs::read(a.join("blindspots.md")).unwrap(), old);
        assert!(a.join("audio.wav").is_file());
        fs::remove_file(b.join("personal.txt")).unwrap();

        let mut expected = confirmation(&store);
        expected.reverse();
        let reused = confirmation(&store);
        assert_eq!(store.empty_trash(expected).unwrap().len(), 2);
        assert!(!a.exists() && !b.exists());
        assert!(root.join("active/audio.wav").is_file());
        let archive = root.join(".legacy-blindspots");
        let history = fs::read_dir(archive).unwrap()
            .map(|e| e.unwrap().path().join("a/blindspots.md"))
            .find(|p| p.is_file()).unwrap();
        assert_eq!(fs::read(&history).unwrap(), old);
        seed_test_clip(&root, "a");
        seed_test_clip(&root, "b");
        store.set_trashed(&ClipId::parse("a").unwrap(), true).unwrap();
        store.set_trashed(&b_id, true).unwrap();
        assert!(store.empty_trash(reused).is_err());
        assert!(a.join("audio.wav").is_file());
        // Simulate an interruption after removing both media and descriptor.
        fs::remove_file(a.join("audio.wav")).unwrap();
        fs::remove_file(a.join("segments.json")).unwrap();
        store.empty_trash(confirmation(&store)).unwrap();
        assert_eq!(fs::read(history).unwrap(), old);
        assert!(store.list_trash().unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn trash_never_follows_links_or_deletes_unrecognized_marker_contents() {
        use std::os::unix::fs::symlink;
        let (root, store) = make_temp_store("trash-links");
        seed_test_clip(&root, "a");
        let a = root.join("a");
        let marker = a.join(TRASH_MARKER);
        let notes = root.join(".study-notes");
        fs::create_dir(&notes).unwrap();
        fs::write(notes.join("audio.wav"), b"saved").unwrap();
        fs::create_dir(&marker).unwrap();
        let expected = confirmation(&store);
        fs::write(marker.join("other"), b"mine").unwrap();
        assert!(store.empty_trash(expected).is_err());
        assert_eq!(fs::read(marker.join("other")).unwrap(), b"mine");
        fs::remove_file(marker.join("other")).unwrap();
        let expected = confirmation(&store);
        fs::remove_dir(&marker).unwrap();
        symlink(&notes, &marker).unwrap();
        assert!(store.empty_trash(expected).is_err());
        fs::remove_file(&marker).unwrap();
        fs::create_dir(&marker).unwrap();
        let archive = root.join(".legacy-blindspots");
        symlink(&notes, &archive).unwrap();
        assert!(store.empty_trash(confirmation(&store)).is_err());
        assert_eq!(fs::read_dir(&notes).unwrap().count(), 1);
        fs::remove_file(archive).unwrap();
        fs::remove_file(a.join("audio.wav")).unwrap();
        symlink(notes.join("audio.wav"), a.join("audio.wav")).unwrap();
        assert!(store.empty_trash(confirmation(&store)).is_err());
        assert_eq!(fs::read(notes.join("audio.wav")).unwrap(), b"saved");
        assert!(a.join("audio.wav").is_symlink());
        assert!(a.join("blindspots.md").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restoring_and_emptying_from_different_stores_cannot_both_succeed() {
        let (root, store) = make_temp_store("restore-race");
        seed_test_clip(&root, "a");
        let id = ClipId::parse("a").unwrap();
        store.set_trashed(&id, true).unwrap();
        let expected = confirmation(&store);
        let other = ClipStore::new(&root);
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let restore = scope.spawn(|| {
                start.wait();
                other.set_trashed(&id, false)
            });
            start.wait();
            let emptied = store.empty_trash(expected).is_ok();
            let restored = restore.join().unwrap().is_ok();
            assert_ne!(restored, emptied);
            assert_eq!(store.load_clip(&id).is_ok(), restored);
            assert_eq!(root.join("a/audio.wav").is_file(), restored);
        });
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn draft_namespace_survives_first_import() {
        let (base, _) = make_temp_store("first-import");
        let dir = base.join("parent").join("..").join("clips");
        let store = ClipStore::new(&dir);
        let key = store.library_key();
        fs::create_dir_all(base.join("parent")).unwrap();
        fs::create_dir_all(base.join("clips")).unwrap();
        assert_eq!(key, ClipStore::new(dir).library_key());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn editing_a_legacy_blindspot_preserves_its_id_and_checks_the_previous_note() {
        let (dir, store) = make_temp_store("legacy-blindspot");
        seed_test_clip(&dir, "demo-clip");
        let id = ClipId::parse("demo-clip").unwrap();
        fs::write(
            store.clip_dir(&id).join("blindspots.md"),
            "- [manual] **S02** · `vocabulary` · **Keep It** — original\n",
        )
        .unwrap();
        let edit = |note| {
            store.upsert_blindspot(
                &id, 2, BlindSpotKind::Vocabulary, " keep it ", note, Some("original"),
            )
        };
        edit("updated").unwrap();
        assert!(matches!(edit("stale"), Err(CoreError::Conflict(_))));
        let (entries, markdown) = store.load_blindspots(&id).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "manual");
        assert_eq!(entries[0].note, "updated");

        // A stable entry later in the file takes precedence over the legacy spelling.
        let key = BlindSpot::stable_id(2, BlindSpotKind::Vocabulary, "keep it");
        fs::write(
            store.clip_dir(&id).join("blindspots.md"),
            format!("{markdown}- [{key}] **S02** · `vocabulary` · **keep it** — original\n"),
        )
        .unwrap();
        let updated = edit("current").unwrap();
        assert!(updated.iter().any(|b| b.id == key && b.note == "current"));
        assert!(updated.contains(&entries[0]));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn blindspots_store_is_idempotent_human_readable_and_deletable() {
        let (dir, store) = make_temp_store("blindspots");
        seed_test_clip(&dir, "demo-clip");
        let cid = ClipId::parse("demo-clip").unwrap();

        let rep = grade_dictation(
            "There's something so demoralizing about that attitude.",
            "there's something so about attitude",
            &[],
        );
        assert!(!rep.passed);

        // Recording twice produces the exact same entries and markdown (zero duplicates!).
        let first = store.record_grade_blindspots(&cid, 2, &rep).unwrap();
        let (_, md1) = store.load_blindspots(&cid).unwrap();
        let second = store.record_grade_blindspots(&cid, 2, &rep).unwrap();
        let (_, md2) = store.load_blindspots(&cid).unwrap();
        assert_eq!(first, second);
        assert_eq!(md1, md2);
        assert_eq!(first.len(), 2); // demoralizing (Vocabulary) + that (WeakForm)

        // Manual upsert updates note without duplicating.
        let previous = first.iter().find(|b| b.phrase == "demoralizing").unwrap();
        let updated = store
            .upsert_blindspot(
                &cid,
                2,
                BlindSpotKind::Vocabulary,
                "demoralizing",
                "Custom learner note",
                Some(&previous.note),
            )
            .unwrap();
        assert_eq!(updated.len(), 2);
        assert!(updated
            .iter()
            .any(|b| b.phrase == "demoralizing" && b.note == "Custom learner note"));

        // Re-running auto-record preserves custom learner note!
        let after_regrade = store.record_grade_blindspots(&cid, 2, &rep).unwrap();
        assert!(after_regrade
            .iter()
            .any(|b| b.phrase == "demoralizing" && b.note == "Custom learner note"));

        // Delete is idempotent.
        let target_id = after_regrade[0].id.clone();
        let after_del = store.delete_blindspot(&cid, &target_id).unwrap();
        assert_eq!(after_del.len(), 1);
        let after_del2 = store.delete_blindspot(&cid, &target_id).unwrap();
        assert_eq!(after_del2.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_blindspot_writes_reopen_without_loss() {
        use std::sync::{Arc, Barrier};
        use std::thread;

        let (dir, store) = make_temp_store("blindspots-concurrent");
        seed_test_clip(&dir, "concurrent-clip");
        let cid = ClipId::parse("concurrent-clip").unwrap();
        let seed = store
            .upsert_blindspot(
                &cid,
                2,
                BlindSpotKind::Vocabulary,
                "seed-only",
                "seed",
                None,
            )
            .unwrap();
        let seed_id = seed[0].id.clone();

        let workers = 8;
        let barrier = Arc::new(Barrier::new(workers + 5));
        let mut handles = Vec::new();

        for worker in 0..workers {
            let dir = dir.clone();
            let cid = cid.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                let store = ClipStore::new(dir);
                barrier.wait();
                for i in 0..10 {
                    store
                        .upsert_blindspot(
                            &cid,
                            2,
                            BlindSpotKind::Vocabulary,
                            &format!("manual-{worker}-{i}"),
                            &format!("note-{worker}-{i}"),
                            None,
                        )
                        .unwrap();
                }
            }));
        }

        let report = grade_dictation(
            "There's something so demoralizing about that attitude.",
            "there's something so about attitude",
            &[],
        );
        for _ in 0..4 {
            let dir = dir.clone();
            let cid = cid.clone();
            let report = report.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                let store = ClipStore::new(dir);
                barrier.wait();
                store.record_grade_blindspots(&cid, 2, &report).unwrap();
            }));
        }

        let dir_for_delete = dir.clone();
        let cid_for_delete = cid.clone();
        let seed_id_for_delete = seed_id.clone();
        let barrier_clone = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let store = ClipStore::new(dir_for_delete);
            barrier_clone.wait();
            store
                .delete_blindspot(&cid_for_delete, &seed_id_for_delete)
                .unwrap();
        }));

        for handle in handles {
            handle.join().unwrap();
        }

        let reopened = ClipStore::new(&dir);
        let (entries, markdown) = reopened.load_blindspots(&cid).unwrap();
        assert_eq!(entries.len(), workers * 10 + 2);
        assert!(entries.iter().all(|b| b.id != seed_id));
        assert!(entries
            .iter()
            .any(|b| b.phrase == "demoralizing"));
        assert!(entries.iter().any(|b| b.phrase == "that"));
        for worker in 0..workers {
            for i in 0..10 {
                let phrase = format!("manual-{worker}-{i}");
                assert_eq!(
                    entries.iter().filter(|b| b.phrase == phrase).count(),
                    1,
                    "missing or duplicated {phrase}"
                );
            }
        }
        assert_eq!(parse_blindspots_markdown(&markdown), entries);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn overview_survives_restart_and_recovers_from_stale_or_corrupt_cache() {
        let (dir, store) = make_temp_store("overview");
        let id = ClipId::parse("speech").unwrap();
        seed_test_clip(&dir, id.as_str());
        let path = store.clip_dir(&id).join(overview::NAME);
        let peaks = store.overview(&id, 240).unwrap();
        let saved = fs::read(&path).unwrap();
        let store = ClipStore::new(&dir);
        assert_eq!(store.overview(&id, 240).unwrap(), peaks);
        fs::write(&path, &saved[..saved.len() / 2]).unwrap();
        assert_eq!(store.overview(&id, 240).unwrap(), peaks);
        assert_eq!(fs::read(&path).unwrap(), saved);
        fs::write(store.audio_path(&id).unwrap(), encode_wav_16bit(&[0.; 1600], 16000)).unwrap();
        assert_eq!(store.overview(&id, 240).unwrap(), vec![0.; 240]);
        let fresh = fs::read(&path).unwrap();
        fs::write(&path, b"unrelated").unwrap();
        assert_eq!(store.overview(&id, 240).unwrap(), vec![0.; 240]);
        assert_eq!(fs::read(&path).unwrap(), b"unrelated");
        store.set_trashed(&id, true).unwrap();
        assert!(store.empty_trash(confirmation(&store)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"unrelated");
        fs::write(&path, fresh).unwrap();
        store.empty_trash(confirmation(&store)).unwrap();
        assert!(!path.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn seeked_loops_match_whole_recording_including_padding_and_speed() {
        use crate::audio::{render_loop_wav, render_segment_wav};
        let (base, store) = make_temp_store("window");
        let id = ClipId::parse("speech").unwrap();
        seed_test_clip(&base, id.as_str());
        let clip = store.load_clip(&id).unwrap();
        let full = store.load_audio(&id).unwrap();
        for bars in [0, 7, 240] {
            assert_eq!(
                store.overview(&id, bars).unwrap(),
                crate::audio::extract_waveform_peaks(&full.samples, bars),
            );
        }
        for (idx, seg) in clip.segments.iter().enumerate() {
            let part = store.load_segment_audio(&id, seg.id, 500, 500).unwrap();
            for speed in [0.8, 1.0, 1.2] {
                let expected = render_segment_wav(&full, &clip.segments, idx, speed, 500, 500);
                assert_eq!(Some(render_loop_wav(&part.samples, speed, part.sample_rate)), expected);
            }
        }
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn completion_follows_rebased_slices_and_survives_restart_and_restore() {
        use crate::model::StudyStage::*;
        let (dir, store) = make_temp_store("progress-slice");
        seed_test_clip(&dir, "source");
        let source = ClipId::parse("source").unwrap();
        let left = ClipId::parse("left").unwrap();
        let right = ClipId::parse("right").unwrap();
        let nested = ClipId::parse("nested").unwrap();
        store.slice_subclip(&source, &left, "First", 1, 2).unwrap();
        store.slice_subclip(&source, &right, "Second", 2, 3).unwrap();
        store.slice_subclip(&right, &nested, "One", 1, 1).unwrap();

        let progress = |store: &ClipStore, id: &ClipId| {
            store.progress(&store.load_clip(id).unwrap()).unwrap()
        };
        let key = progress(&store, &source).keys[1].clone();
        assert_eq!(progress(&store, &left).keys[1], key);
        assert_eq!(progress(&store, &right).keys[0], key);
        assert_eq!(progress(&store, &nested).keys[0], key);
        for id in [&left, &right, &source] {
            store.set_complete(id, &key, BlindDictation, true).unwrap();
        }
        store.set_complete(&nested, &key, DeepUnderstanding, true).unwrap();
        assert_eq!(progress(&store, &source).summary.blind_dictation, 1);
        let mut renamed = store.load_clip(&source).unwrap();
        renamed.title = "Renamed".into();
        fs::write(dir.join("source/segments.json"), serde_json::to_vec(&renamed).unwrap()).unwrap();

        // Recreate a slice written before origin tracking.
        let mut legacy = store.load_clip(&right).unwrap();
        legacy.origin = None;
        fs::write(dir.join("right/segments.json"), serde_json::to_vec(&legacy).unwrap()).unwrap();
        store.set_trashed(&source, true).unwrap();
        let restarted = ClipStore::new(&dir);
        let descriptor = dir.join("right/segments.json");
        let original = fs::metadata(&descriptor).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&descriptor, read_only).unwrap();
        assert_eq!(progress(&restarted, &right).summary.blind_dictation, 1);
        assert!(restarted.load_clip(&right).unwrap().origin.is_none());
        fs::set_permissions(&descriptor, original).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| assert_eq!(progress(&restarted, &right).summary.blind_dictation, 1));
            }
        });
        assert!(restarted.load_clip(&right).unwrap().origin.is_some());
        assert!(restarted.set_complete(&source, &key, DeepUnderstanding, false).is_err());
        restarted.set_complete(&right, &key, BlindDictation, false).unwrap();
        restarted.set_trashed(&source, false).unwrap();
        let summary = progress(&restarted, &source).summary;
        assert_eq!(summary.total, Some(3));
        assert_eq!(summary.blind_dictation, 0);
        assert_eq!(summary.deep_understanding, 1);
        assert_eq!(summary.extreme_recitation, 0);
        for meta in restarted.list_clips().unwrap().clips {
            assert_eq!(meta.progress.unwrap().deep_understanding, 1);
        }

        // A later lookalike must not detach an already identified slice.
        seed_test_clip(&dir, "unrelated");
        assert_eq!(progress(&restarted, &right).summary.deep_understanding, 1);
        assert_eq!(progress(&restarted, &nested).summary.deep_understanding, 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_slice_keeps_origin_after_parent_deletion_and_restarts() {
        use crate::model::StudyStage::BlindDictation;
        let (dir, store) = make_temp_store("legacy-origin");
        seed_test_clip(&dir, "source");
        let source = ClipId::parse("source").unwrap();
        let child = ClipId::parse("child").unwrap();
        store.slice_subclip(&source, &child, "Second", 2, 3).unwrap();
        let descriptor = dir.join("child/segments.json");
        let mut legacy: serde_json::Value = serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
        let origin = legacy.as_object_mut().unwrap().remove("origin").unwrap();
        legacy["extra"] = serde_json::json!({"words": ["preserved"]});
        let original = serde_json::to_vec(&legacy).unwrap();
        fs::write(&descriptor, &original).unwrap();

        let snapshot = store.load_clip(&child).unwrap();
        store.list_clips().unwrap();
        let key = store.progress(&snapshot).unwrap().keys[0].clone();
        assert_eq!(fs::read(&descriptor).unwrap(), original);
        store.set_complete(&child, &key, BlindDictation, true).unwrap();
        store.set_trashed(&source, true).unwrap();
        store.empty_trash(confirmation(&store)).unwrap();

        let restarted = ClipStore::new(&dir);
        let reopened = restarted.load_clip(&child).unwrap();
        let progress = restarted.progress(&reopened).unwrap();
        assert_eq!(progress.keys[0], key);
        assert_eq!(progress.summary.blind_dictation, 1);
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
        assert_eq!(saved["origin"], origin);
        assert_eq!(saved["extra"], legacy["extra"]);
        restarted.set_complete(&child, &key, BlindDictation, false).unwrap();
        let clips = ClipStore::new(&dir).list_clips().unwrap().clips;
        assert_eq!(clips[0].progress.as_ref().unwrap().blind_dictation, 0);

        // An old window can still see a matching parent and its mark. It must
        // never write the inferred origin into a newly imported clip.
        seed_test_clip(&dir, "source");
        restarted.set_complete(&source, &key, BlindDictation, true).unwrap();
        restarted.set_trashed(&child, true).unwrap();
        restarted.empty_trash(confirmation(&restarted)).unwrap();
        seed_test_clip(&dir, "child");
        let replacement = fs::read(&descriptor).unwrap();
        assert_eq!(store.progress(&snapshot).unwrap().summary.blind_dictation, 1);
        assert!(store.set_complete(&child, &key, BlindDictation, true).is_err());
        assert_eq!(fs::read(&descriptor).unwrap(), replacement);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn practice_and_priority_survive_restore_without_claiming_unrelated_files() {
        let (dir, store) = make_temp_store("transcription-trash");
        seed_test_clip(&dir, "source");
        let id = ClipId::parse("source").unwrap();
        let mut clip = store.load_clip(&id).unwrap();
        clip.transcription = Some(crate::model::Transcription { batch_ms: 1000, completed: vec![0] });
        clip.transcript_complete = false;
        fs::write(dir.join("source/segments.json"), serde_json::to_vec(&clip).unwrap()).unwrap();
        let key = store.progress(&clip).unwrap().keys[0].clone();
        let path = store.clip_dir(&id).join(super::progress::PRACTICE);
        fs::write(&path, b"personal").unwrap();
        assert!(store.prioritize_transcription(&id, 1200).is_err());
        assert!(store.remember_practice(&id, &key).is_err());
        store.set_trashed(&id, true).unwrap();
        assert!(store.empty_trash(confirmation(&store)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"personal");
        store.set_trashed(&id, false).unwrap();
        fs::remove_file(&path).unwrap();
        store.remember_practice(&id, &key).unwrap();
        store.prioritize_transcription(&id, 1200).unwrap();
        store.set_trashed(&id, true).unwrap();
        assert!(store.prioritize_transcription(&id, 1300).is_err());
        store.set_trashed(&id, false).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["priority_ms"], 1200);
        assert_eq!(saved["mora_practice_v1"][&key]["segment"]["text"], clip.segments[0].text);
        store.set_trashed(&id, true).unwrap();
        store.empty_trash(confirmation(&store)).unwrap();
        assert!(!store.clip_dir(&id).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn practicing_without_a_mark_preserves_a_split_version_only_for_its_source() {
        use crate::model::{SegmentOrigin, Transcription};
        let (dir, store) = make_temp_store("practice-split");
        seed_test_clip(&dir, "interview");
        let id = ClipId::parse("interview").unwrap();
        let mut clip = store.load_clip(&id).unwrap();
        let save = |clip: &ClipDetail| {
            fs::write(dir.join("interview/segments.json"), serde_json::to_vec(clip).unwrap()).unwrap();
        };
        clip.origin = Some(SegmentOrigin { source_id: "youtube:one".into(), offset_ms: 0 });
        clip.transcription = Some(Transcription { batch_ms: clip.duration_ms, completed: vec![0] });
        save(&clip);
        let key = store.progress(&clip).unwrap().keys[0].clone();
        store.remember_practice(&id, &key).unwrap();
        let original = clip.segments[0].clone();
        let mid = (original.original_start_ms + original.original_end_ms) / 2;
        clip.segments[0].original_end_ms = mid;
        clip.segments[0].text = "We left.".into();
        clip.segments.insert(1, Segment {
            id: 21, revision: 1, text: "Early.".into(), original_start_ms: mid, ..original.clone()
        });
        save(&clip);
        let restored = ClipStore::new(&dir).load_clip(&id).unwrap();
        assert_eq!(restored.segments[0], original);
        assert_eq!(store.progress(&restored).unwrap().summary.blind_dictation, 0);
        assert_eq!(store.progress(&restored).unwrap().keys[0], key);
        clip.origin.as_mut().unwrap().source_id = "youtube:other".into();
        save(&clip);
        assert_eq!(store.load_clip(&id).unwrap().segments, clip.segments);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn completion_distinguishes_revisions_but_ignores_numbers_and_padding() {
        use crate::model::{SegmentOrigin, StudyStage::*};
        let (dir, store) = make_temp_store("progress-identity");
        seed_test_clip(&dir, "interview");
        let id = ClipId::parse("interview").unwrap();
        let mut clip = store.load_clip(&id).unwrap();
        let save = |clip: &ClipDetail| {
            fs::write(dir.join("interview/segments.json"), serde_json::to_vec(clip).unwrap()).unwrap();
        };
        clip.origin = Some(SegmentOrigin { source_id: "youtube:abc".into(), offset_ms: 60000 });
        clip.transcript_complete = false;
        save(&clip);
        let key = store.progress(&clip).unwrap().keys[0].clone();
        assert!(store.set_complete(&id, &key, SelectClip, true).is_err());
        let saved = store.set_complete(&id, &key, ExtremeRecitation, true).unwrap();
        assert_eq!(saved.summary.total, None);
        assert_eq!(saved.summary.extreme_recitation, 1);

        let mut moved = clip.segments[0].clone();
        moved.id = 42;
        moved.padded_end_ms += 1;
        clip.segments.push(moved);
        clip.transcript_complete = true;
        let duplicate = store.progress(&clip).unwrap().summary;
        assert_eq!(duplicate.total, Some(3));
        assert_eq!(duplicate.extreme_recitation, 1);
        clip.segments.remove(0);
        for change in 0..6 {
            let mut updated = clip.clone();
            let last = updated.segments.last_mut().unwrap();
            match change {
                0 => last.text.push('!'),
                1 => last.original_end_ms -= 1,
                2 => last.original_start_ms += 1,
                3 => last.revision += 1,
                4 => updated.origin.as_mut().unwrap().source_id = "youtube:ABC".into(),
                _ => updated.origin.as_mut().unwrap().offset_ms += 1,
            }
            save(&updated);
            assert_eq!(store.progress(&updated).unwrap().summary.extreme_recitation, 0);
            assert!(store.set_complete(&id, &key, ExtremeRecitation, false).is_err());
        }
        save(&clip);
        assert_eq!(store.progress(&clip).unwrap().summary.extreme_recitation, 1);
        fs::write(dir.join(".mora-progress-v1.json"), b"{").unwrap();
        assert!(store.set_complete(&id, &key, ExtremeRecitation, false).is_err());
        assert!(store.list_clips().unwrap().clips[0].progress.is_none());
        assert_eq!(fs::read(dir.join(".mora-progress-v1.json")).unwrap(), b"{");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn partial_source_only_slices_completed_batches() {
        let (dir, store) = make_temp_store("partial-slice");
        seed_test_clip(&dir, "source");
        let source = ClipId::parse("source").unwrap();
        let slice = ClipId::parse("slice").unwrap();
        let mut clip = store.load_clip(&source).unwrap();
        clip.transcript_complete = false;
        clip.transcription = Some(crate::model::Transcription { batch_ms: 2000, completed: vec![0, 2] });
        clip.segments.remove(1);
        clip.segments[0].original_end_ms = 2000;
        fs::write(dir.join("source/segments.json"), serde_json::to_vec(&clip).unwrap()).unwrap();

        assert!(store.slice_subclip(&source, &slice, "Gap", 1, 3).is_err());
        assert!(!store.clip_dir(&slice).exists());
        store.slice_subclip(&source, &slice, "Ready", 1, 1).unwrap();
        let child = store.load_clip(&slice).unwrap();
        assert!(child.transcript_complete && child.transcription.is_none());
        assert_eq!(child.duration_ms, 2000);
        assert_eq!(store.progress(&child).unwrap().summary.total, Some(1));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn slice_subclip_creates_self_contained_rebased_clip() {
        let (dir, store) = make_temp_store("slice");
        seed_test_clip(&dir, "parent-clip");
        let parent_id = ClipId::parse("parent-clip").unwrap();
        let sub_id = ClipId::parse("sub-clip-2-3").unwrap();

        let meta = store
            .slice_subclip(&parent_id, &sub_id, "Sub Clip 2-3", 2, 3)
            .unwrap();
        assert_eq!(meta.id, sub_id);
        assert_eq!(meta.segment_count, 2);
        assert_eq!(meta.blindspot_count, 0);

        let sub = store.load_clip(&sub_id).unwrap();
        assert_eq!(sub.segments.len(), 2);
        assert_eq!(sub.segments[0].id, 1);
        assert_eq!(sub.segments[1].id, 2);
        // Segment timestamps must be re-based near 0 (within the 100ms lead-in padding).
        assert!(sub.segments[0].original_start_ms <= 100);
        assert!(sub.segments[1].original_end_ms <= sub.duration_ms);

        let sub_audio = store.load_audio(&sub_id).unwrap();
        assert_eq!(sub_audio.sample_rate, 16_000);
        assert!(sub_audio.duration_ms() >= 3800);

        // Slicing again into the same ID must fail with AlreadyExists.
        let dup = store.slice_subclip(&parent_id, &sub_id, "Dup", 2, 3);
        assert!(matches!(dup, Err(CoreError::AlreadyExists(_))));

        // Both parent and child appear in list_clips.
        let list = store.list_clips().unwrap();
        assert_eq!(list.clips.len(), 2);
        assert!(list.unreadable.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
