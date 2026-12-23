//! Every Want's held files judged by their Profiles, once for the next-search forecast, the
//! backlog search and the Want list, and kept until something it was read from changes.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use bowerbird_core::id::{PartId, ProfileId, TitleId};
use bowerbird_core::store::{Kept, StoreError};
use bowerbird_core::{LanguagePoints, Profile, Scoring, Title};
use bowerbird_library::media_file::{self, OnDisk};
use bowerbird_profiles::Profiles;
use bowerbird_wants::want::{self, StoredParts, WantedPart, WantedTitles};

use crate::Engine;
use crate::engine::{HeldJudgment, JudgedTitle, Looking, TitleFiles, judge_titles_with};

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

/// What the judging reads that is not in the store, and what it reads kept on its own: a Tag
/// or a Want saved reads no file again.
#[derive(Debug)]
pub(crate) struct JudgedBy {
    parts: Arc<StoredParts>,
    on_disk: Arc<OnDisk>,
    profiles: Arc<BTreeMap<ProfileId, Profile>>,
    scoring: Scoring,
    languages: Vec<LanguagePoints>,
}

impl PartialEq for JudgedBy {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.parts, &other.parts)
            && Arc::ptr_eq(&self.on_disk, &other.on_disk)
            && self.profiles == other.profiles
            && self.scoring == other.scoring
            && self.languages == other.languages
    }
}

pub(crate) type KeptLibrary = Kept<JudgedBy, JudgedLibrary>;

impl Engine {
    pub(crate) async fn judged_library(&self) -> Result<Arc<JudgedLibrary>, StoreError> {
        let profiles = self.inner.plugins.profiles.clone();
        let (saved, scoring) = profiles.saved();
        let languages = self.listed_languages();
        let inner = &self.inner;
        let parts = (inner.store)
            .read_kept(&inner.stored_parts, (), |c| StoredParts::all(c))
            .await?;
        let on_disk = (inner.store)
            .read_kept(&inner.on_disk, (), |c| media_file::on_disk_of_all(c))
            .await?;
        let by = JudgedBy {
            parts: Arc::clone(&parts),
            on_disk: Arc::clone(&on_disk),
            profiles: saved,
            scoring,
            languages: languages.clone(),
        };
        let kept = &self.inner.judged_library;
        (self.inner.store)
            .read_kept(kept, by, move |connection| {
                judge(connection, &profiles, &languages, parts, &on_disk)
            })
            .await
    }
}

fn judge(
    connection: &rusqlite::Connection,
    profiles: &Profiles,
    languages: &[LanguagePoints],
    parts: Arc<StoredParts>,
    on_disk: &OnDisk,
) -> Result<JudgedLibrary, StoreError> {
    let titles = want::wanted_titles(connection)?;
    let listed: Vec<&Title> = titles.iter().collect();
    let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
    let judged = judge_titles_with(
        connection,
        profiles,
        languages,
        &listed,
        Some(&parts),
        |titles| {
            let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
            let files = TitleFiles::of(titles, parts.title_parts(&ids), on_disk);
            Ok((files.into_iter())
                .map(|(id, files)| (id, Arc::new(files)))
                .collect())
        },
    )?;
    let of = |part: &WantedPart| -> Option<&HeldJudgment> {
        judged.get(&part.part.title_id)?.parts.get(&part.part.id)
    };
    let [mut wanted, open, mut off_target] = parts.wanted(connection)?;
    wanted.extend(
        (open.into_iter())
            .filter(|part| of(part).is_some_and(|judged| judged.wants_better(Looking::Open))),
    );
    off_target.retain(|part| of(part).is_some_and(|judged| judged.off_target));
    Ok(JudgedLibrary {
        asked: parts.asked(wanted.iter().chain(&off_target)),
        wanted,
        off_target,
        titles: Arc::new(WantedTitles {
            placed: want::media_paths_of_titles(connection, &ids)?,
            judged: (judged.into_iter())
                .map(|(id, title)| (id, JudgedTitle::served(title)))
                .collect(),
            titles: (titles.into_iter())
                .map(|title| (title.id.clone(), title))
                .collect(),
            parts,
        }),
    })
}
