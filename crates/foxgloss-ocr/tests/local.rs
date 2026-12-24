use foxgloss_ocr::*;

#[tokio::test]
async fn paddle_reports_missing_and_empty_files() {
    let tmp = tempfile::tempdir().unwrap();
    let provider = PaddleOcrOnnx::new("local", tmp.path(), false, Some(1));
    let status = provider.model_status().unwrap();
    assert!(!status.models_ready());
    assert_eq!(status.missing_files, PADDLE_MODEL_FILES);
    for file in &PADDLE_MODEL_FILES[..2] {
        std::fs::write(tmp.path().join(file), [1]).unwrap();
    }
    let dict = tmp.path().join(PADDLE_MODEL_FILES[2]);
    std::fs::File::create(&dict).unwrap();
    assert_eq!(
        provider.model_status().unwrap().missing_files,
        [PADDLE_MODEL_FILES[2]]
    );
    assert!(matches!(
        provider.is_available(),
        Err(OcrUnavailableReason::MissingModel(_))
    ));
    assert!(matches!(
        provider.preload(),
        Err(OcrError::Unavailable(OcrUnavailableReason::MissingModel(_)))
    ));
    let region = CaptureRegion {
        image_rgba: vec![255; 4],
        width: 1,
        height: 1,
        screen_origin_px: (0, 0),
        scale_factor: 1.,
    };
    assert!(matches!(
        provider
            .recognize(&region, &OcrOptions::default(), CancellationToken::new())
            .await,
        Err(OcrError::Unavailable(OcrUnavailableReason::MissingModel(_)))
    ));
    std::fs::write(&dict, "A").unwrap();
    assert!(provider.model_status().unwrap().models_ready());
    #[cfg(not(feature = "paddle-onnx"))]
    assert!(
        matches!(provider.is_available(), Err(OcrUnavailableReason::MissingRuntime(message)) if message.contains("paddle-onnx"))
    );
}

#[cfg(not(windows))]
#[test]
fn windows_sources_require_windows() {
    assert_eq!(
        WindowsMediaOcr::new("win", None).is_available(),
        Err(OcrUnavailableReason::UnsupportedPlatform)
    );
    assert_eq!(
        WindowsOneOcrProbe::new("probe").probe(),
        Err(OcrUnavailableReason::UnsupportedPlatform)
    );
    assert!(available_recognizer_languages().is_empty());
}

#[test]
fn invalid_paddle_limits_are_confined_to_the_bad_profile() {
    use foxgloss_core::{config::AppConfig, ocr::OcrProviderConfig, secrets::MemorySecretStore};
    let mut config = AppConfig::default();
    let source = &mut config.ocr.profiles[1];
    let OcrProviderConfig::PaddleOcrOnnx { performance, .. } = &mut source.provider else {
        panic!("missing Paddle profile");
    };
    performance.region_batch_size = Some(0);
    let registry =
        OcrRegistry::from_config(&config, std::sync::Arc::new(MemorySecretStore::default()))
            .unwrap();
    assert!(matches!(
        registry.preload("paddle_ocr_onnx"),
        Err(OcrError::InvalidConfig(_))
    ));
    assert!(registry.preload("windows_media_ocr").is_ok());
}

#[cfg(all(windows, feature = "paddle-onnx"))]
#[tokio::test]
async fn registry_releases_idle_paddle_sessions_and_recognizes_again() {
    use foxgloss_core::{config::AppConfig, ocr::OcrProviderConfig, secrets::MemorySecretStore};
    let Some(dir) = std::env::var_os("FOXGLOSS_PADDLE_MODEL_DIR") else {
        return;
    };
    let mut config = AppConfig::default();
    let OcrProviderConfig::PaddleOcrOnnx {
        model_dir,
        performance,
        ..
    } = &mut config.ocr.profiles[1].provider
    else {
        panic!("missing Paddle profile")
    };
    *model_dir = dir.to_string_lossy().into_owned();
    performance.idle_timeout_secs = 1;
    performance.threads = Some(2);
    performance.region_batch_size = Some(1);
    let registry =
        OcrRegistry::from_config(&config, std::sync::Arc::new(MemorySecretStore::default()))
            .unwrap();
    let id = "paddle_ocr_onnx";
    let mut loaded = registry.model_loaded(id).unwrap();
    assert!(!*loaded.borrow());
    registry.preload(id).unwrap();
    assert!(*loaded.borrow_and_update());
    let image = printed_text("arial.ttf", "Hello World 123");
    let opts = OcrOptions::default();
    let read = || registry.recognize_with(id, &image, &opts, CancellationToken::new());
    let first = read().await.unwrap();
    assert!(first.full_text.contains("Hello"));
    tokio::time::timeout(std::time::Duration::from_secs(10), loaded.wait_for(|v| !*v))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read().await.unwrap().full_text, first.full_text);
    assert!(*loaded.borrow());
}

#[cfg(windows)]
#[test]
fn probes_the_registered_snipping_tool() {
    let probe = WindowsOneOcrProbe::new("snip");
    match probe.probe() {
        Ok(dir) => {
            println!("截图工具目录 {}", dir.display());
            assert!(dir.join("oneocr.dll").is_file());
            assert!(dir.join("oneocr.onemodel").is_file());
        }
        Err(reason) => println!("截图工具探测结果 {reason}"),
    }
    assert!(probe.is_available().is_err());
}

#[cfg(windows)]
fn printed_text(font_name: &str, text: &str) -> CaptureRegion {
    use ab_glyph::{Font, FontArc, ScaleFont, point};
    let font_path = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
        .join("Fonts")
        .join(font_name);
    let font = FontArc::try_from_vec(std::fs::read(font_path).unwrap()).unwrap();
    let scaled = font.as_scaled(64.0);
    let (width, height) = (480, 112);
    let mut pixels = vec![255; width * height * 4];
    let mut x = 25.;
    for ch in text.chars() {
        let mut glyph = scaled.scaled_glyph(ch);
        glyph.position = point(x, 76.);
        x += scaled.h_advance(glyph.id);
        if let Some(outline) = scaled.outline_glyph(glyph) {
            let min = outline.px_bounds().min;
            outline.draw(|i, j, coverage| {
                let index =
                    ((j as usize + min.y as usize) * width + i as usize + min.x as usize) * 4;
                pixels[index..index + 3].fill(((1. - coverage) * 255.) as u8);
            });
        }
    }
    CaptureRegion {
        image_rgba: pixels,
        width: width as u32,
        height: height as u32,
        screen_origin_px: (-500, 200),
        scale_factor: 1.5,
    }
}

#[cfg(windows)]
#[tokio::test]
async fn media_reads_printed_text_and_word_rectangles() {
    let languages = try_available_recognizer_languages().unwrap();
    println!("已安装的 OCR 语言 {languages:?}");
    assert_eq!(languages, available_recognizer_languages());
    let Some(lang) = languages
        .iter()
        .find(|l| l.language_tag.starts_with("en"))
        .or_else(|| languages.first())
    else {
        println!("本机未安装 OCR 语言包，跳过图片识别");
        return;
    };
    let provider = WindowsMediaOcr::new("win", Some(lang.language_tag.clone()));
    provider.is_available().unwrap();
    let (doc, words) = provider
        .recognize_with_words(
            &printed_text("arial.ttf", "Hello World 123"),
            &OcrOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    println!(
        "Windows OCR 识别到 {}，共 {} 个词框",
        doc.full_text,
        words.len()
    );
    assert!(doc.full_text.replace(' ', "").contains("123"));
    if lang.language_tag.starts_with("en") {
        assert!(doc.full_text.contains("Hello"));
    }
    assert!(!words.is_empty());
    for word in &words {
        let row = &doc.lines[word.line_id as usize];
        let b = row.bbox.unwrap();
        assert!(word.bbox.x >= b.x && word.bbox.x + word.bbox.width <= b.x + b.width);
        assert!(word.bbox.y >= b.y && word.bbox.y + word.bbox.height <= b.y + b.height);
        assert!(b.width > 0. && b.height > 0. && b.x >= 0. && b.x + b.width <= 480.);
        assert_eq!(row.detected_lang.as_ref(), Some(&lang.language_tag));
    }
    assert_eq!(doc.blocks[0].bbox, doc.lines[0].bbox);
}

#[cfg(windows)]
#[tokio::test]
async fn registry_uses_the_requested_language_for_this_image() {
    use foxgloss_core::{config::AppConfig, ocr::OcrProviderConfig, secrets::MemorySecretStore};
    let Some(chinese) = try_available_recognizer_languages()
        .unwrap()
        .into_iter()
        .find(|l| l.language_tag.starts_with("zh-Hans"))
    else {
        println!("本机未安装简体中文 OCR 包");
        return;
    };
    let mut config = AppConfig::default();
    config.ocr.profiles[0].provider = OcrProviderConfig::WindowsMediaOcr {
        language_tag: Some("und-Zzzz".into()),
    };
    let registry =
        OcrRegistry::from_config(&config, std::sync::Arc::new(MemorySecretStore::default()))
            .unwrap();
    let opts = OcrOptions {
        language_tag: Some(chinese.language_tag),
        include_bboxes: false,
    };
    let doc = registry
        .recognize_with(
            &config.ocr.default_profile_id,
            &printed_text("msyh.ttc", "文字识别 123"),
            &opts,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    println!("简体中文 OCR 识别到 {}", doc.full_text);
    assert!(doc.full_text.replace(' ', "").contains("文字识别"));
    assert!(doc.lines.iter().all(|l| l.bbox.is_none()));
}

#[cfg(all(windows, feature = "paddle-onnx"))]
#[tokio::test]
async fn paddle_reads_printed_text_when_models_are_installed() {
    let Some(dir) = std::env::var_os("FOXGLOSS_PADDLE_MODEL_DIR") else {
        println!("未设置 FOXGLOSS_PADDLE_MODEL_DIR，跳过模型推理");
        return;
    };
    let provider = PaddleOcrOnnx::new("paddle", dir, false, Some(2));
    provider.is_available().unwrap();
    let doc = provider
        .recognize(
            &printed_text("arial.ttf", "Hello World 123"),
            &OcrOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    println!("PaddleOCR 识别到 {}", doc.full_text);
    assert!(doc.full_text.contains("Hello"));
    assert!(doc.lines[0].bbox.unwrap().quad.is_some());
    assert!(doc.lines[0].confidence.is_some());
}

#[cfg(all(windows, feature = "paddle-onnx"))]
#[tokio::test]
#[ignore = "requires FOXGLOSS_PADDLE_MODEL_DIR and DirectML-capable hardware"]
async fn directml_preloads_and_recognizes_text_alongside_cpu() {
    let dir = std::env::var_os("FOXGLOSS_PADDLE_MODEL_DIR").unwrap();
    for gpu in [false, true] {
        let provider = PaddleOcrOnnx::new("paddle", &dir, gpu, Some(2));
        provider.preload().unwrap();
        let doc = provider
            .recognize(
                &printed_text("arial.ttf", "Hello World 123"),
                &OcrOptions::default(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        println!("DirectML={gpu} {}", doc.full_text);
        assert!(doc.full_text.contains("Hello"));
    }
}

#[cfg(all(windows, feature = "paddle-onnx"))]
#[test]
#[ignore = "run separately with ORT_DYLIB_PATH pointing at a CPU-only runtime"]
fn directml_reports_incompatible_custom_runtime() {
    let dir = std::env::var_os("FOXGLOSS_PADDLE_MODEL_DIR").unwrap();
    let provider = PaddleOcrOnnx::new("paddle", dir, true, Some(2));
    assert!(matches!(
        provider.preload(),
        Err(OcrError::Unavailable(
            OcrUnavailableReason::DirectMlUnsupported
        ))
    ));
}

#[cfg(all(windows, feature = "paddle-onnx"))]
#[tokio::test]
async fn paddle_retries_after_install_and_reuses_the_preloaded_sessions() {
    let Some(dir) = std::env::var_os("FOXGLOSS_PADDLE_MODEL_DIR").map(std::path::PathBuf::from)
    else {
        return;
    };
    let local = tempfile::tempdir().unwrap();
    let provider = PaddleOcrOnnx::new("paddle", local.path(), false, Some(2));
    assert!(matches!(
        provider.preload(),
        Err(OcrError::Unavailable(OcrUnavailableReason::MissingModel(_)))
    ));
    // Load the process-wide DLL from its stable path, outside the temporary folder.
    PaddleOcrOnnx::new("runtime", &dir, false, Some(2))
        .is_available()
        .unwrap();
    for name in PADDLE_MODEL_FILES {
        std::fs::copy(dir.join(name), local.path().join(name)).unwrap();
    }
    let worker = provider.clone();
    let preload = tokio::task::spawn_blocking(move || worker.preload());
    let second = provider.clone();
    tokio::task::spawn_blocking(move || second.preload())
        .await
        .unwrap()
        .unwrap();
    preload.await.unwrap().unwrap();
    // Only the temporary copies are removed. A fresh read from disk would fail.
    for name in PADDLE_MODEL_FILES {
        std::fs::remove_file(local.path().join(name)).unwrap();
    }
    provider.is_available().unwrap();
    let doc = provider
        .recognize(
            &printed_text("arial.ttf", "Hello World 123"),
            &OcrOptions::default(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(doc.full_text.contains("Hello"));
}

#[cfg(all(windows, feature = "paddle-onnx"))]
#[tokio::test]
#[ignore = "requires FOXGLOSS_PADDLE_MODEL_DIR, run in release mode with --nocapture"]
async fn paddle_preload_latency() {
    let dir = std::env::var_os("FOXGLOSS_PADDLE_MODEL_DIR").expect("provide PP-OCRv5 model files");
    let directml = std::env::var_os("FOXGLOSS_TEST_DIRECTML").is_some();
    let region = printed_text("arial.ttf", "Hello World 123");
    let mut reference = None;
    for preload in [false, true, true, false, false, true] {
        let provider = PaddleOcrOnnx::new("paddle", &dir, directml, Some(2));
        let start = std::time::Instant::now();
        if preload {
            let worker = provider.clone();
            tokio::task::spawn_blocking(move || worker.preload())
                .await
                .unwrap()
                .unwrap();
        }
        let load = start.elapsed();
        let mut samples = Vec::new();
        for _ in 0..6 {
            let start = std::time::Instant::now();
            provider.is_available().unwrap();
            let doc = provider
                .recognize(&region, &OcrOptions::default(), CancellationToken::new())
                .await
                .unwrap();
            samples.push(start.elapsed().as_millis());
            assert!(doc.full_text.contains("Hello"));
            assert_eq!(
                reference.get_or_insert_with(|| doc.full_text.clone()),
                &doc.full_text
            );
        }
        println!(
            "DirectML={directml} preload={preload} load={load:.1?} recognition(ms)={samples:?}"
        );
    }
}

#[cfg(all(windows, feature = "paddle-onnx"))]
#[tokio::test]
async fn bundled_paddle_install_extracts_verified_assets() {
    if !PADDLE_BUNDLED {
        println!("当前构建未嵌入 PP-OCRv5 安装包，跳过");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let old_runtime = dir.path().join("onnxruntime.dll");
    std::fs::write(&old_runtime, b"old runtime").unwrap();
    install_paddle(dir.path(), CancellationToken::new(), |_| {})
        .await
        .unwrap();
    for file in PADDLE_MODEL_FILES {
        assert!(dir.path().join(file).is_file(), "{file}");
    }
    assert_eq!(std::fs::read(old_runtime).unwrap(), b"old runtime");
    assert!(paddle_runtime_present(dir.path()));
}
