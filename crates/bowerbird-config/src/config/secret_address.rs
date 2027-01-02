//! A Secret goes only to the address it was given for: a save that moves the address, or names
//! the Secret at another one, gives the Secret again. Otherwise whoever may save an address
//! could have the stored Secret sent to theirs (BEHAVIORS 9.7).

use std::collections::BTreeSet;

use bowerbird_core::Caller;
use bowerbird_secrets::SecretName;
use serde_json::Value;
use url::Url;

pub(crate) const MOVED: &str = "the address changed: give this secret again";

/// Each Secret field with the Secret it names.
pub(crate) type Named = BTreeSet<(String, SecretName)>;

/// The fields of `after` whose Secret a save would send where it did not go before. `given`
/// says that the save itself sets a Secret, or that none is stored.
///
/// One stored with no address before is a person's to give one: the page's new Tracker takes
/// its stored Secrets. From a Token it is refused unless `secrets_first`, or clearing the
/// address and then setting another would get around this.
pub(crate) fn moved(
    before: (&Value, &Named),
    after: (&Value, &Named),
    given: impl Fn(&SecretName) -> bool,
    by: &Caller,
    secrets_first: bool,
) -> Vec<String> {
    let refuse_new = matches!(by, Caller::Token { .. }) && !secrets_first;
    let (values, named) = before;
    let mut fields = Vec::new();
    for (field, name) in after.1 {
        let Some(address) = address(after.0, field).filter(|_| !given(name)) else {
            continue;
        };
        let mut at: Vec<&String> = (named.iter())
            .filter(|(_, named)| named == name)
            .map(|(field, _)| field)
            .collect();
        // A stored Secret that no field names has the address around its own.
        if at.is_empty() {
            at.push(field);
        }
        let was: Vec<String> = (at.into_iter())
            .filter_map(|field| self::address(values, field))
            .collect();
        if !was.contains(&address) && (refuse_new || !was.is_empty()) {
            fields.push(field.clone());
        }
    }
    fields
}

/// Where the Secret at `field` is sent: the scheme, host and port of the nearest `url` or
/// `issuer` around it, with the proxy that reads it when nothing encrypts it.
fn address(values: &Value, field: &str) -> Option<String> {
    let path: Vec<&str> = field.split('.').collect();
    (0..path.len()).rev().find_map(|depth| {
        let group = path[..depth]
            .iter()
            .try_fold(values, |group, key| group.get(key))?;
        let text = |key: &str| {
            let text = group.get(key)?.as_str()?;
            (!text.is_empty()).then_some(text)
        };
        let given = text("url").or_else(|| text("issuer"))?;
        let Ok(url) = Url::parse(given) else {
            return Some(given.to_owned());
        };
        let origin = url.origin().ascii_serialization();
        Some(match text("proxy") {
            Some(proxy) if url.scheme() == "http" => format!("{origin} through {proxy}"),
            _ => origin,
        })
    })
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{TokenId, UserId};
    use serde_json::json;

    use super::*;

    fn fields(before: &Value, after: &Value, by: &Caller) -> Vec<String> {
        let named = |values: &Value| -> Named {
            (values["key"].as_str().into_iter())
                .map(|name| ("key".to_owned(), SecretName::try_new(name).unwrap()))
                .collect()
        };
        let (was, is) = (named(before), named(after));
        moved((before, &was), (after, &is), |_| false, by, false)
    }

    #[test]
    fn a_secret_moves_with_its_scheme_host_or_port_and_not_its_path() {
        let person = Caller::User(UserId::generate());
        let at = |url: &str| json!({"url": url, "key": "a.key"});
        let before = at("https://one.example/");
        // No field names the Secret.
        let unnamed = json!({"url": "https://one.example/", "key": 5});
        assert_eq!(fields(&unnamed, &before, &person), [""; 0]);
        for same in ["https://one.example/base", "https://ONE.example:443/"] {
            assert_eq!(fields(&before, &at(same), &person), [""; 0], "{same}");
        }
        for other in [
            "https://two.example/",
            "https://one.example:8443/",
            "http://one.example/",
        ] {
            assert_eq!(fields(&before, &at(other), &person), ["key"], "{other}");
            assert_eq!(fields(&unnamed, &at(other), &person), ["key"], "{other}");
        }
        let plain = at("http://one.example/");
        let mut proxied = plain.clone();
        proxied["proxy"] = json!("http://proxy.example:3128");
        assert_eq!(fields(&plain, &proxied, &person), ["key"]);
    }

    /// Else a Token clears the address in one save and sets its own in the next.
    #[test]
    fn a_stored_secret_with_no_address_gets_one_from_a_person_only() {
        let user = UserId::generate();
        let token = TokenId::generate();
        let person = Caller::User(user.clone());
        let agent = Caller::Token {
            user,
            token,
            scopes: bowerbird_core::TokenScope::ALL.iter().copied().collect(),
        };
        let cleared = json!({"key": "a.key"});
        let set = json!({"url": "https://one.example/", "key": "a.key"});
        assert_eq!(fields(&cleared, &set, &person), [""; 0]);
        assert_eq!(fields(&cleared, &set, &agent), ["key"]);
    }
}
