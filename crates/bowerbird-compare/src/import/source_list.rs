//! The lists a Radarr or Sonarr adds Titles from, each as the List here that reads the same.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bowerbird_core::id::{ConfigItemId, ListId};
use bowerbird_core::{
    ConfigKind as _, ErrorKind, Kind, OperationError, Tag, config::nests, text_enum,
};
use bowerbird_lists::{List, ListSource, Readers};
use bowerbird_secrets::{Plaintext, SecretName, Secrets};
use bowerbird_settings::config::{Change, Config};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::import::import_source::ImportSource;
use crate::import::source_profile::SourceProfile;

/// `/api/v3/importlist`, only the fields read. Radarr has `enabled`, `enable_auto` and `monitor`,
/// Sonarr the last three.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ImportList {
    name: String,
    implementation: String,
    implementation_name: String,
    fields: Vec<ListField>,
    tags: Vec<u64>,
    quality_profile_id: u64,
    enabled: Option<bool>,
    enable_auto: Option<bool>,
    monitor: Option<String>,
    enable_automatic_add: Option<bool>,
    should_monitor: Option<String>,
    monitor_new_items: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ListField {
    name: String,
    value: Value,
}

/// One Title a person kept its lists from adding, at either: `/api/v3/exclusions` of Radarr,
/// `/api/v3/importlistexclusion` of Sonarr.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Exclusion {
    tmdb_id: Option<u64>,
    tvdb_id: Option<u64>,
}

/// What one Radarr or Sonarr has of lists.
#[derive(Default)]
pub(crate) struct TheirLists {
    pub lists: Vec<ImportList>,
    pub excluded: Vec<Exclusion>,
    pub tags: HashMap<u64, String>,
    pub profiles: Vec<SourceProfile>,
}

text_enum! {
    /// Why one is not brought in.
    pub enum ListLeftOut ("reason a list is left out") {
        /// Bowerbird reads no list of its kind.
        Kind = "kind",
        /// Its address or name is none a List may have.
        Address = "address",
    }
}

/// One of a source's lists, and what becomes of it here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceList {
    pub name: String,
    /// Its kind here; none for one left out.
    pub kind: Option<ListSource>,
    /// Its kind as the source names it.
    pub their_kind: String,
    pub left_out: Option<ListLeftOut>,
    /// What it reads: two with the same become one List. None for one left out.
    pub reads: Option<String>,
    /// It comes in off, and is read once it has a Trakt Client ID.
    pub needs_key: bool,
    /// It comes in off: the source does not add from it by itself, or takes only part of a show.
    pub off: bool,
    /// A List here reads the same already.
    pub here: bool,
}

/// A list as it comes in. The token never leaves the server.
#[derive(Clone)]
struct Theirs {
    list: List,
    token: Option<Plaintext>,
}

impl ImportList {
    fn text(&self, field: &str) -> Option<&str> {
        let found = (self.fields.iter()).find(|one| one.name.eq_ignore_ascii_case(field))?;
        found
            .value
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    fn number(&self, field: &str) -> Option<u64> {
        let found = (self.fields.iter()).find(|one| one.name.eq_ignore_ascii_case(field))?;
        found.value.as_u64()
    }

    /// The source adds from it by itself: every film, or every season and new episodes of a show.
    fn adds(&self, source: ImportSource) -> bool {
        match source {
            ImportSource::Radarr => {
                self.enabled == Some(true)
                    && self.enable_auto == Some(true)
                    && self.monitor.as_deref() != Some("none")
            }
            ImportSource::Sonarr => {
                let all = |word: &Option<String>| word.as_deref().is_none_or(|word| word == "all");
                self.enable_automatic_add == Some(true)
                    && all(&self.should_monitor)
                    && all(&self.monitor_new_items)
            }
        }
    }

    /// As its kind is named to a person.
    fn their_kind(&self) -> String {
        let named = match (self.implementation.as_str(), self.number("traktListType")) {
            ("TraktUserImport", Some(1)) => "Trakt watched",
            ("TraktUserImport", Some(2)) => "Trakt collection",
            _ if self.implementation_name.is_empty() => &self.implementation,
            _ => &self.implementation_name,
        };
        named.to_owned()
    }

    /// The List here that reads the same, off and with no Secret named yet.
    fn as_list(&self) -> Result<Theirs, ListLeftOut> {
        let mut token = None;
        let mut list = List {
            kind: ListSource::Address,
            token: None,
            client_id: None,
            user: None,
            list: None,
            url: None,
            profile: bowerbird_core::id::ProfileId::new(""),
            tags: Vec::new(),
            enabled: false,
        };
        match self.implementation.as_str() {
            "PlexImport" => {
                list.kind = ListSource::PlexWatchlist;
                token = self
                    .text("accessToken")
                    .map(|token| Plaintext::new(token.to_owned()));
            }
            "TraktListImport" => {
                list.kind = ListSource::Trakt;
                list.user = self.text("username").map(str::to_owned);
                // A Trakt list's address holds its name in this form.
                let words = self.text("listname").ok_or(ListLeftOut::Address)?;
                list.list = Some(slug(words)).filter(|name| !name.is_empty());
            }
            "TraktUserImport" if self.number("traktListType").unwrap_or_default() == 0 => {
                list.kind = ListSource::Trakt;
                let user = self.text("username").or_else(|| self.text("authUser"));
                list.user = user.map(str::to_owned);
            }
            // The list's page; its JSON is one step below.
            "MDBListImport" => {
                let page = self.text("listId").ok_or(ListLeftOut::Address)?;
                list.url = Some(format!("{}/json", page.trim_end_matches('/')));
            }
            "RadarrListImport" => list.url = self.text("url").map(str::to_owned),
            "CustomImport" => list.url = self.text("baseUrl").map(str::to_owned),
            _ => return Err(ListLeftOut::Kind),
        }
        let refused = !list.validate().is_empty();
        if refused || (list.kind == ListSource::PlexWatchlist && token.is_none()) {
            return Err(ListLeftOut::Address);
        }
        Ok(Theirs { list, token })
    }
}

/// What a List reads, in one text; a Plex watchlist's account is behind its token.
fn reads(list: &List) -> String {
    let user = list.user.as_deref().unwrap_or_default().to_lowercase();
    match (list.kind, list.list.as_deref()) {
        (ListSource::PlexWatchlist, _) => list.kind.to_string(),
        (ListSource::Trakt, None) => format!("{} {user}", list.kind),
        (ListSource::Trakt, Some(name)) => format!("{} {user}/{}", list.kind, name.to_lowercase()),
        (ListSource::Address, _) => {
            let url = list.url.as_deref().unwrap_or_default();
            format!("{} {}", list.kind, url.trim_end_matches('/'))
        }
    }
}

/// Lowercase ASCII words joined by `-`.
fn slug(name: &str) -> String {
    let name = name.to_lowercase();
    let words: Vec<&str> = (name.split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect();
    words.join("-")
}

/// Reads the Lists Config holds, and saves those an Import brings.
#[derive(Clone)]
pub(crate) struct BringLists {
    pub config: Config,
    pub secrets: Secrets,
    pub readers: Readers,
}

/// A List Config holds, with the Plex token it names.
struct Held {
    id: ListId,
    list: Option<List>,
    token: Option<Plaintext>,
}

/// A source's lists, with the Profile each quality profile takes, by its id there, and the names
/// of the lists a person ticked.
pub(crate) struct Chosen {
    pub source: ImportSource,
    pub theirs: TheirLists,
    pub profiles: BTreeMap<u64, bowerbird_core::id::ProfileId>,
    pub default: bowerbird_core::id::ProfileId,
    pub ticked: Vec<String>,
}

/// A List about to be saved.
struct Coming {
    source: ImportSource,
    name: String,
    theirs: Theirs,
    on: bool,
}

impl BringLists {
    async fn held(&self) -> Result<Vec<Held>, OperationError> {
        let config = self.config.clone();
        let kinds = bowerbird_core::blocking(move || config.list(Some(List::KEY))).await??;
        let items = kinds.into_iter().flat_map(|kind| kind.items);
        Ok(items
            .map(|item| {
                let list: Option<List> =
                    item.item.and_then(|item| serde_json::from_value(item).ok());
                let token = (list.as_ref())
                    .and_then(|list| list.token.as_ref())
                    .and_then(|name| self.secrets.peek(name));
                Held {
                    id: ListId::from(item.id),
                    list,
                    token,
                }
            })
            .collect())
    }

    /// Each of a source's lists as a person sees it before bringing any.
    pub(crate) async fn shown(
        &self,
        source: ImportSource,
        theirs: &TheirLists,
    ) -> Result<Vec<SourceList>, OperationError> {
        let held = self.held().await?;
        let shown = theirs.lists.iter().map(|one| {
            let left = SourceList {
                name: one.name.clone(),
                kind: None,
                their_kind: one.their_kind(),
                left_out: None,
                reads: None,
                needs_key: false,
                off: false,
                here: false,
            };
            match one.as_list() {
                Err(why) => SourceList {
                    left_out: Some(why),
                    ..left
                },
                Ok(theirs) => SourceList {
                    kind: Some(theirs.list.kind),
                    reads: Some(reads(&theirs.list)),
                    needs_key: theirs.list.kind == ListSource::Trakt,
                    off: !one.adds(source),
                    here: held.iter().any(|held| same(held, &theirs, &[])),
                    ..left
                },
            }
        });
        Ok(shown.collect())
    }

    /// Saves the ticked lists, each once: one both apps follow is one List, and one a List here
    /// reads already is left as it is.
    pub(crate) async fn bring(&self, chosen: Vec<Chosen>, by: &str) -> Result<(), OperationError> {
        let mut coming: Vec<Coming> = Vec::new();
        for of in &chosen {
            for name in &of.ticked {
                let field = format!("{}_lists", of.source.as_str());
                let refused = |why: &str| {
                    OperationError::new(ErrorKind::InvalidInput, format!("{field}: {name}: {why}"))
                };
                let one = (of.theirs.lists.iter())
                    .find(|one| one.name == *name)
                    .ok_or_else(|| refused("no such list"))?;
                let mut theirs = one.as_list().map_err(|_| refused("cannot be brought in"))?;
                theirs.list.profile = (of.profiles.get(&one.quality_profile_id))
                    .unwrap_or(&of.default)
                    .clone();
                theirs.list.tags = (one.tags.iter())
                    .filter_map(|id| Tag::new(of.theirs.tags.get(id)?))
                    .filter(|tag| Tag::check_added([tag]).is_ok())
                    .collect();
                coming.push(Coming {
                    source: of.source,
                    name: name.clone(),
                    on: one.adds(of.source) && theirs.list.kind != ListSource::Trakt,
                    theirs,
                });
            }
        }
        if coming.is_empty() {
            return Ok(());
        }
        let held = self.held().await?;
        let accounts = self.accounts(&coming, &held).await;
        coming.retain(|one| !held.iter().any(|held| same(held, &one.theirs, &accounts)));
        let coming = joined(coming, &accounts)?;
        let mut taken: BTreeSet<ConfigItemId> = (held.iter())
            .map(|held| ConfigItemId::from(held.id.clone()))
            .collect();
        let (mut changes, mut secrets) = (Vec::new(), BTreeMap::new());
        for Coming {
            name, theirs, on, ..
        } in coming
        {
            let id = new_id(&name, &mut taken)?;
            let mut list = theirs.list;
            list.enabled = on;
            if let Some(token) = theirs.token {
                let secret = format!("{}.{id}.token", List::KEY);
                let secret = SecretName::try_new(secret)
                    .map_err(|error| OperationError::new(ErrorKind::Internal, error))?;
                list.token = Some(secret.clone());
                secrets.insert(secret, token);
            }
            let item = serde_json::to_value(&list)
                .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
            changes.push(Change {
                kind: List::KEY.to_owned(),
                id,
                item: Some(item),
                was: None,
                renamed_from: None,
            });
        }
        if !changes.is_empty() {
            self.config.save_own(changes, secrets, by).await?;
        }
        Ok(())
    }

    /// Whose each Plex token is, asked only where two differ. One that does not answer stays
    /// its own.
    async fn accounts(&self, coming: &[Coming], held: &[Held]) -> Vec<(String, String)> {
        let of_coming = coming.iter().filter_map(|one| one.theirs.token.as_ref());
        let tokens: BTreeSet<&str> = of_coming
            .clone()
            .chain(held.iter().filter_map(|held| held.token.as_ref()))
            .map(Plaintext::expose)
            .collect();
        if tokens.len() < 2 || of_coming.count() == 0 {
            return Vec::new();
        }
        let mut accounts = Vec::new();
        for token in tokens {
            match self
                .readers
                .plex_account(&Plaintext::new(token.to_owned()))
                .await
            {
                Ok(account) => accounts.push((token.to_owned(), account)),
                Err(error) => tracing::warn!(%error, "whose Plex watchlist a list is was not read"),
            }
        }
        accounts
    }
}

/// Whether both tokens are of one account.
fn same_account(
    a: Option<&Plaintext>,
    b: Option<&Plaintext>,
    accounts: &[(String, String)],
) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    let of = |token: &str| {
        (accounts.iter())
            .find(|(one, _)| one == token)
            .map(|(_, of)| of)
    };
    a.expose() == b.expose() || of(a.expose()).is_some_and(|one| of(b.expose()) == Some(one))
}

fn same(held: &Held, theirs: &Theirs, accounts: &[(String, String)]) -> bool {
    let list = held.list.as_ref();
    list.is_some_and(|list| list.same_list(&theirs.list))
        || same_account(held.token.as_ref(), theirs.token.as_ref(), accounts)
}

/// One of each list, with the Tags of both. It is on only when both apps add from it by
/// themselves; two different Profiles are the person's to settle.
fn joined(
    coming: Vec<Coming>,
    accounts: &[(String, String)],
) -> Result<Vec<Coming>, OperationError> {
    let mut all: Vec<Coming> = Vec::new();
    for one in coming {
        let twin = all.iter_mut().find(|had| {
            had.theirs.list.same_list(&one.theirs.list)
                || same_account(
                    had.theirs.token.as_ref(),
                    one.theirs.token.as_ref(),
                    accounts,
                )
        });
        let Some(had) = twin else {
            all.push(one);
            continue;
        };
        let (kept, other) = (&had.theirs.list.profile, &one.theirs.list.profile);
        if kept != other {
            return Err(OperationError::new(
                ErrorKind::Conflict,
                format!(
                    "{} of {} and {} of {} are one list, and a List has one Profile: give both quality profiles the same one, or import the list from one of them",
                    had.name,
                    had.source.display_name(),
                    one.name,
                    one.source.display_name(),
                ),
            ));
        }
        for tag in one.theirs.list.tags {
            if !had.theirs.list.tags.contains(&tag) {
                had.theirs.list.tags.push(tag);
            }
        }
        had.on &= one.on;
    }
    Ok(all)
}

/// Its name in an id's charset, numbered while taken; the add page is at `new`.
fn new_id(name: &str, taken: &mut BTreeSet<ConfigItemId>) -> Result<ConfigItemId, OperationError> {
    let short: String = slug(name).chars().take(40).collect();
    let base = match short.trim_end_matches('-') {
        "" => "list",
        short => short,
    };
    let mut n = 1;
    loop {
        let id = if n == 1 {
            base.to_owned()
        } else {
            format!("{base}-{n}")
        };
        let id = ConfigItemId::try_new(id)
            .map_err(|error| OperationError::new(ErrorKind::Internal, error.to_string()))?;
        if id.as_str() != "new" && !taken.iter().any(|one| *one == id || nests(one, &id)) {
            taken.insert(id.clone());
            return Ok(id);
        }
        n += 1;
    }
}

/// The Titles kept from its lists: a film's TMDB ids, or a show's TheTVDB ids.
pub(crate) fn barred(source: ImportSource, excluded: &[Exclusion]) -> (Kind, Vec<u64>) {
    let positive = |id: Option<u64>| id.filter(|id| *id > 0);
    match source {
        ImportSource::Radarr => (
            Kind::Film,
            excluded
                .iter()
                .filter_map(|one| positive(one.tmdb_id))
                .collect(),
        ),
        ImportSource::Sonarr => (
            Kind::Show,
            excluded
                .iter()
                .filter_map(|one| positive(one.tvdb_id))
                .collect(),
        ),
    }
}
