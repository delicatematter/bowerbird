//! The names of a Job's steps: the engine stores them, and other crates and the pages read
//! them back.

use std::fmt;

use crate::id::{JobId, ProfileId, TrackerId};
use crate::text_enum;

text_enum! {
    pub enum Stage ("stage") {
        Search = "search",
        Decide = "decide",
        Fetch = "fetch",
        Process = "process",
        Place = "place",
    }
}

text_enum! {
    pub enum JobState ("job state") {
        /// Not done; the worker picks it up, also after a restart.
        Running = "running",
        /// Every Part it holds that is still wanted is in the Library.
        Succeeded = "succeeded",
        /// Ended without some of its Parts; the last step result says why.
        Failed = "failed",
        /// Its Parts are no longer wanted, or another Job took them.
        Canceled = "canceled",
    }
}

text_enum! {
    /// What a step result is about, where its name holds no id.
    pub enum JobStep ("job step") {
        Cancel = "cancel",
        /// A decision of the whole Job: what it took, or its Missed.
        Choose = "choose",
        /// The Releases kept for a choice that waits.
        Collect = "collect",
        Collected = "collected",
        CrossSeed = "cross-seed",
        DownloadClient = "download client",
        Engine = "engine",
        FileList = "file list",
        /// A Download that must finish though another Release would replace it.
        FinishFirst = "finish first",
        /// A refusal of the Guard (`bowerbird_library::guard`).
        Guard = "guard",
        Library = "library",
        Matcher = "matcher",
        MediaFile = "media file",
        MediaPathChoice = "media path choice",
        Naming = "naming",
        Pick = "pick",
        Placer = "placer",
        Processor = "processor",
        Profile = "profile",
        /// The Job asked no Tracker: every one used for it is out of its daily quota.
        Quota = "quota",
        /// As `quota`, the first of its Trackers to take a search again kept back by its pace or
        /// a pause the site asked for.
        RateLimit = "rate limit",
        /// Refuses the Job's Release (a Refusal).
        Refuse = "refuse",
        /// Replaces a running Download with another Release.
        Replace = "replace",
        Room = "room",
        /// One Release judged. The index `step_result_accepted` holds its text.
        RuleChain = "rule chain",
        /// A Shadow choice, or one dropped in Active. The index `step_result_shadow` holds its text.
        Shadow = "shadow",
        /// A Part another Job took for its Release.
        StepAside = "step aside",
        Store = "store",
        /// The Trackers of a search or a fetch: none to ask, one switched off, a link that failed.
        Tracker = "tracker",
        Verify = "verify",
        /// The Job waits for its Title's other seasons' searches.
        WaitForSeasons = "wait for seasons",
    }
}

/// How the name of each search of a Tracker starts; its id follows.
pub const TRACKER_STEP: &str = "tracker ";

/// A step's name, as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepName {
    Of(JobStep),
    /// A search of a Tracker; with a label, a later one of the same Job.
    Tracker(TrackerId, Option<String>),
    /// Releases a Feed of these Trackers offered.
    Feed(Vec<TrackerId>),
    /// Releases another Job found.
    Job(JobId),
    Profile(ProfileId),
}

impl From<JobStep> for StepName {
    fn from(step: JobStep) -> Self {
        Self::Of(step)
    }
}

impl fmt::Display for StepName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Of(step) => step.fmt(f),
            Self::Tracker(id, None) => write!(f, "{TRACKER_STEP}{id}"),
            Self::Tracker(id, Some(label)) => write!(f, "{TRACKER_STEP}{id} ({label})"),
            Self::Feed(ids) => {
                let ids: Vec<&str> = ids.iter().map(TrackerId::as_str).collect();
                write!(f, "feed {}", ids.join(", "))
            }
            Self::Job(id) => write!(f, "job {id}"),
            Self::Profile(id) => write!(f, "profile {id}"),
        }
    }
}
