"""PyInstaller entry point for the private UTF-8 worker protocol."""

import multiprocessing
import sys


if __name__ == "__main__":
    multiprocessing.freeze_support()
    for stream in (sys.stdout, sys.stderr):
        if stream is not None:
            stream.reconfigure(encoding="utf-8", errors="replace", newline="\n")

    import ingest_worker

    raise SystemExit(ingest_worker.main())
