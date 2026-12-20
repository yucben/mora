# -*- mode: python ; coding: utf-8 -*-
"""PyInstaller onedir spec for src-tauri/worker/mora-worker.exe.

The build is driven by packaging/worker/build.ps1, which installs the locked
Windows x64 dependencies into an isolated venv and provides these env vars:
  MORA_REPO_ROOT, MORA_FFMPEG_EXE, MORA_DENO_EXE
"""

from pathlib import Path
import os

from PyInstaller.utils.hooks import collect_all


SPEC_DIR = Path(SPECPATH).resolve()
REPO_ROOT = Path(
    os.environ.get("MORA_REPO_ROOT") or (SPEC_DIR.parent.parent)
).resolve()
SCRIPTS_DIR = REPO_ROOT / "scripts"
ENTRY_SCRIPT = SPEC_DIR / "mora_worker_entry.py"

if not ENTRY_SCRIPT.is_file():
    raise SystemExit(f"Missing worker entry script: {ENTRY_SCRIPT}")
if not (SCRIPTS_DIR / "ingest_worker.py").is_file():
    raise SystemExit(f"Missing worker module under: {SCRIPTS_DIR}")

datas = []
binaries = []
hiddenimports = []

# yt-dlp loads extractors lazily and yt-dlp-ejs ships JS solver assets via
# importlib.resources; faster-whisper/ctranslate2 ship model/runtime data.
for package in (
    "faster_whisper",
    "ctranslate2",
    "tokenizers",
    "huggingface_hub",
    "yt_dlp",
    "yt_dlp_ejs",
):
    # PYZ already contains the modules. Collect assets and lazy imports
    # without shipping a second, uncompressed copy of their Python sources.
    pkg_datas, pkg_binaries, pkg_hidden = collect_all(package, include_py_files=False)
    datas += pkg_datas
    binaries += pkg_binaries
    hiddenimports += pkg_hidden

# av, onnxruntime, numpy, certifi, etc. are covered by
# PyInstaller/pyinstaller-hooks-contrib hooks. Keep explicit imports visible.
hiddenimports += [
    "av",
    "ctranslate2",
    "faster_whisper",
    "huggingface_hub",
    "numpy",
    "onnxruntime",
    "tokenizers",
    "yt_dlp",
    "yt_dlp_ejs.yt.solver",
]

ffmpeg_exe = os.environ.get("MORA_FFMPEG_EXE", "").strip()
if not ffmpeg_exe or not Path(ffmpeg_exe).is_file():
    raise SystemExit(f"MORA_FFMPEG_EXE is missing or not a file: {ffmpeg_exe!r}")
binaries.append((ffmpeg_exe, "."))

deno_exe = os.environ.get("MORA_DENO_EXE", "").strip()
if not deno_exe or not Path(deno_exe).is_file():
    raise SystemExit(f"MORA_DENO_EXE is missing or not a file: {deno_exe!r}")
binaries.append((deno_exe, "."))

a = Analysis(
    [str(ENTRY_SCRIPT)],
    pathex=[str(SCRIPTS_DIR)],
    binaries=binaries,
    datas=datas,
    hiddenimports=hiddenimports,
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[
        "imageio_ffmpeg",  # Its executable is staged as ffmpeg.exe above.
        "matplotlib",
        "PIL",
        "scipy",
        "tkinter",
        "torch",
        "transformers",
    ],
    noarchive=False,
    optimize=1,
)

pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    [("X utf8", None, "OPTION")],
    exclude_binaries=True,
    name="mora-worker",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    console=True,  # Rust uses CREATE_NO_WINDOW and pipes both streams
    disable_windowed_traceback=True,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    contents_directory="_internal",
)

coll = COLLECT(
    exe,
    a.binaries,
    a.datas,
    strip=False,
    upx=False,
    upx_exclude=[],
    name="mora-worker",
)
