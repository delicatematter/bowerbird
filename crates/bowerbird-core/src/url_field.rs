//! A URL field: an address resting in a Config or settings file. Userinfo, a query or a
//! fragment could carry a credential there in plain text (invariant 6), and no address
//! Bowerbird is given needs one, so each is refused outright rather than by parameter
//! names a site could sidestep.

use url::Url;

use crate::ValidationError;

/// Why `value` cannot be `field`'s URL: empty, unparsable, not http(s), or holding userinfo, a
/// query or a fragment. `secret_field` names where a key or password goes instead. The
/// message never repeats any part of the value.
pub fn check(field: &str, value: &str, secret_field: Option<&str>) -> Option<ValidationError> {
    if value.trim().is_empty() {
        return Some(ValidationError::new(field, "required"));
    }
    let url = match Url::parse(value) {
        Ok(url) => url,
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            return Some(ValidationError::new(field, "must start with http(s)://"));
        }
        // url's parse errors are fixed words, never the input.
        Err(error) => return Some(ValidationError::new(field, error.to_string())),
    };
    let goes_in = secret_field
        .map(|secret| format!(": a key goes in `{secret}`, as a Secret"))
        .unwrap_or_default();
    let message = if !matches!(url.scheme(), "http" | "https") {
        "must be http or https".to_owned()
    } else if !url.username().is_empty() || url.password().is_some() {
        format!("must not hold a user name or password{goes_in}")
    } else if url.query().is_some() || url.fragment().is_some() {
        format!("must not hold a query (?) or fragment (#){goes_in}")
    } else {
        return None;
    };
    Some(ValidationError::new(field, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_url_with_a_path_and_port_passes() {
        for value in [
            "https://tracker.example/",
            "http://qbittorrent:8080",
            "https://api.example/v1/tvdb",
        ] {
            assert_eq!(check("url", value, None), None, "{value}");
        }
    }

    #[test]
    fn an_empty_or_bare_host_says_what_is_missing() {
        let message = |value: &str| check("url", value, None).map(|error| error.message);
        assert_eq!(message("").as_deref(), Some("required"));
        assert_eq!(message("  ").as_deref(), Some("required"));
        assert_eq!(
            message("tracker.example").as_deref(),
            Some("must start with http(s)://")
        );
    }
}
