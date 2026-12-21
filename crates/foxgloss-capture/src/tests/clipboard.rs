use foxgloss_core::config::ClipboardWatchConfig;

use crate::{
    ClipboardEvent::{Copy, DoubleCopy},
    DoubleCopyDetector,
};

fn double() -> DoubleCopyDetector {
    DoubleCopyDetector::new(ClipboardWatchConfig {
        enabled: true,
        double_copy_enabled: true,
        ..Default::default()
    })
}

#[test]
fn double_copy_needs_two_distinct_updates_per_pair() {
    let mut d = double();
    assert_eq!(d.observe(10, Some("选择"), 100), None);
    assert_eq!(d.observe(10, Some("选择"), 200), None);
    assert_eq!(
        d.observe(14, Some("选择"), 500),
        Some(DoubleCopy("选择".into()))
    );
    assert_eq!(d.observe(15, Some("选择"), 501), None);
    assert_eq!(
        d.observe(16, Some("选择"), 502),
        Some(DoubleCopy("选择".into()))
    );
}

#[test]
fn timeout_and_changed_content_start_new_pairs() {
    let mut d = double();
    assert_eq!(d.observe(1, Some("old"), 0), None);
    assert_eq!(d.observe(2, Some("old"), 401), None);
    assert_eq!(d.observe(3, Some("new"), 405), None);
    assert_eq!(
        d.observe(4, Some("new"), 420),
        Some(DoubleCopy("new".into()))
    );
    let mut d = DoubleCopyDetector::new(ClipboardWatchConfig {
        enabled: true,
        double_copy_enabled: true,
        double_copy_interval_ms: 30,
    });
    assert_eq!(d.observe(1, Some("a"), 0), None);
    assert_eq!(d.observe(2, Some("a"), 31), None);
    assert_eq!(d.observe(3, Some("a"), 61), Some(DoubleCopy("a".into())));
}

#[test]
fn ignore_selected_text_restore_and_translation_without_suppressing_later_copies() {
    let mut d = double();
    assert_eq!(d.observe(1, Some("a"), 10), None);
    d.ignore_write(Some(2), Some("selected"));
    d.ignore_write(Some(4), Some("a"));
    assert_eq!(d.observe(4, Some("a"), 20), None);
    assert_eq!(d.observe(5, Some("a"), 30), None);
    d.ignore_write(None, Some("译文"));
    assert_eq!(d.observe(6, Some("译文"), 40), None);
    assert_eq!(d.observe(7, Some("译文"), 50), None);
    assert_eq!(
        d.observe(8, Some("译文"), 60),
        Some(DoubleCopy("译文".into()))
    );
}

#[test]
fn single_copy_skips_blank_nontext_and_repeated_polls() {
    let mut d = DoubleCopyDetector::new(ClipboardWatchConfig {
        enabled: true,
        ..Default::default()
    });
    assert_eq!(d.observe(1, None, 10), None);
    assert_eq!(d.observe(2, Some("  \n"), 20), None);
    d.ignore_write(Some(3), Some("line\n"));
    assert_eq!(d.observe(3, Some("line\n"), 30), None);
    assert_eq!(
        d.observe(4, Some("line\n"), 40),
        Some(Copy("line\n".into()))
    );
    assert_eq!(d.observe(4, Some("line\n"), 50), None);
    d.ignore_write(None, Some("own"));
    assert_eq!(
        d.observe(5, Some("another"), 60),
        Some(Copy("another".into()))
    );
}

#[test]
fn disabled_watcher_never_emits() {
    for double_copy_enabled in [false, true] {
        let mut d = DoubleCopyDetector::new(ClipboardWatchConfig {
            double_copy_enabled,
            ..Default::default()
        });
        assert_eq!(d.observe(1, Some("text"), 10), None);
        assert_eq!(d.observe(2, Some("text"), 20), None);
    }
}
