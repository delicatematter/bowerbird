//! Follows the Lists: each film and show on one that Bowerbird does not have is asked for.

use std::collections::BTreeMap;

use bowerbird_core::id::ListId;
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::{ConfigKind as _, EventBus, Kind, KindReceiver, Scope, TagOrigin};
use bowerbird_profiles::Profiles;
use bowerbird_secrets::{Plaintext, SecretUse, Secrets};
use bowerbird_wants::listed::{self, HadByIds, Identity};
use bowerbird_wants::recheck_profile;
use bowerbird_wants::want::{AdoptKeptOf, NewWant, PickOf, Picked, UnplaceableOf};
use schemars::JsonSchema;
use serde::Serialize;

use crate::barred::Barred;
use crate::list::{List, ListSource};
use crate::read::{Entries, Entry, ReadError, Readers};

/// Titles read back in one transaction.
const NOTED_AT_ONCE: usize = 200;

/// What following needs of the rest of Bowerbird: the same as title_create does.
#[derive(Clone)]
pub struct Handles {
    pub store: Store,
    pub bus: EventBus,
    pub secrets: Secrets,
    pub profiles: Profiles,
    pub unplaceable_of: UnplaceableOf,
    pub adopt_kept_of: AdoptKeptOf,
    pub pick_of: PickOf,
}

/// Every List in Config, with what reads one and asks for what is on it.
#[derive(Clone)]
pub struct Lists {
    pub(crate) lists: KindReceiver<List>,
    pub(crate) readers: Readers,
    pub(crate) handles: Handles,
}

/// What one run over the Lists did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Followed {
    pub read: usize,
    /// Those that did not answer.
    pub failed: Vec<ListId>,
    /// Titles asked for.
    pub wanted: usize,
    /// Titles no Media path takes: the next run asks again.
    pub nowhere: usize,
}

/// The films and shows on a List, by what following it does with them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Counts {
    pub total: usize,
    /// In the Library or wanted: each keeps its Profile, Scope and Locked.
    pub known: usize,
    /// Removed or canceled in Bowerbird: not asked for again.
    pub away: usize,
    /// Kept from lists by the Radarr or Sonarr that setup read.
    pub barred: usize,
    /// With no TMDB, TheTVDB or IMDb id.
    pub unidentified: usize,
    pub wanted: usize,
}

/// A List's entries against what Bowerbird has.
pub(crate) struct Sorted {
    pub counts: Counts,
    pub known: Vec<listed::Had>,
    pub new: Vec<Entry>,
}

pub(crate) fn sorted(entries: Entries, had: &HadByIds, barred: &Barred) -> Sorted {
    let mut counts = Counts {
        total: entries.len(),
        unidentified: entries.without,
        ..Counts::default()
    };
    let (mut known, mut new) = (Vec::new(), Vec::new());
    for entry in entries.with_ids {
        if let Some(had) = had.get(entry.kind, &entry.ids) {
            counts.away += usize::from(had.away);
            counts.known += usize::from(!had.away);
            known.push(had.clone());
        } else if barred.has(entry.kind, &entry.ids) {
            counts.barred += 1;
        } else {
            counts.wanted += 1;
            new.push(entry);
        }
    }
    Sorted { counts, known, new }
}

impl Lists {
    pub fn new(lists: KindReceiver<List>, readers: Readers, handles: Handles) -> Self {
        Self {
            lists,
            readers,
            handles,
        }
    }

    /// Whether any List is on.
    pub fn any_on(&self) -> bool {
        self.lists.borrow().values().any(|list| list.enabled)
    }

    /// Keeps what each List reads, off ones too: one that reads another place than before is on no
    /// Title from here on.
    pub async fn settle(&self, by: &str) -> Result<(), StoreError> {
        let lists: BTreeMap<ListId, List> = (**self.lists.borrow()).clone();
        for (id, list) in lists {
            self.settle_one(&id, &identity(&list, None), by).await?;
        }
        Ok(())
    }

    async fn settle_one(
        &self,
        id: &ListId,
        identity: &Identity,
        by: &str,
    ) -> Result<(), StoreError> {
        let (bus, id) = (self.handles.bus.clone(), id.clone());
        let (identity, by) = (identity.clone(), by.to_owned());
        (self.handles.store)
            .call(move |connection| listed::settle(connection, &bus, &id, &identity, &by))
            .await
    }

    /// Whose watchlist a Plex List's token opens; `None` for another kind, or when Plex did not
    /// say.
    async fn account(&self, list: &List, secret: Option<&Plaintext>) -> Option<String> {
        if list.kind != ListSource::PlexWatchlist {
            return None;
        }
        match self.readers.plex_account(secret?).await {
            Ok(account) => Some(account),
            Err(error) => {
                tracing::warn!(%error, "whose Plex watchlist a List is was not read");
                None
            }
        }
    }

    /// Reads each List that is on, and asks for what is new on it. One that does not answer changes
    /// nothing, and the others go on.
    pub async fn follow(&self, by: &str) -> Result<Followed, StoreError> {
        self.settle(by).await?;
        let lists: BTreeMap<ListId, List> = (**self.lists.borrow()).clone();
        let mut followed = Followed::default();
        for (id, list) in lists.into_iter().filter(|(_, list)| list.enabled) {
            let secret = self.secret(&id, &list);
            match self.readers.read(&list, secret.as_ref()).await {
                Ok(entries) => {
                    followed.read += 1;
                    let identity = identity(&list, self.account(&list, secret.as_ref()).await);
                    self.follow_one((&id, &identity), &list, entries, by, &mut followed)
                        .await?;
                }
                Err(error) => {
                    tracing::warn!(list = %id, %error, "a List was not read");
                    followed.failed.push(id);
                }
            }
        }
        Ok(followed)
    }

    /// The List's Secret, if it is set.
    pub(crate) fn secret(&self, id: &ListId, list: &List) -> Option<Plaintext> {
        let (field, name) = list.secret()?;
        let used = SecretUse {
            field: Some(field.to_owned()),
            ..SecretUse::item(List::KEY, id.clone())
        };
        self.handles.secrets.get(name, used)
    }

    pub(crate) async fn sort(&self, entries: Entries) -> Result<Sorted, StoreError> {
        (self.handles.store)
            .call(move |connection| {
                let had = HadByIds::read(connection)?;
                Ok(sorted(entries, &had, &Barred::read(connection)?))
            })
            .await
    }

    async fn follow_one(
        &self,
        (id, identity): (&ListId, &Identity),
        list: &List,
        entries: Entries,
        by: &str,
        followed: &mut Followed,
    ) -> Result<(), StoreError> {
        // Changed since it was read: the next run reads it as it is now.
        if self.lists.borrow().get(id) != Some(list) {
            return Ok(());
        }
        self.settle_one(id, identity, by).await?;
        let Sorted { known, new, .. } = self.sort(entries).await?;
        let unnoted: Vec<_> = (known.into_iter())
            .filter(|had| !had.lists.contains(id))
            .map(|had| had.title_id)
            .collect();
        for titles in unnoted.chunks(NOTED_AT_ONCE) {
            let (bus, id, by) = (self.handles.bus.clone(), id.clone(), by.to_owned());
            let (titles, identity) = (titles.to_vec(), identity.clone());
            (self.handles.store)
                .call(move |connection| {
                    listed::note(connection, &bus, (&id, &identity), &titles, &by)
                })
                .await?;
        }
        for entry in new {
            // Turned off, changed or removed meanwhile: a changed one is read again.
            if self.lists.borrow().get(id) != Some(list) {
                break;
            }
            match self.ask((id, identity), list, entry, by).await {
                Ok(asked) => followed.wanted += usize::from(asked),
                Err(StoreError::Conflict(why)) => {
                    tracing::debug!(list = %id, why, "a Title on a List was not asked for");
                    followed.nowhere += 1;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    async fn ask(
        &self,
        (id, identity): (&ListId, &Identity),
        list: &List,
        entry: Entry,
        by: &str,
    ) -> Result<bool, StoreError> {
        let handles = self.handles.clone();
        let picked = Picked {
            media_path_id: None,
            tags: (list.tags.iter())
                .map(|tag| (tag.clone(), TagOrigin::Added))
                .collect(),
            described: (handles.pick_of.described)(entry.kind, entry.ids.clone()).await,
        };
        let input = NewWant {
            name: named(&entry),
            kind: entry.kind,
            year: entry.year,
            ids: entry.ids,
            // Every season and new episodes, no specials.
            scope: Scope::default(),
            profile_id: list.profile.clone(),
        };
        let (id, identity, by) = (id.clone(), identity.clone(), by.to_owned());
        let store = handles.store.clone();
        store
            .call(move |connection| {
                recheck_profile(&handles.profiles, &input.profile_id)?;
                listed::ask(
                    connection,
                    &handles.bus,
                    input,
                    (&id, &identity),
                    &picked,
                    &handles.unplaceable_of,
                    &handles.adopt_kept_of,
                    &by,
                )
            })
            .await
    }

    pub(crate) async fn counted(
        &self,
        list: &List,
        secret: Option<&Plaintext>,
    ) -> Result<Result<Counts, ReadError>, StoreError> {
        match self.readers.read(list, secret).await {
            Ok(entries) => Ok(Ok(self.sort(entries).await?.counts)),
            Err(error) => Ok(Err(error)),
        }
    }
}

fn identity(list: &List, account: Option<String>) -> Identity {
    Identity {
        place: list.reads(),
        account,
    }
}

/// Its name, or its id until its match names it.
fn named(entry: &Entry) -> String {
    let ids = &entry.ids;
    if !entry.name.trim().is_empty() {
        return entry.name.trim().to_owned();
    }
    let tmdb = ids.tmdb_id.map(|id| format!("TMDB {id}"));
    let tvdb = || ids.tvdb_id.map(|id| format!("TheTVDB {id}"));
    let unnamed = || match entry.kind {
        Kind::Film => "Film".to_owned(),
        Kind::Show => "Show".to_owned(),
    };
    tmdb.or_else(tvdb)
        .or_else(|| ids.imdb_id.clone())
        .unwrap_or_else(unnamed)
}
