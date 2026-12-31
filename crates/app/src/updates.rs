//! Asks the GitHub releases API whether a newer version exists. Only a
//! standard HTTPS request to api.github.com is sent. `installer.rs` downloads
//! and installs it when the user asks.

use std::io;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};
use ureq::tls::{RootCerts, TlsConfig};

const API: &str = "https://api.github.com/repos/50bvd/clipboardfilter/releases?per_page=30";
const DOWNLOADS: &str = "https://github.com/50bvd/clipboardfilter/releases/download/";
pub const RELEASES_PAGE: &str = "https://github.com/50bvd/clipboardfilter/releases";
const MAX_NOTES: usize = 8000;
const USER_AGENT: &str = concat!("ClipboardFilter/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    /// `idle`, `checking`, `up-to-date`, `available` or `error`
    pub status: &'static str,
    pub current: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip)]
    pub assets: Vec<Asset>,
}

/// A file of a release.
#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
    pub size: u64,
}

impl UpdateInfo {
    pub fn new(status: &'static str) -> Self {
        UpdateInfo {
            status,
            current: env!("CARGO_PKG_VERSION").into(),
            latest: None,
            url: None,
            notes: None,
            assets: Vec::new(),
        }
    }

    pub fn page(&self) -> &str {
        self.url.as_deref().unwrap_or(RELEASES_PAGE)
    }
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// Replaces the addresses of GitHub in the end-to-end tests. Never part of a
/// published build.
fn address(url: &str) -> String {
    #[cfg(feature = "test-server")]
    if let Ok(server) = std::env::var("CF2_TEST_SERVER") {
        return url
            .replace("https://api.github.com", &server)
            .replace("https://github.com", &server);
    }
    url.to_owned()
}

/// Only the files of the releases of this repository can be downloaded.
fn is_trusted_download(url: &str) -> bool {
    url.starts_with(DOWNLOADS)
        && !url.contains("..")
        && !url.contains([' ', '"', '\'', '<', '>', '\\', '?', '#'])
}

/// Starts downloading a file of a release.
pub fn open(url: &str) -> io::Result<impl io::Read + use<>> {
    if !is_trusted_download(url) {
        return Err(io::Error::other("not a file of the project"));
    }
    let response = agent(Duration::from_secs(60 * 60))
        .get(address(url))
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(io::Error::other)?;
    Ok(response.into_body().into_reader())
}

fn agent(timeout: Duration) -> ureq::Agent {
    // The certificates of the system: company networks often have their own
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(timeout))
        .tls_config(tls)
        .build()
        .into()
}

pub fn check(channel: &str) -> io::Result<UpdateInfo> {
    let releases = agent(Duration::from_secs(15))
        .get(address(API))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", USER_AGENT)
        .call()
        .and_then(|mut r| r.body_mut().read_json::<Vec<Release>>())
        .map_err(io::Error::other)?;
    Ok(newest(releases, channel, env!("CARGO_PKG_VERSION")))
}

/// `channel` is `stable`, `beta` or `auto` (betas when running a beta).
fn newest(releases: Vec<Release>, channel: &str, current: &str) -> UpdateInfo {
    let parse = |v: &str| Version::parse(v.trim_start_matches('v')).ok();
    let current = parse(current).expect("the version of the app is valid");
    let betas = channel == "beta" || (channel == "auto" && !current.pre.is_empty());
    // Only pages of this repository can be opened
    let is_trusted = |url: &str| {
        url.strip_prefix(RELEASES_PAGE)
            .is_some_and(|rest| rest.starts_with('/'))
            && !url.contains([' ', '"', '\'', '<', '>'])
    };
    let newest = releases
        .into_iter()
        .filter(|r| !r.draft && (betas || !r.prerelease) && is_trusted(&r.html_url))
        .filter_map(|r| Some((parse(&r.tag_name)?, r)))
        .max_by(|a, b| a.0.cmp(&b.0));
    match newest {
        Some((version, release)) if version > current => UpdateInfo {
            latest: Some(version.to_string()),
            url: Some(release.html_url),
            notes: release.body.map(|b| b.chars().take(MAX_NOTES).collect()),
            assets: release.assets,
            ..UpdateInfo::new("available")
        },
        _ => UpdateInfo::new("up-to-date"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn releases() -> Vec<Release> {
        let release = |tag: &str, prerelease| Release {
            tag_name: tag.into(),
            html_url: format!("{RELEASES_PAGE}/tag/{tag}"),
            draft: false,
            prerelease,
            body: Some("notes".into()),
            assets: Vec::new(),
        };
        let mut list = vec![
            release("v1.2.5", false),
            release("v2.0.0-beta.2", true),
            release("v2.0.0-beta.10", true),
            release("nonsense", false),
            release("v9.0.0", false),
        ];
        list[4].html_url = "https://example.com/releases/v9".into();
        list
    }

    #[test]
    fn only_files_of_the_project_are_trusted() {
        assert!(is_trusted_download(&format!("{DOWNLOADS}v2.0.0/a.deb")));
        for url in [
            "http://github.com/50bvd/clipboardfilter/releases/download/v1/x",
            "https://github.com/evil/clipboardfilter/releases/download/v1/x",
            "https://github.com/50bvd/clipboardfilter/releases/download/../../../evil/x",
            "https://github.com/50bvd/clipboardfilter/releases/download/v1/x?y",
        ] {
            assert!(!is_trusted_download(url), "{url}");
        }
    }

    #[test]
    fn channels() {
        let latest = |channel, current| newest(releases(), channel, current).latest;
        let beta = Some("2.0.0-beta.10".to_owned());
        assert_eq!(latest("auto", "2.0.0-beta.1"), beta);
        assert_eq!(latest("beta", "1.0.0"), beta);
        assert_eq!(latest("stable", "2.0.0-beta.1"), None);
        assert_eq!(latest("auto", "1.0.0").as_deref(), Some("1.2.5"));
        assert_eq!(latest("auto", "2.0.0"), None);
    }
}
