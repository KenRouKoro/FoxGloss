#[cfg(all(windows, target_env = "msvc"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use image::{
        ExtendedColorType,
        codecs::ico::{IcoEncoder, IcoFrame},
    };
    use resvg::{tiny_skia, usvg};
    use std::{env, fs, path::PathBuf};

    let target = env::var("TARGET")?;
    if !target.ends_with("windows-msvc") {
        return Ok(());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let logo = "../../../FoxUI-nsh/assets/FoxDenLab.svg";
    let theme = "../../../FoxUI-nsh/theme.json";
    println!("cargo:rerun-if-changed={logo}");
    println!("cargo:rerun-if-changed={theme}");

    // Explorer uses a static icon. Give it a contrasting FoxUI surface on any desktop.
    let tokens: serde_json::Value = serde_json::from_slice(&fs::read(theme)?)?;
    let colors = &tokens["cssVars"]["light"];
    let ink = colors["brand-cloud"]
        .as_str()
        .ok_or("missing brand-cloud")?;
    let bg = colors["brand-stratos"]
        .as_str()
        .ok_or("missing brand-stratos")?;
    let [_, r, g, b] = u32::from_str_radix(bg.trim_start_matches('#'), 16)?.to_be_bytes();
    let svg = fs::read_to_string(logo)?.replace("currentColor", ink);
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())?;
    let mut frames = Vec::new();
    for side in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
        let mut pixels = tiny_skia::Pixmap::new(side, side).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        let scale = side as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        frames.push(IcoFrame::as_png(
            pixels.data(),
            side,
            side,
            ExtendedColorType::Rgba8,
        )?);
    }
    IcoEncoder::new(fs::File::create(out.join("foxgloss.ico"))?).encode_images(&frames)?;

    let version = env!("CARGO_PKG_VERSION");
    let major = env!("CARGO_PKG_VERSION_MAJOR");
    let minor = env!("CARGO_PKG_VERSION_MINOR");
    let patch = env!("CARGO_PKG_VERSION_PATCH");
    fs::write(
        out.join("foxgloss.rc"),
        format!(
            r#"1 ICON "foxgloss.ico"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "FoxDenLab"
            VALUE "FileDescription", "FoxGloss"
            VALUE "FileVersion", "{version}"
            VALUE "OriginalFilename", "FoxGloss.exe"
            VALUE "ProductName", "FoxGloss"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
        ),
    )?;
    let status = find_msvc_tools::find(&target, "rc.exe")
        .ok_or("Windows SDK resource compiler (rc.exe) not found")?
        .current_dir(&out)
        .args(["/nologo", "foxgloss.rc"])
        .status()?;
    if !status.success() {
        return Err(format!("rc.exe failed with {status}").into());
    }
    println!(
        "cargo:rustc-link-arg-bin=foxgloss-app={}",
        out.join("foxgloss.res").display()
    );
    Ok(())
}

#[cfg(not(all(windows, target_env = "msvc")))]
fn main() {}
