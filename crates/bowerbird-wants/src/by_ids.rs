//! Titles found by their ids without a scan of them all.

use std::collections::{BTreeSet, HashMap};

use bowerbird_core::ExternalIds;

/// Titles of one Kind, each by every id it holds.
#[derive(Debug)]
pub(crate) struct ByIds<T> {
    titles: Vec<(ExternalIds, T)>,
    tmdb: HashMap<u64, Vec<usize>>,
    imdb: HashMap<String, Vec<usize>>,
    tvdb: HashMap<u64, Vec<usize>>,
}

impl<T> Default for ByIds<T> {
    fn default() -> Self {
        Self {
            titles: Vec::new(),
            tmdb: HashMap::new(),
            imdb: HashMap::new(),
            tvdb: HashMap::new(),
        }
    }
}

impl<T> ByIds<T> {
    pub(crate) fn add(&mut self, ids: ExternalIds, title: T) {
        let at = self.titles.len();
        if let Some(id) = ids.tmdb_id {
            self.tmdb.entry(id).or_default().push(at);
        }
        if let Some(id) = &ids.imdb_id {
            self.imdb.entry(id.clone()).or_default().push(at);
        }
        if let Some(id) = ids.tvdb_id {
            self.tvdb.entry(id).or_default().push(at);
        }
        self.titles.push((ids, title));
    }

    /// The Titles `ids` name ([`ExternalIds::same_title`]), in the order added.
    pub(crate) fn same(&self, ids: &ExternalIds) -> impl Iterator<Item = &T> {
        let sharing = [
            ids.tmdb_id.and_then(|id| self.tmdb.get(&id)),
            (ids.imdb_id.as_ref()).and_then(|id| self.imdb.get(id)),
            ids.tvdb_id.and_then(|id| self.tvdb.get(&id)),
        ];
        let sharing: BTreeSet<usize> = sharing.into_iter().flatten().flatten().copied().collect();
        (sharing.into_iter())
            .filter_map(|at| self.titles.get(at))
            .filter(|(theirs, _)| theirs.same_title(ids) == Some(true))
            .map(|(_, title)| title)
    }
}
