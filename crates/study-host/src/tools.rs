//! A preview may be supplied as two files or built with a pinned HTTPS mirror.
//! Both paths use the same archive and file digests compiled into the app.
use crate::{importer::run_helper, scratch::ordinary};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};

static PREPARING: Mutex<()> = Mutex::new(());
const ARCHIVE: &str = "mora-worker.tar.xz";

#[derive(Deserialize)]
struct Manifest {
    sha256: String,
    bytes: u64,
    files: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    pub manifest: &'static str,
    pub source: Option<String>,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn checksum(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn check_dir(path: &Path) -> io::Result<()> {
    let m = path.symlink_metadata()?;
    if !m.is_dir() || !ordinary(&m) {
        return Err(invalid());
    }
    Ok(())
}

impl Manifest {
    // Reject extras too. A DLL next to a worker can affect how it runs.
    fn verify(&self, root: &Path) -> io::Result<u64> {
        let mut pending = vec![root.to_owned()];
        let mut total = 0;
        let mut count = 0;
        while let Some(dir) = pending.pop() {
            check_dir(&dir)?;
            for entry in fs::read_dir(dir)? {
                let path = entry?.path();
                let m = path.symlink_metadata()?;
                if !ordinary(&m) {
                    return Err(invalid());
                }
                if m.is_dir() {
                    pending.push(path);
                    continue;
                }
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .ok_or_else(invalid)?
                    .replace('\\', "/");
                if !m.is_file() || self.files.get(&name).ok_or_else(invalid)? != &checksum(&path)? {
                    return Err(invalid());
                }
                total += m.len();
                count += 1;
            }
        }
        if count != self.files.len() {
            return Err(invalid());
        }
        Ok(total)
    }
}

fn system_tool(name: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot").unwrap_or_default();
        let mut cmd = Command::new(
            PathBuf::from(root)
                .join("System32")
                .join(format!("{name}.exe")),
        );
        cmd.creation_flags(0x08000000);
        cmd
    }
    #[cfg(not(windows))]
    Command::new(name)
}

impl Tools {
    fn paths(&self, data: &Path) -> io::Result<(Manifest, PathBuf)> {
        let manifest: Manifest = serde_json::from_str(self.manifest)?;
        if manifest.sha256.len() != 64
            || !manifest.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            || !manifest.files.contains_key("mora-worker.exe")
        {
            return Err(invalid());
        }
        let dir = data.join(format!(".mora-tools-{}", manifest.sha256));
        Ok((manifest, dir))
    }

    fn fetch(&self, target: &Path, bytes: u64) -> io::Result<()> {
        let source = self.source.as_deref().unwrap_or_default();
        if source.starts_with("https://") || source.starts_with("http://127.0.0.1:") {
            let ok = run_helper(
                system_tool("curl")
                    .args([
                        "-q",
                        "--globoff",
                        "--silent",
                        "--fail",
                        "--location",
                        "--proto-redir",
                        "=https",
                        "--max-time",
                        "1800",
                        "--connect-timeout",
                        "30",
                        "--max-filesize",
                        &bytes.to_string(),
                        "--output",
                    ])
                    .arg(target)
                    .arg("--")
                    .arg(source),
            )?;
            if !ok {
                return Err(invalid());
            }
        } else {
            // The preview has no public release server. Accept its companion
            // artifact from Downloads or an explicitly supplied local path.
            let source = if source.is_empty() {
                PathBuf::from(std::env::var_os("USERPROFILE").ok_or_else(invalid)?)
                    .join("Downloads")
                    .join(ARCHIVE)
            } else {
                PathBuf::from(source)
            };
            if !source.is_absolute() || !source.is_file() || source.metadata()?.len() != bytes {
                return Err(invalid());
            }
            fs::copy(source, target)?;
        }
        Ok(())
    }

    pub(crate) fn prepare(&self, data: &Path, scratch: &Path) -> io::Result<PathBuf> {
        let _guard = PREPARING.lock().unwrap_or_else(|e| e.into_inner());
        let (manifest, dir) = self.paths(data)?;
        let exe = dir.join("mora-worker.exe");
        let replacing = dir.symlink_metadata().is_ok();
        if replacing {
            check_dir(&dir)?;
            if manifest.verify(&dir).is_ok() {
                return Ok(exe);
            }
        }
        check_dir(scratch)?;
        let temp = scratch.join(format!("ingest-tools-{}", std::process::id()));
        fs::create_dir(&temp)?;
        let result = (|| {
            let archive = temp.join(ARCHIVE);
            self.fetch(&archive, manifest.bytes)?;
            if archive.metadata()?.len() != manifest.bytes || checksum(&archive)? != manifest.sha256
            {
                return Err(invalid());
            }
            let unpacked = temp.join("tools");
            fs::create_dir(&unpacked)?;
            // Windows' inbox tar has no XZ support. Stream the pinned archive
            // into the private staging directory without an intermediate tar.
            let file = io::BufReader::new(fs::File::open(&archive)?);
            tar::Archive::new(lzma_rust2::XzReader::new(file, false)).unpack(&unpacked)?;
            manifest.verify(&unpacked)?;
            if replacing {
                // Keep unknown files available for recovery. Never run them.
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| invalid())?
                    .as_nanos();
                fs::rename(&dir, data.join(format!(".mora-unverified-{nonce}")))?;
            }
            fs::rename(unpacked, dir)?;
            Ok(exe)
        })();
        let _ = fs::remove_dir_all(temp);
        result
    }

    pub(crate) fn installed(&self, data: &Path, remove: bool) -> io::Result<u64> {
        let (manifest, dir) = self.paths(data)?;
        if !dir.try_exists()? {
            return Ok(0);
        }
        let size = manifest.verify(&dir)?;
        if remove {
            fs::remove_dir_all(dir)?;
        }
        Ok(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_publish_verified_tools_and_reuse_them_offline() {
        let root = std::env::temp_dir().join(format!(
            "mora-tools-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let pack = root.join("input");
        fs::create_dir_all(&pack).unwrap();
        let scratch = crate::scratch::prepare(&root).unwrap();
        let source = root.join(ARCHIVE);
        let worker = pack.join("mora-worker.exe");
        fs::write(&worker, b"test worker").unwrap();
        // Test extraction with the same xz format as the generated artifact.
        let encoder =
            lzma_rust2::XzWriter::new(fs::File::create(&source).unwrap(), Default::default())
                .unwrap();
        let mut archive = tar::Builder::new(encoder);
        archive
            .append_path_with_name(&worker, "mora-worker.exe")
            .unwrap();
        archive.into_inner().unwrap().finish().unwrap();
        let original = fs::read(&source).unwrap();
        let manifest = serde_json::json!({
            "sha256": checksum(&source).unwrap(), "bytes": original.len(),
            "files": {"mora-worker.exe": checksum(&worker).unwrap()}
        });
        let tools = Tools {
            manifest: Box::leak(manifest.to_string().into_boxed_str()),
            source: Some(source.to_str().unwrap().to_owned()),
        };
        let (_, dest) = tools.paths(&root).unwrap();
        for broken in [vec![0; 8], vec![1; original.len()]] {
            fs::write(&source, broken).unwrap();
            assert!(tools.prepare(&root, &scratch).is_err());
            assert!(!dest.exists());
            assert!(crate::scratch::staging(&scratch).unwrap().is_empty());
        }
        fs::write(&source, &original).unwrap();
        let exe = tools.prepare(&root, &scratch).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"test worker");
        fs::remove_file(&source).unwrap();
        assert_eq!(tools.clone().prepare(&root, &scratch).unwrap(), exe);
        let extra = dest.join("other.dll");
        fs::write(&extra, b"unrelated").unwrap();
        assert!(tools.prepare(&root, &scratch).is_err());
        assert!(tools.installed(&root, true).is_err());
        assert!(extra.exists());
        fs::remove_file(extra).unwrap();
        assert_eq!(tools.installed(&root, true).unwrap(), 11);
        assert!(!exe.exists());
        fs::write(&source, original).unwrap();
        assert!(tools.prepare(&root, &scratch).unwrap().exists());
        fs::remove_dir_all(root).unwrap();
    }
}
