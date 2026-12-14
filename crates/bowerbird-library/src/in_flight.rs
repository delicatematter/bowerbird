//! Placements in flight: files a Job has put in a Media path and not yet recorded. A scan
//! leaves them alone (#1275). See docs/architecture/library.md.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bowerbird_core::LibraryPath;
use bowerbird_core::id::MediaPathId;

type Destination = (MediaPathId, LibraryPath);

/// Every [`InFlightClaim`]'s destinations.
#[derive(Debug, Clone, Default)]
pub struct InFlight(Arc<Mutex<BTreeSet<Destination>>>);

impl InFlight {
    /// Claims nothing until [`InFlightClaim::add`]; dropped, it lets go of all it claimed.
    pub fn claim(&self) -> InFlightClaim {
        InFlightClaim {
            in_flight: self.clone(),
            destinations: Vec::new(),
        }
    }

    /// Asked under the store's lock, where a placement's record is written and a scan's
    /// adoption decided.
    pub(crate) fn contains(&self, media_path_id: &MediaPathId, path: &LibraryPath) -> bool {
        self.lock().contains(&(media_path_id.clone(), path.clone()))
    }

    fn lock(&self) -> MutexGuard<'_, BTreeSet<Destination>> {
        // A panic while held leaves the set itself whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One Job's destinations, every one it names, from before its first rename until its
/// record has committed.
#[must_use = "dropping it lets go at once"]
pub struct InFlightClaim {
    in_flight: InFlight,
    destinations: Vec<Destination>,
}

impl InFlightClaim {
    pub fn add(&mut self, media_path_id: &MediaPathId, path: &LibraryPath) {
        let destination = (media_path_id.clone(), path.clone());
        self.in_flight.lock().insert(destination.clone());
        self.destinations.push(destination);
    }
}

impl Drop for InFlightClaim {
    fn drop(&mut self) {
        let mut in_flight = self.in_flight.lock();
        for destination in self.destinations.drain(..) {
            in_flight.remove(&destination);
        }
    }
}
