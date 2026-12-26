//! A List's Config item.

use bowerbird_core::config::InSave;
use bowerbird_core::id::{ListId, ProfileId};
use bowerbird_core::{
    ConfigKind, OperationError, Profile, SaveItems, Tag, ValidationError, text_enum, url_field,
};
use bowerbird_profiles::Profiles;
use bowerbird_secrets::SecretName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

text_enum! {
    /// Where a List is read.
    #[derive(PartialOrd, Ord)]
    pub enum ListSource ("kind of List") {
        PlexWatchlist = "plex_watchlist",
        Trakt = "trakt",
        Address = "address",
    }
}

/// A list a person follows, defined in `config/lists/<id>.yaml`. Each film and show on it that
/// Bowerbird does not have becomes a wanted Title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-order" = ["kind", "token", "client_id", "user", "list", "url", "profile", "tags", "enabled"]))]
pub struct List {
    /// Where the list is.
    ///
    /// `plex_watchlist` takes `token`, `trakt` takes `client_id`, `user` and `list`, and
    /// `address` takes `url`.
    pub kind: ListSource,
    /// The `X-Plex-Token` of the account whose watchlist it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<SecretName>,
    /// The Client ID of your own Trakt app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<SecretName>,
    /// The Trakt user name the list belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "harbor-films")]
    pub user: Option<String>,
    /// The list's name in its Trakt address.
    ///
    /// If empty, the user's watchlist is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "sunday-films")]
    pub list: Option<String>,
    /// The address of a JSON list whose entries hold ids.
    ///
    /// A public MDBList list's address ends in `/json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(example = "https://mdblist.com/lists/harbor/sunday-films/json")]
    pub url: Option<String>,
    /// The Profile a new Title from it gets.
    pub profile: ProfileId,
    /// Tags a new Title from it gets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(example = ["kids"])]
    pub tags: Vec<Tag>,
    /// If the list is read.
    #[serde(default = "enabled")]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

impl List {
    /// Its Secret, with the field that names it.
    pub fn secret(&self) -> Option<(&'static str, &SecretName)> {
        match self.kind {
            ListSource::PlexWatchlist => self.token.as_ref().map(|name| ("token", name)),
            ListSource::Trakt => self.client_id.as_ref().map(|name| ("client_id", name)),
            ListSource::Address => None,
        }
    }

    /// The place it reads, the same for two that read one list. A Plex watchlist's account is
    /// behind its token.
    pub fn reads(&self) -> String {
        let text = |text: &Option<String>| text.as_deref().unwrap_or_default().to_lowercase();
        let kind = self.kind;
        match kind {
            ListSource::PlexWatchlist => kind.to_string(),
            ListSource::Trakt => match text(&self.list) {
                list if list.is_empty() => format!("{kind} {}", text(&self.user)),
                list => format!("{kind} {}/{list}", text(&self.user)),
            },
            ListSource::Address => {
                let url = self.url.as_deref().unwrap_or_default();
                format!("{kind} {}", url.trim_end_matches('/'))
            }
        }
    }

    /// Whether both read the same list, but for a Plex watchlist.
    pub fn same_list(&self, other: &Self) -> bool {
        self.kind != ListSource::PlexWatchlist && self.reads() == other.reads()
    }
}

/// One part of a Trakt address: nothing that reaches another.
fn one_name(value: &str) -> bool {
    !value.trim().is_empty()
        && !value.contains(['/', '?', '#', '\\'])
        && value != "."
        && value != ".."
}

impl ConfigKind for List {
    const KEY: &'static str = "list";
    const FOLDER: &'static str = "lists";
    type Id = ListId;

    fn follow_rename(item: &mut serde_json::Value, kind: &str, from: &str, to: &str) -> bool {
        let names = kind == Profile::KEY && item.get("profile").is_some_and(|id| id == from);
        if names {
            item["profile"] = to.into();
        }
        names
    }

    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        let mut refuse =
            |field: &str, message: &str| errors.push(ValidationError::new(field, message));
        let takes: &[&str] = match self.kind {
            ListSource::PlexWatchlist => &["token"],
            ListSource::Trakt => &["client_id", "user", "list"],
            ListSource::Address => &["url"],
        };
        for (field, set) in [
            ("token", self.token.is_some()),
            ("client_id", self.client_id.is_some()),
            ("user", self.user.is_some()),
            ("list", self.list.is_some()),
            ("url", self.url.is_some()),
        ] {
            if set && !takes.contains(&field) {
                refuse(field, &format!("nothing for {}", self.kind));
            }
        }
        // One key's Secret under the other's field would go to the other's site.
        if let Some((field, name)) = self.secret()
            && !name.as_str().ends_with(&format!(".{field}"))
        {
            refuse(field, &format!("its Secret's name ends in .{field}"));
        }
        match self.kind {
            // Off, it waits for its key: setup brings a list over without one.
            ListSource::PlexWatchlist if self.enabled && self.token.is_none() => {
                refuse("token", "required");
            }
            ListSource::PlexWatchlist => {}
            ListSource::Trakt => {
                if self.enabled && self.client_id.is_none() {
                    refuse("client_id", "required");
                }
                match self.user.as_deref() {
                    None | Some("") => refuse("user", "required"),
                    Some(user) if !one_name(user) => refuse("user", "a user name"),
                    Some(_) => {}
                }
                if self.list.as_deref().is_some_and(|list| !one_name(list)) {
                    refuse("list", "the list's name in its address, like sunday-films");
                }
            }
            ListSource::Address => {}
        }
        if self.kind == ListSource::Address {
            errors.extend(url_field::check(
                "url",
                self.url.as_deref().unwrap_or_default(),
                None,
            ));
        }
        if let Err(OperationError { message, .. }) = Tag::check_added(&self.tags) {
            errors.push(ValidationError::new("tags", message));
        }
        errors
    }
}

/// For `Config::kind_validated`: its Profile is there after the save.
pub fn validate_list(
    profiles: Profiles,
) -> impl Fn(&List, &SaveItems) -> Vec<ValidationError> + Send + Sync + 'static {
    move |list, save_items| {
        let message = match save_items.get::<Profile>(&list.profile) {
            Some(InSave::Saved(_) | InSave::Refused) => return Vec::new(),
            Some(InSave::Deleted) => format!("uses {}, which this save removes", list.profile),
            None if profiles.get(&list.profile).is_ok() => return Vec::new(),
            None => "no such Profile".to_owned(),
        };
        vec![ValidationError::new("profile", message)]
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// The refused fields.
    fn refused(item: &Value) -> Vec<String> {
        let list: List = serde_json::from_value(item.clone()).unwrap();
        list.validate()
            .into_iter()
            .map(|error| error.field)
            .collect()
    }

    #[test]
    fn each_kind_takes_its_own_fields_and_needs_its_key_while_on() {
        let plex = json!({"kind": "plex_watchlist", "profile": "p", "token": "list.a.token"});
        let trakt = json!({"kind": "trakt", "profile": "p", "client_id": "list.a.client_id", "user": "harbor"});
        let address =
            json!({"kind": "address", "profile": "p", "url": "https://lists.example/a/json"});
        let without = |item: &Value, field: &str| {
            let mut item = item.clone();
            item.as_object_mut().unwrap().remove(field);
            item
        };
        let with = |item: &Value, field: &str, value: Value| {
            let mut item = item.clone();
            item[field] = value;
            item
        };
        for whole in [&plex, &trakt, &address] {
            assert_eq!(refused(whole), [""; 0], "{whole}");
        }
        for (item, field) in [(&plex, "token"), (&trakt, "client_id")] {
            assert_eq!(refused(&without(item, field)), [field]);
            let off = with(&without(item, field), "enabled", json!(false));
            assert_eq!(refused(&off), [""; 0]);
        }
        assert_eq!(
            refused(&with(&without(&trakt, "user"), "enabled", json!(false))),
            ["user"]
        );
        assert_eq!(refused(&without(&address, "url")), ["url"]);
        assert_eq!(
            refused(&with(
                &address,
                "url",
                json!("https://lists.example/a?key=1")
            )),
            ["url"]
        );
        assert_eq!(
            refused(&with(&address, "token", json!("list.a.token"))),
            ["token"]
        );
        assert_eq!(refused(&with(&trakt, "user", json!("../lists"))), ["user"]);
        assert_eq!(refused(&with(&trakt, "list", json!("a/b"))), ["list"]);
    }

    #[test]
    fn one_list_is_the_same_whatever_the_case_or_a_last_slash() {
        let list = |item: Value| -> List { serde_json::from_value(item).unwrap() };
        let trakt = |user: &str, name: Value| {
            list(json!({"kind": "trakt", "profile": "p", "user": user, "list": name}))
        };
        let address = |url: &str| list(json!({"kind": "address", "profile": "p", "url": url}));
        assert!(trakt("Harbor", json!("films")).same_list(&trakt("harbor", json!("films"))));
        assert!(!trakt("harbor", json!(null)).same_list(&trakt("harbor", json!("films"))));
        assert!(address("https://a.example/x/").same_list(&address("https://a.example/x")));
        assert!(!address("https://a.example/x").same_list(&address("https://a.example/y")));
    }
}
