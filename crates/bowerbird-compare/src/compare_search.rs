//! Compare search: what Bowerbird would have chosen for a grab of theirs it has no choice
//! for, asked once of the Title's Trackers through `title_list_releases`.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use crate::import::ImportSource;
use bowerbird_core::id::{IndexerId, PartId, TitleId};
use bowerbird_core::store::{StoreError, record};
use bowerbird_core::title::comparable;
use bowerbird_core::{
    ChosenWhy, Comparison, Event, ExternalIds, Facts, Kind, OperationError, Part, PartState,
    RuledOut, SearchTerms, Size, WantState, date,
};
use bowerbird_engine::{TitleListReleasesInput, TitleListReleasesOutput};
use bowerbird_library::media_file;
use bowerbird_profiles::Profiles;
use bowerbird_wants::want;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::compare_list::{LOOKBACK, shadow_choices};
use crate::compare_record::compared_from;
use crate::{CompareRecord, ComparedPart};

/// A grab is searched for only in the day after it. Past that, what the Trackers list has
/// moved on, and a Title still not ready is left to its row's cause.
const SEARCH_WITHIN: i64 = 86_400;

/// One search's answer, kept for each record of the grab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompareSearch {
    /// When it searched.
    #[serde(with = "date::stored")]
    pub at: i64,
    /// The Release Best would have taken; none when it would take nothing.
    pub took: Option<String>,
    /// What the search knew of `took`; none when it took nothing, and on a search an older
    /// build kept.
    #[serde(default)]
    pub taken: Option<Taken>,
    /// Their Release was among the Trackers' answers. None when it was refused or a
    /// Tracker failed: an unanswered search says nothing about what they list.
    pub seen: Option<bool>,
    /// Why the Profile or a Rule rules their Release out; none when nothing does or it was
    /// not seen.
    pub their_ruled_out: Option<String>,
    /// Their Release's facts; none when it was not seen or meets no Level, and on a search an
    /// older build kept.
    #[serde(default)]
    pub their_facts: Option<Facts>,
    /// What each Tracker's search came to; none on a search an older build kept.
    #[serde(default)]
    pub terms: Vec<SearchTerms>,
}

/// The Release a search would have taken, as Best judged it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Taken {
    pub indexer_id: IndexerId,
    /// Rounded as the list serves it.
    pub bytes: Option<u64>,
    pub level_name: Option<String>,
    pub facts: Option<Facts>,
    pub why: Option<ChosenWhy>,
    pub compared: Vec<Comparison>,
}

impl CompareSearch {
    /// `their_ruled_out`, but for a file held: then the scores tell.
    pub(crate) fn ruled_out(&self) -> Option<String> {
        (self.their_ruled_out.clone()).filter(|words| !RuledOut::is_not_upgrade(words))
    }

    /// `answer`'s top choice, and how it saw `theirs`, their Release's name.
    pub(crate) fn of(
        answer: Result<TitleListReleasesOutput, OperationError>,
        theirs: &str,
        at: i64,
    ) -> Self {
        let Ok(list) = answer else {
            return Self {
                at,
                took: None,
                taken: None,
                seen: None,
                their_ruled_out: None,
                their_facts: None,
                terms: Vec::new(),
            };
        };
        let best = list.releases.iter().find(|release| release.best);
        let found =
            (list.releases.iter()).find(|release| comparable(&release.name) == comparable(theirs));
        let seen = match found {
            Some(_) => Some(true),
            None if list.out && list.unsearched.is_empty() => Some(false),
            None => None,
        };
        Self {
            at,
            took: best.map(|release| release.name.clone()),
            taken: best.map(|release| Taken {
                indexer_id: release.indexer_id.clone(),
                bytes: release.size.map(Size::bytes),
                level_name: release.level_name.clone(),
                facts: release.facts.clone(),
                why: list.why.clone(),
                compared: release.compared.clone(),
            }),
            seen,
            their_ruled_out: found.and_then(|release| release.ruled_out.clone()),
            their_facts: found.and_then(|release| release.facts.clone()),
            terms: list.terms,
        }
    }
}

/// One grab to search for: a film, an episode, or a pack's episodes of one season.
pub(crate) struct Due {
    pub(crate) source: ImportSource,
    /// Every record of the grab.
    pub(crate) record_ids: Vec<i64>,
    pub(crate) grabbed_at: i64,
    /// Their Release's name.
    pub(crate) release: String,
    pub(crate) input: TitleListReleasesInput,
}

/// One grab's records share a source, a download (else a name), a film or show, and a
/// season.
type Grab = (ImportSource, String, u64, Option<u32>);

/// The grabs to search for at `now`: made since their source is compared and within a day, not
/// searched for before, of Parts Bowerbird holds a file for, wants better than the file
/// held at the grab, and has no Shadow choice for. A Part still to get, or being got, is
/// left to the engine's own search; a Title not matched yet waits for a later poll.
pub(crate) fn due(
    connection: &Connection,
    profiles: &Profiles,
    now: i64,
) -> Result<Vec<Due>, StoreError> {
    let mut grabs: BTreeMap<Grab, Vec<(i64, CompareRecord)>> = BTreeMap::new();
    for (source, id, grab) in unsearched(connection, now - SEARCH_WITHIN)? {
        // A grab before the source is compared costs no Tracker call.
        if compared_from(connection, source)?.is_none_or(|from| grab.at < from) {
            continue;
        }
        let download = (grab.download_id.clone()).unwrap_or_else(|| comparable(&grab.release_name));
        let (show_or_film, season) = match grab.part {
            ComparedPart::Film { tmdb_id } => (tmdb_id, None),
            ComparedPart::Episode {
                tvdb_id, season, ..
            } => (tvdb_id, Some(season)),
        };
        let key = (source, download, show_or_film, season);
        grabs.entry(key).or_default().push((id, grab));
    }
    let Some(from) = (grabs.values().flatten()).map(|(_, grab)| grab.at).min() else {
        return Ok(Vec::new());
    };
    let chosen = chosen_parts(connection, from - LOOKBACK)?;
    let mut titles = HashMap::new();
    let mut due = Vec::new();
    for ((source, ..), records) in grabs {
        if let Some(one) = ready(connection, profiles, &chosen, &mut titles, source, records)? {
            due.push(one);
        }
    }
    Ok(due)
}

/// A grab ready to search for, or none.
fn ready(
    connection: &Connection,
    profiles: &Profiles,
    chosen: &HashMap<PartId, i64>,
    titles: &mut HashMap<TitleId, Option<Vec<Part>>>,
    source: ImportSource,
    records: Vec<(i64, CompareRecord)>,
) -> Result<Option<Due>, StoreError> {
    let Some((_, first)) = records.first() else {
        return Ok(None);
    };
    let grabbed_at = first.at;
    let (kind, ids) = match first.part {
        ComparedPart::Film { tmdb_id } => (
            Kind::Film,
            ExternalIds {
                tmdb_id: Some(tmdb_id),
                ..ExternalIds::default()
            },
        ),
        ComparedPart::Episode { tvdb_id, .. } => (
            Kind::Show,
            ExternalIds {
                tvdb_id: Some(tvdb_id),
                ..ExternalIds::default()
            },
        ),
    };
    let Some(title_id) = want::title_of_ids(connection, kind, &ids)? else {
        return Ok(None);
    };
    let parts = match titles.entry(title_id.clone()) {
        Entry::Occupied(read) => read.into_mut(),
        Entry::Vacant(unread) => unread.insert(looked_for(connection, &title_id)?),
    };
    let Some(parts) = parts else {
        return Ok(None);
    };
    let mut grabbed = Vec::new();
    for (_, grab) in &records {
        let episode = match grab.part {
            ComparedPart::Film { .. } => None,
            ComparedPart::Episode { season, number, .. } => Some((season, number)),
        };
        let part = parts
            .iter()
            .find(|part| part.season.zip(part.number) == episode);
        match part {
            Some(part) if part.state == PartState::Available => grabbed.push(part),
            _ => return Ok(None),
        }
    }
    let chose = |part: &PartId| {
        chosen
            .get(part)
            .is_some_and(|at| *at >= grabbed_at - LOOKBACK)
    };
    if grabbed.iter().any(|part| chose(&part.id)) {
        return Ok(None);
    }
    let at = date::timestamp(grabbed_at);
    let mut wants_better = false;
    for part in &grabbed {
        wants_better |= match media_file::on_disk_at(connection, &part.id, &at)? {
            None => true,
            Some(file) => {
                bowerbird_engine::looks_for_better(connection, profiles, &part.id, &file)?
            }
        };
    }
    if !wants_better {
        return Ok(None);
    }
    let (season, episode) = match grabbed.as_slice() {
        [one] => (one.season, one.number),
        more => (more.first().and_then(|part| part.season), None),
    };
    Ok(Some(Due {
        source,
        record_ids: records.iter().map(|(id, _)| *id).collect(),
        grabbed_at,
        release: first.release_name.clone(),
        input: TitleListReleasesInput {
            title_id: Some(title_id),
            kind: None,
            ids: ExternalIds::default(),
            profile_id: None,
            tags: Vec::new(),
            tags_removed: Vec::new(),
            season,
            episode,
            progress: false,
            follow: false,
        },
    }))
}

/// A Title's Parts, read once for all its grabs; none for one Bowerbird does not look for.
fn looked_for(
    connection: &Connection,
    title_id: &TitleId,
) -> Result<Option<Vec<Part>>, StoreError> {
    let looking =
        want::of_title(connection, title_id)?.is_some_and(|want| want.state != WantState::Canceled);
    if !looking || want::title(connection, title_id)?.removed {
        return Ok(None);
    }
    want::parts(connection, title_id).map(Some)
}

/// Each grab from `from` on with no search kept, oldest first.
fn unsearched(
    connection: &Connection,
    from: i64,
) -> Result<Vec<(ImportSource, i64, CompareRecord)>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT source, id, body FROM compare_record AS grab
         WHERE json_extract(body, '$.at') >= ?1
             AND json_extract(body, '$.kind') = 'grabbed'
             AND NOT EXISTS (SELECT 1 FROM compare_search AS searched
                 WHERE searched.source = grab.source AND searched.id = grab.id)
         ORDER BY json_extract(body, '$.at'), id",
    )?;
    let rows = statement
        .query_map([date::timestamp(from)], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut grabs = Vec::new();
    for (source, id, body) in rows {
        let Ok(source) = source.parse() else { continue };
        grabs.push((
            source,
            id,
            record::decode("compare_record", &id.to_string(), &body)?,
        ));
    }
    Ok(grabs)
}

/// Each Part a Shadow choice from `from` on names, with its newest choice's time.
fn chosen_parts(connection: &Connection, from: i64) -> Result<HashMap<PartId, i64>, StoreError> {
    let mut chosen = HashMap::new();
    for (at, event) in shadow_choices(connection, &date::timestamp(from))? {
        if let Event::TitleShadowMatched { parts, .. } = event {
            for part in parts {
                let newest = chosen.entry(part.id).or_insert(at);
                *newest = (*newest).max(at);
            }
        }
    }
    Ok(chosen)
}

/// Keeps `search` for each of a grab's records.
pub(crate) fn keep(
    connection: &mut Connection,
    source: ImportSource,
    record_ids: &[i64],
    search: &CompareSearch,
) -> Result<(), StoreError> {
    let transaction = connection.transaction()?;
    {
        let mut insert = transaction.prepare(
            "INSERT INTO compare_search (source, id, body) VALUES (?1, ?2, ?3)
             ON CONFLICT DO NOTHING",
        )?;
        let body = record::encode(search)?;
        for id in record_ids {
            insert.execute((source.as_str(), id, &body))?;
        }
    }
    transaction.commit()?;
    Ok(())
}

/// The search kept for each record of a grab from `from` on, by source and record id.
pub(crate) fn kept(
    connection: &Connection,
    from: &str,
) -> Result<HashMap<(ImportSource, i64), CompareSearch>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT searched.source, searched.id, searched.body
         FROM compare_record AS grab
             JOIN compare_search AS searched
                 ON searched.source = grab.source AND searched.id = grab.id
         WHERE json_extract(grab.body, '$.at') >= ?1",
    )?;
    let rows = statement
        .query_map([from], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut kept = HashMap::new();
    for (source, id, body) in rows {
        let Ok(source) = source.parse() else { continue };
        kept.insert(
            (source, id),
            record::decode("compare_search", &id.to_string(), &body)?,
        );
    }
    Ok(kept)
}

/// Every search kept of `source`, by record id.
pub fn searches(
    connection: &Connection,
    source: ImportSource,
) -> Result<Vec<(i64, CompareSearch)>, StoreError> {
    let mut statement =
        connection.prepare("SELECT id, body FROM compare_search WHERE source = ?1 ORDER BY id")?;
    let rows = statement
        .query_map([source.as_str()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, body)| {
            Ok((
                id,
                record::decode("compare_search", &id.to_string(), &body)?,
            ))
        })
        .collect()
}
