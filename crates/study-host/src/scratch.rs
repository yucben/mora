//! Private staging area, prepared while the desktop library lock is held.
use std::{
    fs,
    path::{Path, PathBuf},
};

const OWNER: &[u8] = b"com.yucben.mora worker scratch v1\n";
const DIRECTORY: &str = ".mora-worker-v1";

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

fn owned(root: &Path) -> bool {
    let marker = root.join(".owner");
    root.symlink_metadata().is_ok_and(|m| ordinary(&m) && m.is_dir())
        && marker
            .symlink_metadata()
            .is_ok_and(|m| ordinary(&m) && m.is_file() && m.len() == OWNER.len() as u64)
        && fs::read(marker).is_ok_and(|contents| contents == OWNER)
}

/// An interrupted initialization must never lock the user out of saved lessons.
/// Leave an unmarked directory alone. If neither location is usable, Python
/// uses its normal temporary directory and stages clips beside the destination.
pub fn prepare(library: &Path) -> Option<PathBuf> {
    let mut chosen = None;
    for root in roots(library) {
        if chosen.is_none()
            && fs::create_dir(&root).is_ok()
            && fs::write(root.join(".owner"), OWNER).is_err()
        {
            continue;
        }
        // Reclaim both locations, even if a previously unavailable primary
        // has recovered since the last launch.
        if owned(&root) {
            let _ = reclaim(&root);
            chosen.get_or_insert(root);
        }
    }
    chosen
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
        if (name.starts_with("ingest-")
            || (name.starts_with(".import-") && name.contains(".tmp.")))
            && entry.path().symlink_metadata().is_ok_and(|m| ordinary(&m) && m.is_dir())
        {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}

pub(crate) fn roots(data: &Path) -> [PathBuf; 2] {
    [DIRECTORY, ".mora-worker-v1-alt"].map(|name| data.join(name))
}

pub(crate) fn reclaim(root: &Path) -> std::io::Result<()> {
    // Keep trying other entries if Windows is still terminating a worker.
    let mut result = Ok(());
    for dir in staging(root)? {
        if let Err(e) = fs::remove_dir_all(dir) {
            result = Err(e);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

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
