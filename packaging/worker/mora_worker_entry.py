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

    if sys.argv[1:2] == ["self-test"]:
        from yt_dlp.extractor.youtube import YoutubeIE
        from yt_dlp_ejs.yt import solver

        if not (YoutubeIE.suitable("https://youtu.be/abcdefghijk") and solver.core() and solver.lib()):
            raise RuntimeError("Incomplete YouTube extractor or JavaScript assets")

    import ingest_worker

    raise SystemExit(ingest_worker.main())
