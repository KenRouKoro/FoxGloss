//! PP-OCRv5 Mobile 安装。Windows 发行包自带运行库，离线版另内嵌模型。
use std::{
    env, fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use reqwest::Client;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use zip::ZipArchive;

use crate::{CancellationToken, PADDLE_MODEL_FILES, PaddleOcrOnnx};

#[cfg(paddle_bundle)]
const BUNDLE: Option<&[u8]> = Some(include_bytes!(env!("PADDLE_BUNDLE_PATH")));
#[cfg(not(paddle_bundle))]
const BUNDLE: Option<&[u8]> = None;
pub const PADDLE_BUNDLED: bool = BUNDLE.is_some();

const MODEL_ROOT: &str = "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0";
const ORT_URL: &str = "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/1.24.4/microsoft.ml.onnxruntime.directml.1.24.4.nupkg";
const DLL: &str = "onnxruntime.dll";

/// Progress is structured so the UI can format it in its current language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaddleInstallProgress {
    Verifying {
        name: &'static str,
        index: usize,
        total: usize,
    },
    Downloading {
        name: &'static str,
        percent: u64,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum PaddleInstallError {
    #[error("内置安装仅支持 Windows x64")]
    Unsupported,
    #[error("未指定安装目录")]
    MissingDirectory,
    #[error("已取消安装")]
    Cancelled,
    #[error("{0} 校验失败")]
    Verification(&'static str),
    #[error("无法解压 {0}，{1}")]
    Extraction(&'static str, zip::result::ZipError),
    #[error("下载 {0} 失败，{1}")]
    Download(&'static str, reqwest::Error),
    #[error("{0} 下载大小异常")]
    UnexpectedSize(&'static str),
    #[error("无法创建 {0}，{1}")]
    CreateDirectory(PathBuf, std::io::Error),
    #[error("{0}，已保留原文件，请更换目录或移走该文件")]
    ExistingFile(Box<Self>),
    #[error("无法保存 {0}，{1}")]
    Save(PathBuf, std::io::Error),
    #[error("无法加载 ONNX Runtime，{0}")]
    Runtime(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

struct Asset {
    name: &'static str,
    size: u64,
    sha256: &'static str,
}

// A bare development build can install the same ORT from NuGet. Use a
// versioned name so RC1's CPU-only DLL is never overwritten or loaded first.
const RUNTIME: Asset = Asset {
    name: "onnxruntime-directml-1.24.4.dll",
    size: 17_328_152,
    sha256: "e7eedec6a6f26dc39dc948276a75ef6d2bee3fff944d874ceed0bbd3b97bff40",
};
const ORT_PACKAGE: Asset = Asset {
    name: "Microsoft.ML.OnnxRuntime.DirectML",
    size: 12_458_649,
    sha256: "57e9f11b73437bef7a309496135d4c1f96b1a8e9ddba60013fa27bfc1d788681",
};
const ASSETS: [Asset; 4] = [
    Asset {
        name: PADDLE_MODEL_FILES[0],
        size: 4826518,
        sha256: "1eb7b4f7ab657ebd1c66d5f79bca7497f29768a2e3c15e52daecbba1a8e4a039",
    },
    Asset {
        name: PADDLE_MODEL_FILES[1],
        size: 16562373,
        sha256: "243a0f06d826761323e9045e9b113ab2c191c3aa50565585e628300b8eda0224",
    },
    Asset {
        name: PADDLE_MODEL_FILES[2],
        size: 74012,
        sha256: "d1979e9f794c464c0d2e0b70a7fe14dd978e9dc644c0e71f14158cdf8342af1b",
    },
    RUNTIME,
];

impl Asset {
    fn verify(&self, bytes: &[u8]) -> Result<(), PaddleInstallError> {
        let digest = Sha256::digest(bytes);
        let actual = digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if bytes.len() as u64 != self.size || actual != self.sha256 {
            return Err(PaddleInstallError::Verification(self.name));
        }
        Ok(())
    }

    fn verify_file(&self, path: &Path) -> Result<(), PaddleInstallError> {
        let file = fs::File::open(path)?;
        self.verify(&read_limited(file, self.size)?)
    }
}

fn read_limited(reader: impl Read, size: u64) -> Result<Vec<u8>, PaddleInstallError> {
    let mut bytes = Vec::with_capacity(size as usize);
    reader.take(size + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn external_runtime() -> Option<PathBuf> {
    env::var_os("ORT_DYLIB_PATH")
        .map(PathBuf::from)
        .or_else(|| {
            let path = env::current_exe().ok()?.with_file_name(DLL);
            path.is_file().then_some(path)
        })
}

pub fn paddle_runtime_present(dir: &Path) -> bool {
    external_runtime()
        .unwrap_or_else(|| dir.join(RUNTIME.name))
        .is_file()
}

pub(crate) fn init_runtime(dir: &Path) -> Result<(), PaddleInstallError> {
    // Installation, preload and the first capture may race. Only a successful
    // initialization is permanent, so installing a missing DLL allows a retry.
    static READY: Mutex<bool> = Mutex::new(false);
    let mut ready = READY.lock().unwrap_or_else(|e| e.into_inner());
    if *ready {
        return Ok(());
    }
    let path = if let Some(custom) = external_runtime() {
        custom
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        // 模型目录可以由用户配置，只允许加载与内置版本完全一致的 DLL。
        let lib = fs::canonicalize(dir.join(RUNTIME.name))?;
        RUNTIME.verify_file(&lib)?;
        lib
    } else {
        format!(
            "{}onnxruntime{}",
            env::consts::DLL_PREFIX,
            env::consts::DLL_SUFFIX
        )
        .into()
    };
    ort::init_from(path).map_err(|e| PaddleInstallError::Runtime(e.to_string()))?;
    *ready = true;
    Ok(())
}

fn extract(zip: &[u8], entry: &'static str, size: u64) -> Result<Vec<u8>, PaddleInstallError> {
    let failed = |e| PaddleInstallError::Extraction(entry, e);
    let mut archive = ZipArchive::new(Cursor::new(zip)).map_err(failed)?;
    let file = archive.by_name(entry).map_err(failed)?;
    read_limited(file, size)
}

async fn fetch(
    asset: &Asset,
    report: &impl Fn(PaddleInstallProgress),
) -> Result<Vec<u8>, PaddleInstallError> {
    let (url, limit) = if asset.name == RUNTIME.name {
        // A damaged or partially copied offline distribution must not turn
        // an offline installation into a network request.
        if PADDLE_BUNDLED {
            return Err(PaddleInstallError::Runtime(DLL.into()));
        }
        (ORT_URL.to_owned(), ORT_PACKAGE.size)
    } else if let Some(bundle) = BUNDLE {
        return extract(bundle, asset.name, asset.size);
    } else {
        (format!("{MODEL_ROOT}/{}", asset.name), asset.size)
    };
    let failed = |e: reqwest::Error| PaddleInstallError::Download(asset.name, e.without_url());
    let mut response = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(45))
        .timeout(Duration::from_secs(480))
        .build()
        .map_err(failed)?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let mut bytes = Vec::with_capacity(limit as usize);
    let mut percent = 0;
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if (bytes.len() + chunk.len()) as u64 > limit {
            return Err(PaddleInstallError::UnexpectedSize(asset.name));
        }
        bytes.extend_from_slice(&chunk);
        let next = bytes.len() as u64 * 100 / limit;
        if next != percent {
            percent = next;
            report(PaddleInstallProgress::Downloading {
                name: asset.name,
                percent,
            });
        }
    }
    if asset.name == RUNTIME.name {
        ORT_PACKAGE.verify(&bytes)?;
        extract(
            &bytes,
            "runtimes/win-x64/native/onnxruntime.dll",
            asset.size,
        )
    } else {
        Ok(bytes)
    }
}

/// 在后台任务运行。所有资源验完再发布，取消和失败时自动清理临时文件。
pub async fn install_paddle(
    dir: &Path,
    cancel: CancellationToken,
    report: impl Fn(PaddleInstallProgress),
) -> Result<(), PaddleInstallError> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err(PaddleInstallError::Unsupported);
    }
    if cancel.is_cancelled() {
        return Err(PaddleInstallError::Cancelled);
    }
    if dir.as_os_str().is_empty() {
        return Err(PaddleInstallError::MissingDirectory);
    }
    let dir = PaddleOcrOnnx::resolve_model_dir(dir);
    fs::create_dir_all(&dir).map_err(|e| PaddleInstallError::CreateDirectory(dir.clone(), e))?;
    let mut staged = Vec::new();
    let assets = if external_runtime().is_some() {
        &ASSETS[..PADDLE_MODEL_FILES.len()]
    } else {
        &ASSETS[..]
    };
    for (index, asset) in assets.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(PaddleInstallError::Cancelled);
        }
        let path = dir.join(asset.name);
        report(PaddleInstallProgress::Verifying {
            name: asset.name,
            index: index + 1,
            total: assets.len(),
        });
        if path.try_exists()? {
            asset
                .verify_file(&path)
                .map_err(|e| PaddleInstallError::ExistingFile(Box::new(e)))?;
            continue;
        }
        let data = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(PaddleInstallError::Cancelled),
            result = fetch(asset, &report) => result?,
        };
        asset.verify(&data)?;
        let mut tmp = NamedTempFile::new_in(&dir)?;
        tmp.write_all(&data)?;
        tmp.as_file().sync_all()?;
        staged.push((tmp, path));
    }
    if cancel.is_cancelled() {
        return Err(PaddleInstallError::Cancelled);
    }
    for (tmp, path) in staged {
        tmp.persist_noclobber(&path)
            .map_err(|e| PaddleInstallError::Save(path, e.error))?;
    }
    init_runtime(&dir)
}
