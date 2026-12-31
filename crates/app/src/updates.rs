//! Asks the GitHub releases API whether a newer version exists. Only a
//! standard HTTPS request to api.github.com is sent. Installing from the app
//! is not available yet: the release page is opened instead.

use std::io;
use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};
use ureq::tls::{RootCerts, TlsConfig};

const API: &str = "https://api.github.com/repos/50bvd/clipboardfilter/releases?per_page=30";
pub const RELEASES_PAGE: &str = "https://github.com/50bvd/clipboardfilter/releases";
const MAX_NOTES: usize = 8000;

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
}

impl UpdateInfo {
    pub fn new(status: &'static str) -> Self {
        UpdateInfo {
            status,
            current: env!("CARGO_PKG_VERSION").into(),
            latest: None,
            url: None,
            notes: None,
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
}

pub fn check(channel: &str) -> io::Result<UpdateInfo> {
    // The certificates of the system: company networks often have their own
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .tls_config(tls)
        .build()
        .into();
    let releases = agent
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .header(
            "User-Agent",
            concat!("ClipboardFilter/", env!("CARGO_PKG_VERSION")),
        )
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
