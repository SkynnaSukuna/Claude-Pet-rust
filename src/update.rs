//! Pure validation of this fork's GitHub release response.
//!
//! `latest-build` is a moving prerelease tag, so the uploaded Windows ZIP,
//! rather than the tag name or release title, carries its numeric version.

use std::cmp::Ordering;

use serde::Deserialize;

pub const API_HOST: &str = "api.github.com";
pub const API_PATH: &str = "/repos/SkynnaSukuna/Claude-Pet-rust/releases/tags/latest-build";
pub const RELEASE_URL: &str =
    "https://github.com/SkynnaSukuna/Claude-Pet-rust/releases/tag/latest-build";
const DOWNLOAD_PREFIX: &str =
    "https://github.com/SkynnaSukuna/Claude-Pet-rust/releases/download/latest-build/";
const RUNTIME_PREFIX: &str = "clawdpet-";
const RUNTIME_SUFFIX: &str = "-windows-x64.zip";
pub const MAX_RELEASE_BYTES: usize = 256 * 1024;
const MAX_ASSETS: usize = 64;

/// An uploaded Windows package whose location is restricted to this repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub page_url: &'static str,
    pub download_url: String,
}

/// Compare complete, unsigned `major.minor.patch` versions numerically.
/// Prefixes, suffixes, whitespace, leading zeros and overflowing numbers are invalid.
pub fn compare_versions(left: &str, right: &str) -> Option<Ordering> {
    Some(version_parts(left)?.cmp(&version_parts(right)?))
}

fn version_parts(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.split('.');
    let mut result = [0; 3];
    for number in &mut result {
        let part = parts.next()?;
        if part.is_empty()
            || !part.bytes().all(|byte| byte.is_ascii_digit())
            || part.len() > 1 && part.starts_with('0')
        {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

// Struct deserialization also rejects duplicate meaningful keys instead of
// silently accepting whichever duplicate field happened to appear last.
#[derive(Deserialize)]
struct ReleaseResponse {
    tag_name: String,
    draft: bool,
    #[serde(rename = "prerelease")]
    _prerelease: bool,
    published_at: Option<String>,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    browser_download_url: String,
}

/// Parse the fixed tag endpoint. A prerelease is valid, a draft is not.
/// Missing, partly uploaded, malformed or ambiguous packages produce no result.
pub fn parse_release_response(body: &[u8]) -> Option<Release> {
    if body.len() > MAX_RELEASE_BYTES {
        return None;
    }
    let response: ReleaseResponse = serde_json::from_slice(body).ok()?;
    if response.tag_name != "latest-build"
        || response.draft
        || response.html_url != RELEASE_URL
        || !response.published_at.as_deref().is_some_and(published_time)
        || response.assets.is_empty()
        || response.assets.len() > MAX_ASSETS
    {
        return None;
    }
    let mut runtime = None;
    for asset in response.assets {
        // A release still uploading any advertised asset is not ready yet.
        // Exact URLs also exclude userinfo, query strings, path traversal and
        // links to a different repository, even on github.com itself.
        if asset.state != "uploaded"
            || asset.size == 0
            || asset.name.is_empty()
            || asset.name.len() > 200
            || !asset
                .name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            || asset.browser_download_url != format!("{DOWNLOAD_PREFIX}{}", asset.name)
        {
            return None;
        }
        let Some(version) = asset
            .name
            .strip_prefix(RUNTIME_PREFIX)
            .and_then(|name| name.strip_suffix(RUNTIME_SUFFIX))
        else {
            continue;
        };
        version_parts(version)?;
        if runtime.is_some() {
            return None;
        }
        runtime = Some(Release {
            version: version.to_string(),
            page_url: RELEASE_URL,
            download_url: asset.browser_download_url,
        });
    }
    runtime
}

/// Return a validated release only if its version is newer than this binary.
pub fn newer_release(body: &[u8], current_version: &str) -> Option<Release> {
    let release = parse_release_response(body)?;
    (compare_versions(&release.version, current_version)? == Ordering::Greater).then_some(release)
}

fn published_time(text: &str) -> bool {
    // GitHub's REST response uses UTC timestamps without fractional seconds.
    let bytes = text.as_bytes();
    bytes.len() == 20
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b'T'
        && bytes[13] == b':'
        && bytes[16] == b':'
        && bytes[19] == b'Z'
        && bytes.iter().enumerate().all(|(index, byte)| {
            matches!(index, 4 | 7 | 10 | 13 | 16 | 19) || byte.is_ascii_digit()
        })
        && ("01"..="12").contains(&&text[5..7])
        && ("01"..="31").contains(&&text[8..10])
        && ("00"..="23").contains(&&text[11..13])
        && ("00"..="59").contains(&&text[14..16])
        && ("00"..="59").contains(&&text[17..19])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn asset(version: &str) -> Value {
        let name = format!("clawdpet-{version}-windows-x64.zip");
        json!({
            "name": name,
            "state": "uploaded",
            "size": 450_000,
            "browser_download_url": format!("{DOWNLOAD_PREFIX}{name}")
        })
    }

    fn response(version: &str) -> Value {
        json!({
            "tag_name": "latest-build",
            "draft": false,
            "prerelease": true,
            "published_at": "2026-12-05T12:00:00Z",
            "html_url": RELEASE_URL,
            "assets": [asset(version)]
        })
    }

    fn bytes(value: &Value) -> Vec<u8> {
        serde_json::to_vec(value).unwrap()
    }

    #[test]
    fn versions_compare_numbers_in_all_three_components() {
        for (newer, older) in [
            ("0.2.3", "0.2.2"),
            ("0.2.10", "0.2.9"),
            ("0.10.0", "0.9.99"),
            ("10.0.0", "9.99.99"),
            ("10.11.12", "10.11.2"),
            ("18446744073709551615.0.0", "10.0.0"),
        ] {
            assert_eq!(compare_versions(newer, older), Some(Ordering::Greater));
            assert_eq!(compare_versions(older, newer), Some(Ordering::Less));
            assert_eq!(compare_versions(newer, newer), Some(Ordering::Equal));
        }
    }

    #[test]
    fn malformed_versions_are_not_compared() {
        for version in [
            "",
            "0",
            "0.2",
            "0.2.3.4",
            "v0.2.3",
            "0.2.03",
            "0.02.3",
            "00.2.3",
            "0.-2.3",
            "0.+2.3",
            "0.2.3-beta",
            "0.2.3+build",
            " 0.2.3",
            "0.2.3\n",
            "0.2.３",
            "18446744073709551616.2.3",
        ] {
            assert_eq!(compare_versions(version, "0.2.2"), None, "{version:?}");
            assert_eq!(compare_versions("0.2.2", version), None, "{version:?}");
        }
    }

    #[test]
    fn constant_prerelease_tag_uses_the_uploaded_zip_version() {
        let release = newer_release(&bytes(&response("0.2.10")), "0.2.3").unwrap();
        assert_eq!(release.version, "0.2.10");
        assert_eq!(release.page_url, RELEASE_URL);
        assert_eq!(
            release.download_url,
            format!("{DOWNLOAD_PREFIX}clawdpet-0.2.10-windows-x64.zip")
        );
        assert!(newer_release(&bytes(&response("0.2.3")), "0.2.3").is_none());
        assert!(newer_release(&bytes(&response("0.2.2")), "0.2.3").is_none());
        assert!(newer_release(&bytes(&response("0.2.10")), "bad").is_none());
        let mut stable = response("0.3.0");
        stable["prerelease"] = false.into();
        assert!(newer_release(&bytes(&stable), "0.2.3").is_some());
    }

    #[test]
    fn invalid_or_incomplete_releases_are_ignored() {
        for body in [
            b"not JSON".as_slice(),
            b"{}",
            b"[]",
            b"null",
            b"{\"message\":\"Not Found\"}",
            b"{\"draft\":false,\"draft\":true}",
        ] {
            assert!(parse_release_response(body).is_none());
        }
        let oversized = vec![b' '; MAX_RELEASE_BYTES + 1];
        assert!(parse_release_response(&oversized).is_none());
        for (field, bad) in [
            ("draft", json!(true)),
            ("draft", Value::Null),
            ("published_at", Value::Null),
            ("published_at", json!("")),
            ("published_at", json!("not a date")),
            ("tag_name", json!("v0.3.0")),
            ("prerelease", Value::Null),
            ("assets", json!([])),
            ("assets", json!({})),
        ] {
            let mut payload = response("0.2.3");
            payload[field] = bad;
            assert!(
                parse_release_response(&bytes(&payload)).is_none(),
                "{field}"
            );
        }
        let mut missing = response("0.2.3");
        missing.as_object_mut().unwrap().remove("draft");
        assert!(parse_release_response(&bytes(&missing)).is_none());
        let duplicated = String::from_utf8(bytes(&response("0.2.3")))
            .unwrap()
            .replacen("\"draft\":false", "\"draft\":false,\"draft\":false", 1);
        assert!(parse_release_response(duplicated.as_bytes()).is_none());
    }

    #[test]
    fn runtime_asset_must_be_complete_unique_and_uploaded() {
        for (field, bad) in [
            ("state", json!("new")),
            ("state", Value::Null),
            ("size", json!(0)),
            ("size", json!(-1)),
            ("size", json!("450000")),
            ("name", json!("clawdpet.exe")),
            ("name", json!("clawdpet-0.2-windows-x64.zip")),
            ("name", json!("clawdpet-0.2.3-windows-arm64.zip")),
        ] {
            let mut payload = response("0.2.3");
            payload["assets"][0][field] = bad;
            assert!(
                parse_release_response(&bytes(&payload)).is_none(),
                "{field}"
            );
        }
        let mut missing = response("0.2.3");
        missing["assets"][0].as_object_mut().unwrap().remove("size");
        assert!(parse_release_response(&bytes(&missing)).is_none());
        for second in [asset("0.2.3"), asset("0.2.4"), asset("0.2")] {
            let mut payload = response("0.2.3");
            payload["assets"].as_array_mut().unwrap().push(second);
            assert!(parse_release_response(&bytes(&payload)).is_none());
        }
        let mut source_only = response("0.2.3");
        source_only["assets"] = json!([{
            "name": "Claude-Pet-rust-0.2.3-source.zip",
            "state": "uploaded",
            "size": 690000,
            "browser_download_url": format!("{DOWNLOAD_PREFIX}Claude-Pet-rust-0.2.3-source.zip")
        }]);
        assert!(parse_release_response(&bytes(&source_only)).is_none());
    }

    #[test]
    fn release_and_asset_links_cannot_escape_this_repository() {
        for url in [
            "https://github.com/another/project/releases/tag/latest-build",
            "http://github.com/SkynnaSukuna/Claude-Pet-rust/releases/tag/latest-build",
            "https://github.com@evil.example/SkynnaSukuna/Claude-Pet-rust/releases/tag/latest-build",
        ] {
            let mut payload = response("0.2.3");
            payload["html_url"] = url.into();
            assert!(parse_release_response(&bytes(&payload)).is_none());
        }
        for url in [
            "https://github.com/another/project/releases/download/latest-build/clawdpet-0.2.3-windows-x64.zip",
            "https://evil.example/clawdpet-0.2.3-windows-x64.zip",
            "https://github.com/SkynnaSukuna/Claude-Pet-rust/releases/download/latest-build/clawdpet-0.2.3-windows-x64.zip?redirect=elsewhere",
        ] {
            let mut payload = response("0.2.3");
            payload["assets"][0]["browser_download_url"] = url.into();
            assert!(parse_release_response(&bytes(&payload)).is_none());
        }
    }
}
