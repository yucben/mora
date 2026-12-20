//! Serialize Trash changes across host instances sharing the same library.
//! Only paths discovered on disk under a validated clip ID can be removed.
use super::{ClipId, ClipStore, CoreError, WavAudio, TRASH_MARKER};
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::ErrorKind;
use std::path::Path;

#[derive(serde::Serialize)]
pub struct TrashedClip {
    pub id: ClipId,
    pub library_key: String,
    pub token: String,
    pub title: String,
    pub bytes: u64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrashItem {
    pub id: ClipId,
    pub token: String,
}

fn unexpected() -> CoreError {
    CoreError::InvalidParameter("unexpected trash entry".into())
}

// symlink_metadata doesn't follow symlinks. Also reject Windows junctions.
pub(super) fn ordinary(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.is_symlink()
}

pub(super) fn directory(path: &Path) -> Result<bool, CoreError> {
    match path.symlink_metadata() {
        Ok(meta) if ordinary(&meta) && meta.is_dir() => Ok(true),
        Ok(_) => Err(unexpected()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn nonce() -> String {
    format!("{:016x}", RandomState::new().hash_one(()))
}

// The filename is the identity, so publishing it requires just one create_new.
// Older releases only created the empty directory. A restored legacy clip
// always receives a fresh, non-legacy token when it returns to Trash.
fn marker_token(marker: &Path) -> Result<String, CoreError> {
    let mut entries = fs::read_dir(marker)?;
    let Some(file) = entries.next().transpose()? else {
        let meta = marker.symlink_metadata()?;
        let stamp = meta.modified()?.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        return Ok(format!("legacy-{:x}", stamp.as_nanos()));
    };
    let name = file.file_name().into_string().map_err(|_| unexpected())?;
    let meta = file.path().symlink_metadata()?;
    let valid = name.strip_prefix("token-").is_some_and(|s| {
        s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit())
    });
    if !valid || !ordinary(&meta) || !meta.is_file() || meta.len() != 0 || entries.next().is_some() {
        return Err(unexpected());
    }
    Ok(name)
}

fn trash_token(marker: &Path, library_key: &str) -> Result<Option<String>, CoreError> {
    if !directory(marker)? {
        return Ok(None);
    }
    Ok(Some(format!("{library_key}:{}", marker_token(marker)?)))
}

fn remove_marker(marker: &Path) -> Result<(), CoreError> {
    let token = marker_token(marker)?;
    if token.starts_with("token-") {
        fs::remove_file(marker.join(token))?;
    }
    fs::remove_dir(marker)?;
    Ok(())
}

impl ClipStore {
    pub(super) fn trash_lock_file(&self) -> Result<File, CoreError> {
        if !directory(self.clips_root())? {
            return Err(CoreError::NotFound("library".into()));
        }
        let path = self.clips_root().join(".mora-trash.lock");
        match path.symlink_metadata() {
            Ok(meta) if ordinary(&meta) && meta.is_file() => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Ok(_) => return Err(unexpected()),
            Err(e) => return Err(e.into()),
        }
        Ok(OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?)
    }

    pub fn set_trashed(&self, id: &ClipId, trashed: bool) -> Result<(), CoreError> {
        let lock = self.trash_lock_file()?;
        lock.lock()?;
        let dir = self.clip_dir(id);
        if !directory(&dir)? {
            return Err(CoreError::NotFound(format!("clip '{id}'")));
        }
        let marker = dir.join(TRASH_MARKER);
        if directory(&marker)? == trashed {
            return Ok(());
        }
        let clip = self.read_clip(id)?;
        if clip.id != *id {
            return Err(CoreError::InvalidParameter("clip ID mismatch".into()));
        }
        if trashed {
            fs::create_dir(&marker)?;
            if let Err(e) = File::create_new(marker.join(format!("token-{}", nonce()))) {
                let _ = fs::remove_dir(marker);
                return Err(e.into());
            }
        } else {
            // Keep the marker if the clip would break the active library.
            let last_end_ms = clip.segments.iter().map(|s| s.original_end_ms).max().unwrap_or(0);
            WavAudio::validate_file(self.audio_path(id)?, last_end_ms)?;
            let notes = dir.join("blindspots.md");
            if notes.try_exists()? {
                fs::read_to_string(notes)?;
            }
            remove_marker(&marker)?;
        }
        Ok(())
    }

    pub fn list_trash(&self) -> Result<Vec<TrashedClip>, CoreError> {
        if !directory(self.clips_root())? {
            return Ok(Vec::new());
        }
        let lock = self.trash_lock_file()?;
        lock.lock_shared()?;
        self.scan_trash(false)
    }

    fn scan_trash(&self, deleting: bool) -> Result<Vec<TrashedClip>, CoreError> {
        let library_key = self.library_key();
        let mut items = Vec::new();
        for entry in fs::read_dir(self.clips_root())? {
            let entry = entry?;
            let Ok(id) = ClipId::parse(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            let dir = entry.path();
            let meta = dir.symlink_metadata()?;
            let marker = dir.join(TRASH_MARKER);
            if !ordinary(&meta) || !meta.is_dir() {
                continue;
            }
            let token = match trash_token(&marker, &library_key) {
                Ok(Some(token)) => token,
                Ok(None) => continue,
                // Keep other clips restorable, but never clear a partial listing.
                Err(_) if !deleting => continue,
                Err(error) => return Err(error),
            };
            let mut bytes = 0;
            let mut title = id.to_string();
            for file in fs::read_dir(&dir)? {
                let file = file?;
                if file.file_name() == TRASH_MARKER {
                    continue;
                }
                let meta = file.path().symlink_metadata()?;
                if ordinary(&meta) && meta.is_file() {
                    bytes += meta.len();
                    match file.file_name().to_str() {
                        Some("segments.json") => {
                            // A damaged clip or interrupted deletion can lack a title.
                            if let Ok(clip) = self.read_clip(&id) {
                                if deleting && clip.id != id {
                                    return Err(unexpected());
                                }
                                title = clip.title;
                            }
                            continue;
                        }
                        Some("audio.wav" | "blindspots.md") => continue,
                        Some(super::progress::PRACTICE) if super::progress::recognized(&file.path()) => continue,
                        Some(super::overview::NAME) if super::overview::recognized(&file.path()) => continue,
                        Some(name) if name.starts_with(".lesson-")
                            && (!deleting || super::lesson::recognized(&file.path())) => continue,
                        // Older clips may contain unrelated user files.
                        Some("video.mp4") if !deleting || self.read_clip(&id)?
                            .youtube.is_some_and(|source| source.has_video) => continue,
                        Some(".blindspots.lock") if meta.len() == 0 => continue,
                        _ => {}
                    }
                }
                if deleting {
                    return Err(unexpected());
                }
            }
            items.push(TrashedClip { id, library_key: library_key.clone(), token, title, bytes });
        }
        items.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(items)
    }

    pub fn empty_trash(&self, mut expected: Vec<TrashItem>) -> Result<Vec<ClipId>, CoreError> {
        let lock = self.trash_lock_file()?;
        lock.lock()?;
        let items = self.scan_trash(true)?;
        expected.sort_by(|a, b| a.id.cmp(&b.id));
        let current = items.iter().map(|i| (&i.id, &i.token));
        if items.is_empty() || !current.eq(expected.iter().map(|i| (&i.id, &i.token))) {
            return Err(CoreError::AlreadyExists("trash changed".into()));
        }

        let mut deleted = Vec::new();
        for item in items {
            if let Err(error) = self.delete_trashed(&item) {
                if deleted.is_empty() {
                    return Err(error);
                }
                return Err(CoreError::PartialDeletion { deleted, reason: error.to_string() });
            }
            deleted.push(item.id);
        }
        Ok(deleted)
    }

    fn delete_trashed(&self, item: &TrashedClip) -> Result<(), CoreError> {
        let archive = self.clips_root().join(".legacy-blindspots");
        let dir = self.clip_dir(&item.id);
        let marker = dir.join(TRASH_MARKER);
        // Other programs may have replaced a later item during this batch.
        if !directory(&dir)? || trash_token(&marker, &item.library_key)?.as_ref() != Some(&item.token) {
            return Err(CoreError::AlreadyExists("trash changed".into()));
        }
        let history = dir.join("blindspots.md");
        let target = if history.try_exists()? {
            if !directory(&archive)? {
                fs::create_dir(&archive)?;
            }
            let batch = archive.join(nonce());
            fs::create_dir(&batch)?;
            let target = batch.join(item.id.as_str());
            fs::create_dir(&target)?;
            Some(target.join("blindspots.md"))
        } else {
            None
        };
        for entry in fs::read_dir(&dir)? {
            let file = entry?;
            if file.file_name().to_str().is_some_and(|name| name.starts_with(".lesson-")) {
                if !super::lesson::recognized(&file.path()) {
                    return Err(unexpected());
                }
                fs::remove_file(file.path())?;
            }
        }
        // Leave history in place as long as the clip can still be restored.
        // Keep the marker through interrupted deletions so a retry finds it.
        for name in [super::progress::PRACTICE, super::overview::NAME, "video.mp4", "audio.wav", "segments.json", ".blindspots.lock"] {
            match fs::remove_file(dir.join(name)) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        if let Some(target) = target {
            fs::rename(history, target)?;
        }
        // Release the ID atomically. Interrupted cleanup can now leave only a
        // hidden marker, never an empty clip directory that blocks reimport.
        let retired = self.clips_root().join(format!(".mora-deleted-{}", nonce()));
        fs::rename(&dir, &retired)?;
        let _ = remove_marker(&retired.join(TRASH_MARKER));
        let _ = fs::remove_dir(retired);
        Ok(())
    }
}
