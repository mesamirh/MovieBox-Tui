//! Live TV: M3U playlist sources, channels and XMLTV programme guides.
//!
//! Playlist sources are stored in upstream's `tv_config.json` (shared format with the TUI)
//! and fetched/parsed by upstream's `M3UParser` (24 h cache, 15 MB limit, local files).
//! Programme guides (EPG) are new: an XMLTV document (plain or gzip) referenced by the
//! playlist's `url-tvg`/`x-tvg-url` header or configured by the user, cached for 12 hours
//! and stream-parsed so only the requested channels and time window are kept in memory.
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use quick_xml::events::Event;

use crate::core::{MovieBoxCore, is_http_url};
use crate::error::CoreError;
use crate::runtime::{run, run_blocking};

const EPG_TTL_SECS: u64 = 12 * 60 * 60;
const MAX_EPG_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;
const MAX_PROGRAMMES_PER_CHANNEL: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TvChannel {
    /// `tvg-id` when the playlist provides one (used to match the EPG), otherwise the name.
    pub id: String,
    pub name: String,
    pub logo_url: Option<String>,
    pub group: String,
    pub stream_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TvPlaylistContent {
    pub source: String,
    pub channels: Vec<TvChannel>,
    /// XMLTV guide advertised by the playlist header, if any.
    pub epg_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EpgProgramme {
    pub channel_id: String,
    pub start_epoch_secs: i64,
    pub stop_epoch_secs: i64,
    pub title: String,
    pub description: Option<String>,
}

#[uniffi::export]
impl MovieBoxCore {
    /// Configured playlist sources (remote URLs or local file paths).
    pub fn tv_playlists(&self) -> Vec<String> {
        moviebox_tui::config::load_tv_playlists()
    }

    /// Adds a playlist source and returns the updated list. Remote sources must be
    /// `http(s)`; local sources must be absolute paths to readable files.
    pub fn add_tv_playlist(&self, source: String) -> Result<Vec<String>, CoreError> {
        let source = source.trim().to_string();
        validate_playlist_source(&source)?;
        let mut playlists = moviebox_tui::config::load_tv_playlists();
        if !playlists.contains(&source) {
            playlists.push(source);
        }
        moviebox_tui::config::save_tv_playlists(&playlists)
            .map_err(|e| CoreError::from_io("Cannot save playlists", &e))?;
        Ok(playlists)
    }

    pub fn remove_tv_playlist(&self, source: String) -> Result<Vec<String>, CoreError> {
        let source = source.trim().to_string();
        let mut playlists = moviebox_tui::config::load_tv_playlists();
        playlists.retain(|p| p != &source);
        moviebox_tui::config::save_tv_playlists(&playlists)
            .map_err(|e| CoreError::from_io("Cannot save playlists", &e))?;
        if is_http_url(&source) {
            let _ = std::fs::remove_file(upstream_playlist_cache_path(&source));
        }
        Ok(playlists)
    }

    /// Channels of one playlist. Remote playlists are cached for 24 hours by upstream;
    /// `force_refresh` drops that copy first.
    pub async fn tv_channels(
        &self,
        source: String,
        force_refresh: bool,
    ) -> Result<TvPlaylistContent, CoreError> {
        let source = source.trim().to_string();
        validate_playlist_source(&source)?;
        run(async move {
            let remote = is_http_url(&source);
            if remote && force_refresh {
                let _ = tokio::fs::remove_file(upstream_playlist_cache_path(&source)).await;
            }
            let parser = moviebox_tui::providers::tv::M3UParser::new();
            let channels = parser.fetch_playlist(&source).await.map_err(|error| {
                log::warn!(
                    "playlist fetch failed: {}",
                    crate::core::redact_error(&error.to_string())
                );
                if remote {
                    CoreError::network("The playlist could not be downloaded.")
                } else {
                    CoreError::storage("The playlist file could not be read.")
                }
            })?;
            let header_path = if remote {
                upstream_playlist_cache_path(&source)
            } else {
                PathBuf::from(&source)
            };
            let epg_url = tokio::task::spawn_blocking(move || read_epg_url(&header_path))
                .await
                .ok()
                .flatten();
            Ok(TvPlaylistContent {
                channels: channels
                    .into_iter()
                    .filter(|c| is_http_url(&c.stream_url))
                    .map(|c| TvChannel {
                        id: c.id,
                        name: c.name,
                        logo_url: Some(c.logo).filter(|l| is_http_url(l)),
                        group: if c.group.trim().is_empty() {
                            "Other".to_string()
                        } else {
                            c.group
                        },
                        stream_url: c.stream_url,
                    })
                    .collect(),
                source,
                epg_url,
            })
        })
        .await
    }

    /// Programmes for `channel_ids` overlapping `[from, to)` (Unix seconds), from an XMLTV
    /// guide (plain or gzip). The guide is cached for 12 hours.
    pub async fn tv_epg(
        &self,
        epg_url: String,
        channel_ids: Vec<String>,
        from_epoch_secs: i64,
        to_epoch_secs: i64,
        force_refresh: bool,
    ) -> Result<Vec<EpgProgramme>, CoreError> {
        let epg_url = epg_url.trim().to_string();
        if !is_http_url(&epg_url) {
            return Err(CoreError::invalid(
                "The guide address must be an http(s) URL.",
            ));
        }
        if channel_ids.is_empty() || to_epoch_secs <= from_epoch_secs {
            return Ok(Vec::new());
        }
        let path = epg_cache_path(&epg_url);
        let fresh = !force_refresh
            && std::fs::metadata(&path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() < EPG_TTL_SECS);
        if !fresh {
            let (url, target) = (epg_url.clone(), path.clone());
            run(async move { download_epg(&url, &target).await }).await?;
        }
        run_blocking(move || {
            let wanted: HashSet<String> = channel_ids.into_iter().collect();
            parse_xmltv_file(&path, &wanted, from_epoch_secs, to_epoch_secs)
        })
        .await
    }
}

fn validate_playlist_source(source: &str) -> Result<(), CoreError> {
    if source.is_empty() || source.len() > 4096 {
        return Err(CoreError::invalid("Enter a playlist address."));
    }
    if is_http_url(source) {
        return url::Url::parse(source)
            .map(|_| ())
            .map_err(|_| CoreError::invalid("The playlist address is not a valid URL."));
    }
    let path = Path::new(source);
    if !path.is_absolute() {
        return Err(CoreError::invalid(
            "Use an http(s) URL or import a playlist file.",
        ));
    }
    if !path.is_file() {
        return Err(CoreError::not_found("The playlist file no longer exists."));
    }
    Ok(())
}

/// Upstream caches remote playlists as `<cache>/tv_playlists/<md5(url)>.m3u`.
fn upstream_playlist_cache_path(source: &str) -> PathBuf {
    let trimmed = source.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    moviebox_tui::config::cache_dir()
        .join("tv_playlists")
        .join(format!("{}.m3u", moviebox_tui::cache::md5_hex(trimmed)))
}

fn epg_cache_path(url: &str) -> PathBuf {
    moviebox_tui::config::cache_dir()
        .join("tv_epg")
        .join(format!("{}.xmltv", moviebox_tui::cache::md5_hex(url)))
}

/// Reads `url-tvg` / `x-tvg-url` from the `#EXTM3U` header line.
pub(crate) fn read_epg_url(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut first_line = String::new();
    BufReader::new(file.take(16 * 1024))
        .read_line(&mut first_line)
        .ok()?;
    epg_url_from_header(&first_line)
}

pub(crate) fn epg_url_from_header(line: &str) -> Option<String> {
    let line = line.trim().trim_start_matches('\u{feff}');
    if !line.starts_with("#EXTM3U") {
        return None;
    }
    for key in ["url-tvg", "x-tvg-url", "tvg-url"] {
        let needle = format!("{key}=");
        if let Some(pos) = line.find(&needle) {
            let rest = &line[pos + needle.len()..];
            let value = match rest.chars().next() {
                Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
                _ => rest.split_whitespace().next().unwrap_or(""),
            };
            // Some playlists list several guides separated by commas; use the first.
            let first = value.split(',').next().unwrap_or("").trim();
            if is_http_url(first) {
                return Some(first.to_string());
            }
        }
    }
    None
}

async fn download_epg(url: &str, target: &Path) -> Result<(), CoreError> {
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;

    let client = moviebox_tui::net::http_client_builder_base()
        .user_agent(moviebox_tui::net::APP_HTTP_USER_AGENT)
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| CoreError::internal("Could not create the HTTP client."))?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| CoreError::from_reqwest(&e))?;
    if !response.status().is_success() {
        return Err(CoreError::unavailable(format!(
            "The guide server returned HTTP {}.",
            response.status().as_u16()
        )));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_EPG_DOWNLOAD_BYTES)
    {
        return Err(CoreError::invalid("The programme guide is too large."));
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| CoreError::from_io("Cannot cache the guide", &e))?;
    }
    let partial = target.with_extension("download");
    let mut file = tokio::fs::File::create(&partial)
        .await
        .map_err(|e| CoreError::from_io("Cannot cache the guide", &e))?;
    let mut stream = response.bytes_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| CoreError::from_reqwest(&e))?;
        total += chunk.len() as u64;
        if total > MAX_EPG_DOWNLOAD_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(CoreError::invalid("The programme guide is too large."));
        }
        file.write_all(&chunk)
            .await
            .map_err(|e| CoreError::from_io("Cannot cache the guide", &e))?;
    }
    file.flush()
        .await
        .map_err(|e| CoreError::from_io("Cannot cache the guide", &e))?;
    drop(file);
    tokio::fs::rename(&partial, target)
        .await
        .map_err(|e| CoreError::from_io("Cannot cache the guide", &e))
}

/// Parses XMLTV timestamps such as `20261206123000 +0130` into Unix seconds.
pub(crate) fn parse_xmltv_time(value: &str) -> Option<i64> {
    let value = value.trim();
    let (stamp, offset) = match value.split_once(' ') {
        Some((s, o)) => (s, Some(o.trim())),
        None => (value, None),
    };
    if stamp.len() < 12 || !stamp[..12].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num = |range: std::ops::Range<usize>| stamp.get(range).and_then(|s| s.parse::<i64>().ok());
    let (year, month, day) = (num(0..4)?, num(4..6)?, num(6..8)?);
    let (hour, minute) = (num(8..10)?, num(10..12)?);
    let second = if stamp.len() >= 14 { num(12..14)? } else { 0 };
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let mut secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
    if let Some(offset) = offset.filter(|o| o.len() == 5) {
        let sign = match &offset[..1] {
            "+" => 1,
            "-" => -1,
            _ => return None,
        };
        let oh: i64 = offset[1..3].parse().ok()?;
        let om: i64 = offset[3..5].parse().ok()?;
        secs -= sign * (oh * 3_600 + om * 60);
    }
    Some(secs)
}

/// Predefined XML entities and numeric character references.
fn resolve_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_xmltv_file(
    path: &Path,
    wanted: &HashSet<String>,
    from: i64,
    to: i64,
) -> Result<Vec<EpgProgramme>, CoreError> {
    let mut file =
        std::fs::File::open(path).map_err(|e| CoreError::from_io("Cannot read the guide", &e))?;
    let mut magic = [0u8; 2];
    let is_gzip = file.read_exact(&mut magic).is_ok() && magic == [0x1f, 0x8b];
    let file =
        std::fs::File::open(path).map_err(|e| CoreError::from_io("Cannot read the guide", &e))?;
    let reader: Box<dyn BufRead> = if is_gzip {
        Box::new(BufReader::new(flate2::read::MultiGzDecoder::new(
            BufReader::new(file),
        )))
    } else {
        Box::new(BufReader::new(file))
    };
    parse_xmltv(reader, wanted, from, to)
}

pub(crate) fn parse_xmltv(
    input: impl BufRead,
    wanted: &HashSet<String>,
    from: i64,
    to: i64,
) -> Result<Vec<EpgProgramme>, CoreError> {
    let mut reader = quick_xml::Reader::from_reader(input);
    let mut buf = Vec::new();
    let mut out: Vec<EpgProgramme> = Vec::new();
    let mut per_channel: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut current: Option<EpgProgramme> = None;
    let mut field: Option<&'static str> = None;
    let mut text = String::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| CoreError::Parsing {
                detail: format!("The programme guide is not valid XMLTV ({e})."),
            })?;
        match event {
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == b"programme" => {
                let attr = |name: &[u8]| {
                    tag.attributes().flatten().find_map(|a| {
                        (a.key.local_name().as_ref() == name)
                            .then(|| a.unescape_value().ok().map(|v| v.into_owned()))
                            .flatten()
                    })
                };
                let channel = attr(b"channel").unwrap_or_default();
                let start = attr(b"start").and_then(|s| parse_xmltv_time(&s));
                let stop = attr(b"stop").and_then(|s| parse_xmltv_time(&s));
                current = match (start, stop) {
                    (Some(start), Some(stop))
                        if wanted.contains(&channel)
                            && stop > from
                            && start < to
                            && stop > start =>
                    {
                        Some(EpgProgramme {
                            channel_id: channel,
                            start_epoch_secs: start,
                            stop_epoch_secs: stop,
                            title: String::new(),
                            description: None,
                        })
                    }
                    _ => None,
                };
            }
            Event::Start(tag) if current.is_some() => {
                field = match tag.local_name().as_ref() {
                    b"title" => Some("title"),
                    b"desc" => Some("desc"),
                    _ => None,
                };
                text.clear();
            }
            Event::Text(piece) if field.is_some() => {
                text.push_str(&piece.decode().unwrap_or_default());
            }
            Event::CData(piece) if field.is_some() => {
                text.push_str(&String::from_utf8_lossy(&piece));
            }
            Event::GeneralRef(entity) if field.is_some() => {
                let name = entity.decode().unwrap_or_default();
                if let Some(resolved) = resolve_entity(&name) {
                    text.push(resolved);
                }
            }
            Event::End(tag) => match tag.local_name().as_ref() {
                b"title" | b"desc" => {
                    if let (Some(programme), Some(name)) = (current.as_mut(), field.take()) {
                        let value = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        match name {
                            "title" if programme.title.is_empty() => programme.title = value,
                            "desc" if programme.description.is_none() && !value.is_empty() => {
                                programme.description = Some(value.chars().take(600).collect())
                            }
                            _ => {}
                        }
                    }
                    text.clear();
                }
                b"programme" => {
                    if let Some(programme) = current.take() {
                        let count = per_channel.entry(programme.channel_id.clone()).or_insert(0);
                        if *count < MAX_PROGRAMMES_PER_CHANNEL && !programme.title.trim().is_empty()
                        {
                            *count += 1;
                            out.push(programme);
                        }
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out.sort_by(|a, b| {
        a.channel_id
            .cmp(&b.channel_id)
            .then(a.start_epoch_secs.cmp(&b.start_epoch_secs))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xmltv_times_respect_offsets() {
        assert_eq!(parse_xmltv_time("19700101000000 +0000"), Some(0));
        assert_eq!(
            parse_xmltv_time("20240229120000 +0000"),
            Some(1_709_208_000)
        );
        assert_eq!(
            parse_xmltv_time("20240229133000 +0130"),
            Some(1_709_208_000)
        );
        assert_eq!(
            parse_xmltv_time("20240229103000 -0130"),
            Some(1_709_208_000)
        );
        assert_eq!(parse_xmltv_time("202402291200"), Some(1_709_208_000));
        assert_eq!(parse_xmltv_time("garbage"), None);
        assert_eq!(parse_xmltv_time("20241399000000 +0000"), None);
    }

    #[test]
    fn epg_url_is_read_from_the_playlist_header() {
        assert_eq!(
            epg_url_from_header(
                "#EXTM3U url-tvg=\"https://epg.example/guide.xml.gz\" refresh=\"3600\""
            ),
            Some("https://epg.example/guide.xml.gz".to_string())
        );
        assert_eq!(
            epg_url_from_header(
                "\u{feff}#EXTM3U x-tvg-url='https://a.example/1.xml,https://b.example/2.xml'"
            ),
            Some("https://a.example/1.xml".to_string())
        );
        assert_eq!(epg_url_from_header("#EXTM3U"), None);
        assert_eq!(
            epg_url_from_header("#EXTM3U url-tvg=\"file:///etc/passwd\""),
            None
        );
        assert_eq!(epg_url_from_header("#EXTINF:-1,Channel"), None);
    }

    const GUIDE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="news.example"><display-name>News</display-name></channel>
  <programme start="20261206100000 +0000" stop="20261206110000 +0000" channel="news.example">
    <title lang="en">Morning &amp; Noon</title><desc>Headlines</desc>
  </programme>
  <programme start="20261206110000 +0000" stop="20261206120000 +0000" channel="news.example">
    <title>Midday &#8212; Live</title>
  </programme>
  <programme start="20261206100000 +0000" stop="20261206110000 +0000" channel="other.example">
    <title>Ignored channel</title>
  </programme>
  <programme start="20261205100000 +0000" stop="20261205110000 +0000" channel="news.example">
    <title>Yesterday</title>
  </programme>
</tv>"#;

    #[test]
    fn xmltv_parsing_filters_channels_and_window() {
        let wanted: HashSet<String> = ["news.example".to_string()].into_iter().collect();
        let from = parse_xmltv_time("20261206000000 +0000").unwrap();
        let to = parse_xmltv_time("20261207000000 +0000").unwrap();
        let programmes = parse_xmltv(GUIDE.as_bytes(), &wanted, from, to).unwrap();
        let titles: Vec<&str> = programmes.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, vec!["Morning & Noon", "Midday \u{2014} Live"]);
        assert_eq!(programmes[0].description.as_deref(), Some("Headlines"));
        assert_eq!(
            programmes[0].stop_epoch_secs - programmes[0].start_epoch_secs,
            3_600
        );
    }

    #[test]
    fn gzip_guides_are_supported() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("guide.xmltv");
        let mut encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&path).unwrap(),
            flate2::Compression::fast(),
        );
        encoder.write_all(GUIDE.as_bytes()).unwrap();
        encoder.finish().unwrap();
        let wanted: HashSet<String> = ["news.example".to_string()].into_iter().collect();
        let programmes = parse_xmltv_file(&path, &wanted, 0, i64::MAX).unwrap();
        assert_eq!(programmes.len(), 3);
    }

    #[test]
    fn invalid_sources_are_rejected() {
        assert!(validate_playlist_source("").is_err());
        assert!(validate_playlist_source("relative/path.m3u").is_err());
        assert!(validate_playlist_source("/definitely/not/here.m3u").is_err());
        assert!(validate_playlist_source("https://example.com/list.m3u").is_ok());
        assert!(validate_playlist_source("ftp://example.com/list.m3u").is_err());
    }
}
