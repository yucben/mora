//! Completion belongs to a version of a sentence, independently of the clip
//! used to reach it. Keep only opaque keys and manual marks outside clip folders.
use super::{trash, ClipDetail, ClipId, ClipStore, CoreError, File, Ordering, TMP_SEQ, TRASH_MARKER};
use crate::model::{fnv1a64, ProgressSummary, Segment, SegmentOrigin, StudyStage};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

#[derive(Serialize, Deserialize)]
struct Practiced {
    segment: Segment,
    words: Vec<crate::model::TimedWord>,
}

// A single sidecar shares the Trash lock and atomic writer with progress.
// The worker reads the next priority without modifying the learner's versions.
pub(super) const PRACTICE: &str = ".mora-practice-v1.json";

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Practice {
    mora_practice_v1: BTreeMap<String, Practiced>,
    priority_ms: Option<u32>,
}

fn read_practice(path: &Path) -> Result<Practice, CoreError> {
    if !path.symlink_metadata()?.is_file() {
        return Err(CoreError::InvalidParameter("invalid practice file".into()));
    }
    serde_json::from_slice(&fs::read(path)?).map_err(|e| CoreError::Parse(e.to_string()))
}

pub(super) fn recognized(path: &Path) -> bool {
    read_practice(path).is_ok()
}

const MARKS: &str = ".mora-progress-v1.json";
type Marks = BTreeMap<String, BTreeSet<StudyStage>>;

#[derive(Serialize)]
pub struct ClipProgress {
    #[serde(flatten)]
    pub summary: ProgressSummary,
    // One key per segment in transcript order, even for duplicate segments.
    pub keys: Vec<String>,
    marks: Marks,
}

fn legacy_slice(clip: &ClipDetail) -> bool {
    clip.origin.as_ref().is_none_or(|o| o.source_id.trim().is_empty())
        && clip.source.contains(" (slice S") && clip.source.ends_with(')')
}

fn key(origin: &SegmentOrigin, segment: &Segment) -> String {
    let base = u64::from(origin.offset_ms);
    let identity = serde_json::to_vec(&(
        &origin.source_id,
        base + u64::from(segment.original_start_ms),
        base + u64::from(segment.original_end_ms),
        &segment.text,
        segment.revision,
    ))
    .expect("serializable segment identity");
    format!("{:016x}", fnv1a64(&identity))
}

impl ClipStore {
    pub(super) fn segment_origin(&self, clip: &ClipDetail) -> SegmentOrigin {
        if let Some(origin) = clip.origin.as_ref().filter(|o| !o.source_id.trim().is_empty()) {
            return origin.clone();
        }
        // Old slices recorded just a descriptive suffix. Only trust a unique
        // matching parent with the same text and exact relative boundaries.
        if let Some((parent, offset)) = self.legacy_parent(clip) {
            let mut origin = self.segment_origin(&parent);
            if let Some(start) = origin.offset_ms.checked_add(offset) {
                origin.offset_ms = start;
                return origin;
            }
        }
        SegmentOrigin {
            source_id: format!("clip:{}:{}", clip.id, clip.source),
            offset_ms: 0,
        }
    }

    fn legacy_parent(&self, child: &ClipDetail) -> Option<(ClipDetail, u32)> {
        let (source, range) = child.source.strip_suffix(')')?.rsplit_once(" (slice S")?;
        let (start, end) = range.split_once("-S")?;
        let start = start.parse().ok()?;
        let end = end.parse().ok()?;
        let mut matches = fs::read_dir(self.clips_root()).ok()?.filter_map(|entry| {
            let id = ClipId::parse(entry.ok()?.file_name().to_str()?).ok()?;
            if id == child.id {
                return None;
            }
            // Trashing the parent must leave the slice usable.
            let parent = self.read_clip(&id).ok()?;
            if parent.id != id || parent.source != source || parent.kind != child.kind {
                return None;
            }
            let from = parent.segment_index(start).ok()?;
            let to = parent.segment_index(end).ok()?;
            let original = parent.segments.get(from..=to)?;
            let offset = original.first()?.original_start_ms
                .checked_sub(child.segments.first()?.original_start_ms)?;
            if original.len() != child.segments.len()
                || original.iter().zip(&child.segments).any(|(a, b)| {
                    a.text != b.text || a.revision != b.revision
                        || a.original_start_ms.checked_sub(offset) != Some(b.original_start_ms)
                        || a.original_end_ms.checked_sub(offset) != Some(b.original_end_ms)
                })
            {
                return None;
            }
            Some((parent, offset))
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    // Call under the exclusive Trash lock. Keep the mapping with its clip
    // so deleting and reusing the directory cannot resurrect an old origin.
    fn pin_origin(&self, clip: &ClipDetail, origin: &SegmentOrigin) -> Result<(), CoreError> {
        let dir = self.clip_dir(&clip.id);
        let path = dir.join("segments.json");
        if !trash::directory(&dir)? || dir.join(TRASH_MARKER).try_exists()? {
            return Err(CoreError::NotFound(format!("clip '{}'", clip.id)));
        }
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.permissions().readonly() {
            return Err(CoreError::InvalidParameter("cannot update clip".into()));
        }
        let raw = fs::read(&path)?;
        let current: ClipDetail = serde_json::from_slice(&raw)
            .map_err(|e| CoreError::Parse(e.to_string()))?;
        if current != *clip {
            return Err(CoreError::InvalidParameter("clip changed".into()));
        }
        // Preserve fields from newer importers that ClipDetail doesn't model.
        let mut json: serde_json::Value = serde_json::from_slice(&raw)
            .map_err(|e| CoreError::Parse(e.to_string()))?;
        json["origin"] = serde_json::json!(origin);
        let bytes = serde_json::to_vec_pretty(&json).map_err(|e| CoreError::Parse(e.to_string()))?;
        self.write_progress_file(&path, &bytes)
    }

    pub(super) fn write_progress_file(&self, path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self.clips_root().join(format!("{MARKS}.tmp.{}.{seq}", std::process::id()));
        let mut file = File::create_new(&tmp)?;
        let result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(err) = result.and_then(|_| fs::rename(&tmp, path)) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
        Ok(())
    }

    pub(super) fn read_marks(&self) -> Result<Marks, CoreError> {
        let path = self.clips_root().join(MARKS);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => {
                serde_json::from_slice(&fs::read(path)?).map_err(|e| CoreError::Parse(e.to_string()))
            }
            Ok(_) => Err(CoreError::InvalidParameter("invalid progress file".into())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Marks::new()),
            Err(e) => Err(e.into()),
        }
    }

    pub(super) fn progress_for(&self, clip: &ClipDetail, saved: &Marks) -> ClipProgress {
        let origin = self.segment_origin(clip);
        let progress = Self::summarize(clip, saved, &origin);
        // Only persist an inferred link once it actually supplies a mark.
        // A read-only library can still show the existing progress.
        if legacy_slice(clip) && !progress.marks.is_empty() {
            if let Ok(lock) = self.trash_lock_file() {
                if lock.lock().is_ok() && self.segment_origin(clip) == origin {
                    let _ = self.pin_origin(clip, &origin);
                }
            }
        }
        progress
    }

    fn summarize(clip: &ClipDetail, saved: &Marks, origin: &SegmentOrigin) -> ClipProgress {
        let keys: Vec<_> = clip.segments.iter().map(|s| key(origin, s)).collect();
        let unique: BTreeSet<_> = keys.iter().collect();
        let marks: Marks = unique.iter()
            .filter_map(|&k| saved.get(k).map(|v| (k.clone(), v.clone())))
            .collect();
        let count = |stage| marks.values().filter(|set| set.contains(&stage)).count();
        let summary = ProgressSummary {
            total: clip.transcript_complete.then_some(unique.len()),
            blind_dictation: count(StudyStage::BlindDictation),
            deep_understanding: count(StudyStage::DeepUnderstanding),
            extreme_recitation: count(StudyStage::ExtremeRecitation),
        };
        ClipProgress { summary, keys, marks }
    }

    pub fn progress(&self, clip: &ClipDetail) -> Result<ClipProgress, CoreError> {
        Ok(self.progress_for(clip, &self.read_marks()?))
    }

    fn practice(&self, id: &ClipId) -> Result<Practice, CoreError> {
        let dir = self.clip_dir(id);
        if !trash::directory(&dir)? {
            return Err(CoreError::NotFound(format!("clip '{id}'")));
        }
        let path = dir.join(PRACTICE);
        match path.symlink_metadata() {
            Ok(_) => read_practice(&path),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Practice::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn save_practice(&self, id: &ClipId, practice: &Practice) -> Result<(), CoreError> {
        let bytes = serde_json::to_vec(practice).map_err(|e| CoreError::Parse(e.to_string()))?;
        self.write_progress_file(&self.clip_dir(id).join(PRACTICE), &bytes)
    }

    pub fn prioritize_transcription(&self, id: &ClipId, ms: u32) -> Result<(), CoreError> {
        let lock = self.trash_lock_file()?;
        lock.lock()?;
        let clip = self.load_clip(id)?;
        if clip.id != *id || clip.transcription.is_none() || ms >= clip.duration_ms {
            return Err(CoreError::InvalidParameter("invalid transcription position".into()));
        }
        let mut practice = self.practice(id)?;
        practice.priority_ms = Some(ms);
        self.save_practice(id, &practice)
    }

    // A later punctuation pass can split a practiced sentence. Restore only
    // that exact span and source, leaving new neighboring speech untouched.
    pub(super) fn restore_practiced(&self, clip: &mut ClipDetail) {
        // An unreadable or unrelated file must not hide a playable source.
        let Ok(practice) = self.practice(&clip.id) else { return };
        if practice.mora_practice_v1.is_empty() {
            return;
        }
        let origin = self.segment_origin(clip);
        for (expected, previous) in practice.mora_practice_v1 {
            let old = previous.segment;
            let (start, end) = (old.original_start_ms, old.original_end_ms);
            let from = clip.segments.partition_point(|s| s.original_start_ms < start);
            let to = clip.segments.partition_point(|s| s.original_start_ms < end);
            if from >= to || clip.segments[from].original_start_ms != start
                || clip.segments[to - 1].original_end_ms != end
                || (to == from + 1 && clip.segments[from] == old)
                || key(&origin, &old) != expected
            {
                continue;
            }
            // A renumbering may have given the old number to another sentence.
            let id = clip.segments[from].id;
            clip.segments.splice(from..to, [Segment { id, ..old }]);
            let a = clip.words.partition_point(|w| w.start_ms < start);
            let b = clip.words.partition_point(|w| w.start_ms < end);
            clip.words.splice(a..b, previous.words);
        }
    }

    pub fn remember_practice(&self, id: &ClipId, expected: &str) -> Result<(), CoreError> {
        let lock = self.trash_lock_file()?;
        lock.lock()?;
        let clip = self.load_clip(id)?;
        self.pin_practice(&clip, id, &self.segment_origin(&clip), expected)
    }

    fn pin_practice(
        &self, clip: &ClipDetail, id: &ClipId, origin: &SegmentOrigin, expected: &str,
    ) -> Result<(), CoreError> {
        let segment = clip.segments.iter().find(|s| clip.id == *id && key(origin, s) == expected)
            .ok_or_else(|| CoreError::InvalidParameter("segment changed".into()))?;
        if clip.transcription.is_none() {
            return Ok(());
        }
        let mut practice = self.practice(id)?;
        if practice.mora_practice_v1.contains_key(expected) {
            return Ok(());
        }
        let words = clip.words.iter().filter(|w| w.start_ms >= segment.original_start_ms
            && w.start_ms < segment.original_end_ms).cloned().collect();
        practice.mora_practice_v1.insert(expected.to_owned(), Practiced { segment: segment.clone(), words });
        self.save_practice(id, &practice)
    }

    pub fn set_complete(
        &self,
        id: &ClipId,
        expected: &str,
        stage: StudyStage,
        complete: bool,
    ) -> Result<ClipProgress, CoreError> {
        if stage == StudyStage::SelectClip {
            return Err(CoreError::InvalidParameter("expected a practice stage".into()));
        }
        // Serialize updates across windows and exclude Trash changes.
        let lock = self.trash_lock_file()?;
        lock.lock()?;
        let clip = self.load_clip(id)?;
        let origin = self.segment_origin(&clip);
        self.pin_practice(&clip, id, &origin, expected)?;
        let mut marks = self.read_marks()?;
        let stages = marks.entry(expected.to_owned()).or_default();
        let changed = if complete {
            stages.insert(stage)
        } else {
            stages.remove(&stage)
        };
        if stages.is_empty() {
            marks.remove(expected);
        }
        if complete && legacy_slice(&clip) {
            self.pin_origin(&clip, &origin)?;
        }
        if changed {
            let bytes = serde_json::to_vec(&marks).map_err(|e| CoreError::Parse(e.to_string()))?;
            self.write_progress_file(&self.clips_root().join(MARKS), &bytes)?;
        }
        Ok(Self::summarize(&clip, &marks, &origin))
    }
}
