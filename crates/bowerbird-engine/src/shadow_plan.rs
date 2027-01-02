//! What leaving Shadow does (BEHAVIORS 5.13): `shadow_plan` lists the Titles whose files a file at
//! their Profile's target would replace, `shadow_leave` queues, locks or skips them. The mode
//! itself is `settings_save`'s.

use std::collections::{BTreeSet, HashMap, HashSet};

use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::Unchecked;
use bowerbird_core::store::StoreError;
use bowerbird_core::{
    CallContext, Kind, LevelResolution, Modifier, Operation, OperationError, PartState, Quality,
    Resolution, Source, Title, ToolClass, text_enum,
};
use bowerbird_library::media_file;
use bowerbird_profiles::{CompiledProfile, Profiles, pre_release};
use bowerbird_titles::want::{self, TitleChange, TitleFilter};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{Engine, Looking, TitleFiles};
use crate::{job, task};

/// Seconds between the searches Queue spreads out: ten a day.
pub(crate) const SEARCH_SPACING: i64 = 24 * 60 * 60 / 10;

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShadowPlanInput {
    /// Only this title.
    #[serde(default)]
    pub title_id: Option<TitleId>,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct ShadowPlanOutput {
    /// Titles that hold a file.
    pub titles: u32,
    /// Titles that miss something with a shadow choice: active downloads it.
    pub missing_titles: u32,
    /// By name.
    pub unmet: Vec<UnmetTitle>,
}

/// A title with files that one of its profile's target quality and size would replace.
#[derive(Debug, Serialize, JsonSchema)]
pub struct UnmetTitle {
    pub title_id: TitleId,
    pub kind: Kind,
    pub name: String,
    pub year: Option<u16>,
    pub profile_id: ProfileId,
    /// Those files', each once, worst first.
    pub qualities: Vec<HeldQuality>,
    /// False when one of those files is not of the target quality; else only their size differs.
    pub quality_met: bool,
    /// What those files weigh.
    pub bytes: u64,
    pub target_resolution: LevelResolution,
    pub target_remux_only: bool,
    /// What they would weigh at the target; absent when the profile states no target.
    pub target_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub struct HeldQuality {
    pub resolution: Option<Resolution>,
    /// A remux or a full disc, by its name; else none.
    pub modifier: Option<Modifier>,
    /// Set for a cam and the like, which no profile takes.
    pub pre_release: Option<Source>,
    /// Why its resolution is not known; none for a file no scan read since this was kept.
    pub no_resolution: Option<Unchecked>,
}

impl HeldQuality {
    fn of(quality: &Quality, no_resolution: Option<Unchecked>) -> Self {
        Self {
            resolution: quality.resolution,
            modifier: quality.modifier.filter(|_| quality.is_remux_or_disc()),
            pre_release: pre_release(quality),
            no_resolution,
        }
    }
}

/// The Titles not met, of all or of `title_id` alone. The store's thread only.
pub(crate) fn plan(
    connection: &Connection,
    profiles: &Profiles,
    title_id: Option<TitleId>,
) -> Result<ShadowPlanOutput, StoreError> {
    let filter = TitleFilter {
        held: Some(true),
        title_ids: title_id.clone().map(|id| vec![id]),
        ..TitleFilter::default()
    };
    let titles: Vec<Title> = (want::titles_to_place(connection, &filter)?.into_iter())
        .map(|(title, _)| title)
        .collect();
    let mut out = ShadowPlanOutput {
        titles: count(titles.len()),
        missing_titles: count(missing(connection, title_id.as_ref())?),
        unmet: Vec::new(),
    };
    let ids: Vec<&TitleId> = titles.iter().map(|title| &title.id).collect();
    let lookings = Looking::of_titles(connection, &ids)?;
    let asked: Vec<&Title> = (titles.iter())
        .filter(|title| {
            !title.locked
                && lookings
                    .get(&title.id)
                    .is_some_and(|l| *l != Looking::Nothing)
        })
        .collect();
    let ids: Vec<&TitleId> = asked.iter().map(|title| &title.id).collect();
    let kept = want::kept_as_is_of_titles(connection, &ids)?;
    let files = TitleFiles::of_titles(None, connection, &asked, None)?;
    let mut compiled: HashMap<ProfileId, Option<CompiledProfile>> = HashMap::new();
    for title in asked {
        let (Some(profile_id), Some(read)) = (&title.profile_id, files.get(&title.id)) else {
            continue;
        };
        let profile = (compiled.entry(profile_id.clone()))
            .or_insert_with_key(|id| profiles.compiled(id).ok());
        let Some(profile) = profile else {
            continue;
        };
        out.unmet
            .extend(unmet(title, profile_id, profile, read, &kept));
    }
    out.unmet
        .sort_by_cached_key(|title| (sort_name(&title.name), title.year));
    Ok(out)
}

/// The Title's files one at the Profile's target would replace, summed; `None` with none.
fn unmet(
    title: &Title,
    profile_id: &ProfileId,
    profile: &CompiledProfile,
    read: &TitleFiles,
    kept: &HashSet<bowerbird_core::id::PartId>,
) -> Option<UnmetTitle> {
    let (target_resolution, target_remux_only) = profile.first_level()?;
    let (mut bytes, mut target) = (0_u64, Some(0_u64));
    let (mut quality_met, mut qualities) = (true, Vec::new());
    let mut seen = HashSet::new();
    for (part_id, state) in &read.parts {
        let Some((file, quality, measured)) = read.measured(part_id) else {
            continue;
        };
        if *state != PartState::Available || kept.contains(part_id) {
            continue;
        }
        let Some(at) = profile.at_target(&quality, measured, title.kind) else {
            continue;
        };
        if !at.better {
            continue;
        }
        // A file of several episodes weighs once.
        if !seen.insert((&file.media_path_id, &file.path)) {
            continue;
        }
        quality_met &= at.quality_met;
        bytes = bytes.saturating_add(measured.bytes.unwrap_or(file.bytes));
        target =
            (target.zip(at.rate)).map(|(sum, rate)| sum.saturating_add(measured.bytes_at(rate)));
        let held = HeldQuality::of(&quality, file.no_resolution);
        if !qualities.contains(&held) {
            qualities.push(held);
        }
    }
    qualities.sort_by_key(|held| (held.resolution, held.modifier.is_some()));
    (!seen.is_empty()).then(|| UnmetTitle {
        title_id: title.id.clone(),
        kind: title.kind,
        name: title.name.clone(),
        year: title.year,
        profile_id: profile_id.clone(),
        qualities,
        quality_met,
        bytes,
        target_resolution,
        target_remux_only,
        target_bytes: target,
    })
}

/// How many Titles have a waiting Shadow choice for a Part holding no whole file.
fn missing(connection: &Connection, title_id: Option<&TitleId>) -> Result<usize, StoreError> {
    let mut missing = HashSet::new();
    for (_, choice_of, parts) in job::shadow_choices(connection)? {
        if title_id.is_some_and(|id| *id != choice_of) {
            continue;
        }
        for part_id in parts {
            let part = want::part(connection, &part_id)?;
            if part.state != PartState::Skipped && !media_file::holds_whole(connection, &part_id)? {
                missing.insert(choice_of);
                break;
            }
        }
    }
    Ok(missing.len())
}

/// As the Library sorts: a leading The, A or An aside.
fn sort_name(name: &str) -> String {
    let name = name.to_lowercase();
    let bare = ["the ", "an ", "a "]
        .iter()
        .find_map(|article| name.strip_prefix(article));
    bare.unwrap_or(&name).to_owned()
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub(crate) struct ShadowPlan {
    pub(crate) engine: Engine,
}

impl Operation for ShadowPlan {
    const NAME: &'static str = "shadow_plan";
    const DESCRIPTION: &'static str = "What switching from shadow to active meets: the titles whose \
        files one of their profile's target quality and size would replace, and how many \
        titles get something missing downloaded. shadow_leave settles them.";
    const READ_ONLY: bool = true;
    type Input = ShadowPlanInput;
    type Output = ShadowPlanOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ShadowPlanInput,
    ) -> Result<ShadowPlanOutput, OperationError> {
        Ok(self.engine.shadow_plan(input.title_id).await?)
    }
}

text_enum! {
    /// What becomes of the files `shadow_plan` lists.
    pub enum LeaveUpgrades ("upgrades") {
        /// Search their Titles, about ten a day.
        Queue = "queue",
        /// Lock their Titles.
        Lock = "lock",
        /// Nothing: Feeds may replace them in time.
        Skip = "skip",
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShadowLeaveInput {
    pub upgrades: LeaveUpgrades,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ShadowLeaveOutput {
    /// Titles queued or Locked.
    pub titles: u32,
    /// `2 titles, 1 choice dropped`; null when nothing changed.
    pub change: Option<String>,
}

pub(crate) struct ShadowLeave {
    pub(crate) engine: Engine,
}

impl Operation for ShadowLeave {
    const NAME: &'static str = "shadow_leave";
    const DESCRIPTION: &'static str = "Before switching from shadow to active: queue, lock or skip \
        the upgrades shadow_plan lists. Then settings_save `server.mode` active.";
    const CLASS: ToolClass = ToolClass::Download;
    type Input = ShadowLeaveInput;
    type Output = ShadowLeaveOutput;

    async fn call(
        &self,
        context: CallContext,
        input: ShadowLeaveInput,
    ) -> Result<ShadowLeaveOutput, OperationError> {
        let by = context.caller.to_string();
        let (titles, dropped) = self.engine.leave_shadow(input.upgrades, &by).await?;
        let change = format!(
            "{}, {} dropped",
            counted(titles, "title"),
            counted(dropped, "choice")
        );
        Ok(ShadowLeaveOutput {
            titles: count(titles),
            change: (titles + dropped > 0).then_some(change),
        })
    }
}

impl Engine {
    async fn shadow_plan(&self, title_id: Option<TitleId>) -> Result<ShadowPlanOutput, StoreError> {
        let profiles = self.inner.plugins.profiles.clone();
        (self.inner.store)
            .read(move |c| {
                if let Some(title_id) = &title_id {
                    want::title(c, title_id)?;
                }
                plan(c, &profiles, title_id)
            })
            .await
    }

    /// Locks or queues the Titles [`plan`] lists, and drops the Shadow choices for Parts that
    /// hold a file: with Queue only those Titles', which their searches choose again. How many
    /// Titles it locked or queued, and choices it dropped. Called again it does nothing.
    async fn leave_shadow(
        &self,
        upgrades: LeaveUpgrades,
        by: &str,
    ) -> Result<(usize, usize), OperationError> {
        let listed: Vec<TitleId> = (self.shadow_plan(None).await?.unmet.into_iter())
            .map(|title| title.title_id)
            .collect();
        if upgrades == LeaveUpgrades::Lock {
            self.refuse_to_lock_moving(listed.clone()).await?;
            for title_id in &listed {
                let lock = TitleChange {
                    locked: Some(true),
                    ..TitleChange::default()
                };
                self.change_title(title_id.clone(), lock, false, by.to_owned())
                    .await?;
            }
        }
        let (kinds, now, by) = (self.kinds(), self.now(), by.to_owned());
        let (changed, titles) = (self.inner.store)
            .call(move |c| {
                let transaction = c.transaction()?;
                let of: Option<BTreeSet<TitleId>> =
                    (upgrades == LeaveUpgrades::Queue).then(|| listed.iter().cloned().collect());
                let dropped = job::drop_shadow_upgrades(&transaction, of.as_ref(), now)?;
                let titles = match upgrades {
                    LeaveUpgrades::Queue => task::queue_spaced(
                        &transaction,
                        &kinds,
                        listed,
                        &by,
                        (now, SEARCH_SPACING),
                    )?,
                    LeaveUpgrades::Lock => listed.len(),
                    LeaveUpgrades::Skip => 0,
                };
                transaction.commit()?;
                Ok((dropped, titles))
            })
            .await?;
        self.started(&changed);
        self.tasks_changed();
        Ok((titles, changed.len()))
    }

    /// Refuses before any is Locked: one of `titles` whose download is moving into the Library
    /// would stop it after some were.
    async fn refuse_to_lock_moving(&self, titles: Vec<TitleId>) -> Result<(), OperationError> {
        let unplaceable_of = self.unplaceable_of();
        (self.inner.store)
            .call(move |c| {
                // Dropping the transaction rolls it back.
                let transaction = c.transaction()?;
                let lock = TitleChange {
                    locked: Some(true),
                    ..TitleChange::default()
                };
                for id in &titles {
                    let title = want::set_title_in(&transaction, id, &lock)?;
                    want::refuse_to_stop_moving(&transaction, &unplaceable_of, id).map_err(
                        |error| match error {
                            StoreError::Conflict(why) => {
                                StoreError::Conflict(format!("{}: {why}", title.name))
                            }
                            error => error,
                        },
                    )?;
                }
                Ok(())
            })
            .await?;
        Ok(())
    }
}

fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}
