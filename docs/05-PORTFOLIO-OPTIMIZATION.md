# ChatLingo portfolio review — 2026-12-26

## Context and design direction

Reviewed the current 1.3.2 checkout, README, existing uncommitted changes,
all five research/design documents (00–04), frontend and translation pipeline.
The protected-term cache fix from the earlier review is present already.
The core product is a lightweight two-way AI conversation utility, not a
general-purpose language-learning or screen-capture suite. Preserve its
single-hotkey default and optional clipboard actions.

## Improvements implemented in this pass

| Area | Finding and change |
| --- | --- |
| Quickbar interaction | Added a contextual idle hint, readable progress state, explicit Cancel action and source/target locking during a request. Cancel keeps the source editable. Closing or reopening invalidates the previous request; a stale request cannot intentionally auto-paste after a new session opens. Cancel ends the local wait; it does not guarantee provider-side billing or execution cancellation. |
| Stale result safety | Source or target changes mark the existing result as stale and remove manual paste; late chunks and glossary warnings are filtered by request identity. |
| Comparative translation | A multi-engine request remains open for the user to pick a provider, with per-card copy/paste controls and errors for providers that fail. A failed provider is not pasteable. A Chinese reading target never auto-pastes. Single-engine preferences remain intact. |
| Translation fidelity | Reproduced a bug in which Restorer::finish discarded its own return value (e.g. a trailing version number or incomplete marker). Corrected the return and forwarded the final buffer to both single- and multi-engine streamed results. Added two regression tests. |
| Cache correctness | Comparison results cannot be faithfully replayed from a cache containing only the first provider's text. Bypass that cache and its in-flight deduplication for comparisons; single-provider cache identity includes provider, endpoint, model and the pre-existing protocol and glossary signature. |
| Markdown privacy | Reading-panel HTML remains sanitized and renders formatting/code, but no longer embeds external images, video, SVG, or active content from a translation response. |
| Visual polish | Compact idle and comparison guidance, clear error states, a dedicated cancel control, and consistent existing token-based styling, without expanding the floating window or disrupting established light/dark styles. |

Pre-existing user changes to History, Quickbar and other working files were
preserved. No credentials, user history, real translation text, external APIs,
configured account data, or release/remote deployment were used.

## Verification

From project root, run:
```powershell
npm.cmd run build -- --outDir .review-build/portfolio-20261226 --emptyOutDir false
node scripts/ui-smoke.mjs .review-build/portfolio-20261226
Set-Location src-tauri
cargo test --locked --offline --lib
```

The browser script uses an isolated headless Chromium/Edge session, the actual
built Quickbar and reading-panel entry points, a loopback mock IPC server and
synthetic translations. It checks readiness, cancellation/restart, stale
messages and stale paste protection, comparison selection and error handling,
Markdown formatting, and no embedded-media network requests. It does not exercise
native focus/keyboard hooks, real provider traffic, screenshot OCR, clipboard
monitor, or live auto-install. Those remain manual acceptance steps.

## Prioritized next steps from existing research

1. **P0 — native reliability and privacy.** Verify actual hotkey/focus across
   Windows apps using a dedicated synthetic data profile, and explicit
   clipboard behavior when foreground focus changes. Add request identity to
   concurrent reading-panel translations and a bounded clipboard ignore/cancel
   policy. The original design's local-first promise deserves explicit audit of
   credential storage (without reading real keys) and clipboard-monitor opt-in /
   per-application exclusions before adding additional automatic capture.
2. **P1 — optional Windows OCR.** SnowAir research makes the OS OCR provider a
   relatively contained, opt-in improvement for users who lack a vision LLM.
   Preserve an editable recognized-text step and make privacy/network mode visible;
   test mixed-script, scaling, missing language pack and corrupted image cases.
3. **P1 — selected text and keyboard UX.** Follow SnowAir's UI Automation approach
   with explicit opt-in and never capture password or protected fields. Start
   with UIA and a manual paste fallback; only offer clipboard copying if the
   app can restore it reliably. Add pinning, position persistence and keyboard
   accessibility rather than unrelated utility features.
4. **P2 — local offline translation.** Treat Bergamot as an opt-in engine and
   separately establish official distribution, architecture compatibility,
   checksum/signature verification, model pack lifecycle and glossary/format
   behavior. Follow the existing SnowAir design without copying third-party
   implementation or downloading unsigned binaries. No automatic online fallback
   unless the user chooses one.
5. **P2 — deeper comparison caching.** Replace the single-string cache with
   typed per-engine result envelopes and request-scoped progress; only then
   restore deduplication for comparisons. Add timing and partial-failure
   tests using mock providers.

The offline/OCR/selection integration involves native interfaces, dependencies,
and a fresh real-device acceptance test; it is deliberately not represented as
implemented in this pass. Avoid turning a lightweight translation flow into a
large feature menu. No release or version bump until a native acceptance pass.
