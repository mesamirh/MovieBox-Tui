use super::artifact::{Release, ReleaseAsset};

pub const OWNER: &str = "mesamirh";
pub const REPOSITORY: &str = "MovieBox-Tui";

pub fn release_tag_url(tag: &str) -> String {
    let tag_clean = tag.trim_start_matches('v');
    format!("https://github.com/{OWNER}/{REPOSITORY}/releases/tag/v{tag_clean}")
}
pub async fn check_release(current: &str) -> Result<Option<Release>, String> {
    let tag = match fetch_latest_tag().await {
        Ok(tag) => tag,
        Err(tag_error) => match fetch_release().await {
            Ok(release) => {
                return if is_newer(current, &release.version) {
                    Ok(Some(release))
                } else {
                    Ok(None)
                };
            }
            Err(_) => return Err(tag_error),
        },
    };
    if !is_newer(current, tag.trim_start_matches('v')) {
        return Ok(None);
    }
    match fetch_release().await {
        Ok(release) => Ok(Some(release)),
        Err(error) => {
            log::warn!("update check via API failed ({error}); using tag-only release");
            Ok(Some(Release {
                version: tag.trim_start_matches('v').to_string(),
                tag_name: tag,
                notes: String::new(),
                assets: Vec::new(),
            }))
        }
    }
}

pub async fn check(current: &str) -> Result<Option<(String, String)>, String> {
    let release = check_release(current).await?;
    Ok(release.map(|r| (r.version, r.notes)))
}

pub fn is_newer(current: &str, other: &str) -> bool {
    match (parse_version(current), parse_version(other)) {
        (Some(cur), Some(o)) => cmp_version(&o, &cur) == std::cmp::Ordering::Greater,
        _ => other != current,
    }
}

pub(crate) fn parse_version(v: &str) -> Option<(Vec<u64>, Vec<String>)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split('+').next().unwrap_or(v);
    let (core, pre) = match v.split_once('-') {
        Some((core, pre)) => (core, pre.split('.').map(str::to_string).collect()),
        None => (v, Vec::new()),
    };
    if core.is_empty() {
        return None;
    }
    let mut nums = Vec::new();
    for part in core.split('.') {
        nums.push(part.parse::<u64>().ok()?);
    }
    Some((nums, pre))
}

fn cmp_version(a: &(Vec<u64>, Vec<String>), b: &(Vec<u64>, Vec<String>)) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for i in 0..a.0.len().max(b.0.len()) {
        let ord =
            a.0.get(i)
                .copied()
                .unwrap_or(0)
                .cmp(&b.0.get(i).copied().unwrap_or(0));
        if ord != Ordering::Equal {
            return ord;
        }
    }
    match (a.1.is_empty(), b.1.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for i in 0..a.1.len().max(b.1.len()) {
                let (Some(x), Some(y)) = (a.1.get(i), b.1.get(i)) else {
                    return a.1.len().cmp(&b.1.len());
                };
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(xn), Ok(yn)) => xn.cmp(&yn),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            Ordering::Equal
        }
    }
}

async fn fetch_release() -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{OWNER}/{REPOSITORY}/releases/latest");
    let client = http_client()?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("GitHub request failed: {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return Err(format!("GitHub API rate limited ({status})"));
    }
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("GitHub API {status}: {body}"));
    }

    let item: serde_json::Value = resp.json().await.map_err(|e| format!("bad JSON: {e}"))?;
    let tag = item["tag_name"].as_str().ok_or("missing tag_name")?;
    let notes = item["body"].as_str().unwrap_or("").to_string();
    let assets = if let Some(arr) = item["assets"].as_array() {
        arr.iter()
            .filter_map(|a| {
                let name = a["name"].as_str()?.to_string();
                let download_url = a["browser_download_url"].as_str()?.to_string();
                let size = a["size"].as_u64();
                Some(ReleaseAsset {
                    name,
                    download_url,
                    size,
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    Ok(Release {
        version: tag.trim_start_matches('v').to_string(),
        tag_name: tag.to_string(),
        notes,
        assets,
    })
}

async fn fetch_latest_tag() -> Result<String, String> {
    let url = format!("https://github.com/{OWNER}/{REPOSITORY}/releases/latest");
    let client = http_client()?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("GitHub release page failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("GitHub release page {status}"));
    }

    let path = resp.url().path();
    if !path.contains("/releases/tag/") {
        return Err("could not resolve the latest release tag".into());
    }
    let tag = path.rsplit('/').next().unwrap_or("");
    if tag.is_empty() || tag == "latest" {
        return Err("could not resolve the latest release tag".into());
    }
    Ok(tag.to_string())
}
pub(crate) fn http_client() -> Result<reqwest::Client, String> {
    crate::net::http_client_builder()
        .user_agent("MovieBox-Tui")
        .timeout(std::time::Duration::from_secs(30))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| format!("HTTP client: {e}"))
}

pub(crate) fn download_client() -> Result<reqwest::Client, String> {
    crate::net::http_client_builder_base()
        .user_agent("MovieBox-Tui")
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Download client: {e}"))
}
