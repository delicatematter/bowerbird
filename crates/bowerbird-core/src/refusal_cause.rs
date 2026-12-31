use crate::text_enum;

text_enum! {
    /// Why a release was refused, as one word: what `bowerbird_refusals_total` counts by.
    /// The refusal's reason says the rest.
    pub enum RefusalCause ("refusal cause") {
        /// The download client would not add it.
        NotAdded = "not_added",
        /// The client reported the Download failed. Only stored Refusals say it.
        Failed = "failed",
        /// Some bytes, then less than `downloads.least_daily_progress` a day for
        /// `downloads.stuck_after`. A pick may still take it.
        Stalled = "stalled",
        /// The client no longer has the Download.
        Vanished = "vanished",
        /// It came out far smaller than the Release said.
        Short = "short",
        /// Its torrent is larger than its Tracker listed, by more than
        /// `security.listed_size_tolerance`.
        LargerThanListed = "larger_than_listed",
        /// A Processor refused it: encrypted, damaged.
        Processor = "processor",
        /// Verify refused a file: unreadable, far shorter than its running time, or numbered
        /// pieces not certainly one film.
        Verify = "verify",
        /// Its video runs too short for a film or an episode.
        Sample = "sample",
        /// Its video measures a lower Level than its Release claimed, or meets none.
        BelowClaim = "below_claim",
        /// Its video measures no better than the held file.
        NotBetter = "not_better",
        /// No video in it matched the Part, the episode came in numbered pieces, or only
        /// one disc of the film or episode came.
        NoVideo = "no_video",
        /// Its file list has neither a video nor an archive.
        NotMedia = "not_media",
        /// It holds a program, in its file list or in an archive.
        HoldsProgram = "holds_program",
        /// Its video's name says another episode or show.
        WrongVideo = "wrong_video",
        /// Every audio track of its video states a language, and none is taken.
        WrongLanguage = "wrong_language",
        /// Its video runs far from the held file it would replace and from the listed
        /// time: another work.
        OtherLength = "other_length",
        /// Its video has no audio track, or only commentary.
        NoAudio = "no_audio",
        /// Its video's container is not read (a disc image, WMV, …) and
        /// `storage.allow_unchecked_files` is off.
        Unchecked = "unchecked",
        /// The fetched torrent file's info hash is not the one its Indexer listed.
        WrongTorrent = "wrong_torrent",
        /// No byte in `downloads.stuck_after`. A pick may still take it.
        NotStarted = "not_started",
        /// A Job of another Title placed from its Download: one Download is placed as one
        /// Title.
        OtherTitle = "other_title",
        /// A person canceled its Download. A pick may still take it.
        Canceled = "canceled",
        /// A season pack whose file list reads as other episodes in two Episode orders, or
        /// fits none. A pick may still take it.
        Unsure = "unsure",
        /// The Title's Profile, changed while it downloaded, rules it out, and another
        /// Release was found. The Release itself is refused only in what an older build stored.
        RuledOut = "ruled_out",
        /// Another Release its Title's Profile counts as better was found while it
        /// downloaded. The Release itself is not refused.
        Bettered = "bettered",
    }
}

impl RefusalCause {
    /// Whether a pick may take the Release again: it skips the check that refused it, or the
    /// Release has no fault (BEHAVIORS.md 4.8).
    pub const fn overruled_by_pick(self) -> bool {
        match self {
            Self::LargerThanListed
            | Self::BelowClaim
            | Self::NotBetter
            | Self::WrongLanguage
            | Self::OtherLength
            | Self::NoAudio
            | Self::NotStarted
            | Self::Stalled
            | Self::Canceled
            | Self::Unsure
            | Self::RuledOut
            | Self::Bettered => true,
            Self::NotAdded
            | Self::Failed
            | Self::Vanished
            | Self::Short
            | Self::Processor
            | Self::Verify
            | Self::Sample
            | Self::NoVideo
            | Self::NotMedia
            | Self::HoldsProgram
            | Self::WrongVideo
            | Self::Unchecked
            | Self::WrongTorrent
            | Self::OtherTitle => false,
        }
    }
}
