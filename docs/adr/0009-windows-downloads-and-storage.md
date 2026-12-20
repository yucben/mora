# 0009 — Deliver a small Windows app and manage offline resources separately

Mora will aim for a Windows installer of 15 MB or less. The goal also covers reducing the total download through the first import and the space used on disk. Moving a large download to first use only changes when the learner waits.

## Baseline

The Windows x64 preview at `257e632` has a 144.5 MB installer. Extracting it yielded a 9.25 MB desktop executable and 506.0 MB of import and transcription tools. The first import downloads another 147.8 MB for the English speech model on a fresh machine. The installer and model together account for 292.2 MB before media downloads. All sizes use decimal MB.

## Delivery and updates

Mora manages the tools behind each feature automatically. Download large resources when needed and reuse local copies across sessions. Prepare and verify the required tools before starting the video lookup timeout. An update should transfer only the application or resource packages that changed. The trade-off is a possible wait on first use, particularly on a slow connection.

Keep [basic dictionary lookup](0006-segment-coaching.md) available offline with the app. Preserve local transcription once the required resources are present and offline practice with saved material. Keep heavy processing in [separate workers](0002-process-isolated-asr-and-ai-workers.md).

Favor Rust and native libraries where they reduce the total footprint. Evaluate a native transcription worker such as whisper.cpp, a smaller media toolchain and fewer Python dependencies. Compare alternatives on the same Windows machine and input set. Measure the installer, cumulative download, installed size, update size, startup time, memory use, transcription accuracy and YouTube import success before selecting replacements.

## Storage settings

Use **Storage** (存储空间) in Settings. Group space usage by learning content, offline resources, temporary cache and [Trash](0008-study-library-and-resume.md). Learners can clear the cache, remove optional downloads and empty Trash separately. Explain which feature will need a fresh download when removing a resource. Cache cleanup preserves saved media, progress, [study notes and their audio](0007-learner-controlled-review.md), and saved explanations.
