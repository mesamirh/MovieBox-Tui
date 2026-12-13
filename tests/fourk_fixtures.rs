use moviebox_tui::models::{MediaType, ProviderKind};
use moviebox_tui::providers::fourkhdhub::parser::{parse_details, parse_releases, parse_search};
use url::Url;

#[test]
fn parse_search_fixture_keeps_same_host_titled_cards() {
    let base = Url::parse("https://4khdhub.example/").unwrap();
    let items = parse_search(&base, include_str!("fixtures/fourk/search.html")).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].title, "Example Movie");
    assert_eq!(items[0].media_type, MediaType::Movie);
    assert_eq!(items[0].year.as_deref(), Some("2024"));
    assert_eq!(items[0].id.provider, ProviderKind::FourKHdHub);
    assert_eq!(items[1].title, "Example Series");
    assert_eq!(items[1].season_count, Some(3));
}

#[test]
fn parse_details_fixture_extracts_metadata_and_seasons() {
    let details = parse_details(
        "/example-series-s01-2023",
        include_str!("fixtures/fourk/details.html"),
    )
    .unwrap();
    assert_eq!(details.title, "Example Details");
    assert_eq!(details.year.as_deref(), Some("2024"));
    assert_eq!(
        details.description.as_deref(),
        Some("A fixture description for details parsing.")
    );
    assert_eq!(details.imdb_rating.as_deref(), Some("8.1"));
    assert_eq!(details.director.as_deref(), Some("Jane Director"));
    assert_eq!(
        details.poster_url.as_deref(),
        Some("https://img.example.com/details.jpg")
    );
    assert_eq!(
        details.genres,
        vec!["Action".to_string(), "Drama".to_string()]
    );
    assert_eq!(details.seasons.len(), 2);
    let s1 = details
        .seasons
        .iter()
        .find(|s| s.number == 1)
        .expect("season 1 present");
    assert_eq!(s1.episodes.len(), 2);
}

#[test]
fn parse_releases_movie_fixture_groups_duplicates_and_filters_logout() {
    let releases = parse_releases(include_str!("fixtures/fourk/releases.html"), 0, 0).unwrap();
    assert_eq!(releases.len(), 2);
    let hd = releases
        .iter()
        .find(|r| r.quality.as_deref() == Some("1080p"))
        .expect("1080p release present");
    assert_eq!(hd.mirrors.len(), 3);
    assert!(
        hd.mirrors
            .iter()
            .all(|m| !m.resolver_url.contains("logout"))
    );
    assert!(hd.size_bytes.is_some());
    let hubcloud = hd
        .mirrors
        .iter()
        .find(|m| m.resolver_url.contains("hubcloud"))
        .expect("hubcloud mirror present");
    assert!(!hubcloud.direct_file);
}

#[test]
fn parse_releases_episode_fixture_filters_other_episodes() {
    let html = include_str!("fixtures/fourk/releases.html");
    let ep2 = parse_releases(html, 1, 2).unwrap();
    assert_eq!(ep2.len(), 1);
    assert_eq!(ep2[0].episode, Some(2));
    assert_eq!(ep2[0].season, Some(1));
    let ep1 = parse_releases(html, 1, 1).unwrap();
    assert_eq!(ep1.len(), 1);
    assert_eq!(ep1[0].episode, Some(1));
}
