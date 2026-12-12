//! A poster drawn for each catalogue entry: an SVG of a few hundred bytes, coloured from
//! the name, so the playground shows images with no binary assets in the repository.

use std::fmt::Write as _;
use std::sync::OnceLock;

use axum::http::{HeaderMap, header};

static HOST: OnceLock<String> = OnceLock::new();

/// The host and port the browser reaches posters at, when it is not the one Bowerbird
/// called: in Docker with a moved `TMDB_PORT`, Bowerbird calls the container's port.
pub fn set_poster_host(host: String) {
    let _ = HOST.set(host);
}

/// Where a poster URL in Skyhook's and Radarr's answers points: the set host, else the
/// address the caller used.
pub(crate) fn poster_host(headers: &HeaderMap) -> String {
    if let Some(host) = HOST.get() {
        return host.clone();
    }
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("localhost")
        .to_owned()
}

/// 2:3, as TMDB's posters are.
pub fn svg(name: &str, year: i16) -> String {
    let hue = hue(name);
    let mut lines = String::new();
    for (row, line) in wrap(name, 14).iter().enumerate() {
        let y = 300 + row * 34;
        let _ = write!(
            lines,
            r#"<text x="24" y="{y}" font-size="30" font-weight="700">{}</text>"#,
            escape(line)
        );
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="342" height="513" viewBox="0 0 342 513"><rect width="342" height="513" fill="hsl({hue} 45% 32%)"/><circle cx="270" cy="110" r="70" fill="hsl({hue} 60% 55%)"/><g fill="#fff" font-family="sans-serif">{lines}<text x="24" y="480" font-size="24" opacity="0.8">{year}</text></g></svg>"##
    )
}

/// FNV-1a: the same name always gets the same colour.
fn hue(name: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in name.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    hash % 360
}

/// Words onto lines of about `width` characters; a longer word keeps its own line.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_escaped_wrapped_and_always_the_same_colour() {
        let poster = svg("Tom & Jerry: The Long Way <Home>", 1999);
        assert!(poster.contains("Tom &amp; Jerry:"), "{poster}");
        assert!(poster.contains("&lt;Home&gt;"), "{poster}");
        assert_eq!(
            poster,
            svg("Tom & Jerry: The Long Way <Home>", 1999),
            "stable"
        );
        assert!(poster.len() < 1000, "a few hundred bytes: {}", poster.len());
    }
}
