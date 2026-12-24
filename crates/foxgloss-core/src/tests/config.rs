use std::fs;

use serde_json::json;
use tempfile::tempdir;

use crate::{
    config::*,
    ocr::OcrProviderConfig,
    overlay::ScreenshotTranslateMode,
    secrets::{MemorySecretStore, SecretStore},
};

#[test]
fn default_bindings_include_all_six_actions() {
    let keys = KeybindingsConfig::default();
    assert_eq!(keys.check_conflicts(), Ok(()));
    assert_eq!(
        serde_json::to_value(&keys).unwrap(),
        json!({
            "bindings": {
                "screenshot_text_translate": {"modifiers": ["alt"], "key": "W"},
                "selection_copy_translate": {"modifiers": ["alt"], "key": "E"},
                "screenshot_overlay_translate": null,
                "quick_input_translate": null,
                "open_settings": null,
                "toggle_clipboard_watch": null
            }
        })
    );
}

#[test]
fn ui_language_defaults_to_system_and_round_trips() {
    let config = AppConfig::default();
    assert_eq!(config.ui_language, UiLanguage::System);

    let value = serde_json::to_value(config.ui_language).unwrap();
    assert_eq!(value, json!("system"));
    assert_eq!(
        serde_json::from_value::<UiLanguage>(value).unwrap(),
        UiLanguage::System
    );
}

#[test]
fn display_language_tags_use_the_right_ui_catalog() {
    for (tag, expected) in [
        ("zh-Hans-CN", UiLanguage::ZhCn),
        ("zh_TW.UTF-8", UiLanguage::ZhCn),
        ("en-US", UiLanguage::En),
        ("ja-JP", UiLanguage::Ja),
        ("ko_KR", UiLanguage::Ko),
        ("ko-KP", UiLanguage::KoKp),
        ("ko_KP.utf8", UiLanguage::KoKp),
        ("ru-RU", UiLanguage::Ru),
        ("de-DE", UiLanguage::En),
        ("", UiLanguage::En),
    ] {
        assert_eq!(UiLanguage::from_locale_tag(tag), expected, "{tag}");
    }
}

#[test]
fn old_config_without_ui_language_still_loads() {
    let config: AppConfig = serde_json::from_value(json!({})).unwrap();
    assert_eq!(config.ui_language, UiLanguage::System);
    assert!(config.merge_ocr_paragraphs);
}

#[test]
fn hotkey_text_has_stable_modifier_order_and_key_names() {
    for (input, canonical) in [
        (" Alt + w ", "Alt+W"),
        (
            "SHIFT + win + CONTROL + alt + f12",
            "Ctrl+Alt+Shift+Super+F12",
        ),
        ("super+7", "Super+7"),
        ("Ctrl+pageup", "Ctrl+PageUp"),
        ("F24", "F24"),
        ("Alt+F", "Alt+F"),
    ] {
        let hotkey: HotkeySpec = input.parse().unwrap();
        assert_eq!(hotkey.to_string(), canonical);
        assert_eq!(canonical.parse::<HotkeySpec>().unwrap(), hotkey);
    }
}

#[test]
fn invalid_combinations_return_the_offending_component() {
    for input in [
        "", "+", "Alt", "Ctrl+", "Ctrl+Alt", "Alt++X", "A+B", "F25", "F0", "Foo",
    ] {
        assert!(input.parse::<HotkeySpec>().is_err(), "{input:?}");
    }
    assert_eq!(
        "Ctrl+Control+W".parse::<HotkeySpec>(),
        Err(HotkeyError::DuplicateModifier(KeyModifier::Ctrl))
    );
    assert_eq!(
        "Other+W".parse::<HotkeySpec>(),
        Err(HotkeyError::InvalidModifier("Other".into()))
    );
}

#[test]
fn conflict_reports_both_actions_even_for_manually_recorded_hotkeys() {
    use ActionId::*;
    let mut keys = KeybindingsConfig::default();
    keys.bindings
        .insert(OpenSettings, Some("Ctrl+Alt+x".parse().unwrap()));
    keys.bindings.insert(
        QuickInputTranslate,
        Some(HotkeySpec {
            modifiers: vec![KeyModifier::Alt, KeyModifier::Ctrl],
            key: "x".into(),
        }),
    );
    assert_eq!(
        keys.check_conflicts(),
        Err(HotkeyError::Conflict {
            first: QuickInputTranslate,
            second: OpenSettings,
            hotkey: "Ctrl+Alt+X".parse().unwrap(),
        })
    );
    keys.bindings.insert(QuickInputTranslate, None);
    keys.check_conflicts().unwrap();
}

#[test]
fn window_policies_match_each_window_kind() {
    use WindowKind::*;
    for (kind, auto_close_on_blur, supports_pin) in [
        (QuickTranslate, true, true),
        (ScreenshotSelector, true, false),
        (ScreenshotTranslate, true, true),
        (ScreenshotOverlayPlaceholder, true, false),
        (Settings, false, false),
    ] {
        assert_eq!(
            kind.policy(),
            WindowBehaviorPolicy {
                allow_maximize: false,
                auto_close_on_blur,
                blur_grace_ms: 150,
                supports_pin,
            }
        );
    }
}

#[test]
fn initial_config_uses_local_ocr_and_keeps_clipboard_watch_off() {
    let config: AppConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(config, AppConfig::default());
    assert_eq!(config.screenshot_mode, ScreenshotTranslateMode::TextExtract);
    assert!(!config.clipboard_watch.enabled);
    assert!(config.auto_copy_ocr_text);
    assert!(config.auto_check_updates);
    assert!(!config.clipboard_watch.double_copy_enabled);
    assert_eq!(config.theme.appearance, ThemeAppearance::System);
    assert_eq!(config.theme.frame, ThemeFrame::Outlined);
    assert_eq!(config.theme.palette, ThemePalette::Glacier);
    let ocr = config.ocr;
    assert_eq!(ocr.profiles.len(), 2);
    assert!(ocr.profiles.iter().all(|p| p.enabled));
    assert_eq!(ocr.default_profile_id, ocr.profiles[0].id);
    assert!(matches!(
        ocr.profiles[0].provider,
        OcrProviderConfig::WindowsMediaOcr { language_tag: None }
    ));
    assert_eq!(ocr.fallback_chain, [ocr.profiles[1].id.as_str()]);
    assert!(matches!(
        ocr.profiles[1].provider,
        OcrProviderConfig::PaddleOcrOnnx { preload: false, .. }
    ));
    let mut legacy = serde_json::to_value(&ocr).unwrap();
    legacy["profiles"][1]["provider"]
        .as_object_mut()
        .unwrap()
        .remove("preload");
    assert_eq!(serde_json::from_value::<OcrSettings>(legacy).unwrap(), ocr);
}

#[test]
fn config_path_uses_the_user_directory() {
    let path = AppConfig::config_path().unwrap();
    assert!(path.is_absolute());
    assert!(path.ends_with("FoxGloss/config.json"));
    #[cfg(windows)]
    assert_eq!(
        path.parent().unwrap().parent().unwrap(),
        std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap())
    );
}

#[test]
fn save_creates_parent_and_replaces_file_without_rewriting_old_contents() {
    let root = tempdir().unwrap();
    let path = root.path().join("设置/config.json");
    let mut config = AppConfig::default();
    config.save(&path).unwrap();
    let original = root.path().join("original.json");
    fs::hard_link(&path, &original).unwrap();
    config.theme.palette = ThemePalette::Koro;
    config.target_lang = "ja".into();
    config
        .keybindings
        .bindings
        .insert(ActionId::ScreenshotTextTranslate, None);
    config.save(&path).unwrap();
    assert_eq!(AppConfig::load(&path).unwrap(), config);
    assert_eq!(AppConfig::load(original).unwrap(), AppConfig::default());
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn failed_replace_keeps_original_and_removes_temp_file() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let mut config = AppConfig::default();
    config.save(&path).unwrap();
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    config.target_lang = "de".into();
    assert!(matches!(config.save(&path), Err(ConfigError::Io(_))));
    drop(handle);
    assert_eq!(AppConfig::load(&path).unwrap(), AppConfig::default());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn unreadable_and_invalid_configs_are_not_replaced() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    assert!(
        matches!(AppConfig::load(&path), Err(ConfigError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound)
    );
    fs::write(&path, "{").unwrap();
    assert!(matches!(AppConfig::load(&path), Err(ConfigError::Json(_))));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{");
    assert!(matches!(
        AppConfig::default().save(path.join("child")),
        Err(ConfigError::Io(_))
    ));
    assert!(matches!(
        AppConfig::default().save(root.path()),
        Err(ConfigError::Io(_))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{");
}

#[test]
fn conflicts_reject_both_save_and_load() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let mut config = AppConfig::default();
    config.save(&path).unwrap();
    config
        .keybindings
        .bindings
        .insert(ActionId::OpenSettings, Some("Alt+E".parse().unwrap()));
    assert!(matches!(
        config.save(&path),
        Err(ConfigError::Hotkey(HotkeyError::Conflict { .. }))
    ));
    assert_eq!(AppConfig::load(&path).unwrap(), AppConfig::default());
    fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
    assert!(matches!(
        AppConfig::load(&path),
        Err(ConfigError::Hotkey(HotkeyError::Conflict { .. }))
    ));
}

fn online_config() -> AppConfig {
    let mut config: AppConfig = serde_json::from_value(json!({
        "model_profiles": [{
            "id":"m", "name":"模型", "provider":"open_ai_responses", "model":"example",
            "secret_ref":"model-key", "supports_vision":true, "fallback_model_ids":[],
            "transport":{
                "mode":"auto_ws_then_http", "http_endpoint":"https://example.org/http",
                "ws":{
                    "endpoint":"wss://example.org/ws",
                    "protocol_preset":{"type":"open_ai_responses"},
                    "extra_headers":[["Accept","application/json"]], "subprotocols":[],
                    "heartbeat_interval_secs":30, "idle_disconnect_secs":120, "enable_warmup":true
                }
            },
            "reasoning":{"mode":"disabled", "expose_reasoning_stream":false, "wire_style":{"style":"open_ai_responses_effort"}}
        }],
        "agent_profiles":[{
            "id":"a", "name":"办公", "model_profile_id":"m", "prompt_template":"翻译 {{text}}",
            "reasoning_override":"inherit", "glossary":[], "batch_policy":{}
        }],
        "default_agent_profile_id":"a"
    })).unwrap();
    config.ocr.profiles.push(
        serde_json::from_value(json!({
            "id":"http", "name":"远程 OCR", "enabled":true,
            "provider":{
                "kind":"generic_http", "endpoint":"https://example.org/ocr", "method":"POST",
                "headers":[], "secret_ref":"ocr-key", "payload_mode":"base64_json",
                "text_json_path":"$.text"
            }
        }))
        .unwrap(),
    );
    config
}

#[test]
fn profiles_persist_only_secret_references() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let config = online_config();
    let store = MemorySecretStore::default();
    store.set("model-key", "model-secret-value").unwrap();
    store.set("ocr-key", "ocr-secret-value").unwrap();
    config.save(&path).unwrap();
    let json = fs::read_to_string(&path).unwrap();
    for key in ["model-key", "ocr-key"] {
        assert!(json.contains(key));
        assert!(!json.contains(&store.get(key).unwrap()));
    }
    assert!(!json.contains("api_key"));
    assert_eq!(AppConfig::load(path).unwrap(), config);
}

#[test]
fn plaintext_auth_headers_cannot_be_saved() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let mut model = online_config();
    model.model_profiles[0]
        .transport
        .ws
        .as_mut()
        .unwrap()
        .extra_headers
        .push(("aUThorization".into(), "Bearer sample".into()));
    let mut ocr = online_config();
    let OcrProviderConfig::GenericHttp { headers, .. } =
        &mut ocr.ocr.profiles.last_mut().unwrap().provider
    else {
        unreachable!()
    };
    headers.push(("X-API-Key".into(), "sample".into()));
    for config in [model, ocr] {
        assert!(matches!(
            config.save(&path),
            Err(ConfigError::InlineCredential(_))
        ));
        assert!(!path.exists());
    }
}

#[test]
fn query_credentials_are_rejected_without_printing_the_value() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let mut config = online_config();
    for field in ["key", "api%5Fkey", "access_token"] {
        config.model_profiles[0].transport.http_endpoint =
            Some(format!("https://example.org/?v=1&{field}=private-value"));
        let error = config.save(&path).unwrap_err();
        assert!(matches!(error, ConfigError::InlineCredential(_)));
        assert!(!error.to_string().contains("private-value"));
        assert!(!path.exists());
    }
    config.model_profiles[0].transport.http_endpoint =
        Some("https://example.org/?key={{api_key}}".into());
    config.save(&path).unwrap();
    assert_eq!(AppConfig::load(path).unwrap(), config);
}

#[test]
fn nested_ws_credentials_are_rejected_on_load() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let mut config = serde_json::to_value(online_config()).unwrap();
    config["model_profiles"][0]["transport"]["ws"]["protocol_preset"] = json!({
        "type":"generic_json",
        "handshake_payload":{"auth":[{"apiKey":"private-value"}]},
        "request_template":{"key":"{{model}}"},
        "delta_text_path":"$.data", "done_match_path":"$.done", "done_match_value":true
    });
    fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
    assert!(matches!(
        AppConfig::load(path),
        Err(ConfigError::InlineCredential(_))
    ));
}

#[test]
fn ocr_json_body_accepts_secret_placeholders_and_rejects_literal_keys() {
    let root = tempdir().unwrap();
    let path = root.path().join("config.json");
    let mut config = online_config();
    for value in ["{{api_key}}", "private-value"] {
        let OcrProviderConfig::GenericHttp { body_template, .. } =
            &mut config.ocr.profiles.last_mut().unwrap().provider
        else {
            unreachable!()
        };
        *body_template = Some(json!({"api_key":value, "image":"{{base64}}"}).to_string());
        if value == "{{api_key}}" {
            config.save(&path).unwrap();
        } else {
            assert!(matches!(
                config.save(&path),
                Err(ConfigError::InlineCredential(_))
            ));
        }
    }
    let contents = fs::read_to_string(path).unwrap();
    assert!(contents.contains("{{api_key}}"));
    assert!(!contents.contains("private-value"));
}
