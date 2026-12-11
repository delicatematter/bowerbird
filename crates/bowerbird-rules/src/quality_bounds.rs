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
        let ladder = profile.ladder();
        let quality = candidate.parsed.quality;
        let Some(rank) = ladder.rank(&quality) else {
            return Ok(if profile.minimum.is_some() {
                Decision::reject(format!("{quality} is on no rung, below the minimum"))
            } else {
                Decision::accept(0, format!("{quality} is on no rung; no minimum"))
            });
        };
        if let Some(minimum) = &profile.minimum
            && ladder.lowest(minimum).is_some_and(|lowest| rank < lowest)
        {
            return Ok(Decision::reject(format!(
                "{quality} is below the minimum {minimum}"
            )));
        }
        if let Some(maximum) = &profile.maximum
            && ladder
                .highest(maximum)
                .is_some_and(|highest| rank > highest)
        {
            return Ok(Decision::reject(format!(
                "{quality} is above the maximum {maximum}"
            )));
        }
        Ok(Decision::accept(0, format!("{quality} is within bounds")))
    }
}
