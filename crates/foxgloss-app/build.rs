use std::{
    env,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct VersionInfo {
    value: String,
    display: String,
    major: u16,
    minor: u16,
    patch: u16,
}

fn parse_u16_strict(part: &str) -> Result<u16, String> {
    if part.is_empty()
        || !part.bytes().all(|b| b.is_ascii_digit())
        || (part.len() > 1 && part.starts_with('0'))
    {
        return Err(format!("invalid numeric version component: {part:?}"));
    }
    part.parse::<u16>()
        .map_err(|_| format!("version component out of range: {part:?}"))
}

fn parse_release_version(input: &str) -> Result<(u16, u16, u16), String> {
    let (core, pre) = match input.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (input, None),
    };
    let mut parts = core.split('.');
    let major = parse_u16_strict(parts.next().unwrap_or_default())?;
    let minor = parse_u16_strict(parts.next().unwrap_or_default())?;
    let patch = parse_u16_strict(parts.next().unwrap_or_default())?;
    if parts.next().is_some() {
        return Err(format!("expected MAJOR.MINOR.PATCH, got {input:?}"));
    }
    if let Some(pre) = pre {
        let Some((stage, num)) = pre.split_once('.') else {
            return Err(format!("invalid prerelease suffix in {input:?}"));
        };
        if !matches!(stage, "alpha" | "beta" | "rc")
            || num.is_empty()
            || !num.bytes().all(|b| b.is_ascii_digit())
            || num.starts_with('0')
            || num.parse::<u64>().is_err()
        {
            return Err(format!(
                "prerelease suffix must be -alpha.N, -beta.N, or -rc.N (N >= 1), got {input:?}"
            ));
        }
    }
    Ok((major, minor, patch))
}

fn utc_yyyymmdd() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}")
}

fn git_output(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn watch_git_head() {
    if let Some(head) = git_output(&["rev-parse", "--git-path", "HEAD"])
        && PathBuf::from(&head).exists()
    {
        println!("cargo:rerun-if-changed={head}");
    }
    if let Some(symref) = git_output(&["symbolic-ref", "-q", "HEAD"])
        && let Some(ref_path) = git_output(&["rev-parse", "--git-path", &symref])
        && PathBuf::from(&ref_path).exists()
    {
        println!("cargo:rerun-if-changed={ref_path}");
    }
}

fn resolve_version() -> Result<VersionInfo, Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-env-changed=FOXGLOSS_VERSION");
    if let Ok(raw) = env::var("FOXGLOSS_VERSION") {
        let value = raw.trim().to_owned();
        if !value.is_empty() {
            let (major, minor, patch) = parse_release_version(&value)?;
            return Ok(VersionInfo {
                display: format!("v{value}"),
                value,
                major,
                minor,
                patch,
            });
        }
    }
    watch_git_head();
    let hash = git_output(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "nogit".into());
    let value = format!("{}-{hash}", utc_yyyymmdd());
    let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u16>()?;
    let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u16>()?;
    let patch = env!("CARGO_PKG_VERSION_PATCH").parse::<u16>()?;
    Ok(VersionInfo {
        display: value.clone(),
        value,
        major,
        minor,
        patch,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let version = resolve_version()?;
    println!("cargo:rustc-env=FOXGLOSS_VERSION={}", version.value);
    println!(
        "cargo:rustc-env=FOXGLOSS_DISPLAY_VERSION={}",
        version.display
    );

    #[cfg(all(windows, target_env = "msvc"))]
    embed_windows_resources(&version)?;

    Ok(())
}

#[cfg(all(windows, target_env = "msvc"))]
fn embed_windows_resources(version: &VersionInfo) -> Result<(), Box<dyn std::error::Error>> {
    use image::{
        ExtendedColorType,
        codecs::ico::{IcoEncoder, IcoFrame},
    };
    use resvg::{tiny_skia, usvg};
    use std::fs;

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

    let VersionInfo {
        value,
        major,
        minor,
        patch,
        ..
    } = version;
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
            VALUE "FileVersion", "{value}"
            VALUE "OriginalFilename", "FoxGloss.exe"
            VALUE "ProductName", "FoxGloss"
            VALUE "ProductVersion", "{value}"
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
