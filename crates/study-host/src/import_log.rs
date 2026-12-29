//! Import diagnostics stay in the library. Only these typed fields can reach disk.
use crate::scratch::{ordinary, single_link};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const FILE_NAME: &str = "import-errors.log";
const LIMIT: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Timeout,
    Network,
    Service,
    Forbidden,
    Unavailable,
    TooShort,
    Live,
    SingleVideo,
    RateLimit,
    Model,
    NoSpeech,
    Conversion,
    Storage,
    Busy,
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Probe,
    Starting,
    Downloading,
    Model,
    Converting,
    Transcribing,
    Segmenting,
    Writing,
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Failure {
    unix_seconds: u64,
    stage: Stage,
    pub(crate) reason: ErrorCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
}

// Recognize canonical worker diagnostics, never arbitrary numbers in IDs or paths.
fn http_error(message: &str) -> Option<u16> {
    let mut words = message.split_ascii_whitespace();
    while let Some(word) = words.next() {
        if word.trim_start_matches('(') != "http" {
            continue;
        }
        let mut status = words.next()?;
        if status == "error" {
            status = words.next()?;
        }
        let value = status.trim_end_matches([':', ')', ',']);
        if value.len() == 3 {
            if let Ok(code @ 400..=599) = value.parse() {
                return Some(code);
            }
        }
    }
    None
}

impl Failure {
    pub(crate) fn classify(stage: &str, message: &str) -> Self {
        let message = message.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| message.contains(word));
        let stage = match stage {
            "probe" => Stage::Probe,
            _ if has(&["ffmpeg", "output wav", "invalid wav", "downloaded audio is shorter"]) => {
                Stage::Converting
            }
            _ if has(&["model file", "model cache", "failed to download model."]) => Stage::Model,
            "starting" => Stage::Starting,
            "downloading" => Stage::Downloading,
            "model" => Stage::Model,
            "converting" => Stage::Converting,
            "transcribing" => Stage::Transcribing,
            "segmenting" => Stage::Segmenting,
            "writing" => Stage::Writing,
            _ => Stage::Unknown,
        };
        let http_status = http_error(&message);
        let reason = if message == "error_code:too_short" {
            ErrorCode::TooShort
        } else if message == "error_code:live" {
            ErrorCode::Live
        } else if message == "error_code:single_video" {
            ErrorCode::SingleVideo
        } else if has(&["timed out", "timeout"]) || matches!(http_status, Some(408 | 504)) {
            ErrorCode::Timeout
        } else if matches!(http_status, Some(500..=599)) {
            ErrorCode::Service
        } else if has(&[
            "no space left", "disk full", "permission denied", "access is denied",
            "read-only file system", "cannot write", "cannot open transcription lock",
            "failed to prepare clips directory", "[winerror 112]",
        ]) {
            ErrorCode::Storage
        } else if has(&["already being transcribed", "already running"]) {
            ErrorCode::Busy
        } else if has(&["no speech detected", "zero segments"]) {
            ErrorCode::NoSpeech
        } else if matches!(stage, Stage::Model) {
            ErrorCode::Model
        } else if matches!(stage, Stage::Converting) {
            ErrorCode::Conversion
        } else if matches!(http_status, Some(401 | 403)) || has(&["forbidden", "sign in to confirm"]) {
            ErrorCode::Forbidden
        } else if http_status == Some(429) || has(&["too many requests"]) {
            ErrorCode::RateLimit
        } else if matches!(http_status, Some(404 | 410))
            || has(&["video unavailable", "private video", "video is unavailable"])
        {
            ErrorCode::Unavailable
        } else if has(&[
            "network error", "connection refused", "connection reset",
            "network is unreachable", "name resolution",
        ]) {
            ErrorCode::Network
        } else {
            ErrorCode::Unknown
        };
        Self {
            unix_seconds: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
            stage,
            reason,
            http_status,
        }
    }

    pub(crate) fn record(&self, root: &Path) {
        // Loss of diagnostics (including contention) must not change the import outcome.
        let _ = self.write(root);
    }

    fn write(&self, root: &Path) -> io::Result<()> {
        for parent in root.ancestors().filter(|p| !p.as_os_str().is_empty()) {
            match parent.symlink_metadata() {
                Ok(m) if ordinary(&m) && m.is_dir() => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                _ => return Ok(()),
            }
        }
        fs::create_dir_all(root)?;
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
            options.share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let mut file = options.open(root.join(FILE_NAME))?;
        let meta = file.metadata()?;
        if !ordinary(&meta) || !meta.is_file() || file.try_lock().is_err() || !single_link(&file)? {
            return Ok(());
        }

        // A foreign or damaged log must never be overwritten, even at rollover.
        let mut previous = String::new();
        Read::by_ref(&mut file).take(LIMIT + 1).read_to_string(&mut previous)?;
        if previous.len() as u64 > LIMIT
            || (!previous.is_empty() && !previous.ends_with('\n'))
            || previous.lines().any(|line| serde_json::from_str::<Self>(line).is_err())
        {
            return Ok(());
        }
        let mut line = serde_json::to_vec(self)?;
        line.push(b'\n');
        if (previous.len() + line.len()) as u64 > LIMIT {
            file.set_len(0)?;
        }
        file.seek(SeekFrom::End(0))?;
        file.write_all(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_recent_failure_without_overwriting_unrelated_files_or_links() {
        let root = std::env::temp_dir().join(format!(
            "mora-import-log-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let path = root.join(FILE_NAME);
        let failure = Failure::classify("probe", "HTTP 403");
        failure.record(&root);
        let line = fs::read(&path).unwrap();
        fs::write(&path, line.repeat(LIMIT as usize / line.len())).unwrap();
        Failure::classify("transcribing", "No speech detected").record(&root);
        let current = fs::read(&path).unwrap();
        assert!(current.len() <= LIMIT as usize);
        assert_eq!(serde_json::from_slice::<Failure>(&current).unwrap().reason, ErrorCode::NoSpeech);

        let other = root.join("other");
        fs::hard_link(&path, &other).unwrap();
        failure.record(&root);
        assert_eq!(fs::read(&other).unwrap(), current);
        fs::remove_file(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(&other, &path).unwrap();
            failure.record(&root);
            assert_eq!(fs::read(&other).unwrap(), current);
            fs::remove_file(&path).unwrap();
            symlink(&root, root.join("alias")).unwrap();
            failure.record(&root.join("alias/library"));
            assert!(!root.join("library").exists());
        }

        let foreign = [line.as_slice(), b"Notes"].concat();
        fs::write(&path, &foreign).unwrap();
        failure.record(&root);
        assert_eq!(fs::read(&path).unwrap(), foreign);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn classify_worker_diagnostics_without_copying_worker_fields() {
        use ErrorCode::*;
        for (stage, detail, logged_stage, expected, status) in [
            ("probe", "ERROR_CODE:too_short", "probe", TooShort, None),
            ("probe", "ERROR_CODE:live", "probe", Live, None),
            (
                "probe",
                "ERROR_CODE:single_video",
                "probe",
                SingleVideo,
                None,
            ),
            ("probe", "ERROR_CODE:unknown-code", "probe", Unknown, None),
            ("probe", "yt-dlp metadata extraction failed: HTTP 429", "probe", RateLimit, Some(429)),
            ("downloading", "Media download failed: HTTP 403", "downloading", Forbidden, Some(403)),
            ("probe", "HTTP 404", "probe", Unavailable, Some(404)),
            ("downloading", "Media download failed: HTTP 503", "downloading", Service, Some(503)),
            ("probe", "HTTP 504", "probe", Timeout, Some(504)),
            ("downloading", "Media download failed: network error", "downloading", Network, None),
            ("downloading", "ffmpeg conversion failed (exit 1)", "converting", Conversion, None),
            ("model", "Failed to download model.bin: HTTP 403", "model", Model, Some(403)),
            ("model", "Connection timed out", "model", Timeout, None),
            ("transcribing", "No speech detected in the audio", "transcribing", NoSpeech, None),
            ("writing", "No space left on device", "writing", Storage, None),
            ("secret-url", "https://secret/?token=403 HTTP 403123", "unknown", Unknown, None),
        ] {
            let record = Failure::classify(stage, detail);
            assert_eq!(record.reason, expected, "{detail}");
            assert_eq!(record.http_status, status, "{detail}");
            assert_eq!(serde_json::to_value(&record).unwrap()["stage"], logged_stage);
        }
    }
}
