//! What a read of a held file's headers records. `build.rs` hashes this file into [`READER`], so
//! a fix here reaches the files already held.

use bowerbird_core::Resolution;
use bowerbird_core::plugin::{Container, Picture, ReadFailure, Unchecked};
use serde::{Deserialize, Serialize};

use super::{Header, MediaFile};

/// A hash of the code that reads headers and records them, made by `build.rs`. A scan reads a
/// held file again when another reader read it, so a build that changes nothing here reads none.
pub const READER: &str = env!("BOWERBIRD_HEADER_READER");

/// A read of a file's headers that did not fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadersRead {
    /// The [`READER`] that read them; in an older record, the build's version and commit.
    pub version: String,
    /// The file's modified time then, in nanoseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<u64>,
    /// They stated a color fact, so a recorded absence of HDR is proven. Without one, the
    /// name's HDR word stands, and with no word its HDR is not known. None: a read
    /// stored before it, which [`super::to_read`] reads again; not a bool, which any rewrite of
    /// such a record would store as false.
    #[serde(default)]
    pub color_stated: Option<bool>,
}

/// The resolution of the picture a read found, or why there is none.
pub fn resolution_read(
    found: &Result<Option<Container>, ReadFailure>,
) -> Result<Resolution, Unchecked> {
    match found {
        Ok(Some(container)) => (container.picture)
            .map(Picture::resolution)
            .ok_or(Unchecked::Unreadable),
        Ok(None) => Err(Unchecked::Container),
        Err(failure) => Err(failure.why),
    }
}

/// [`super::fill_read`]'s change to one file.
pub(super) fn take_read(
    file: &mut MediaFile,
    found: &Result<Option<Container>, ReadFailure>,
    modified: Option<u64>,
) {
    file.set_resolution(resolution_read(found));
    match found {
        Err(failure) if matches!(failure.why, Unchecked::CannotOpen | Unchecked::Unreadable) => {
            if file.read_failed {
                file.unchecked = Some(failure.why);
                file.declared_bytes = None;
            }
            file.read_failed = true;
            file.headers_read = None;
        }
        found => {
            let color = match found {
                Ok(Some(container)) => container.color,
                Ok(None) => None,
                Err(failure) => failure.color,
            };
            file.read_failed = false;
            file.headers_read = Some(HeadersRead {
                version: READER.to_owned(),
                modified,
                color_stated: Some(color.is_some()),
            });
            if let Some(color) = color
                && !file.verified()
            {
                file.quality.hdr = color.over(file.quality.hdr);
                // Its headers stated a color, so they, not a source, give its HDR.
                file.quality.hdr_from = None;
            }
            match found {
                Ok(Some(container)) => {
                    file.tracks = Some(container.tracks.clone());
                    let read = Header::from(container);
                    let header = &mut file.header;
                    header.running_seconds = read.running_seconds.or(header.running_seconds);
                    header.width = read.width.or(header.width);
                    header.height = read.height.or(header.height);
                    file.unchecked = None;
                    file.declared_bytes = None;
                }
                Ok(None) => {
                    if matches!(
                        file.unchecked,
                        Some(Unchecked::CannotOpen | Unchecked::Unreadable)
                    ) {
                        file.unchecked = None;
                    }
                }
                Err(failure) => {
                    file.unchecked = Some(failure.why);
                    file.declared_bytes = failure.declared_bytes;
                }
            }
        }
    }
}
