use bowerbird_core::{
    CallContext, Kind, Operation, OperationError, ParsedRelease, Registry, RegistryError,
};
use schemars::JsonSchema;
use serde::Deserialize;

pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    registry.register(ReleaseParse)?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseParseInput {
    /// A release or file name, not a Unix path (names use `/` themselves), e.g. `Some.Film.2019.2160p.UHD.BluRay.x265-GROUP`.
    pub release_name: String,
    /// How to read `release_name`; `film` when absent. `show` reads seasons, numbers,
    /// absolute numbers and air dates.
    pub kind: Option<Kind>,
}

pub struct ReleaseParse;

impl Operation for ReleaseParse {
    const NAME: &'static str = "release_parse";
    const DESCRIPTION: &'static str = "Read title, year, quality, group, languages and, for a show, seasons and numbers from a release name.";
    const READ_ONLY: bool = true;
    type Input = ReleaseParseInput;
    type Output = ParsedRelease;

    async fn call(
        &self,
        _: CallContext,
        input: ReleaseParseInput,
    ) -> Result<ParsedRelease, OperationError> {
        Ok(crate::parser::for_kind(input.kind.unwrap_or(Kind::Film)).parse(&input.release_name))
    }
}
