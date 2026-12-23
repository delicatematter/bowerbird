//! Every Want's held files judged by their Profiles, once for the next-search forecast, the
//! backlog search and the Want list, and kept until something it was read from changes.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use bowerbird_core::id::{PartId, ProfileId, TitleId};
use bowerbird_core::store::{Kept, StoreError};
use bowerbird_core::{LanguagePoints, Profile, Scoring, Title};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want::{self, StoredParts, WantedPart, WantedTitles};

use crate::Engine;
use crate::engine::{HeldJudgment, JudgedTitle, Looking, judge_titles};

#[derive(Debug)]
pub(crate) struct JudgedLibrary {
    /// Each matched Want's missing Parts, and each open one's held Parts whose Profile wants
    /// better.
    pub wanted: Vec<WantedPart>,
    /// Each fulfilled Want's Parts whose file is off target: searched last (#2142).
    pub off_target: Vec<WantedPart>,
    /// [`want::asked`] of all those.
    pub asked: HashSet<PartId>,
    pub titles: Arc<WantedTitles>,
}

impl JudgedLibrary {
    /// What the backlog search works over, in its order. While catching up after a gap the
    /// off-target ones are left out, so the catch-up pace never takes them.
    pub fn backlog(&self, catch_up: Option<i64>) -> (Vec<WantedPart>, Vec<WantedPart>) {
        let last = match catch_up {
            Some(_) => Vec::new(),
            None => self.off_target.clone(),
        };
        (self.wanted.clone(), last)
    }
}

/// What the judging reads that is not in the store.
#[derive(Debug, PartialEq)]
pub(crate) struct JudgedBy {
    profiles: Arc<BTreeMap<ProfileId, Profile>>,
    scoring: Scoring,
    languages: Vec<LanguagePoints>,
}

pub(crate) type KeptLibrary = Kept<JudgedBy, JudgedLibrary>;

impl Engine {
    pub(crate) async fn judged_library(&self) -> Result<Arc<JudgedLibrary>, StoreError> {
        let profiles = self.inner.plugins.profiles.clone();
        let (saved, scoring) = profiles.saved();
        let languages = self.listed_languages();
        let by = JudgedBy {
            profiles: saved,
            scoring,
            languages: languages.clone(),
        };
        let kept = &self.inner.judged_library;
        (self.inner.store)
            .read_kept(kept, by, move |connection| {
                judge(connection, &profiles, &languages)
            })
            .await
    }
}

fn judge(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    languages: &[LanguagePoints],
) -> Result<JudgedLibrary, StoreError> {
    let titles = want::wanted_titles(connection)?;
    let titles: Vec<&Title> = titles.iter().collect();
    let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
    let stored = StoredParts::read(connection, &ids)?;
    let judged = judge_titles(
        connection,
        profiles,
        languages,
        &titles,
        (None, Some(&stored)),
    )?;
    let of = |part: &WantedPart| -> Option<&HeldJudgment> {
        judged.get(&part.part.title_id)?.parts.get(&part.part.id)
    };
    let mut wanted = want::missing(connection)?;
    wanted.extend(
        (want::available(connection)?.into_iter())
            .filter(|part| of(part).is_some_and(|judged| judged.wants_better(Looking::Open))),
    );
    let off_target: Vec<WantedPart> = (want::available_done(connection)?.into_iter())
        .filter(|part| of(part).is_some_and(|judged| judged.off_target))
        .collect();
    let parts: Vec<PartId> = (wanted.iter().chain(&off_target))
        .map(|part| part.part.id.clone())
        .collect();
    Ok(JudgedLibrary {
        asked: want::asked(connection, &parts)?,
        wanted,
        off_target,
        titles: Arc::new(WantedTitles {
            parts: Arc::new(stored),
            judged: (judged.into_iter())
                .map(|(id, title)| (id, JudgedTitle::served(title)))
                .collect(),
        }),
    })
}
