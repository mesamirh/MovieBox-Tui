use crate::providers::moviebox::client::{MovieBoxClient, ScraperError};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const PAGE_SIZE: usize = 50;
const EPISODES_PER_SEASON: u64 = 1_000_000;
const UPLOAD_OF_SUBJECT_PATH: &str = "/wefeed-mobile-bff/ugc/video/first-by-subject";
const UPLOAD_DOWNLOADS_PATH: &str = "/wefeed-mobile-bff/ugc/video/download";
const UPLOAD_COLLECTION_DOWNLOADS_PATH: &str = "/wefeed-mobile-bff/ugc/collection/download-list";

pub fn has_resource_id(row: &Value) -> bool {
    json_non_empty_string(row, "resourceId").is_some_and(|id| id != "0")
}

pub fn is_missing_link(row: &Value) -> bool {
    let link_empty = row
        .get("resourceLink")
        .and_then(Value::as_str)
        .unwrap_or("")
        .is_empty();
    link_empty && !has_resource_id(row) && json_u64(row, "size").unwrap_or(0) > 0
}

pub async fn fill_missing_links(
    client: &MovieBoxClient,
    subject_id: &str,
    rows: &mut [Value],
) -> HashSet<usize> {
    let missing_indices: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(idx, row)| is_missing_link(row).then_some(idx))
        .collect();

    if missing_indices.is_empty() {
        return HashSet::new();
    }

    let upload = match upload_of(client, subject_id).await {
        Ok(Some(upload)) => upload,
        Ok(None) => {
            log::warn!(
                "moviebox ugc {subject_id}: no user upload for {} rows without a link",
                missing_indices.len()
            );
            return HashSet::new();
        }
        Err(error) => {
            log::warn!("moviebox ugc {subject_id}: lookup failed: {error}");
            return HashSet::new();
        }
    };

    let filled = if let Some(collection_id) = upload
        .get("belongToCollection")
        .and_then(|c| json_non_empty_string(c, "collectionId"))
    {
        match fill_from_collection(client, &collection_id, rows, &missing_indices).await {
            Ok(filled) => filled,
            Err(error) => {
                log::warn!("moviebox ugc {subject_id}: collection {collection_id} failed: {error}");
                HashSet::new()
            }
        }
    } else if let Some(upload_id) = json_non_empty_string(&upload, "ugcVideoId") {
        match fill_from_single_upload(client, &upload_id, rows, &missing_indices).await {
            Ok(filled) => filled,
            Err(error) => {
                log::warn!("moviebox ugc {subject_id}: single upload {upload_id} failed: {error}");
                HashSet::new()
            }
        }
    } else {
        HashSet::new()
    };

    log::info!(
        "moviebox ugc {subject_id}: filled {} of {} rows without a link",
        filled.len(),
        missing_indices.len()
    );
    filled
}

async fn upload_of(
    client: &MovieBoxClient,
    subject_id: &str,
) -> Result<Option<Value>, ScraperError> {
    if let Some(known) = client.cached_ugc_upload(subject_id) {
        return Ok(Some(known));
    }

    let path = format!("{UPLOAD_OF_SUBJECT_PATH}?subjectId={subject_id}");
    let upload = client.get(&path).await?;
    if json_non_empty_string(&upload, "ugcVideoId").is_none() {
        return Ok(None);
    }
    client.cache_ugc_upload(subject_id, upload.clone());
    Ok(Some(upload))
}

async fn fill_from_single_upload(
    client: &MovieBoxClient,
    upload_id: &str,
    rows: &mut [Value],
    missing_indices: &[usize],
) -> Result<HashSet<usize>, ScraperError> {
    let path = format!("{UPLOAD_DOWNLOADS_PATH}?ugcVideoId={upload_id}");
    let data = client.get(&path).await?;
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut filled = HashSet::new();
    for &idx in missing_indices {
        if fill_from_any(&mut rows[idx], items) {
            filled.insert(idx);
        }
    }
    Ok(filled)
}

async fn fill_from_collection(
    client: &MovieBoxClient,
    collection_id: &str,
    rows: &mut [Value],
    missing_indices: &[usize],
) -> Result<HashSet<usize>, ScraperError> {
    let mut pages: HashMap<usize, Vec<Value>> = HashMap::new();
    let first_page = fetch_collection_page(client, collection_id, 1).await?;
    let first_items = first_page
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let total_count = first_page
        .get("pager")
        .and_then(|p| json_u64(p, "totalCount"))
        .unwrap_or(0) as usize;
    let page_count = total_count.div_ceil(PAGE_SIZE).max(1);
    pages.insert(1, first_items);

    let mut filled = HashSet::new();
    for &idx in missing_indices {
        let se = json_u64(&rows[idx], "se").unwrap_or(0);
        let ep = json_u64(&rows[idx], "ep").unwrap_or(0);
        let target_key = episode_key(se, ep);
        if let Some(episode) =
            find_episode(client, collection_id, target_key, page_count, &mut pages).await?
        {
            if fill_from(&mut rows[idx], &episode) {
                filled.insert(idx);
            }
        }
    }
    Ok(filled)
}

async fn find_episode(
    client: &MovieBoxClient,
    collection_id: &str,
    target_key: u64,
    page_count: usize,
    pages: &mut HashMap<usize, Vec<Value>>,
) -> Result<Option<Value>, ScraperError> {
    let mut low = 1usize;
    let mut high = page_count;
    while low <= high {
        let page = low + (high - low) / 2;
        let items = collection_page(client, collection_id, page, pages).await?;
        if items.is_empty() {
            return Ok(None);
        }
        let Some(first) = items.first().and_then(item_episode_key) else {
            return Ok(None);
        };
        let Some(last) = items.last().and_then(item_episode_key) else {
            return Ok(None);
        };
        if target_key < first {
            if page <= 1 {
                return Ok(None);
            }
            high = page - 1;
        } else if target_key > last {
            low = page + 1;
        } else {
            return Ok(episode_of(items, target_key).cloned());
        }
    }
    Ok(None)
}

async fn collection_page<'a>(
    client: &MovieBoxClient,
    collection_id: &str,
    page: usize,
    pages: &'a mut HashMap<usize, Vec<Value>>,
) -> Result<&'a [Value], ScraperError> {
    if let std::collections::hash_map::Entry::Vacant(entry) = pages.entry(page) {
        let data = fetch_collection_page(client, collection_id, page).await?;
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        entry.insert(items);
    }
    Ok(pages.get(&page).map(Vec::as_slice).unwrap_or(&[]))
}

async fn fetch_collection_page(
    client: &MovieBoxClient,
    collection_id: &str,
    page: usize,
) -> Result<Value, ScraperError> {
    let path = format!(
        "{UPLOAD_COLLECTION_DOWNLOADS_PATH}?collectionId={collection_id}&page={page}&perPage={PAGE_SIZE}"
    );
    client.get(&path).await
}

fn episode_of(items: &[Value], target_key: u64) -> Option<&Value> {
    items
        .iter()
        .find(|item| item_episode_key(item) == Some(target_key))
}

fn fill_from_any(row: &mut Value, uploads: &[Value]) -> bool {
    uploads.iter().any(|upload| fill_from(row, upload))
}

fn fill_from(row: &mut Value, upload: &Value) -> bool {
    let Some(resolution) = json_u64(row, "resolution") else {
        return false;
    };
    let Some(size) = json_u64(row, "size") else {
        return false;
    };
    let Some(resources) = upload.get("resources").and_then(Value::as_array) else {
        return false;
    };
    for resource in resources {
        let res_height = json_u64(resource, "resolutions");
        let res_size = json_u64(resource, "size");
        let id = json_non_empty_string(resource, "id");
        let url = json_non_empty_string(resource, "url");
        if res_height == Some(resolution)
            && res_size == Some(size)
            && let (Some(id), Some(url)) = (id, url)
        {
            if let Some(obj) = row.as_object_mut() {
                obj.insert("resourceId".to_string(), Value::String(id));
                obj.insert("resourceLink".to_string(), Value::String(url));
                return true;
            }
        }
    }
    false
}

fn item_episode_key(item: &Value) -> Option<u64> {
    let title = item.get("epTitle").and_then(Value::as_str)?;
    parse_episode_title_key(title)
}

pub(crate) fn parse_episode_title_key(ep_title: &str) -> Option<u64> {
    let rest = ep_title.strip_prefix('S')?;
    let (season_str, ep_str) = rest.split_once("EP")?;
    if season_str.is_empty()
        || ep_str.is_empty()
        || !season_str.bytes().all(|b| b.is_ascii_digit())
        || !ep_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let season = season_str.parse::<u64>().ok()?;
    let episode = ep_str.parse::<u64>().ok()?;
    Some(episode_key(season, episode))
}

fn episode_key(season: u64, episode: u64) -> u64 {
    season
        .saturating_mul(EPISODES_PER_SEASON)
        .saturating_add(episode)
}

fn json_u64(val: &Value, key: &str) -> Option<u64> {
    val.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    })
}

fn json_non_empty_string(val: &Value, key: &str) -> Option<String> {
    val.get(key).and_then(|v| {
        if let Some(s) = v.as_str() {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        } else if let Some(n) = v.as_i64() {
            Some(n.to_string())
        } else {
            v.as_u64().map(|n| n.to_string())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_parse_episode_title_key() {
        assert_eq!(parse_episode_title_key("S1EP2"), Some(1_000_002));
        assert_eq!(parse_episode_title_key("S02EP15"), Some(2_000_015));
        assert_eq!(parse_episode_title_key("S1EP2 extra"), None);
        assert_eq!(parse_episode_title_key("SEP1"), None);
        assert_eq!(parse_episode_title_key("S1EP"), None);
        assert_eq!(parse_episode_title_key("Episode 1"), None);
    }

    #[test]
    fn test_is_missing_link() {
        assert!(is_missing_link(&json!({
            "resourceId": "",
            "resourceLink": "",
            "resolution": 720,
            "size": "512000"
        })));
        assert!(is_missing_link(&json!({
            "resourceId": "0",
            "resourceLink": "",
            "resolution": 1080,
            "size": 1024
        })));
        assert!(!is_missing_link(&json!({
            "resourceId": "999",
            "resourceLink": "",
            "resolution": 720,
            "size": 1024
        })));
        assert!(!is_missing_link(&json!({
            "resourceId": "",
            "resourceLink": "",
            "resolution": 720,
            "size": 0
        })));
    }

    #[test]
    fn test_fill_from_matches_resolution_and_size() {
        let mut row = json!({
            "resourceId": "",
            "resourceLink": "",
            "resolution": 1080,
            "size": "1500000000"
        });
        let upload = json!({
            "epTitle": "S1EP3",
            "resources": [
                {
                    "id": "res_720",
                    "resolutions": 720,
                    "size": 800000000,
                    "url": "https://cdn.example.com/720.mp4"
                },
                {
                    "id": "res_1080",
                    "resolutions": 1080,
                    "size": 1500000000,
                    "url": "https://cdn.example.com/1080.mp4"
                }
            ]
        });

        assert!(fill_from(&mut row, &upload));
        assert_eq!(row["resourceId"], "res_1080");
        assert_eq!(row["resourceLink"], "https://cdn.example.com/1080.mp4");
    }
}
