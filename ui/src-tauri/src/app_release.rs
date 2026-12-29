//! Explicit, metadata-only check of Vera's published release.
use reqwest::{header::LOCATION, redirect::Policy, Client, Url};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, PackageInfo};

const LATEST: &str = "https://github.com/tripleguard/Vera/releases/latest";
const TAG_PATH: &str = "/tripleguard/Vera/releases/tag/";

fn release_tag(location: &str) -> Option<String> {
    let source = Url::parse(LATEST).ok()?;
    let url = source.join(location).ok()?;
    if url.origin() != source.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let tag = url.path().strip_prefix(TAG_PATH)?;
    (tag.len() <= 80
        && !tag.is_empty()
        && tag
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+')))
    .then(|| tag.to_owned())
}

pub(crate) async fn check(app: &AppHandle) -> Result<Value, String> {
    // Don't follow the redirect: its Location identifies the version without
    // downloading the release page, installer or sending local profile data.
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(8))
        .user_agent("Vera-release-check")
        .build()
        .map_err(|_| "unavailable".to_owned())?;
    let response = client
        .head(LATEST)
        .send()
        .await
        .map_err(|_| "unavailable".to_owned())?;
    if !response.status().is_redirection() {
        return Err("unavailable".into());
    }
    let tag = response
        .headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .and_then(release_tag)
        .ok_or("invalid-release")?;
    compare(tag, app.package_info())
}

fn compare(tag: String, local: &PackageInfo) -> Result<Value, String> {
    let published = tag
        .strip_prefix('v')
        .unwrap_or(&tag)
        .parse()
        .map_err(|_| "invalid-release")?;
    let relation = match local.version.cmp_precedence(&published) {
        std::cmp::Ordering::Less => "newer",
        std::cmp::Ordering::Equal => "current",
        std::cmp::Ordering::Greater => "ahead",
    };
    Ok(json!({ "tag": tag, "relation": relation }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_releases_without_offering_a_downgrade() {
        let local = PackageInfo {
            name: "Vera".into(),
            version: "1.1.3".parse().unwrap(),
            authors: "",
            description: "",
            crate_name: "vera",
        };
        for (tag, relation) in [
            ("v1.1.2", "ahead"),
            ("v1.1.3", "current"),
            ("v1.10.0", "newer"),
            ("v1.1.3-rc.1", "ahead"),
            ("1.1.3+local", "current"),
        ] {
            assert_eq!(compare(tag.into(), &local).unwrap()["relation"], relation);
        }
        assert!(compare("nightly".into(), &local).is_err());
    }

    #[test]
    fn accepts_only_official_version_locations() {
        for url in [
            "https://github.com/tripleguard/Vera/releases/tag/v1.1.2",
            "/tripleguard/Vera/releases/tag/v1.1.2",
        ] {
            assert_eq!(release_tag(url).as_deref(), Some("v1.1.2"));
        }
        for url in [
            "https://example.test/tripleguard/Vera/releases/tag/v2.0.0",
            "/other/repo/releases/tag/v2",
            "/tripleguard/Vera/releases/tag/",
            "/tripleguard/Vera/releases/tag/v1.1.2/download",
            "/tripleguard/Vera/releases/tag/v1.1.2?x",
            "https://x@github.com/tripleguard/Vera/releases/tag/v1.1.2",
            "/tripleguard/Vera/releases/tag/%32.0.0",
        ] {
            assert!(release_tag(url).is_none());
        }
    }
}
