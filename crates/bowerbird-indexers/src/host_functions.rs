//! What an Adapter can call. All pure: none reads a file, the network or the
//! clock, and the zone database is compiled in, so an Adapter's output depends on its input
//! alone.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use bowerbird_core::{SecretMarker, percent_encode_marked};
use jiff::tz::TimeZone;
use regex::{Regex, RegexBuilder};
use rhai::{Array, Dynamic, Engine, EvalAltResult, Map, NativeCallContext};

use crate::script::{check_deadline, too_long};

type Answer = Result<Dynamic, Box<EvalAltResult>>;

/// A host function as `adapter_contract` serves it. A test holds this table to
/// what `register_host_functions` registers.
pub(crate) struct HostFunction {
    pub name: &'static str,
    /// `name(a: A) -> R`, or `node.name -> R` for a property.
    pub signature: &'static str,
    pub meaning: &'static str,
}

/// Every host function but the failures, which `FAILURES` describes. A first parameter
/// may also be written as the receiver: `response.json()`, `node.select("a")`.
pub(crate) const HOST_FUNCTIONS: &[HostFunction] = &[
    HostFunction {
        name: "json",
        signature: "json(response: SiteResponse) -> map | array",
        meaning: "The response's body read as JSON; a body that is not JSON fails the call.",
    },
    HostFunction {
        name: "html",
        signature: "html(response: SiteResponse) -> HtmlNode",
        meaning: "The response's body parsed as a browser does, as the `#document` node.",
    },
    HostFunction {
        name: "name",
        signature: "node.name -> string",
        meaning: "The element's tag name, lowercase; `#document` for the document.",
    },
    HostFunction {
        name: "select",
        signature: "select(node: HtmlNode, selector: string) -> array of HtmlNode",
        meaning: "Every element below `node` the selector matches, in document order. Selectors: a tag, `*`, `.class`, `#id`, `[attr]`, `[attr=v]` (and `~=`, `^=`, `$=`, `*=`), joined by a space or `>`, listed by `,`.",
    },
    HostFunction {
        name: "first",
        signature: "first(node: HtmlNode, selector: string) -> HtmlNode | ()",
        meaning: "The first element `select` would give.",
    },
    HostFunction {
        name: "text",
        signature: "text(node: HtmlNode) -> string | ()",
        meaning: "The node's text and its descendants', whitespace collapsed, adapters and styles left out; `()` when empty.",
    },
    HostFunction {
        name: "text",
        signature: "text(node: HtmlNode, selector: string) -> string | ()",
        meaning: "The text of the first element the selector matches.",
    },
    HostFunction {
        name: "attr",
        signature: "attr(node: HtmlNode, name: string) -> string | ()",
        meaning: "The value of the node's attribute `name`.",
    },
    HostFunction {
        name: "attr",
        signature: "attr(node: HtmlNode, selector: string, name: string) -> string | ()",
        meaning: "The attribute `name` of the first element the selector matches.",
    },
    HostFunction {
        name: "from_unix",
        signature: "from_unix(seconds: int) -> string | ()",
        meaning: "Unix seconds as an RFC 3339 UTC time, e.g. `2024-12-06T18:43:40Z`.",
    },
    HostFunction {
        name: "date",
        signature: "date(text: string, format: string) -> string",
        meaning: "`text` read by a strftime `format` as an RFC 3339 UTC time; a time without an offset is UTC. Text it cannot read comes back as it is, so the listing is dropped naming the value.",
    },
    HostFunction {
        name: "date",
        signature: "date(text: string, format: string, zone: string) -> string",
        meaning: "As `date`, but a time without an offset is in the IANA `zone`, e.g. `Europe/Budapest`; an unknown zone fails the call.",
    },
    HostFunction {
        name: "size",
        signature: "size(text: string) -> int | ()",
        meaning: "Bytes in `1.4 GiB`, `700 MB`, `1,4 Go`, `1,234.5 GB` or `123456`: KB, MB, GB, TB (and Ko, Mo, Go, To) are powers of 1000, KiB, MiB, GiB, TiB powers of 1024. One comma or dot alone is the decimal mark, so `1,204 MB` is 1.204 MB; in plain bytes, `1,204 B` is 1204.",
    },
    HostFunction {
        name: "number",
        signature: "number(value: int | string | ()) -> int | ()",
        meaning: "A whole number from an int or from text such as ` 12 `, `1,204` or `1 204`; `()` for anything else, so a count a site leaves out or garbles is unknown instead of failing the page.",
    },
    HostFunction {
        name: "ago",
        signature: "ago(response: SiteResponse, text: string) -> string",
        meaning: "RFC 3339, UTC: when the response came less a time like `3 hours ago`, `1 day 2 hours`, `2h`, `an hour ago`, `just now` or `yesterday`, in English. `m` is minutes and `mo` months; a month is 30 days, a year 365. Text it cannot read comes back as it is.",
    },
    HostFunction {
        name: "regex_match",
        signature: "regex_match(text: string, regex: string) -> bool",
        meaning: "Whether the regex (Rust `regex` syntax) matches anywhere in `text`.",
    },
    HostFunction {
        name: "regex_captures",
        signature: "regex_captures(text: string, regex: string) -> array of string | ()",
        meaning: "The groups of the first match, the whole match first, `()` for a group that took no part; `()` for no match.",
    },
    HostFunction {
        name: "url",
        signature: "url(base: string, path: string) -> string",
        meaning: "`base` and `path` joined by one `/`.",
    },
    HostFunction {
        name: "url",
        signature: "url(base: string, path: string, query: map) -> string",
        meaning: "As `url`, then `query` percent-encoded onto it; a `()` value is left out. Access markers stay whole.",
    },
    HostFunction {
        name: "url_encode",
        signature: "url_encode(text: string) -> string",
        meaning: "`text` percent-encoded, access markers kept whole.",
    },
    HostFunction {
        name: "episode_tag",
        signature: "episode_tag(query: map) -> string | ()",
        meaning: "How a release name writes the part a search query asks for: `S02E05`, `S02` for a season, `2024 03 05` for an `air_date`, `03` for an `absolute` number; `()` for a film.",
    },
    HostFunction {
        name: "access",
        signature: "access(name: string) -> string",
        meaning: "The marker `⟦access:<name>⟧` for the tracker's access `name`. Bowerbird fills the value as the request leaves; the adapter never sees it.",
    },
];

/// A typed failure: `throw changed("no table of torrents")`.
pub(crate) struct Failure {
    pub name: &'static str,
    /// What the Adapter says by throwing it.
    pub when: &'static str,
    /// What Bowerbird does on it; `script_failure` and `sign_in_failure` act on it.
    pub reads: &'static str,
}

impl Failure {
    pub fn signature(&self) -> String {
        format!("{}(message: string) -> map", self.name)
    }
}

/// What any error but a typed failure makes the Indexer read.
pub(crate) const UNTYPED_ERROR: &str = "Any other error (a Rhai error, a limit hit, a returned value that is not the function's output, a request off the hosts, a feed not newest first) fails the call `unavailable`, naming the adapter and function, and makes the tracker failing (`changed`), with a warning. A host function's throw on a 5xx, 408 or 429 page reads as the site down: the tracker is not failing. On a 401 or 403 page it reads as `signed_out`, on any other 4xx page as `changed`. A page with more than half its listings dropped makes the tracker failing (`mostly_dropped`).";

pub(crate) const FAILURES: &[Failure] = &[
    Failure {
        name: "signed_out",
        when: "The site does not know who is asking: a key it refuses, a sign-in page, or from `login` a wrong user name or password.",
        reads: "From `parse` with a form sign-in, Bowerbird signs in again once and asks again; otherwise the call fails `forbidden` with `Unauthorized`, and the tracker is failing (`refused`). The message goes to the log and to adapter_check. From `login`, the form sign-in is held (a sign-in hold) until `sign_in_hold_clear` or the tracker's access changes.",
    },
    Failure {
        name: "site_said",
        when: "The site answered with an error of its own: down for maintenance, a refusal that is not about who is asking.",
        reads: "The call fails `unavailable` with the message as the feed's `error`, as a site down does; the next poll or search tries again. The tracker is not failing. From `parse` or `login` on a 4xx page the status decides: 401 and 403 read as `signed_out` (held, from `login`); any other but 408 and 429 makes the tracker failing (`changed`).",
    },
    Failure {
        name: "call_limit",
        when: "The site answered that there were too many calls, on another status than 429 or 503, such as a 403 that is not about the key.",
        reads: "From `parse`, as a 429 does: Bowerbird leaves the tracker alone for 10 minutes. The tracker is not failing, whatever the status. From `login`, as `site_said` on a 200 page.",
    },
    Failure {
        name: "changed",
        when: "The page is not the shape the adapter reads: a missing table, an unknown field.",
        reads: "The call fails `unavailable` and the tracker is failing (`changed`), with a warning, until a poll or search succeeds.",
    },
    Failure {
        name: "challenge",
        when: "The site asks for a second factor, a CAPTCHA or a browser check.",
        reads: "Bowerbird never answers one. The call fails `forbidden` and the tracker is failing (`refused`). From `login`, the form sign-in is held (a sign-in hold).",
    },
];

/// Registers every Indexer host function on `engine`, before the host is shared.
pub fn register_host_functions(engine: &mut Engine) {
    engine
        .register_fn("json", |response: Map| parse_json(&body(&response)?))
        .register_fn("html", |response: Map| {
            crate::html::parse_html(&body(&response)?)
        })
        .register_fn("from_unix", from_unix)
        .register_fn("date", date)
        .register_fn("date", date_in)
        .register_fn("ago", ago)
        .register_fn("size", size)
        .register_fn("number", number)
        .register_fn("regex_match", regex_match)
        .register_fn("regex_captures", regex_captures)
        .register_fn("url", |base: &str, path: &str| url(base, path, &Map::new()))
        .register_fn(
            "url",
            |context: NativeCallContext, base: &str, path: &str, query: Map| {
                url_with(context.engine(), base, path, &query)
            },
        )
        .register_fn("url_encode", |text: &str| percent_encode_marked(text))
        .register_fn("episode_tag", episode_tag)
        .register_fn("access", |name: &str| SecretMarker::new(name).to_string());
    for &Failure { name, .. } in FAILURES {
        engine.register_fn(name, move |message: &str| failure(name, message));
    }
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
    check_deadline()?;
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

/// When the response came less the time `text` says. As with `date`, text it cannot read comes
/// back as it is.
fn ago(response: Map, text: &str) -> Answer {
    let received = (response.get("received_at"))
        .and_then(|at| at.clone().into_string().ok())
        .ok_or_else(|| error("ago: the response has no received_at, the time it came"))?;
    let received = (received.parse::<jiff::Timestamp>())
        .map_err(|e| error(format!("ago: received_at: {e}")))?;
    Ok(parse_ago(text)
        .and_then(|seconds| received.as_second().checked_sub(seconds))
        .and_then(|at| jiff::Timestamp::from_second(at).ok())
        .map_or_else(|| text.into(), |at| at.to_string().into()))
}

const DAY: i64 = 86_400;

/// Seconds in `3 hours ago`, `1 day, 2 hours`, `2h` or `an hour ago`.
fn parse_ago(text: &str) -> Option<i64> {
    let text = text.trim().to_lowercase();
    let mut rest = text.strip_suffix("ago").unwrap_or(&text).trim_end();
    match rest {
        "" => return None,
        "now" | "just now" => return Some(0),
        "yesterday" => return Some(DAY),
        _ => {}
    }
    let mut total: i64 = 0;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let (count, after) = match rest.split_at(digits) {
            ("", words) => (
                1,
                (words.strip_prefix("an ")).or_else(|| words.strip_prefix("a "))?,
            ),
            (count, after) => (count.parse::<i64>().ok()?, after.trim_start()),
        };
        let end = (after.find(|c: char| !c.is_ascii_alphabetic())).unwrap_or(after.len());
        let (unit, after) = after.split_at(end);
        let unit = match unit {
            "s" | "sec" | "secs" | "second" | "seconds" => 1,
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
            "d" | "day" | "days" => DAY,
            "w" | "wk" | "wks" | "week" | "weeks" => 7 * DAY,
            "mo" | "mos" | "month" | "months" => 30 * DAY,
            "y" | "yr" | "yrs" | "year" | "years" => 365 * DAY,
            _ => return None,
        };
        total = total.checked_add(count.checked_mul(unit)?)?;
        let after = after.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        rest = after.strip_prefix("and ").unwrap_or(after);
    }
    Some(total)
}

/// Bytes in `1.4 GiB`, `700 MB`, `1,4 Go`, `1,234.5 GB` or `123456`. KB, MB, GB, TB (and Ko, Mo...) are
/// powers of 1000; KiB, MiB, GiB, TiB powers of 1024.
fn size(text: &str) -> Dynamic {
    parse_size(text).map_or(Dynamic::UNIT, Dynamic::from_int)
}

fn number(value: Dynamic) -> Dynamic {
    if value.is_int() {
        return value;
    }
    value
        .into_immutable_string()
        .ok()
        .and_then(|text| parse_number(text.trim()))
        .map_or(Dynamic::UNIT, Dynamic::from_int)
}

/// A dot is never read as a thousands mark: `1.204` may be a decimal.
fn parse_number(text: &str) -> Option<i64> {
    if let Ok(number) = text.parse() {
        return Some(number);
    }
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", text),
    };
    if digits.contains('.') {
        return None;
    }
    format!("{sign}{}", ungrouped(digits)?).parse().ok()
}

/// `1,204,000` as `1204000`: groups of three digits after the first, one mark between them all,
/// a comma, a dot or a space of any width. Digits with no mark are themselves.
fn ungrouped(text: &str) -> Option<String> {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let Some(mark) = text.chars().find(|c| !c.is_ascii_digit()) else {
        return digits(text).then(|| text.to_owned());
    };
    if !(matches!(mark, ',' | '.') || mark.is_whitespace()) {
        return None;
    }
    let mut groups = text.split(mark);
    let first = groups.next().filter(|first| first.len() <= 3)?;
    let grouped = digits(first) && groups.all(|group| group.len() == 3 && digits(group));
    grouped.then(|| text.replace(mark, ""))
}

/// The amount of a size. A lone comma or dot is the decimal mark, but for `bytes`, which are
/// whole, one that can part thousands does.
fn parse_amount(text: &str, bytes: bool) -> Option<f64> {
    let last = text.rfind([',', '.']);
    let decimal = last.filter(|&at| {
        let mark = &text[at..=at];
        text.matches(mark).count() == 1 && !(bytes && ungrouped(text).is_some())
    });
    let plain = match decimal {
        Some(at) => {
            let whole = &text[..at];
            let whole = if whole.is_empty() {
                String::new()
            } else {
                ungrouped(whole)?
            };
            format!("{whole}.{}", &text[at + 1..])
        }
        None => ungrouped(text)?,
    };
    plain.parse().ok()
}

fn parse_size(text: &str) -> Option<i64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',') || c.is_whitespace()))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let unit = unit.trim().to_ascii_lowercase();
    let bytes = matches!(unit.as_str(), "" | "b" | "o" | "bytes");
    let number = parse_amount(number.trim(), bytes)?;
    let multiplier: f64 = match unit.as_str() {
        _ if bytes => 1.0,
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

/// Compiled once per pattern: an Adapter calls these per row.
static PATTERNS: LazyLock<Mutex<HashMap<String, Arc<Regex>>>> = LazyLock::new(Mutex::default);

/// The most a regex may take compiled.
pub(crate) const REGEX_BYTES: usize = 1 << 20;

/// The most a regex may be long: compiling a longer one takes memory [`REGEX_BYTES`] does not
/// bound.
pub(crate) const REGEX_TEXT_BYTES: usize = 4_096;

/// An Adapter's patterns are few; this only stops one built from data from growing forever.
const MAX_PATTERNS: usize = 256;

fn pattern(pattern: &str) -> Result<Arc<Regex>, Box<EvalAltResult>> {
    check_deadline()?;
    if pattern.len() > REGEX_TEXT_BYTES {
        return Err(error(format!(
            "bad regex: longer than {REGEX_TEXT_BYTES} bytes"
        )));
    }
    let compile = || {
        RegexBuilder::new(pattern)
            .size_limit(REGEX_BYTES)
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
pub(crate) fn url(base: &str, path: &str, query: &Map) -> String {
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

/// [`url`], its `query` measured before the text is made.
fn url_with(
    engine: &Engine,
    base: &str,
    path: &str,
    query: &Map,
) -> Result<String, Box<EvalAltResult>> {
    let mut room = engine.max_string_size();
    for value in query.values() {
        engine.ensure_data_size_within_limits(value)?;
        let size = (value.as_immutable_string_ref()).map_or(0, |text| text.len());
        room = room.checked_sub(size).ok_or_else(too_long)?;
    }
    Ok(url(base, path, query))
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

#[cfg(test)]
mod tests {
    use crate::script::{ScriptHost, ScriptLimits};
    use serde_json::{Value, json};

    use super::*;

    fn run(source: &str, input: Value) -> Value {
        let mut host = ScriptHost::new(ScriptLimits::default());
        register_host_functions(host.engine_mut());
        let adapter = host.compile(source).unwrap();
        host.call(&adapter, "main", &input).unwrap()
    }

    #[test]
    fn sizes() {
        for (text, bytes) in [
            ("1.4 GiB", Some(1_503_238_554)),
            ("1,4 Go", Some(1_400_000_000)),
            ("700 MB", Some(700_000_000)),
            ("123456", Some(123_456)),
            ("2TiB", Some(2_199_023_255_552)),
            ("1,234.5 GB", Some(1_234_500_000_000)),
            ("1.234,5 GB", Some(1_234_500_000_000)),
            ("1\u{a0}234.5 GB", Some(1_234_500_000_000)),
            ("1,234,567 KB", Some(1_234_567_000)),
            ("1 204 MB", Some(1_204_000_000)),
            (".5 GB", Some(500_000_000)),
            // A lone mark is a decimal one, but bytes are whole.
            ("1,204 MB", Some(1_204_000)),
            ("1,204 B", Some(1204)),
            ("1,503,238,554", Some(1_503_238_554)),
            ("1234.567", Some(1235)),
            ("12345,678.9 GB", None),
            ("1,23,4 GB", None),
            ("1 2 GB", None),
            ("", None),
            ("lots", None),
            ("1.4 parsecs", None),
        ] {
            assert_eq!(parse_size(text), bytes, "{text}");
        }
    }

    #[test]
    fn numbers() {
        let out = run(
            r#"fn main(x) { [number(7), number(" 12 "), number(""), number("n/a"), number(()), number(1.5)] }"#,
            json!(null),
        );
        assert_eq!(out, json!([7, 12, null, null, null, null]));
        for (text, read) in [
            ("1,204", Some(1204)),
            ("1\u{a0}204", Some(1204)),
            ("12\u{202f}345\u{202f}678", Some(12_345_678)),
            ("-1,204", Some(-1204)),
            ("+5", Some(5)),
            ("1.204", None),
            ("1,5", None),
            ("1,20,400", None),
            ("1234,567", None),
            ("1,204 567", None),
            ("3 / 4", None),
        ] {
            assert_eq!(parse_number(text), read, "{text}");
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
                "title": "Film.Name", "year": "2024",
                "hd": true, "size": 1_500_000_000, "bad": "nope",
                "winter": "2026-12-12T23:13:49Z", "summer": "2026-07-01T10:00:00Z",
            })
        );
    }

    #[test]
    fn a_relative_time_counts_back_from_the_answer() {
        for (text, seconds) in [
            ("3 hours ago", Some(3 * 3600)),
            (" 1 Hour Ago ", Some(3600)),
            ("an hour ago", Some(3600)),
            ("a minute ago", Some(60)),
            ("2h", Some(2 * 3600)),
            ("1h30m ago", Some(5400)),
            ("5\u{a0}min ago", Some(300)),
            ("1 day, 2 hours and 5 seconds ago", Some(DAY + 7205)),
            ("2 weeks ago", Some(14 * DAY)),
            ("2 mo ago", Some(60 * DAY)),
            ("1 year ago", Some(365 * DAY)),
            ("just now", Some(0)),
            ("yesterday", Some(DAY)),
            ("", None),
            ("ago", None),
            ("3", None),
            ("3 ago", None),
            ("hours ago", None),
            ("1.5 hours ago", None),
            ("-3 hours ago", None),
            ("3 hours to go", None),
            ("3 parsecs ago", None),
            ("9999999999999999 years ago", None),
        ] {
            assert_eq!(parse_ago(text), seconds, "{text}");
        }
        let source = r#"fn main(response) { [response.ago("3 hours ago"), response.ago("soon"), response.ago("9999999 years ago")] }"#;
        let out = run(source, json!({"received_at": "2026-12-23T02:05:09Z"}));
        assert_eq!(
            out,
            json!(["2026-12-22T23:05:09Z", "soon", "9999999 years ago"])
        );

        // An answer kept without its time fails the call, rather than read as a wrong time.
        let mut host = ScriptHost::new(ScriptLimits::default());
        register_host_functions(host.engine_mut());
        let adapter = host.compile(source).unwrap();
        let error = host.call::<Value, Value>(&adapter, "main", &json!({"received_at": null}));
        assert!(error.unwrap_err().to_string().contains("received_at"));
    }

    #[test]
    fn an_unknown_zone_fails_the_script() {
        let mut host = ScriptHost::new(ScriptLimits::default());
        register_host_functions(host.engine_mut());
        let adapter = host
            .compile(r#"fn main(x) { date("2026-12-13 00:13", "%Y-%m-%d %H:%M", "Mars/Olympus") }"#)
            .unwrap();
        let error = host.call::<Value, Value>(&adapter, "main", &json!(null));
        assert!(error.unwrap_err().to_string().contains("Mars/Olympus"));
    }

    /// Called apart from Rhai, which refuses the same address, but only once it is made.
    #[test]
    fn an_address_past_the_size_limit_is_refused_before_it_is_made() {
        let mut engine = Engine::new();
        engine.set_max_string_size(100);
        let map = |names: &[&str]| -> Map {
            (names.iter())
                .map(|name| ((*name).into(), "a".repeat(60).into()))
                .collect()
        };
        let mut nested = Map::new();
        nested.insert("q".into(), map(&["a", "b"]).into());
        for (query, fits) in [
            (map(&["a"]), true),
            (map(&["a", "b"]), false),
            (nested, false),
        ] {
            let made = url_with(&engine, "https://t.example/", "p", &query);
            assert_eq!(made.is_ok(), fits, "{query:?}");
        }
    }

    /// A marker in a URL stays whole, in its encoded form, so the value is filled
    /// encoded on the wire.
    #[test]
    fn urls_keep_markers() {
        let out = run(
            r#"fn main(q) {
                url("https://site.example/", "/rss/" + access("passkey"),
                    #{ q: q.name + " " + episode_tag(q), skip: () })
            }"#,
            json!({"name": "Mecanajje", "season": 2, "number": 5}),
        );
        assert_eq!(
            out,
            json!("https://site.example/rss/⟦access:passkey⟧?q=Mecanajje%20S02E05")
        );
    }
}
