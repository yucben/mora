//! Private worker scratch space and resumable downloads.
use std::{
    fs,
    path::{Path, PathBuf},
};

const OWNER: &[u8] = b"com.yucben.mora worker scratch v1\n";
const DIRECTORY: &str = ".mora-worker-v1";
const FALLBACK: &str = ".mora-worker-v1-alt";
const RESUME_TTL: std::time::Duration = std::time::Duration::from_secs(7 * 86400);

pub(crate) fn ordinary(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !m.is_symlink()
}

#[cfg(unix)]
pub(crate) fn single_link(file: &fs::File) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink() == 1)
}

#[cfg(windows)]
pub(crate) fn single_link(file: &fs::File) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the verified handle stays open, and info is a writable Win32 output buffer.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks == 1)
}

fn owned(root: &Path) -> bool {
    let marker = root.join(".owner");
    root.symlink_metadata()
        .is_ok_and(|m| ordinary(&m) && m.is_dir())
        && marker
            .symlink_metadata()
            .is_ok_and(|m| ordinary(&m) && m.is_file() && m.len() == OWNER.len() as u64)
        && fs::read(marker).is_ok_and(|contents| contents == OWNER)
}

#[derive(Clone, Copy, PartialEq)]
enum Cleanup {
    DesktopStartup,
    WebImport,
    ClearCache,
    ClearWebCache,
}

/// An interrupted initialization must never lock the user out of saved lessons.
/// Leave an unmarked directory alone. If neither location is usable, Python
/// uses its normal temporary directory and stages clips beside the destination.
pub fn prepare(library: &Path) -> Option<PathBuf> {
    prepare_root(library, Cleanup::DesktopStartup)
}

/// Multiple web hosts may share a library. Don't reclaim another host's
/// active temporary files. Only the download cache lives here on the web.
pub(crate) fn web_cache(clips: &Path) -> Option<PathBuf> {
    // The default CLI path is relative. Workers only accept absolute roots.
    prepare_root(&std::path::absolute(clips).ok()?, Cleanup::WebImport)
}

fn prepare_root(library: &Path, cleanup: Cleanup) -> Option<PathBuf> {
    let mut chosen = None;
    for root in roots(library) {
        if chosen.is_none()
            && fs::create_dir(&root).is_ok()
            && fs::File::create_new(root.join(".owner"))
                .and_then(|mut f| std::io::Write::write_all(&mut f, OWNER))
                .is_err()
        {
            continue;
        }
        // Reclaim both locations, even if a previously unavailable primary
        // has recovered since the last launch.
        if owned(&root) {
            let _ = clean(&root, cleanup);
            chosen.get_or_insert(root);
        }
    }
    chosen
}

fn resume_dir(name: &str) -> bool {
    name.strip_prefix("resume-").is_some_and(|key| {
        key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

pub(crate) fn staging(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    if !owned(root) {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (resume_dir(&name)
            || name.starts_with("ingest-")
            || (name.starts_with(".import-") && name.contains(".tmp.")))
            && entry
                .path()
                .symlink_metadata()
                .is_ok_and(|m| ordinary(&m) && m.is_dir())
        {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}

pub(crate) fn roots(data: &Path) -> [PathBuf; 2] {
    [DIRECTORY, FALLBACK].map(|name| data.join(name))
}

pub(crate) fn is_web_cache(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some(DIRECTORY | FALLBACK)
    ) && owned(path)
}

pub(crate) fn fragment_file(dir: &Path) -> Option<PathBuf> {
    let name = dir.file_name()?.to_str()?;
    resume_dir(name).then(|| dir.join("fragments.bin"))
}

/// Count and remove only files the worker would accept for this cache key.
pub(crate) fn verified_fragments(dir: &Path, handle: &mut fs::File) -> std::io::Result<bool> {
    use std::io::Read;
    let mut header = [0; 44];
    if !single_link(handle)?
        || handle.read_exact(&mut header).is_err()
        || !header.starts_with(b"Mora HLS v1\n")
    {
        return Ok(false);
    }
    let key: String = header[12..].iter().map(|b| format!("{b:02x}")).collect();
    Ok(dir.file_name().and_then(|n| n.to_str()) == Some(&format!("resume-{key}")))
}

pub(crate) fn reclaim(root: &Path, desktop: bool) -> std::io::Result<()> {
    clean(
        root,
        if desktop {
            Cleanup::ClearCache
        } else {
            Cleanup::ClearWebCache
        },
    )
}

fn remove_fragments(dir: &Path, file: &Path, cleanup: Cleanup) -> std::io::Result<()> {
    #[cfg(windows)]
    let Some(guard) = crate::storage::pin(dir)?
    else {
        return Ok(());
    };
    match file.symlink_metadata() {
        Ok(m) if ordinary(&m) && m.is_file() => {
            let age = m.modified()?.elapsed().unwrap_or_default();
            if matches!(cleanup, Cleanup::DesktopStartup | Cleanup::WebImport) && age < RESUME_TTL {
                return Ok(());
            }
            let mut handle = crate::storage::open_regular(file, true)?;
            if !verified_fragments(dir, &mut handle)? {
                return Ok(());
            }
            crate::storage::remove_open(file, handle)?;
        }
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // Never recursively remove unexpected files from a resume directory.
    #[cfg(windows)]
    drop(guard);
    let _ = fs::remove_dir(dir);
    Ok(())
}

fn clean(root: &Path, cleanup: Cleanup) -> std::io::Result<()> {
    // Keep trying other entries if Windows is still terminating a worker.
    let mut result = Ok(());
    for dir in staging(root)? {
        let removed = if let Some(file) = fragment_file(&dir) {
            remove_fragments(&dir, &file, cleanup)
        } else if matches!(cleanup, Cleanup::DesktopStartup | Cleanup::ClearCache) {
            fs::remove_dir_all(dir)
        } else {
            continue;
        };
        if let Err(e) = removed {
            result = Err(e);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_preserves_recent_fragments_but_cache_cleanup_removes_them() {
        let library = std::env::temp_dir().join(format!(
            "mora-retry-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&library).unwrap();
        let root = prepare(&library).unwrap();
        let cache = |key: &str| {
            let dir = root.join(format!("resume-{key}"));
            fs::create_dir(&dir).unwrap();
            let file = dir.join("fragments.bin");
            let mut data = b"Mora HLS v1\n".to_vec();
            data.extend([u8::from_str_radix(&key[..2], 16).unwrap_or(0); 32]);
            fs::write(&file, data).unwrap();
            file
        };
        let retry = cache(&"a".repeat(64));
        let old = cache(&"2".repeat(64));
        let other = cache("notes");
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 86400))
            .unwrap();
        prepare(&library).unwrap();
        assert!(retry.is_file());
        assert!(!old.exists());
        assert_eq!(
            staging(&root).unwrap(),
            vec![retry.parent().unwrap().to_owned()]
        );
        let unrelated = cache(&"3".repeat(64));
        fs::copy(&retry, &unrelated).unwrap();
        fs::write(retry.parent().unwrap().join("keep"), b"unrelated").unwrap();
        let linked = cache(&"b".repeat(64));
        let alias = library.join("alias");
        fs::hard_link(&linked, &alias).unwrap();
        reclaim(&root, true).unwrap();
        assert!(linked.is_file() && alias.is_file());
        assert!(!retry.exists());
        assert!(unrelated.is_file());
        assert!(retry.parent().unwrap().join("keep").is_file());
        assert!(other.is_file());
        fs::remove_dir_all(library).unwrap();
    }

    #[test]
    fn only_reclaims_staging_inside_an_owned_directory() {
        let library = std::env::temp_dir().join(format!(
            "mora-scratch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&library).unwrap();
        let unrelated = library.join(".worker-temp");
        fs::create_dir(&unrelated).unwrap();
        let root = library.join(DIRECTORY);
        fs::create_dir(&root).unwrap();
        let staging = root.join("ingest-clip-abcd1234");
        fs::create_dir(&staging).unwrap();
        let alternate = library.join(".mora-worker-v1-alt");
        assert_eq!(prepare(&library).unwrap(), alternate);
        fs::remove_file(alternate.join(".owner")).unwrap();
        fs::write(root.join(".owner"), b"other").unwrap();
        assert!(prepare(&library).is_none());
        assert!(staging.is_dir());
        fs::remove_dir_all(&root).unwrap();
        prepare(&library).unwrap();
        fs::create_dir(&staging).unwrap();
        fs::create_dir(root.join("notes")).unwrap();
        prepare(&library).unwrap();
        assert!(unrelated.is_dir() && root.join("notes").is_dir());
        assert!(!staging.exists());
        fs::remove_dir_all(library).unwrap();
    }

    #[test]
    fn reclaims_both_owned_locations_and_prefers_primary() {
        let library = std::env::temp_dir().join(format!(
            "mora-scratch-both-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&library).unwrap();
        let primary = library.join(DIRECTORY);
        let alternate = library.join(".mora-worker-v1-alt");
        fs::create_dir(&primary).unwrap();
        fs::write(primary.join(".owner"), OWNER).unwrap();
        let primary_staging = primary.join("ingest-primary");
        fs::create_dir(&primary_staging).unwrap();
        let primary_keep = primary.join("notes");
        fs::create_dir(&primary_keep).unwrap();
        fs::create_dir(&alternate).unwrap();
        fs::write(alternate.join(".owner"), OWNER).unwrap();
        let alternate_staging = alternate.join(".import-clip.tmp.123");
        fs::create_dir(&alternate_staging).unwrap();
        let alternate_keep = alternate.join("keep");
        fs::create_dir(&alternate_keep).unwrap();

        assert_eq!(prepare(&library).unwrap(), primary);
        assert!(!primary_staging.exists());
        assert!(!alternate_staging.exists());
        assert!(primary_keep.is_dir() && alternate_keep.is_dir());

        fs::remove_dir_all(&alternate).unwrap();
        assert_eq!(prepare(&library).unwrap(), primary);
        assert!(!alternate.exists());

        fs::create_dir(&alternate).unwrap();
        fs::write(alternate.join(".owner"), b"other").unwrap();
        let wrongly_marked_staging = alternate.join("ingest-stale");
        fs::create_dir(&wrongly_marked_staging).unwrap();
        assert_eq!(prepare(&library).unwrap(), primary);
        assert!(wrongly_marked_staging.is_dir());

        fs::remove_dir_all(&alternate).unwrap();
        fs::remove_dir_all(&primary).unwrap();
        fs::create_dir(&alternate).unwrap();
        fs::write(alternate.join(".owner"), OWNER).unwrap();
        let fallback_staging = alternate.join("ingest-stale-alt");
        fs::create_dir(&fallback_staging).unwrap();
        assert_eq!(prepare(&library).unwrap(), primary);
        assert!(primary.join(".owner").is_file());
        assert!(!fallback_staging.exists());

        fs::remove_dir_all(library).unwrap();
    }
}
