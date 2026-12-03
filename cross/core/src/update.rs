// SPDX-License-Identifier: GPL-3.0-or-later
//! Update check: which version is the latest release on GitHub. The front-ends open
//! `LATEST_PAGE` (the only thing Raskladka ever asks the network: no text, no keys); GitHub
//! answers with a redirect to the page of the latest release, ".../releases/tag/v0.2.0",
//! and that address is all we need. No API, so no API rate limit.

/// The repository whose releases Raskladka follows.
pub const REPO: &str = "ALMAZY/raskladka";
/// Redirects to the page of the latest release.
pub const LATEST_PAGE: &str = "https://github.com/ALMAZY/raskladka/releases/latest";

/// This build's version: the release tag (CI sets RASKLADKA_VERSION from it), else Cargo's.
pub const VERSION: &str = match option_env!("RASKLADKA_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// How often to ask, in seconds.
pub const CHECK_EVERY: u64 = 24 * 60 * 60;

/// A published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// "0.2.0".
    pub version: String,
    /// "v0.2.0".
    pub tag: String,
    /// The release page.
    pub page: String,
}

impl Release {
    /// Address of a file attached to the release.
    pub fn download_url(&self, file: &str) -> String {
        format!("https://github.com/{REPO}/releases/download/{}/{file}", self.tag)
    }
}

/// The trusted comment the release workflow signs each file with ("raskladka v0.2.0
/// raskladka-windows-x86_64.exe"): binds a signature to one file of one release.
pub fn signed_comment(tag: &str, file: &str) -> String {
    format!("raskladka {tag} {file}")
}

/// The release behind the address `LATEST_PAGE` led to; None if it is not a release of
/// `REPO` (no release yet: GitHub then shows the list of releases).
pub fn release_from_url(url: &str) -> Option<Release> {
    let url = url.trim();
    let prefix = format!("https://github.com/{REPO}/releases/tag/");
    let tag = url.strip_prefix(&prefix)?.trim_end_matches('/');
    if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)) {
        return None;
    }
    let version = tag.trim_start_matches('v').to_string();
    parse_version(&version)?;
    Some(Release { version, tag: tag.to_string(), page: url.to_string() })
}

/// "1.2.3" -> (1, 2, 3); a missing part counts as 0 ("1.2" = "1.2.0").
fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.trim().trim_start_matches('v').split('.');
    let mut next = || parts.next().map(|p| p.parse::<u32>().ok()).unwrap_or(Some(0));
    let t = (next()?, next()?, next()?);
    parts.next().is_none().then_some(t)
}

/// True if `latest` is a newer version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}
