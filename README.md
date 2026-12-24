# FoxGloss

English | [简体中文](README.zh-CN.md)

A Windows desktop translation utility written in Rust and built on [FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh) and NSH. It stays in the system tray, opens lightweight floating windows on demand, and supports streaming LLM translation, screenshot OCR, and configurable HTTP/WebSocket providers.

> **Version:** `0.1.0-rc.2` · **Platform:** Windows 10 or later (x64) · **Rust:** `1.100.1` (Edition 2024) · **Repository:** [KenRouKoro/FoxGloss](https://github.com/KenRouKoro/FoxGloss) · **License:** [LGPL3-OC-1.0](#license)

## Features

- **Quick Translate:** Opens a floating window near the cursor for manual input, selection translation, or clipboard translation. Source text and reasoning output collapse independently; press `Enter` to retranslate and copy only the translated text.
- **Screenshot Translation:** Freezes the display under the cursor, crops the selected region in physical pixels, runs OCR, and displays the source text alongside the streaming translation in a split view. Switch OCR sources without re-capturing, press `Ctrl+Enter` to retranslate, or cancel with right-click or `Esc`. Source text is copied automatically after recognition by default (can be disabled in Settings).
- **Multi-Provider LLM Translation:** Supports OpenAI Responses, OpenAI Chat Completions, DeepSeek, Qwen, Gemini, OpenAI-compatible endpoints, and generic HTTP/WebSocket configurations. Includes upstream model discovery (using current unsaved endpoint and key), connection testing with time-to-first-token reporting, fallback model IDs, and configurable reasoning/thinking options.
- **Flexible Transport Layer:** Supports `auto_ws_then_http`, `web_socket_only`, and `http_sse_only` modes, HTTP/2 negotiation with optional HTTP/1.1 fallback, proxy URLs, timeouts, WebSocket warmup/heartbeat settings, and OpenAI Responses or generic JSONPath WebSocket presets.
- **Batching & Translation Agents:** Bind reusable prompt templates, glossaries, reasoning overrides, and batch execution policies (`single_prompt_packed` or `parallel_chunks` with NDJSON output mapping) to named translation agents.
- **Multiple OCR Backends & Fallback Chain:** Ships with built-in **Windows Media OCR** for out-of-the-box recognition, plus optional offline **PaddleOCR ONNX** (PP-OCRv5 Mobile, CPU or DirectML), **Vision LLM** OCR, and **Generic HTTP** OCR with JSONPath extraction. Also includes a detection probe for Windows 11 Snipping Tool (`WindowsOneOcrProbe`). Unusable sources fall through the configured fallback chain.
- **System Tray & Window Behavior:** Runs as a single-instance tray app. Quick translate, screenshot selector, and screenshot translation windows stay out of the taskbar, auto-close on blur (with a 150 ms grace period), and can be pinned. Only the Settings window appears on the taskbar while open.
- **Customizable Appearance & Localization:** Supports System/Light/Dark appearance, Glacier and Koro palettes, Outlined and Borderless frames, and `reduce_motion`. The interface follows the Windows display language by default and ships with Simplified Chinese, English, Japanese, Korean, Korean (DPRK), and Russian translations.
- **Secure Secret Storage:** API keys are stored in Windows Credential Manager via the `keyring` crate and referenced by `secret_ref` rather than written in plain text to the config file.

> **Note:** In-place **Image Overlay** rendering (`foxgloss-overlay`) is currently a placeholder. Planning types and layout ordering exist, while rendering onto the captured image is not yet implemented.

## Requirements

- **Runtime:** Windows 10 or later (x64). Non-Windows targets can run library checks and unit tests, but the desktop capture backend and application entrypoint require Windows.
- **Building from source:**
  - Rust toolchain `1.100.1` (pinned in `rust-toolchain.toml`, Edition 2024)
  - MSVC build tools and Windows SDK (for `rc.exe` icon embedding on `windows-msvc` targets)
  - Sibling checkout of [FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh) at `../FoxUI-nsh`

## Windows packages

Choose an x64 package from [Releases](https://github.com/KenRouKoro/FoxGloss/releases). Check its SHA-256 against the matching `-SHA256SUMS.txt` with `Get-FileHash`.

| Package | How to use it |
| --- | --- |
| `.zip` | Extract the entire folder and run `FoxGloss.exe`. |
| `.msi` | Run Windows Installer or use `msiexec /i "package.msi" /qn` for silent installation. |
| `-setup.exe` | Run the NSIS setup wizard or pass `/S` for silent installation. |

Both installers add a Start menu shortcut and install for the current user in `%LOCALAPPDATA%\Programs\FoxGloss`. Exit FoxGloss from the tray before upgrading. Use the same installer format for upgrades. To switch formats, uninstall the existing copy first. Uninstalling preserves settings, credentials and downloaded OCR models.

All Windows packages include the CPU and DirectML runtime. Standard packages download the models when you click **Install PP-OCRv5**. Packages marked `-offline` include the models for installation without a network connection.

### Updates

FoxGloss checks the public GitHub Releases list at startup and every 24 hours while running. If the API is unavailable, it tries the repository’s public Atom feed. These requests include the app version and never include your API keys, text, or images. To opt out, turn off **Settings → About and licenses → Check for updates automatically**. **Check for updates** still works manually.

The tray menu and settings show available updates. Release candidates receive newer RCs and stable releases. Stable versions receive only stable releases. **Download update…** opens the matching installer or portable ZIP in your browser and preserves the offline edition. If the asset list is unavailable, use **View release…** to choose the package. Exit FoxGloss from the tray before installing or replacing the extracted files. FoxGloss does not run installers automatically.

## Getting Started

1. Launch `foxgloss-app.exe` (or `FoxGloss.exe` in packaged builds). The app starts minimized to the system tray.
2. Open **Settings** from the tray icon.
3. Under **Models and transport**, add a model profile, choose a provider (official endpoints auto-fill), enter an API key, optionally fetch upstream models, and run **Save and test connection**.
4. Under **Translation agent**, create an agent bound to that model profile and set it as default.
5. Use a global shortcut or the tray menu to translate text or a screen region.

## Default Shortcuts

All shortcuts can be changed or cleared in **Settings → General and shortcuts**. Conflicts are checked before saving.

| Action | Default Shortcut | Description |
| --- | --- | --- |
| Screenshot translation | `Alt+W` | Freeze the current monitor, select a region, run OCR, and translate |
| Selection translation | `Alt+E` | Translate selected or copied text in the floating window |
| Quick translate | Unbound | Open the quick translate window for direct input |
| Image overlay | Unbound | Reserved for in-place screenshot overlay translation |
| Settings | Unbound | Open the Settings window |
| Clipboard watch | Unbound | Toggle clipboard monitoring (supports optional double-copy trigger) |

## Configuration

Settings are persisted atomically as JSON at:

```text
%APPDATA%\FoxGloss\config.json
```

API keys and credentials are never stored in `config.json`; validation rejects inline credentials and requires `secret_ref` entries backed by Windows Credential Manager.

The Settings window is organized into five sections:

- **General and shortcuts:** UI language, launch at startup, appearance, palette, frame style, reduced motion, target language, clipboard watch / double-copy interval, auto-copy OCR text, and global keybindings.
- **Models and transport:** Provider selection, HTTP/WebSocket endpoints, transport mode, HTTP/2 and proxy settings, reasoning mode/wire style, upstream model search, fallback models, and per-model connection tests.
- **Translation agent:** Model binding, prompt templates, glossaries, reasoning overrides, and batching limits (`max_items_per_chunk`, `max_chars_per_chunk`, `max_concurrency`).
- **OCR engines:** Default source, fallback chain order, Windows Media OCR language selection, PaddleOCR ONNX installation and performance settings, Vision LLM OCR, and Generic HTTP OCR with JSONPath extractors.
- **About and licenses:** Application logo, version information, and license links.

Use **Save settings** or `Ctrl+S` to validate and save all drafts across tabs.

### Optional Offline OCR (PP-OCRv5 ONNX)

Windows Media OCR works without additional downloads. To enable offline **PaddleOCR ONNX**:

1. Open **Settings → OCR engines**.
2. Select **PaddleOCR ONNX** and click the PP-OCRv5 install button.
   - If the binary was built with `FOXGLOSS_PADDLE_BUNDLE`, assets are extracted from the embedded archive.
   - Otherwise, FoxGloss downloads the pinned PP-OCRv5 Mobile assets (`oar-ocr` v0.3.0), verifying file sizes and SHA-256 digests before saving.
3. By default, models are stored in `%LOCALAPPDATA%\FoxGloss\models\pp-ocrv5` (existing files manually placed in `models/pp-ocrv5` under the working directory are still recognized). You can also configure a custom directory containing:
   - `pp-ocrv5_mobile_det.onnx`
   - `pp-ocrv5_mobile_rec.onnx`
   - `ppocrv5_dict.txt`

For faster first recognition, enable **Preload models at startup** in the PaddleOCR profile and save. Enabled sources load the detector and recognizer in the background at startup and when OCR settings are applied. The status under the switch shows when the models are loaded or released. Preloading is off by default and uses RAM or GPU memory when enabled.

Each OCR source has its own **Performance and memory** settings with three quick presets: **Performance**, **Balanced** (default), and **Low memory**. Switching presets updates only the four options below and keeps your model folder, DirectML and preload choices. Expand **Advanced settings** to adjust individual options manually (a **Custom** indicator appears when values differ from the presets). Click **Save settings** or press Ctrl+S to apply changes. Older profiles use balanced values for missing options.

| Preset | Text boxes per batch | ONNX threads | Unload when idle | Reuse DirectML GPU buffers |
| --- | --- | --- | --- | --- |
| Performance | Auto-tuned for this PC (12–32 on DirectML, 8–16 on CPU) | Auto-tuned for this PC (Auto on DirectML, 1–12 on CPU) | Never | On |
| Balanced | Auto (8 on DirectML, 4 on CPU) | Auto (2 on DirectML, up to 8 on CPU) | 2 min | On |
| Low memory | 2 | 2 | 30 sec | Off |

| Setting | When to adjust |
| --- | --- |
| Text boxes per batch | Try 4 or 2 for dense pages. All boxes are processed in batches. GPU memory use still depends on the input. |
| ONNX threads | CPU mode uses 4 if the system cannot report available parallelism. Manual choices persist across devices. This setting controls threads within ONNX operators. |
| Unload when idle | The timer starts when preloading or the latest inference finishes. The next request reloads the models. Choose a longer delay or **Never** for frequent use. |
| Reuse DirectML GPU buffers | Applies only to DirectML. Turn this off to reduce GPU memory use at the cost of slower recognition. |

In `config.json`, all four fields belong to the PaddleOCR `provider` object. Use `null` for automatic `region_batch_size` (1–64) or `threads` (1–256). Set `idle_timeout_secs` to `0` to keep the models loaded or `directml_memory_arena` to `false` to disable GPU buffer reuse.

**Use DirectML acceleration** requires a compatible DirectX 12 device and driver. Both Windows editions ship ONNX Runtime 1.24.4 with DirectML support and DirectML 1.15.4 next to the executable. Upgrading from RC1 reuses the existing models and leaves the old CPU DLL untouched. Keep the entire application folder together.

`ORT_DYLIB_PATH` takes priority over the bundled runtime. If it points to a CPU-only build, clear the override and restart FoxGloss, or disable DirectML. A standalone development build without the packaged DLLs can install a verified `onnxruntime-directml-1.24.4.dll` in the model directory and use the system DirectML library.

### Interface Languages

Supported UI languages (defaulting to the Windows display language):

- Simplified Chinese (`zh-CN`)
- English (`en`)
- Japanese (`ja`)
- Korean (`ko`)
- Korean (DPRK) (`ko-KP`)
- Russian (`ru`)

Translation resources live in [`crates/foxgloss-app/src/i18n/`](crates/foxgloss-app/src/i18n/). When adding or editing strings, preserve `{}` placeholder count and order, and keep template variables such as `{{source_lang}}` unchanged. Missing entries in non-Chinese locales fall back to English.

## Building from Source

FoxGloss expects `FoxUI-nsh` in the parent directory as a sibling folder named `FoxUI-nsh` (referenced by `Cargo.toml`, `nsh.json`, and `crates/foxgloss-app/build.rs`):

```text
parent/
├── FoxGloss/
└── FoxUI-nsh/
```

Clone both repositories and build:

```powershell
git clone https://github.com/KenRouKoro/FoxGloss.git FoxGloss
git clone https://github.com/KenRouKoro/FoxUI-nsh.git FoxUI-nsh
cd FoxGloss
cargo build --release --locked
```

The Windows MSVC build script automatically renders a multi-size application icon (`16`–`256` px) from `../FoxUI-nsh/assets/FoxDenLab.svg` using the Glacier theme and links it via `rc.exe`.

To embed the PP-OCRv5 Mobile models, set `FOXGLOSS_PADDLE_BUNDLE` to the model archive before running `cargo build`. Place the DLLs from the generated `runtime` folder next to the executable.

### Building Windows packages

Run these commands in PowerShell 7 on Windows x64. The script builds the application once per variant, verifies the portable WiX and NSIS tools, and writes the ZIP, MSI, NSIS installer and checksums to `dist/packages`.

```powershell
./ci/New-WindowsPackages.ps1
./ci/New-WindowsPackages.ps1 -BundleOcr
```

Run the first command for the standard build and the second for offline OCR. The build script verifies Microsoft’s pinned NuGet packages and includes the x64 runtime DLLs and notices in both editions.

Windows CI runs tests and packaging in parallel with separate Cargo dependency caches. It verifies both installers against the ZIP, checks that they block conflicting installations and tests removal. Choose **Run workflow** and enable `bundle_ocr` to build and test offline OCR.

### Running Checks and Tests

```powershell
cargo fmt -- --check
cargo check --locked
cargo test --locked
```

`crates/foxgloss-app/tests/desktop.rs` uses `nsh-testing` for headless UI tests, while `foxgloss-llm` and `foxgloss-ocr` include integration tests for SSE, HTTP/2, WebSocket, model discovery, and OCR providers.

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| [`crates/foxgloss-app`](crates/foxgloss-app) | NSH desktop application, tray integration, floating windows, settings UI, and localization (`paddle-onnx` enabled by default) |
| [`crates/foxgloss-core`](crates/foxgloss-core) | Configuration schema, atomic persistence, keyring secret store, hotkey validation, window policy, and shared data types |
| [`crates/foxgloss-llm`](crates/foxgloss-llm) | Streaming LLM translation engine (HTTP SSE, HTTP/2, WebSocket), reasoning wire formats, batching, and upstream model catalog |
| [`crates/foxgloss-ocr`](crates/foxgloss-ocr) | OCR provider registry, fallback chain, Windows Media OCR, optional PaddleOCR ONNX + installer, Vision LLM OCR, Generic HTTP OCR, and Windows 11 OneOCR probe |
| [`crates/foxgloss-capture`](crates/foxgloss-capture) | Windows monitor capture, DPI-aware physical pixel cropping, global hotkeys, selection handling, and clipboard watch |
| [`crates/foxgloss-overlay`](crates/foxgloss-overlay) | Render plan builder and placeholder renderer trait for future in-place image overlay translation |

Additional UI layout, window behavior, localization, and motion guidelines are documented in [`DESIGN.md`](DESIGN.md).

## License

FoxGloss is licensed under **LGPLv3 + Open Claude Clause (`LGPL3-OC-1.0`)**, SPDX identifier `LicenseRef-LGPL3-OpenClaude-1.0`. See [`LICENSE`](LICENSE), the [online license text](https://license.foxdenlab.dev/en/licenses/lgpl3-oc-1.0/), or the [license repository](https://github.com/KenRouKoro/licenses).

This license incorporates GNU LGPLv3 and GPLv3 as its baseline terms along with Part I (the Open Claude Reciprocal Model Disclosure Clause). It is **not** plain GNU LGPLv3/GPLv3, is **not** an OSI-approved open source license, and is not affiliated with or endorsed by the Free Software Foundation.

### Third-Party Notices

When distributing builds, retain the applicable notices in [`licenses/`](licenses/) and from [FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh):

| Component / Asset | License | Notice |
| --- | --- | --- |
| [FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh) (UI library & themes) | `LGPL-3.0-only` | [`LICENSE`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/LICENSE) |
| IBM Plex Sans SC (embedded font) | SIL Open Font License 1.1 | [`IBMPlexSansSC-LICENSE.txt`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/fonts/IBMPlexSansSC-LICENSE.txt) |
| Departure Mono (embedded font) | SIL Open Font License 1.1 | [`DepartureMono-LICENSE.txt`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/fonts/DepartureMono-LICENSE.txt) |
| Google Material Icons Outlined | Apache-2.0 | [`icons/LICENSE`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/icons/LICENSE) |
| PP-OCRv5 / OAR-OCR | Apache-2.0 | [`licenses/PP-OCRv5-OAR-OCR-Apache-2.0.txt`](licenses/PP-OCRv5-OAR-OCR-Apache-2.0.txt) |
| ONNX Runtime | MIT | [`licenses/ONNX-Runtime-LICENSE.txt`](licenses/ONNX-Runtime-LICENSE.txt) |
| Microsoft DirectML | Microsoft Software License Terms | `licenses/DirectML-LICENSE.txt` and `licenses/DirectML-ThirdPartyNotices.txt` in Windows packages |
| `unicode-ident` | `(MIT OR Apache-2.0) AND Unicode-3.0` | [`licenses/Unicode-3.0.txt`](licenses/Unicode-3.0.txt) |
