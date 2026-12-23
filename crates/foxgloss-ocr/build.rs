fn main() {
    println!("cargo:rustc-check-cfg=cfg(paddle_bundle)");
    println!("cargo:rerun-if-env-changed=FOXGLOSS_PADDLE_BUNDLE");
    if let Some(path) = std::env::var_os("FOXGLOSS_PADDLE_BUNDLE") {
        let path = std::path::Path::new(&path)
            .canonicalize()
            .expect("PP-OCRv5 离线包不存在");
        println!("cargo:rerun-if-changed={}", path.display());
        println!("cargo:rustc-env=PADDLE_BUNDLE_PATH={}", path.display());
        println!("cargo:rustc-cfg=paddle_bundle");
    }
}
