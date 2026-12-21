use foxgloss_core::config::ClipboardWatchConfig;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardEvent {
    Copy(String),
    DoubleCopy(String),
}

/// 每次传入一个剪贴板快照及同一单调时钟的毫秒值。
/// enabled 控制监听总开关，double_copy_enabled 开启时仅通知第二次复制。
#[derive(Default)]
pub struct DoubleCopyDetector {
    config: ClipboardWatchConfig,
    last_sequence: Option<u32>,
    first_copy: Option<(u64, String)>,
    own_text: Option<String>,
}

impl DoubleCopyDetector {
    pub fn new(config: ClipboardWatchConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    pub fn enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn seen(&self, sequence: u32) -> bool {
        self.last_sequence == Some(sequence)
    }

    /// 已知写入序号时只跳过该序号，用户再次复制相同文字仍然有效。
    /// 未提供序号时只比较下一次更新的内容。
    pub fn ignore_write(&mut self, sequence: Option<u32>, text: Option<&str>) {
        self.first_copy = None;
        self.last_sequence = sequence;
        self.own_text = if sequence.is_none() {
            text.map(str::to_owned)
        } else {
            None
        };
    }

    pub fn observe(
        &mut self,
        sequence: u32,
        text: Option<&str>,
        now_ms: u64,
    ) -> Option<ClipboardEvent> {
        if self.seen(sequence) {
            return None;
        }
        self.last_sequence = Some(sequence);
        let previous = self.first_copy.take();
        let own_text = self.own_text.take();
        let text = text.filter(|s| !s.trim().is_empty())?;
        if !self.enabled() || own_text.as_deref() == Some(text) {
            return None;
        }
        if !self.config.double_copy_enabled {
            return Some(ClipboardEvent::Copy(text.into()));
        }
        if let Some((time, first)) = previous
            && now_ms - time <= self.config.double_copy_interval_ms
            && first == text
        {
            return Some(ClipboardEvent::DoubleCopy(first));
        }
        self.first_copy = Some((now_ms, text.into()));
        None
    }
}
