//! Verify: what a video's container says against what its Release claimed.

use std::time::Duration;

use bowerbird_core::plugin::{AudioTrack, Container, Tracks, Unchecked};
use bowerbird_core::{Incomplete, Kind, Quality, RefusalCause};
use bowerbird_rules::{CompiledProfile, Measured, Running};

/// The Quality to record, what it was measured at, and why it passed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Verified {
    pub quality: Quality,
    pub measured: Measured,
    pub reason: String,
}

/// Why Verify refused a video; `incomplete` when it is too short.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub reason: String,
    pub incomplete: Option<Incomplete>,
}

impl From<String> for Refused {
    fn from(reason: String) -> Self {
        Self {
            reason,
            incomplete: None,
        }
    }
}

/// Shorter is a sample. Low enough for short films and anime shorts, well above the
/// minute or two a sample runs.
fn shortest(kind: Kind) -> Duration {
    match kind {
        Kind::Film => Duration::from_secs(20 * 60),
        Kind::Show => Duration::from_secs(3 * 60),
    }
}

/// `Err` is why the Release is refused. `measured` is the file's bytes over the running
/// time of the Parts it holds. A film's listed running time replaces the sample floor:
/// under half of it is [`Incomplete`]. An episode keeps the floor, as its listed time may be
/// the show's usual. Nothing caps the length: extended cuts and double
/// episodes run long. The container's resolution replaces the claimed one, its HDR the
/// claimed one where its headers say (as a scan reads it), and the file must meet a Level
/// of the Profile over the container's running time. `matching.refuse_film_under_half_length` off,
/// a film keeps the sample floor instead of its listed time.
pub(crate) fn verify(
    kind: Kind,
    container: &Container,
    claimed: Quality,
    measured: Measured,
    profile: Option<&CompiledProfile>,
    refuse_film_under_half_length: bool,
) -> Result<Verified, Refused> {
    let (what, noun) = match kind {
        Kind::Film => ("a film", "film"),
        Kind::Show => ("an episode", "episode"),
    };
    let Some(duration) = container.duration else {
        return Err("the container gives no duration".to_owned().into());
    };
    let runs = runtime(duration);
    let should = measured.running;
    let listed = refuse_film_under_half_length && !should.assumed;
    if listed && let Some(incomplete) = Incomplete::of_running(kind, duration, should.minutes()) {
        let should = should.words();
        return Err(Refused {
            reason: format!("runs {runs}, under half the {noun}'s {should}"),
            incomplete: Some(incomplete),
        });
    }
    // A film's listed time replaces the floor; an episode's may be the show's usual.
    if (!listed || kind.is_show()) && duration < shortest(kind) {
        return Err(format!("runs {runs}, too short for {what}: a sample").into());
    }
    let Some(picture) = container.picture else {
        return Err("the container has no video track".to_owned().into());
    };
    let found = picture.resolution();
    let size = format!("{}x{}", picture.width, picture.height);
    let claimed = claimed.as_file(None);
    let quality = Quality {
        resolution: Some(found),
        hdr: container
            .color
            .map_or(claimed.hdr, |color| color.over(claimed.hdr)),
        ..claimed
    };
    let minutes = u32::try_from(duration.as_secs() / 60).unwrap_or(u32::MAX);
    let measured = Measured {
        running: Running::known(minutes.max(1)),
        ..measured
    };
    if let Some(out) = profile.and_then(|p| unmet(p, &quality, measured)) {
        return Err(match claimed.resolution {
            Some(said) if said == found => format!("{runs}, {size}: {out}"),
            Some(said) => format!("{size} is {found}, not the {said} the Release claimed: {out}"),
            None => format!("{size} is {found}: {out}"),
        }
        .into());
    }
    let reason = match claimed.resolution {
        Some(said) if said != found => {
            format!("{runs}, {size}: {found}, not the {said} the Release claimed")
        }
        _ => format!("{runs}, {size}"),
    };
    Ok(Verified {
        quality,
        measured,
        reason,
    })
}

/// What an Unchecked video is, for a step result or a Refusal.
pub(crate) fn unchecked_reason(why: Unchecked) -> &'static str {
    match why {
        Unchecked::Disc => "a disc image, not read",
        Unchecked::Container => "a container Bowerbird does not read",
        Unchecked::CannotOpen => "could not be opened",
        Unchecked::Unreadable => "unreadable",
        Unchecked::Empty => "empty",
        Unchecked::CutShort => "cut short",
    }
}

/// `{quality} meets no Level of {profile}: why`, when it meets none.
fn unmet(profile: &CompiledProfile, quality: &Quality, measured: Measured) -> Option<String> {
    let unmet = profile.fit(quality, measured).err()?;
    Some(format!(
        "{quality} meets no Level of {}: {}",
        profile.id(),
        profile.unmet_words(unmet, measured)
    ))
}

/// A video whose container is not read, once `engine.place_unchecked` allows it: its size
/// must still meet a Level of the Profile. `Err` is why the Release is refused.
pub(crate) fn size_only(
    why: Unchecked,
    claimed: Quality,
    measured: Measured,
    profile: Option<&CompiledProfile>,
) -> Result<String, String> {
    if let Some(out) = profile.and_then(|p| unmet(p, &claimed, measured)) {
        return Err(format!("{}, and {out}", unchecked_reason(why)));
    }
    Ok(format!(
        "{}: only its size was checked",
        unchecked_reason(why)
    ))
}

/// How far apart, the longer over the shorter, two running times are another work's (#2915).
/// Extended cuts run up to about 35% over their theatrical cut; another film ran 59%.
pub(crate) const OTHER_LENGTH_PERCENT: u64 = 40;

fn far_apart(a: Duration, b: Duration) -> bool {
    let (shorter, longer) = if a <= b { (a, b) } else { (b, a) };
    longer.as_millis() * 100 > shorter.as_millis() * u128::from(100 + OTHER_LENGTH_PERCENT)
}

/// Why a new video is not the held file's work: it runs far from the held file and, when the
/// Part lists one, far from its listed time too, so a broken held file can still be fixed.
/// Nothing when either file's running time is not read.
pub(crate) fn other_length(
    held: Option<Duration>,
    new: Option<Duration>,
    listed: Option<Duration>,
) -> Option<String> {
    let (held, new) = (held?, new?);
    let off_listed = listed.is_none_or(|listed| far_apart(listed, new));
    (far_apart(held, new) && off_listed).then(|| {
        let listed = listed.map_or_else(|| "none".to_owned(), runtime);
        format!(
            "{} · held {} · new {} · listed {listed}",
            RefusalCause::OtherLength.as_str(),
            runtime(held),
            runtime(new),
        )
    })
}

/// Why a video has no audio a person would watch it with: no audio track, or only commentary.
/// Headers with no video track listed none: a reader that states no tracks.
pub(crate) fn no_audio(tracks: &Tracks) -> Option<String> {
    tracks.video.as_ref()?;
    let commentary = |track: &AudioTrack| track.commentary == Some(true);
    let what = if tracks.audio.is_empty() {
        "no audio track".to_owned()
    } else if tracks.audio.iter().all(commentary) {
        format!("{} audio, all commentary", tracks.audio.len())
    } else {
        return None;
    };
    Some(format!("{} · {what}", RefusalCause::NoAudio.as_str()))
}

fn runtime(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {

    use bowerbird_core::id::ProfileId;
    use bowerbird_core::plugin::Picture;
    use bowerbird_core::{Resolution, Source};

    use super::*;

    fn container(seconds: u64, width: u32, height: u32) -> Container {
        Container {
            duration: Some(Duration::from_secs(seconds)),
            picture: Some(Picture { width, height }),
            ..Container::default()
        }
    }

    fn unsized_() -> Measured {
        Measured {
            bytes: None,
            running: Running::assumed_for(Kind::Film, 1),
            hdr_unread: false,
        }
    }

    fn claimed(resolution: Resolution) -> Quality {
        Quality {
            source: Some(Source::BluRay),
            resolution: Some(resolution),
            ..Quality::default()
        }
    }

    fn profile(resolution: Resolution) -> CompiledProfile {
        let profile = serde_json::from_value(serde_json::json!({
            "levels": [{ "resolution": resolution }],
        }))
        .unwrap();
        CompiledProfile::new(&ProfileId::new("hd"), &profile).unwrap()
    }

    #[test]
    fn verify_table() {
        let film_1080 = claimed(Resolution::P1080);
        let minimum_1080 = profile(Resolution::P1080);
        type Case<'a> = (
            &'a str,
            Kind,
            Container,
            Option<&'a CompiledProfile>,
            Result<&'a str, &'a str>,
        );
        let cases: [Case<'_>; 7] = [
            (
                "a film",
                Kind::Film,
                container(6720, 1920, 800),
                None,
                Ok("1h 52m, 1920x800"),
            ),
            (
                "a sample",
                Kind::Film,
                container(90, 1920, 1080),
                None,
                Err("runs 1m 30s, too short for a film: a sample"),
            ),
            (
                "an episode",
                Kind::Show,
                container(2820, 1920, 1080),
                None,
                Ok("47m 0s, 1920x1080"),
            ),
            (
                "an upscale inside the bounds",
                Kind::Film,
                container(6720, 1280, 720),
                None,
                Ok("1h 52m, 1280x720: 720p, not the 1080p the Release claimed"),
            ),
            (
                "an upscale below the minimum",
                Kind::Film,
                container(6720, 1280, 720),
                Some(&minimum_1080),
                Err(
                    "1280x720 is 720p, not the 1080p the Release claimed: Blu-ray 720p meets no Level of hd: no Level for 720p",
                ),
            ),
            (
                "no duration",
                Kind::Film,
                Container {
                    duration: None,
                    picture: None,
                    ..Container::default()
                },
                None,
                Err("the container gives no duration"),
            ),
            (
                "no video",
                Kind::Film,
                Container {
                    duration: Some(Duration::from_secs(6000)),
                    picture: None,
                    ..Container::default()
                },
                None,
                Err("the container has no video track"),
            ),
        ];
        for (name, kind, container, profile, want) in cases {
            let got = verify(kind, &container, film_1080, unsized_(), profile, true);
            let got = got
                .as_ref()
                .map(|v| v.reason.as_str())
                .map_err(|refused| refused.reason.as_str());
            assert_eq!(got, want, "{name}");
        }
        let upscale = verify(
            Kind::Film,
            &container(6720, 1280, 720),
            film_1080,
            unsized_(),
            None,
            true,
        )
        .unwrap();
        assert_eq!(
            upscale.quality.resolution,
            Some(Resolution::P720),
            "the container's resolution is recorded"
        );
        let unclaimed = Quality {
            resolution: None,
            ..film_1080
        };
        assert_eq!(
            verify(
                Kind::Film,
                &container(6720, 1280, 720),
                unclaimed,
                unsized_(),
                Some(&minimum_1080),
                true
            )
            .map_err(|refused| refused.reason),
            Err(
                "1280x720 is 720p: Blu-ray 720p meets no Level of hd: no Level for 720p".to_owned()
            ),
            "no claim is still held to the Levels"
        );
    }

    #[test]
    fn known_running_time_refuses_under_half_and_has_no_cap() {
        let episode = |running: Running| Measured {
            bytes: Some(1_000_000_000),
            running,
            hdr_unread: false,
        };
        let known = episode(Running::known(22));
        let claimed = claimed(Resolution::P1080);
        let verified_as = |kind, seconds, measured, profile| {
            verify(
                kind,
                &container(seconds, 1920, 1080),
                claimed,
                measured,
                profile,
                true,
            )
            .map(|v| v.reason)
            .map_err(|refused| refused.reason)
        };
        let verified =
            |seconds, measured, profile| verified_as(Kind::Film, seconds, measured, profile);
        assert_eq!(
            verified(10 * 60 + 59, known, None),
            Err("runs 10m 59s, under half the film's 22 min".to_owned())
        );
        assert_eq!(
            verify(
                Kind::Film,
                &container(10 * 60 + 59, 1920, 1080),
                claimed,
                known,
                None,
                true
            )
            .map(|v| v.reason)
            .map_err(|refused| refused.incomplete.map(Incomplete::words)),
            Err(Some("22 min listed, 10 min found".to_owned())),
            "too short, for a Warning"
        );
        assert_eq!(
            verified(11 * 60, known, None),
            Ok("11m 0s, 1920x1080".to_owned()),
            "half passes"
        );
        assert_eq!(
            verified(4 * 3600, known, None),
            Ok("4h 0m, 1920x1080".to_owned()),
            "no upper bound"
        );
        assert_eq!(
            verified_as(
                Kind::Show,
                4 * 60,
                episode(Running::assumed_for(Kind::Show, 1)),
                None
            ),
            Ok("4m 0s, 1920x1080".to_owned()),
            "an assumed running time keeps the sample floor"
        );
        assert_eq!(
            verified_as(Kind::Show, 4 * 60, known, None),
            Ok("4m 0s, 1920x1080".to_owned()),
            "an episode's listed time may be the show's usual"
        );
        assert_eq!(
            verified_as(Kind::Show, 2 * 60, known, None),
            Err("runs 2m 0s, too short for an episode: a sample".to_owned()),
            "an episode keeps the sample floor"
        );
        let floor: CompiledProfile = {
            let profile = serde_json::from_value(serde_json::json!({
                "levels": [{ "resolution": "1080p", "min": "1.5GB/h" }],
            }))
            .unwrap();
            CompiledProfile::new(&ProfileId::new("hd"), &profile).unwrap()
        };
        assert_eq!(
            verified(22 * 60, known, Some(&floor)),
            Ok("22m 0s, 1920x1080".to_owned())
        );
        assert_eq!(
            verified(60 * 60, known, Some(&floor)),
            Err(
                "1h 0m, 1920x1080: Blu-ray 1080p meets no Level of hd: 1GB/h, min 1.5GB/h"
                    .to_owned()
            ),
            "the claimed resolution, measured over the real running time"
        );
    }

    /// Replacement cases, `(case, held, new, listed, refused)`
    /// in seconds. The edition swaps are public runtimes, not measured.
    ///
    /// Mutation: the listed-time condition dropped, `OTHER_LENGTH_PERCENT` at 30, or
    /// `other_length` answering `None`: each fails.
    #[test]
    fn the_replacement_cases() {
        let cases = [
            (
                "Paper Harbor replaced by Quill and Lantern",
                3_600,
                5_700,
                3_600,
                true,
            ),
            (
                "Paper Harbor restored over Quill and Lantern",
                5_700,
                3_600,
                3_600,
                false,
            ),
            (
                "Harbor of Glass: 20-min disc segment to the film",
                960,
                8_820,
                8_820,
                false,
            ),
            (
                "Star Wars Episode II: partial disc stream to the film",
                3_540,
                8_520,
                8_520,
                false,
            ),
            (
                "LOTR Fellowship: theatrical to Extended",
                10_680,
                13_680,
                10_740,
                false,
            ),
            (
                "LOTR Two Towers: theatrical to Extended",
                10_740,
                14_100,
                10_740,
                false,
            ),
            (
                "LOTR Return of the King: theatrical to Extended",
                12_060,
                15_780,
                12_060,
                false,
            ),
            (
                "Kingdom of Heaven: theatrical to Director's Cut",
                8_640,
                11_640,
                8_640,
                false,
            ),
            (
                "Aliens: theatrical to Special Edition",
                8_220,
                9_240,
                8_220,
                false,
            ),
            (
                "Once Upon a Time in America: European to Extended",
                13_740,
                15_060,
                8_340,
                false,
            ),
        ];
        let at = |seconds: u64| Some(Duration::from_secs(seconds));
        for (case, held, new, listed, refused) in cases {
            let got = other_length(at(held), at(new), at(listed));
            assert_eq!(got.is_some(), refused, "{case}: {got:?}");
        }
        assert_eq!(
            other_length(at(3_600), at(5_700), None).as_deref(),
            Some("other_length · held 57m 33s · new 1h 30m · listed none"),
            "with no listed time the held file decides"
        );
        assert_eq!(
            other_length(None, at(5_700), at(3_600)),
            None,
            "held not read"
        );
        assert_eq!(
            other_length(at(3_600), None, at(3_600)),
            None,
            "new not read"
        );
    }

    /// Mutation: the commentary test on any track, not every, or no track read as sound: fails.
    #[test]
    fn no_audio_refuses_silence_and_commentary_alone() {
        use bowerbird_core::plugin::VideoTrack;
        let tracks = |audio: Vec<AudioTrack>| Tracks {
            video: Some(VideoTrack::default()),
            audio,
            subtitles: Vec::new(),
        };
        let film = AudioTrack::default();
        let commentary = AudioTrack {
            commentary: Some(true),
            ..AudioTrack::default()
        };
        assert_eq!(
            no_audio(&tracks(Vec::new())).as_deref(),
            Some("no_audio · no audio track")
        );
        assert_eq!(
            no_audio(&tracks(vec![commentary.clone(), commentary.clone()])).as_deref(),
            Some("no_audio · 2 audio, all commentary")
        );
        assert_eq!(no_audio(&tracks(vec![film, commentary])), None);
        assert_eq!(no_audio(&Tracks::default()), None, "no tracks stated");
    }
}
