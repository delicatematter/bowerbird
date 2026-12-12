//! Turning a Tier's or a Cutoff's expression into a Script with one entry function.

use std::sync::LazyLock;

use regex::Regex;

/// The entry function every compiled expression defines.
pub(crate) const FUNCTION: &str = "matches";

/// Units in scope of every expression. Decimal and binary both, since Indexers and file
/// managers disagree on which a "GB" is.
const PRELUDE: &str = "let KB = 1000; let MB = 1000000; let GB = 1000000000; \
    let TB = 1000000000000; let KiB = 1024; let MiB = 1048576; let GiB = 1073741824; \
    let TiB = 1099511627776;";

#[allow(
    clippy::expect_used,
    reason = "a fixed pattern; every test that compiles an expression runs it"
)]
static SIZE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|[^\w.])(\d+(?:\.\d+)?)[ ]?(KB|MB|GB|TB|KiB|MiB|GiB|TiB)\b")
        .expect("valid pattern")
});

/// Rhai source for `expression`: `fn matches(quality) { <prelude> \n <expression> }`. The
/// expression starts on line 2, so a Rhai line number is one past the expression's.
pub(crate) fn source(expression: &str) -> String {
    format!(
        "fn {FUNCTION}(quality) {{ {PRELUDE}\n{}\n}}",
        sizes(expression)
    )
}

/// `22GB` becomes `(22 * GB)`. Rhai reads a number glued to a word as a syntax error, so no
/// valid expression changes meaning; inside a string literal nothing is touched.
pub(crate) fn sizes(expression: &str) -> String {
    let code = code_mask(expression);
    let mut out = String::with_capacity(expression.len() + 16);
    let mut last = 0;
    for captures in SIZE.captures_iter(expression) {
        let (Some(number), Some(unit)) = (captures.get(2), captures.get(3)) else {
            continue;
        };
        if !code[number.start()] {
            continue;
        }
        out.push_str(&expression[last..number.start()]);
        out.push_str(&format!("({} * {})", number.as_str(), unit.as_str()));
        last = unit.end();
    }
    out.push_str(&expression[last..]);
    out
}

/// The expression split at each `&&` outside brackets and strings, trimmed. One part when
/// there is no such `&&`.
pub(crate) fn conjuncts(expression: &str) -> Vec<&str> {
    let code = code_mask(expression);
    let bytes = expression.as_bytes();
    let mut parts = Vec::new();
    let (mut depth, mut start, mut index) = (0i32, 0, 0);
    while index < bytes.len() {
        if code[index] {
            match bytes[index] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b'&' if depth == 0 && bytes.get(index + 1) == Some(&b'&') => {
                    parts.push(expression[start..index].trim());
                    start = index + 2;
                    index += 1;
                }
                _ => {}
            }
        }
        index += 1;
    }
    parts.push(expression[start..].trim());
    parts
}

#[allow(
    clippy::expect_used,
    reason = "a fixed pattern; the lacked_words test runs it"
)]
static SIZE_BOUND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^quality\.size\s*(<=?|>=?)\s*(\d+(?:\.\d+)?)\s*(KB|MB|GB|TB|KiB|MiB|GiB|TiB)$")
        .expect("valid pattern")
});

/// A false part of a Tier's expression in words, read after the Quality it was false for:
/// `quality.size < 55GB` is `over this Profile's 55 GB`. `None` for any other shape.
pub(crate) fn lacked_words(false_part: &str) -> Option<String> {
    let bound = SIZE_BOUND.captures(false_part)?;
    let side = if bound[1].starts_with('<') {
        "over"
    } else {
        "under"
    };
    Some(format!("{side} this Profile's {} {}", &bound[2], &bound[3]))
}

/// For each byte, whether it is code rather than inside a string or character literal.
fn code_mask(expression: &str) -> Vec<bool> {
    let mut mask = Vec::with_capacity(expression.len());
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    for &byte in expression.as_bytes() {
        match quote {
            None => {
                if matches!(byte, b'"' | b'\'' | b'`') {
                    quote = Some(byte);
                    mask.push(false);
                } else {
                    mask.push(true);
                }
            }
            Some(open) => {
                mask.push(false);
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == open {
                    quote = None;
                }
            }
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_rewritten_outside_strings() {
        let cases = [
            ("quality.size > 22GB", "quality.size > (22 * GB)"),
            ("quality.size < 1.5 TiB", "quality.size < (1.5 * TiB)"),
            ("x > 22 * GB", "x > 22 * GB"),
            (
                r#"q.name == "22GB" && 3MB > 1"#,
                r#"q.name == "22GB" && (3 * MB) > 1"#,
            ),
            ("0x22GB", "0x22GB"),
            ("a22GB", "a22GB"),
        ];
        for (given, expected) in cases {
            assert_eq!(sizes(given), expected, "{given}");
        }
    }

    #[test]
    fn lacked_words_say_a_size_bound() {
        let cases = [
            ("quality.size < 55GB", Some("over this Profile's 55 GB")),
            ("quality.size<=1.5 TiB", Some("over this Profile's 1.5 TiB")),
            ("quality.size > 22GB", Some("under this Profile's 22 GB")),
            (r#"quality.resolution == "2160p""#, None),
            ("quality.size > 22 * GB", None),
        ];
        for (part, words) in cases {
            assert_eq!(lacked_words(part).as_deref(), words, "{part}");
        }
    }

    #[test]
    fn conjuncts_split_only_at_the_top() {
        assert_eq!(
            conjuncts(r#"a == "x && y" && (b || c && d) && e"#),
            [r#"a == "x && y""#, "(b || c && d)", "e"]
        );
        assert_eq!(conjuncts("a || b"), ["a || b"]);
    }
}
