pub(super) fn get(source: &str) -> &str {
    match source {
        "自动检查更新" => "Check for updates automatically",
        "检查更新" => "Check for updates",
        "正在检查更新…" => "Checking for updates…",
        "无法检查更新，请稍后重试。" => "Couldn’t check for updates. Try again later.",
        "已是最新版本" => "You’re up to date",
        "自动检查已关闭" => "Automatic checks are off",
        "有可用更新" => "Update available",
        "发现新版本 v{}" => "Version {} is available",
        "下载更新…" => "Download update…",
        "查看发布页…" => "View release…",
        "无法打开浏览器，请访问 {}" => "Couldn’t open your browser. Visit {}",
        "当前 ONNX Runtime 不支持 DirectML。请取消 ORT_DYLIB_PATH 覆盖后重启，或关闭 DirectML。" => {
            "This ONNX Runtime lacks DirectML support. Unset ORT_DYLIB_PATH and restart FoxGloss, or turn off DirectML."
        }
        "Windows 发行包已包含支持 DirectML 的 ONNX Runtime。" => {
            "Windows packages include ONNX Runtime with DirectML support."
        }
        "跟随系统" => "Follow system",
        "界面语言" => "Interface language",
        "切换到明亮模式" => "Switch to light mode",
        "切换到暗黑模式" => "Switch to dark mode",
        "简体中文" => "Simplified Chinese",
        "英语" => "English",
        "English" => "English",
        "日语" => "Japanese",
        "日本語" => "Japanese",
        "韩语" => "Korean",
        "한국어" => "Korean",
        "朝鲜语（DPRK）" => "Korean (DPRK)",
        "조선말 (DPRK)" => "Korean (DPRK)",
        "俄语" => "Russian",
        "Русский" => "Russian",
        "繁體中文" => "Traditional Chinese",
        "法语" => "French",
        "德语" => "German",
        "西班牙语" => "Spanish",
        "FoxGloss 设置" => "FoxGloss Settings",
        "FoxGloss 启动失败" => "FoxGloss failed to start",
        "划词翻译" => "Selection translation",
        "设置" => "Settings",
        "收起侧栏" => "Collapse sidebar",
        "展开侧栏" => "Expand sidebar",
        "调整分栏大小" => "Resize panes",
        "内容滚动条" => "Content scrollbar",
        "侧栏滚动条" => "Sidebar scrollbar",
        "布局滚动条" => "Layout scrollbar",
        "撤销" => "Undo",
        "重做" => "Redo",
        "剪切" => "Cut",
        "复制" => "Copy",
        "粘贴" => "Paste",
        "删除" => "Delete",
        "全选" => "Select all",
        "快译" => "Quick translate",
        "截图选区" => "Screenshot selection",
        "截图翻译" => "Screenshot translation",
        "提字翻译" => "OCR translation",
        "退出" => "Quit",
        "关闭" => "Close",
        "拖动框选，右键取消" => "Drag to select, right-click to cancel",
        "翻译 Agent" => "Translation agent",
        "目标语言" => "Target language",
        "固定窗口" => "Pin window",
        "已复制" => "Copied",
        "复制译文" => "Copy translation",
        "思考过程" => "Reasoning",
        "打开设置" => "Open settings",
        "正在思考" => "Thinking",
        "已停止" => "Stopped",
        "输入原文后翻译" => "Enter source text before translating",
        "请先在设置中添加模型和翻译 Agent" => {
            "Add a model and translation agent in Settings first"
        }
        "翻译中…" => "Translating…",
        "正在识别文字…" => "Recognizing text…",
        "已复制原文" => "Source copied",
        "输入或粘贴原文" => "Enter or paste source text",
        "停止生成" => "Stop generation",
        "重新翻译" => "Translate again",
        "推理" => "Reasoning",
        "非推理" => "No reasoning",
        "默认" => "Default",
        "原文" => "Source",
        "编辑原文" => "Edit source",
        "推理重译" => "Reasoning",
        "切换推理模式并重新翻译" => "Switch reasoning mode and translate again",
        "请切换到提字翻译" => "Switch to OCR translation",
        "提字模式" => "OCR text",
        "覆写模式" => "Overlay",
        "原图覆写" => "Image overlay",
        "OCR 源" => "OCR source",
        "重新截图" => "Capture again",
        "原文   Ctrl+Enter 重译" => "Source   Ctrl+Enter to translate again",
        "合并段落" => "Merge paragraphs",
        "合并自动换行的段落" => "Merge soft-wrapped lines into paragraphs",
        "OCR 原文" => "OCR source text",
        "译文" => "Translation",
        "复制原文" => "Copy source",
        "重译" => "Translate again",
        "常规与快捷键" => "General and shortcuts",
        "模型与传输" => "Models and transport",
        "OCR 引擎" => "OCR engines",
        "关于与许可" => "About and licenses",
        "设置分组" => "Settings groups",
        "已保存" => "Saved",
        "正在拉取模型…" => "Fetching models…",
        "已保存当前模型，正在测试连接…" => {
            "Current model saved. Testing connection…"
        }
        "保存设置" => "Save settings",
        "术语表" => "Glossary",
        "添加术语" => "Add term",
        "删除术语" => "Delete term",
        "原词" => "Source term",
        "译名" => "Translation",
        "大小写" => "Case",
        "推理覆盖" => "Reasoning override",
        "跟随模型" => "Follow model",
        "服务端默认" => "Server default",
        "开启推理" => "Enable reasoning",
        "默认 Agent" => "Default agent",
        "设为默认" => "Set as default",
        "批量与上下文" => "Batch and context",
        "批量方式" => "Batch mode",
        "合并请求" => "Packed request",
        "分块并发" => "Parallel chunks",
        "每块条数" => "Items per chunk",
        "每块字符" => "Chars per chunk",
        "并发数" => "Concurrency",
        "预提取上下文关键词" => "Pre-extract context keywords",
        "Agent 名称" => "Agent name",
        "提示词模板" => "Prompt template",
        "可用变量   {{source_lang}}   {{target_lang}}" => {
            "Variables   {{source_lang}}   {{target_lang}}"
        }
        "新增 Agent" => "Add agent",
        "新 Agent" => "New agent",
        "删除 Agent" => "Delete agent",
        "Agent 配置" => "Agent configuration",
        "将 {{source_lang}} 翻译成 {{target_lang}}，保留原意和格式。" => {
            "Translate from {{source_lang}} to {{target_lang}}, preserving the original meaning and formatting."
        }
        "请按组合键" => "Press a shortcut",
        "按组合键" => "Press keys",
        "录制{}" => "Record {}",
        "清空{}" => "Clear {}",
        "{} 已被其他程序占用" => "{} is in use by another application.",
        "{} 已重复绑定" => "{} is already assigned.",
        "快捷键线程已退出" => "The shortcut service has stopped.",
        "{}，还原开机自启失败，{}" => "{}. Could not restore the startup setting. {}",
        "{}，还原失败，{}" => "{}. Could not restore the previous setting. {}",
        "{}，{}" => "{}. {}",
        "、" => ", ",
        "未绑定" => "Unassigned",
        "恢复默认快捷键" => "Restore default shortcuts",
        "清空" => "Clear",
        "描边" => "Outlined",
        "无边框" => "Borderless",
        "开机自启" => "Launch at startup",
        "剪贴板监听" => "Clipboard watch",
        "仅双击 Ctrl+C 时翻译" => "Translate only on double Ctrl+C",
        "双击间隔" => "Double-copy interval",
        "截图识别后自动复制原文" => "Copy OCR text automatically",
        "默认目标语言" => "Default target language",
        "全局快捷键" => "Global shortcuts",
        "默认源与回退链" => "Default source and fallback chain",
        "默认源" => "Default source",
        "默认 OCR 源" => "Default OCR source",
        "识别失败后依次尝试以下来源" => {
            "Try these sources in order after recognition fails"
        }
        "上移" => "Move up",
        "下移" => "Move down",
        "移出回退链" => "Remove from fallback chain",
        "正在读取语言列表…" => "Reading language list…",
        "正在探测 OneOCR…" => "Probing OneOCR…",
        "未安装识别语言，请在 Windows 设置中添加语言包" => {
            "No OCR language is installed. Add a language pack in Windows Settings."
        }
        "已找到 {}，当前仅支持探测" => "Found at {}. Detection only.",
        "OneOCR 仅提供本机探测" => "OneOCR supports local detection only.",
        "Windows Media OCR 语言" => "Windows Media OCR language",
        "准备安装 PP-OCRv5…" => "Preparing to install PP-OCRv5…",
        "PP-OCRv5 已安装" => "PP-OCRv5 installed",
        "安装 PP-OCRv5" => "Install PP-OCRv5",
        "安装失败" => "Installation failed",
        "正在安装…" => "Installing…",
        "语言代码（留空使用系统语言）" => {
            "Language code (leave empty to use system language)"
        }
        "模型与 ONNX Runtime 已就绪 · {}" => "Models and ONNX Runtime are ready · {}",
        "模型文件已就绪，缺少 ONNX Runtime" => {
            "Models are ready. ONNX Runtime is missing."
        }
        "缺少文件  {}" => "Missing files  {}",
        "方法" => "Method",
        "请求头（键值对数组，密钥用 {{api_key}}）" => {
            "Headers (key-value pairs, use {{api_key}} for the key)"
        }
        "请求格式" => "Request format",
        "Multipart 表单" => "Multipart form",
        "请求模板（图像用 {{image_base64}}）" => {
            "Request template (use {{image_base64}} for the image)"
        }
        "文字 JSONPath" => "Text JSONPath",
        "坐标 JSONPath" => "Bounding box JSONPath",
        "PaddleOCR 模型目录" => "PaddleOCR model folder",
        "使用 DirectML 加速" => "Use DirectML acceleration",
        "启动时预加载模型" => "Preload models at startup",
        "正在预加载模型…" => "Preloading models…",
        "模型已预加载" => "Models preloaded",
        "模型已加载" => "Models loaded",
        "空闲模型已释放，下次识别时重新加载。" => {
            "Idle models unloaded. They will reload on the next recognition."
        }
        "性能与内存" => "Performance and memory",
        "高性能" => "Performance",
        "平衡" => "Balanced",
        "低显存" => "Low memory",
        "自定义" => "Custom",
        "高级设置" => "Advanced settings",
        "按当前设备配置（{}）：每批 {} · 线程 {} · 常驻内存" => {
            "Tuned for this PC ({}): batch {} · threads {} · keep loaded"
        }
        "{} 核" => "{} cores",
        "{} GiB 内存" => "{} GiB RAM",
        "{} GiB 显存" => "{} GiB VRAM",
        "{} MiB 显存" => "{} MiB VRAM",
        "兼顾识别速度与资源占用，空闲 2 分钟后释放模型。" => {
            "Balances speed and memory use, and unloads models after 2 minutes idle."
        }
        "减小批量并更快释放模型，适合内存或显存紧张的设备。" => {
            "Uses smaller batches and unloads sooner for systems with limited RAM or GPU memory."
        }
        "当前为自定义设置，展开高级设置可调整。" => {
            "Using custom values. Expand Advanced settings to adjust them."
        }
        "每批文字框数" => "Text boxes per batch",
        "ONNX 线程数" => "ONNX threads",
        "自动（{}）" => "Auto ({})",
        "空闲后释放模型" => "Unload when idle",
        "从不释放" => "Never",
        "{} 秒" => "{} sec",
        "{} 分钟" => "{} min",
        "减小批量可降低内存占用。空闲释放后，下次识别需要重新加载模型。" => {
            "Smaller batches use less memory. After an idle timeout, the next recognition reloads the models."
        }
        "复用 DirectML 显存缓冲池" => "Reuse DirectML GPU buffers",
        "关闭缓冲池可减少显存占用，但识别会变慢。" => {
            "Turning this off saves GPU memory but slows recognition."
        }
        "预加载失败，{}" => "Preload failed. {}",
        "占用内存或显存，缩短首次识别的等待时间。" => {
            "Uses RAM or GPU memory to speed up the first recognition."
        }
        "识别提示词" => "Recognition prompt",
        "请求文字坐标" => "Request text coordinates",
        "连接超时（ms）" => "Connection timeout (ms)",
        "首字节超时（ms）" => "First-byte timeout (ms)",
        "启用" => "Enabled",
        "加入回退链" => "Add to fallback chain",
        "删除来源" => "Delete source",
        "来源名称" => "Source name",
        "新增视觉模型源" => "Add vision model source",
        "新增 HTTP 源" => "Add HTTP source",
        "OCR 配置" => "OCR configuration",
        "本机环境探测" => "Local environment probe",
        "OpenAI 兼容" => "OpenAI-compatible",
        "通用" => "Generic",
        "切换模型" => "Model switch",
        "自定义 JSON" => "Custom JSON",
        "自动协商" => "Automatic negotiation",
        "仅 HTTP/2" => "HTTP/2 only",
        "强制 HTTP/1.1" => "Force HTTP/1.1",
        "优先 WebSocket，失败转 HTTP" => "WebSocket, then HTTP",
        "仅 WebSocket" => "WebSocket only",
        "仅 HTTP SSE" => "HTTP SSE only",
        "新模型" => "New model",
        "WebSocket 预设" => "WebSocket preset",
        "通用 JSON" => "Generic JSON",
        "WebSocket 配置" => "WebSocket configuration",
        "WebSocket 端点" => "WebSocket endpoint",
        "协议预设" => "Protocol preset",
        "握手帧（JSON 或 null）" => "Handshake frame (JSON or null)",
        "请求模板" => "Request template",
        "译文路径" => "Translation path",
        "推理路径" => "Reasoning path",
        "完成标记路径" => "Completion marker path",
        "错误路径" => "Error path",
        "完成值" => "Completion value",
        "服务器保存响应" => "Server-side response storage",
        "框选后预热连接" => "Warm up after selection",
        "心跳间隔（秒）" => "Heartbeat interval (seconds)",
        "空闲断开（秒）" => "Idle disconnect (seconds)",
        "附加请求头（键值对数组，密钥用 {{api_key}}）" => {
            "Additional headers (key-value pairs, use {{api_key}} for the key)"
        }
        "子协议（字符串数组）" => "Subprotocols (string array)",
        "推理参数格式" => "Reasoning parameter format",
        "推理设置" => "Reasoning settings",
        "默认推理模式" => "Default reasoning mode",
        "非推理模型" => "Non-reasoning model",
        "推理模型" => "Reasoning model",
        "关闭推理时的 JSON" => "JSON when reasoning is disabled",
        "开启推理时的 JSON" => "JSON when reasoning is enabled",
        "推理强度" => "Reasoning effort",
        "推理预算（Token）" => "Reasoning budget (tokens)",
        "单独显示思考过程" => "Show reasoning separately",
        "服务商" => "Provider",
        "上游模型" => "Upstream models",
        "选择上游模型" => "Select upstream model",
        "搜索模型 ID" => "Search model ID",
        "没有匹配的模型" => "No matching models",
        "模型配置" => "Model configuration",
        "新增模型" => "Add model",
        "删除模型" => "Delete model",
        "先添加模型，再到翻译 Agent 中绑定模型。" => {
            "Add a model first, then bind it to a translation agent."
        }
        "配置名称" => "Configuration name",
        "模型 ID" => "Model ID",
        "支持视觉输入" => "Vision input",
        "拉取中…" => "Fetching…",
        "拉取模型" => "Fetch models",
        "已拉取 {} 个模型" => "Models fetched · {}",
        "请先填写 HTTP 端点" => "Fill in the HTTP endpoint first",
        "拉取失败，请检查 API Key 和访问权限" => {
            "Fetching failed. Check the API key and access permissions."
        }
        "未找到模型列表接口，请检查 HTTP 端点或手填模型 ID" => {
            "No model-list endpoint found. Check the HTTP endpoint or enter a model ID manually."
        }
        "拉取失败" => "Fetching failed",
        "拉取模型失败，请重试" => "Fetching models failed. Try again.",
        "已保存，连接成功" => "Saved. Connection succeeded.",
        "已保存，连接失败" => "Saved. Connection failed",
        "已保存，连接测试中断，请重试" => {
            "Saved. Connection test interrupted. Try again."
        }
        "保存并测试连接" => "Save and test connection",
        "传输模式" => "Transport mode",
        "配置 ID   {}" => "Configuration ID   {}",
        "HTTP/2 失败时回退到 HTTP/1.1" => "Fall back to HTTP/1.1 if HTTP/2 fails",
        "HTTP 版本" => "HTTP version",
        "HTTP 端点" => "HTTP endpoint",
        "代理地址" => "Proxy address",
        "高级与回退" => "Advanced and fallback",
        "回退模型 ID（字符串数组）" => "Fallback model IDs (string array)",
        "可选" => "Optional",
        "保存在系统凭据管理器" => "Stored in Credential Manager",
        "未找到已保存的密钥，请重新输入" => {
            "Saved API key not found. Enter it again."
        }
        "{} 的 {} 格式错误，{}" => "Invalid JSON in “{}” at {}. {}",
        "模型「{}」配置错误，{}" => "Invalid settings for model “{}”. {}",
        "请填写模型「{}」的配置名称" => "Enter a configuration name for model “{}”.",
        "请填写「{}」的模型 ID" => "Enter a model ID for “{}”.",
        "请填写「{}」的 WebSocket 端点" => "Enter a WebSocket endpoint for “{}”.",
        "请填写「{}」的 HTTP 端点" => "Enter an HTTP endpoint for “{}”.",
        "无法清除密钥 {}，{}" => "Could not remove API key “{}”. {}",
        "Agent 配置错误，{}" => "Invalid agent settings. {}",
        "OCR 配置错误，{}" => "Invalid OCR settings. {}",
        "请为 {} 选择模型" => "Select a model for “{}”.",
        "请选择已启用的默认 OCR 源" => "Select an enabled default OCR source.",
        "请为 {} 选择视觉模型" => "Select a vision model for “{}”.",
        "配置已保存，{}" => "Settings saved. {}",
        "绑定模型" => "Bind model",
        "IBM Plex Sans SC 与 Departure Mono  ·  SIL OFL 1.1" => {
            "IBM Plex Sans SC and Departure Mono · SIL OFL 1.1"
        }
        "组件与依赖许可" => "Component and dependency licenses",
        "许可页面" => "License page",
        "ONNX Runtime 第三方声明随分发包附带（licenses/ThirdPartyNotices.txt）。" => {
            "ONNX Runtime third-party notices are included with the distribution (licenses/ThirdPartyNotices.txt)."
        }
        "字体声明" => "Font notices",
        "图标声明" => "Icon notices",
        "FoxGloss 许可全文" => "FoxGloss license text",
        "FoxUI-nsh 许可全文" => "FoxUI-nsh license text",
        "PP-OCRv5 / OAR-OCR 许可全文" => "PP-OCRv5 / OAR-OCR license text",
        "ONNX Runtime 许可全文" => "ONNX Runtime license text",
        "Unicode 许可声明" => "Unicode license notice",
        "LGPL3-OC-1.0 在 LGPLv3 基础上增加了 Open Claude 条款，要求适用方披露模型信息。" => {
            "LGPL3-OC-1.0 adds Open Claude terms to LGPLv3 and requires applicable parties to disclose model information."
        }
        "未找到密钥" => "API key not found.",
        "内存密钥库的锁已损坏" => "The in-memory key store is unavailable.",
        "Windows 凭据管理器读写失败 {}" => {
            "Could not access Windows Credential Manager. {}"
        }
        "当前平台不支持 Windows 凭据管理器" => {
            "Windows Credential Manager is unavailable on this platform."
        }
        "无法识别修饰键 {}" => "Unknown modifier key {}.",
        "修饰键 {} 重复" => "Modifier key {} appears twice.",
        "无效的主键 {}" => "Invalid shortcut key {}.",
        "{} 和 {} 同时绑定了 {}" => "{} and {} both use {}.",
        "无法确定用户配置目录" => "Could not locate the user settings folder.",
        "配置路径缺少文件名 {}" => "Missing file name in settings path {}.",
        "无法读写配置文件 {}" => "Could not access the settings file. {}",
        "配置文件 JSON 错误 {}" => "Invalid JSON in the settings file. {}",
        "配置项 {} 含有明文凭据，请用 secret_ref 引用密钥" => {
            "{} contains a plaintext credential. Use secret_ref to reference the key."
        }
        "没有可用的显示器" => "No display is available.",
        "找不到显示器 {}" => "Display {} was not found.",
        "裁剪区域无效或超出截图范围 {}" => {
            "The selection is invalid or outside the screenshot. {}"
        }
        "截图失败，{}" => "Screenshot failed. {}",
        "无法查询桌面信息，{}" => "Could not read desktop information. {}",
        "剪贴板操作失败，{}" => "Clipboard operation failed. {}",
        "发送按键失败，{}" => "Could not send keystrokes. {}",
        "{} 的快捷键 {} 无效，{}" => "{} has an invalid shortcut {}. {}",
        "{} 的快捷键 {} 操作失败，{}" => "Could not apply the {} shortcut {}. {}",
        "快捷键消息线程错误，{}" => "Shortcut service error. {}",
        "消息线程异常退出" => "The shortcut message thread exited unexpectedly.",
        "当前平台不支持此操作" => "This action is unavailable on this platform.",
        "桌面采集需要 Windows 10 或更高版本" => {
            "Desktop capture requires Windows 10 or later."
        }
        "图像尺寸过大" => "Image dimensions are too large.",
        "RGBA 长度与截图尺寸不符" => {
            "The RGBA data length does not match the screenshot dimensions."
        }
        "无法读取剪贴板序号" => "Could not read the clipboard sequence number.",
        "无法备份当前剪贴板格式" => "Could not back up the current clipboard format.",
        "显示器 {} 的分辨率已改变" => "The resolution of display {} changed.",
        "缺少配置，{}" => "Missing configuration for {}.",
        "配置错误，{}" => "Invalid configuration. {}",
        "未找到密钥，{}" => "API key not found for {}.",
        "网络请求失败，{}" => "Network request failed. {}",
        "等待{}超时" => "Timed out waiting for {}.",
        "HTTP 请求失败，状态码 {}" => "HTTP request failed with status {}.",
        "WebSocket 握手失败，{}" => "WebSocket handshake failed. {}",
        "HTTP/2 流错误，{}" => "HTTP/2 stream error. {}",
        "协议错误，{}" => "Protocol error. {}",
        "服务端返回错误，{}" => "Server error. {}",
        "解析响应失败，{}" => "Could not parse the response. {}",
        "已取消翻译" => "Translation canceled.",
        "翻译事件接收端已关闭" => "The translation event receiver has closed.",
        "首字节" => "the first byte",
        "模型列表" => "the model list",
        "HTTP 连接" => "the HTTP connection",
        "HTTP 响应" => "the HTTP response",
        "首个 SSE 事件" => "the first SSE event",
        "分块首帧" => "the first chunk frame",
        "首个 WebSocket 响应" => "the first WebSocket response",
        "连接超时" => "The connection timed out.",
        "HTTP 地址" => "HTTP endpoint",
        "HTTP 地址无效，{}" => "Invalid HTTP endpoint. {}",
        "请填写有效的 HTTP 端点" => "Enter a valid HTTP endpoint.",
        "请使用不含账号密码的 HTTP 或 HTTPS 地址" => {
            "Enter an HTTP or HTTPS URL without embedded credentials."
        }
        "模型列表响应过大" => "The model list response is too large.",
        "上游未返回 JSON 模型列表" => "The provider did not return a JSON model list.",
        "上游未返回模型列表" => "The provider did not return a model list.",
        "未找到可用模型，可手动填写模型 ID" => {
            "No models available. Enter a model ID manually."
        }
        "模型列表分页过多" => "The model list has too many pages.",
        "代理地址无效" => "Invalid proxy address.",
        "模型 {}" => "model {}",
        "翻译批次没有条目" => "The translation batch is empty.",
        "重复的 item_id {}" => "Duplicate item_id {}.",
        "分块条数、字符数和并发数必须大于零" => {
            "Items per chunk, characters per chunk, and concurrency must be greater than zero."
        }
        "此模型未启用 WebSocket 预热" => "WebSocket warmup is disabled for this model.",
        "测试请求没有返回文本" => "The test request returned no text.",
        "重试内容与已输出的文本不一致" => {
            "The retry response differs from the text already received."
        }
        "未知或重复的 item_id {}" => "Unknown or duplicate item_id {}.",
        "思考标签未闭合，未收到译文" => {
            "The reasoning tag was left open. No translation was received."
        }
        "重试响应短于已输出的文本" => {
            "The retry response is shorter than the text already received."
        }
        "响应缺少译文" => "The response contains no translation.",
        "缺少译文，item_id {}" => "Missing translation for item_id {}.",
        "并发响应缺少 stream_id" => "The concurrent response has no stream_id.",
        "未知 stream_id {}" => "Unknown stream_id {}.",
        "WebSocket 在结束帧前断开" => "The WebSocket disconnected before the final frame.",
        "空闲连接收到了未请求的增量或结束帧" => {
            "The idle connection received an unexpected delta or final frame."
        }
        "增量字段应为字符串" => "The delta field must be a string.",
        "Responses 帧缺少事件类型" => "The Responses frame has no event type.",
        "未知 Responses 事件 {}" => "Unknown Responses event {}.",
        "Chat 响应缺少 choices" => "The chat response has no choices field.",
        "Chat 响应缺少 delta" => "The chat response has no delta field.",
        "Gemini thought 应为布尔值" => "Gemini thought must be a boolean.",
        "Gemini 响应缺少候选项" => "The Gemini response has no candidates.",
        "JSON 路径 {} 无效，{}" => "Invalid JSON path {}. {}",
        "推理参数必须是 JSON 对象" => "Reasoning parameters must be a JSON object.",
        "模板占位符缺少结束符" => {
            "A template placeholder is missing its closing delimiter."
        }
        "未知模板变量 {}" => "Unknown template variable {}.",
        "服务器返回了 {}" => "The server returned {}.",
        "SSE 在结束事件前断开" => "The SSE stream disconnected before the final event.",
        "当前平台不支持此 OCR 源" => "This OCR source is unavailable on this platform.",
        "OCR 源已停用" => "This OCR source is disabled.",
        "缺少 OCR 语言包 {}" => "Missing OCR language pack for {}.",
        "未找到 OCR 模型 {}" => "OCR model not found. {}",
        "缺少 OCR 运行库 {}" => "Missing OCR runtime. {}",
        "未找到密钥引用 {}" => "API key reference not found. {}",
        "OCR 请求失败，{}" => "OCR request failed. {}",
        "OCR 响应解析失败，{}" => "Could not parse the OCR response. {}",
        "文字识别失败，{}" => "Text recognition failed. {}",
        "所有 OCR 源均失败，{}" => "All OCR sources failed. {}",
        "未识别到文字" => "No text detected.",
        "已取消文字识别" => "Text recognition canceled.",
        "用户首选语言" => "the preferred system language",
        "Windows 11 截图工具" => "Windows 11 Snipping Tool",
        "无法查询截图工具安装目录 ({})" => {
            "Could not locate the Snipping Tool installation folder ({})."
        }
        "OneOCR 识别接口（已找到 {}，仅支持探测）" => {
            "OneOCR recognition interface (found at {}, detection only)"
        }
        "OCR 源 ID 重复，{}" => "Duplicate OCR source ID {}.",
        "未配置 OCR 源 {}" => "OCR source {} is not configured.",
        "未找到视觉模型配置 {}" => "Vision model configuration {} was not found.",
        "ONNX 线程数应为 1 到 256" => "Set ONNX threads to a value from 1 to 256.",
        "每批文字框数应为 1 到 64" => {
            "Set the number of text boxes per batch to a value from 1 to 64."
        }
        "未启用 paddle-onnx 功能" => "This build does not include paddle-onnx.",
        "PaddleOCR 实例锁已损坏" => "The PaddleOCR instance is unavailable.",
        "PP-OCRv5 模型加载失败，{}" => "Could not load the PP-OCRv5 model. {}",
        "PP-OCRv5 未返回四点坐标" => "PP-OCRv5 did not return four corner coordinates.",
        "{} 缺少或未写完 {}" => "{} has missing or incomplete files. {}",
        "模型 {} 不支持图片输入" => "Model {} does not support images.",
        "视觉模型配置 {} 缺少模型名称" => {
            "Vision model configuration {} is missing a model ID."
        }
        "模型 {} 未设置 HTTP 地址" => "No HTTP endpoint is set for model {}.",
        "模型地址含 {{api_key}}，请指定 secret_ref" => {
            "The model endpoint contains {{api_key}}. Set secret_ref."
        }
        "OCR 地址无效，{}" => "Invalid OCR endpoint. {}",
        "OCR 地址只支持 HTTP 和 HTTPS" => "OCR endpoints must use HTTP or HTTPS.",
        "代理配置无效，{}" => "Invalid proxy configuration. {}",
        "等待响应头超过 {} 毫秒" => "Response headers timed out after {} ms.",
        "JSONPath {} 无效，{}" => "Invalid JSONPath {}. {}",
        "需要 GenericHttp 配置" => "A GenericHttp configuration is required.",
        "模板含 {{api_key}}，请指定 secret_ref" => {
            "The template contains {{api_key}}. Set secret_ref."
        }
        "请求模板 JSON 无效，{}" => "Invalid JSON in the request template. {}",
        "Multipart 附加字段必须是 JSON 对象" => {
            "Additional multipart fields must be a JSON object."
        }
        "JSON 请求模板缺少 {{image_base64}}" => {
            "The JSON request template is missing {{image_base64}}."
        }
        "请求头名称 {} 无效，{}" => "Invalid header name {}. {}",
        "HTTP 方法无效，{}" => "Invalid HTTP method. {}",
        "JSONPath {} 未匹配文字" => "No text matched JSONPath {}.",
        "{} 第 {} 项不是字符串" => "{} has a non-string value at position {}.",
        "PNG 编码失败，{}" => "PNG encoding failed. {}",
        "无效的文字坐标 {}" => "Invalid text coordinates {}.",
        "视觉模型 JSON 无效，{}" => "The vision model returned invalid JSON. {}",
        "视觉模型未返回 lines 数组" => "The vision model did not return a lines array.",
        "第 {} 行缺少 text" => "Line {} is missing the text field.",
        "{} 响应中缺少识别文本" => "The {} response contains no recognized text.",
        "Windows OCR 图片边长上限为 {} 像素" => {
            "Windows OCR accepts images up to {} pixels per side."
        }
        "正在校验 {} · {}/{}" => "Verifying {} · {}/{}",
        "正在下载 {} · {}%" => "Downloading {} · {}%",
        "内置安装仅支持 Windows x64" => "The built-in installer requires Windows x64.",
        "未指定安装目录" => "Choose an installation folder.",
        "已取消安装" => "Installation canceled.",
        "{} 校验失败" => "Verification failed for {}.",
        "无法解压 {}，{}" => "Could not extract {}. {}",
        "下载 {} 失败，{}" => "Could not download {}. {}",
        "{} 下载大小异常" => "Unexpected download size for {}.",
        "无法创建 {}，{}" => "Could not create {}. {}",
        "{}，已保留原文件，请更换目录或移走该文件" => {
            "{}. The original file was kept. Choose another folder or move the file."
        }
        "无法保存 {}，{}" => "Could not save {}. {}",
        "无法加载 ONNX Runtime，{}" => "Could not load ONNX Runtime. {}",
        "安装失败，{}" => "Installation failed. {}",
        "服务端取消了生成" => "The provider canceled generation.",
        "生成中断，{}" => "Generation stopped. {}",
        "无法连接服务商，请检查 HTTP 端点和代理设置" => {
            "Cannot reach the provider. Check the HTTP endpoint and proxy settings."
        }
        "截图尺寸 {}×{} 与 RGBA 数据长度 {} 不符" => {
            "Screenshot dimensions {}×{} do not match the RGBA data length of {}."
        }
        "文字共 {} 行，{} 匹配 {} 个坐标" => {
            "There are {} lines of text, but {} matched {} bounding boxes."
        }
        "已发送 {}/{} 个按键事件，{}" => "Sent {} of {} key events. {}",
        _ => source,
    }
}
