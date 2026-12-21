use crate::{
    auto_dismiss::{
        AutoDismissController,
        AutoDismissState::*,
        DismissAction::{CloseAndCancel, None},
        FocusTarget::*,
        NoActivePopup,
    },
    config::WindowKind::*,
};

fn active_window() -> AutoDismissController {
    let mut window = AutoDismissController::new(QuickTranslate);
    window.show(0);
    assert_eq!(window.update_focus(150, Window), None);
    assert_eq!(window.state(), Active);
    window
}

#[test]
fn hidden_window_ignores_focus_pin_and_late_notifications() {
    let mut window = AutoDismissController::new(QuickTranslate);
    assert_eq!(window.state(), Hidden);
    window.set_pinned(1, true);
    window.popup_opened();
    assert_eq!(window.update_focus(2, Window), None);
    assert_eq!(window.popup_closed(3, External), Ok(None));
    assert_eq!(window.escape(), None);
    assert_eq!(window.state(), Hidden);
}

#[test]
fn grace_rechecks_current_focus_at_exactly_150_ms() {
    for (target, action, state) in [
        (Window, None, Active),
        (OwnedPopup, None, PopupProtected),
        (External, CloseAndCancel, Hidden),
    ] {
        let mut window = AutoDismissController::new(QuickTranslate);
        window.show(8_000);
        assert_eq!(window.update_focus(8_000, Window), None);
        assert_eq!(window.update_focus(8_149, External), None);
        assert_eq!(window.state(), OpeningGrace);
        assert_eq!(window.update_focus(8_150, target), action);
        assert_eq!(window.state(), state);
    }
}

#[test]
fn external_focus_cancels_each_function_window_once() {
    for kind in [
        QuickTranslate,
        ScreenshotSelector,
        ScreenshotTranslate,
        ScreenshotOverlayPlaceholder,
    ] {
        let mut window = AutoDismissController::new(kind);
        window.show(5);
        assert_eq!(window.update_focus(155, Window), None);
        assert_eq!(window.update_focus(156, External), CloseAndCancel);
        assert_eq!(window.state(), Hidden);
        assert_eq!(window.update_focus(157, External), None);
        assert_eq!(window.close(), None);
    }
}

#[test]
fn pin_suspends_blur_until_unpinned() {
    for kind in [QuickTranslate, ScreenshotTranslate] {
        let mut window = AutoDismissController::new(kind);
        window.show(0);
        assert_eq!(window.update_focus(150, Window), None);
        window.set_pinned(151, true);
        assert_eq!(window.update_focus(800, External), None);
        assert_eq!(window.state(), Pinned);
        window.set_pinned(900, false);
        assert_eq!(window.state(), Active);
        assert_eq!(window.update_focus(901, External), CloseAndCancel);
    }
}

#[test]
fn pin_and_popups_do_not_restart_or_shorten_grace() {
    let mut window = AutoDismissController::new(QuickTranslate);
    window.show(0);
    window.set_pinned(10, true);
    window.popup_opened();
    assert_eq!(window.state(), Pinned);
    window.set_pinned(110, false);
    assert_eq!(window.state(), OpeningGrace);
    assert_eq!(window.popup_closed(130, External), Ok(None));
    assert_eq!(window.state(), OpeningGrace);
    assert_eq!(window.update_focus(150, External), CloseAndCancel);
}

#[test]
fn popups_remain_counted_while_pinned() {
    let mut window = active_window();
    window.popup_opened();
    window.set_pinned(160, true);
    window.popup_opened();
    assert_eq!(window.popup_closed(170, External), Ok(None));
    assert_eq!(window.state(), Pinned);
    window.set_pinned(180, false);
    assert_eq!(window.state(), PopupProtected);
    assert_eq!(window.popup_closed(190, External), Ok(CloseAndCancel));
}

#[test]
fn owned_popup_can_receive_focus_before_open_notification() {
    let mut window = active_window();
    assert_eq!(window.update_focus(160, OwnedPopup), None);
    assert_eq!(window.state(), PopupProtected);
    assert_eq!(window.update_focus(165, Window), None);
    assert_eq!(window.state(), Active);
    assert_eq!(window.update_focus(170, OwnedPopup), None);
    assert_eq!(window.update_focus(180, External), CloseAndCancel);
}

#[test]
fn last_nested_popup_uses_current_focus_even_if_parent_blurred() {
    for (target, action, state) in [
        (Window, None, Active),
        (External, CloseAndCancel, Hidden),
        (OwnedPopup, None, PopupProtected),
    ] {
        let mut window = active_window();
        window.popup_opened();
        window.popup_opened();
        assert_eq!(window.state(), PopupProtected);
        assert_eq!(window.update_focus(175, External), None);
        assert_eq!(window.popup_closed(200, External), Ok(None));
        assert_eq!(window.state(), PopupProtected);
        assert_eq!(window.popup_closed(250, target), Ok(action));
        assert_eq!(window.state(), state);
    }
}

#[test]
fn popup_survives_grace_and_unpaired_close_is_reported() {
    let mut window = AutoDismissController::new(ScreenshotTranslate);
    window.show(0);
    window.popup_opened();
    assert_eq!(window.update_focus(150, External), None);
    assert_eq!(window.state(), PopupProtected);
    assert_eq!(window.popup_closed(200, Window), Ok(None));
    assert_eq!(window.popup_closed(210, External), Err(NoActivePopup));
    assert_eq!(window.state(), Active);
}

#[test]
fn escape_closes_during_grace_active_popup_and_pin_and_resets_on_reopen() {
    let mut window = AutoDismissController::new(QuickTranslate);
    window.show(20);
    assert_eq!(window.escape(), CloseAndCancel);
    window.show(40);
    assert_eq!(window.update_focus(190, Window), None);
    assert_eq!(window.escape(), CloseAndCancel);
    window.show(200);
    assert_eq!(window.update_focus(350, Window), None);
    window.popup_opened();
    assert_eq!(window.escape(), CloseAndCancel);
    window.show(400);
    window.set_pinned(410, true);
    assert_eq!(window.escape(), CloseAndCancel);
    assert_eq!(window.state(), Hidden);
    window.show(500);
    assert_eq!(window.update_focus(649, External), None);
    assert_eq!(window.update_focus(650, External), CloseAndCancel);
}

#[test]
fn selector_and_overlay_cannot_be_pinned() {
    for kind in [ScreenshotSelector, ScreenshotOverlayPlaceholder] {
        let mut window = AutoDismissController::new(kind);
        window.show(0);
        window.set_pinned(40, true);
        assert_eq!(window.update_focus(150, External), CloseAndCancel);
        window.show(200);
        assert_eq!(window.escape(), CloseAndCancel);
    }
}

#[test]
fn settings_requires_explicit_close() {
    let mut window = AutoDismissController::new(Settings);
    window.show(0);
    window.set_pinned(160, true);
    assert_eq!(window.update_focus(170, External), None);
    window.popup_opened();
    assert_eq!(window.popup_closed(180, External), Ok(None));
    assert_eq!(window.escape(), None);
    assert_eq!(window.state(), Active);
    assert_eq!(window.close(), CloseAndCancel);
    assert_eq!(window.state(), Hidden);
}
