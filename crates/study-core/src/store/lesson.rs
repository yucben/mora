//! Offline explanations are immutable. Only a complete, marked lesson whose
//! key matches its filename belongs to Mora, even when clearing Trash.
use super::{trash, ClipId, ClipStore, CoreError};
use crate::context::SentenceContext;
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

// Room for the 512 KiB gateway response and the local envelope.
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Explanation {
    pub translation: String,
    meaning: String,
    #[serde(default)]
    culture: String,
    structure: String,
    pub examples: Vec<String>,
    variation: String,
    pronunciation: String,
}

impl Explanation {
    pub fn sections(&self) -> [&str; 5] {
        [
            &self.meaning,
            &self.culture,
            &self.structure,
            &self.variation,
            &self.pronunciation,
        ]
    }

    pub fn valid(&self) -> bool {
        (1..=2).contains(&self.examples.len())
            && [
                &self.translation,
                &self.meaning,
                &self.structure,
                &self.variation,
                &self.pronunciation,
            ]
            .into_iter()
            .chain(&self.examples)
            .all(|s| !s.trim().is_empty())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lesson {
    mora_lesson_v1: String,
    explanation: Explanation,
}

fn invalid() -> CoreError {
    CoreError::InvalidParameter("invalid lesson cache".into())
}

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn read(path: &Path) -> Result<Option<Explanation>, CoreError> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !trash::ordinary(&meta) || !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(invalid());
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err(invalid());
    }
    let lesson: Lesson = serde_json::from_slice(&fs::read(path)?).map_err(|_| invalid())?;
    let key = lesson.mora_lesson_v1;
    if !valid_key(&key)
        || !path.ends_with(format!(".lesson-{key}.json"))
        || !lesson.explanation.valid()
    {
        return Err(invalid());
    }
    Ok(Some(lesson.explanation))
}

pub(super) fn recognized(path: &Path) -> bool {
    matches!(read(path), Ok(Some(_)))
}

pub struct LessonCache<'a> {
    store: &'a ClipStore,
    id: &'a ClipId,
    key: &'a str,
    audio: fs::Metadata,
}

impl ClipStore {
    pub fn lesson_cache<'a>(
        &'a self,
        id: &'a ClipId,
        key: &'a str,
    ) -> Result<LessonCache<'a>, CoreError> {
        if !valid_key(key) {
            return Err(invalid());
        }
        let audio = self.clip_dir(id).join("audio.wav").symlink_metadata()?;
        Ok(LessonCache {
            store: self,
            id,
            key,
            audio,
        })
    }
}

impl LessonCache<'_> {
    pub fn load(&self) -> Result<Option<Explanation>, CoreError> {
        let dir = self.store.clip_dir(self.id);
        if !trash::directory(self.store.clips_root())? || !trash::directory(&dir)? {
            return Err(invalid());
        }
        read(&dir.join(format!(".lesson-{}.json", self.key)))
    }

    pub fn save(
        &self,
        seg_id: u32,
        context: &SentenceContext,
        explanation: Explanation,
    ) -> Result<(), CoreError> {
        // Never hold the Trash lock during a gateway request. The original
        // clip may have been trashed, replaced or retranscribed in the interim.
        let lock = self.store.trash_lock_file()?;
        lock.lock()?;
        let clip = self.store.load_transcription_source(self.id)?;
        let dir = self.store.clip_dir(self.id);
        let audio = dir.join("audio.wav").symlink_metadata()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (audio.dev(), audio.ino()) != (self.audio.dev(), self.audio.ino()) {
                return Err(invalid());
            }
        }
        if clip.id != *self.id
            // Match the serialized lesson key. Backfilling earlier batches
            // moves the private segment indices without changing the lesson.
            || serde_json::json!(clip.sentence_context(seg_id)?) != serde_json::json!(context)
            || audio.modified()? != self.audio.modified()?
            || audio.created().ok() != self.audio.created().ok()
            || !explanation.valid()
        {
            return Err(invalid());
        }
        if self.load()?.is_some() {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&Lesson {
            mora_lesson_v1: self.key.into(),
            explanation,
        })
        .map_err(|_| invalid())?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        self.store
            .write_progress_file(&dir.join(format!(".lesson-{}.json", self.key)), &bytes)
    }
}
