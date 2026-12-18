//! Why a Release betters a held file or not, as data: a Reason, the facts of both sides and
//! the fact that decided (#2488). `words::comparison_line` writes its one line.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::id::IndexerId;
use crate::language::Language;
use crate::parsed_release::{Hdr, HdrFrom, Resolution, Source};
use crate::size::{Percent, Rate};
use crate::text_enum;

text_enum! {
    /// Why a Release betters, or does not better, the file it would replace: one per rung of
    /// replacing (BEHAVIORS 2.3).
    pub enum ComparisonReason ("reason") {
        /// The file is a cam, telesync, telecine or workprint.
        HeldPreRelease = "held_pre_release",
        /// The file meets no Level.
        HeldNoLevel = "held_no_level",
        LevelUp = "level_up",
        LevelDown = "level_down",
        /// The Release's language is not on `engine.languages`.
        LanguageUnlisted = "language_unlisted",
        LanguageUp = "language_up",
        LanguageDown = "language_down",
        /// The Release is from a preferred Tracker, the file is not.
        TrackerPreferred = "tracker_preferred",
        /// The file is from a preferred Tracker, the Release is not.
        TrackerHeld = "tracker_held",
        HdrGain = "hdr_gain",
        HdrLoss = "hdr_loss",
        /// The Release has no HDR, and the file's is not read yet.
        HdrUnread = "hdr_unread",
        /// Nearer the held Level's target than the file by more than the band.
        NearerTarget = "nearer_target",
        NotNearerTarget = "not_nearer_target",
        OnTarget = "on_target",
        /// No size in the Level's range is on its target.
        TargetUnreachable = "target_unreachable",
        /// The Level has no target, and nothing above decided.
        InRange = "in_range",
        /// The Want is done: only a higher Level, HDR, nearer the target or, by
        /// `engine.upgrade_language_when_done`, a better language replaces.
        Done = "done",
        /// The file also holds a Part the Release does not.
        FileShared = "file_shared",
        /// A person picked the file's Release.
        Picked = "picked",
        /// The Title is Never upgrade.
        NeverUpgrade = "never_upgrade",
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
    }
}

impl ComparisonReason {
    pub fn better(self) -> bool {
        matches!(
            self,
            Self::HeldPreRelease
                | Self::HeldNoLevel
                | Self::LevelUp
                | Self::LanguageUp
                | Self::TrackerPreferred
                | Self::HdrGain
                | Self::NearerTarget
        )
    }

    /// The row that decided; none for a reason no fact of the two sides decides.
    pub fn decided(self) -> Option<Fact> {
        match self {
            Self::HeldPreRelease => Some(Fact::Source),
            Self::HeldNoLevel | Self::LevelUp | Self::LevelDown | Self::InRange | Self::Done => {
                Some(Fact::Level)
            }
            Self::LanguageUnlisted | Self::LanguageUp | Self::LanguageDown => Some(Fact::Language),
            Self::TrackerPreferred | Self::TrackerHeld => Some(Fact::Tracker),
            Self::HdrGain | Self::HdrLoss | Self::HdrUnread => Some(Fact::Hdr),
            Self::NearerTarget
            | Self::NotNearerTarget
            | Self::OnTarget
            | Self::TargetUnreachable => Some(Fact::Size),
            Self::FileShared | Self::Picked | Self::NeverUpgrade => None,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Facts {
    /// 1 is best; absent when it meets no Level.
    pub level: Option<usize>,
    pub resolution: Option<Resolution>,
    pub source: Option<Source>,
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
    /// From a Tracker preferred for the Title; absent when its Tracker is not known.
    #[serde(default)]
    pub preferred: Option<bool>,
}

/// The held Level's target and the band around it that counts as on target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Target {
    pub rate: Rate,
    pub tolerance: Percent,
}

/// A Release held against a file it would replace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Comparison {
    /// Set through `new` or `with_reason` only, which keep `better` and `decided` in step.
    pub reason: ComparisonReason,
    pub better: bool,
    /// The row that decided; absent for `file_shared`, `picked` and `never_upgrade`.
    pub decided: Option<Fact>,
    pub held: Facts,
    pub release: Facts,
    /// The held Level's; absent when it has none.
    pub target: Option<Target>,
    /// The Parts with this verdict and these held facts, `S03E07–E09`; absent for a film.
    #[serde(default)]
    pub parts: Option<String>,
}

impl Comparison {
    pub fn new(
        reason: ComparisonReason,
        held: Facts,
        release: Facts,
        target: Option<Target>,
    ) -> Self {
        Self {
            reason,
            better: false,
            decided: None,
            held,
            release,
            target,
            parts: None,
        }
        .with_reason(reason)
    }

    /// The one way to set `reason`: `better` and `decided` follow from it.
    pub fn with_reason(self, reason: ComparisonReason) -> Self {
        Self {
            reason,
            better: reason.better(),
            decided: reason.decided(),
            ..self
        }
    }
}
