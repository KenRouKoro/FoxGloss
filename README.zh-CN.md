# FoxGloss

[English](README.md) | 简体中文

基于 Rust、[FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh) 与 NSH 构建的 Windows 桌面翻译工具。程序常驻系统托盘，按需打开轻量悬浮窗，支持流式 LLM 翻译、截图 OCR 以及可配置的 HTTP/WebSocket 服务商。

> **版本：** `0.1.0-rc.2` · **平台：** Windows 10 及以上（x64） · **Rust：** `1.100.1`（Edition 2024） · **仓库：** [KenRouKoro/FoxGloss](https://github.com/KenRouKoro/FoxGloss) · **许可证：** [LGPL3-OC-1.0](#许可证)

## 功能特性

- **快译：** 在光标附近打开悬浮窗，用于手动输入、划词或剪贴板翻译。原文与思考过程分别折叠；按 `Enter` 重译，复制时仅写入译文。
- **截图翻译：** 冻结光标所在显示器画面，按物理像素裁剪选区并执行 OCR，在上下分栏窗口中展示原文与流式译文。切换 OCR 识别源可复用裁剪图，按 `Ctrl+Enter` 重译，右键或按 `Esc` 取消。识别成功后默认自动复制原文（可在设置中关闭）。
- **多服务商 LLM 翻译：** 支持 OpenAI Responses、OpenAI Chat Completions、DeepSeek、Qwen、Gemini、OpenAI 兼容接口及通用 HTTP/WebSocket 配置。支持使用当前未保存的地址与密钥拉取上游模型列表、测试连接并报告首字耗时、配置备用模型 ID 以及推理/思考参数。
- **灵活的传输层：** 支持 `auto_ws_then_http`、`web_socket_only`、`http_sse_only` 三种模式，支持 HTTP/2 自动协商与 HTTP/1.1 回退、代理地址、连接与首字节超时、WebSocket 预热与心跳，以及 OpenAI Responses 和通用 JSONPath WebSocket 预设。
- **批量策略与翻译 Agent：** 将可复用的提示词模板、术语表、推理模式覆盖以及批量执行策略（`single_prompt_packed` 或 `parallel_chunks`，多条目通过 NDJSON 映射回填）绑定到独立的翻译 Agent。
- **多 OCR 源与回退链：** 内置开箱即用的 **Windows Media OCR**，同时支持可选的离线 **PaddleOCR ONNX**（PP-OCRv5 Mobile，CPU 或 DirectML）、**Vision LLM** OCR 以及基于 JSONPath 提取的**通用 HTTP** OCR。另提供 Windows 11 截图工具检测（`WindowsOneOcrProbe`）。当前识别源不可用时按配置的回退链依次尝试。
- **系统托盘与窗口行为：** 以单实例模式驻留系统托盘。快译、选区与截图翻译窗口不显示在任务栏中，失焦后自动关闭（含 150 ms 宽限期），支持固定窗口；仅设置窗在打开期间显示任务栏图标。
- **外观与多语言：** 支持跟随系统/明亮/暗黑外观、冰川（Glacier）与 Koro 两套配色、描边与无边框样式，以及减少动态效果。界面语言默认跟随 Windows 显示语言，内置简体中文、英语、日语、韩语、朝鲜语（DPRK）和俄语。
- **凭据安全存储：** API Key 通过 `keyring` 保存在 Windows 凭据管理器中，配置文件仅保存 `secret_ref` 引用，不写入明文密钥。

> **说明：** **原图覆写**渲染模块（`foxgloss-overlay`）目前仍为占位实现。已具备渲染计划构建与布局排序结构，将译文直接绘制回原图的功能尚未实现。

## 运行与构建要求

- **运行环境：** Windows 10 及以上（x64）。非 Windows 环境可执行库检查和单元测试，但桌面采集后端和应用入口需要 Windows。
- **从源码构建：**
  - Rust 工具链 `1.100.1`（已在 `rust-toolchain.toml` 中固定，Edition 2024）
  - MSVC 构建工具与 Windows SDK（用于在 `windows-msvc` 目标上通过 `rc.exe` 嵌入程序图标）
  - 同级目录下的 [FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh) 仓库（路径 `../FoxUI-nsh`）

## Windows 安装包

从 [Releases](https://github.com/KenRouKoro/FoxGloss/releases) 任选一种 x64 包。可用 `Get-FileHash` 计算文件的 SHA-256，与同一批次的 `-SHA256SUMS.txt` 核对。

| 文件 | 用法 |
| --- | --- |
| `.zip` | 完整解压后运行 `FoxGloss.exe`。 |
| `.msi` | 使用 Windows Installer 安装，静默安装命令为 `msiexec /i "安装包.msi" /qn`。 |
| `-setup.exe` | 按 NSIS 向导安装，添加 `/S` 可静默安装。 |

两种安装器都只为当前用户安装，安装目录为 `%LOCALAPPDATA%\Programs\FoxGloss`，并创建开始菜单快捷方式。升级前请先从托盘退出 FoxGloss，再运行同一格式的新版安装包。切换格式前需先卸载原版本。卸载保留设置、凭据和已下载的 OCR 模型。

两种版本都附带支持 CPU 和 DirectML 的运行库。普通版在点击**安装 PP-OCRv5** 后才下载模型。文件名带 `-offline` 的版本内嵌模型，断网时也可安装。

### 检查更新

FoxGloss 默认在启动时检查一次 GitHub 公开发布列表，持续运行时每 24 小时检查一次。API 不可用时会尝试官方仓库的 Atom 订阅源。请求包含应用版本，不会发送密钥、原文、译文或截图。可在**设置 → 关于与许可 → 自动检查更新**中关闭，关闭后仍可手动点击**检查更新**。

发现新版本后，托盘菜单和设置会提示。RC 版可接收更新的 RC 和正式版，正式版只接收正式版。点击**下载更新…**会在浏览器中下载同格式、同离线选项的安装包或便携包。如果未取得附件列表，可点击**查看发布页…**自行选择。请先从托盘退出 FoxGloss，再运行安装包或替换便携版文件。应用不会自动执行安装程序。

## 快速开始

1. 启动 `foxgloss-app.exe`（或发行包中的 `FoxGloss.exe`），程序会常驻系统托盘。
2. 通过托盘图标打开**设置**。
3. 在**模型与传输**中添加模型配置，选择服务商（官方端点会自动填充），填写 API Key，可按需拉取上游模型列表并执行**保存并测试连接**。
4. 在**翻译 Agent** 中创建 Agent 并绑定该模型，设为默认 Agent。
5. 使用全局快捷键或托盘菜单触发划词或截图翻译。

## 默认快捷键

所有快捷键均可在**设置 → 常规与快捷键**中修改或清空，保存前会自动检查冲突。

| 操作 | 默认快捷键 | 说明 |
| --- | --- | --- |
| 截图翻译 | `Alt+W` | 冻结当前显示器、框选区域、执行 OCR 并翻译 |
| 划词翻译 | `Alt+E` | 在悬浮窗中翻译选中或复制的文本 |
| 快译 | 未绑定 | 打开快译窗口直接输入待翻译内容 |
| 原图覆写 | 未绑定 | 预留给截图原图覆写翻译 |
| 设置 | 未绑定 | 打开设置窗口 |
| 剪贴板监听 | 未绑定 | 开关剪贴板监听（可选双击复制触发） |

## 配置说明

设置文件以原子写入方式保存在：

```text
%APPDATA%\FoxGloss\config.json
```

API Key 与凭据不会写入 `config.json`；配置校验会拒绝内联明文凭据，要求通过 `secret_ref` 引用 Windows 凭据管理器中的密钥。

设置窗口分为五个分页：

- **常规与快捷键：** 界面语言、开机启动、明暗外观、配色方案、边框样式、减少动态效果、目标语言、剪贴板监听与双击复制间隔、OCR 原文自动复制以及全局快捷键。
- **模型与传输：** 服务商选择、HTTP/WebSocket 端点、传输模式、HTTP/2 与代理配置、推理模式与协议格式、上游模型搜索、备用模型以及单模型连接测试。
- **翻译 Agent：** 绑定模型、提示词模板、术语表、推理模式覆盖与批量策略限制（`max_items_per_chunk`、`max_chars_per_chunk`、`max_concurrency`）。
- **OCR 引擎：** 默认识别源、回退链顺序、Windows Media OCR 语言、PaddleOCR ONNX 安装与性能设置、Vision LLM OCR 以及通用 HTTP OCR 与 JSONPath 提取规则。
- **关于与许可：** 应用徽标、版本信息与许可证链接。

点击**保存设置**或按 `Ctrl+S` 会统一校验并保存所有分页中的草稿。

### 可选离线 OCR（PP-OCRv5 ONNX）

Windows Media OCR 无需额外下载即可使用。如需启用离线 **PaddleOCR ONNX**：

1. 打开**设置 → OCR 引擎**。
2. 选择 **PaddleOCR ONNX**，点击 PP-OCRv5 安装按钮。
   - 若构建时通过 `FOXGLOSS_PADDLE_BUNDLE` 内嵌了离线包，安装时会直接从内置资源解压。
   - 否则会从固定版本发布源下载 PP-OCRv5 Mobile 模型资源（`oar-ocr` v0.3.0），校验文件大小和 SHA-256 后写入。
3. 模型默认存放于 `%LOCALAPPDATA%\FoxGloss\models\pp-ocrv5`（仍兼容手工放在当前工作目录 `models/pp-ocrv5` 下的文件）。也可以手动指定包含以下文件的自定义目录：
   - `pp-ocrv5_mobile_det.onnx`
   - `pp-ocrv5_mobile_rec.onnx`
   - `ppocrv5_dict.txt`

要缩短首次识别的等待时间，可在 PaddleOCR 配置中打开**启动时预加载模型**并保存。应用启动或 OCR 设置生效后，会在后台为已启用的来源加载检测和识别模型，开关下方显示加载和释放状态。预加载默认关闭，开启会提前占用内存或显存。

**性能与内存**按 OCR 来源单独保存，并提供**高性能**、**平衡**（默认）和**低显存**三档快捷预设。切换预设只修改下列四项，保留模型目录、DirectML 和预加载选择。点击**高级设置**展开下拉面板即可手动微调（修改后显示**自定义**）。点击**保存设置**或按 Ctrl+S 生效。旧配置缺少的选项会使用平衡值。

| 预设 | 每批文字框数 | ONNX 线程数 | 空闲后释放模型 | 复用 DirectML 显存缓冲池 |
| --- | --- | --- | --- | --- |
| 高性能 | 按当前 PC 自动计算（DirectML 12–32，CPU 8–16） | 按当前 PC 自动计算（DirectML 自动，CPU 1–12） | 从不释放 | 开启 |
| 平衡 | 自动（DirectML 为 8，CPU 为 4） | 自动（DirectML 为 2，CPU 最多 8） | 2 分钟 | 开启 |
| 低显存 | 2 | 2 | 30 秒 | 关闭 |

| 设置 | 调整建议 |
| --- | --- |
| 每批文字框数 | 长文本占用高时可选 4 或 2。所有文字框仍会分批识别。此项不限制显存总量。 |
| ONNX 线程数 | 无法获取可用并行度时，CPU 使用 4 个线程。此项只影响 ONNX 算子内的并行度。手动选择的数值在切换设备后保留。 |
| 空闲后释放模型 | 从预加载或最近一次实际推理结束后计时。释放后下次识别会重新加载。频繁使用可延长时间或选择**从不释放**。 |
| 复用 DirectML 显存缓冲池 | 仅 DirectML 生效。关闭可以减少显存占用，连续识别会变慢。 |

手动编辑 `config.json` 时，这四项位于 PaddleOCR 的 `provider` 对象。批量 `region_batch_size`（1–64）和线程数 `threads`（1–256）用 `null` 表示自动。空闲秒数 `idle_timeout_secs` 设为 `0` 表示常驻，`directml_memory_arena` 设为 `false` 关闭显存缓冲池。

**使用 DirectML 加速**需要兼容 DirectX 12 的设备和驱动。普通版和离线版都在程序目录附带支持 DirectML 的 ONNX Runtime 1.24.4 和 DirectML 1.15.4。从 RC1 升级时会复用已有模型，原目录中的旧 CPU 运行库会保留。请完整保留发行包内的文件。

`ORT_DYLIB_PATH` 优先于程序自带的运行库。若其指向仅支持 CPU 的版本，请取消该环境变量并重启 FoxGloss，或关闭 DirectML。未附带运行库的普通开发构建可以在模型目录安装经过校验的 `onnxruntime-directml-1.24.4.dll`，配合系统 DirectML 使用。

### 界面语言

界面语言默认跟随 Windows 显示语言，支持：

- 简体中文（`zh-CN`）
- English（`en`）
- 日本語（`ja`）
- 한국어（`ko`）
- 조선말 (DPRK)（`ko-KP`）
- Русский（`ru`）

语言资源位于 [`crates/foxgloss-app/src/i18n/`](crates/foxgloss-app/src/i18n/)。补充或修改文案时请保持 `{}` 占位符的数量与顺序一致，并原样保留 `{{source_lang}}` 等模板变量。其他语言中尚未翻译的条目会回退到英文。

## 从源码构建

FoxGloss 通过同级目录名 `FoxUI-nsh` 引用界面库（见 `Cargo.toml`、`nsh.json` 和 `crates/foxgloss-app/build.rs`），目录结构如下：

```text
parent/
├── FoxGloss/
└── FoxUI-nsh/
```

克隆主仓库与依赖仓库并执行构建：

```powershell
git clone https://github.com/KenRouKoro/FoxGloss.git FoxGloss
git clone https://github.com/KenRouKoro/FoxUI-nsh.git FoxUI-nsh
cd FoxGloss
cargo build --release --locked
```

在 Windows MSVC 目标下，构建脚本会读取 `../FoxUI-nsh/assets/FoxDenLab.svg` 与冰川配色生成多尺寸程序图标（`16`–`256` px），并通过 `rc.exe` 链接到可执行文件中。

如需在构建时嵌入 PP-OCRv5 Mobile 模型，可在运行 `cargo build` 前设置 `FOXGLOSS_PADDLE_BUNDLE` 指向模型压缩包，并将生成的 `runtime` 目录中的 DLL 放到程序旁边。

### 生成 Windows 安装包

在 Windows x64 上使用 PowerShell 7 执行下列命令。脚本每种版本只编译一次应用，下载并校验便携版 WiX 和 NSIS，将 ZIP、MSI、NSIS 安装包和校验文件写入 `dist/packages`。

```powershell
./ci/New-WindowsPackages.ps1
./ci/New-WindowsPackages.ps1 -BundleOcr
```

第一条生成普通版，第二条生成 OCR 离线版。打包脚本会校验固定版本的微软 NuGet 包，将 x64 运行库及许可声明放入两种发行包。

Windows CI 并行运行测试和打包，分别缓存 Cargo 依赖。CI 会核对两种安装器与便携包的文件，验证安装冲突拦截和卸载。手动运行工作流时勾选 `bundle_ocr` 即可构建并测试离线版。

### 检查与测试

```powershell
cargo fmt -- --check
cargo check --locked
cargo test --locked
```

`crates/foxgloss-app/tests/desktop.rs` 使用 `nsh-testing` 运行无窗口界面测试；`foxgloss-llm` 与 `foxgloss-ocr` 包含针对 SSE、HTTP/2、WebSocket、模型拉取与 OCR 源的集成测试。

## 工作区结构

| Crate | 职责 |
| --- | --- |
| [`crates/foxgloss-app`](crates/foxgloss-app) | NSH 桌面应用、系统托盘、悬浮窗、设置界面与多语言资源（默认启用 `paddle-onnx`） |
| [`crates/foxgloss-core`](crates/foxgloss-core) | 配置结构、原子写入、凭据管理器存储、快捷键校验、窗口策略与公共数据类型 |
| [`crates/foxgloss-llm`](crates/foxgloss-llm) | 流式 LLM 翻译引擎（HTTP SSE、HTTP/2、WebSocket）、推理参数格式、批量策略与上游模型列表拉取 |
| [`crates/foxgloss-ocr`](crates/foxgloss-ocr) | OCR 源注册表与回退链、Windows Media OCR、可选 PaddleOCR ONNX 与安装器、Vision LLM OCR、通用 HTTP OCR 及 Windows 11 OneOCR 检测 |
| [`crates/foxgloss-capture`](crates/foxgloss-capture) | Windows 屏幕采集、DPI 感知物理像素裁剪、全局快捷键、选区处理与剪贴板监听 |
| [`crates/foxgloss-overlay`](crates/foxgloss-overlay) | 面向后续原图覆写翻译的渲染计划构建与占位渲染接口 |

界面布局、窗口行为、语言资源与动效规范见 [`DESIGN.md`](DESIGN.md)。

## 许可证

FoxGloss 采用 **LGPLv3 + Open Claude Clause（`LGPL3-OC-1.0`）**，SPDX 标识为 `LicenseRef-LGPL3-OpenClaude-1.0`。完整条款见 [`LICENSE`](LICENSE)、[在线许可证文本](https://license.foxdenlab.dev/licenses/lgpl3-oc-1.0/)或[许可证仓库](https://github.com/KenRouKoro/licenses)。

该许可证以 GNU LGPLv3 和 GPLv3 为基础条款，并附加第一部分（Open Claude 互惠模型披露条款）。它**不是**标准 GNU LGPLv3/GPLv3，**不是** OSI 认证的开源许可证，亦与自由软件基金会（FSF）无关或未获其背书。

### 第三方声明

分发构建产物时，请保留 [`licenses/`](licenses/) 与 [FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh) 中的相关声明：

| 组件 / 资源 | 许可证 | 声明文件 |
| --- | --- | --- |
| [FoxUI-nsh](https://github.com/KenRouKoro/FoxUI-nsh)（界面库与主题） | `LGPL-3.0-only` | [`LICENSE`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/LICENSE) |
| IBM Plex Sans SC（内嵌字体） | SIL Open Font License 1.1 | [`IBMPlexSansSC-LICENSE.txt`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/fonts/IBMPlexSansSC-LICENSE.txt) |
| Departure Mono（内嵌字体） | SIL Open Font License 1.1 | [`DepartureMono-LICENSE.txt`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/fonts/DepartureMono-LICENSE.txt) |
| Google Material Icons Outlined | Apache-2.0 | [`icons/LICENSE`](https://github.com/KenRouKoro/FoxUI-nsh/blob/main/icons/LICENSE) |
| PP-OCRv5 / OAR-OCR | Apache-2.0 | [`licenses/PP-OCRv5-OAR-OCR-Apache-2.0.txt`](licenses/PP-OCRv5-OAR-OCR-Apache-2.0.txt) |
| ONNX Runtime | MIT | [`licenses/ONNX-Runtime-LICENSE.txt`](licenses/ONNX-Runtime-LICENSE.txt) |
| Microsoft DirectML | 微软软件许可条款 | Windows 发行包内的 `licenses/DirectML-LICENSE.txt` 和 `licenses/DirectML-ThirdPartyNotices.txt` |
| `unicode-ident` | `(MIT OR Apache-2.0) AND Unicode-3.0` | [`licenses/Unicode-3.0.txt`](licenses/Unicode-3.0.txt) |
