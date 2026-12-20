"""Build the optional tools archive. Only verified build inputs enter the manifest."""
import hashlib
import json
from pathlib import Path
import tarfile

ROOT = Path(__file__).resolve().parents[2] / "src-tauri"


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def make_package(worker, dest):
    paths = sorted(p for p in worker.rglob("*") if p.is_file())
    assert worker / "mora-worker.exe" in paths
    dest.mkdir(parents=True, exist_ok=True)
    archive = dest / "mora-worker.tar.xz"
    with tarfile.open(archive, "w:xz", preset=7) as tar:
        for path in paths:
            assert not path.is_symlink()
            info = tar.gettarinfo(str(path), path.relative_to(worker).as_posix())
            assert info.isfile()
            info.uid = info.gid = info.mtime = 0
            info.uname = info.gname = ""
            with path.open("rb") as src:
                tar.addfile(info, src)
    details = {
        "sha256": digest(archive),
        "bytes": archive.stat().st_size,
        "files": {p.relative_to(worker).as_posix(): digest(p) for p in paths},
    }
    (dest / "manifest.json").write_text(json.dumps(details), encoding="utf-8")
    print("Tool package bytes", details["bytes"], "sha256", details["sha256"],
          "installed", sum(p.stat().st_size for p in paths), flush=True)


if __name__ == "__main__":
    make_package(ROOT / "worker", ROOT / "worker-package")
