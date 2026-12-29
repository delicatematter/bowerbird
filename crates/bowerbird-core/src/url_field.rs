//! A URL field: an address resting in a Config or settings file. Userinfo, a query or a
//! fragment could carry a credential there in plain text (invariant 6), so each is refused
//! outright rather than by parameter names a site could sidestep. Only a webhook's receiver
//! may need a query ([`check_webhook`]).

use std::net::IpAddr;

use url::{Host, Url};

use crate::ValidationError;

const NOT_HTTP: &str = "an address starting http:// or https://";

/// Why `value` cannot be `field`'s URL: empty, unparsable, not http(s), or holding userinfo, a
/// query or a fragment. `secret_field` names where a key or password goes instead. The
/// message never repeats any part of the value.
pub fn check(field: &str, value: &str, secret_field: Option<&str>) -> Option<ValidationError> {
    refused(field, value, secret_field, false)
}

/// [`check`] for where a webhook goes: a query is part of the address there.
pub fn check_webhook(field: &str, value: &str, secret_field: &str) -> Option<ValidationError> {
    refused(field, value, Some(secret_field), true)
}

fn refused(
    field: &str,
    value: &str,
    secret_field: Option<&str>,
    takes_query: bool,
) -> Option<ValidationError> {
    if value.trim().is_empty() {
        return Some(ValidationError::new(field, "required"));
    }
    let url = match Url::parse(value) {
        Ok(url) => url,
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            return Some(ValidationError::new(field, NOT_HTTP));
        }
        // A page shows this beside the field: no parser's words.
        Err(_) => return Some(ValidationError::new(field, "not an address")),
    };
    let goes_in = secret_field
        .map(|secret| format!(": a key goes in `{secret}`, as a Secret"))
        .unwrap_or_default();
    let message = if !matches!(url.scheme(), "http" | "https") {
        NOT_HTTP.to_owned()
    } else if !url.username().is_empty() || url.password().is_some() {
        format!("an address with no user name or password{goes_in}")
    } else if takes_query && url.fragment().is_some() {
        format!("an address with no fragment (#){goes_in}")
    } else if !takes_query && (url.query().is_some() || url.fragment().is_some()) {
        format!("an address with no query (?) or fragment (#){goes_in}")
    } else {
        return None;
    };
    Some(ValidationError::new(field, message))
}

const NOT_PROXY: &str = "an HTTP proxy's address, http://host:port";

/// Why `value` cannot be `field`'s proxy: anything but `http://host:port` with an optional
/// `/`. A proxy holds no credential: userinfo is refused. The message never repeats any part
/// of the value.
pub fn check_proxy(field: &str, value: &str) -> Option<ValidationError> {
    let refused = |message: &str| Some(ValidationError::new(field, message));
    let Ok(url) = Url::parse(value) else {
        return refused(NOT_PROXY);
    };
    if !url.username().is_empty() || url.password().is_some() {
        return refused("an address with no user name or password");
    }
    // `Url` drops a default port, so `:80` is looked for in the text.
    let authority = (value.strip_prefix("http://"))
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .unwrap_or_default();
    let has_port = (authority.rsplit_once(':'))
        .is_some_and(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    let bare = url.scheme() == "http"
        && url.host().is_some()
        && has_port
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    if bare { None } else { refused(NOT_PROXY) }
}

/// Why no webhook goes to a link-local address.
pub const LINK_LOCAL: &str = "not allowed, as cloud machines give out their passwords there";
/// Why none goes to an unspecified, a multicast or a broadcast one.
pub const NO_MACHINE: &str = "not allowed, as it is not the address of one machine";

/// Why a webhook may not go to `ip`. A receiver is as often at home as on the internet, so
/// private and loopback addresses are fine.
pub fn refused_at(ip: IpAddr) -> Option<&'static str> {
    let ip = ip.to_canonical();
    let (link_local, broadcast) = match ip {
        IpAddr::V4(ip) => (ip.is_link_local(), ip.is_broadcast()),
        IpAddr::V6(ip) => (ip.is_unicast_link_local(), false),
    };
    if link_local {
        Some(LINK_LOCAL)
    } else if broadcast || ip.is_unspecified() || ip.is_multicast() {
        Some(NO_MACHINE)
    } else {
        None
    }
}

/// [`refused_at`] for an address in digits; a name says nothing before it is resolved.
pub fn refused_host(url: &Url) -> Option<&'static str> {
    match url.host() {
        Some(Host::Ipv4(ip)) => refused_at(ip.into()),
        Some(Host::Ipv6(ip)) => refused_at(ip.into()),
        Some(Host::Domain(_)) => None,
        None => Some(NO_MACHINE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_webhook_goes_home_or_out_and_to_no_link_local_address() {
        for (host, refused) in [
            ("127.0.0.1", None),
            ("[::1]", None),
            ("[fd12::7]:8123", None),
            ("203.0.113.9", None),
            ("receiver.example", None),
            // A cloud machine's credentials, as one number and mapped into IPv6.
            ("2852039166", Some(LINK_LOCAL)),
            ("[::ffff:a9fe:a9fe]", Some(LINK_LOCAL)),
            ("[fe80::1]", Some(LINK_LOCAL)),
            ("0.0.0.0", Some(NO_MACHINE)),
            ("[::]", Some(NO_MACHINE)),
            ("224.0.0.1", Some(NO_MACHINE)),
            ("[ff02::1]", Some(NO_MACHINE)),
            ("255.255.255.255", Some(NO_MACHINE)),
        ] {
            let url = Url::parse(&format!("http://{host}/hook")).unwrap();
            assert_eq!(refused_host(&url), refused, "{host}");
        }
    }

    #[test]
    fn a_proxy_is_http_a_host_and_a_port_and_nothing_else() {
        for value in [
            "http://127.0.0.1:3128",
            "http://127.0.0.1:3128/",
            "http://proxy.example:80",
            "http://[::1]:8080",
        ] {
            assert_eq!(check_proxy("proxy", value), None, "{value}");
        }
        for value in [
            "",
            "127.0.0.1:3128",
            "https://proxy.example:3128",
            "socks5://proxy.example:1080",
            "http://proxy.example",
            "http://[::1]",
            "http://proxy.example:3128/path",
            "http://proxy.example:3128?q=1",
            "http://proxy.example:3128#f",
            "http://proxy.example:99999",
        ] {
            let error = check_proxy("proxy", value).unwrap();
            assert_eq!(
                (error.field.as_str(), error.message.as_str()),
                ("proxy", NOT_PROXY)
            );
        }
        let error = check_proxy("proxy", "http://someone:s3cr3t@proxy.example:3128").unwrap();
        assert_eq!(error.message, "an address with no user name or password");
        assert!(!format!("{error:?}").contains("s3cr3t"));
    }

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
        assert_eq!(message("tracker.example").as_deref(), Some(NOT_HTTP));
        assert_eq!(message("ftp://tracker.example").as_deref(), Some(NOT_HTTP));
        assert_eq!(
            message("http://tracker:99999").as_deref(),
            Some("not an address")
        );
    }
}
