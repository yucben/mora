//! Private staging area, prepared while the desktop library lock is held.
use std::{fs, io, path::Path};

const OWNER: &[u8] = b"com.yucben.mora worker scratch v1\n";
pub const DIRECTORY: &str = ".mora-worker-v1";

pub fn prepare(library: &Path) -> io::Result<()> {
    let root = library.join(DIRECTORY);
    let marker = root.join(".owner");
    match fs::create_dir(&root) {
        Ok(()) => return fs::write(marker, OWNER),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    if !root.symlink_metadata()?.is_dir()
        || !marker.symlink_metadata()?.is_file()
        || fs::read(marker)? != OWNER
    {
        return Err(io::Error::other("Unrecognized Mora scratch directory"));
    }

    // A forced exit can interrupt Python before it removes a download or
    // staging directory. Leave all unrelated entries and links alone.
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if entry.file_type()?.is_dir()
            && (name.starts_with("ingest-")
                || (name.starts_with(".import-") && name.contains(".tmp.")))
        {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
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
        assert!(prepare(&library).is_err());
        fs::write(root.join(".owner"), b"other").unwrap();
        assert!(prepare(&library).is_err());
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
