use bowerbird_core::id::{IndexerId, ProfileId, ReleaseId, TitleId};
use bowerbird_core::plugin::{Candidate, NameChecks, Verdict};
use std::pin::Pin;
use std::sync::Arc;

use bowerbird_core::{
    CallContext, Comparison, DownloadLink, ExternalIds, Facts, Kind, Language, LanguagePoints,
    Languages, Operation, OperationError, ParsedRelease, Quality, Release, ReleaseLanguage,
    RuledOut, Score, Size, Span, Tag, Title, words,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compiled_profile::{CompiledProfile, Provenance, Unmet};
use crate::profile_check::invalid;
use crate::profiles::Profiles;
use crate::rank::{Listed, Rank, Scored};
use crate::rule_chain::ChainDecision;
use crate::running::{Measured, Running};
use bowerbird_core::{ComparisonReason, DecidedBy};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseExplainInput {
    /// One `profile_list` lists, such as `2160p-compressed`.
    pub profile_id: ProfileId,
    /// Instead of `name`, `year`, `kind` and `own_languages`.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// When no `title_id`.
    #[serde(default)]
    pub name: Option<String>,
    /// When no `title_id`: a release name must match it.
    #[serde(default)]
    pub year: Option<u16>,
    /// When no `title_id`; `film` when absent.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// Without `title_id`, the running time of the film or of one episode, like
    /// `2h10m`. Absent: `2h` a film, `45m` an episode.
    #[serde(default)]
    pub running: Option<Span>,
    /// Size and seeders are optional.
    pub releases: Vec<ReleaseInput>,
    /// Without `title_id`, the name of a file on disk, e.g. `Alien (1979)
    /// [WEBDL-720p].mkv`.
    #[serde(default)]
    pub on_disk_name: Option<String>,
    /// The size of `on_disk_name`.
    #[serde(default)]
    pub on_disk: Option<Size>,
    /// When no `title_id`, e.g. `[korean]`: a release in one is `original`, not a dub. Absent: a
    /// stated language is judged against none.
    #[serde(default)]
    pub own_languages: Vec<Language>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseInput {
    pub name: String,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub seeders: Option<u32>,
    /// Without `title_id`, how many episodes its size is for. Absent: those the name lists, or 1,
    /// so give it for a season pack.
    #[serde(default)]
    pub part_count: Option<u32>,
    /// The language its tracker's category states, beside those the name states.
    #[serde(default)]
    pub category_language: Option<Language>,
    /// Its adapter's `added_dub`.
    #[serde(default)]
    pub added_dub: Option<Language>,
    /// Its tracker category, as a `judged` step names it.
    #[serde(default)]
    pub category: Option<String>,
    /// RFC 3339. Settles which episode order the name follows.
    #[serde(default)]
    pub published_at: Option<String>,
    /// The ids its tracker gave; they settle the title match as in a search.
    #[serde(default, deserialize_with = "ExternalIds::asked")]
    pub ids: ExternalIds,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReleaseExplainOutput {
    pub profile_id: ProfileId,
    /// Best first: the takeable as `decide` ranks them, with no tracker's number, then the rest.
    pub releases: Vec<ExplainedRelease>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ExplainedRelease {
    /// 1-based.
    pub rank: usize,
    pub name: String,
    /// Why it won, or why it lost.
    pub why: String,
    /// The level it meets, 1 being best; absent when the profile refuses it.
    pub level: Option<usize>,
    /// What ranks it inside its level; absent when it meets no level.
    pub score: Option<Score>,
    pub on_target: bool,
    /// A rate, `17.5GB/h`, to the places its level's ends have; absent when the size is
    /// unknown.
    pub per_hour: Option<String>,
    /// Size per part included.
    pub quality: Quality,
    #[serde(flatten)]
    pub decision: ChainDecision,
    /// The release against the held file it would replace, the first it does not better;
    /// absent without one. A release that is not better ranks with the refused, as `decide`
    /// would refuse it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<Comparison>,
    /// Every audio language it holds, and where each comes from; empty when none is stated.
    pub languages: Vec<ReleaseLanguage>,
    /// The tracker category given for it; absent when none was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub parsed: ParsedRelease,
    /// [`Decided::turned_down`]'s reason.
    #[serde(skip)]
    turned_down: Option<String>,
    /// Why it meets no level.
    #[serde(skip)]
    lacked: Option<String>,
    #[serde(skip)]
    unmet: Option<Unmet>,
    #[serde(skip)]
    level_name: String,
    #[serde(skip)]
    facts: Option<Facts>,
    #[serde(skip)]
    ranked: Option<Rank>,
}

/// `engine.languages` as saved now; a closure because the engine depends on this crate.
pub type LanguagesOf = Arc<dyn Fn() -> Vec<LanguagePoints> + Send + Sync>;

/// What the Rule chain reads of the `engine` and `matching` settings.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainSettings {
    pub languages: Vec<LanguagePoints>,
    /// Placement reads it too.
    pub allow_unchecked_files: bool,
    pub names: NameChecks,
}

/// The defaults.
impl Default for ChainSettings {
    fn default() -> Self {
        Self {
            languages: vec![Language::Original.into()],
            allow_unchecked_files: false,
            names: NameChecks::default(),
        }
    }
}

/// [`ChainSettings`] as saved now, as [`LanguagesOf`].
pub type ChainSettingsOf = Arc<dyn Fn() -> ChainSettings + Send + Sync>;

/// A stored Title and the other Titles a Release under its name may be, as Decide reads
/// them; a closure because the store's crates depend on this one.
pub type TitleOf = Arc<dyn Fn(TitleId) -> TitleRead + Send + Sync>;
type TitleRead = Pin<Box<dyn Future<Output = Result<(Title, Vec<Title>), OperationError>> + Send>>;

/// What Decide makes of each Release for a stored Title under a Profile, each read as Pick
/// Release reads it by name; a closure because the engine depends on this crate.
pub type DecideOf = Arc<dyn Fn(TitleId, ProfileId, Vec<Release>) -> DecideRead + Send + Sync>;
type DecideRead = Pin<Box<dyn Future<Output = Result<Vec<Decided>, OperationError>> + Send>>;

/// What Decide makes of a Release for a stored Title.
#[derive(Debug, Clone)]
pub struct Decided {
    /// Size per Part it is measured over.
    pub quality: Quality,
    pub measured: Measured,
    /// Ruled out before its Level and the Rules are read, and why: by a Refusal, or by the Parts
    /// it holds.
    pub turned_down: Option<(RuledOut, String)>,
    /// Against a held file it would replace: the one it does not better when Decide refuses
    /// it for that, else the first it betters; absent when Decide compared it with none.
    pub upgrade: Option<Comparison>,
}

/// What Releases are held against.
#[derive(Debug, Clone)]
pub enum HeldFiles {
    /// Without a Title: every Release against these files.
    Named(Vec<OnDisk>),
    /// A stored Title: Decide's reading of each Release, indexed like `releases`.
    Decided(Vec<Decided>),
}

pub struct ReleaseExplain {
    profiles: Profiles,
    settings: ChainSettingsOf,
    title_of: TitleOf,
    decide_of: DecideOf,
}

impl ReleaseExplain {
    pub fn new(
        profiles: Profiles,
        settings: ChainSettingsOf,
        title_of: TitleOf,
        decide_of: DecideOf,
    ) -> Self {
        Self {
            profiles,
            settings,
            title_of,
            decide_of,
        }
    }

    pub fn profiles(&self) -> &Profiles {
        &self.profiles
    }

    /// The `engine` settings the chain reads, as saved now.
    pub fn settings(&self) -> ChainSettings {
        (self.settings)()
    }
}

impl Operation for ReleaseExplain {
    const NAME: &'static str = "release_explain";
    const DESCRIPTION: &'static str = "Rank release names for a film or show against a profile: \
        the level each meets and whether it is on target, every rule's verdict and reason, why \
        each release lost, and whether each betters the held file: the title's with title_id, \
        else on_disk_name.";
    const READ_ONLY: bool = true;
    type Input = ReleaseExplainInput;
    type Output = ReleaseExplainOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ReleaseExplainInput,
    ) -> Result<ReleaseExplainOutput, OperationError> {
        let compiled = self.profiles.compiled(&input.profile_id)?;
        let settings = (self.settings)();
        let (title, same_named, held) = match &input.title_id {
            Some(_) if named(&input) => {
                return Err(invalid(
                    "give `title_id` without `name`, `year`, `kind`, `running`, \
                     `own_languages`, `on_disk_name`, `on_disk` or a release's `part_count`",
                ));
            }
            Some(id) => {
                let (title, same_named) = (self.title_of)(id.clone()).await?;
                let offered = (input.releases.iter()).map(release_of).collect();
                let decided = (self.decide_of)(id.clone(), input.profile_id.clone(), offered);
                (title, same_named, HeldFiles::Decided(decided.await?))
            }
            None => (named_title(&input)?, Vec::new(), on_disk(&input)),
        };
        // Parses and judges every Release: CPU work.
        bowerbird_core::blocking(move || {
            let running = each_running(title.kind, input.running);
            let title = (&title, &same_named[..]);
            let releases = judge(
                &compiled,
                &settings,
                title,
                &running,
                &input.releases,
                &held,
            );
            Ok(ReleaseExplainOutput {
                profile_id: input.profile_id,
                releases,
            })
        })
        .await?
    }
}

/// The file a Release would replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnDisk {
    /// The languages its Release's name and its Category state.
    pub stated: Vec<Language>,
    /// Its name says `MULTi` or the like.
    pub several_tracks: bool,
    /// With its size per Part.
    pub quality: Quality,
    pub measured: Measured,
    /// It holds nothing: any Release that fits replaces it, as `held_incomplete`.
    pub incomplete: bool,
}

/// Whether `input` describes the film or show itself, its running time or its Parts.
fn named(input: &ReleaseExplainInput) -> bool {
    input.name.is_some()
        || input.year.is_some()
        || input.kind.is_some()
        || input.running.is_some()
        || !input.own_languages.is_empty()
        || input.on_disk_name.is_some()
        || input.on_disk.is_some()
        || input
            .releases
            .iter()
            .any(|given| given.part_count.is_some())
}

/// The Release `given` describes, listed by no Tracker.
fn release_of(given: &ReleaseInput) -> Release {
    Release {
        id: ReleaseId::of(&IndexerId::new("explain"), &given.name),
        indexer_id: IndexerId::new("explain"),
        name: given.name.clone(),
        link: DownloadLink::marked("", &bowerbird_core::Access::default()),
        bytes: given.bytes,
        seeders: given.seeders,
        peers: None,
        published_at: given.published_at.clone(),
        ids: given.ids.clone(),
        info_url: None,
        info_hash: None,
        category_language: given.category_language,
        added_dub: given.added_dub,
        category: given.category.clone(),
        site_id: None,
    }
}

/// The Title `input` describes without `title_id`.
fn named_title(input: &ReleaseExplainInput) -> Result<Title, OperationError> {
    let name = (input.name.as_deref()).ok_or_else(|| invalid("give `title_id` or `name`"))?;
    let kind = input.kind.unwrap_or(Kind::Film);
    Ok(explained_title(
        kind,
        name,
        input.year,
        &input.own_languages,
    ))
}

/// `on_disk_name` as the file every Release is held against, its name all there is to read.
fn on_disk(input: &ReleaseExplainInput) -> HeldFiles {
    let kind = input.kind.unwrap_or(Kind::Film);
    let bytes = input.on_disk.map(Size::bytes);
    let on_disk = input.on_disk_name.as_ref().map(|name| {
        let parsed = crate::parser::for_kind(kind)
            .parse_file(name)
            .listed_as(None, None);
        OnDisk {
            stated: parsed.languages.clone(),
            several_tracks: parsed.several_tracks,
            quality: parsed.quality.with_size(bytes),
            measured: Measured {
                bytes,
                running: Running::of(kind, [input.running.map(Running::minutes_of)]),
                // A name that states no HDR proves nothing, as for an adopted file.
                hdr_unread: parsed.quality.hdr.is_none(),
            },
            // A named file has no store row to mark it incomplete.
            incomplete: false,
        }
    });
    HeldFiles::Named(on_disk.into_iter().collect())
}

/// The running time of so many Parts together, each of `running`.
fn each_running(kind: Kind, running: Option<Span>) -> impl Fn(usize) -> Running {
    let minutes = running.map(Running::minutes_of);
    move |parts| Running::of(kind, std::iter::repeat_n(minutes, parts))
}

/// A Title that exists only for an explanation, never stored.
pub(crate) fn explained_title(
    kind: Kind,
    name: &str,
    year: Option<u16>,
    own_languages: &[Language],
) -> Title {
    Title {
        id: TitleId::generate(),
        kind,
        name: name.to_owned(),
        year,
        ids: ExternalIds::default(),
        poster: None,
        aliases: Vec::new(),
        profile_id: None,
        locked: false,
        removed: false,
        needs_pick: false,
        tags: (own_languages.iter())
            .filter_map(|language| Tag::new(language.as_str()))
            .collect(),
        show_type: None,
        status: None,
        namesakes: None,
        genre: None,
        rating: None,
        original_language: None,
        premiere_year: None,
        language_names: Vec::new(),
    }
}

/// Judges and ranks `releases` for `title`: its names, aliases, ids and Tags count, and
/// the Titles of the same name. Each says whether it betters the `held` files, or what
/// Decide makes of it for a stored Title. `running` is that of so many Parts together.
/// `release_explain`'s one path, which Compare also judges a Release of theirs by.
pub fn judge(
    profile: &CompiledProfile,
    settings: &ChainSettings,
    (title, same_named): (&Title, &[Title]),
    running: &dyn Fn(usize) -> Running,
    releases: &[ReleaseInput],
    held: &HeldFiles,
) -> Vec<ExplainedRelease> {
    let kind = title.kind;
    let parser = crate::parser::for_kind(kind);
    let languages = Languages::new(&settings.languages, title);
    let mut explained = Vec::with_capacity(releases.len());
    for (index, given) in releases.iter().enumerate() {
        let release = release_of(given);
        let parsed = parser.parse_release(&release);
        let held_languages = ReleaseLanguage::of(
            &parser.parse(&release.name).languages,
            release.category_language,
            release.added_dub,
        );
        let (decided, files) = match held {
            HeldFiles::Decided(decided) => (decided.get(index), &[][..]),
            HeldFiles::Named(files) => (None, &files[..]),
        };
        let (quality, measured) = match decided {
            Some(decided) => (decided.quality, decided.measured),
            None => {
                // Without stored Parts, the name says how many it holds.
                let named = parsed.numbers.len().max(parsed.absolute_numbers.len());
                let part_count = (given.part_count)
                    .map_or(named, |count| count as usize)
                    .max(1);
                let quality = (parsed.quality)
                    .with_size(release.bytes.map(|bytes| bytes / part_count as u64));
                let measured = Measured {
                    bytes: release.bytes,
                    running: running(part_count),
                    hdr_unread: false,
                };
                (quality, measured)
            }
        };
        let fit = profile.fit(&quality, measured);
        let spoken = languages.spoken_of(&parsed.languages, parsed.several_tracks);
        // No Tracker listed it: no Tracker number.
        let ranked = fit.ok().map(|fit| {
            let scored = Scored {
                quality: &quality,
                fit: &fit,
                spoken,
                full_season: parsed.is_season_pack(),
                tracker: 0,
            };
            let listed = Listed {
                revision: parsed.revision.version,
                seeders: release.seeders,
                release_id: release.id.clone(),
            };
            Rank::new(profile, scored, listed)
        });
        let mut decision = ChainDecision::of(&Candidate {
            release: &release,
            parsed: &parsed,
            title,
            same_named,
            languages: &languages,
            allow_unchecked_files: settings.allow_unchecked_files,
            names: settings.names,
        });
        let turned_down = decided.and_then(|decided| decided.turned_down.as_ref());
        if let Some((by, reason)) = turned_down {
            decision.reject_first(*by, reason);
        }
        let upgrade = match decided {
            Some(decided) => decided.upgrade.clone(),
            None => fit.ok().and_then(|fit| {
                let offered = (&quality, &fit, spoken);
                let compared: Vec<Comparison> = (files.iter())
                    .map(|file| {
                        let spoken = languages.spoken_of(&file.stated, file.several_tracks);
                        // A file named by hand has no Tracker.
                        let compared = profile.upgrade(
                            (&file.quality, file.measured, spoken),
                            offered,
                            &Provenance::default(),
                            kind,
                        );
                        if !file.incomplete {
                            return compared;
                        }
                        let mut compared = compared.with_reason(ComparisonReason::HeldIncomplete);
                        compared.held.incomplete = true;
                        compared
                    })
                    .collect();
                // It must better every file it replaces, as Decide holds it.
                (compared.iter().find(|c| !c.better))
                    .or(compared.first())
                    .cloned()
            }),
        };
        if fit.is_err() || upgrade.as_ref().is_some_and(|upgrade| !upgrade.better) {
            decision.verdict = Verdict::Reject;
        }
        explained.push(ExplainedRelease {
            rank: 0,
            name: release.name,
            why: String::new(),
            level: fit.ok().map(|fit| fit.level + 1),
            score: ranked.as_ref().map(|ranked| ranked.score.clone()),
            on_target: fit.is_ok_and(|fit| fit.on_target),
            per_hour: measured.bytes_per_hour().map(|bytes| {
                let level = fit.map_or_else(Unmet::level, |fit| Some(fit.level));
                profile.per_hour(level, bytes)
            }),
            quality,
            decision,
            upgrade,
            languages: held_languages,
            category: release.category,
            parsed,
            lacked: fit.err().map(|unmet| profile.unmet_words(unmet, measured)),
            unmet: fit.err(),
            level_name: fit
                .ok()
                .map(|fit| profile.fit_words(&fit))
                .unwrap_or_default(),
            turned_down: turned_down.map(|(_, reason)| reason.clone()),
            facts: ranked.as_ref().zip(fit.ok()).map(|(ranked, fit)| {
                profile.offered_facts((&quality, &fit, spoken), None, ranked.score.clone())
            }),
            ranked,
        });
    }
    rank(&mut explained, &|level| profile.takes_largest(level));
    explained
}

impl ExplainedRelease {
    /// `Level 1, 2160p, on target`; empty when it meets no Level.
    pub fn level_name(&self) -> &str {
        &self.level_name
    }

    /// Why it meets no Level; absent when it meets one.
    pub fn unmet(&self) -> Option<Unmet> {
        self.unmet
    }

    /// Its facts, with no Tracker's points; absent when it meets no Level.
    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()
    }

    fn takeable(&self) -> bool {
        self.decision.verdict == Verdict::Accept
    }
}

/// Takeable first, each part best first.
fn rank(releases: &mut [ExplainedRelease], takes_largest: &dyn Fn(usize) -> bool) {
    releases.sort_by(|a, b| {
        b.takeable()
            .cmp(&a.takeable())
            .then_with(|| b.ranked.cmp(&a.ranked))
    });
    // Level, on target and revision are already in `why`.
    let won_on = match releases {
        [best, next, ..] if best.takeable() && next.takeable() => {
            match (&best.ranked, &next.ranked) {
                (Some(ranked), Some(other)) => match ranked.decided_by(other) {
                    DecidedBy::Score => {
                        format!(", score {} over {}", ranked.score.total, other.score.total)
                    }
                    DecidedBy::Size if takes_largest(ranked.level) => ", the largest".into(),
                    DecidedBy::Size => ", the same score and larger".into(),
                    DecidedBy::Seeders => ", more seeders".into(),
                    DecidedBy::Tie => ", equal on every count: the lower release id".into(),
                    // Level and revision are in `why`; the others no ranking gives any more.
                    _ => String::new(),
                },
                _ => String::new(),
            }
        }
        _ => String::new(),
    };
    for (index, release) in releases.iter_mut().enumerate() {
        release.rank = index + 1;
        let revision = match release.parsed.revision.version {
            0 | 1 => String::new(),
            version => format!(", revision {version}"),
        };
        let level = &release.level_name;
        let refusal = (release.upgrade.as_ref())
            .filter(|upgrade| !upgrade.better)
            .map(words::comparison_line);
        // Decide reads these before the Level.
        let title_first =
            release.decision.rejects_whole() || release.decision.rejects_at_any_size();
        let reasons: Vec<String> = (release.decision.rejections())
            .map(|r| r.decision.reason.clone())
            .collect();
        release.why = if let Some(reason) = &release.turned_down {
            format!("turned down: {reason}")
        } else if let (Some(lacked), false) = (&release.lacked, title_first) {
            format!("meets no level: {}, {lacked}", release.quality)
        } else if !reasons.is_empty() {
            format!("turned down: {}", reasons.join("; "))
        } else if let Some(refusal) = refusal {
            refusal
        } else if index == 0 {
            format!("best: {level}{revision}{won_on}")
        } else {
            format!("{level}{revision}")
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::examples;

    const GB: u64 = 1_000_000_000;

    fn compiled(profile: &str) -> (ProfileId, CompiledProfile) {
        let id = ProfileId::new(profile);
        let profile = examples().remove(&id).unwrap();
        let compiled = CompiledProfile::new(&id, &profile).unwrap();
        // choosing.md's examples.
        let scoring = bowerbird_core::Scoring {
            films_upgrade_threshold: 100,
            ..bowerbird_core::Scoring::default()
        };
        (id, compiled.with_scoring(scoring))
    }

    fn explained(
        profile: &CompiledProfile,
        languages: &[impl Copy + Into<LanguagePoints>],
        input: &ReleaseExplainInput,
    ) -> Vec<ExplainedRelease> {
        let title = named_title(input).unwrap();
        let held = on_disk(input);
        judge(
            profile,
            &ChainSettings {
                languages: languages.iter().copied().map(Into::into).collect(),
                allow_unchecked_files: false,
                names: NameChecks::default(),
            },
            (&title, &[]),
            &each_running(title.kind, input.running),
            &input.releases,
            &held,
        )
    }

    fn run_over(
        profile: &str,
        names: &[(&str, u64, u32)],
        on_disk: Option<(&str, u64)>,
    ) -> Vec<ExplainedRelease> {
        let (id, compiled) = compiled(profile);
        let input = ReleaseExplainInput {
            profile_id: id,
            title_id: None,
            name: Some("Alien".to_owned()),
            year: Some(1979),
            kind: None,
            running: Some(Span::hours(2)),
            releases: names
                .iter()
                .map(|(name, bytes, seeders)| ReleaseInput {
                    name: (*name).to_owned(),
                    bytes: Some(*bytes),
                    seeders: Some(*seeders),
                    part_count: None,
                    category_language: None,
                    added_dub: None,
                    published_at: None,
                    ids: Default::default(),
                    category: None,
                })
                .collect(),
            on_disk_name: on_disk.map(|(name, _)| name.to_owned()),
            on_disk: on_disk.map(|(_, bytes)| Size::from_bytes(bytes)),
            own_languages: Vec::new(),
        };
        explained(&compiled, &[Language::Original], &input)
    }

    fn names(ranked: &[ExplainedRelease]) -> Vec<&str> {
        ranked.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn ranks_by_level_and_says_why_each_lost() {
        let ranked = run_over(
            "uhd-web",
            &[
                ("Alien.1979.1080p.BluRay.x264-GRP", 10 * GB, 50),
                ("Alien.1979.720p.WEB-DL.x264-GRP", 4 * GB, 50),
                ("Alien.1979.2160p.UHD.BluRay.x265-GRP", 18 * GB, 50),
                ("Aliens.1986.2160p.UHD.BluRay.x265-GRP", 18 * GB, 50),
            ],
            None,
        );
        assert_eq!(
            names(&ranked),
            [
                "Alien.1979.2160p.UHD.BluRay.x265-GRP",
                "Alien.1979.1080p.BluRay.x264-GRP",
                "Aliens.1986.2160p.UHD.BluRay.x265-GRP",
                "Alien.1979.720p.WEB-DL.x264-GRP",
            ],
            "{ranked:#?}"
        );
        assert_eq!(ranked[0].why, "best: Level 1, 2160p, on target");
        assert_eq!(ranked[1].why, "Level 2, 1080p");
        assert!(
            ranked[2].why.starts_with("turned down: names "),
            "{}",
            ranked[2].why
        );
        assert_eq!(
            ranked[3].why,
            "meets no level: WEB-DL 720p, H.264, 4GB, no level for 720p"
        );
    }

    /// Decide reads another Title before the Level, so the words do too.
    #[test]
    fn another_titles_release_with_no_level_reads_its_title_rule() {
        let ranked = run_over(
            "uhd-web",
            &[("Aliens.1986.720p.WEB-DL.x264-GRP", 4 * GB, 50)],
            None,
        );
        assert!(
            ranked[0].why.starts_with("turned down: names "),
            "{}",
            ranked[0].why
        );
    }

    #[test]
    fn the_higher_score_then_a_proper() {
        // uhd-web's 2160p Level is 4 to 45 GB/h near 10: 7 GB/h is 500, 17 is 800, 13 is 914.
        let uhd = |group: &str| format!("Alien.1979.2160p.WEB-DL.x265-{group}");
        let (a, b, c) = (uhd("A"), uhd("B"), uhd("C"));
        let ranked = run_over(
            "uhd-web",
            &[(&a, 14 * GB, 50), (&b, 34 * GB, 50), (&c, 26 * GB, 50)],
            None,
        );
        assert_eq!(names(&ranked), [&c, &b, &a], "{ranked:#?}");
        assert_eq!(ranked[0].why, "best: Level 1, 2160p, score 6014 over 5900");
        let proper = "Alien.1979.PROPER.2160p.WEB-DL.x265-D";
        let ranked = run_over(
            "uhd-web",
            &[(&a, 18 * GB, 5000), (proper, 18 * GB, 5)],
            None,
        );
        assert_eq!(ranked[0].name, proper, "{ranked:#?}");
        assert_eq!(ranked[0].why, "best: Level 1, 2160p, on target, revision 2");
    }

    #[test]
    fn the_higher_score_wins_inside_its_level_only() {
        let (id, compiled) = compiled("uhd-web");
        let release = |name: &str, bytes: u64, seeders: u32| ReleaseInput {
            name: name.to_owned(),
            bytes: Some(bytes),
            seeders: Some(seeders),
            part_count: None,
            category_language: None,
            added_dub: None,
            published_at: None,
            ids: Default::default(),
            category: None,
        };
        let explained = |releases: Vec<ReleaseInput>| {
            let input = ReleaseExplainInput {
                profile_id: id.clone(),
                title_id: None,
                name: Some("Glass Orchard".to_owned()),
                year: Some(2019),
                kind: None,
                running: Some(Span::hours(2)),
                releases,
                on_disk_name: None,
                on_disk: None,
                own_languages: Vec::new(),
            };
            explained(&compiled, &[Language::Original], &input)
        };
        let (on_target, off_target) = (
            "Glass.Orchard.2019.2160p.WEB-DL.x265-A",
            "Glass.Orchard.2019.2160p.WEB-DL.x265-B",
        );
        let ranked = explained(vec![
            release(on_target, 20 * GB, 5),
            release(off_target, 30 * GB, 5000),
        ]);
        assert_eq!(ranked[0].name, on_target, "{ranked:#?}");
        assert_eq!(
            ranked[0].why,
            "best: Level 1, 2160p, on target, score 6100 over 5957"
        );
        let hd = "Glass.Orchard.2019.1080p.WEB-DL.x264-C";
        let ranked = explained(vec![
            release(hd, 18 * GB, 5000),
            release(off_target, 30 * GB, 5),
        ]);
        assert_eq!(ranked[0].name, off_target, "a higher level still wins");
    }

    #[test]
    fn says_whether_each_release_is_better_than_the_file_on_disk() {
        let ranked = run_over(
            "hd-web",
            &[
                ("Alien.1979.1080p.BluRay.x264-GRP", 6 * GB, 50),
                ("Alien.1979.1080p.WEBRip.x264-GRP", 13_600_000_000, 50),
                ("Alien.1979.720p.BluRay.x264-GRP", 4 * GB, 50),
            ],
            Some(("Alien (1979) [WEBDL-1080p].mkv", 14 * GB)),
        );
        let upgrades: Vec<(&str, bool)> = ranked
            .iter()
            .map(|r| (r.name.as_str(), r.upgrade.as_ref().unwrap().better))
            .collect();
        assert_eq!(
            upgrades,
            [
                ("Alien.1979.1080p.BluRay.x264-GRP", true),
                ("Alien.1979.1080p.WEBRip.x264-GRP", false),
                ("Alien.1979.720p.BluRay.x264-GRP", false),
            ],
            "{ranked:#?}"
        );
        assert_eq!(ranked[1].why, "score_short · 5529 → 5557");
    }

    /// The Rules take both; the level or the held file turns one down.
    #[test]
    fn the_verdict_is_reject_for_a_release_with_no_level_or_not_better() {
        let web = ("Alien.1979.1080p.WEB-DL.x264-GRP", 14 * GB, 50);
        let low = ("Alien.1979.480p.DVDRip.x264-GRP", 2 * GB, 50);
        let held = Some(("Alien (1979) [WEBDL-1080p].mkv", 14 * GB));
        for (case, release, on_disk, verdict) in [
            ("meets a level", web, None, Verdict::Accept),
            ("meets none", low, None, Verdict::Reject),
            ("no better than the file", web, held, Verdict::Reject),
        ] {
            let ranked = run_over("hd-web", &[release], on_disk);
            assert_eq!(ranked[0].decision.verdict, verdict, "{case}: {ranked:#?}");
            assert_eq!(
                ranked[0].decision.rejections().count(),
                0,
                "{case}: {ranked:#?}"
            );
        }
    }

    #[test]
    fn an_upgrade_reads_the_files_language_and_the_titles_own() {
        let (id, compiled) = compiled("hd-web");
        let explained = |on_disk: &str, release: &str| {
            let input = ReleaseExplainInput {
                profile_id: id.clone(),
                title_id: None,
                name: Some("Glass Orchard".to_owned()),
                year: Some(2019),
                kind: None,
                running: Some(Span::hours(2)),
                releases: vec![ReleaseInput {
                    name: release.to_owned(),
                    bytes: Some(10 * GB),
                    seeders: Some(50),
                    part_count: None,
                    category_language: None,
                    added_dub: None,
                    published_at: None,
                    ids: Default::default(),
                    category: None,
                }],
                on_disk_name: Some(on_disk.to_owned()),
                on_disk: Some(Size::from_bytes(10 * GB)),
                own_languages: vec![Language::Korean],
            };
            let languages = [
                LanguagePoints::new(Language::Original, 300),
                LanguagePoints::new(Language::Hungarian, 100),
            ];
            let ranked = explained(&compiled, &languages, &input);
            ranked.into_iter().next().unwrap()
        };
        let korean = "Glass.Orchard.2019.KOREAN.1080p.WEB-DL.x264-A";
        let hungarian = "Glass.Orchard.2019.HUN.1080p.WEB-DL.x264-B";
        let to_original = explained(hungarian, korean);
        assert!(to_original.decision.verdict == Verdict::Accept, "not a dub");
        let upgrade = to_original.upgrade.unwrap();
        assert!(upgrade.better, "{upgrade:?}");
        assert_eq!(words::comparison_line(&upgrade), "score_up · 5814 → 6014");
        let to_dub = explained(korean, hungarian);
        assert!(!to_dub.upgrade.unwrap().better, "{}", to_dub.why);
    }

    /// Under a Profile with no size range, only the Rule refuses a pack of extras.
    #[test]
    fn a_pack_of_extras_is_turned_down_with_its_reason() {
        let id = ProfileId::new("any");
        let profile = serde_json::from_value(serde_json::json!({
            "levels": [{ "resolution": "1080p" }],
        }))
        .unwrap();
        let compiled = CompiledProfile::new(&id, &profile).unwrap();
        let release = |name: &str| ReleaseInput {
            name: name.to_owned(),
            bytes: Some(6 * GB),
            seeders: Some(50),
            part_count: Some(10),
            category_language: None,
            added_dub: None,
            published_at: None,
            ids: Default::default(),
            category: None,
        };
        let input = ReleaseExplainInput {
            profile_id: id,
            title_id: None,
            name: Some("Some Show".to_owned()),
            year: None,
            kind: Some(Kind::Show),
            running: Some(Span::hours(1)),
            releases: vec![
                release("Some.Show.S08.EXTRAS.1080p.WEB-DL.AAC2.0.H.264-GRP"),
                release("Some.Show.S08.1080p.WEB-DL.AAC2.0.H.264-GRP"),
            ],
            on_disk_name: None,
            on_disk: None,
            own_languages: Vec::new(),
        };
        let ranked = explained(&compiled, &[Language::Original], &input);
        let extras = (ranked.iter().find(|r| r.parsed.extras)).unwrap();
        assert_eq!(extras.decision.verdict, Verdict::Reject, "{ranked:#?}");
        assert_eq!(extras.why, "turned down: extras, names no episode");
        assert!(!ranked[0].parsed.extras, "{ranked:#?}");
    }

    /// uhd-web's 2160p Level prefers HDR. HDR off target, 1129, ranks first and says
    /// its score, and an SDR copy is not better than an HDR file off target.
    #[test]
    fn says_when_hdr_decided() {
        let hdr = "Alien.1979.2160p.WEB-DL.HDR10.x265-A";
        let sdr = "Alien.1979.2160p.WEB-DL.x265-B";
        let ranked = run_over("uhd-web", &[(sdr, 18 * GB, 50), (hdr, 25 * GB, 50)], None);
        assert_eq!(names(&ranked), [hdr, sdr], "{ranked:#?}");
        assert_eq!(ranked[0].why, "best: Level 1, 2160p, score 6229 over 5933");
        let on_disk = Some(("Alien (1979) [WEBDL-2160p][HDR10].mkv", 30 * GB));
        let ranked = run_over("uhd-web", &[(sdr, 18 * GB, 50)], on_disk);
        assert_eq!(ranked[0].why, "score_short · 6157 → 5933");
    }

    #[test]
    fn the_order_given_does_not_matter() {
        let names_given = [
            ("Alien.1979.1080p.BluRay.x264-AAA", 8 * GB, 50),
            ("Alien.1979.1080p.BluRay.x264-BBB", 8 * GB, 50),
        ];
        let first = run_over("hd-web", &names_given, None);
        assert!(first[0].why.ends_with("the lower release id"), "{first:#?}");
        let mut reversed = run_over("hd-web", &names_given, None);
        reversed.reverse();
        rank(&mut reversed, &|_| false);
        assert_eq!(first[0].name, reversed[0].name);
    }
}
