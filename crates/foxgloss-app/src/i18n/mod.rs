use foxgloss_core::config::UiLanguage;

mod en;
mod errors;
mod ja;
mod ko;
mod ko_kp;
mod ru;
mod zh_cn;

pub(crate) use errors::{Localize, detail};

pub(crate) fn license_url(language: UiLanguage) -> &'static str {
    match language.resolved() {
        UiLanguage::ZhCn => "https://license.foxdenlab.dev/licenses/lgpl3-oc-1.0/",
        UiLanguage::En => "https://license.foxdenlab.dev/en/licenses/lgpl3-oc-1.0/",
        UiLanguage::Ja => "https://license.foxdenlab.dev/ja/licenses/lgpl3-oc-1.0/",
        UiLanguage::Ko => "https://license.foxdenlab.dev/ko/licenses/lgpl3-oc-1.0/",
        UiLanguage::KoKp => "https://license.foxdenlab.dev/ko-kp/licenses/lgpl3-oc-1.0/",
        UiLanguage::Ru => "https://license.foxdenlab.dev/ru/licenses/lgpl3-oc-1.0/",
        UiLanguage::System => unreachable!("system language must be resolved"),
    }
}

pub(crate) fn get(language: UiLanguage, source: &str) -> &str {
    match language.resolved() {
        UiLanguage::ZhCn => zh_cn::get(source),
        UiLanguage::En => en::get(source),
        UiLanguage::Ja => ja::get(source),
        UiLanguage::Ko => ko::get(source),
        UiLanguage::KoKp => ko_kp::get(source),
        UiLanguage::Ru => ru::get(source),
        UiLanguage::System => unreachable!("system language must be resolved"),
    }
}

/// Substitute values once. User-provided names and JSON must never be interpreted as placeholders.
pub(crate) fn format(
    language: UiLanguage,
    source: &'static str,
    args: &[&dyn std::fmt::Display],
) -> String {
    use std::fmt::Write;
    let template = get(language, source);
    let mut result = String::with_capacity(template.len());
    let mut parts = template.split("{}");
    result.push_str(parts.next().unwrap());
    for arg in args {
        write!(result, "{arg}").unwrap();
        result.push_str(parts.next().expect("missing message placeholder"));
    }
    debug_assert!(parts.next().is_none(), "unused placeholder in {source}");
    result
}

pub(crate) const LANGUAGES: &[(&str, &str)] = &[
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("en", "英语"),
    ("ja", "日语"),
    ("ko", "韩语"),
    ("fr", "法语"),
    ("de", "德语"),
    ("es", "西班牙语"),
    ("ru", "俄语"),
];

/// Windows reports the display name in the OS language, which may differ from FoxGloss.
pub(crate) fn ocr_language(language: UiLanguage, tag: &str, system_name: &str) -> String {
    let tag_lower = tag.to_ascii_lowercase();
    let mut subtags = tag_lower.split(['-', '_']);
    let primary = subtags.next().unwrap_or_default();
    let key = match primary {
        "zh" if subtags.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => "繁體中文",
        "zh" => "简体中文",
        "ko" if subtags.any(|p| p == "kp") => "朝鲜语（DPRK）",
        _ => {
            if let Some((_, key)) = LANGUAGES.iter().find(|(code, _)| *code == primary) {
                key
            } else if language == UiLanguage::from_system_locale() && !system_name.is_empty() {
                return format!("{system_name} ({tag})");
            } else {
                return tag.into();
            }
        }
    };
    format!("{} ({tag})", get(language, key))
}

pub(crate) fn language_options(language: UiLanguage) -> Vec<(String, String)> {
    [
        (UiLanguage::System, "跟随系统"),
        (UiLanguage::ZhCn, "简体中文"),
        (UiLanguage::En, "English"),
        (UiLanguage::Ja, "日本語"),
        (UiLanguage::Ko, "한국어"),
        (UiLanguage::KoKp, "조선말 (DPRK)"),
        (UiLanguage::Ru, "Русский"),
    ]
    .into_iter()
    .map(|(value, label)| {
        (
            serde_json::to_string(&value)
                .expect("UI language is always serializable")
                .trim_matches('"')
                .to_owned(),
            get(language, label).to_owned(),
        )
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_and_english_resources_are_available() {
        assert_eq!(get(UiLanguage::ZhCn, "目标语言"), "目标语言");
        assert_eq!(get(UiLanguage::En, "目标语言"), "Target language");
    }

    #[test]
    fn all_languages_provide_localized_resources() {
        assert_eq!(
            get(UiLanguage::ZhCn, "内存密钥库的锁已损坏"),
            "内存密钥库不可用"
        );
        assert_eq!(get(UiLanguage::ZhCn, "配置已保存，{}"), "设置已保存，{}");
        assert_eq!(get(UiLanguage::Ja, "目标语言"), "翻訳先の言語");
        assert_eq!(get(UiLanguage::Ko, "目标语言"), "대상 언어");
        assert_eq!(get(UiLanguage::KoKp, "目标语言"), "목표 언어");
        assert_eq!(get(UiLanguage::Ru, "目标语言"), "Язык перевода");
        assert_eq!(get(UiLanguage::Ja, "划词翻译"), "選択翻訳");
        assert_eq!(get(UiLanguage::Ko, "划词翻译"), "선택 번역");
        assert_eq!(get(UiLanguage::KoKp, "未绑定"), "미지정");
        assert_eq!(get(UiLanguage::Ru, "设置"), "Настройки");
        for language in [
            UiLanguage::Ja,
            UiLanguage::Ko,
            UiLanguage::KoKp,
            UiLanguage::Ru,
        ] {
            assert_ne!(language_options(language), language_options(UiLanguage::En));
            assert_eq!(get(language, "__missing_key__"), "__missing_key__");
        }
    }

    #[test]
    fn user_content_and_provider_diagnostics_are_not_translated() {
        let name = "设置 {} {{source_lang}}";
        assert_eq!(
            format(UiLanguage::En, "请为 {} 选择模型", &[&name]),
            "Select a model for “设置 {} {{source_lang}}”."
        );
        assert_eq!(
            foxgloss_llm::LlmError::Remote(name.into()).localized(UiLanguage::En),
            "Server error. 设置 {} {{source_lang}}"
        );
        assert_eq!(
            detail(UiLanguage::En, "模型 设置 {} 不支持图片输入"),
            "Model 设置 {} does not support images."
        );
        assert_eq!(
            detail(UiLanguage::En, r"D:\我的模型\{} 缺少或未写完 file.onnx"),
            r"D:\我的模型\{} has missing or incomplete files. file.onnx"
        );
        assert_eq!(
            detail(
                UiLanguage::En,
                r"D:\我的模型\{} 缺少或未写完 a.onnx、b.onnx"
            ),
            r"D:\我的模型\{} has missing or incomplete files. a.onnx, b.onnx"
        );
        assert_eq!(
            detail(UiLanguage::En, "消息线程异常退出"),
            "The shortcut message thread exited unexpectedly."
        );
        assert_eq!(
            foxgloss_llm::LlmError::MissingConfig("WebSocket 配置".into())
                .localized(UiLanguage::En),
            "Missing configuration for WebSocket."
        );
    }

    #[test]
    fn existing_file_warning_uses_a_single_sentence_separator() {
        use foxgloss_ocr::PaddleInstallError;
        let error = PaddleInstallError::ExistingFile(Box::new(PaddleInstallError::Verification(
            "model.onnx",
        )));
        for lang in [
            UiLanguage::ZhCn,
            UiLanguage::En,
            UiLanguage::Ja,
            UiLanguage::Ko,
            UiLanguage::KoKp,
            UiLanguage::Ru,
        ] {
            let message = error.localized(lang);
            assert!(message.contains("model.onnx"));
            assert!(
                !message.contains("..") && !message.contains("。。"),
                "{message}"
            );
        }
    }

    #[test]
    fn ocr_source_errors_and_installer_progress_are_localized() {
        use foxgloss_core::ocr::{OcrError, OcrUnavailableReason};
        use foxgloss_ocr::PaddleInstallProgress;
        let err = OcrError::AllSourcesFailed(vec![
            (
                "local".into(),
                OcrUnavailableReason::MissingRuntime("Windows 11 截图工具".into()).into(),
            ),
            ("ocr-2".into(), OcrError::NoText),
        ]);
        assert_eq!(
            err.localized(UiLanguage::En),
            "All OCR sources failed. local (Missing OCR runtime. Windows 11 Snipping Tool), ocr-2 (No text detected.)"
        );
        assert!(err.localized(UiLanguage::ZhCn).contains("未识别到文字"));
        assert_eq!(
            ocr_language(UiLanguage::En, "zh-Hans-CN", "中文"),
            "Simplified Chinese (zh-Hans-CN)"
        );
        assert_eq!(
            ocr_language(UiLanguage::En, "zh-Hant-TW", "中文"),
            "Traditional Chinese (zh-Hant-TW)"
        );
        assert_eq!(
            ocr_language(UiLanguage::En, "zh_Hant_TW", "中文"),
            "Traditional Chinese (zh_Hant_TW)"
        );
        assert_eq!(
            ocr_language(UiLanguage::En, "ko-Kore-KP", ""),
            "Korean (DPRK) (ko-Kore-KP)"
        );
        assert_eq!(
            ocr_language(UiLanguage::En, "ko_KP", ""),
            "Korean (DPRK) (ko_KP)"
        );
        let progress = PaddleInstallProgress::Verifying {
            name: "model.onnx",
            index: 2,
            total: 4,
        };
        assert_eq!(
            progress.localized(UiLanguage::En),
            "Verifying model.onnx · 2/4"
        );
        assert_eq!(
            progress.localized(UiLanguage::ZhCn),
            "正在校验 model.onnx · 2/4"
        );
    }

    #[test]
    fn update_and_runtime_messages_cover_all_languages() {
        for key in [
            "自动检查更新",
            "检查更新",
            "正在检查更新…",
            "无法检查更新，请稍后重试。",
            "已是最新版本",
            "自动检查已关闭",
            "有可用更新",
            "发现新版本 v{}",
            "下载更新…",
            "查看发布页…",
            "无法打开浏览器，请访问 {}",
            "当前 ONNX Runtime 不支持 DirectML。请取消 ORT_DYLIB_PATH 覆盖后重启，或关闭 DirectML。",
            "Windows 发行包已包含支持 DirectML 的 ONNX Runtime。",
            "合并段落",
            "合并自动换行的段落",
            "模型已加载",
            "空闲模型已释放，下次识别时重新加载。",
            "性能与内存",
            "高性能",
            "平衡",
            "低显存",
            "自定义",
            "高级设置",
            "按当前设备配置（{}）：每批 {} · 线程 {} · 常驻内存",
            "{} 核",
            "{} GiB 内存",
            "{} GiB 显存",
            "{} MiB 显存",
            "兼顾识别速度与资源占用，空闲 2 分钟后释放模型。",
            "减小批量并更快释放模型，适合内存或显存紧张的设备。",
            "当前为自定义设置，展开高级设置可调整。",
            "每批文字框数",
            "ONNX 线程数",
            "自动（{}）",
            "空闲后释放模型",
            "从不释放",
            "{} 秒",
            "{} 分钟",
            "减小批量可降低内存占用。空闲释放后，下次识别需要重新加载模型。",
            "复用 DirectML 显存缓冲池",
            "关闭缓冲池可减少显存占用，但识别会变慢。",
            "ONNX 线程数应为 1 到 256",
            "每批文字框数应为 1 到 64",
        ] {
            for lang in [
                UiLanguage::En,
                UiLanguage::Ja,
                UiLanguage::Ko,
                UiLanguage::KoKp,
                UiLanguage::Ru,
            ] {
                let translated = get(lang, key);
                assert_ne!(translated, key, "missing {key} for {lang:?}");
                assert_eq!(
                    translated.matches("{}").count(),
                    key.matches("{}").count(),
                    "{lang:?} {key}"
                );
            }
        }
    }

    #[test]
    fn license_page_urls_and_notices_cover_all_languages() {
        assert_eq!(
            license_url(UiLanguage::ZhCn),
            "https://license.foxdenlab.dev/licenses/lgpl3-oc-1.0/"
        );
        assert_eq!(
            license_url(UiLanguage::En),
            "https://license.foxdenlab.dev/en/licenses/lgpl3-oc-1.0/"
        );
        assert_eq!(
            license_url(UiLanguage::Ja),
            "https://license.foxdenlab.dev/ja/licenses/lgpl3-oc-1.0/"
        );
        assert_eq!(
            license_url(UiLanguage::Ko),
            "https://license.foxdenlab.dev/ko/licenses/lgpl3-oc-1.0/"
        );
        assert_eq!(
            license_url(UiLanguage::KoKp),
            "https://license.foxdenlab.dev/ko-kp/licenses/lgpl3-oc-1.0/"
        );
        assert_eq!(
            license_url(UiLanguage::Ru),
            "https://license.foxdenlab.dev/ru/licenses/lgpl3-oc-1.0/"
        );
        for key in [
            "许可页面",
            "ONNX Runtime 第三方声明随分发包附带（licenses/ThirdPartyNotices.txt）。",
            "PP-OCRv5 / OAR-OCR 许可全文",
            "ONNX Runtime 许可全文",
            "Unicode 许可声明",
        ] {
            for lang in [
                UiLanguage::En,
                UiLanguage::Ja,
                UiLanguage::Ko,
                UiLanguage::KoKp,
                UiLanguage::Ru,
            ] {
                let translated = get(lang, key);
                assert_ne!(translated, key, "missing {key} for {lang:?}");
                assert!(
                    !translated
                        .chars()
                        .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
                        || matches!(lang, UiLanguage::Ja),
                    "untranslated {key} for {lang:?}: {translated}"
                );
            }
        }
    }
}
