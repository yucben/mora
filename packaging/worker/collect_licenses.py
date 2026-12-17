#!/usr/bin/env python3
"""Collect third-party license files and notices for the packaged worker.

Runs inside the isolated packaging virtual environment created by build.ps1.
Only uses the Python standard library so it works before/after the locked
dependencies are installed.
"""

from __future__ import annotations

import argparse
import json
from importlib import metadata
from pathlib import Path
import re
import shutil
import sys


LICENSE_FILE_RE = re.compile(
    r"^(?:licen[cs]e|copying|notice|authors?|copyright)(?:[._-].*)?$",
    re.IGNORECASE,
)
SAFE_RE = re.compile(r"[^A-Za-z0-9._+-]+")


def _safe(value: str) -> str:
    cleaned = SAFE_RE.sub("_", value.strip()).strip("._")
    return cleaned or "unknown"


def _copy_unique(src: Path, out_dir: Path, base_name: str) -> str:
    dest = out_dir / base_name
    if dest.exists():
        index = 2
        while True:
            candidate = out_dir / f"{base_name}-{index}"
            if not candidate.exists():
                dest = candidate
                break
            index += 1
    shutil.copyfile(src, dest)
    return dest.name


def _license_metadata(meta: metadata.PackageMetadata) -> str:
    parts: list[str] = []
    expression = meta.get("License-Expression")
    if expression:
        parts.append(f"License-Expression: {expression.strip()}")
    raw_license = meta.get("License")
    if raw_license and raw_license.strip():
        cleaned = re.sub(r"\s+", " ", raw_license.strip())
        if len(cleaned) > 120:
            cleaned = cleaned[:117] + "..."
        parts.append(f"License: {cleaned}")
    classifiers = [
        c.strip()
        for c in (meta.get_all("Classifier") or [])
        if c.strip().startswith("License ::")
    ]
    if classifiers:
        parts.append("Classifiers: " + "; ".join(classifiers))
    return " | ".join(parts) if parts else "License metadata not declared in wheel METADATA"


def _write_ffmpeg_notice(out_dir: Path) -> None:
    text = """FFmpeg notice
=============

This package bundles an FFmpeg executable obtained from the pinned
imageio-ffmpeg wheel (see requirements-worker.lock). FFmpeg is a separate
program distributed under the GNU General Public License; see the FFmpeg
project at https://ffmpeg.org/legal.html for the exact version and license
of the bundled binary. The Mora project itself is licensed GPL-3.0-only;
see Mora-LICENSE.txt in this directory.
"""
    (out_dir / "FFmpeg-NOTICE.txt").write_text(text, encoding="utf-8", newline="\n")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, help="Directory to write licenses into")
    parser.add_argument("--project-license", default=None, help="Path to the project LICENSE file")
    args = parser.parse_args(argv)

    out_dir = Path(args.output).resolve()
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    entries: list[dict[str, object]] = []
    seen_distributions: set[tuple[str, str]] = set()
    for dist in sorted(
        metadata.distributions(),
        key=lambda d: ((d.metadata.get("Name") or "").lower(), d.version or ""),
    ):
        name = (dist.metadata.get("Name") or "unknown").strip()
        version = (dist.version or "unknown").strip()
        identity = (name.lower(), version.lower())
        if identity in seen_distributions:
            continue
        seen_distributions.add(identity)
        copied: list[str] = []

        for package_path in dist.files or []:
            rel = Path(str(package_path))
            if not LICENSE_FILE_RE.match(rel.name):
                continue
            try:
                source = Path(dist.locate_file(package_path))
            except Exception:
                continue
            if not source.is_file():
                continue
            dest_name = _copy_unique(
                source,
                out_dir,
                f"{_safe(name)}-{_safe(version)}-{_safe(rel.name)}",
            )
            copied.append(dest_name)

        raw_license = (dist.metadata.get("License") or "").strip()
        if not copied and raw_license and len(raw_license) > 80:
            dest_name = f"{_safe(name)}-{_safe(version)}-METADATA-LICENSE.txt"
            (out_dir / dest_name).write_text(raw_license + "\n", encoding="utf-8", newline="\n")
            copied.append(dest_name)

        project_urls = []
        for raw_url in dist.metadata.get_all("Project-URL") or []:
            label, sep, url = str(raw_url).partition(",")
            if sep:
                project_urls.append(f"{label.strip()}: {url.strip()}")
            elif raw_url.strip():
                project_urls.append(raw_url.strip())
        entries.append(
            {
                "name": name,
                "version": version,
                "license": _license_metadata(dist.metadata),
                "home_page": dist.metadata.get("Home-page") or "",
                "project_urls": project_urls,
                "license_files": copied,
            }
        )

    if args.project_license:
        project_license = Path(args.project_license).resolve()
        if not project_license.is_file():
            raise FileNotFoundError(f"Project license missing: {project_license}")
        _copy_unique(project_license, out_dir, "Mora-LICENSE.txt")

    # Include the Python runtime license that PyInstaller embeds.
    for candidate_name in ("LICENSE.txt", "LICENSE"):
        python_license = Path(sys.base_prefix) / candidate_name
        if python_license.is_file():
            _copy_unique(
                python_license,
                out_dir,
                f"Python-{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}.txt",
            )
            break

    _write_ffmpeg_notice(out_dir)

    lines = [
        "Mora worker third-party license notices",
        "=======================================",
        "",
        "This file lists Python distributions installed from",
        "packaging/worker/requirements-worker.lock and copied into the",
        "mora-worker.exe bundle. Full license texts are in this directory.",
        "",
    ]
    for entry in entries:
        lines.append(f"{entry['name']} {entry['version']}")
        lines.append(f"  {entry['license']}")
        if entry["home_page"]:
            lines.append(f"  Home-page: {entry['home_page']}")
        for url in entry["project_urls"]:
            lines.append(f"  {url}")
        if entry["license_files"]:
            lines.append("  Files: " + ", ".join(entry["license_files"]))
        lines.append("")

    (out_dir / "THIRD_PARTY_NOTICES.txt").write_text(
        "\n".join(lines), encoding="utf-8", newline="\n"
    )
    (out_dir / "manifest.json").write_text(
        json.dumps(entries, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"Collected licenses for {len(entries)} distributions into {out_dir}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
