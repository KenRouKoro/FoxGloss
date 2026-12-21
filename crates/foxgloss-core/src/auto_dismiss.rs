use crate::config::{WindowBehaviorPolicy, WindowKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoDismissState {
    Hidden,
    OpeningGrace,
    Active,
    Pinned,
    PopupProtected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Window,
    OwnedPopup,
    /// 其他应用或本应用的另一个顶层窗口。
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum DismissAction {
    None,
    /// 宿主隐藏窗口并取消该窗口未完成的翻译请求。
    CloseAndCancel,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("没有已登记的子浮层可关闭")]
pub struct NoActivePopup;

/// 时间参数使用同一单调时钟的毫秒值。
#[derive(Debug)]
pub struct AutoDismissController {
    policy: WindowBehaviorPolicy,
    state: AutoDismissState,
    opened_at_ms: u64,
    active_child_popups: usize,
}

impl AutoDismissController {
    pub fn new(kind: WindowKind) -> Self {
        Self {
            policy: kind.policy(),
            state: AutoDismissState::Hidden,
            opened_at_ms: 0,
            active_child_popups: 0,
        }
    }

    pub fn state(&self) -> AutoDismissState {
        self.state
    }

    pub fn show(&mut self, now_ms: u64) {
        self.opened_at_ms = now_ms;
        self.active_child_popups = 0;
        self.state = AutoDismissState::OpeningGrace;
    }

    /// 焦点变化时调用。保护期结束时，宿主重新查询前台窗口并再次调用。
    pub fn update_focus(&mut self, now_ms: u64, target: FocusTarget) -> DismissAction {
        use AutoDismissState::*;

        if matches!(self.state, Hidden | Pinned) {
            return DismissAction::None;
        }
        self.state = self.visible_state(now_ms, target);
        if self.state == Active && target == FocusTarget::External && self.policy.auto_close_on_blur
        {
            return self.close();
        }
        DismissAction::None
    }

    fn visible_state(&self, now_ms: u64, target: FocusTarget) -> AutoDismissState {
        if now_ms - self.opened_at_ms < self.policy.blur_grace_ms {
            AutoDismissState::OpeningGrace
        } else if self.active_child_popups > 0 || target == FocusTarget::OwnedPopup {
            AutoDismissState::PopupProtected
        } else {
            AutoDismissState::Active
        }
    }

    /// 点击图钉时焦点在本窗口。取消固定不重启保护期。
    pub fn set_pinned(&mut self, now_ms: u64, pinned: bool) {
        if self.policy.supports_pin && self.state != AutoDismissState::Hidden {
            self.state = if pinned {
                AutoDismissState::Pinned
            } else {
                self.visible_state(now_ms, FocusTarget::Window)
            };
        }
    }

    pub fn popup_opened(&mut self) {
        if self.state == AutoDismissState::Hidden {
            return;
        }
        self.active_child_popups += 1;
        if self.state == AutoDismissState::Active {
            self.state = AutoDismissState::PopupProtected;
        }
    }

    /// 最后一个子浮层关闭时，使用此刻的焦点决定是否关闭父窗口。
    pub fn popup_closed(
        &mut self,
        now_ms: u64,
        target: FocusTarget,
    ) -> Result<DismissAction, NoActivePopup> {
        if self.state == AutoDismissState::Hidden {
            return Ok(DismissAction::None);
        }
        self.active_child_popups = self
            .active_child_popups
            .checked_sub(1)
            .ok_or(NoActivePopup)?;
        Ok(self.update_focus(now_ms, target))
    }

    pub fn escape(&mut self) -> DismissAction {
        if self.policy.auto_close_on_blur {
            self.close()
        } else {
            DismissAction::None
        }
    }

    pub fn close(&mut self) -> DismissAction {
        if self.state == AutoDismissState::Hidden {
            return DismissAction::None;
        }
        self.state = AutoDismissState::Hidden;
        self.active_child_popups = 0;
        DismissAction::CloseAndCancel
    }
}
