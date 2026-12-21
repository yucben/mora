//! Logical sizes under the current library and desktop-owned downloads only.
use crate::scratch::{self, ordinary};
use sha2::{Digest, Sha256};
use std::{fs, io, path::{Path, PathBuf}};
use study_core::store::ClipStore;

#[derive(serde::Serialize, Default)]
pub(crate) struct Usage {
    learning: u64,
    trash: u64,
    cache: Option<u64>,
    model: Option<u64>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Target {
    Cache,
    Model,
}

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(m) if ordinary(&m) => Ok(Some(m)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn bytes(path: &Path) -> io::Result<u64> {
    let mut total = 0;
    let mut pending = vec![path.to_owned()];
    while let Some(next) = pending.pop() {
        let Some(m) = metadata(&next)? else { continue };
        if m.is_file() {
            total += m.len();
        } else if m.is_dir() {
            for child in fs::read_dir(next)? {
                pending.push(child?.path());
            }
        }
    }
    Ok(total)
}

// Pinned by ingest_worker.BASE_EN_FILES. Never remove a user-supplied model
// or a file merely because it has a familiar name.
const MODEL: [(&str, &str); 4] = [
    ("config.json", "f3bc3821e9fc76a27bae538e11ae5b677dcdd352b4600429ce7951d398569aeb"),
    ("model.bin", "2a166925539a16005f14ff328359f9b9adb9dc4fb631bb3b227526862e93e2ef"),
    ("tokenizer.json", "929c5252409436dce1b38a75d1abbcb5e132d170d8e324e4e04ed915fa2d22df"),
    ("vocabulary.txt", "ff77588746d3a2595d32ab5b69ffd7b95ce2441ac57533cb66fc3eb575a115cf"),
];

#[derive(Default)]
struct Downloads {
    model: Vec<(PathBuf, &'static str)>,
    parts: Vec<PathBuf>,
}

fn downloads(data: &Path) -> io::Result<Downloads> {
    let mut files = Downloads::default();
    let models = data.join("models");
    let base = models.join("base.en");
    if !metadata(&models)?.is_some_and(|m| m.is_dir())
        || !metadata(&base)?.is_some_and(|m| m.is_dir())
    {
        return Ok(files);
    }
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let path = entry.path();
        if !metadata(&path)?.is_some_and(|m| m.is_file()) {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some((_, digest)) = MODEL.iter().find(|(file, _)| *file == name) {
            files.model.push((path, digest));
        } else if let Some((file, suffix)) = name.split_once(".part-") {
            // Same temporary names as ingest_worker._cleanup_stale_model_parts.
            if MODEL.iter().any(|(f, _)| *f == file)
                && suffix.len() == 8
                && suffix.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
            {
                files.parts.push(path);
            }
        }
    }
    Ok(files)
}

pub(crate) fn usage(store: &ClipStore, desktop: Option<&Path>) -> io::Result<Usage> {
    let mut usage = Usage::default();
    let clips = store.clips_root();
    if metadata(clips)?.is_some_and(|m| m.is_dir()) {
        for entry in fs::read_dir(clips)? {
            let path = entry?.path();
            let Some(m) = metadata(&path)? else { continue };
            if (m.is_file() && path.file_name().is_some_and(|n| n == crate::import_log::FILE_NAME))
                || (m.is_dir() && scratch::is_web_cache(&path))
            {
                continue;
            }
            if m.is_dir() && metadata(&path.join(".mora-trashed-v1"))?.is_some_and(|m| m.is_dir()) {
                usage.trash += bytes(&path)?;
            } else {
                usage.learning += bytes(&path)?;
            }
        }
    }
    let mut cache = 0;
    for root in scratch::roots(desktop.unwrap_or(clips)) {
        for dir in scratch::staging(&root)? {
            if let Some(file) = scratch::fragment_file(&dir) {
                // The worker may publish or discard the file while Settings is open.
                let Ok(mut handle) = open_regular(&file, false) else { continue };
                if scratch::verified_fragments(&dir, &mut handle)? {
                    cache += handle.metadata()?.len();
                }
            } else if desktop.is_some() {
                cache += bytes(&dir)?;
            }
        }
    }
    if let Some(data) = desktop {
        let files = downloads(data)?;
        for part in files.parts {
            cache += bytes(&part)?;
        }
        let mut model = 0;
        for (file, _) in files.model {
            model += bytes(&file)?;
        }
        usage.model = Some(model);
    }
    usage.cache = Some(cache);
    Ok(usage)
}

pub(crate) fn open_regular(path: &Path, _for_removal: bool) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        if _for_removal {
            options.access_mode(FILE_GENERIC_READ | DELETE).share_mode(0);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let m = file.metadata()?;
    if !ordinary(&m) || !m.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

fn remove_verified(files: &[(PathBuf, &str)]) -> io::Result<()> {
    let mut handles = Vec::new();
    for (path, expected) in files {
        let mut hash = Sha256::new();
        let mut file = open_regular(path, true)?;
        let mut buf = [0; 65536];
        loop {
            let n = io::Read::read(&mut file, &mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if digest != *expected {
            return Err(io::ErrorKind::InvalidData.into());
        }
        handles.push((path, file));
    }
    for (path, handle) in handles {
        remove_open(path, handle)?;
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn remove_open(_path: &Path, handle: fs::File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: handle stays open for the call. The fixed-size disposition
    // structure marks exactly the verified file for deletion on close.
    let ok = unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(), FileDispositionInfo, std::ptr::from_ref(&info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if ok == 0 { return Err(io::Error::last_os_error()); }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn remove_open(path: &Path, handle: fs::File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let opened = handle.metadata()?;
    let current = path.symlink_metadata()?;
    if (opened.dev(), opened.ino()) != (current.dev(), current.ino()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    fs::remove_file(path)
}

// Keep each existing parent open without FILE_SHARE_DELETE while cleaning.
// A missing directory is skipped, never rediscovered through a changed path.
#[cfg(windows)]
pub(crate) fn pin(path: &Path) -> io::Result<Option<fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::*;
    let dir = fs::OpenOptions::new().read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path);
    match dir {
        Ok(handle) => {
            let meta = handle.metadata()?;
            if !ordinary(&meta) || !meta.is_dir() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(Some(handle))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn clean(data: &Path, target: Target, desktop: bool) -> io::Result<()> {
    #[cfg(windows)]
    let Some(_data) = pin(data)? else { return Ok(()) };
    if matches!(target, Target::Cache) {
        for root in scratch::roots(data) {
            if !metadata(&root)?.is_some_and(|m| m.is_dir()) {
                continue;
            }
            #[cfg(windows)]
            let Some(_scratch) = pin(&root)? else { continue };
            scratch::reclaim(&root, desktop)?;
        }
    }
    if !desktop { return Ok(()); }
    #[cfg(windows)]
    let Some(_models) = pin(&data.join("models"))? else { return Ok(()) };
    #[cfg(windows)]
    let Some(_base) = pin(&data.join("models/base.en"))? else { return Ok(()) };
    match target {
        Target::Cache => {
            for part in downloads(data)?.parts {
                fs::remove_file(part)?;
            }
            Ok(())
        }
        Target::Model => remove_verified(&downloads(data)?.model),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::importer::ImportConfig;
    use crate::router::{dispatch, AppContext, HttpMethod};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn cleanup_only_touches_worker_downloads_and_verified_resources() {
        let data = std::env::temp_dir().join(format!("mora-storage-{}-{}",
            std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let clips = data.join("clips");
        let model = data.join("models/base.en");
        let notes = clips.join(".study-notes");
        let active = clips.join("active");
        let trash = clips.join("old");
        for dir in [&model, &notes, &active, &trash] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::create_dir(trash.join(".mora-trashed-v1")).unwrap();
        let saved = [notes.join("audio.wav"), active.join("audio.wav"),
            active.join("progress.json"), active.join("coach.json"), trash.join("audio.wav")];
        for path in &saved {
            fs::write(path, b"safe").unwrap();
        }
        let primary = scratch::roots(&data)[0].clone();
        fs::write(&primary, b"occupied").unwrap();
        let root = scratch::prepare(&data).unwrap();
        assert_ne!(primary, root);
        let cache = root.join("ingest-old-12345678");
        fs::create_dir(&cache).unwrap();
        fs::write(cache.join("temp"), b"tmp").unwrap();
        let resume = root.join(format!("resume-{}", "1".repeat(64)));
        fs::create_dir(&resume).unwrap();
        let mut header = b"Mora HLS v1\n".to_vec();
        header.extend([0x11; 32]);
        fs::write(resume.join("fragments.bin"), &header).unwrap();
        let web_root = scratch::web_cache(&clips).unwrap();
        let web_resume = web_root.join(resume.file_name().unwrap());
        fs::create_dir(&web_resume).unwrap();
        fs::write(web_resume.join("fragments.bin"), &header).unwrap();
        let mismatched = web_root.join(format!("resume-{}", "2".repeat(64)));
        fs::create_dir(&mismatched).unwrap();
        let mismatched = mismatched.join("fragments.bin");
        fs::write(&mismatched, &header).unwrap();
        let linked = web_root.join(format!("resume-{}", "3".repeat(64)));
        fs::create_dir(&linked).unwrap();
        let linked = linked.join("fragments.bin");
        header[12..].fill(0x33);
        fs::write(&linked, &header).unwrap();
        fs::hard_link(&linked, data.join("not-cache")).unwrap();
        fs::write(clips.join("import-errors.log"), b"diagnostics").unwrap();
        let web_active = web_root.join("ingest-active");
        fs::create_dir(&web_active).unwrap();
        scratch::web_cache(&clips).unwrap();
        assert!(web_active.is_dir());
        fs::write(root.join("other"), b"other").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&notes, root.join("ingest-link")).unwrap();
            std::os::unix::fs::symlink(&notes, cache.join("link")).unwrap();
            std::os::unix::fs::symlink(&active, clips.join("link")).unwrap();
            std::os::unix::fs::symlink(&saved[0], model.join("config.json")).unwrap();
        }
        let part = model.join("model.bin.part-12_a34bc");
        let foreign = model.join("model.bin.part-tmp");
        fs::write(&part, b"part").unwrap();
        fs::write(&foreign, b"mine").unwrap();
        let custom = model.join("model.bin");
        fs::write(&custom, b"mine").unwrap();
        let browser = AppContext::new(clips.clone(), data.join("ui"));
        let web_overview = dispatch(&browser, &HttpMethod::Get, "/api/storage", b"", None);
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&web_overview.body).unwrap(),
            serde_json::json!({"learning":16, "trash":4, "cache":44, "model":null}));
        assert_eq!(dispatch(&browser, &HttpMethod::Delete, "/api/storage", br#""model""#, None).status, 400);
        assert_eq!(dispatch(&browser, &HttpMethod::Delete, "/api/storage", br#""cache""#, None).status, 200);
        assert!(!web_resume.exists() && resume.exists() && web_active.is_dir());
        assert!(mismatched.exists() && linked.exists());
        assert_eq!(usage(&browser.store, None).unwrap().cache, Some(0));
        let ctx = AppContext::with_import_config(clips, data.join("ui"), ImportConfig {
            desktop_data: Some(data.clone()), ..ImportConfig::default()
        });
        let overview = dispatch(&ctx, &HttpMethod::Get, "/api/storage", b"", None);
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&overview.body).unwrap(),
            serde_json::json!({"learning":16, "trash":4, "cache":51, "model":4}));
        let delete = |body| dispatch(&ctx, &HttpMethod::Delete, "/api/storage", body, None).status;
        assert_eq!(delete(br#""../clips""#), 400);
        assert_eq!(delete(br#""trash""#), 400);
        assert_eq!(delete(br#""model""#), 409);
        assert_eq!(delete(br#""cache""#), 200);
        assert!(!cache.exists());
        assert!(!resume.exists() && web_active.is_dir());
        assert!(!part.exists() && foreign.exists());
        assert!(root.join("other").is_file());
        for path in &saved {
            assert_eq!(fs::read(path).unwrap(), b"safe");
        }
        assert_eq!(fs::read(&custom).unwrap(), b"mine");
        let verified = model.join("vocabulary.txt");
        fs::write(&verified, b"abc").unwrap();
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(remove_verified(&[(verified.clone(), digest), (custom, digest)]).is_err());
        assert!(verified.is_file());
        remove_verified(&[(verified.clone(), digest)]).unwrap();
        assert!(!verified.exists());
        fs::remove_dir_all(data).unwrap();
    }
}
