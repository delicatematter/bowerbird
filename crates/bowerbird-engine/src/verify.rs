//! Verify: what a video's container says against what its Release claimed.

use std::time::Duration;

use bowerbird_core::plugin::Container;
use bowerbird_core::{Kind, Profile, Quality};

/// The Quality to record and why it passed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Verified {
    pub quality: Quality,
    pub reason: String,
}

/// Shorter is a sample. Low enough for short films and anime shorts, well above the
/// minute or two a sample runs.
fn shortest(kind: Kind) -> Duration {
    match kind {
        Kind::Film => Duration::from_secs(20 * 60),
        Kind::Series | Kind::DailyShow | Kind::Anime => Duration::from_secs(3 * 60),
    }
}

/// `Err` is why the Release is refused. The container's resolution replaces the claimed
/// one; that refuses only when it leaves the Profile's bounds.
pub(crate) fn verify(
    kind: Kind,
    container: &Container,
    claimed: Quality,
    profile: Option<&Profile>,
) -> Result<Verified, String> {
    let what = match kind {
        Kind::Film => "a film",
        Kind::Series | Kind::DailyShow | Kind::Anime => "an episode",
    };
    let Some(duration) = container.duration else {
        return Err("the container gives no duration".to_owned());
    };
    let runs = runtime(duration);
    if duration < shortest(kind) {
        return Err(format!("runs {runs}, too short for {what}: a sample"));
    }
    let Some(picture) = container.picture else {
        return Err("the container has no video track".to_owned());
    };
    let found = picture.resolution();
    let size = format!("{}x{}", picture.width, picture.height);
    let quality = Quality {
        resolution: Some(found),
        ..claimed
    };
    if claimed.resolution != Some(found)
        && let Some(out) = profile.and_then(|p| p.out_of_bounds(&quality))
    {
        return Err(match claimed.resolution {
            Some(said) => format!("{size} is {found}, not the {said} the Release claimed: {out}"),
            None => format!("{size} is {found}: {out}"),
        });
    }
    let reason = match claimed.resolution {
        Some(said) if said != found => {
            format!("{runs}, {size}: {found}, not the {said} the Release claimed")
        }
        _ => format!("{runs}, {size}"),
    };
    Ok(Verified { quality, reason })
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
    use bowerbird_core::plugin::Picture;
    use bowerbird_core::{Resolution, Source};

    use super::*;

    fn container(seconds: u64, width: u32, height: u32) -> Container {
        Container {
            duration: Some(Duration::from_secs(seconds)),
            picture: Some(Picture { width, height }),
        }
    }

    fn claimed(resolution: Resolution) -> Quality {
        Quality::new(Some(Source::BluRay), Some(resolution), None)
    }

    fn profile(minimum: Resolution) -> Profile {
        serde_json::from_value(serde_json::json!({
            "rules": [{"rule": "quality"}],
            "minimum": {"resolution": minimum},
        }))
        .unwrap()
    }

    #[test]
    fn verify_table() {
        let film_1080 = claimed(Resolution::P1080);
        let minimum_1080 = profile(Resolution::P1080);
        type Case<'a> = (
            &'a str,
            Kind,
            Container,
            Option<&'a Profile>,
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
                Kind::Series,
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
                    "1280x720 is 720p, not the 1080p the Release claimed: blu_ray 720p is below the minimum 1080p",
                ),
            ),
            (
                "no duration",
                Kind::Film,
                Container {
                    duration: None,
                    picture: None,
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
                },
                None,
                Err("the container has no video track"),
            ),
        ];
        for (name, kind, container, profile, want) in cases {
            let got = verify(kind, &container, film_1080, profile);
            let got = got
                .as_ref()
                .map(|v| v.reason.as_str())
                .map_err(String::as_str);
            assert_eq!(got, want, "{name}");
        }
        let upscale = verify(Kind::Film, &container(6720, 1280, 720), film_1080, None).unwrap();
        assert_eq!(
            upscale.quality.resolution,
            Some(Resolution::P720),
            "the container's resolution is recorded"
        );
        let unclaimed = Quality::new(Some(Source::BluRay), None, None);
        assert_eq!(
            verify(
                Kind::Film,
                &container(6720, 1280, 720),
                unclaimed,
                Some(&minimum_1080)
            ),
            Err("1280x720 is 720p: blu_ray 720p is below the minimum 1080p".to_owned()),
            "no claim is still held to the bounds"
        );
    }
}
