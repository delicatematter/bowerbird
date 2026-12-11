use crate::parsed_release::{Modifier, Quality, Resolution, Source};

/// Qualities worst to best; what "better" means. Each rung is a pattern: a Quality sits on
/// the highest rung it matches, and a bound names the rungs it matches.
#[derive(Debug, Clone, Copy)]
pub struct QualityLadder<'a> {
    rungs: &'a [Quality],
}

/// Pre-release sources and DVD at the bottom whatever their resolution, then by
/// resolution, and within one by source as Radarr orders them. No rung names only a
/// resolution: a `CAM 1080p` would otherwise climb above a `WEB-DL 720p`.
pub const BUILTIN_LADDER: &[Quality] = &[
    by_source(Source::Cam),
    by_source(Source::Telesync),
    by_source(Source::Telecine),
    by_source(Source::Workprint),
    by_source(Source::Dvd),
    rung(Source::Tv, Resolution::P480),
    rung(Source::WebRip, Resolution::P480),
    rung(Source::WebDl, Resolution::P480),
    rung(Source::BluRay, Resolution::P480),
    rung(Source::Tv, Resolution::P576),
    rung(Source::WebRip, Resolution::P576),
    rung(Source::WebDl, Resolution::P576),
    rung(Source::BluRay, Resolution::P576),
    rung(Source::Tv, Resolution::P720),
    rung(Source::WebRip, Resolution::P720),
    rung(Source::WebDl, Resolution::P720),
    rung(Source::BluRay, Resolution::P720),
    rung(Source::Tv, Resolution::P1080),
    rung(Source::WebRip, Resolution::P1080),
    rung(Source::WebDl, Resolution::P1080),
    rung(Source::BluRay, Resolution::P1080),
    remux(Resolution::P1080),
    rung(Source::Tv, Resolution::P2160),
    rung(Source::WebRip, Resolution::P2160),
    rung(Source::WebDl, Resolution::P2160),
    rung(Source::BluRay, Resolution::P2160),
    remux(Resolution::P2160),
];

const fn by_source(source: Source) -> Quality {
    Quality::new(Some(source), None, None)
}

const fn rung(source: Source, resolution: Resolution) -> Quality {
    Quality::new(Some(source), Some(resolution), None)
}

const fn remux(resolution: Resolution) -> Quality {
    Quality::new(
        Some(Source::BluRay),
        Some(resolution),
        Some(Modifier::Remux),
    )
}

impl Default for QualityLadder<'static> {
    fn default() -> Self {
        Self::new(BUILTIN_LADDER)
    }
}

impl<'a> QualityLadder<'a> {
    pub const fn new(rungs: &'a [Quality]) -> Self {
        Self { rungs }
    }

    pub fn rungs(&self) -> &'a [Quality] {
        self.rungs
    }

    /// The highest rung the Quality matches; `None` when it is on none.
    pub fn rank(&self, quality: &Quality) -> Option<usize> {
        self.rungs.iter().rposition(|rung| quality.matches(rung))
    }

    /// The lowest rung the bound names: where a minimum or a cutoff starts.
    pub fn lowest(&self, bound: &Quality) -> Option<usize> {
        self.rungs.iter().position(|rung| rung.matches(bound))
    }

    /// The highest rung the bound names: where a maximum ends.
    pub fn highest(&self, bound: &Quality) -> Option<usize> {
        self.rungs.iter().rposition(|rung| rung.matches(bound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(source: Option<Source>, resolution: Resolution) -> Quality {
        Quality::new(source, Some(resolution), None)
    }

    #[test]
    fn better_is_higher_on_the_ladder() {
        let ladder = QualityLadder::default();
        let rank = |q: Quality| ladder.rank(&q).unwrap();
        let web_720 = rank(quality(Some(Source::WebDl), Resolution::P720));
        let web_1080 = rank(quality(Some(Source::WebDl), Resolution::P1080));
        let blu_ray_1080 = rank(quality(Some(Source::BluRay), Resolution::P1080));
        let remux_1080 = rank(Quality::new(
            Some(Source::BluRay),
            Some(Resolution::P1080),
            Some(Modifier::Remux),
        ));
        let cam_1080 = rank(quality(Some(Source::Cam), Resolution::P1080));
        assert!(web_720 < web_1080, "resolution first");
        assert!(web_1080 < blu_ray_1080, "then source");
        assert!(blu_ray_1080 < remux_1080, "a remux beats an encode");
        assert!(cam_1080 < web_720, "a cam stays at the bottom");
        assert_eq!(
            ladder.rank(&Quality::new(None, Some(Resolution::P1080), None)),
            None,
            "no source, no rung"
        );
    }

    #[test]
    fn a_bound_names_a_span_of_rungs() {
        let ladder = QualityLadder::default();
        let p1080 = Quality::new(None, Some(Resolution::P1080), None);
        let low = ladder.lowest(&p1080).unwrap();
        let high = ladder.highest(&p1080).unwrap();
        assert_eq!(ladder.rungs()[low], rung(Source::Tv, Resolution::P1080));
        assert_eq!(ladder.rungs()[high], remux(Resolution::P1080));
        let blu_ray_1080 = rung(Source::BluRay, Resolution::P1080);
        assert_eq!(
            ladder.lowest(&blu_ray_1080),
            ladder.rank(&blu_ray_1080),
            "a cutoff starts at its own rung"
        );
    }
}
