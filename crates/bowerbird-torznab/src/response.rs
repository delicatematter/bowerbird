use std::collections::BTreeMap;

use bowerbird_core::id::{IndexerId, ReleaseId};
use bowerbird_core::title::imdb_id;
use bowerbird_core::{Access, DownloadLink, ExternalIds, Release};
use jiff::fmt::rfc2822::DateTimeParser;
use roxmltree::Node;

use crate::document::{self, child_text, children};
use crate::torznab_error::TorznabError;

static DATE_PARSER: DateTimeParser = DateTimeParser::new();

/// The Releases in one Torznab response, a search's or a Feed page's. `categories` maps
/// the Indexer's category numbers to Newznab ones. Each of `access`'s values in
/// a link is marked. An item with no title or no link is skipped.
pub fn parse_releases(
    xml: &str,
    indexer_id: &IndexerId,
    categories: &BTreeMap<u32, u32>,
    access: &Access,
) -> Result<Vec<Release>, TorznabError> {
    let document = document::parse(xml)?;
    let root = document::root(&document, "rss")?;
    let items = children(root, "channel").flat_map(|channel| children(channel, "item"));
    let mut releases = Vec::new();
    for item in items {
        match parse_item(item, indexer_id, categories, access) {
            Some(release) => releases.push(release),
            None => tracing::debug!(%indexer_id, "skipped a Torznab item with no title or link"),
        }
    }
    Ok(releases)
}

fn parse_item(
    item: Node<'_, '_>,
    indexer_id: &IndexerId,
    category_map: &BTreeMap<u32, u32>,
    access: &Access,
) -> Option<Release> {
    // `torznab:attr`, or `newznab:attr` from a Newznab-flavoured Indexer.
    let attrs: Vec<(&str, &str)> = children(item, "attr")
        .filter_map(|attr| Some((attr.attribute("name")?, attr.attribute("value")?.trim())))
        .collect();
    let attr = |name: &str| {
        attrs
            .iter()
            .find(|(key, value)| *key == name && !value.is_empty())
            .map(|(_, value)| *value)
    };
    let enclosure = children(item, "enclosure").next();
    let guid = child_text(item, "guid");

    let name = child_text(item, "title")?.to_owned();
    let link = enclosure
        .and_then(|enclosure| enclosure.attribute("url"))
        .filter(|url| !url.is_empty())
        .or_else(|| child_text(item, "link"))
        .or_else(|| attr("magneturl"))
        .or_else(|| guid.filter(|guid| guid.starts_with("magnet:")))?;

    let bytes = child_text(item, "size")
        .or_else(|| attr("size"))
        .or_else(|| enclosure.and_then(|enclosure| enclosure.attribute("length")))
        .and_then(|size| size.parse::<u64>().ok())
        .filter(|&size| size > 0);

    let category_attrs = attrs
        .iter()
        .filter(|(key, _)| *key == "category")
        .map(|(_, value)| *value);
    let category_elements = children(item, "category").filter_map(|category| category.text());
    let mut categories: Vec<u32> = Vec::new();
    for raw in category_attrs.chain(category_elements) {
        if let Ok(number) = raw.trim().parse::<u32>() {
            let number = category_map.get(&number).copied().unwrap_or(number);
            if !categories.contains(&number) {
                categories.push(number);
            }
        }
    }

    Some(Release {
        id: ReleaseId::of(indexer_id, &name),
        indexer_id: indexer_id.clone(),
        name,
        link: DownloadLink::marked(link, access),
        bytes,
        seeders: attr("seeders").and_then(|value| value.parse().ok()),
        peers: attr("peers").and_then(|value| value.parse().ok()),
        published_at: child_text(item, "pubDate")
            .and_then(|date| DATE_PARSER.parse_timestamp(date).ok())
            .map(|timestamp| timestamp.to_string()),
        categories,
        ids: ExternalIds {
            tmdb_id: attr("tmdbid")
                .and_then(|value| value.parse().ok())
                .filter(|&id| id > 0),
            imdb_id: attr("imdbid").or_else(|| attr("imdb")).and_then(imdb_id),
            tvdb_id: attr("tvdbid")
                .and_then(|value| value.parse().ok())
                .filter(|&id| id > 0),
        },
        info_url: child_text(item, "comments")
            .or_else(|| guid.filter(|guid| guid.starts_with("http")))
            .map(|url| access.mark(url)),
        info_hash: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn releases(xml: &str, categories: &BTreeMap<u32, u32>) -> Vec<Release> {
        let access = Access::default().with("api_key", "FIXTUREKEY");
        parse_releases(xml, &IndexerId::new("test"), categories, &access).unwrap()
    }

    #[test]
    fn prowlarr_search() {
        let remap = BTreeMap::from([(100001, 2040)]);
        let releases = releases(include_str!("../fixtures/prowlarr_search.xml"), &remap);
        assert_eq!(releases.len(), 3);

        let first = &releases[0];
        assert_eq!(first.indexer_id.as_str(), "test");
        assert_eq!(first.name, "The Matrix 1999 1080p BluRay x264-GROUP");
        assert_eq!(
            first.link.as_str(),
            "http://prowlarr:9696/1/download?apikey=⟦access:api_key⟧&link=abc&file=The+Matrix",
            "the key is a marker"
        );
        assert_eq!(first.bytes, Some(10_737_418_240));
        assert_eq!(first.seeders, Some(250));
        assert_eq!(first.peers, Some(262));
        assert_eq!(first.published_at.as_deref(), Some("2024-12-06T18:43:40Z"));
        assert_eq!(first.categories, [2000, 2040], "remapped and deduplicated");
        assert_eq!(first.ids.imdb_id.as_deref(), Some("tt0133093"));
        assert_eq!(first.ids.tmdb_id, Some(603));
        assert_eq!(
            first.info_url.as_deref(),
            Some("https://tracker.example/torrent/1001")
        );

        assert_eq!(
            releases[1].published_at.as_deref(),
            Some("2024-12-07T14:00:00Z"),
            "offset converted to UTC"
        );
        assert_eq!(releases[1].ids.imdb_id, None);

        let third = &releases[2];
        assert_eq!(third.bytes, None, "a zero length is unknown");
        assert_eq!(third.published_at, None, "a bad date is dropped");
        assert_eq!((third.seeders, third.peers), (None, None));
        assert_eq!(
            third.info_url.as_deref(),
            Some("https://tracker.example/torrent/1003"),
            "the guid when there are no comments"
        );
    }

    #[test]
    fn jackett_search() {
        let releases = releases(
            include_str!("../fixtures/jackett_search.xml"),
            &BTreeMap::new(),
        );
        assert_eq!(releases.len(), 2);

        let magnet = &releases[0];
        assert!(
            magnet.link.as_str().starts_with("magnet:?xt=urn:btih:89ab"),
            "falls back to the magnet"
        );
        assert_eq!(magnet.bytes, Some(8_589_934_592), "size from the attr");
        assert_eq!(magnet.ids.imdb_id.as_deref(), Some("tt2543164"));
        assert_eq!(magnet.categories, [2040]);

        let torrent = &releases[1];
        assert!(
            torrent.link.as_str().starts_with("http://jackett:9117/dl/"),
            "{:?}",
            torrent.link.as_str()
        );
        assert_eq!(torrent.ids.imdb_id, None, "imdb 0 is unknown");
        assert_eq!(torrent.seeders, Some(0));
        assert_eq!(torrent.categories, [2000, 2045]);
        assert_eq!(
            torrent.published_at.as_deref(),
            Some("2017-02-15T07:00:00Z")
        );
    }

    /// Release id rule C keeps every id a Torznab Indexer ever stored: no `site_id`, so
    /// the hash is the Indexer and the name, as before.
    #[test]
    fn every_fixture_keeps_its_release_ids() {
        let cases = [
            (
                include_str!("../fixtures/prowlarr_search.xml"),
                vec![
                    "release_jf9PaLXpdqCcyuOqV",
                    "release_maEYHwlZBF7hdyC7r",
                    "release_MuoSJ68DvoChUDn0b",
                ],
            ),
            (
                include_str!("../fixtures/jackett_search.xml"),
                vec!["release_jBubm1s87vyidueqB", "release_98PgCpk2suv5JxLHH"],
            ),
        ];
        for (fixture, pinned) in cases {
            let ids: Vec<String> = releases(fixture, &BTreeMap::new())
                .into_iter()
                .map(|release| release.id.to_string())
                .collect();
            assert_eq!(ids, pinned, "{fixture}");
        }
    }

    #[test]
    fn items_without_title_or_link_are_skipped() {
        let xml = r#"<rss><channel>
            <item><title>No link</title></item>
            <item><link>http://x/1</link></item>
            <item><title>Kept</title><link>http://x/2</link></item>
        </channel></rss>"#;
        let names: Vec<String> = releases(xml, &BTreeMap::new())
            .into_iter()
            .map(|release| release.name)
            .collect();
        assert_eq!(names, ["Kept"]);
    }

    #[test]
    fn newznab_attrs_and_doctype() {
        let xml = r#"<?xml version="1.0"?>
            <!DOCTYPE rss>
            <rss xmlns:newznab="http://www.newznab.com/DTD/2010/feeds/attributes/"><channel>
            <item><title>A</title><link>http://x/1</link>
            <newznab:attr name="seeders" value="5"/><newznab:attr name="category" value="2030"/>
            </item></channel></rss>"#;
        let releases = releases(xml, &BTreeMap::new());
        assert_eq!(releases[0].seeders, Some(5));
        assert_eq!(releases[0].categories, [2030]);
    }

    #[test]
    fn empty_response() {
        let xml = "<rss><channel><title>Prowlarr</title></channel></rss>";
        assert!(
            releases(xml, &BTreeMap::new()).is_empty(),
            "no items, no Releases"
        );
    }

    #[test]
    fn imdb_ids() {
        let cases = [
            ("tt0133093", Some("tt0133093")),
            ("0133093", Some("tt0133093")),
            ("133093", Some("tt0133093")),
            ("tt10872600", Some("tt10872600")),
            (" 2543164 ", Some("tt2543164")),
            ("0", None),
            ("tt", None),
            ("", None),
            ("tt12ab", None),
            ("-5", None),
        ];
        for (raw, expected) in cases {
            assert_eq!(imdb_id(raw).as_deref(), expected, "{raw:?}");
        }
    }
}
