# 0004 — Mora Brand Identity, Monochrome Mark, 6:3:1 UI Tokens, and Local Variable Fonts

[ADR 0005](0005-light-reading-layout.md) supersedes the palette and layout. The brand and font decisions still apply.

The product is formally named **Mora** (all-caps wordmark `MORA`, with no invented Chinese translation), represented by a strictly monochrome double-arch tape-head gantry and center-dot mark, styled with a 6:3:1 Obsidian Shell (`#121316`/`#1A1C21`) and Warm Bone Deck (`#EAE6DE`/`#F5F2EC`) color system accented by Mineral Cobalt (`#2B6E8C`, dark telemetry `#56A3C8`), and typeset with locally bundled OFL-1.1 Latin variable fonts (`Geist` and `Geist Mono`) paired with the host OS native CJK sans-serif stack.

## Considered Options

- **Colored brand logo or accent-tinted app icon**: Rejected because the desktop icon and 40px topbar lockup must read as a neutral hardware-grade instrument mark (`#F2EFE9` warm bone rounded tile with `#1A1C20` black glyph, or pure light monochrome `#ECEAE4` on dark chrome) without competing with stage indicators or speech diagnostics.
- **All-dark cards or warm-red UI accent**: Rejected in favor of Scheme B (Obsidian Shell × Warm Bone Deck × Mineral Cobalt) because warm bone paper (`#EAE6DE`/`#F5F2EC`) provides high long-session reading and dictation comfort, separates instrument chrome from study content, and keeps Mineral Cobalt (`#2B6E8C`) 100% clear of the 4-tier speech Diff palette (`#166534` pass, `#92400E` inflection/homophone, `#9A3412` weak form, `#991B1B` blind spot).
- **Bundling CJK web fonts or loading Google Fonts from a CDN**: Rejected because full CJK font bundles add ~10 MB+ of startup payload and CDN requests violate offline-first local startup; bundling only `Geist` (29 KB Latin + 17 KB Latin-ext WOFF2) and `Geist Mono` (23 KB Latin + 15 KB Latin-ext WOFF2) via `unicode-range` while falling back to `PingFang SC` / `Microsoft YaHei UI` / `Noto Sans CJK SC` keeps primary Latin font payload at 52 KB with zero network calls.

## Consequences

- Canonical product and four-stage bilingual terms live in `GLOSSARY.md` (`Clip Selection / 选片`, `Blind Dictation / 盲听`, `Deep Understanding / 精解`, `Extreme Recitation / 背诵`) and drive `ui/i18n.js` without hardcoded duplicates.
- All UI surfaces derive colors and typography from the tokens in [ui/style.css](../../ui/style.css) (`--mora-shell-*`, `--mora-deck-*`, `--mora-accent*`, `--mora-diff-*`) so future Tauri 2 packaging inherits identical WCAG AA contrast on bone paper and dark shell chrome.
- `study-host` serves local static assets under `ui/assets/` and `ui/fonts/` (`png`, `svg`, `woff2`) with strict path-segment allowlisting and zero external requests.
