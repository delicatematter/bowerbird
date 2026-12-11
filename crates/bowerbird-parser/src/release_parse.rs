use bowerbird_core::plugin::Parser;
use bowerbird_core::{
    CallContext, Kind, Operation, OperationError, ParsedRelease, Registry, RegistryError,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::film::FilmParser;
use crate::series::SeriesParser;

pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    registry.register(ReleaseParse)?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseParseInput {
    /// A release or file name, not a Unix path (names use `/` themselves), e.g. `Some.Film.2019.2160p.UHD.BluRay.x265-GROUP`.
    pub name: String,
    /// How to read the name; `film` when absent. Any show Kind reads seasons, numbers,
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
        Ok(match input.kind {
            None | Some(Kind::Film) => FilmParser.parse(&input.name),
            Some(Kind::Series | Kind::DailyShow | Kind::Anime) => SeriesParser.parse(&input.name),
        })
    }
}
