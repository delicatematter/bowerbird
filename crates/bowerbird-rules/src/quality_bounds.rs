use bowerbird_core::OperationError;
use bowerbird_core::plugin::{Candidate, Decision, Rule};

/// The Profile's `minimum` and `maximum`, first in every chain that has either. Reads them
/// from the Candidate's Profile, so it has no arguments.
pub(crate) struct QualityBounds;

impl QualityBounds {
    pub const NAME: &'static str = "quality";
}

impl Rule for QualityBounds {
    fn decide(&self, candidate: &Candidate<'_>) -> Result<Decision, OperationError> {
        let profile = candidate.profile;
        let quality = candidate.parsed.quality;
        if let Some(reason) = profile.out_of_bounds(&quality) {
            return Ok(Decision::reject(reason));
        }
        Ok(if profile.ladder().rank(&quality).is_none() {
            Decision::accept(0, format!("{quality} is on no rung; no minimum"))
        } else {
            Decision::accept(0, format!("{quality} is within bounds"))
        })
    }
}
