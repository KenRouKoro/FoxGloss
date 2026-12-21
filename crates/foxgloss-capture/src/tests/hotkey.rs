use std::collections::BTreeMap;

use foxgloss_core::config::{ActionId::*, HotkeyError, HotkeySpec, KeyModifier, KeybindingsConfig};

use crate::{
    CaptureError,
    hotkey::{HotkeyRegistry, Shortcut},
};

fn shortcut(input: &str) -> Shortcut {
    Shortcut::parse(&input.parse().unwrap()).unwrap()
}

#[test]
fn maps_letters_digits_function_keys_and_named_keys() {
    assert_eq!(shortcut("Alt+e").id(), 0x145);
    assert_eq!(shortcut("ctrl+shift+Win+Alt+0").id(), 0xf30);
    assert_eq!(shortcut("F").key, 0x46);
    assert_eq!(shortcut("f01").key, 0x70);
    assert_eq!(shortcut("F24").key, 0x87);
    for (key, vk) in [
        ("Space", 32),
        ("Enter", 13),
        ("Tab", 9),
        ("Escape", 27),
        ("Backspace", 8),
        ("Delete", 46),
        ("Insert", 45),
        ("Home", 36),
        ("End", 35),
        ("PageUp", 33),
        ("PageDown", 34),
        ("Up", 38),
        ("Down", 40),
        ("Left", 37),
        ("Right", 39),
        ("PrintScreen", 44),
        ("Pause", 19),
        ("Minus", 189),
        ("Equal", 187),
        ("Comma", 188),
        ("Period", 190),
        ("Slash", 191),
        ("Backslash", 220),
        ("Semicolon", 186),
        ("Quote", 222),
        ("Backquote", 192),
        ("BracketLeft", 219),
        ("BracketRight", 221),
    ] {
        assert_eq!(shortcut(key).key, vk, "{key}");
    }
}

#[test]
fn reports_every_conflict_and_invalid_recorder_binding() {
    let mut config = KeybindingsConfig::default();
    for (action, modifiers, key) in [
        (QuickInputTranslate, vec![KeyModifier::Alt], " w "),
        (OpenSettings, vec![KeyModifier::Alt; 2], "D"),
        (ToggleClipboardWatch, vec![], "F25"),
    ] {
        config.bindings.insert(
            action,
            Some(HotkeySpec {
                modifiers,
                key: key.into(),
            }),
        );
    }
    let mut registry = HotkeyRegistry::default();
    let errors = registry
        .update(
            &config,
            |b| {
                if b.action == SelectionCopyTranslate {
                    return Err(CaptureError::HotkeyOccupied {
                        action: b.action,
                        hotkey: b.hotkey.clone(),
                    });
                }
                assert_eq!(b.shortcut, shortcut("Alt+W"));
                Ok(())
            },
            |_| unreachable!(),
        )
        .unwrap_err();
    assert!(matches!(errors.as_slice(), [
        CaptureError::InvalidHotkey { action: QuickInputTranslate, source: HotkeyError::Conflict {first:ScreenshotTextTranslate, ..}, .. },
        CaptureError::InvalidHotkey {action:OpenSettings, source:HotkeyError::DuplicateModifier(_), ..},
        CaptureError::InvalidHotkey {action:ToggleClipboardWatch, source:HotkeyError::InvalidKey(_), ..},
        CaptureError::HotkeyOccupied {action:SelectionCopyTranslate, hotkey},
    ] if hotkey.to_string() == "Alt+E"));
    assert_eq!(registry.action(0x145), None);
    assert_eq!(registry.action(0x157), Some(ScreenshotTextTranslate));
}

#[test]
fn remaps_without_reregistering_and_unregisters_disabled_keys() {
    let mut registry = HotkeyRegistry::default();
    registry
        .update(
            &KeybindingsConfig::default(),
            |_| Ok(()),
            |_| unreachable!(),
        )
        .unwrap();
    let mut config = KeybindingsConfig {
        bindings: BTreeMap::from([
            (SelectionCopyTranslate, Some("Alt+W".parse().unwrap())),
            (ScreenshotTextTranslate, Some("Alt+E".parse().unwrap())),
        ]),
    };
    registry
        .update(&config, |_| unreachable!(), |_| unreachable!())
        .unwrap();
    assert_eq!(registry.action(0x157), Some(SelectionCopyTranslate));
    assert_eq!(registry.action(0x145), Some(ScreenshotTextTranslate));
    config.bindings.insert(SelectionCopyTranslate, None);
    registry
        .update(
            &config,
            |_| unreachable!(),
            |b| {
                assert_eq!(b.action, SelectionCopyTranslate);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(registry.action(0x157), None);
    assert_eq!(registry.action(0x145), Some(ScreenshotTextTranslate));
}

#[test]
fn failed_unregister_keeps_the_actual_event_route() {
    let mut registry = HotkeyRegistry::default();
    let mut config = KeybindingsConfig::default();
    registry
        .update(&config, |_| Ok(()), |_| unreachable!())
        .unwrap();
    config.bindings.clear();
    let errors = registry
        .update(
            &config,
            |_| unreachable!(),
            |b| {
                Err(CaptureError::HotkeyFailed {
                    action: b.action,
                    hotkey: b.hotkey.clone(),
                    reason: "UnregisterHotKey".into(),
                })
            },
        )
        .unwrap_err();
    assert_eq!(errors.len(), 2);
    assert_eq!(registry.action(0x157), Some(ScreenshotTextTranslate));
    assert_eq!(registry.action(0x145), Some(SelectionCopyTranslate));
    registry
        .update(&config, |_| unreachable!(), |_| Ok(()))
        .unwrap();
    assert_eq!(registry.action(0x157), None);
    assert_eq!(registry.action(0x145), None);
}
