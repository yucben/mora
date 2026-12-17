"""PyInstaller entry point for the private UTF-8 worker protocol."""

import multiprocessing
import os
import sys


if __name__ == "__main__":
    multiprocessing.freeze_support()
    os.environ["YTDLP_NO_PLUGINS"] = "1"
    for stream in (sys.stdout, sys.stderr):
        if stream is not None:
            stream.reconfigure(encoding="utf-8", errors="replace", newline="\n")

    import ingest_worker

    raise SystemExit(ingest_worker.main())
