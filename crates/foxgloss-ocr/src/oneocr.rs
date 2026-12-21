use std::path::PathBuf;

use async_trait::async_trait;

use crate::{
    CancellationToken, CaptureRegion, OcrDocument, OcrError, OcrOptions, OcrProvider,
    OcrUnavailableReason, check_cancel,
};

/// 只查询当前用户注册的截图工具安装包，不加载其中的文件。
pub struct WindowsOneOcrProbe {
    id: String,
}

impl WindowsOneOcrProbe {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }

    #[cfg(windows)]
    pub fn probe(&self) -> Result<PathBuf, OcrUnavailableReason> {
        use windows::{
            Management::Deployment::PackageManager,
            core::{Error, HSTRING, h},
        };
        let failed = |e: Error| {
            OcrUnavailableReason::MissingRuntime(format!("无法查询截图工具安装目录 ({e})"))
        };
        let packages = PackageManager::new()
            .map_err(failed)?
            .FindPackagesByUserSecurityIdPackageFamilyName(
                &HSTRING::new(),
                h!("Microsoft.ScreenSketch_8wekyb3d8bbwe"),
            )
            .map_err(failed)?;
        let iter = packages.First().map_err(failed)?;
        let mut reason = OcrUnavailableReason::MissingRuntime("Windows 11 截图工具".into());
        while iter.HasCurrent().map_err(failed)? {
            let path = iter
                .Current()
                .and_then(|pkg| pkg.InstalledPath())
                .map_err(failed)?;
            let dir = PathBuf::from(path.to_os_string()).join("SnippingTool");
            match check_files(&dir) {
                Ok(()) => return Ok(dir),
                Err(e) => reason = e,
            }
            iter.MoveNext().map_err(failed)?;
        }
        Err(reason)
    }

    #[cfg(not(windows))]
    pub fn probe(&self) -> Result<PathBuf, OcrUnavailableReason> {
        Err(OcrUnavailableReason::UnsupportedPlatform)
    }

    fn reason(&self) -> OcrUnavailableReason {
        match self.probe() {
            Err(reason) => reason,
            Ok(dir) => OcrUnavailableReason::MissingRuntime(format!(
                "OneOCR 识别接口（已找到 {}，仅支持探测）",
                dir.display()
            )),
        }
    }
}

#[cfg(windows)]
fn check_files(dir: &std::path::Path) -> Result<(), OcrUnavailableReason> {
    let dll = dir.join("oneocr.dll");
    if !dll.is_file() {
        return Err(OcrUnavailableReason::MissingRuntime(
            dll.display().to_string(),
        ));
    }
    let model = dir.join("oneocr.onemodel");
    if !model.is_file() {
        return Err(OcrUnavailableReason::MissingModel(
            model.display().to_string(),
        ));
    }
    Ok(())
}

#[async_trait]
impl OcrProvider for WindowsOneOcrProbe {
    fn id(&self) -> &str {
        &self.id
    }

    fn is_available(&self) -> Result<(), OcrUnavailableReason> {
        Err(self.reason())
    }

    async fn recognize(
        &self,
        _: &CaptureRegion,
        _: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        check_cancel(&cancel)?;
        Err(self.reason().into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn requires_both_files_in_one_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(matches!(
            check_files(dir),
            Err(OcrUnavailableReason::MissingRuntime(_))
        ));
        std::fs::File::create(dir.join("oneocr.dll")).unwrap();
        assert!(matches!(
            check_files(dir),
            Err(OcrUnavailableReason::MissingModel(_))
        ));
        std::fs::File::create(dir.join("oneocr.onemodel")).unwrap();
        check_files(dir).unwrap();
    }
}
