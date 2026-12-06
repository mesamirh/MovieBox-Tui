//! Developer exploration tool: prints the *shape* of live provider responses.
//! Never prints header values, cookies or signed query strings.
use moviebox_tui::providers::{Provider, ReleaseProvider};

fn redact(url: &str) -> String {
    moviebox_tui::logging::sanitize_url(url)
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("home");
    let service = moviebox_tui::service::MovieBoxService::new();
    match mode {
        "home" => {
            let tab = args.get(2).cloned().unwrap_or_default();
            let json = service
                .client
                .get_homepage(&tab, 1)
                .await
                .expect("homepage");
            let groups = json
                .get("items")
                .and_then(|v| v.as_array())
                .or_else(|| json.as_array())
                .cloned()
                .unwrap_or_default();
            println!(
                "top-level keys: {:?}",
                json.as_object().map(|o| o.keys().collect::<Vec<_>>())
            );
            for g in groups.iter() {
                let keys: Vec<_> = g
                    .as_object()
                    .map(|o| o.keys().cloned().collect())
                    .unwrap_or_default();
                let title = g.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let typ = g.get("type").and_then(|v| v.as_str()).unwrap_or("");
                let n_sub = g
                    .get("subjects")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                let n_ban = g
                    .get("banner")
                    .and_then(|b| b.get("banners"))
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                let n_cus = g
                    .get("customData")
                    .and_then(|b| b.get("items"))
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                println!(
                    "group type={typ:?} title={title:?} subjects={n_sub} banners={n_ban} custom={n_cus} keys={keys:?}"
                );
            }
            if let Some(tabs) = json.get("tabs").or_else(|| json.get("tabList")) {
                println!(
                    "tabs: {}",
                    serde_json::to_string(tabs)
                        .unwrap_or_default()
                        .chars()
                        .take(800)
                        .collect::<String>()
                );
            }
        }
        "rawhome" => {
            let tab = args.get(2).cloned().unwrap_or_default();
            let json = service
                .client
                .get_homepage(&tab, 1)
                .await
                .expect("homepage");
            let s = serde_json::to_string_pretty(&json).unwrap_or_default();
            if args.get(3).map(String::as_str) == Some("full") {
                println!("{s}");
            } else {
                println!("{}", s.chars().take(6000).collect::<String>());
            }
        }
        "search" => {
            let provider =
                moviebox_tui::providers::ProviderKind::parse(&args[2]).expect("provider");
            let items = service.search_typed(provider, &args[3], 1).await;
            match items {
                Ok(items) => {
                    for i in items.iter().take(12) {
                        println!(
                            "{:?} id={} {:?} year={:?} seasons={:?} poster={}",
                            i.media_type,
                            i.id.value,
                            i.title,
                            i.year,
                            i.season_count,
                            i.poster_url.is_some()
                        );
                    }
                }
                Err(e) => println!("ERR {e:?}"),
            }
        }
        "streams" => {
            let provider =
                moviebox_tui::providers::ProviderKind::parse(&args[2]).expect("provider");
            let id = &args[3];
            let se: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
            let ep: usize = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
            let details = service.details_typed(provider, id).await;
            match &details {
                Ok(d) => println!(
                    "details: {:?} type={:?} year={:?} seasons={} dubs={} genres={:?} dur={:?}",
                    d.title,
                    d.media_type,
                    d.year,
                    d.seasons.len(),
                    d.dubs.len(),
                    d.genres,
                    d.duration
                ),
                Err(e) => println!("details ERR {e:?}"),
            }
            let releases = match provider {
                moviebox_tui::providers::ProviderKind::MovieBox => {
                    service.client.episode_streams(id, se, ep).await
                }
                moviebox_tui::providers::ProviderKind::FourKHdHub => {
                    match service.fourk_client.as_ref() {
                        Some(c) => ReleaseProvider::episode_streams(c, id, se, ep).await,
                        None => Err("no 4k".into()),
                    }
                }
                moviebox_tui::providers::ProviderKind::Dramachi => {
                    ReleaseProvider::episode_streams(&service.dramachi_client, id, se, ep).await
                }
                _ => Err("unsupported in explore".into()),
            };
            match releases {
                Ok(rels) => {
                    for r in &rels {
                        let m = r.mirrors.first();
                        let hdr_names: Vec<String> = m
                            .map(|m| m.headers.iter().map(|(k, _)| k.clone()).collect())
                            .unwrap_or_default();
                        println!(
                            "release q={:?} codec={:?} lang={:?} size={:?} se={:?} ep={:?} rid={:?} mirrors={} file={:?}\n   url={} dash={} direct_file={:?} headers={:?}",
                            r.quality,
                            r.codec,
                            r.language,
                            r.size_bytes,
                            r.season,
                            r.episode,
                            r.resource_id,
                            r.mirrors.len(),
                            r.filename,
                            m.map(|m| redact(&m.resolver_url)).unwrap_or_default(),
                            m.map(|m| moviebox_tui::player::is_dash_url(&m.resolver_url))
                                .unwrap_or(false),
                            m.map(|m| m.direct_file),
                            hdr_names
                        );
                    }
                    let pick_dash = std::env::var("PICK_DASH").is_ok();
                    let chosen = if pick_dash {
                        rels.iter().find(|r| {
                            r.mirrors
                                .first()
                                .is_some_and(|m| moviebox_tui::player::is_dash_url(&m.resolver_url))
                        })
                    } else {
                        rels.first()
                    };
                    if let Some(m) = chosen.and_then(|r| r.mirrors.first()) {
                        {
                            let mut req = service.client.http_client().get(&m.resolver_url);
                            for (k, v) in &m.headers {
                                req = req.header(k, v);
                            }
                            match req.send().await {
                                Ok(resp) => {
                                    println!(
                                        "GET first mirror -> HTTP {} ct={:?} len={:?}",
                                        resp.status(),
                                        resp.headers().get("content-type"),
                                        resp.content_length()
                                    );
                                    if moviebox_tui::player::is_dash_url(&m.resolver_url) {
                                        let body = resp.text().await.unwrap_or_default();
                                        let redacted = body
                                            .split('\n')
                                            .map(|l| {
                                                if l.contains("Policy=") || l.contains("Signature=")
                                                {
                                                    "[redacted signed line]"
                                                } else {
                                                    l
                                                }
                                            })
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        println!(
                                            "--- MPD (first 4000 chars) ---\n{}",
                                            redacted.chars().take(4000).collect::<String>()
                                        );
                                    }
                                }
                                Err(e) => println!(
                                    "GET first mirror ERR: {e} | connect={} timeout={} source={:?}",
                                    e.is_connect(),
                                    e.is_timeout(),
                                    std::error::Error::source(&e).map(|s| s.to_string())
                                ),
                            }
                        }
                    }
                }
                Err(e) => println!("streams ERR {e:?}"),
            }
        }
        _ => println!("usage: explore home|rawhome|search <prov> <q>|streams <prov> <id> [se ep]"),
    }
    let _ = Provider::capabilities(&service.client);
}
