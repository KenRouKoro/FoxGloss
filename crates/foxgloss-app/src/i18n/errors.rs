//! Format application errors in the active UI language. Keep identifiers, paths, third-party
//! diagnostics and server output separate from the translatable text.
use super::{format, get};
use foxgloss_capture::CaptureError;
use foxgloss_core::{
    config::{ActionId, ConfigError, HotkeyError, UiLanguage},
    ocr::{OcrError, OcrUnavailableReason},
    secrets::SecretError,
};
use foxgloss_llm::LlmError;
use foxgloss_ocr::{PaddleInstallError, PaddleInstallProgress};

pub(crate) trait Localize {
    fn localized(&self, language: UiLanguage) -> String;
}

/// Some providers still report their own diagnostics as formatted strings. Only match
/// complete, known diagnostic templates here. Never run this on generic server messages.
pub(crate) fn detail(lang: UiLanguage, diagnostic: &str) -> String {
    if lang.resolved() == UiLanguage::ZhCn {
        return diagnostic.to_owned();
    }
    let translated = get(lang, diagnostic);
    if translated != diagnostic {
        return translated.to_owned();
    }
    for template in [
        "模型 {} 不支持图片输入",
        "视觉模型配置 {} 缺少模型名称",
        "模型 {} 未设置 HTTP 地址",
        "HTTP 地址无效，{}",
        "OCR 地址无效，{}",
        "代理配置无效，{}",
        "请求模板 JSON 无效，{}",
        "HTTP 方法无效，{}",
        "等待响应头超过 {} 毫秒",
        "PNG 编码失败，{}",
        "无效的文字坐标 {}",
        "视觉模型 JSON 无效，{}",
        "第 {} 行缺少 text",
        "{} 响应中缺少识别文本",
        "Windows OCR 图片边长上限为 {} 像素",
        "PP-OCRv5 模型加载失败，{}",
        "无法加载 ONNX Runtime，{}",
        "{} 校验失败",
        "无法查询截图工具安装目录 ({})",
        "OneOCR 识别接口（已找到 {}，仅支持探测）",
        "OCR 源 ID 重复，{}",
        "未配置 OCR 源 {}",
        "未找到视觉模型配置 {}",
        "重复的 item_id {}",
        "未知或重复的 item_id {}",
        "缺少译文，item_id {}",
        "未知 stream_id {}",
        "未知 Responses 事件 {}",
        "未知模板变量 {}",
        "服务器返回了 {}",
        "JSONPath {} 未匹配文字",
        "显示器 {} 的分辨率已改变",
        "模型 {}",
    ] {
        let (before, after) = template.split_once("{}").unwrap();
        if let Some(value) = diagnostic
            .strip_prefix(before)
            .and_then(|s| s.strip_suffix(after))
        {
            return format(lang, template, &[&value]);
        }
    }
    for template in [
        "JSONPath {} 无效，{}",
        "JSON 路径 {} 无效，{}",
        "请求头名称 {} 无效，{}",
        "{} 缺少或未写完 {}",
        "{} 第 {} 项不是字符串",
    ] {
        let (prefix, rest) = template.split_once("{}").unwrap();
        let (separator, suffix) = rest.split_once("{}").unwrap();
        if let Some((value, reason)) = diagnostic
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
            .and_then(|s| s.rsplit_once(separator))
        {
            if template == "{} 缺少或未写完 {}" {
                let files = reason.split('、').collect::<Vec<_>>().join(get(lang, "、"));
                return format(lang, template, &[&value, &files]);
            }
            return format(lang, template, &[&value, &reason]);
        }
    }
    for template in [
        "截图尺寸 {}×{} 与 RGBA 数据长度 {} 不符",
        "文字共 {} 行，{} 匹配 {} 个坐标",
        "已发送 {}/{} 个按键事件，{}",
    ] {
        let mut parts = template.split("{}");
        let (prefix, first, second, suffix) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        if let Some(body) = diagnostic
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
            && let Some((a, rest)) = body.split_once(first)
            && let Some((b, c)) = rest.rsplit_once(second)
        {
            return format(lang, template, &[&a, &b, &c]);
        }
    }
    diagnostic.to_owned()
}

impl Localize for &'static str {
    fn localized(&self, lang: UiLanguage) -> String {
        get(lang, self).into()
    }
}

impl Localize for String {
    fn localized(&self, _: UiLanguage) -> String {
        self.clone()
    }
}

impl Localize for tokio::task::JoinError {
    fn localized(&self, _: UiLanguage) -> String {
        self.to_string()
    }
}

fn action(lang: UiLanguage, id: ActionId) -> &'static str {
    let (_, label) = crate::platform::ACTIONS
        .iter()
        .find(|(action, _)| *action == id)
        .expect("all shortcuts have a label");
    get(lang, label)
}

impl Localize for SecretError {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::NotFound => get(lang, "未找到密钥").into(),
            Self::Poisoned => get(lang, "内存密钥库的锁已损坏").into(),
            #[cfg(windows)]
            Self::Keyring(e) => format(lang, "Windows 凭据管理器读写失败 {}", &[e]),
            #[cfg(not(windows))]
            Self::UnsupportedPlatform => get(lang, "当前平台不支持 Windows 凭据管理器").into(),
        }
    }
}

impl Localize for HotkeyError {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::InvalidModifier(modifier) => {
                format(lang, "无法识别修饰键 {}", &[&format_args!("{modifier:?}")])
            }
            Self::DuplicateModifier(modifier) => format(lang, "修饰键 {} 重复", &[modifier]),
            Self::InvalidKey(key) => format(lang, "无效的主键 {}", &[&format_args!("{key:?}")]),
            Self::Conflict {
                first,
                second,
                hotkey,
            } => format(
                lang,
                "{} 和 {} 同时绑定了 {}",
                &[&action(lang, *first), &action(lang, *second), hotkey],
            ),
        }
    }
}

impl Localize for ConfigError {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::MissingConfigDirectory => get(lang, "无法确定用户配置目录").into(),
            Self::InvalidPath(path) => format(lang, "配置路径缺少文件名 {}", &[&path.display()]),
            Self::Io(e) => format(lang, "无法读写配置文件 {}", &[e]),
            Self::Json(e) => format(lang, "配置文件 JSON 错误 {}", &[e]),
            Self::Hotkey(e) => e.localized(lang),
            Self::InlineCredential(field) => format(
                lang,
                "配置项 {} 含有明文凭据，请用 secret_ref 引用密钥",
                &[field],
            ),
        }
    }
}

impl Localize for CaptureError {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::NoMonitors => get(lang, "没有可用的显示器").into(),
            Self::MonitorNotFound(id) => format(lang, "找不到显示器 {}", &[id]),
            Self::CropOutOfBounds(rect) => format(
                lang,
                "裁剪区域无效或超出截图范围 {}",
                &[&format_args!("{rect:?}")],
            ),
            Self::CaptureFailed(e) => format(lang, "截图失败，{}", &[&detail(lang, e)]),
            Self::Desktop(e) => format(lang, "无法查询桌面信息，{}", &[&detail(lang, e)]),
            Self::Clipboard(e) => format(lang, "剪贴板操作失败，{}", &[&detail(lang, e)]),
            Self::Input(e) => format(lang, "发送按键失败，{}", &[&detail(lang, e)]),
            Self::InvalidHotkey {
                action: id,
                hotkey,
                source,
            } => format(
                lang,
                "{} 的快捷键 {} 无效，{}",
                &[&action(lang, *id), hotkey, &source.localized(lang)],
            ),
            Self::HotkeyOccupied { hotkey, .. } => format(lang, "{} 已被其他程序占用", &[hotkey]),
            Self::HotkeyFailed {
                action: id,
                hotkey,
                reason,
            } => format(
                lang,
                "{} 的快捷键 {} 操作失败，{}",
                &[&action(lang, *id), hotkey, &detail(lang, reason)],
            ),
            Self::HotkeyThread(e) => format(lang, "快捷键消息线程错误，{}", &[&detail(lang, e)]),
            Self::UnsupportedPlatform => get(lang, "当前平台不支持此操作").into(),
        }
    }
}

impl Localize for LlmError {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::MissingConfig(e) => {
                let target = if e == "WebSocket 配置" {
                    "WebSocket".into()
                } else {
                    detail(lang, e)
                };
                format(lang, "缺少配置，{}", &[&target])
            }
            Self::InvalidConfig(e) => format(lang, "配置错误，{}", &[&detail(lang, e)]),
            Self::MissingSecret(name) => format(lang, "未找到密钥，{}", &[name]),
            Self::Secret(e) => e.localized(lang),
            Self::Network(e) => format(lang, "网络请求失败，{}", &[e]),
            Self::Timeout(stage) => format(lang, "等待{}超时", &[&get(lang, stage)]),
            Self::HttpStatus(code) => format(lang, "HTTP 请求失败，状态码 {}", &[code]),
            Self::WsHandshake(e) => format(lang, "WebSocket 握手失败，{}", &[&detail(lang, e)]),
            Self::Http2(e) => format(lang, "HTTP/2 流错误，{}", &[e]),
            Self::Protocol(e) => format(lang, "协议错误，{}", &[&detail(lang, e)]),
            Self::Remote(e) => format(lang, "服务端返回错误，{}", &[e]),
            Self::GenerationCancelled => get(lang, "服务端取消了生成").into(),
            Self::GenerationInterrupted(reason) => format(lang, "生成中断，{}", &[reason]),
            Self::Parse(e) => format(lang, "解析响应失败，{}", &[&detail(lang, e)]),
            Self::Cancelled => get(lang, "已取消翻译").into(),
            Self::ReceiverClosed => get(lang, "翻译事件接收端已关闭").into(),
        }
    }
}

impl Localize for OcrUnavailableReason {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::UnsupportedPlatform => get(lang, "当前平台不支持此 OCR 源").into(),
            Self::Disabled => get(lang, "OCR 源已停用").into(),
            Self::MissingLanguagePack(tag) => {
                format(lang, "缺少 OCR 语言包 {}", &[&get(lang, tag)])
            }
            Self::MissingModel(model) => {
                format(lang, "未找到 OCR 模型 {}", &[&detail(lang, model)])
            }
            Self::MissingRuntime(runtime) => {
                format(lang, "缺少 OCR 运行库 {}", &[&detail(lang, runtime)])
            }
            Self::DirectMlUnsupported => get(lang, "当前 ONNX Runtime 不支持 DirectML。请取消 ORT_DYLIB_PATH 覆盖后重启，或关闭 DirectML。").into(),
            Self::MissingSecret(name) => format(lang, "未找到密钥引用 {}", &[name]),
        }
    }
}

impl Localize for OcrError {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::Unavailable(e) => e.localized(lang),
            Self::InvalidConfig(e) => format(lang, "OCR 配置错误，{}", &[&detail(lang, e)]),
            Self::RequestFailed(e) => format(lang, "OCR 请求失败，{}", &[&detail(lang, e)]),
            Self::InvalidResponse(e) => format(lang, "OCR 响应解析失败，{}", &[&detail(lang, e)]),
            Self::RecognitionFailed(e) => format(lang, "文字识别失败，{}", &[&detail(lang, e)]),
            Self::AllSourcesFailed(failures) => {
                let messages = failures
                    .iter()
                    .map(|(id, e)| format!("{id} ({})", e.localized(lang)))
                    .collect::<Vec<_>>()
                    .join(get(lang, "、"));
                format(lang, "所有 OCR 源均失败，{}", &[&messages])
            }
            Self::NoText => get(lang, "未识别到文字").into(),
            Self::Cancelled => get(lang, "已取消文字识别").into(),
        }
    }
}

impl Localize for PaddleInstallProgress {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::Verifying { name, index, total } => {
                format(lang, "正在校验 {} · {}/{}", &[name, index, total])
            }
            Self::Downloading { name, percent } => {
                format(lang, "正在下载 {} · {}%", &[name, percent])
            }
        }
    }
}

impl Localize for PaddleInstallError {
    fn localized(&self, lang: UiLanguage) -> String {
        match self {
            Self::Unsupported => get(lang, "内置安装仅支持 Windows x64").into(),
            Self::MissingDirectory => get(lang, "未指定安装目录").into(),
            Self::Cancelled => get(lang, "已取消安装").into(),
            Self::Verification(name) => format(lang, "{} 校验失败", &[name]),
            Self::Extraction(name, e) => format(lang, "无法解压 {}，{}", &[name, e]),
            Self::Download(name, e) => format(lang, "下载 {} 失败，{}", &[name, e]),
            Self::UnexpectedSize(name) => format(lang, "{} 下载大小异常", &[name]),
            Self::CreateDirectory(path, e) => {
                format(lang, "无法创建 {}，{}", &[&path.display(), e])
            }
            Self::ExistingFile(e) => format(
                lang,
                "{}，已保留原文件，请更换目录或移走该文件",
                &[&e.localized(lang).trim_end_matches(['.', '。'])],
            ),
            Self::Save(path, e) => format(lang, "无法保存 {}，{}", &[&path.display(), e]),
            Self::Runtime(e) => format(lang, "无法加载 ONNX Runtime，{}", &[e]),
            Self::Io(e) => format(lang, "安装失败，{}", &[e]),
        }
    }
}
