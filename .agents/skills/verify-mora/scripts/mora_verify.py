#!/usr/bin/env python3
"""Thin verification wrapper over Mora's existing Playwright scripts."""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[4]
HOST_BIN = ROOT / "target" / "release" / "study-host"
HOST_DEPFILE = ROOT / "target" / "release" / "study-host.d"
UI_DIR = ROOT / "ui"
SCRIPTS_DIR = ROOT / "scripts"
REQUIRED_UI = ("index.html", "app.js", "i18n.js", "theme.js")
IMAGE_EXTS = {".png", ".jpg", ".jpeg", ".webp"}


@dataclass(frozen=True)
class VerifyScript:
    stem: str
    group: str
    needs_numpy: bool = False

    @property
    def filename(self) -> str:
        return f"verify_{self.stem}.py"

    @property
    def path(self) -> Path:
        return SCRIPTS_DIR / self.filename


# Exact 17 Linux browser scripts matching .github/workflows/ci.yml order.
SCRIPTS: tuple[VerifyScript, ...] = (
    VerifyScript("e2e", "study-core-e2e"),
    VerifyScript("keyboard", "study-core-e2e"),
    VerifyScript("resume", "notes-and-blindspots"),
    VerifyScript("dictation", "study-core-e2e"),
    VerifyScript("theme", "theme-storage-windows"),
    VerifyScript("storage", "theme-storage-windows"),
    VerifyScript("notes", "notes-and-blindspots"),
    VerifyScript("note_recovery", "notes-and-blindspots"),
    VerifyScript("blindspots", "notes-and-blindspots"),
    VerifyScript("ranges", "study-core-e2e"),
    VerifyScript("context", "coach-dictionary-context"),
    VerifyScript("dictionary", "coach-dictionary-context"),
    VerifyScript("transcription", "import-and-transcription", needs_numpy=True),
    VerifyScript("import_recovery", "import-and-transcription", needs_numpy=True),
    VerifyScript("coach", "coach-dictionary-context"),
    VerifyScript("questions", "coach-dictionary-context"),
    VerifyScript("question_sources", "coach-dictionary-context"),
)

GROUPS: tuple[str, ...] = (
    "study-core-e2e",
    "notes-and-blindspots",
    "coach-dictionary-context",
    "import-and-transcription",
    "theme-storage-windows",
)


def encode(data: object) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2) + "\n"


def _parse_depfile(depfile: Path) -> list[Path] | None:
    if not depfile.is_file():
        return None
    text = depfile.read_text(encoding="utf-8", errors="replace").replace("\\\n", " ")
    deps: list[Path] = []
    for line in text.splitlines():
        if ":" not in line:
            continue
        _, rhs = line.split(":", 1)
        tokens = re.findall(r"(?:\\.|[^\s])+", rhs)
        for tok in tokens:
            deps.append(Path(tok.replace("\\ ", " ")))
    return deps or None


def check_binary_freshness() -> tuple[bool, str | None, str | None]:
    """Heuristic release binary freshness check using study-host.d when present."""
    required_manifests = (
        "Cargo.toml",
        "Cargo.lock",
        "crates/study-host/Cargo.toml",
        "crates/study-core/Cargo.toml",
    )
    for manifest in required_manifests:
        if not (ROOT / manifest).is_file():
            return False, manifest, f"Missing required manifest {manifest}"
    if not (HOST_BIN.is_file() and os.access(HOST_BIN, os.X_OK)):
        return False, None, "Missing release binary target/release/study-host; run: cargo build --workspace --release --locked"

    bin_mtime = HOST_BIN.stat().st_mtime
    base_inputs = [ROOT / m for m in required_manifests]
    deps = _parse_depfile(HOST_DEPFILE)
    if deps is not None:
        inputs: list[Path] = [*base_inputs, *deps]
    else:
        inputs = list(base_inputs)
        crates_dir = ROOT / "crates"
        if crates_dir.is_dir():
            for p in crates_dir.rglob("*"):
                if not p.is_file():
                    continue
                rel_parts = p.relative_to(crates_dir).parts
                if any(part.startswith(".") or part == "tests" for part in rel_parts):
                    continue
                if p.suffix in (".rs", ".toml"):
                    inputs.append(p)

    for p in inputs:
        if not p.is_file():
            rel = str(p.relative_to(ROOT)) if p.is_relative_to(ROOT) else str(p)
            return False, rel, f"Recorded build input missing ({rel}); rebuild with: cargo build --workspace --release --locked"
        if p.stat().st_mtime > bin_mtime:
            rel = str(p.relative_to(ROOT)) if p.is_relative_to(ROOT) else str(p)
            return False, rel, f"Release binary is older than {rel}; rebuild with: cargo build --workspace --release --locked"
    return True, None, None


def _playwright_cache_dirs() -> list[Path]:
    dirs: list[Path] = []
    pw_env = os.environ.get("PLAYWRIGHT_BROWSERS_PATH", "").strip()
    if pw_env and pw_env != "0":
        dirs.append(Path(pw_env).expanduser())
    xdg = os.environ.get("XDG_CACHE_HOME", "").strip()
    if xdg:
        dirs.append(Path(xdg).expanduser() / "ms-playwright")
    dirs.append(Path.home() / ".cache" / "ms-playwright")
    dirs.append(Path.home() / "Library" / "Caches" / "ms-playwright")
    return dirs


def find_chromium() -> tuple[str | None, str]:
    override = os.environ.get("PLAYWRIGHT_CHROMIUM_PATH", "").strip()
    if override:
        p = Path(override).expanduser().resolve()
        return (str(p), "env") if p.is_file() and os.access(p, os.X_OK) else (None, "env_missing")
    patterns = (
        "chromium-*/chrome-linux*/chrome",
        "chromium_headless_shell-*/chrome-headless-shell-linux*/chrome-headless-shell",
        "chromium-*/chrome-mac*/Chromium.app/Contents/MacOS/Chromium",
        "chromium_headless_shell-*/chrome-headless-shell-mac*/chrome-headless-shell",
    )
    for cache in _playwright_cache_dirs():
        if not cache.is_dir():
            continue
        for pat in patterns:
            matches = sorted(
                (p for p in cache.glob(pat) if p.is_file() and os.access(p, os.X_OK)),
                reverse=True,
            )
            if matches:
                return str(matches[0].resolve()), "playwright_cache"
    for name in ("chromium", "chromium-browser", "google-chrome", "google-chrome-stable"):
        found = shutil.which(name)
        if found:
            return str(Path(found).resolve()), "system"
    return None, "missing"


def find_uv() -> str | None:
    found = shutil.which("uv")
    if found:
        return found
    candidate = Path.home() / ".local" / "bin" / "uv"
    if candidate.is_file() and os.access(candidate, os.X_OK):
        return str(candidate)
    return None


def git_head() -> str:
    proc = subprocess.run(
        ["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"],
        capture_output=True,
        text=True,
        check=False,
    )
    return proc.stdout.strip() if proc.returncode == 0 else ""


def doctor() -> dict[str, object]:
    issues: list[str] = []
    if sys.version_info < (3, 10):
        issues.append(f"Python 3.10+ required by Mora worker scripts (found {sys.version.split()[0]})")

    bin_ok, stale_source, bin_issue = check_binary_freshness()
    if bin_issue:
        issues.append(bin_issue)

    missing_ui = [name for name in REQUIRED_UI if not (UI_DIR / name).is_file()]
    if missing_ui:
        issues.append(f"Missing UI files under ui/: {', '.join(missing_ui)}")

    missing_scripts = [s.filename for s in SCRIPTS if not s.path.is_file()]
    if missing_scripts:
        issues.append(f"Missing verify scripts under scripts/: {', '.join(missing_scripts)}")

    uv_bin = find_uv()
    py_playwright: bool | None = None
    py_numpy: bool | None = None
    if uv_bin is None:
        py_playwright = importlib.util.find_spec("playwright") is not None
        py_numpy = importlib.util.find_spec("numpy") is not None
        if not py_playwright:
            issues.append("Neither uv nor Python playwright package is available")

    chromium_path, chromium_source = find_chromium()
    if chromium_source == "env_missing":
        issues.append("PLAYWRIGHT_CHROMIUM_PATH is set but does not point to an executable file")
    elif chromium_path is None:
        issues.append(
            "No Chromium executable found; install with: "
            "uv run --with playwright playwright install --with-deps --only-shell chromium "
            "(or set PLAYWRIGHT_CHROMIUM_PATH)"
        )

    return {
        "ok": not issues,
        "repo_root": str(ROOT),
        "git_head": git_head(),
        "python_version": sys.version.split()[0],
        "host_bin": str(HOST_BIN),
        "host_bin_ready": bin_ok,
        "stale_source": stale_source,
        "depfile_used": HOST_DEPFILE.is_file(),
        "uv_bin": uv_bin,
        "python_playwright": py_playwright,
        "python_numpy": py_numpy,
        "chromium_path": chromium_path,
        "chromium_source": chromium_source,
        "scripts_count": len(SCRIPTS),
        "issues": issues,
    }


def resolve_target(target: str) -> tuple[str, list[VerifyScript]]:
    if target == "all":
        return "all", list(SCRIPTS)
    if target in GROUPS:
        return target, [s for s in SCRIPTS if s.group == target]
    normalized = target.removesuffix(".py").removeprefix("verify_")
    for s in SCRIPTS:
        if s.stem == normalized:
            return s.stem, [s]
    valid = ", ".join(["all", *GROUPS, *(s.stem for s in SCRIPTS)])
    raise ValueError(f"Unknown feature target {target!r}. Valid targets: {valid}")


def _is_darwin_system_alias(path: Path) -> bool:
    if sys.platform != "darwin":
        return False
    return (str(path) == "/tmp" and path.resolve() == Path("/private/tmp")) or (
        str(path) == "/var" and path.resolve() == Path("/private/var")
    )


def ensure_safe_proof_dir(raw: Path | None, label: str) -> Path:
    if raw is None:
        path = Path(tempfile.mkdtemp(prefix=f"mora-verify-{label}-"))
        os.chmod(path, 0o700)
        return path.resolve()
    candidate = raw.expanduser()
    if not candidate.is_absolute():
        candidate = Path.cwd() / candidate
    if candidate.is_symlink():
        raise ValueError(f"Refusing symlink evidence directory: {candidate}")
    for ancestor in candidate.parents:
        if ancestor == Path("/"):
            break
        if ancestor.is_symlink() and not _is_darwin_system_alias(ancestor):
            raise ValueError(f"Refusing evidence directory under symlink ancestor: {ancestor}")
    if candidate.exists():
        if not candidate.is_dir():
            raise ValueError(f"Evidence path exists and is not a directory: {candidate}")
        if any(candidate.iterdir()):
            raise ValueError(f"Evidence directory must be new or empty (refusing reused dir): {candidate}")
        os.chmod(candidate, 0o700)
    else:
        candidate.mkdir(mode=0o700, parents=True, exist_ok=False)
    if candidate.is_symlink():
        raise ValueError(f"Refusing symlink evidence directory: {candidate}")
    return candidate.resolve()


def write_atomic_text(directory: Path, filename: str, content: str) -> Path:
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError(f"Target directory must be a real directory: {directory}")
    target = directory / filename
    fd, tmp_name = tempfile.mkstemp(prefix=".tmp-", suffix=".tmp", dir=str(directory))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(content)
        os.replace(tmp_name, target)
    except BaseException:
        Path(tmp_name).unlink(missing_ok=True)
        raise
    return target


def build_env(shots_dir: Path, chromium_path: str | None) -> dict[str, str]:
    env = dict(os.environ)
    env.pop("PYTHONOPTIMIZE", None)
    raw_existing = [env.get("NO_PROXY", "").strip(), env.get("no_proxy", "").strip()]
    if "*" in raw_existing:
        no_proxy_val = "*"
    else:
        merged: list[str] = []
        seen: set[str] = set()
        for raw in (*raw_existing, "127.0.0.1", "localhost", "::1"):
            for item in raw.split(","):
                host = item.strip()
                if host and host.lower() not in seen:
                    seen.add(host.lower())
                    merged.append(host)
        no_proxy_val = ",".join(merged)
    env["NO_PROXY"] = no_proxy_val
    env["no_proxy"] = no_proxy_val
    env["VERIFY_SHOT_DIR"] = str(shots_dir)
    if chromium_path:
        env["PLAYWRIGHT_CHROMIUM_PATH"] = chromium_path
    return env


def _pgid_alive(pgid: int) -> bool:
    try:
        os.killpg(pgid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def terminate_group(pgid: int, proc: subprocess.Popen[str]) -> None:
    prev_int = signal.signal(signal.SIGINT, signal.SIG_IGN)
    prev_term = signal.signal(signal.SIGTERM, signal.SIG_IGN)
    try:
        if _pgid_alive(pgid):
            try:
                os.killpg(pgid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            deadline = time.monotonic() + 5.0
            while time.monotonic() < deadline:
                proc.poll()
                if not _pgid_alive(pgid):
                    break
                time.sleep(0.1)
        if _pgid_alive(pgid):
            try:
                os.killpg(pgid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            deadline = time.monotonic() + 3.0
            while _pgid_alive(pgid) and time.monotonic() < deadline:
                proc.poll()
                time.sleep(0.05)
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            pass
    finally:
        signal.signal(signal.SIGINT, prev_int)
        signal.signal(signal.SIGTERM, prev_term)


def run_script(
    script: VerifyScript,
    *,
    uv_bin: str | None,
    env: dict[str, str],
    logs_dir: Path,
    timeout_s: int,
) -> dict[str, object]:
    if uv_bin is not None:
        argv = [uv_bin, "run", "--python", ">=3.10", "--with", "playwright"]
        if script.needs_numpy:
            argv.extend(["--with", "numpy"])
        argv.extend(["python3", str(script.path)])
    else:
        argv = [sys.executable, str(script.path)]

    started = time.monotonic()
    timed_out = False
    interrupted = False
    proc: subprocess.Popen[str] | None = None
    pgid: int | None = None
    output = ""
    log_name = f"{script.filename.removesuffix('.py')}.log"
    try:
        prev_term = signal.signal(signal.SIGTERM, signal.SIG_IGN)
        try:
            proc = subprocess.Popen(
                argv,
                cwd=str(ROOT),
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                encoding="utf-8",
                errors="replace",
                start_new_session=True,
            )
            pgid = proc.pid
        finally:
            signal.signal(signal.SIGTERM, prev_term)
        output, _ = proc.communicate(timeout=timeout_s)
    except subprocess.TimeoutExpired:
        timed_out = True
        if proc is not None and pgid is not None:
            terminate_group(pgid, proc)
            try:
                output, _ = proc.communicate(timeout=5)
            except Exception:
                output = ""
    except BaseException:
        interrupted = True
        if proc is not None and pgid is not None:
            terminate_group(pgid, proc)
            try:
                output, _ = proc.communicate(timeout=2)
            except Exception:
                output = ""
        write_atomic_text(logs_dir, log_name, output)
        raise
    finally:
        if proc is not None and pgid is not None and _pgid_alive(pgid):
            terminate_group(pgid, proc)

    elapsed = round(max(0.0, time.monotonic() - started), 3)
    write_atomic_text(logs_dir, log_name, output)
    tail_lines = output.splitlines()[-20:]
    return {
        "script": script.filename,
        "group": script.group,
        "argv": argv,
        "returncode": -1 if (timed_out or interrupted or proc is None) else proc.returncode,
        "timed_out": timed_out,
        "duration_s": elapsed,
        "log": f"logs/{log_name}",
        "output_tail": "\n".join(tail_lines),
    }


def cmd_run(args: argparse.Namespace) -> dict[str, object]:
    health = doctor()
    if not health["ok"]:
        return {"ok": False, "doctor": health, "error": "Doctor checks failed; fix issues before driving"}

    label, selected = resolve_target(args.feature)
    uv_bin = health["uv_bin"] if isinstance(health["uv_bin"], str) else None
    if uv_bin is None and any(s.needs_numpy for s in selected) and not health["python_numpy"]:
        return {
            "ok": False,
            "doctor": health,
            "error": "Selected import/transcription script requires numpy when uv is unavailable",
        }

    proof_dir = ensure_safe_proof_dir(args.evidence_dir, label)
    logs_dir = proof_dir / "logs"
    shots_dir = proof_dir / "shots"
    logs_dir.mkdir(mode=0o700, exist_ok=False)
    shots_dir.mkdir(mode=0o700, exist_ok=False)

    env = build_env(shots_dir, health["chromium_path"] if isinstance(health["chromium_path"], str) else None)

    prev_sigterm = signal.getsignal(signal.SIGTERM)

    def _handle_sigterm(_signum: int, _frame: object) -> None:
        raise KeyboardInterrupt("Received SIGTERM")

    signal.signal(signal.SIGTERM, _handle_sigterm)
    outcomes: list[dict[str, object]] = []
    interrupted_err: str | None = None
    try:
        for script in selected:
            outcome = run_script(script, uv_bin=uv_bin, env=env, logs_dir=logs_dir, timeout_s=args.timeout)
            outcomes.append(outcome)
            if outcome["returncode"] != 0 and args.fail_fast:
                break
    except BaseException as exc:
        interrupted_err = f"{type(exc).__name__}: {exc}"
        raise
    finally:
        signal.signal(signal.SIGTERM, prev_sigterm)
        all_shot_files = sorted(str(p.relative_to(proof_dir)) for p in shots_dir.rglob("*") if p.is_file())
        screenshots = [f for f in all_shot_files if Path(f).suffix.lower() in IMAGE_EXTS]
        shot_artifacts = [f for f in all_shot_files if Path(f).suffix.lower() not in IMAGE_EXTS]
        report_name = f"proof-{label}.json"
        existing_files = sorted(
            str(p.relative_to(proof_dir))
            for p in proof_dir.rglob("*")
            if p.is_file() and p.name != report_name
        )
        surviving = sorted([*existing_files, report_name])
        summary: dict[str, object] = {
            "ok": interrupted_err is None and all(o["returncode"] == 0 for o in outcomes) and len(outcomes) == len(selected),
            "target": label,
            "report": report_name,
            "doctor": health,
            "evidence_dir": str(proof_dir),
            "results": outcomes,
            "screenshots": screenshots,
            "shot_artifacts": shot_artifacts,
            "surviving_files": surviving,
        }
        if interrupted_err is not None:
            summary["interrupted"] = interrupted_err
        write_atomic_text(proof_dir, report_name, encode(summary))

    return summary


def cmd_list() -> dict[str, object]:
    grouped: dict[str, list[dict[str, object]]] = {g: [] for g in GROUPS}
    for s in SCRIPTS:
        grouped[s.group].append({"stem": s.stem, "script": s.filename, "needs_numpy": s.needs_numpy})
    return {
        "ok": True,
        "groups": grouped,
        "windows_ci_only": "scripts/verify_windows.py (.github/workflows/windows.yml)",
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("doctor", help="Read-only readiness check for release binary, UI, scripts, and Chromium")
    sub.add_parser("list", help="List feature groups and mapped verify_*.py scripts")
    run_p = sub.add_parser("run", help="Run doctor and execute mapped verification scripts with retained proof")
    run_p.add_argument("--feature", required=True, help="Feature group, single script stem, or 'all'")
    run_p.add_argument("--evidence-dir", type=Path, default=None, help="New or empty directory for JSON proof, logs, and screenshots")
    run_p.add_argument("--timeout", type=int, default=300, help="Per-script timeout in seconds (default: 300)")
    run_p.add_argument("--fail-fast", action="store_true", help="Stop on the first failing script")
    args = parser.parse_args(argv)

    try:
        if args.command == "doctor":
            result = doctor()
        elif args.command == "list":
            result = cmd_list()
        else:
            if args.timeout < 1:
                raise ValueError("--timeout must be a positive integer")
            result = cmd_run(args)
    except Exception as exc:
        result = {"ok": False, "error": str(exc)}

    print(encode(result), end="")
    return 0 if result.get("ok") else 1


if __name__ == "__main__":
    raise SystemExit(main())
