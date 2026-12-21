use std::{
    sync::{MutexGuard, TryLockError},
    thread,
    time::{Duration, Instant},
};

use clipboard_win::{
    Clipboard, EnumFormats, Unicode, empty,
    formats::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT},
    get, get_owner, is_format_avail,
    options::NoClear,
    raw,
};
use foxgloss_core::config::ClipboardWatchConfig;
use windows::Win32::{
    System::DataExchange::GetClipboardSequenceNumber, UI::WindowsAndMessaging::DestroyWindow,
};

use super::{WindowsBackend, message_window};
use crate::{
    CaptureError, ClipboardEvent, ClipboardWatcher, DoubleCopyDetector, SelectionOutcome,
    SelectionSource,
};

fn failed(error: impl ToString) -> CaptureError {
    CaptureError::Clipboard(error.to_string())
}

fn sequence() -> Result<u32, CaptureError> {
    match unsafe { GetClipboardSequenceNumber() } {
        0 => Err(failed("无法读取剪贴板序号")),
        n => Ok(n),
    }
}

// 在打开剪贴板期间读取数据和序号。按需呈现的文字可能在读取时改变序号。
fn read_text() -> Result<Option<String>, CaptureError> {
    is_format_avail(CF_UNICODETEXT)
        .then(|| get(Unicode).map_err(failed))
        .transpose()
}

struct Snapshot {
    text: Option<String>,
    formats: Vec<(u32, Vec<u8>)>,
    sequence: u32,
}

impl Snapshot {
    fn backup() -> Result<Self, CaptureError> {
        let _open = Clipboard::new_attempts(10).map_err(failed)?;
        let text = read_text()?;
        let mut formats = Vec::new();
        let mut available = EnumFormats::new().peekable();
        let was_empty = available.peek().is_none();
        for format in available {
            // 只复制可以按字节还原的格式。位图句柄由系统从 DIB 重新生成。
            if matches!(format, CF_DIB | CF_DIBV5 | CF_HDROP)
                || format >= 0xc000
                    && matches!(
                        raw::format_name_big(format).as_deref(),
                        Some("HTML Format" | "Rich Text Format" | "PNG" | "Preferred DropEffect")
                    )
            {
                let mut bytes = Vec::new();
                raw::get_vec(format, &mut bytes).map_err(failed)?;
                formats.push((format, bytes));
            }
        }
        if !was_empty && text.is_none() && formats.is_empty() {
            return Err(failed("无法备份当前剪贴板格式"));
        }
        Ok(Self {
            text,
            formats,
            sequence: sequence()?,
        })
    }

    fn finish(
        self,
        copied_text: Result<Option<String>, CaptureError>,
        restore: impl FnOnce(&Self) -> Result<(), CaptureError>,
    ) -> Result<SelectionOutcome, CaptureError> {
        restore(&self)?;
        Ok(match copied_text? {
            Some(text) if !text.trim().is_empty() => SelectionOutcome::Selected {
                text,
                source: SelectionSource::ClipboardFallback,
            },
            _ => SelectionOutcome::Empty {
                clipboard_preview: self.text,
            },
        })
    }
}

fn write(
    detector: &mut DoubleCopyDetector,
    expected: Option<u32>,
    text: Option<&str>,
    formats: &[(u32, Vec<u8>)],
) -> Result<(), CaptureError> {
    let owner = message_window().map_err(failed)?;
    let result = (|| {
        let _open = Clipboard::new_attempts_for(owner.0, 10).map_err(failed)?;
        // 打开后再校验，用户在延时期间复制的新内容应当留下。
        if let Some(expected) = expected
            && sequence()? != expected
        {
            return Ok(());
        }
        empty().map_err(failed)?;
        if let Some(text) = text {
            raw::set_string_with(text, NoClear).map_err(failed)?;
        }
        for (format, bytes) in formats {
            raw::set_without_clear(*format, bytes).map_err(failed)?;
        }
        Ok(())
    })();
    // CloseClipboard 后系统可能补充文本格式。仅记录此窗口仍持有的序号。
    let written = sequence();
    if let Ok(seq) = &written
        && get_owner().is_some_and(|hwnd| hwnd.as_ptr() == owner.0)
    {
        detector.ignore_write(Some(*seq), text);
    }
    unsafe { DestroyWindow(owner) }.map_err(failed)?;
    result?;
    written.map(|_| ())
}

impl WindowsBackend {
    fn detector(&self) -> Result<MutexGuard<'_, DoubleCopyDetector>, CaptureError> {
        self.clipboard.lock().map_err(failed)
    }

    pub(super) fn copy_selection(
        &self,
        copy: impl FnOnce() -> Result<(), CaptureError>,
    ) -> Result<SelectionOutcome, CaptureError> {
        let mut detector = self.detector()?;
        let backup = Snapshot::backup()?;
        copy()?;
        let deadline = Instant::now() + Duration::from_millis(200);
        while sequence()? == backup.sequence {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(SelectionOutcome::Empty {
                    clipboard_preview: backup.text,
                });
            }
            thread::sleep(remaining.min(Duration::from_millis(5)));
        }
        let (text, copied) = {
            let _open = Clipboard::new_attempts(10).map_err(failed)?;
            (read_text(), sequence()?)
        };
        detector.ignore_write(Some(copied), None);
        thread::sleep(Duration::from_millis(30));
        backup.finish(text, |snapshot| {
            write(
                &mut detector,
                Some(copied),
                snapshot.text.as_deref(),
                &snapshot.formats,
            )
        })
    }
}

impl ClipboardWatcher for WindowsBackend {
    fn configure_clipboard(&self, config: ClipboardWatchConfig) -> Result<(), CaptureError> {
        let mut detector = self.detector()?;
        let mut updated = DoubleCopyDetector::new(config);
        if updated.enabled() {
            updated.ignore_write(Some(sequence()?), None);
        }
        *detector = updated;
        Ok(())
    }

    fn poll_clipboard(&self) -> Result<Option<ClipboardEvent>, CaptureError> {
        let mut detector = match self.clipboard.try_lock() {
            Ok(detector) => detector,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(e) => return Err(failed(e)),
        };
        if !detector.enabled() || detector.seen(sequence()?) {
            return Ok(None);
        }
        let _open = Clipboard::new_attempts(10).map_err(failed)?;
        let text = read_text()?;
        Ok(detector.observe(
            sequence()?,
            text.as_deref(),
            self.started.elapsed().as_millis() as u64,
        ))
    }

    fn write_clipboard_text(&self, text: &str) -> Result<(), CaptureError> {
        let mut detector = self.detector()?;
        write(&mut detector, None, Some(text), &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn original() -> Snapshot {
        Snapshot {
            text: Some("原文".into()),
            formats: vec![(CF_DIB, vec![1, 2])],
            sequence: 8,
        }
    }

    #[test]
    fn restores_original_and_returns_selection_or_preview() {
        let mut restored = Vec::new();
        let mut restore = |backup: &Snapshot| {
            assert_eq!(backup.formats, [(CF_DIB, vec![1, 2])]);
            restored.push(backup.text.clone());
            Ok(())
        };
        let result = original()
            .finish(Ok(Some("选区".into())), &mut restore)
            .unwrap();
        assert_eq!(
            result,
            SelectionOutcome::Selected {
                text: "选区".into(),
                source: SelectionSource::ClipboardFallback
            }
        );
        for copied in [None, Some(" \t".into())] {
            assert_eq!(
                original().finish(Ok(copied), &mut restore).unwrap(),
                SelectionOutcome::Empty {
                    clipboard_preview: Some("原文".into())
                }
            );
        }
        assert!(
            matches!(original().finish(Err(failed("读取")), &mut restore), Err(CaptureError::Clipboard(reason)) if reason == "读取")
        );
        assert_eq!(restored, vec![Some("原文".into()); 4]);
    }

    #[test]
    fn reports_restore_failure_even_after_a_successful_copy() {
        let result = original().finish(Ok(Some("选区".into())), |_| Err(failed("还原")));
        assert!(matches!(result, Err(CaptureError::Clipboard(reason)) if reason == "还原"));
    }
}
