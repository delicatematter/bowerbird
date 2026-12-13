//! What an Indexer script can call. All pure: none reads a file, the network or the
//! clock, and the zone database is compiled in, so a script's output depends on its input
//! alone.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use bowerbird_core::{SecretMarker, percent_encode_marked};
use jiff::fmt::rfc2822::DateTimeParser;
use jiff::tz::TimeZone;
use regex::{Regex, RegexBuilder};
use rhai::{Array, Dynamic, Engine, EvalAltResult, Map};

type Answer = Result<Dynamic, Box<EvalAltResult>>;

/// Registers every Indexer host function on `engine`, before the host is shared.
pub fn register_host_functions(engine: &mut Engine) {
    engine
        .register_fn("parse_json", parse_json)
        .register_fn("json", |response: Map| parse_json(&body(&response)?))
        .register_fn("parse_xml", parse_xml)
        .register_fn("xml", |response: Map| parse_xml(&body(&response)?))
        .register_fn("parse_html", |text: &str| crate::html::parse_html(text))
        .register_fn("html", |response: Map| {
            crate::html::parse_html(&body(&response)?)
        })
        .register_fn("from_unix", from_unix)
        .register_fn("date", date)
        .register_fn("date", date_in)
        .register_fn("rfc2822", rfc2822)
        .register_fn("size", size)
        .register_fn("regex_match", regex_match)
        .register_fn("regex_captures", regex_captures)
        .register_fn("url", |base: &str, path: &str| url(base, path, &Map::new()))
        .register_fn("url", |base: &str, path: &str, query: Map| {
            url(base, path, &query)
        })
        .register_fn("url_encode", |text: &str| percent_encode_marked(text))
        .register_fn("episode_tag", episode_tag)
        .register_fn("imdb_number", imdb_number)
        .register_fn("access", |name: &str| SecretMarker::new(name).to_string())
        .register_fn("signed_out", |message: &str| failure("signed_out", message))
        .register_fn("site_said", |message: &str| failure("site_said", message))
        .register_fn("changed", |message: &str| failure("changed", message))
        .register_fn("challenge", |message: &str| failure("challenge", message));
    register_xml(engine);
    crate::html::register_html(engine);
}

fn error(message: impl Into<String>) -> Box<EvalAltResult> {
    message.into().into()
}

fn body(response: &Map) -> Result<String, Box<EvalAltResult>> {
    response
        .get("body")
        .and_then(|body| body.clone().into_string().ok())
        .ok_or_else(|| error("the response has no body"))
}

fn parse_json(text: &str) -> Answer {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| error(format!("not JSON: {e}")))?;
    rhai::serde::to_dynamic(value)
}

/// A typed failure for `throw`: the host reads `failure` back off the thrown value.
fn failure(kind: &str, message: &str) -> Map {
    let mut map = Map::new();
    map.insert("failure".into(), kind.into());
    map.insert("message".into(), message.into());
    map
}

fn from_unix(seconds: i64) -> Dynamic {
    jiff::Timestamp::from_second(seconds).map_or(Dynamic::UNIT, |at| at.to_string().into())
}

/// `text` read by a strftime `format`; without an offset in it, the time is UTC. Text it
/// cannot read comes back as it is, so the contract drops the Listing naming the value.
fn date(text: &str, format: &str) -> Dynamic {
    read_date(text, format, &TimeZone::UTC)
}

/// As `date`, but a time without an offset is in the IANA `zone`.
fn date_in(text: &str, format: &str, zone: &str) -> Answer {
    let zone = jiff::tz::db()
        .get(zone)
        .map_err(|e| error(format!("date: {e}")))?;
    Ok(read_date(text, format, &zone))
}

fn read_date(text: &str, format: &str, zone: &TimeZone) -> Dynamic {
    let Ok(parsed) = jiff::fmt::strtime::parse(format, text) else {
        return text.into();
    };
    let at = parsed.to_timestamp().or_else(|_| {
        parsed
            .to_datetime()
            .and_then(|datetime| zone.to_ambiguous_timestamp(datetime).compatible())
    });
    at.map_or_else(|_| text.into(), |at| at.to_string().into())
}

static RFC2822: DateTimeParser = DateTimeParser::new();

/// As `date`, text it cannot read comes back as it is.
fn rfc2822(text: &str) -> Dynamic {
    RFC2822
        .parse_timestamp(text.trim())
        .map_or_else(|_| text.into(), |at| at.to_string().into())
}

/// Bytes in `1.4 GiB`, `700 MB`, `1,4 Go` or `123456`. KB, MB, GB, TB (and Ko, Mo...) are
/// powers of 1000; KiB, MiB, GiB, TiB powers of 1024.
fn size(text: &str) -> Dynamic {
    parse_size(text).map_or(Dynamic::UNIT, Dynamic::from_int)
}

fn parse_size(text: &str) -> Option<i64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.replace(',', ".").parse().ok()?;
    let multiplier: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" | "o" | "bytes" => 1.0,
        "kb" | "ko" => 1e3,
        "mb" | "mo" => 1e6,
        "gb" | "go" => 1e9,
        "tb" | "to" => 1e12,
        "kib" => 1024.0,
        "mib" => 1024.0 * 1024.0,
        "gib" => 1024.0 * 1024.0 * 1024.0,
        "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let bytes = (number * multiplier).round();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "bounded to i64's range just before"
    )]
    (bytes.is_finite() && bytes >= 0.0 && bytes < i64::MAX as f64).then_some(bytes as i64)
}

/// Compiled once per pattern: a script calls these per row.
static PATTERNS: LazyLock<Mutex<HashMap<String, Arc<Regex>>>> = LazyLock::new(Mutex::default);

/// A script's patterns are few; this only stops one built from data from growing forever.
const MAX_PATTERNS: usize = 256;

fn pattern(pattern: &str) -> Result<Arc<Regex>, Box<EvalAltResult>> {
    let compile = || {
        RegexBuilder::new(pattern)
            .size_limit(1 << 20)
            .build()
            .map(Arc::new)
            .map_err(|e| error(format!("bad regex: {e}")))
    };
    // A poisoned cache is skipped, never read.
    let Ok(mut cache) = PATTERNS.lock() else {
        return compile();
    };
    if let Some(found) = cache.get(pattern) {
        return Ok(Arc::clone(found));
    }
    let compiled = compile()?;
    if cache.len() >= MAX_PATTERNS {
        cache.clear();
    }
    cache.insert(pattern.to_owned(), Arc::clone(&compiled));
    Ok(compiled)
}

fn regex_match(text: &str, regex: &str) -> Result<bool, Box<EvalAltResult>> {
    Ok(pattern(regex)?.is_match(text))
}

/// The groups of the first match, whole match first, `()` for a group that took no part;
/// `()` for no match.
fn regex_captures(text: &str, regex: &str) -> Answer {
    let regex = pattern(regex)?;
    let Some(captures) = regex.captures(text) else {
        return Ok(Dynamic::UNIT);
    };
    let groups: Array = captures
        .iter()
        .map(|group| group.map_or(Dynamic::UNIT, |m| m.as_str().into()))
        .collect();
    Ok(groups.into())
}

/// `base` and `path` joined by one `/`, then `query` percent-encoded. Built by hand, not by
/// `url::Url`, which would encode a Secret marker past recognition; markers are kept and
/// filled encoded.
fn url(base: &str, path: &str, query: &Map) -> String {
    let mut out = match (base.ends_with('/'), path.starts_with('/')) {
        (true, true) => format!("{base}{}", &path[1..]),
        (false, false) if !path.is_empty() => format!("{base}/{path}"),
        _ => format!("{base}{path}"),
    };
    let mut separator = if out.contains('?') { '&' } else { '?' };
    for (key, value) in query {
        if value.is_unit() {
            continue;
        }
        out.push(separator);
        out.push_str(&percent_encode_marked(key));
        out.push('=');
        out.push_str(&percent_encode_marked(&value.to_string()));
        separator = '&';
    }
    out
}

/// How a release name writes the Part searched for: `S02E05`, `S02`, `2024 03 05` for a
/// daily show, `03` for an anime's absolute number; `()` for a film.
fn episode_tag(query: Map) -> Dynamic {
    let int = |key: &str| query.get(key).and_then(|value| value.as_int().ok());
    if let Some(air_date) = query
        .get("air_date")
        .and_then(|value| value.clone().into_string().ok())
    {
        return air_date.replace('-', " ").into();
    }
    if let Some(absolute) = int("absolute") {
        return format!("{absolute:02}").into();
    }
    match (int("season"), int("number")) {
        (Some(season), Some(number)) => format!("S{season:02}E{number:02}").into(),
        (Some(season), None) => format!("S{season:02}").into(),
        _ => Dynamic::UNIT,
    }
}

/// The IMDb id's digits without `tt`, as most search APIs take it; `()` when it is none.
fn imdb_number(id: Dynamic) -> Dynamic {
    let text = id.to_string();
    bowerbird_core::title::imdb_id(&text).map_or(Dynamic::UNIT, |id| {
        id.trim_start_matches("tt").to_owned().into()
    })
}

/// An element of a parsed XML document: its local name, attributes, own text and child
/// elements. Shared, so handing a node around copies nothing.
#[derive(Debug, Clone)]
pub struct XmlNode(Arc<Element>);

#[derive(Debug)]
struct Element {
    name: String,
    attributes: Vec<(String, String)>,
    text: String,
    children: Vec<XmlNode>,
}

fn parse_xml(text: &str) -> Result<XmlNode, Box<EvalAltResult>> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    let document =
        roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), options)
            .map_err(|e| error(format!("not XML: {e}")))?;
    Ok(element(document.root_element()))
}

fn element(node: roxmltree::Node<'_, '_>) -> XmlNode {
    let mut text = String::new();
    let mut children = Vec::new();
    for child in node.children() {
        if child.is_element() {
            children.push(element(child));
        } else if let Some(part) = child.text() {
            text.push_str(part);
        }
    }
    XmlNode(Arc::new(Element {
        name: node.tag_name().name().to_owned(),
        attributes: node
            .attributes()
            .map(|a| (a.name().to_owned(), a.value().to_owned()))
            .collect(),
        text: text.trim().to_owned(),
        children,
    }))
}

impl XmlNode {
    fn child(&self, name: &str) -> Option<&XmlNode> {
        self.0.children.iter().find(|child| child.0.name == name)
    }

    fn attribute(&self, name: &str) -> Dynamic {
        self.0
            .attributes
            .iter()
            .find(|(key, _)| key == name)
            .map_or(Dynamic::UNIT, |(_, value)| value.clone().into())
    }

    fn descendants(&self, name: &str, found: &mut Array) {
        for child in &self.0.children {
            if child.0.name == name {
                found.push(Dynamic::from(child.clone()));
            }
            child.descendants(name, found);
        }
    }
}

fn text_of(node: Option<&XmlNode>) -> Dynamic {
    node.map(|node| node.0.text.clone())
        .filter(|text| !text.is_empty())
        .map_or(Dynamic::UNIT, Dynamic::from)
}

fn register_xml(engine: &mut Engine) {
    engine
        .register_type_with_name::<XmlNode>("XmlNode")
        .register_get("name", |node: &mut XmlNode| node.0.name.clone())
        .register_get("children", |node: &mut XmlNode| -> Array {
            node.0.children.iter().cloned().map(Dynamic::from).collect()
        })
        .register_fn("select", |node: &mut XmlNode, name: &str| -> Array {
            let mut found = Array::new();
            node.descendants(name, &mut found);
            found
        })
        .register_fn("text", |node: &mut XmlNode| text_of(Some(node)))
        .register_fn("text", |node: &mut XmlNode, child: &str| {
            text_of(node.child(child))
        })
        .register_fn("attr", |node: &mut XmlNode, name: &str| {
            node.attribute(name)
        })
        .register_fn("attr", |node: &mut XmlNode, child: &str, name: &str| {
            node.child(child)
                .map_or(Dynamic::UNIT, |child| child.attribute(name))
        });
}

#[cfg(test)]
mod tests {
    use bowerbird_script::{ScriptHost, ScriptLimits};
    use serde_json::{Value, json};

    use super::*;

    fn run(source: &str, input: Value) -> Value {
        let mut host = ScriptHost::new(ScriptLimits::default());
        register_host_functions(host.engine_mut());
        let script = host.compile(source).unwrap();
        host.call(&script, "main", &input).unwrap()
    }

    #[test]
    fn sizes() {
        for (text, bytes) in [
            ("1.4 GiB", Some(1_503_238_554)),
            ("1,4 Go", Some(1_400_000_000)),
            ("700 MB", Some(700_000_000)),
            ("123456", Some(123_456)),
            ("2TiB", Some(2_199_023_255_552)),
            ("lots", None),
            ("1.4 parsecs", None),
        ] {
            assert_eq!(parse_size(text), bytes, "{text}");
        }
    }

    #[test]
    fn json_dates_and_regex() {
        let out = run(
            r#"fn main(response) {
                let body = response.json();
                let c = regex_captures(body.name, "^(.+)\\.(\\d{4})\\.");
                #{
                    at: from_unix(body.time),
                    on: date("2024-12-06 18:43", "%Y-%m-%d %H:%M"),
                    mail: rfc2822("Fri, 06 Dec 2024 19:43:40 +0100"),
                    title: c[1], year: c[2],
                    hd: regex_match(body.name, "1080p"),
                    size: size("1.5 GB"),
                    bad: date("nope", "%Y"),
                    winter: date("2026-12-13 00:13:49", "%Y-%m-%d %H:%M:%S", "Europe/Budapest"),
                    summer: date("2026-07-01 12:00:00", "%Y-%m-%d %H:%M:%S", "Europe/Budapest"),
                }
            }"#,
            json!({"body": r#"{"name": "Film.Name.2024.1080p", "time": 1733510620}"#}),
        );
        assert_eq!(
            out,
            json!({
                "at": "2024-12-06T18:43:40Z", "on": "2024-12-06T18:43:00Z",
                "mail": "2024-12-06T18:43:40Z", "title": "Film.Name", "year": "2024",
                "hd": true, "size": 1_500_000_000, "bad": "nope",
                "winter": "2026-12-12T23:13:49Z", "summer": "2026-07-01T10:00:00Z",
            })
        );
    }

    #[test]
    fn an_unknown_zone_fails_the_script() {
        let mut host = ScriptHost::new(ScriptLimits::default());
        register_host_functions(host.engine_mut());
        let script = host
            .compile(r#"fn main(x) { date("2026-12-13 00:13", "%Y-%m-%d %H:%M", "Mars/Olympus") }"#)
            .unwrap();
        let error = host.call::<Value, Value>(&script, "main", &json!(null));
        assert!(error.unwrap_err().to_string().contains("Mars/Olympus"));
    }

    #[test]
    fn xml() {
        let out = run(
            r#"fn main(response) {
                let doc = response.xml();
                doc.select("item").map(|item| #{
                    name: item.text("title"),
                    link: item.attr("enclosure", "url"),
                })
            }"#,
            json!({"body": r#"<rss><channel>
                <item><title>A</title><enclosure url="http://x/1"/></item>
                <item><title>B</title></item>
            </channel></rss>"#}),
        );
        assert_eq!(
            out,
            json!([{"name": "A", "link": "http://x/1"}, {"name": "B", "link": null}])
        );
    }

    /// A marker in a URL stays whole, in its encoded form, so the value is filled
    /// encoded on the wire.
    #[test]
    fn urls_keep_markers() {
        let out = run(
            r#"fn main(q) {
                url("https://site.example/", "/rss/" + access("passkey"),
                    #{ q: q.name + " " + episode_tag(q), id: imdb_number("tt0133093"), skip: () })
            }"#,
            json!({"name": "Severance", "season": 2, "number": 5}),
        );
        assert_eq!(
            out,
            json!("https://site.example/rss/⟦access:passkey⟧?id=0133093&q=Severance%20S02E05")
        );
    }
}
