use bowerbird_core::{CallContext, Operation, OperationError, Registry, RegistryError};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::film::FilmParser;
use crate::parsed_release::ParsedRelease;
use crate::parser::Parser;

pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    registry.register(ReleaseParse)?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseParseInput {
    /// A release or file name, not a Unix path (names use `/` themselves), e.g. `Some.Film.2019.2160p.UHD.BluRay.x265-GROUP`.
    pub name: String,
}

pub struct ReleaseParse;

impl Operation for ReleaseParse {
    const NAME: &'static str = "release_parse";
    const DESCRIPTION: &'static str =
        "Read title, year, edition, quality, group and languages from a film release name.";
    const READ_ONLY: bool = true;
    type Input = ReleaseParseInput;
    type Output = ParsedRelease;

    async fn call(
        &self,
        _: CallContext,
        input: ReleaseParseInput,
    ) -> Result<ParsedRelease, OperationError> {
        Ok(FilmParser.parse(&input.name))
    }
}
