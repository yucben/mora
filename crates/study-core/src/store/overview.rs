//! A derived display cache. Unwritable libraries can always stream the overview.
use super::{ClipId, ClipStore, CoreError, TMP_SEQ, TRASH_MARKER};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

pub(super) const NAME: &str = ".mora-waveform-v1.json";
const BARS: usize = 240;

#[derive(serde::Serialize, serde::Deserialize)]
struct Overview {
    mora_waveform: u8,
    bytes: u64,
    modified: SystemTime,
    peaks: Vec<f32>,
}

fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = path.metadata().ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

// A pre-existing user file must never be overwritten or deleted by name alone.
pub(super) fn recognized(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= 16384)
        && fs::read(path).is_ok_and(|raw| raw.starts_with(br#"{"mora_waveform":1,"#))
}

impl ClipStore {
    pub fn overview(&self, id: &ClipId, bars: usize) -> Result<Vec<f32>, CoreError> {
        let audio = self.audio_path(id)?;
        let path = self.clip_dir(id).join(NAME);
        let stream = || crate::audio::file_waveform(&audio, bars);
        let Some((bytes, modified)) = stamp(&audio).filter(|_| bars == BARS) else {
            return stream();
        };
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.is_file() || meta.len() > 16384 {
                return stream();
            }
            let raw = fs::read(&path).unwrap_or_default();
            if let Ok(cache) = serde_json::from_slice::<Overview>(&raw) {
                if cache.mora_waveform == 1
                    && (cache.bytes, cache.modified) == (bytes, modified)
                    && cache.peaks.len() == BARS
                    && cache.peaks.iter().all(|v| (0.0..=1.0).contains(v))
                {
                    return Ok(cache.peaks);
                }
            }
        }
        let cache = Overview { mora_waveform: 1, bytes, modified, peaks: stream()? };
        let _ = self.save_overview(id, &audio, &path, &cache);
        Ok(cache.peaks)
    }

    fn save_overview(&self, id: &ClipId, audio: &Path, path: &Path, cache: &Overview) -> Result<(), CoreError> {
        let raw = serde_json::to_vec(cache).map_err(io::Error::other)?;
        let lock = self.trash_lock_file()?;
        lock.lock_shared()?;
        let dir = self.clip_dir(id);
        if !super::trash::directory(&dir)? || dir.join(TRASH_MARKER).exists()
            || (path.symlink_metadata().is_ok() && !recognized(path))
            || stamp(audio) != Some((cache.bytes, cache.modified))
        {
            return Ok(());
        }
        // A crash during the write must not leave an unknown file in the clip.
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self.clips_root().join(format!(".waveform.tmp.{}.{seq}", std::process::id()));
        let mut file = File::create_new(&tmp)?;
        let result = file.write_all(&raw);
        drop(file);
        if let Err(error) = result.and_then(|_| fs::rename(&tmp, path)) {
            let _ = fs::remove_file(tmp);
            return Err(error.into());
        }
        Ok(())
    }
}
