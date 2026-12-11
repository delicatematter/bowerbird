use roxmltree::Node;
use schemars::JsonSchema;
use serde::Serialize;

use crate::document::{self, children};
use crate::torznab_error::TorznabError;

/// What an Indexer's `t=caps` says it can do. Each search mode is `None` when the Indexer
/// does not offer it, else the parameters it takes (`q`, `imdbid`, `tmdbid`, …).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Capabilities {
    pub search: Option<Vec<String>>,
    pub movie_search: Option<Vec<String>>,
    pub tv_search: Option<Vec<String>>,
    /// Most results one page may hold.
    pub limit_max: Option<u32>,
    /// Categories and subcategories in one list.
    pub categories: Vec<Category>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Category {
    pub id: u32,
    pub name: String,
}

pub fn parse_capabilities(xml: &str) -> Result<Capabilities, TorznabError> {
    let document = document::parse(xml)?;
    let root = document::root(&document, "caps")?;
    let mut capabilities = Capabilities {
        limit_max: children(root, "limits")
            .next()
            .and_then(|limits| limits.attribute("max"))
            .and_then(|max| max.parse().ok()),
        ..Capabilities::default()
    };
    for searching in children(root, "searching") {
        for mode in searching.children().filter(Node::is_element) {
            let slot = match mode.tag_name().name() {
                "search" => &mut capabilities.search,
                "movie-search" => &mut capabilities.movie_search,
                "tv-search" => &mut capabilities.tv_search,
                _ => continue,
            };
            *slot = search_params(mode);
        }
    }
    for list in children(root, "categories") {
        for category in children(list, "category") {
            capabilities.categories.extend(parse_category(category));
            let subcategories = children(category, "subcat").filter_map(parse_category);
            capabilities.categories.extend(subcategories);
        }
    }
    Ok(capabilities)
}

fn search_params(mode: Node<'_, '_>) -> Option<Vec<String>> {
    if mode.attribute("available") != Some("yes") {
        return None;
    }
    let params: Vec<String> = mode
        .attribute("supportedParams")
        .unwrap_or("q")
        .split(',')
        .map(|param| param.trim().to_ascii_lowercase())
        .filter(|param| !param.is_empty())
        .collect();
    Some(params)
}

fn parse_category(node: Node<'_, '_>) -> Option<Category> {
    Some(Category {
        id: node.attribute("id")?.parse().ok()?,
        name: node.attribute("name").unwrap_or_default().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(params: &[&str]) -> Option<Vec<String>> {
        Some(params.iter().map(|param| (*param).to_owned()).collect())
    }

    #[test]
    fn prowlarr_caps() {
        let caps = parse_capabilities(include_str!("../fixtures/prowlarr_caps.xml")).unwrap();
        assert_eq!(caps.search, strings(&["q"]));
        assert_eq!(caps.movie_search, strings(&["q", "imdbid", "tmdbid"]));
        assert_eq!(
            caps.tv_search,
            strings(&["q", "season", "ep", "imdbid", "tvdbid", "tmdbid"])
        );
        assert_eq!(caps.limit_max, Some(100));
        let ids: Vec<u32> = caps.categories.iter().map(|c| c.id).collect();
        assert_eq!(ids, [2000, 2040, 2045, 5000, 5040, 5070, 100001]);
        assert_eq!(caps.categories[2].name, "Movies/UHD");
    }

    #[test]
    fn modes() {
        let cases: &[(&str, &str, Option<Vec<String>>)] = &[
            (
                "unavailable",
                r#"<movie-search available="no" supportedParams="q"/>"#,
                None,
            ),
            (
                "no params means q",
                r#"<movie-search available="yes"/>"#,
                strings(&["q"]),
            ),
            (
                "spaces and case",
                r#"<movie-search available="yes" supportedParams="q, IMDBid ,"/>"#,
                strings(&["q", "imdbid"]),
            ),
        ];
        for (case, mode, expected) in cases {
            let xml = format!("<caps><searching>{mode}</searching></caps>");
            let caps = parse_capabilities(&xml).unwrap();
            assert_eq!(&caps.movie_search, expected, "{case}");
        }
    }

    #[test]
    fn error_document_is_refused() {
        let xml = r#"<?xml version="1.0"?><error code="100" description="Invalid API Key"/>"#;
        let error = parse_capabilities(xml).unwrap_err();
        assert!(
            matches!(&error, TorznabError::Refused { code: 100, description } if description == "Invalid API Key"),
            "{error:?}"
        );
    }

    #[test]
    fn html_is_not_torznab() {
        let error = parse_capabilities("<html><body>login</body></html>").unwrap_err();
        assert!(
            matches!(&error, TorznabError::UnexpectedRoot(root) if root == "html"),
            "{error:?}"
        );
        assert!(
            matches!(parse_capabilities("not xml"), Err(TorznabError::Xml(_))),
            "garbage is an XML error"
        );
    }
}
