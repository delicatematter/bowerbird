//! Why a Release betters a held file or not, as data: a Reason, the facts of both sides and
//! the fact that decided (#2488). `words::comparison_line` writes its one line. After
//! download, a refused video against the held file is a [`FileComparison`] (#2923).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::IndexerId;
use crate::language::Language;
use crate::parsed_release::{Hdr, HdrFrom, Resolution, Source};
use crate::plugin::{AudioTrack, Container};
use crate::points::Score;
use crate::size::{Percent, Rate};
use crate::{Word, text_enum};

text_enum! {
    /// Why a Release betters, or does not better, the file it would replace (BEHAVIORS 2.3).
    pub enum ComparisonReason ("reason") {
        /// The file is a cam, telesync, telecine or workprint.
        HeldPreRelease = "held_pre_release",
        /// The file meets no Level.
        HeldNoLevel = "held_no_level",
        /// The file is incomplete: it holds nothing, so any Release that fits replaces it.
        HeldIncomplete = "held_incomplete",
        LevelUp = "level_up",
        LevelDown = "level_down",
        /// The Release's language is not on `engine.languages`.
        LanguageUnlisted = "language_unlisted",
        /// Removed in #3135: the language is the score's `language_place` row.
        /// Older events still read.
        LanguageUp = "language_up",
        /// Removed in #3135, as `LanguageUp`.
        LanguageDown = "language_down",
        /// The score is higher than the file's by at least `scoring`'s upgrade threshold for the
        /// Title's Kind (#2756).
        ScoreUp = "score_up",
        /// The score is not higher than the file's by `scoring`'s upgrade threshold.
        ScoreShort = "score_short",
        /// The Want is done: a better language standing replaces only by
        /// `engine.upgrade_language_when_done`.
        Done = "done",
        /// The Release is the file held, from whichever Tracker.
        SameFile = "same_file",
        /// The Release looks like the file held, and its file list is not read yet.
        MaybeSameFile = "maybe_same_file",
        /// The file also holds a Part the Release does not.
        FileShared = "file_shared",
        /// A person picked the file's Release.
        Picked = "picked",
        /// The Title is Locked.
        Locked = "locked" (was "never_upgrade"),
    }
}

text_enum! {
    /// The first rung of the ranking on which the chosen Release beat the next best.
    pub enum DecidedBy ("decided by") {
        /// No other Release was acceptable.
        Only = "only",
        /// A better Level of the Profile.
        Level = "level",
        /// Earlier on `engine.languages`, removed in #3135: the language is the score's
        /// `language_place` row, and older events still read.
        Language = "language",
        /// A higher score (#2657).
        Score = "score",
        /// Larger, at an equal score.
        Size = "size",
        /// A PROPER or REPACK over the first release.
        Revision = "revision",
        /// More seeders, by order of magnitude.
        Seeders = "seeders",
        /// From the Tracker with the lower `searching.priority`, removed in #3083: no ranking
        /// gives it, and older events still read.
        Indexer = "indexer",
        /// Equal on every rung: the lower Release id, so the same Releases give the same pick.
        Tie = "tie",
    }
}

text_enum! {
    /// One row of a comparison.
    pub enum Fact ("fact") {
        Level = "level",
        Source = "source",
        Hdr = "hdr",
        Size = "size",
        Language = "language",
        Tracker = "tracker",
        Score = "score",
    }
}

impl ComparisonReason {
    pub fn better(self) -> bool {
        matches!(
            self,
            Self::HeldPreRelease
                | Self::HeldNoLevel
                | Self::HeldIncomplete
                | Self::LevelUp
                | Self::LanguageUp
                | Self::ScoreUp
        )
    }

    /// The row that decided; none for a reason no fact of the two sides decides.
    pub fn decided(self) -> Option<Fact> {
        match self {
            Self::HeldPreRelease => Some(Fact::Source),
            Self::HeldNoLevel
            | Self::HeldIncomplete
            | Self::LevelUp
            | Self::LevelDown
            | Self::Done => Some(Fact::Level),
            Self::LanguageUnlisted | Self::LanguageUp | Self::LanguageDown => Some(Fact::Language),
            Self::ScoreUp | Self::ScoreShort => Some(Fact::Score),
            Self::SameFile
            | Self::MaybeSameFile
            | Self::FileShared
            | Self::Picked
            | Self::Locked => None,
        }
    }
}

/// A side's HDR: none read is `sdr`; a held file not read for it yet is `unread`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HdrSeen {
    Sdr,
    Unread,
    #[serde(untagged)]
    Hdr(Hdr),
}

impl HdrSeen {
    pub fn of(hdr: Option<Hdr>, unread: bool) -> Self {
        match (hdr, unread) {
            (Some(hdr), _) => Self::Hdr(hdr),
            (None, true) => Self::Unread,
            (None, false) => Self::Sdr,
        }
    }
}

/// The facts of the held file or the Release, as the comparison read them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Facts {
    /// 1 is best; absent when it meets no Level.
    pub level: Option<usize>,
    pub resolution: Option<Resolution>,
    pub source: Option<Source>,
    /// Its name says upscaled; shown in the source row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub upscaled: bool,
    pub hdr: HdrSeen,
    /// Where its HDR was read; absent with no HDR; on a held file only for a disc image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr_from: Option<HdrFrom>,
    /// As the Profile measured it, a pack over every episode it holds; absent without a size.
    pub bytes_per_hour: Option<u64>,
    /// Held Parts read as one: the largest of theirs, `bytes_per_hour` the smallest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_per_hour_up_to: Option<u64>,
    pub language: Language,
    /// Its name states another language too.
    #[serde(default)]
    pub beside_another: bool,
    /// Absent when not known: an adopted file's, and `release_explain`'s.
    #[serde(default)]
    pub tracker: Option<IndexerId>,
    /// Absent for a file that meets no Level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<Score>,
    /// A held file that is incomplete; shown in the level row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
    /// Its own Level's, shown beside its size; absent with no Level or no target there.
    #[serde(default)]
    pub target: Option<Target>,
}

/// A Level's target and the band around it that counts as on target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Target {
    pub rate: Rate,
    pub tolerance: Percent,
}

/// A Release held against a file it would replace.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Comparison {
    /// Set through `new` or `with_reason` only, which keep `better` and `decided` in step.
    // A retired one keeps the `better` and `decided` its build stored (#2682).
    pub reason: Word<ComparisonReason>,
    pub better: bool,
    /// The row that decided; absent for `same_file`, `maybe_same_file`, `file_shared`, `picked` and `locked`.
    pub decided: Option<Fact>,
    pub held: Facts,
    pub release: Facts,
    /// The Parts with this verdict and these held facts, `S03E07–E09`; absent for a film.
    #[serde(default)]
    pub parts: Option<String>,
    /// The score increase `score_up` and `score_short` were judged by; absent on other
    /// reasons and on one an older build stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_increase: Option<i64>,
}

impl Comparison {
    pub fn new(reason: ComparisonReason, held: Facts, release: Facts) -> Self {
        Self {
            reason: Word::Known(reason),
            better: false,
            decided: None,
            held,
            release,
            parts: None,
            min_increase: None,
        }
        .with_reason(reason)
    }

    /// The one way to set `reason`: `better` and `decided` follow from it.
    pub fn with_reason(self, reason: ComparisonReason) -> Self {
        Self {
            reason: Word::Known(reason),
            better: reason.better(),
            decided: reason.decided(),
            min_increase: (self.min_increase).filter(|_| {
                matches!(
                    reason,
                    ComparisonReason::ScoreUp | ComparisonReason::ScoreShort
                )
            }),
            ..self
        }
    }

    /// Whether this comparison judged the episode: one with no `parts`, a film's, judged
    /// every Part.
    pub fn covers(&self, season: Option<u32>, number: Option<u32>) -> bool {
        let Some(label) = &self.parts else {
            return true;
        };
        let (Some(season), Some(number)) = (season, number) else {
            return false;
        };
        label.split(", ").any(|run| {
            let Some((s, numbers)) = run.strip_prefix('S').and_then(|run| run.split_once('E'))
            else {
                return false;
            };
            let (first, last) = numbers.split_once("–E").unwrap_or((numbers, numbers));
            match (s.parse::<u32>(), first.parse::<u32>(), last.parse::<u32>()) {
                (Ok(s), Ok(first), Ok(last)) => s == season && (first..=last).contains(&number),
                _ => false,
            }
        })
    }
}

/// A comparison as stored: one an older build wrote holds the held side's target beside the
/// facts (#2889).
#[derive(Deserialize)]
struct Stored {
    reason: Word<ComparisonReason>,
    better: bool,
    decided: Option<Fact>,
    held: Facts,
    release: Facts,
    #[serde(default)]
    target: Option<Target>,
    #[serde(default)]
    parts: Option<String>,
    #[serde(default)]
    min_increase: Option<i64>,
}

impl<'de> Deserialize<'de> for Comparison {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Stored {
            reason,
            better,
            decided,
            mut held,
            release,
            target,
            parts,
            min_increase,
        } = Stored::deserialize(deserializer)?;
        held.target = held.target.or(target);
        Ok(Self {
            reason,
            better,
            decided,
            held,
            release,
            parts,
            min_increase,
        })
    }
}

text_enum! {
    /// One row of a [`FileComparison`].
    pub enum FileFact ("file fact") {
        Running = "running",
        Audio = "audio",
        Resolution = "resolution",
        Size = "size",
    }
}

/// A video as its headers read: a downloaded one, or the held file it would replace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileFacts {
    #[serde(default)]
    pub running_seconds: Option<u64>,
    /// Absent when its tracks were never read.
    #[serde(default)]
    pub audio: Option<Vec<AudioTrack>>,
    #[serde(default)]
    pub resolution: Option<Resolution>,
    /// Its own bytes over its running time.
    #[serde(default)]
    pub bytes_per_hour: Option<u64>,
}

impl FileFacts {
    /// A video read in `pieces`, together `bytes`: their running times summed, the first's
    /// picture, every piece's audio.
    pub fn read(pieces: &[Container], bytes: Option<u64>) -> Self {
        let running = (pieces.iter())
            .map(|piece| piece.duration)
            .sum::<Option<std::time::Duration>>()
            .map(|running| running.as_secs());
        let audio = (pieces.iter())
            .flat_map(|piece| piece.tracks.audio.iter().cloned())
            .collect();
        let picture = pieces.first().and_then(|piece| piece.picture);
        Self::new(running, Some(audio), picture.map(|p| p.resolution()), bytes)
    }

    pub fn new(
        running_seconds: Option<u64>,
        audio: Option<Vec<AudioTrack>>,
        resolution: Option<Resolution>,
        bytes: Option<u64>,
    ) -> Self {
        let bytes_per_hour = match (bytes, running_seconds) {
            (Some(bytes), Some(seconds)) if seconds > 0 => {
                u64::try_from(u128::from(bytes) * 3600 / u128::from(seconds)).ok()
            }
            _ => None,
        };
        Self {
            running_seconds,
            audio,
            resolution,
            bytes_per_hour,
        }
    }
}

/// A downloaded video refused after download, held against the file it would replace
/// (#2923): both sides' facts and the row that decided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileComparison {
    pub decided: FileFact,
    /// Absent when nothing is held.
    #[serde(default)]
    pub held: Option<FileFacts>,
    pub new: FileFacts,
}

/// `S03E07–E09, S03E11`: `numbers`' (season, episode) pairs as runs, the label
/// [`Comparison::covers`] reads; none for no numbers.
pub fn episode_runs(mut numbers: Vec<(u32, u32)>) -> Option<String> {
    numbers.sort_unstable();
    let mut runs: Vec<(u32, u32, u32)> = Vec::new();
    for (season, number) in numbers {
        match runs.last_mut() {
            Some((s, _, last)) if *s == season && *last + 1 == number => *last = number,
            _ => runs.push((season, number, number)),
        }
    }
    let words: Vec<String> = (runs.into_iter())
        .map(|(season, first, last)| episode_span(season, first, last))
        .collect();
    (!words.is_empty()).then(|| words.join(", "))
}

/// `S02E01–E10`, or `S02E01` when `first` is `last`.
pub fn episode_span(season: u32, first: u32, last: u32) -> String {
    if first == last {
        format!("S{season:02}E{first:02}")
    } else {
        format!("S{season:02}E{first:02}–E{last:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #2757: a decision an older build stored as `never_upgrade` reads Locked and is served
    /// as `locked`. Mutation: the `was` word dropped: the stored word is refused.
    #[test]
    fn an_old_stored_reason_reads_locked() {
        let read: ComparisonReason = serde_json::from_str(r#""never_upgrade""#).unwrap();
        assert_eq!(read, ComparisonReason::Locked);
        assert_eq!(serde_json::to_string(&read).unwrap(), r#""locked""#);
    }

    #[test]
    fn a_comparison_covers_the_episodes_its_runs_name() {
        let label = episode_runs(vec![(3, 11), (3, 7), (3, 8), (3, 9), (10, 100)]);
        assert_eq!(label.as_deref(), Some("S03E07–E09, S03E11, S10E100"));
        let side = Facts {
            level: None,
            resolution: None,
            source: None,
            upscaled: false,
            hdr: HdrSeen::Sdr,
            hdr_from: None,
            bytes_per_hour: None,
            bytes_per_hour_up_to: None,
            language: Language::Original,
            beside_another: false,
            tracker: None,
            score: None,
            incomplete: false,
            target: None,
        };
        let film = Comparison::new(ComparisonReason::LevelUp, side.clone(), side);
        assert!(film.covers(None, None));
        let pack = Comparison {
            parts: label,
            ..film
        };
        let covered: Vec<(u32, u32)> = [(3, 6), (3, 7), (3, 9), (3, 10), (3, 11), (2, 8)]
            .into_iter()
            .chain([(10, 100)])
            .filter(|&(season, number)| pack.covers(Some(season), Some(number)))
            .collect();
        assert_eq!(covered, [(3, 7), (3, 9), (3, 11), (10, 100)]);
        assert!(!pack.covers(None, None));
    }

    /// #2889: a comparison an older build stored with one target beside the facts reads it as
    /// the held side's; the Release side's reads none. Mutation: `Stored` not moving it: the
    /// held side reads none.
    #[test]
    fn a_comparison_stored_with_one_target_reads_it_as_the_held_sides() {
        let side = serde_json::json!({
            "level": 2, "resolution": "1080p", "source": "web_dl", "hdr": "sdr",
            "bytes_per_hour": 4_500_000_000_u64, "language": "original", "tracker": null,
        });
        let stored = serde_json::json!({
            "reason": "level_up", "better": true, "decided": "level",
            "held": side, "release": side,
            "target": { "rate": "3GB/h", "tolerance": "20%" },
            "parts": "S01E01",
        });
        let read: Comparison = serde_json::from_value(stored).unwrap();
        let held = read
            .held
            .target
            .map(|t| (t.rate.to_string(), t.tolerance.to_string()));
        assert_eq!(held, Some(("3GB/h".into(), "20%".into())));
        assert_eq!(read.release.target, None);
        let served = serde_json::to_value(&read).unwrap();
        assert!(served.get("target").is_none(), "{served}");
        assert_eq!(served["held"]["target"]["rate"], "3GB/h");
    }
}
