//! Public releases for this fork. GitHub metadata never grants install permission.
use super::{ApplicationUpdateCheckResult, Cancelled, UpToDate, Update, UpdateVersions};
use reqwest::{header, redirect::Policy, Client, Response, StatusCode};
use semver::Version;
use serde::Deserialize;
use std::time::Duration;

const API: &str = "https://api.github.com/repos/leonzhou19940810/fgo-davinci-workshop/releases";
const RELEASES: &str = "https://github.com/leonzhou19940810/fgo-davinci-workshop/releases/";
const MIRRORS: [&str; 2] = ["https://ghfast.top/", "https://gh-proxy.com/"];
const MAX_BYTES: usize = 512 * 1024;

#[derive(Debug, PartialEq)]
pub(super) struct Release {
    pub version: Version,
    pub body: Option<String>,
    pub release_url: String,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    html_url: Option<String>,
}

fn stable_tag(tag: &str) -> Option<Version> {
    let version = Version::parse(tag.strip_prefix(['v', 'V']).unwrap_or(tag)).ok()?;
    version.pre.is_empty().then_some(version)
}

pub(super) fn is_newer(remote: &Version, current: &Version) -> bool {
    remote.pre.is_empty() && remote.cmp_precedence(current).is_gt()
}

pub(super) fn canonical_url(version: &Version) -> String {
    format!("{RELEASES}tag/v{version}")
}

// Match the complete URL and version, including the repository and tag boundary.
// This also excludes credentials, dot segments, escaped paths and other origins.
fn release_url(url: Option<String>, version: &Version) -> String {
    url.filter(|url| {
        url.strip_prefix(RELEASES)
            .and_then(|path| path.strip_prefix("tag/"))
            .and_then(stable_tag)
            .as_ref()
            == Some(version)
    })
    .unwrap_or_else(|| canonical_url(version))
}

pub(super) fn is_fork_download(url: &str) -> bool {
    url.starts_with(RELEASES)
        && reqwest::Url::parse(url).is_ok_and(|parsed| {
            parsed
                .as_str()
                .strip_prefix(RELEASES)
                .is_some_and(|path| path.starts_with("download/"))
        })
}

pub(super) fn is_placeholder(notes: Option<&str>) -> bool {
    let text = notes.unwrap_or_default().trim();
    if text.is_empty() {
        return true;
    }
    let boilerplate = |line: &str| {
        line.contains("详细变更请见 GitHub Release 页面")
            || line.contains("基于开源项目 Mash")
            || line.contains("基于 Mash（ZaiZheTingDun")
    };
    if !boilerplate(text) {
        return false;
    }
    static ITEM: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^([-+*]|[0-9]+[.)])\s+\S").unwrap());
    !text
        .lines()
        .any(|line| ITEM.is_match(line.trim_start()) && !boilerplate(line))
}

fn parse_release(bytes: &[u8]) -> Result<Option<Release>, String> {
    let data: ApiRelease = serde_json::from_slice(bytes)
        .map_err(|err| format!("GitHub Release 数据格式错误：{err}"))?;
    if data.draft || data.prerelease {
        return Ok(None);
    }
    Ok(stable_tag(&data.tag_name).map(|version| Release {
        release_url: release_url(data.html_url, &version),
        version,
        body: data.body.filter(|value| !is_placeholder(Some(value))),
    }))
}

// Check any links supplied by the manifest, but never pass them, signatures
// or raw updater data to the webview. Only the canonical tag page is actionable.
fn parse_mirror(bytes: &[u8]) -> Result<Release, String> {
    #[derive(Deserialize)]
    struct Platform {
        url: String,
    }
    #[derive(Deserialize)]
    struct Manifest {
        version: String,
        notes: Option<String>,
        #[serde(default)]
        platforms: std::collections::HashMap<String, Platform>,
        url: Option<String>,
        #[serde(alias = "html_url", alias = "releaseUrl")]
        release_url: Option<String>,
    }

    let data: Manifest =
        serde_json::from_slice(bytes).map_err(|err| format!("只读镜像数据格式错误：{err}"))?;
    let version = Version::parse(&data.version)
        .ok()
        .filter(|version| version.pre.is_empty())
        .ok_or("只读镜像未返回有效的正式版本号")?;
    let release_url = canonical_url(&version);
    let downloads = format!("{RELEASES}download/v{version}/");
    let mut urls = data
        .url
        .iter()
        .chain(data.platforms.values().map(|p| &p.url));
    if data.release_url.is_some_and(|url| url != release_url)
        || !urls.all(|url| {
            url.starts_with(&downloads)
                && reqwest::Url::parse(url)
                    .is_ok_and(|parsed| parsed.as_str().starts_with(&downloads))
        })
    {
        return Err("只读镜像返回的链接不属于本仓库对应版本".into());
    }
    Ok(Release {
        version,
        body: data.notes.filter(|notes| !is_placeholder(Some(notes))),
        release_url,
    })
}

fn parse_redirect(status: StatusCode, location: Option<&str>) -> Result<Release, String> {
    let version = location
        .filter(|_| status.is_redirection())
        .map(|url| url.strip_prefix("https://github.com").unwrap_or(url))
        .and_then(|path| path.strip_prefix("/leonzhou19940810/fgo-davinci-workshop/releases/tag/v"))
        .and_then(|tag| Version::parse(tag).ok())
        .filter(|version| version.pre.is_empty())
        .ok_or_else(|| format!("GitHub 未返回有效的正式版重定向（HTTP {status}）"))?;
    Ok(Release {
        release_url: canonical_url(&version),
        version,
        body: None,
    })
}

fn client(process: &Version, seconds: u64) -> Result<Client, String> {
    let mut headers = header::HeaderMap::new();
    headers.insert(
        header::ACCEPT,
        header::HeaderValue::from_static("application/vnd.github+json"),
    );
    Client::builder()
        .user_agent(format!("DaVinci-Workshop/{process}"))
        .default_headers(headers)
        .timeout(Duration::from_secs(seconds))
        .redirect(Policy::none())
        .build()
        .map_err(|err| err.to_string())
}

async fn read_body(mut response: Response) -> Result<Vec<u8>, String> {
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err("GitHub Release 响应超过 512 KiB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) async fn for_version(
    process: &Version,
    version: &Version,
) -> Result<Option<Release>, String> {
    let response = client(process, 4)?
        .get(format!("{API}/tags/v{version}"))
        .send()
        .await
        .map_err(|err| err.to_string())?;
    parse_release(&read_body(response).await?)
}

enum LatestSource {
    Api,
    Redirect,
    Mirror(&'static str),
}

impl LatestSource {
    fn url(&self) -> String {
        match self {
            Self::Api => format!("{API}/latest"),
            Self::Redirect => format!("{RELEASES}latest"),
            Self::Mirror(base) => format!("{base}{RELEASES}download/app-latest/latest.json"),
        }
    }

    async fn read(&self, response: Response) -> Result<Option<Release>, String> {
        match self {
            Self::Api => parse_release(&read_body(response).await?),
            Self::Redirect => {
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok());
                parse_redirect(response.status(), location).map(Some)
            }
            Self::Mirror(_) => parse_mirror(&read_body(response).await?).map(Some),
        }
    }
}

async fn fetch_latest<F: std::future::Future<Output = reqwest::Result<Response>>>(
    baseline: &Version,
    allowed: impl Fn() -> bool,
    mut get: impl FnMut(String) -> F,
) -> Result<ApplicationUpdateCheckResult<Release>, String> {
    use LatestSource::*;
    let mut errors = Vec::new();
    for source in [Api, Redirect].into_iter().chain(MIRRORS.map(Mirror)) {
        if !allowed() {
            return Ok(Cancelled);
        }
        let result = match get(source.url()).await {
            Ok(response) => source.read(response).await,
            Err(err) => Err(err.to_string()),
        };
        if !allowed() {
            return Ok(Cancelled);
        }
        match result {
            Ok(Some(release)) if is_newer(&release.version, baseline) => {
                return Ok(Update(release))
            }
            Ok(_) => return Ok(UpToDate),
            Err(err) => errors.push(err),
        }
    }
    Err(errors.join("；"))
}

pub(super) async fn latest(
    versions: &UpdateVersions,
    allowed: impl Fn() -> bool,
) -> Result<ApplicationUpdateCheckResult<Release>, String> {
    let client = client(&versions.process, 6)?;
    fetch_latest(&versions.baseline, allowed, |url| client.get(url).send()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_stable_versions_with_greater_precedence_qualify() {
        let current = Version::parse("1.2.3+build.1").unwrap();
        for tag in ["v1.2.4", "V1.10.0", "2.0.0+build.2"] {
            assert!(is_newer(&stable_tag(tag).unwrap(), &current));
        }
        for tag in [
            "app-latest",
            "assets-v4",
            "v1.2",
            "v1.2.03",
            "vv2.0.0",
            "v2.0.0-beta.1",
        ] {
            assert!(stable_tag(tag).is_none());
        }
        for tag in ["1.2.2", "1.2.3", "v1.2.3+build.9"] {
            assert!(!is_newer(&stable_tag(tag).unwrap(), &current));
        }
    }

    #[test]
    fn api_keeps_markdown_and_filters_unpublished_or_non_app_releases() {
        let mut data = serde_json::json!({
            "tag_name": "V2.0.0", "draft": false, "prerelease": false,
            "html_url": format!("{RELEASES}tag/V2.0.0"), "body": "### 修复\n- 启动问题"
        });
        let parse =
            |value: &serde_json::Value| parse_release(value.to_string().as_bytes()).unwrap();
        let release = parse(&data).unwrap();
        assert_eq!(release.body.as_deref(), Some("### 修复\n- 启动问题"));
        assert_eq!(release.release_url, format!("{RELEASES}tag/V2.0.0"));
        for flag in ["draft", "prerelease"] {
            data[flag] = true.into();
            assert_eq!(parse(&data), None);
            data[flag] = false.into();
        }
        for tag in ["app-latest", "assets-v1", "v3.0.0-rc.1"] {
            data["tag_name"] = tag.into();
            assert_eq!(parse(&data), None);
        }
        assert!(parse_release(b"bad json").is_err());
    }

    #[test]
    fn release_links_and_downloads_cannot_leave_the_fork() {
        let version = Version::new(2, 0, 0);
        for url in [
            "javascript:alert(1)", "https://github.com.evil.invalid/leonzhou19940810/fgo-davinci-workshop/releases/tag/v2.0.0",
            "https://github.com/ZaiZheTingDun/mash-app/releases/tag/v2.0.0",
            "http://github.com/leonzhou19940810/fgo-davinci-workshop/releases/tag/v2.0.0",
            &format!("{RELEASES}tag/v3.0.0"), &format!("{RELEASES}download/../../../other"),
            &format!("{RELEASES}tag/v2.0.0?next=bad"),
        ] {
            assert_eq!(release_url(Some(url.into()), &version), format!("{RELEASES}tag/v2.0.0"));
            assert!(!is_fork_download(url));
        }
        assert!(is_fork_download(&format!(
            "{RELEASES}download/app-latest/latest.json"
        )));
    }

    #[test]
    fn attribution_is_not_itself_a_changelog() {
        for text in [
            None,
            Some(" "),
            Some("详细变更请见 GitHub Release 页面。"),
            Some("基于开源项目 Mash 二次开发。"),
            Some("支持应用内签名一键更新。基于 Mash（ZaiZheTingDun，MIT 协议）二次开发。"),
        ] {
            assert!(is_placeholder(text));
        }
        for text in [
            "修复启动问题",
            "基于开源项目 Mash\n- 修复启动问题",
            "1. 支持更新\n详细变更请见 GitHub Release 页面",
        ] {
            assert!(!is_placeholder(Some(text)));
        }
    }

    #[test]
    fn redirects_only_accept_a_fork_release_tag_in_a_redirect_response() {
        let url = format!("{RELEASES}tag/v1.2.3");
        assert!(parse_redirect(StatusCode::OK, Some(&url)).is_err());
        assert!(parse_redirect(StatusCode::FOUND, None).is_err());
        for bad in [
            "https://example.org/leonzhou19940810/fgo-davinci-workshop/releases/tag/v1.2.3",
            "/other/repo/releases/tag/v1.2.3",
            &format!("{url}-beta.1"),
            &format!("{url}/download"),
            &format!("{RELEASES}tag/app-latest"),
            &format!("{RELEASES}tag/1.2.3"),
        ] {
            assert!(parse_redirect(StatusCode::FOUND, Some(bad)).is_err());
        }
        assert_eq!(
            parse_redirect(
                StatusCode::MOVED_PERMANENTLY,
                url.strip_prefix("https://github.com")
            )
            .unwrap()
            .release_url,
            url
        );
    }

    #[tokio::test]
    async fn rate_limit_uses_only_the_location_header_and_never_follows_it() {
        for status in [403, 429] {
            let mut requests = vec![];
            let Update(release) = fetch_latest(
                &Version::new(1, 0, 0),
                || true,
                |url| {
                    requests.push(url);
                    let response = if requests.len() == 1 {
                        hyper::Response::builder().status(status)
                    } else {
                        hyper::Response::builder()
                            .status(302)
                            .header("Location", format!("{RELEASES}tag/v1.2.3"))
                    };
                    std::future::ready(Ok(response.body("not JSON").unwrap().into()))
                },
            )
            .await
            .unwrap() else {
                panic!("expected redirected update")
            };
            assert_eq!(
                requests,
                [format!("{API}/latest"), format!("{RELEASES}latest")]
            );
            assert_eq!(release.version, Version::new(1, 2, 3));
            assert!(release.body.is_none());
        }
    }

    #[tokio::test]
    async fn disabling_automatic_checks_during_api_call_prevents_redirect_probe() {
        let allowed = std::cell::Cell::new(true);
        let result = fetch_latest(
            &Version::new(1, 0, 0),
            || allowed.get(),
            |url| {
                assert_eq!(url, format!("{API}/latest"));
                allowed.set(false);
                std::future::ready(Ok(hyper::Response::builder()
                    .status(403)
                    .body("")
                    .unwrap()
                    .into()))
            },
        )
        .await
        .unwrap();
        assert!(matches!(result, Cancelled));
    }

    #[tokio::test]
    async fn cancellation_before_github_fallback_skips_the_request() {
        let result = fetch_latest(
            &Version::new(1, 0, 0),
            || false,
            |_| async { panic!("cancelled fallback made a request") },
        )
        .await
        .unwrap();
        assert!(matches!(result, Cancelled));
    }

    #[tokio::test]
    async fn compares_github_releases_to_the_pending_install() {
        let baseline = Version::new(0, 38, 1);
        for patch in [1, 2] {
            let result = fetch_latest(
                &baseline,
                || true,
                |_| async {
                    let data = serde_json::json!({
                        "tag_name": format!("v0.38.{patch}"), "draft": false, "prerelease": false
                    });
                    Ok(hyper::Response::new(data.to_string()).into())
                },
            )
            .await
            .unwrap();
            match patch {
                1 => assert!(matches!(result, UpToDate)),
                _ => assert!(matches!(result, Update(_))),
            }
        }
    }

    #[tokio::test]
    async fn rejects_oversize_api_and_mirror_responses_and_reports_direct_failure() {
        for source in [LatestSource::Api, LatestSource::Mirror(MIRRORS[0])] {
            let response = hyper::Response::new(vec![b' '; MAX_BYTES + 1]);
            assert!(source
                .read(response.into())
                .await
                .unwrap_err()
                .contains("512 KiB"));
        }
        let result = fetch_latest(
            &Version::new(1, 0, 0),
            || true,
            |_| {
                std::future::ready(Ok(hyper::Response::builder()
                    .status(500)
                    .body("")
                    .unwrap()
                    .into()))
            },
        )
        .await;
        assert!(result.unwrap_err().contains("500"));
    }

    #[test]
    fn mirror_only_accepts_stable_semver_and_links_to_this_fork_and_version() {
        for version in [
            "",
            "1.2",
            "v1.2.3",
            "1.2.03",
            "2.0.0-beta.1",
            "2.0.0/../other",
        ] {
            let data = serde_json::json!({ "version": version });
            assert!(parse_mirror(data.to_string().as_bytes()).is_err());
        }
        for url in [
            "https://github.com/other/repo/releases/download/v2.0.0/installer",
            "https://github.com.evil.invalid/leonzhou19940810/fgo-davinci-workshop/releases/download/v2.0.0/installer",
            &format!("{}{RELEASES}download/v2.0.0/installer", MIRRORS[0]),
            &format!("{RELEASES}download/v2.0.0/../../../../other/installer"),
            &format!("{RELEASES}download/v2.0.1/installer"),
        ] {
            for data in [
                serde_json::json!({"version":"2.0.0", "platforms":{"windows-x86_64":{"url":url}}}),
                serde_json::json!({"version":"2.0.0", "url":url}),
                serde_json::json!({"version":"2.0.0", "releaseUrl":url}),
            ] {
                assert!(parse_mirror(data.to_string().as_bytes()).is_err(), "{data}");
            }
        }
    }

    #[tokio::test]
    async fn connection_failure_then_bad_redirect_and_bad_mirror_use_next_read_only_manifest() {
        let mut requests = vec![];
        let baseline = Version::new(1, 0, 0);
        let result = fetch_latest(
            &baseline,
            || true,
            |url| {
                requests.push(url);
                let response = match requests.len() {
                    // Construct a reqwest failure locally without any network I/O.
                    1 => Err(Client::new().get("invalid url").build().unwrap_err()),
                    2 => Ok(hyper::Response::builder()
                        .status(302)
                        .header(
                            "Location",
                            "https://github.com/other/fork/releases/tag/v3.0.0",
                        )
                        .body("")
                        .unwrap()
                        .into()),
                    3 => Ok(hyper::Response::new(r#"{"version":"99.0.0-rc.1"}"#).into()),
                    4 => Ok(hyper::Response::new(
                        serde_json::json!({
                            "version": "2.0.0", "notes": "### 修复\n- 启动问题",
                            "platforms": {"darwin-aarch64": {
                                "url": format!("{RELEASES}download/v2.0.0/app.tar.gz"),
                                "signature": "untrusted"
                            }}
                        })
                        .to_string(),
                    )
                    .into()),
                    _ => panic!("unexpected request"),
                };
                std::future::ready(response)
            },
        )
        .await;
        assert_eq!(
            requests,
            [
                format!("{API}/latest"),
                format!("{RELEASES}latest"),
                format!("https://ghfast.top/{RELEASES}download/app-latest/latest.json"),
                format!("https://gh-proxy.com/{RELEASES}download/app-latest/latest.json"),
            ]
        );
        assert!(requests[2..].iter().all(|url| !is_fork_download(url)));
        let Update(update) = super::super::github_fallback(
            &baseline,
            super::super::SignedFeed::Failed("网络超时".into()),
            result,
        )
        .unwrap() else {
            panic!("expected mirror reminder")
        };
        assert_eq!(update.version, "2.0.0");
        assert_eq!(update.body.as_deref(), Some("### 修复\n- 启动问题"));
        assert_eq!(update.release_url, format!("{RELEASES}tag/v2.0.0"));
        assert_eq!(update.rid, None);
        assert!(!update.can_install);
        assert_eq!(update.raw_json, serde_json::json!({}));
    }

    #[tokio::test]
    async fn first_mirror_respects_pending_install_and_cancellation_stops_the_next_request() {
        for cancel in [false, true] {
            let allowed = std::cell::Cell::new(true);
            let mut attempts = 0;
            let result = fetch_latest(
                &Version::new(2, 0, 0),
                || allowed.get(),
                |_| {
                    attempts += 1;
                    let response = match attempts {
                        1 | 2 => hyper::Response::builder().status(503).body("").unwrap(),
                        3 if cancel => {
                            allowed.set(false);
                            hyper::Response::new("bad json")
                        }
                        3 => hyper::Response::new(r#"{"version":"2.0.0+cached","notes":""}"#),
                        _ => panic!("unexpected second mirror request"),
                    };
                    std::future::ready(Ok(response.into()))
                },
            )
            .await
            .unwrap();
            assert_eq!(attempts, 3);
            assert!(matches!(
                (result, cancel),
                (Cancelled, true) | (UpToDate, false)
            ));
        }
    }
}
