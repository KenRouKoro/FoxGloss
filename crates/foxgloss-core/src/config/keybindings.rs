use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionId {
    ScreenshotTextTranslate,
    SelectionCopyTranslate,
    ScreenshotOverlayTranslate,
    QuickInputTranslate,
    OpenSettings,
    ToggleClipboardWatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyModifier {
    Ctrl,
    Alt,
    Shift,
    Super,
}

impl FromStr for KeyModifier {
    type Err = HotkeyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Ok(Self::Ctrl),
            "alt" => Ok(Self::Alt),
            "shift" => Ok(Self::Shift),
            "super" | "win" => Ok(Self::Super),
            _ => Err(HotkeyError::InvalidModifier(input.to_owned())),
        }
    }
}

impl fmt::Display for KeyModifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::Shift => "Shift",
            Self::Super => "Super",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HotkeyError {
    #[error("无法识别修饰键 {0:?}")]
    InvalidModifier(String),
    #[error("修饰键 {0} 重复")]
    DuplicateModifier(KeyModifier),
    #[error("无效的主键 {0:?}")]
    InvalidKey(String),
    #[error("{first:?} 和 {second:?} 同时绑定了 {hotkey}")]
    Conflict {
        first: ActionId,
        second: ActionId,
        hotkey: HotkeySpec,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HotkeySpec {
    pub modifiers: Vec<KeyModifier>,
    pub key: String,
}

impl HotkeySpec {
    /// 主键可以是字母、数字、F1 到 F24 或常用功能键。
    pub fn new(mut modifiers: Vec<KeyModifier>, key: &str) -> Result<Self, HotkeyError> {
        modifiers.sort_unstable();
        if let Some(pair) = modifiers.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(HotkeyError::DuplicateModifier(pair[0]));
        }
        let key = key.trim();
        let named_keys = [
            "Space",
            "Enter",
            "Tab",
            "Escape",
            "Backspace",
            "Delete",
            "Insert",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "Up",
            "Down",
            "Left",
            "Right",
            "PrintScreen",
            "Pause",
            "Minus",
            "Equal",
            "Comma",
            "Period",
            "Slash",
            "Backslash",
            "Semicolon",
            "Quote",
            "Backquote",
            "BracketLeft",
            "BracketRight",
        ];
        let key = if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
            key.to_ascii_uppercase()
        } else if let Some(number) = key.strip_prefix(['F', 'f'])
            && let Ok(n @ 1..=24) = number.parse::<u8>()
        {
            format!("F{n}")
        } else if let Some(name) = named_keys
            .iter()
            .find(|name| name.eq_ignore_ascii_case(key))
        {
            (*name).to_owned()
        } else {
            return Err(HotkeyError::InvalidKey(key.to_owned()));
        };
        Ok(Self { modifiers, key })
    }
}

impl FromStr for HotkeySpec {
    type Err = HotkeyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let Some((parts, key)) = input.rsplit_once('+') else {
            return Self::new(Vec::new(), input);
        };
        let modifiers = parts.split('+').map(str::parse).collect::<Result<_, _>>()?;
        Self::new(modifiers, key)
    }
}

impl fmt::Display for HotkeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for modifier in &self.modifiers {
            write!(f, "{modifier}+")?;
        }
        f.write_str(&self.key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeybindingsConfig {
    pub bindings: BTreeMap<ActionId, Option<HotkeySpec>>,
}

impl Default for KeybindingsConfig {
    fn default() -> Self {
        use ActionId::*;

        let alt = |key: &str| {
            Some(HotkeySpec {
                modifiers: vec![KeyModifier::Alt],
                key: key.into(),
            })
        };
        Self {
            bindings: BTreeMap::from([
                (ScreenshotTextTranslate, alt("W")),
                (SelectionCopyTranslate, alt("E")),
                (ScreenshotOverlayTranslate, None),
                (QuickInputTranslate, None),
                (OpenSettings, None),
                (ToggleClipboardWatch, None),
            ]),
        }
    }
}

impl KeybindingsConfig {
    /// 录制器也可以直接构建 HotkeySpec，比较时统一修饰键顺序和键名大小写。
    pub fn check_conflicts(&self) -> Result<(), HotkeyError> {
        let mut assigned = BTreeMap::new();
        for (&action, binding) in &self.bindings {
            if let Some(spec) = binding {
                let hotkey = HotkeySpec::new(spec.modifiers.clone(), &spec.key)?;
                if let Some(first) = assigned.insert(hotkey.clone(), action) {
                    return Err(HotkeyError::Conflict {
                        first,
                        second: action,
                        hotkey,
                    });
                }
            }
        }
        Ok(())
    }
}
