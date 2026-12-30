//! The one rule for text and addresses a person or agent writes in a setting or a Config item.

/// The most characters one holds.
pub const MAX_CHARS: usize = 1_000;
pub const ONE_LINE: &str = "one line of text";
pub const TOO_LONG: &str = "at most 1,000 characters";

/// What `text` must be, when it is not: free of control characters, a line break among them,
/// and at most [`MAX_CHARS`] long.
pub fn refused(text: &str) -> Option<&'static str> {
    if text.contains(char::is_control) {
        Some(ONE_LINE)
    } else if text.chars().nth(MAX_CHARS).is_some() {
        Some(TOO_LONG)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_one_line_of_at_most_a_thousand_characters() {
        let long = |count: usize| "é".repeat(count);
        for (text, why) in [
            ("", None),
            ("Família, em português", None),
            (&long(MAX_CHARS), None),
            (&long(MAX_CHARS + 1), Some(TOO_LONG)),
            ("two\nlines", Some(ONE_LINE)),
            ("a\ttab", Some(ONE_LINE)),
            ("nul\0", Some(ONE_LINE)),
            ("\u{1b}[31m", Some(ONE_LINE)),
            ("\u{85}", Some(ONE_LINE)),
        ] {
            assert_eq!(refused(text), why, "{text:?}");
        }
    }
}
