//! Only public metadata is fetched in the background. Downloads are explicit
//! browser actions, so the browser and Windows keep their usual safety checks.
use super::*;
use crate::services::ReleaseSource;
use foxgloss_llm::CancellationToken;
use semver::Version;
use serde::Deserialize;
use std::time::Duration;

const RELEASES: &str = "https://github.com/KenRouKoro/FoxGloss/releases";
const API: &str = "https://api.github.com/repos/KenRouKoro/FoxGloss/releases?per_page=100";
const ATOM: &str = "https://github.com/KenRouKoro/FoxGloss/releases.atom";
const MAX_BYTES: usize = 8 * 1024 * 1024;
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) struct GitHub;

impl GitHub {
    fn client() -> Result<reqwest::Client, String> {
        reqwest::Client::builder()
            .user_agent(concat!("FoxGloss/", env!("FOXGLOSS_VERSION")))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())
    }

    async fn fetch(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
        let failed = |e: reqwest::Error| e.without_url().to_string();
        let mut response = client.get(url).send().await.map_err(failed)?;
        if !response.status().is_success() {
            return Err(response.status().to_string());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err("release list too large".into());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

#[async_trait::async_trait]
impl ReleaseSource for GitHub {
    async fn releases(&self) -> Result<Vec<u8>, String> {
        let client = Self::client()?;
        match Self::fetch(&client, API).await {
            Ok(body) => Ok(body),
            Err(e) => {
                // GitHub's unauthenticated REST quota is shared by everyone
                // behind the same public IP. The public feed includes RCs too.
                log::info!("GitHub API unavailable ({e}), trying release feed");
                Self::fetch(&client, ATOM).await
            }
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn parse_releases(body: &[u8]) -> Result<Vec<Release>, String> {
    if !body.trim_ascii_start().starts_with(b"<") {
        return serde_json::from_slice(body).map_err(|e| e.to_string());
    }
    let document = roxmltree::Document::parse_with_options(
        std::str::from_utf8(body).map_err(|e| e.to_string())?,
        roxmltree::ParsingOptions {
            nodes_limit: 10_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let feed = document.root_element();
    let ns = "http://www.w3.org/2005/Atom";
    if !feed.has_tag_name((ns, "feed")) {
        return Err("unexpected release feed".into());
    }
    let mut releases = Vec::new();
    for entry in feed
        .children()
        .filter(|node| node.has_tag_name((ns, "entry")))
    {
        let tag = entry
            .children()
            .filter(|node| {
                node.has_tag_name((ns, "link")) && node.attribute("rel") == Some("alternate")
            })
            .find_map(|node| {
                node.attribute("href")?
                    .strip_prefix(RELEASES)?
                    .strip_prefix("/tag/")
            })
            .ok_or("missing official release link")?;
        releases.push(Release {
            tag_name: tag.to_owned(),
            prerelease: tag.contains('-'),
            draft: false,
            // Atom has no asset list. Offer the verified release page only.
            assets: Vec::new(),
        });
    }
    Ok(releases)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Update {
    pub version: Version,
    pub page: String,
    pub download: Option<String>,
}

#[derive(Clone, Copy)]
enum Package {
    Zip,
    Msi,
    Nsis,
}

impl Package {
    fn suffix(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::Msi => ".msi",
            Self::Nsis => "-setup.exe",
        }
    }

    #[cfg(not(windows))]
    fn installed() -> Self {
        Self::Zip
    }

    #[cfg(windows)]
    fn installed() -> Self {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
        use windows_sys::{Win32::System::Registry::*, core::w};

        // A portable copy can coexist with an installation. Match the actual
        // executable path, not just the presence of an uninstall entry.
        let Ok(exe) = std::env::current_exe().and_then(std::fs::canonicalize) else {
            return Self::Zip;
        };
        for (key, name, kind) in [
            (
                w!("Software\\FoxDenLab\\FoxGloss"),
                w!("MsiInstallLocation"),
                Self::Msi,
            ),
            (
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\FoxGloss"),
                w!("InstallLocation"),
                Self::Nsis,
            ),
        ] {
            let mut value = vec![0u16; 32768];
            let mut bytes = (value.len() * 2) as u32;
            // SAFETY: both names are NUL-terminated literals. The buffer size
            // is in bytes and RegGetValueW enforces a terminated REG_SZ.
            let result = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key,
                    name,
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    value.as_mut_ptr().cast(),
                    &mut bytes,
                )
            };
            if result == 0 && bytes > 2 {
                let path = PathBuf::from(OsString::from_wide(&value[..bytes as usize / 2 - 1]));
                if path.is_absolute()
                    && path
                        .join("FoxGloss.exe")
                        .canonicalize()
                        .is_ok_and(|p| p == exe)
                {
                    return kind;
                }
            }
        }
        Self::Zip
    }
}

fn select_update(
    body: &[u8],
    current: &Version,
    package: Package,
    offline: bool,
) -> Result<Option<Update>, String> {
    let releases = parse_releases(body)?;
    Ok(releases
        .into_iter()
        .filter_map(|release| {
            let tag = &release.tag_name;
            let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
            if release.draft
                || !version.build.is_empty()
                || !version.cmp_precedence(current).is_gt()
            {
                return None;
            }
            if current.pre.is_empty() && (release.prerelease || !version.pre.is_empty()) {
                return None;
            }
            // RC users can graduate to stable, but never jump back to an alpha or beta.
            if current.pre.starts_with("rc.")
                && !version.pre.is_empty()
                && !version.pre.starts_with("rc.")
            {
                return None;
            }
            let edition = if offline { "-offline" } else { "" };
            let name = format!(
                "FoxGloss-{version}-windows-x64{edition}{}",
                package.suffix()
            );
            // Never open API-supplied URLs. Both path components are constrained
            // by SemVer and our own packaging convention.
            let download = release
                .assets
                .iter()
                .any(|a| a.name == name)
                .then(|| format!("{RELEASES}/download/{tag}/{name}"));
            Some(Update {
                version,
                page: format!("{RELEASES}/tag/{tag}"),
                download,
            })
        })
        .max_by(|a, b| a.version.cmp_precedence(&b.version)))
}

async fn check(source: &dyn ReleaseSource) -> Result<Option<Update>, String> {
    let body = source.releases().await?;
    let current = Version::parse(env!("FOXGLOSS_VERSION"))
        .or_else(|_| Version::parse(env!("CARGO_PKG_VERSION")))
        .expect("valid base Cargo version");
    select_update(
        &body,
        &current,
        Package::installed(),
        foxgloss_ocr::PADDLE_BUNDLED,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Idle,
    Checking,
    Checked,
    Failed,
}

#[derive(Clone, Copy)]
pub(crate) struct Updates {
    pub status: Signal<Status>,
    pub available: Signal<Option<Update>>,
    pending: Stored<Option<(bool, CancellationToken)>>,
}

impl Updates {
    pub fn new() -> Self {
        let pending = stored(None::<(bool, CancellationToken)>);
        cleanup(move || {
            pending.try_with(|task| {
                if let Some((_, token)) = task {
                    token.cancel()
                }
            });
        });
        Self {
            status: signal(Status::Idle),
            available: signal(None),
            pending,
        }
    }
}

impl AppStore {
    pub(crate) fn show_updates(self) {
        self.settings_tab.set(ui::ABOUT_TAB);
        self.settings();
    }

    pub(crate) fn watch_updates(self) {
        let enabled = computed(move || self.config.with(|c| c.auto_check_updates));
        effect(move || {
            if enabled.get() {
                self.check_updates(true);
                // This task is scoped to the effect, so disabling checks also
                // removes its timer. Other settings edits do not restart it.
                spawn(async move {
                    loop {
                        timer(CHECK_INTERVAL).await;
                        self.check_updates(true);
                    }
                });
            } else if let Some((true, token)) = self.updates.pending.get() {
                token.cancel();
                self.updates.pending.replace(None);
                self.updates.status.set(Status::Idle);
            }
        });
    }

    pub(crate) fn check_updates(self, automatic: bool) {
        let updates = self.updates;
        if updates.status.get_untracked() == Status::Checking
            || automatic && !self.config.with_untracked(|c| c.auto_check_updates)
        {
            return;
        }
        let cancel = CancellationToken::new();
        updates.pending.replace(Some((automatic, cancel.clone())));
        updates.status.set(Status::Checking);
        let source = self.services.with(|s| s.releases.clone());
        let worker = cancel.clone();
        let job = self.runtime().spawn(async move {
            tokio::select! {
                biased;
                _ = worker.cancelled() => Ok(None),
                result = check(source.as_ref()) => result,
            }
        });
        self.owner.run(move || {
            spawn(async move {
                let result = job.await.unwrap_or_else(|e| Err(e.to_string()));
                if cancel.is_cancelled() {
                    return;
                }
                updates.pending.replace(None);
                match result {
                    Ok(update) => {
                        updates.available.set(update);
                        updates.status.set(Status::Checked);
                    }
                    Err(e) => {
                        log::warn!("Update check failed: {e}");
                        updates.status.set(Status::Failed);
                    }
                }
            })
        });
    }

    pub(crate) fn open_update(self, download: bool) {
        if let Some(update) = self.updates.available.get_untracked() {
            let url = if download {
                update.download.unwrap_or(update.page)
            } else {
                update.page
            };
            let result = open_url(url.clone());
            self.owner.run(move || {
                spawn(async move {
                    if !result.await {
                        self.notice
                            .set(self.message("无法打开浏览器，请访问 {}", &[&url]));
                    }
                })
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn releases(tags: &[&str]) -> Vec<u8> {
        serde_json::to_vec(&tags.iter().map(|tag| json!({
            "tag_name": tag, "draft": false, "prerelease": tag.contains('-'), "assets": []
        })).collect::<Vec<_>>()).unwrap()
    }

    fn latest(current: &str, tags: &[&str]) -> Option<String> {
        select_update(
            &releases(tags),
            &Version::parse(current).unwrap(),
            Package::Zip,
            false,
        )
        .unwrap()
        .map(|u| u.version.to_string())
    }

    #[test]
    fn update_channels_follow_semver_not_api_order() {
        assert_eq!(
            latest("0.1.0-rc.1", &["v0.1.0-rc.2"]),
            Some("0.1.0-rc.2".into())
        );
        assert_eq!(
            latest(
                "0.1.0-rc.2",
                &["v0.1.0-rc.10", "v0.1.0-rc.3", "v1.0.0-beta.1"]
            ),
            Some("0.1.0-rc.10".into())
        );
        assert_eq!(
            latest("0.1.0-rc.2", &["0.1.0", "v0.1.0-rc.8"]),
            Some("0.1.0".into())
        );
        assert_eq!(
            latest("0.1.0", &["v1.0.0-rc.1", "v0.1.1"]),
            Some("0.1.1".into())
        );
        assert_eq!(
            latest(
                "0.1.0",
                &["v0.1.0", "v0.0.9", "v0.2.0-rc.3", "v0.1.0+build"]
            ),
            None
        );
        assert_eq!(
            latest("0.1.0-rc.2", &["v0.1.0-rc.2", "v0.1.0-rc.1", "bad"]),
            None
        );
    }

    #[test]
    fn update_ignores_drafts_unsafe_tags_and_mislabeled_prereleases() {
        let body = br#"[
            {"tag_name":"v10.0.0","draft":true,"prerelease":false,"assets":[]},
            {"tag_name":"v11.0.0","draft":false,"prerelease":true,"assets":[]},
            {"tag_name":"v12.0.0-rc.1","draft":false,"prerelease":false,"assets":[]},
            {"tag_name":"v9.0.0/../../x","draft":false,"prerelease":false,"assets":[]}
        ]"#;
        let current = Version::new(0, 1, 0);
        assert_eq!(
            select_update(body, &current, Package::Msi, false).unwrap(),
            None
        );
        assert!(select_update(b"{}", &current, Package::Msi, false).is_err());
    }

    #[test]
    fn update_download_matches_installer_edition_and_official_origin() {
        let current = Version::new(0, 1, 0);
        for (kind, suffix) in [
            (Package::Msi, ".msi"),
            (Package::Nsis, "-setup.exe"),
            (Package::Zip, ".zip"),
        ] {
            for offline in [false, true] {
                let edition = if offline { "-offline" } else { "" };
                let name = format!("FoxGloss-1.0.0-windows-x64{edition}{suffix}");
                let body = serde_json::to_vec(&json!([{
                    "tag_name":"v1.0.0","draft":false,"prerelease":false,
                    "html_url":"https://example.invalid",
                    "assets":[{"name":name, "browser_download_url":"https://example.invalid"}]
                }]))
                .unwrap();
                let update = select_update(&body, &current, kind, offline)
                    .unwrap()
                    .unwrap();
                assert_eq!(update.page, format!("{RELEASES}/tag/v1.0.0"));
                assert_eq!(
                    update.download,
                    Some(format!("{RELEASES}/download/v1.0.0/{name}"))
                );
                assert!(
                    select_update(&body, &current, kind, !offline)
                        .unwrap()
                        .unwrap()
                        .download
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn public_feed_fallback_recognizes_only_official_release_links() {
        let feed = br#"<feed xmlns="http://www.w3.org/2005/Atom"><entry>
            <link rel="alternate" href="https://github.com/KenRouKoro/FoxGloss/releases/tag/v0.1.0-rc.3"/>
            <content>v9.9.9</content></entry></feed>"#;
        let current = Version::parse("0.1.0-rc.2").unwrap();
        let found = select_update(feed, &current, Package::Msi, true)
            .unwrap()
            .unwrap();
        assert_eq!(found.page, format!("{RELEASES}/tag/v0.1.0-rc.3"));
        assert_eq!(found.download, None);
        assert!(
            select_update(feed, &Version::new(0, 0, 1), Package::Zip, false)
                .unwrap()
                .is_none()
        );
        let foreign = std::str::from_utf8(feed)
            .unwrap()
            .replace("github.com", "example.invalid");
        assert!(parse_releases(foreign.as_bytes()).is_err());
        assert!(parse_releases(b"<html/>").is_err());
    }

    #[tokio::test]
    #[ignore = "contacts the public FoxGloss GitHub Releases endpoint"]
    async fn public_update_feed_is_readable() {
        let body = GitHub.releases().await.unwrap();
        let list = parse_releases(&body).unwrap();
        assert!(list.iter().any(|release| release.tag_name == "v0.1.0-rc.1"));
        println!("{} releases, first tag {}", list.len(), list[0].tag_name);
        let update = select_update(&body, &Version::new(0, 0, 0), Package::Zip, false).unwrap();
        assert!(update.is_none_or(|u| u.version.pre.is_empty()));
    }
}
