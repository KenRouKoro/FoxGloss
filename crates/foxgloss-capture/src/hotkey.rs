use std::collections::BTreeMap;

use foxgloss_core::config::{ActionId, HotkeyError, HotkeySpec, KeyModifier, KeybindingsConfig};

use crate::CaptureError;

/// Win32 修饰键位和虚拟键码。组合后的 ID 小于 RegisterHotKey 的 0xc000 上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shortcut {
    pub modifiers: u32,
    pub key: u32,
}

impl Shortcut {
    pub fn id(self) -> i32 {
        ((self.modifiers << 8) | self.key) as i32
    }

    pub(crate) fn parse(spec: &HotkeySpec) -> Result<Self, HotkeyError> {
        let normalized = HotkeySpec::new(spec.modifiers.clone(), &spec.key)?;
        let mut modifiers = 0;
        for modifier in normalized.modifiers {
            modifiers |= match modifier {
                KeyModifier::Alt => 1,
                KeyModifier::Ctrl => 2,
                KeyModifier::Shift => 4,
                KeyModifier::Super => 8,
            };
        }
        let key = match normalized.key.as_str() {
            key if key.len() == 1 => key.as_bytes()[0] as u32,
            "Space" => 0x20,
            "Enter" => 0x0d,
            "Tab" => 0x09,
            "Escape" => 0x1b,
            "Backspace" => 0x08,
            "Delete" => 0x2e,
            "Insert" => 0x2d,
            "Home" => 0x24,
            "End" => 0x23,
            "PageUp" => 0x21,
            "PageDown" => 0x22,
            "Up" => 0x26,
            "Down" => 0x28,
            "Left" => 0x25,
            "Right" => 0x27,
            "PrintScreen" => 0x2c,
            "Pause" => 0x13,
            "Minus" => 0xbd,
            "Equal" => 0xbb,
            "Comma" => 0xbc,
            "Period" => 0xbe,
            "Slash" => 0xbf,
            "Backslash" => 0xdc,
            "Semicolon" => 0xba,
            "Quote" => 0xde,
            "Backquote" => 0xc0,
            "BracketLeft" => 0xdb,
            "BracketRight" => 0xdd,
            key if key.starts_with('F') => 0x70 + key[1..].parse::<u32>().unwrap() - 1,
            _ => return Err(HotkeyError::InvalidKey(normalized.key)),
        };
        Ok(Self { modifiers, key })
    }
}

#[derive(Debug)]
pub(crate) struct Binding {
    pub action: ActionId,
    pub hotkey: HotkeySpec,
    pub shortcut: Shortcut,
}

#[derive(Default)]
pub(crate) struct HotkeyRegistry {
    active: BTreeMap<i32, Binding>,
}

impl HotkeyRegistry {
    pub fn action(&self, id: i32) -> Option<ActionId> {
        self.active.get(&id).map(|binding| binding.action)
    }

    /// 按组合键增删注册。两个动作交换按键时只需更新事件路由。
    pub fn update(
        &mut self,
        config: &KeybindingsConfig,
        register: impl Fn(&Binding) -> Result<(), CaptureError>,
        unregister: impl Fn(&Binding) -> Result<(), CaptureError>,
    ) -> Result<(), Vec<CaptureError>> {
        let mut requested = BTreeMap::<i32, Binding>::new();
        let mut errors = Vec::new();
        for (&action, spec) in &config.bindings {
            let Some(hotkey) = spec else { continue };
            let invalid = |source| CaptureError::InvalidHotkey {
                action,
                hotkey: hotkey.clone(),
                source,
            };
            match Shortcut::parse(hotkey) {
                Err(source) => errors.push(invalid(source)),
                Ok(shortcut) => {
                    if let Some(other) = requested.get(&shortcut.id()) {
                        errors.push(invalid(HotkeyError::Conflict {
                            first: other.action,
                            second: action,
                            hotkey: hotkey.clone(),
                        }));
                    } else {
                        requested.insert(
                            shortcut.id(),
                            Binding {
                                action,
                                hotkey: hotkey.clone(),
                                shortcut,
                            },
                        );
                    }
                }
            }
        }
        self.active.retain(|id, binding| {
            if let Some(new) = requested.remove(id) {
                *binding = new;
                true
            } else if let Err(error) = unregister(binding) {
                errors.push(error);
                true
            } else {
                false
            }
        });
        for (id, binding) in requested {
            match register(&binding) {
                Ok(()) => {
                    self.active.insert(id, binding);
                }
                Err(err) => errors.push(err),
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}
