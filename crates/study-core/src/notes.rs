//! A note owns its transcript snapshot and an independent sentence WAV.
//! The hidden directory cannot be a ClipId, so it survives clip removal.

use crate::audio::{encode_wav_16bit, WavAudio};
use crate::context::SentenceContext;
use crate::model::{fnv1a64, ClipDetail, ClipId, CoreError, LoopWindow, Segment};
use crate::store::ClipStore;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewStatus {
    Pending,
    Reviewing,
    Mastered,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerSelection {
    pub text: String,
    pub segment_id: u32,
    pub example: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteAnswer {
    pub question: String,
    pub answer: String,
    // Older notes and questions about the whole sentence have no selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<AnswerSelection>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NoteSaveId {
    time_ms: u64,
    nonce: [u32; 4],
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NoteDraft {
    pub save_id: Option<NoteSaveId>,
    pub selected_text: String,
    pub sentence: Option<String>,
    #[serde(default)]
    pub whole_sentence: bool,
    #[serde(default)]
    pub example: bool,
    pub translation: Option<String>,
    #[serde(default)]
    pub omit_translation: bool,
    #[serde(default)]
    pub explanations: Vec<String>,
    #[serde(default)]
    pub answers: Vec<NoteAnswer>,
    #[serde(default)]
    pub comment: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyNote {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_fingerprint: Option<String>,
    pub clip_id: ClipId,
    pub segment_id: u32,
    pub title: String,
    pub source: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub selected_text: String,
    pub sentence: String,
    pub translation: Option<String>,
    pub comment: String,
    pub status: ReviewStatus,
    #[serde(default)]
    pub example: bool,
    #[serde(default)]
    pub explanations: Vec<String>,
    #[serde(default)]
    pub answers: Vec<NoteAnswer>,
}

// Older clips omit translation. Read only this optional field without changing
// the general Segment schema, and only when the caller has no translation.
fn saved_translation(path: &Path, segment_id: u32, parts: &[Segment]) -> Option<String> {
    #[derive(Deserialize)]
    struct Transcript {
        segments: Vec<Translation>,
    }
    #[derive(Deserialize)]
    struct Translation {
        id: u32,
        translation: Option<String>,
    }
    let transcript: Transcript = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let mut alternatives = std::collections::BTreeSet::new();
    for segment in &transcript.segments {
        let Some(text) = segment
            .translation
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        if segment.id == segment_id {
            return Some(text.to_owned());
        }
        if parts.iter().any(|part| part.id == segment.id) {
            alternatives.insert(text);
        }
    }
    // A translation can be attached to just one part of a split sentence.
    // Never combine distinct translations from neighboring segments.
    match alternatives.len() {
        1 => alternatives.first().map(|text| text.to_string()),
        _ => None,
    }
}

fn valid_id(id: &str) -> bool {
    id.strip_prefix("note-")
        .is_some_and(|digits| digits.len() == 20 && digits.bytes().all(|b| b.is_ascii_digit()))
}

// Reject links both at the directory boundary and for individual files.
fn require_path(path: &Path, expected: fn(&fs::Metadata) -> bool) -> Result<(), CoreError> {
    match path.symlink_metadata() {
        Ok(meta) if expected(&meta) => Ok(()),
        Ok(_) => Err(CoreError::InvalidParameter(
            "unexpected storage entry".into(),
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            Err(CoreError::NotFound("missing study data".into()))
        }
        Err(e) => Err(e.into()),
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let mut file = File::create_new(path)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

fn timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

fn metadata_bytes(note: &StudyNote) -> Result<Vec<u8>, CoreError> {
    serde_json::to_vec_pretty(note).map_err(|e| CoreError::Parse(e.to_string()))
}

// Keep the timestamp-sortable 20-digit filename used by older versions. The
// whole nonce and request identify a retry even after later edits to the note.
fn save_identity(
    id: &ClipId,
    segment_id: u32,
    draft: &NoteDraft,
) -> Result<Option<(String, String)>, CoreError> {
    let Some(save) = &draft.save_id else {
        return Ok(None);
    };
    if save.time_ms >= 100_000_000_000_000 {
        return Err(CoreError::InvalidParameter("invalid note save time".into()));
    }
    let note_id = format!("note-{:014}{:06}", save.time_ms, save.nonce[0] % 1_000_000);
    // The lesson can supply context and translation after the first attempt.
    // An example has no source sentence, so its text is part of the intent.
    let mut intent = draft.clone();
    intent.translation = None;
    if !intent.example {
        intent.sentence = None;
    }
    let bytes = serde_json::to_vec(&(id, segment_id, intent))
        .map_err(|e| CoreError::Parse(e.to_string()))?;
    Ok(Some((note_id, format!("{:016x}", fnv1a64(&bytes)))))
}

fn committed_save(
    root: &Path,
    identity: &Option<(String, String)>,
) -> Result<Option<StudyNote>, CoreError> {
    let Some((id, fingerprint)) = identity else {
        return Ok(None);
    };
    if !root.join(id).try_exists()? {
        return Ok(None);
    }
    let note = read_note(root, id)?;
    if note.save_fingerprint.as_ref() != Some(fingerprint) {
        return Err(CoreError::Conflict(
            "study note save id already used".into(),
        ));
    }
    Ok(Some(note))
}

fn read_note(root: &Path, id: &str) -> Result<StudyNote, CoreError> {
    if !valid_id(id) {
        return Err(CoreError::InvalidParameter("invalid study note id".into()));
    }
    require_path(root, fs::Metadata::is_dir)?;
    let dir = root.join(id);
    require_path(&dir, fs::Metadata::is_dir)?;
    let json = dir.join("note.json");
    require_path(&json, fs::Metadata::is_file)?;
    let note: StudyNote =
        serde_json::from_slice(&fs::read(json)?).map_err(|e| CoreError::Parse(e.to_string()))?;
    if note.id != id || note.start_ms >= note.end_ms {
        return Err(CoreError::Parse("inconsistent study note".into()));
    }
    Ok(note)
}

impl ClipStore {
    fn notes_root(&self) -> PathBuf {
        self.clips_root().join(".study-notes")
    }

    // Serialize only note commits. Audio extraction happens before locking.
    fn lock_notes(&self) -> Result<(PathBuf, File), CoreError> {
        let root = self.notes_root();
        fs::create_dir_all(&root)?;
        require_path(&root, fs::Metadata::is_dir)?;
        let path = root.join(".lock");
        match require_path(&path, fs::Metadata::is_file) {
            Ok(()) | Err(CoreError::NotFound(_)) => (),
            Err(e) => return Err(e),
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        lock.lock()?;
        Ok((root, lock))
    }

    pub fn list_notes(&self) -> Result<Vec<StudyNote>, CoreError> {
        let root = self.notes_root();
        if !root.try_exists()? {
            return Ok(Vec::new());
        }
        require_path(&root, fs::Metadata::is_dir)?;
        let mut notes = Vec::new();
        for entry in fs::read_dir(&root)? {
            // Ignore incomplete writes or a damaged note without hiding its peers.
            if let Ok(note) = read_note(&root, &entry?.file_name().to_string_lossy()) {
                notes.push(note);
            }
        }
        notes.sort_unstable_by(|a, b| b.id.cmp(&a.id));
        Ok(notes)
    }

    fn sentence_wav(&self, id: &ClipId, start_ms: u32, end_ms: u32) -> Result<Vec<u8>, CoreError> {
        require_path(&self.clip_dir(id).join("audio.wav"), fs::Metadata::is_file)?;
        let audio = self.load_window(id, LoopWindow { start_ms, end_ms })?;
        let frame = |ms| u64::from(ms) * u64::from(audio.sample_rate) / 1000;
        if audio.samples.is_empty() || audio.samples.len() as u64 != frame(end_ms) - frame(start_ms) {
            return Err(CoreError::Parse("audio does not cover the sentence".into()));
        }
        Ok(encode_wav_16bit(&audio.samples, audio.sample_rate))
    }

    pub fn context_translation(
        &self,
        clip: &ClipDetail,
        segment_id: u32,
        context: &SentenceContext,
    ) -> Option<String> {
        let path = self.clip_dir(&clip.id).join("segments.json");
        saved_translation(&path, segment_id, clip.segments.get(context.span.clone())?)
    }

    pub fn create_note(
        &self,
        id: &ClipId,
        segment_id: u32,
        selected_text: Option<&str>,
        translation: Option<&str>,
    ) -> Result<StudyNote, CoreError> {
        self.save_note(id, segment_id, NoteDraft {
            selected_text: selected_text.unwrap_or_default().into(),
            whole_sentence: selected_text.is_none(),
            translation: translation.map(str::to_owned),
            ..NoteDraft::default()
        })
    }

    pub fn save_note(
        &self,
        id: &ClipId,
        segment_id: u32,
        draft: NoteDraft,
    ) -> Result<StudyNote, CoreError> {
        let identity = save_identity(id, segment_id, &draft)?;
        // An acknowledged save no longer needs its source or any extraction.
        if let Some(note) = committed_save(&self.notes_root(), &identity)? {
            return Ok(note);
        }
        let clip_dir = self.clip_dir(id);
        require_path(&clip_dir, fs::Metadata::is_dir)?;
        let json = clip_dir.join("segments.json");
        require_path(&json, fs::Metadata::is_file)?;
        let clip = self.load_clip(id)?;
        let context = clip.sentence_context(segment_id)?;
        let sentence = if draft.example {
            draft.sentence.unwrap_or_default()
        } else {
            // A neighboring batch may have completed since this lesson opened.
            if draft.sentence.is_some_and(|s| s != context.sentence) {
                return Err(CoreError::InvalidParameter("sentence changed".into()));
            }
            context.sentence.clone()
        };
        let selected_text = if draft.whole_sentence { &sentence } else { &draft.selected_text }.trim();
        if clip.id != *id || selected_text.is_empty() || !sentence.contains(selected_text) {
            return Err(CoreError::InvalidParameter("selection outside the sentence".into()));
        }
        let start_ms = context.start_ms;
        let end_ms = context.end_ms;
        let translation = if draft.omit_translation {
            None
        } else {
            draft.translation
                .filter(|v| !v.trim().is_empty())
                .map(|v| v.trim().to_owned())
                .or_else(|| {
                    if draft.example { None } else { self.context_translation(&clip, segment_id, &context) }
                })
        };
        let wav = if draft.example {
            None
        } else {
            Some(self.sentence_wav(id, start_ms, end_ms)?)
        };

        let (root, _lock) = self.lock_notes()?;
        // Two copies of the same request may have extracted audio concurrently.
        if let Some(note) = committed_save(&root, &identity)? {
            return Ok(note);
        }
        let (note_id, save_fingerprint) = if let Some((id, fingerprint)) = identity {
            (id, Some(fingerprint))
        } else {
            let mut stamp = timestamp();
            loop {
                let candidate = format!("note-{stamp:020}");
                if !root.join(&candidate).try_exists()? {
                    break (candidate, None);
                }
                stamp += 1;
            }
        };
        let note = StudyNote {
            id: note_id,
            save_fingerprint,
            clip_id: id.clone(),
            segment_id,
            title: clip.title,
            source: clip.source,
            start_ms,
            end_ms,
            selected_text: selected_text.to_owned(),
            sentence,
            translation,
            example: draft.example,
            explanations: draft.explanations,
            answers: draft.answers,
            comment: draft.comment,
            status: ReviewStatus::Pending,
        };

        let stage = root.join(format!(".{}.{}.tmp", note.id, timestamp()));
        fs::create_dir(&stage)?;
        let result = (|| -> Result<(), CoreError> {
            if let Some(bytes) = wav {
                write_new(&stage.join("audio.wav"), &bytes)?;
            }
            write_new(&stage.join("note.json"), &metadata_bytes(&note)?)?;
            fs::rename(&stage, root.join(&note.id))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(stage.join("note.json"));
            let _ = fs::remove_file(stage.join("audio.wav"));
            let _ = fs::remove_dir(stage);
        }
        result?;
        Ok(note)
    }

    pub fn update_note(
        &self,
        note_id: &str,
        comment: Option<&str>,
        status: Option<ReviewStatus>,
    ) -> Result<StudyNote, CoreError> {
        self.update_note_checked(note_id, comment, status, None, None)
    }

    pub fn update_note_checked(
        &self,
        note_id: &str,
        comment: Option<&str>,
        status: Option<ReviewStatus>,
        expected_comment: Option<&str>,
        expected_status: Option<ReviewStatus>,
    ) -> Result<StudyNote, CoreError> {
        if comment.is_none() && status.is_none() {
            return Err(CoreError::InvalidParameter(
                "empty study note update".into(),
            ));
        }
        let (root, _lock) = self.lock_notes()?;
        let mut note = read_note(&root, note_id)?;
        if let Some(comment) = comment {
            // Check and commit under the same lock. Retrying an acknowledged
            // write whose response was lost already has the requested value.
            if comment != note.comment && expected_comment.is_some_and(|old| old != note.comment) {
                return Err(CoreError::Conflict("study note comment changed".into()));
            }
            note.comment = comment.to_owned();
        }
        if let Some(status) = status {
            if status != note.status && expected_status.is_some_and(|old| old != note.status) {
                return Err(CoreError::Conflict("study note status changed".into()));
            }
            note.status = status;
        }
        // A previous interrupted edit must not block the next one.
        let tmp = root.join(format!(".{note_id}.{}.tmp", timestamp()));
        write_new(&tmp, &metadata_bytes(&note)?)?;
        if let Err(error) = fs::rename(&tmp, root.join(note_id).join("note.json")) {
            let _ = fs::remove_file(tmp);
            return Err(error.into());
        }
        Ok(note)
    }

    pub fn delete_note(&self, note_id: &str) -> Result<(), CoreError> {
        let (root, _lock) = self.lock_notes()?;
        let note = read_note(&root, note_id)?;
        let dir = root.join(note_id);
        // Never recursively remove a directory supplied by a client.
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file()
                || !matches!(entry.file_name().to_str(), Some("note.json" | "audio.wav"))
            {
                return Err(CoreError::InvalidParameter(
                    "unexpected study note contents".into(),
                ));
            }
        }
        let removed = root.join(format!(".{note_id}.{}.deleted", timestamp()));
        fs::rename(&dir, &removed)?;
        // Keep the WAV until the last fallible file deletion. A sharing
        // violation (e.g. on Windows) can then be rolled back without audio loss.
        let json = removed.join("note.json");
        if let Err(error) = fs::remove_file(&json) {
            fs::rename(removed, dir)?;
            return Err(error.into());
        }
        if let Err(error) = fs::remove_file(removed.join("audio.wav")) {
            if error.kind() != ErrorKind::NotFound {
                write_new(&json, &metadata_bytes(&note)?)?;
                fs::rename(removed, dir)?;
                return Err(error.into());
            }
        }
        // Both user files are gone. Failure to remove an empty staging
        // directory must not report that the note still exists.
        let _ = fs::remove_dir(removed);
        Ok(())
    }

    pub fn note_audio(&self, note_id: &str) -> Result<Vec<u8>, CoreError> {
        let root = self.notes_root();
        let note = read_note(&root, note_id)?;
        if note.example {
            return Err(CoreError::NotFound("example has no recording".into()));
        }
        let wav = root.join(note_id).join("audio.wav");
        require_path(&wav, fs::Metadata::is_file)?;
        let bytes = fs::read(wav)?;
        let decoded = WavAudio::from_bytes(&bytes)?;
        let frame = |ms| u64::from(ms) * u64::from(decoded.sample_rate) / 1000;
        if decoded.samples.is_empty()
            || decoded.samples.len() as u64 != frame(note.end_ms) - frame(note.start_ms)
        {
            return Err(CoreError::Parse("incomplete sentence audio".into()));
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::sentence_range;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    const HISTORY: &str = "# Blind Spots — Test\n- [auto] **S02** · `WeakForm` · **to** — omitted\n- [manual] **S03** · `Vocabulary` · **late** — 我的注释\n";

    struct Library {
        store: ClipStore,
        id: ClipId,
        wav: Vec<u8>,
    }

    impl Library {
        fn staged() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(1);
            let root = std::env::temp_dir().join(format!(
                "mora-study-notes-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let store = ClipStore::new(root);
            let id = ClipId::parse("only-clip").unwrap();
            let dir = store.clip_dir(&id);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("blindspots.md"), HISTORY).unwrap();
            let detail = serde_json::json!({
                "id": id, "source": "Test feed", "title": "Meeting", "kind": "mock",
                "duration_ms": 4000,
                "segments": [
                    {"id": 1, "original_start_ms": 0, "original_end_ms": 800, "text": "Hello."},
                    {"id": 2, "original_start_ms": 1000, "original_end_ms": 1900, "text": "I was running"},
                    {"id": 3, "original_start_ms": 2000, "original_end_ms": 3000,
                     "text": "late for another meeting.", "translation": "开会要迟到了。"},
                    {"id": 4, "original_start_ms": 3200, "original_end_ms": 4000, "text": "Bye!"}
                ]
            });
            fs::write(dir.join("segments.json"), detail.to_string()).unwrap();
            let samples: Vec<_> = (0..64000).map(|i| (i - 32000) as f32 / 32768.0).collect();
            let wav = encode_wav_16bit(&samples, 16000);
            fs::write(dir.join("audio.wav"), &wav).unwrap();
            Self { store, id, wav }
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(self.store.clips_root()).unwrap();
        }
    }

    #[test]
    fn coach_and_notes_share_context_without_crossing_a_transcript_gap() {
        let lib = Library::staged();
        let mut clip = lib.store.load_clip(&lib.id).unwrap();
        clip.segments[1].id = 900;
        let first = clip.sentence_context(900).unwrap();
        assert_eq!(first.sentence, "I was running late for another meeting.");
        assert_eq!((first.start_ms, first.end_ms), (1000, 3000));
        assert_eq!(first.previous.as_deref(), Some("Hello."));
        assert_eq!(first.next.as_deref(), Some("Bye!"));
        assert_eq!(first, clip.sentence_context(3).unwrap());

        clip.transcript_complete = false;
        clip.segments[2].original_start_ms = 180_000;
        clip.segments[2].original_end_ms = 181_000;
        clip.segments.truncate(3);
        let incomplete = clip.sentence_context(900).unwrap();
        assert_eq!(incomplete.next, None);
        assert_eq!(incomplete.sentence, "I was running");
        assert_eq!(clip.sentence_context(3).unwrap().previous, None);
    }

    #[test]
    fn saved_sentence_survives_removing_the_last_clip_and_reopening() {
        let lib = Library::staged();
        let store = &lib.store;
        let clip = store.clip_dir(&lib.id);
        assert!(store.list_notes().unwrap().is_empty());
        let a = store
            .create_note(&lib.id, 2, Some(" running "), None)
            .unwrap();
        let b = store.create_note(&lib.id, 3, Some("late"), None).unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(a.selected_text, "running");
        assert_eq!(a.sentence, "I was running late for another meeting.");
        assert_eq!(a.sentence, b.sentence);
        assert_eq!((a.start_ms, a.end_ms), (1000, 3000));
        assert_eq!((&*a.source, &*a.title), ("Test feed", "Meeting"));
        assert_eq!(a.translation, b.translation);
        assert_eq!(b.translation.as_deref(), Some("开会要迟到了。"));
        assert_eq!(a.status, ReviewStatus::Pending);
        let edited = store
            .update_note(&a.id, Some("表达\n例句"), Some(ReviewStatus::Reviewing))
            .unwrap();
        assert_eq!(
            fs::read(clip.join("blindspots.md")).unwrap(),
            HISTORY.as_bytes()
        );
        fs::remove_dir_all(clip).unwrap();

        let reopened = ClipStore::new(store.clips_root());
        assert!(matches!(
            reopened.load_clip(&lib.id),
            Err(CoreError::NotFound(_))
        ));
        assert_eq!(reopened.list_notes().unwrap(), [b.clone(), edited.clone()]);
        let excerpt = reopened.note_audio(&a.id).unwrap();
        assert_eq!(&excerpt[44..], &lib.wav[44 + 32000..44 + 96000]);
        let mastered = reopened
            .update_note(&a.id, Some("表达\n例句"), Some(ReviewStatus::Mastered))
            .unwrap();
        assert_eq!(mastered.comment, "表达\n例句");
        assert_eq!(mastered.status, ReviewStatus::Mastered);
        reopened.delete_note(&a.id).unwrap();
        assert!(!reopened.notes_root().join(&a.id).exists());
        assert_eq!(reopened.list_notes().unwrap(), [b.clone()]);
        assert_eq!(reopened.note_audio(&b.id).unwrap(), excerpt);
    }

    #[test]
    fn only_absent_selection_defaults_to_the_full_sentence() {
        let lib = Library::staged();
        let selected = lib
            .store
            .create_note(&lib.id, 2, Some("I was running"), None)
            .unwrap();
        let full = lib.store.create_note(&lib.id, 2, None, None).unwrap();
        assert_eq!(selected.selected_text, "I was running");
        assert_eq!(
            full.selected_text,
            "I was running late for another meeting."
        );
        assert_eq!(selected.sentence, full.sentence);
        assert_eq!(
            lib.store.note_audio(&selected.id).unwrap(),
            lib.store.note_audio(&full.id).unwrap()
        );
    }

    #[test]
    fn only_unambiguous_translations_are_reused_within_a_sentence() {
        let lib = Library::staged();
        let store = &lib.store;
        let original = store.create_note(&lib.id, 1, None, None).unwrap();
        assert_eq!(original.translation, None);

        let path = store.clip_dir(&lib.id).join("segments.json");
        let mut clip: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        clip["segments"][0]["text"] = "Yesterday,".into();
        clip["segments"][0]["translation"] = "昨天".into();
        fs::write(&path, clip.to_string()).unwrap();
        let missing = store.create_note(&lib.id, 2, None, None).unwrap();
        assert_eq!(missing.translation, None);
        let own = store.create_note(&lib.id, 1, None, None).unwrap();
        assert_eq!(own.translation.as_deref(), Some("昨天"));

        clip["segments"][0]["translation"] = "开会要迟到了。".into();
        fs::write(&path, clip.to_string()).unwrap();
        let repeated = store.create_note(&lib.id, 2, None, None).unwrap();
        assert_eq!(repeated.translation.as_deref(), Some("开会要迟到了。"));
    }

    #[test]
    fn chosen_answers_and_examples_survive_without_a_source_or_coach() {
        let lib = Library::staged();
        let store = &lib.store;
        let draft = NoteDraft {
            selected_text: "running late".into(),
            omit_translation: true,
            explanations: vec!["快迟到了".into()],
            answers: vec![NoteAnswer {
                question: "跑步？".into(),
                answer: "表示迟到。".into(),
                selection: Some(AnswerSelection {
                    text: "running".into(),
                    segment_id: 2,
                    example: false,
                }),
            }],
            comment: "记住搭配".into(),
            ..NoteDraft::default()
        };
        let saved = store.save_note(&lib.id, 2, draft.clone()).unwrap();
        assert_eq!(saved.translation, None);
        assert_eq!(saved.explanations, draft.explanations);
        assert_eq!(saved.answers, draft.answers);
        assert_eq!(saved.comment, draft.comment);
        let mut another = NoteDraft { sentence: Some("We are running late.".into()), ..draft };
        assert!(store.save_note(&lib.id, 2, another.clone()).is_err());
        another.example = true;
        let example = store.save_note(&lib.id, 2, another).unwrap();
        assert!(!store.notes_root().join(&example.id).join("audio.wav").exists());
        fs::remove_dir_all(store.clip_dir(&lib.id)).unwrap();
        let reopened = ClipStore::new(store.clips_root());
        assert_eq!(reopened.list_notes().unwrap(), [example.clone(), saved.clone()]);
        assert!(reopened.note_audio(&saved.id).is_ok());
        assert!(reopened.note_audio(&example.id).is_err());
        reopened.delete_note(&example.id).unwrap();
    }

    #[test]
    fn retries_ignore_late_context_but_keep_the_example_sentence() {
        let lib = Library::staged();
        let mut draft = NoteDraft {
            selected_text: "running".into(),
            save_id: Some(NoteSaveId { time_ms: 1729000000000, nonce: [1, 2, 3, 4] }),
            ..NoteDraft::default()
        };
        let save = |draft: &NoteDraft| lib.store.save_note(&lib.id, 2, draft.clone());
        let first = save(&draft).unwrap();
        draft.sentence = Some(first.sentence.clone());
        assert_eq!(save(&draft).unwrap(), first);
        assert_eq!(lib.store.list_notes().unwrap(), [first]);

        draft.example = true;
        draft.save_id.as_mut().unwrap().nonce[0] += 1;
        save(&draft).unwrap();
        draft.sentence = Some("We are running late.".into());
        assert!(matches!(save(&draft), Err(CoreError::Conflict(_))));
    }

    #[test]
    fn retries_find_one_committed_note_after_concurrent_saves_edits_and_restart() {
        let lib = Library::staged();
        let draft = |nonce| {
            serde_json::from_value::<NoteDraft>(serde_json::json!({
                "selected_text": "running", "comment": "original",
                "save_id": { "time_ms": 1729000000000_u64, "nonce": [nonce, 2, 3, 4] }
            }))
            .unwrap()
        };
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    let other = ClipStore::new(lib.store.clips_root());
                    other.save_note(&lib.id, 2, draft(1)).unwrap();
                });
            }
        });
        let notes = lib.store.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        let first = &notes[0];
        let mut late = draft(1);
        late.translation = Some("A late translation".into());
        assert_eq!(
            lib.store.save_note(&lib.id, 2, late.clone()).unwrap(),
            *first
        );
        late.omit_translation = true;
        assert!(matches!(
            lib.store.save_note(&lib.id, 2, late),
            Err(CoreError::Conflict(_))
        ));
        let audio = lib.store.note_audio(&first.id).unwrap();
        let second = lib.store.save_note(&lib.id, 2, draft(2)).unwrap();
        assert_ne!(first.id, second.id);
        let mut different = draft(1);
        different.comment = "an unrelated save".into();
        assert!(matches!(
            lib.store.save_note(&lib.id, 2, different),
            Err(CoreError::Conflict(_))
        ));

        let edited = lib
            .store
            .update_note(&first.id, Some("reviewed"), None)
            .unwrap();
        fs::remove_dir_all(lib.store.clip_dir(&lib.id)).unwrap();
        let reopened = ClipStore::new(lib.store.clips_root());
        assert_eq!(reopened.save_note(&lib.id, 2, draft(1)).unwrap(), edited);
        assert_eq!(reopened.note_audio(&first.id).unwrap(), audio);
        assert_eq!(reopened.list_notes().unwrap().len(), 2);
    }

    #[test]
    fn stale_status_prevents_partial_writes_and_accepts_identical_retries() {
        use ReviewStatus::{Mastered, Pending, Reviewing};
        let lib = Library::staged();
        let note = lib.store.create_note(&lib.id, 2, None, None).unwrap();
        let edit = |status, comment| {
            lib.store
                .update_note_checked(&note.id, comment, Some(status), Some(""), Some(Pending))
        };
        let current = edit(Mastered, None).unwrap();
        assert!(matches!(
            edit(Reviewing, Some("peer")),
            Err(CoreError::Conflict(_))
        ));
        assert_eq!(
            lib.store.list_notes().unwrap(),
            std::slice::from_ref(&current)
        );
        assert_eq!(edit(Mastered, None).unwrap(), current);
    }

    #[test]
    fn partial_updates_preserve_the_other_windows_changes() {
        let lib = Library::staged();
        let other = ClipStore::new(lib.store.clips_root());
        let note = lib.store.create_note(&lib.id, 2, None, None).unwrap();
        assert!(other.update_note(&note.id, None, None).is_err());
        lib.store
            .update_note(&note.id, Some("新评论"), None)
            .unwrap();
        let reviewed = other
            .update_note(&note.id, None, Some(ReviewStatus::Mastered))
            .unwrap();
        assert_eq!(reviewed.comment, "新评论");
        let cleared = lib.store.update_note(&note.id, Some(""), None).unwrap();
        assert!(cleared.comment.is_empty());
        assert_eq!(cleared.status, ReviewStatus::Mastered);
        assert_eq!(other.list_notes().unwrap(), [cleared]);
    }

    #[test]
    fn invalid_input_or_incomplete_audio_never_publishes_a_note() {
        let lib = Library::staged();
        let store = &lib.store;
        assert!(store
            .create_note(&lib.id, 99, Some("running"), None)
            .is_err());
        for wrong in ["", " ", "unrelated"] {
            assert!(store.create_note(&lib.id, 2, Some(wrong), None).is_err());
        }
        let wav = store.clip_dir(&lib.id).join("audio.wav");
        fs::remove_file(&wav).unwrap();
        assert!(store
            .create_note(&lib.id, 2, Some("running"), None)
            .is_err());
        for bytes in [&b"bad"[..], &lib.wav[..44 + 95998]] {
            fs::write(&wav, bytes).unwrap();
            assert!(store
                .create_note(&lib.id, 2, Some("running"), None)
                .is_err());
        }
        assert!(store.list_notes().unwrap().is_empty());
    }

    #[test]
    fn damaged_or_unexpected_files_do_not_hide_or_delete_other_data() {
        let lib = Library::staged();
        let store = &lib.store;
        let a = store.create_note(&lib.id, 1, Some("Hello"), None).unwrap();
        let b = store
            .create_note(&lib.id, 3, Some("late"), Some("迟到"))
            .unwrap();
        assert_eq!(b.translation.as_deref(), Some("迟到"));
        for bad in ["..", "../only-clip", "note-1", &format!("{}/..", a.id)] {
            assert!(store.note_audio(bad).is_err());
            assert!(store
                .update_note(bad, Some(""), Some(ReviewStatus::Pending))
                .is_err());
            assert!(store.delete_note(bad).is_err());
        }
        let dir = store.notes_root().join(&a.id);
        fs::write(dir.join("other"), "keep").unwrap();
        assert!(store.delete_note(&a.id).is_err());
        assert!(dir.join("other").exists());
        fs::write(dir.join("audio.wav"), &lib.wav[..50]).unwrap();
        assert!(store.note_audio(&a.id).is_err());
        fs::remove_file(dir.join("audio.wav")).unwrap();
        assert!(store.note_audio(&a.id).is_err());
        assert!(store.list_notes().unwrap().contains(&a));
        fs::write(dir.join("note.json"), "{").unwrap();
        assert_eq!(store.list_notes().unwrap(), [b]);
    }

    #[test]
    fn stale_edits_do_not_block_the_next_update_or_change_the_list() {
        let lib = Library::staged();
        let store = &lib.store;
        let note = store.create_note(&lib.id, 1, Some("Hello"), None).unwrap();
        let tmp = store.notes_root().join(format!(".{}.123.tmp", note.id));
        fs::write(&tmp, "interrupted").unwrap();
        let edited = store
            .update_note(&note.id, Some("done"), Some(ReviewStatus::Reviewing))
            .unwrap();
        assert_eq!(store.list_notes().unwrap(), [edited]);
        assert_eq!(fs::read(tmp).unwrap(), b"interrupted");
    }

    #[test]
    fn unpunctuated_transcripts_have_bounded_excerpts_and_respect_silence() {
        let mut segments: Vec<_> = (0..120)
            .map(|id| Segment {
                revision: 0,
                id,
                text: "still talking".into(),
                original_start_ms: id * 1000,
                original_end_ms: (id + 1) * 1000,
                padded_start_ms: 0,
                padded_end_ms: 0,
            })
            .collect();
        assert_eq!(sentence_range(&segments, 0).len(), 30);
        segments[1].original_end_ms = 1150;
        assert_eq!(sentence_range(&segments, 0).len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_notes_and_source_audio() {
        use std::os::unix::fs::symlink;
        let lib = Library::staged();
        let store = &lib.store;
        let note = store.create_note(&lib.id, 1, Some("Hello"), None).unwrap();
        let dir = store.notes_root().join(&note.id);
        let foreign = store.clips_root().join("foreign");
        fs::rename(&dir, &foreign).unwrap();
        symlink(&foreign, &dir).unwrap();
        assert!(store.note_audio(&note.id).is_err());
        assert!(store.delete_note(&note.id).is_err());
        assert!(store
            .update_note(&note.id, Some(""), Some(ReviewStatus::Mastered))
            .is_err());
        let audio = store.clip_dir(&lib.id).join("audio.wav");
        fs::remove_file(&audio).unwrap();
        symlink(foreign.join("audio.wav"), audio).unwrap();
        assert!(store.create_note(&lib.id, 1, Some("Hello"), None).is_err());
        assert!(foreign.join("note.json").exists());
    }

    #[test]
    fn concurrent_saves_and_edits_keep_whole_independent_records() {
        let lib = Library::staged();
        let store = &lib.store;
        let a = store
            .create_note(&lib.id, 2, Some("running"), None)
            .unwrap();
        thread::scope(|scope| {
            for i in 0..8 {
                let id = &lib.id;
                let note_id = &a.id;
                scope.spawn(move || {
                    let other = ClipStore::new(store.clips_root());
                    other.create_note(id, 2, Some("running"), None).unwrap();
                    let status = if i % 2 == 0 {
                        ReviewStatus::Reviewing
                    } else {
                        ReviewStatus::Mastered
                    };
                    other
                        .update_note(note_id, Some(&i.to_string()), Some(status))
                        .unwrap();
                });
            }
        });
        let notes = store.list_notes().unwrap();
        assert_eq!(notes.len(), 9);
        let updated = notes.iter().find(|note| note.id == a.id).unwrap();
        let i: u32 = updated.comment.parse().unwrap();
        assert_eq!(updated.status == ReviewStatus::Reviewing, i % 2 == 0);
        for note in notes.iter().filter(|note| note.id != a.id) {
            assert_eq!(note.status, ReviewStatus::Pending);
            assert!(note.comment.is_empty());
        }
    }
}
