//! What Radarr or Sonarr knows of a file's quality, for what its own name does not say.

use bowerbird_core::{Kind, Modifier, Quality, Resolution, Source};
use bowerbird_profiles::parser;
use serde::Deserialize;

/// A file's `quality`: a name inside a `quality` of its own, beside its revision.
#[derive(Deserialize)]
pub(crate) struct FileQuality {
    quality: Option<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: Option<String>,
}

/// What the Release name says, then what the source's own quality adds.
pub(crate) fn stated(
    kind: Kind,
    release_name: Option<&str>,
    held: Option<&FileQuality>,
) -> Quality {
    let mut stated = release_name
        .map(|name| parser::for_kind(kind).parse(name).quality)
        .unwrap_or_default();
    let name = held.and_then(|held| held.quality.as_ref()?.name.as_deref());
    if let Some(named) = name.and_then(quality_named) {
        stated.fill_same_source(&named);
    }
    stated
}

/// Their quality names in our terms; none for one that says nothing here.
fn quality_named(name: &str) -> Option<Quality> {
    use Resolution::{P480, P576, P720, P1080, P2160};
    let (source, resolution, modifier) = match name {
        "WORKPRINT" => (Some(Source::Workprint), None, None),
        "CAM" => (Some(Source::Cam), None, None),
        "TELESYNC" => (Some(Source::Telesync), None, None),
        "TELECINE" => (Some(Source::Telecine), None, None),
        "REGIONAL" => (Some(Source::Dvd), Some(P480), Some(Modifier::Regional)),
        "DVDSCR" => (Some(Source::Dvd), Some(P480), Some(Modifier::Screener)),
        "DVD" => (Some(Source::Dvd), Some(P480), None),
        "DVD-R" => (Some(Source::Dvd), Some(P480), Some(Modifier::Disc)),
        // They also give these to a file whose source they do not know, so they state no TV
        // recording (BEHAVIORS 8.7).
        "SDTV" => (None, Some(P480), None),
        "HDTV-720p" => (None, Some(P720), None),
        "HDTV-1080p" => (None, Some(P1080), None),
        "HDTV-2160p" => (None, Some(P2160), None),
        "Raw-HD" => (Some(Source::Tv), Some(P1080), Some(Modifier::Raw)),
        "WEBDL-480p" => (Some(Source::WebDl), Some(P480), None),
        "WEBDL-720p" => (Some(Source::WebDl), Some(P720), None),
        "WEBDL-1080p" => (Some(Source::WebDl), Some(P1080), None),
        "WEBDL-2160p" => (Some(Source::WebDl), Some(P2160), None),
        "WEBRip-480p" => (Some(Source::WebRip), Some(P480), None),
        "WEBRip-720p" => (Some(Source::WebRip), Some(P720), None),
        "WEBRip-1080p" => (Some(Source::WebRip), Some(P1080), None),
        "WEBRip-2160p" => (Some(Source::WebRip), Some(P2160), None),
        "Bluray-480p" => (Some(Source::BluRay), Some(P480), None),
        "Bluray-576p" => (Some(Source::BluRay), Some(P576), None),
        "Bluray-720p" => (Some(Source::BluRay), Some(P720), None),
        "Bluray-1080p" => (Some(Source::BluRay), Some(P1080), None),
        "Bluray-2160p" => (Some(Source::BluRay), Some(P2160), None),
        // Radarr's name, then Sonarr's.
        "Remux-1080p" | "Bluray-1080p Remux" => {
            (Some(Source::BluRay), Some(P1080), Some(Modifier::Remux))
        }
        "Remux-2160p" | "Bluray-2160p Remux" => {
            (Some(Source::BluRay), Some(P2160), Some(Modifier::Remux))
        }
        // Said of a 4K disc too.
        "BR-DISK" => (Some(Source::BluRay), None, Some(Modifier::Disc)),
        _ => return None,
    };
    Some(Quality {
        source,
        resolution,
        modifier,
        ..Quality::default()
    })
}
