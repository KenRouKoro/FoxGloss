use async_trait::async_trait;

use crate::{
    BoundingBox, CancellationToken, CaptureRegion, OcrDocument, OcrError, OcrOptions, OcrProvider,
    OcrUnavailableReason, check_cancel,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognizerLanguage {
    pub language_tag: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WordBox {
    pub line_id: u32,
    pub text: String,
    pub bbox: BoundingBox,
}

pub struct WindowsMediaOcr {
    id: String,
    language_tag: Option<String>,
}

/// 设置页可使用 try_available_recognizer_languages 区分枚举失败和未安装语言包。
pub fn available_recognizer_languages() -> Vec<RecognizerLanguage> {
    #[cfg(windows)]
    return try_available_recognizer_languages().unwrap_or_else(|e| {
        log::error!("无法枚举 Windows OCR 语言包，{e}");
        Vec::new()
    });
    #[cfg(not(windows))]
    Vec::new()
}

#[cfg(windows)]
pub use winrt::try_available_recognizer_languages;

#[cfg(not(windows))]
pub fn try_available_recognizer_languages() -> Result<Vec<RecognizerLanguage>, OcrUnavailableReason>
{
    Err(OcrUnavailableReason::UnsupportedPlatform)
}

impl WindowsMediaOcr {
    pub fn new(id: impl Into<String>, language_tag: Option<String>) -> Self {
        Self {
            id: id.into(),
            language_tag,
        }
    }

    fn check_language(&self, language: Option<&str>) -> Result<(), OcrUnavailableReason> {
        #[cfg(windows)]
        return winrt::engine(language).map(drop);
        #[cfg(not(windows))]
        {
            let _ = language;
            Err(OcrUnavailableReason::UnsupportedPlatform)
        }
    }

    /// 返回文档及按行号关联的词框。关闭坐标时词框列表为空。
    pub async fn recognize_with_words(
        &self,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<(OcrDocument, Vec<WordBox>), OcrError> {
        check_cancel(&cancel)?;
        #[cfg(windows)]
        return winrt::recognize(self, region, opts, cancel).await;
        #[cfg(not(windows))]
        {
            let _ = (region, opts);
            Err(OcrUnavailableReason::UnsupportedPlatform.into())
        }
    }
}

#[async_trait]
impl OcrProvider for WindowsMediaOcr {
    fn id(&self) -> &str {
        &self.id
    }

    fn is_available(&self) -> Result<(), OcrUnavailableReason> {
        self.check_language(self.language_tag.as_deref())
    }

    fn is_available_for(&self, opts: &OcrOptions) -> Result<(), OcrUnavailableReason> {
        self.check_language(
            opts.language_tag
                .as_deref()
                .or(self.language_tag.as_deref()),
        )
    }

    async fn recognize(
        &self,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        Ok(self.recognize_with_words(region, opts, cancel).await?.0)
    }
}

#[cfg(windows)]
mod winrt {
    use std::time::Instant;
    use windows::{
        Globalization::Language,
        Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::{OcrEngine, OcrResult},
        Storage::Streams::DataWriter,
        core::{Error, HSTRING},
    };

    use super::*;
    use crate::OcrLine;
    use crate::document::{document, line, union, validate_region};

    fn unavailable(e: Error) -> OcrUnavailableReason {
        OcrUnavailableReason::MissingRuntime(format!("Windows.Media.Ocr ({e})"))
    }

    fn failed(e: Error) -> OcrError {
        OcrError::RecognitionFailed(format!("Windows.Media.Ocr ({e})"))
    }

    pub fn try_available_recognizer_languages()
    -> Result<Vec<RecognizerLanguage>, OcrUnavailableReason> {
        let langs = OcrEngine::AvailableRecognizerLanguages().map_err(unavailable)?;
        (0..langs.Size().map_err(unavailable)?)
            .map(|i| {
                let lang = langs.GetAt(i).map_err(unavailable)?;
                Ok(RecognizerLanguage {
                    language_tag: lang.LanguageTag().map_err(unavailable)?.to_string(),
                    display_name: lang.DisplayName().map_err(unavailable)?.to_string(),
                })
            })
            .collect()
    }

    pub(super) fn engine(tag: Option<&str>) -> Result<OcrEngine, OcrUnavailableReason> {
        let result = if let Some(tag) = tag {
            let language = Language::CreateLanguage(&HSTRING::from(tag))
                .map_err(|e| OcrUnavailableReason::MissingLanguagePack(format!("{tag} ({e})")))?;
            if !OcrEngine::IsLanguageSupported(&language).map_err(unavailable)? {
                return Err(OcrUnavailableReason::MissingLanguagePack(tag.into()));
            }
            OcrEngine::TryCreateFromLanguage(&language)
        } else {
            OcrEngine::TryCreateFromUserProfileLanguages()
        };
        // 当用户首选语言均未安装 OCR 包时，WinRT 返回成功和空对象。
        result.map_err(|e| {
            if e.code().is_ok() {
                OcrUnavailableReason::MissingLanguagePack(tag.unwrap_or("用户首选语言").into())
            } else {
                unavailable(e)
            }
        })
    }

    fn bitmap(region: &CaptureRegion) -> windows::core::Result<SoftwareBitmap> {
        let mut pixels = region.image_rgba.clone();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(&pixels)?;
        SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            region.width as i32,
            region.height as i32,
            BitmapAlphaMode::Ignore,
        )
    }

    fn extract(
        result: OcrResult,
        lang: String,
        boxes: bool,
    ) -> windows::core::Result<(Vec<OcrLine>, Vec<WordBox>)> {
        let raw = result.Lines()?;
        let mut lines = Vec::new();
        let mut words = Vec::new();
        for i in 0..raw.Size()? {
            let row = raw.GetAt(i)?;
            let mut item = line(i as usize, &row.Text()?.to_string(), None);
            item.detected_lang = Some(lang.clone());
            if boxes {
                let tokens = row.Words()?;
                for j in 0..tokens.Size()? {
                    let word = tokens.GetAt(j)?;
                    let r = word.BoundingRect()?;
                    let bbox = BoundingBox {
                        x: r.X,
                        y: r.Y,
                        width: r.Width,
                        height: r.Height,
                        quad: None,
                    };
                    item.bbox = Some(item.bbox.map_or(bbox, |b| union(b, bbox)));
                    words.push(WordBox {
                        line_id: i,
                        text: word.Text()?.to_string(),
                        bbox,
                    });
                }
            }
            lines.push(item);
        }
        Ok((lines, words))
    }

    pub(super) async fn recognize(
        provider: &WindowsMediaOcr,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<(OcrDocument, Vec<WordBox>), OcrError> {
        let start = Instant::now();
        validate_region(region)?;
        let limit = OcrEngine::MaxImageDimension().map_err(failed)?;
        if region.width.max(region.height) > limit {
            return Err(OcrError::RecognitionFailed(format!(
                "Windows OCR 图片边长上限为 {limit} 像素"
            )));
        }
        let engine = engine(
            opts.language_tag
                .as_deref()
                .or(provider.language_tag.as_deref()),
        )?;
        let lang = engine
            .RecognizerLanguage()
            .and_then(|l| l.LanguageTag())
            .map_err(failed)?;
        let bitmap = bitmap(region).map_err(failed)?;
        let operation = engine.RecognizeAsync(&bitmap).map_err(failed)?;
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                operation.Cancel().map_err(failed)?;
                return Err(OcrError::Cancelled);
            }
            result = operation.clone() => result.map_err(failed)?,
        };
        let (lines, words) =
            extract(result, lang.to_string(), opts.include_bboxes).map_err(failed)?;
        Ok((
            document(provider.id(), lines, opts.include_bboxes, start)?,
            words,
        ))
    }
}
