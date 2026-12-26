# Windows screenshot OCR

The Windows EXE and NSIS candidate embeds Tesseract and five CPU language packs. The local setting uses Windows OCR when the running process has MSIX package identity. It uses the bundled engine in a standard EXE process. The settings page identifies the engine and displays its available languages. Older configurations still default to local OCR and keep their saved vision model. An unsupported explicit language prompts the user to choose a listed one.

Builds pin Tesseract and its source and language hashes through `tesseract-rs` and the Cargo lockfile. The five fast models are selected in `.cargo/config.toml`. Recognition uses the embedded model data and never downloads a language pack at runtime. The settings page contains the component licenses. Cloud OCR still requires selecting the cloud mode and confirming each crop.

The v1.4.0 prompt occurred before the selection overlay because NSIS started a process without MSIX package identity. The Windows SDK can pack the exact public v1.4.0 executable into a review MSIX. A trusted code-signing certificate is required to install it on ordinary machines. The existing Tauri updater key signs NSIS updater payloads. An MSIX publication would also need a package update channel that does not launch the NSIS updater.

[Windows.Media.Ocr support](https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr#remarks) · [MSIX signing](https://learn.microsoft.com/en-us/windows/msix/package/signing-package-overview) · [Tesseract](https://github.com/tesseract-ocr/tesseract)

## v1.4.0 development record

The `codex/windows-ocr` review branch builds on `optimization/2026-12-26` and keeps version 1.3.2. It adds an editable screenshot OCR flow with a Windows package-identity check and explicit consent before each cloud upload.

## Packaging decision

Microsoft supports `Windows.Media.Ocr` for desktop processes with package identity. ChatLingo’s standalone executable and NSIS installer launch unpackaged processes. The app uses `GetCurrentPackageFullName` to check identity before listing Windows OCR languages, opening a local capture, or recognizing text locally. On current Windows distributions the app explains the MSIX requirement and offers a manual cloud mode in settings. The Windows App SDK text recognition alternative currently requires an NPU.

[Windows.Media.Ocr support](https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr#remarks) · [Package identity check](https://learn.microsoft.com/en-us/windows/win32/api/appmodel/nf-appmodel-getcurrentpackagefullname) · [Windows AI OCR requirements](https://learn.microsoft.com/en-us/windows/ai/apis/text-recognition)

## Review notes

- Existing configurations keep their saved vision model and default to local mode. To resume vision OCR on a standalone or NSIS build, choose cloud in **剪贴板与截图**, save, and confirm **发送选区** for each crop.
- A local failure leaves cloud delivery inactive. The backend also rejects a submission if the capture mode differs from current settings or if cloud confirmation is missing.
- On a process with package identity, local language settings show installed recognizers and the recognizer matched to the Windows profile. An unavailable saved language stays visible, and the settings page tells the user how to install its OCR feature and refresh. Native recognition keeps line breaks and scales oversized selections to the system OCR dimension limit.

## Verification

```powershell
npm.cmd run build
node scripts/ui-smoke.mjs dist
Set-Location src-tauri
cargo test --locked --offline --lib
```

The Vite build and Vue type check passed. Browser smoke tests passed for Quickbar, the reading panel, settings, and screenshot selection. They cover existing cancellation and comparison behavior, Markdown media suppression, a missing saved OCR language, an unavailable backend and refresh, and local or explicitly confirmed cloud crop submission. Rust reported 16 passed and one ignored live-provider test, covering migration of the previous vision setting, mode changes during capture, missing cloud confirmation, and invalid input.

The native test accepts an unpackaged review executable built with the separate `com.remsy.chatlingo.ocrreview` identifier. Build the standalone and NSIS artifacts together with a temporary Tauri configuration override so the review process has its own single-instance identifier. The smoke script copies the supplied executable into a disposable portable profile. It submits a generated image through the real Quickbar IPC route, tests the package guard and its retry behavior, and sends confirmed requests only to a loopback fixture. It leaves the installed app and its shortcuts out of the test.

```powershell
$reviewConfig = Join-Path $env:TEMP 'chatlingo-ocr-review-tauri.json'
@{
  identifier = 'com.remsy.chatlingo.ocrreview'
  productName = 'ChatLingo OCR Review'
  bundle = @{ createUpdaterArtifacts = $false }
} | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath $reviewConfig -Encoding utf8
$env:CARGO_TARGET_DIR = 'C:/chatlingo-ocr-build'
npm.cmd run tauri -- build --config $reviewConfig
node scripts/ocr-native-smoke.mjs 'C:/chatlingo-ocr-build/release/chatlingo.exe'
```

On Windows build 19045, the optimized x64 standalone executable passed at `C:/chatlingo-ocr-build/release/chatlingo.exe`. The native test also passed with `chatlingo.exe` extracted from `C:/chatlingo-ocr-build/release/bundle/nsis/ChatLingo OCR Review_1.3.2_x64-setup.exe` into `C:/chatlingo-ocr-build/nsis-payload`. Both runs verified the MSIX error, repeated local failure, a rejected mode change, missing confirmation, invalid image data, and editable text after retrying a confirmed loopback failure. The NSIS acceptance covers the unpackaged payload process. A full setup run and the supported MSIX recognition and installed-language tests require a disposable Windows VM.

## Next milestone

Validate the Windows language-pack and recognition routes in a signed MSIX on a disposable Windows VM, including installed and missing languages and mixed-script images. If ChatLingo keeps NSIS and standalone as its primary delivery formats, first evaluate a supported CPU OCR backend for those formats. Verify distribution and language-pack integrity before enabling it. Keep release and installer migration work separate from this review.
