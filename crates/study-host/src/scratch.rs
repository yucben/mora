//! Private staging area, prepared while the desktop library lock is held.
use std::{
    fs,
    path::{Path, PathBuf},
};

const OWNER: &[u8] = b"com.yucben.mora worker scratch v1\n";
const DIRECTORY: &str = ".mora-worker-v1";

fn owned(root: &Path) -> bool {
    let marker = root.join(".owner");
    root.symlink_metadata().is_ok_and(|m| m.is_dir())
        && marker
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == OWNER.len() as u64)
        && fs::read(marker).is_ok_and(|contents| contents == OWNER)
}

/// An interrupted initialization must never lock the user out of saved lessons.
/// Leave an unmarked directory alone. If neither location is usable, Python
/// uses its normal temporary directory and stages clips beside the destination.
pub fn prepare(library: &Path) -> Option<PathBuf> {
    for name in [DIRECTORY, ".mora-worker-v1-alt"] {
        let root = library.join(name);
        if fs::create_dir(&root).is_ok() && fs::write(root.join(".owner"), OWNER).is_err() {
            continue;
        }
        if owned(&root) {
            reclaim(&root);
            return Some(root);
        }
    }
    None
}

fn reclaim(root: &Path) {
    // A forced exit can interrupt Python before it removes a download or
    // staging directory. Leave all unrelated entries and links alone.
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && (name.starts_with("ingest-")
                || (name.starts_with(".import-") && name.contains(".tmp.")))
        {
            // Windows can still be terminating a worker. Retry next launch.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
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
}
