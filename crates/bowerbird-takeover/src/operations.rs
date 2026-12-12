use std::collections::BTreeMap;

use bowerbird_core::id::ProfileId;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Operation, OperationError, Registry, RegistryError,
};
use bowerbird_http::{HttpClient, RateLimitKey};
use bowerbird_rules::Profiles;
use bowerbird_store::Store;
use bowerbird_store::want::Commit;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::arr::Arr;
use crate::takeover::{ProfileMap, TakeoverCounts, TakeoverItem, takeover};
use crate::takeover_settings::TakeoverSettings;
use crate::takeover_source::TakeoverSource;

pub fn register(
    registry: &mut Registry,
    settings: TakeoverSettings,
    http: &HttpClient,
    store: &Store,
    bus: &EventBus,
    profiles: &Profiles,
) -> Result<(), RegistryError> {
    let mut sources = Vec::new();
    let configured = [
        (TakeoverSource::Radarr, settings.radarr),
        (TakeoverSource::Sonarr, settings.sonarr),
    ];
    for (source, one) in configured {
        let Some(one) = one else { continue };
        http.set_rate_limit(
            &RateLimitKey::takeover(source.display_name()),
            Some(settings.rate_limit),
        );
        sources.push(Arr::new(source, one, http.clone()));
    }
    registry.register(Takeover {
        sources,
        store: store.clone(),
        bus: bus.clone(),
        profiles: profiles.clone(),
    })?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeoverInput {
    /// Leave out to read each source set in settings.
    #[serde(default)]
    pub source: Option<TakeoverSource>,
    /// Their quality profile names to Profile ids, e.g. {"HD-1080p": "1080p"}.
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileId>,
    /// The Profile for a quality profile not in `profiles`.
    #[serde(default)]
    pub default_profile: Option<ProfileId>,
    /// Say what applying would do, change nothing.
    #[serde(default)]
    pub plan: bool,
    /// Skip this many items; with `limit`, pages through them. Applying changes every
    /// item whatever the page.
    #[serde(default)]
    pub offset: u32,
    /// At most this many items, up to 500. Default 100.
    #[serde(default = "default_limit")]
    pub limit: u32,
}

const MAX_LIMIT: u32 = 500;

fn default_limit() -> u32 {
    100
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TakeoverOutput {
    /// The films and shows the sources hold, unmonitored ones included: a page of them.
    pub items: Vec<TakeoverItem>,
    /// Items across every page. A library of hundreds is hundreds of kilobytes in one
    /// answer, too much for an agent to read at once.
    pub total: u32,
    pub counts: TakeoverCounts,
    /// False for a plan.
    pub applied: bool,
}

pub struct Takeover {
    sources: Vec<Arr>,
    store: Store,
    bus: EventBus,
    profiles: Profiles,
}

impl Operation for Takeover {
    const NAME: &'static str = "takeover";
    const DESCRIPTION: &'static str = "Take over what Radarr and Sonarr monitor, reading \
        them and never writing to them. Each monitored film or show is matched to the \
        Library by its TMDB, TVDB or IMDb id: one already there gets the Profile its quality \
        profile maps to (and a show its follow choice), so upgrades run for what is on disk; \
        one with a monitored film or episode missing gets a Want with the monitored seasons \
        and episodes as its Scope. An unmonitored one already in the Library is set to \
        never upgrade. New Wants are searched at the worker's usual pace. Running \
        it again changes only what differs. Call with plan: true first to show the person \
        each item and what would happen; items come a page at a time (offset, limit), \
        while counts and an apply cover them all.";
    type Input = TakeoverInput;
    type Output = TakeoverOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TakeoverInput,
    ) -> Result<TakeoverOutput, OperationError> {
        if input.limit == 0 || input.limit > MAX_LIMIT {
            return Err(OperationError::new(
                ErrorKind::InvalidInput,
                format!("limit must be 1 to {MAX_LIMIT}"),
            ));
        }
        let mapped = input.profiles.values().chain(&input.default_profile);
        for profile_id in mapped {
            check_profile(&self.profiles, profile_id)?;
        }
        let sources: Vec<&Arr> = self
            .sources
            .iter()
            .filter(|arr| input.source.is_none_or(|source| arr.source() == source))
            .collect();
        if sources.is_empty() {
            let wanted = input.source.map_or("radarr or sonarr", |s| s.as_str());
            return Err(OperationError::new(
                ErrorKind::Unavailable,
                format!("no {wanted} to take over from"),
            )
            .with_hint(format!("set takeover.{wanted}.url and api_key in settings")));
        }
        let mut items = Vec::new();
        for arr in sources {
            let monitored = arr.monitored().await?;
            items.extend(monitored.into_iter().map(|item| (arr.source(), item)));
        }
        let map = ProfileMap {
            profiles: input.profiles,
            default: input.default_profile,
        };
        map.check(&items)?;
        let commit = if input.plan {
            Commit::Plan
        } else {
            Commit::Apply
        };
        let by = context.caller.to_string();
        let bus = self.bus.clone();
        let (items, counts) = self
            .store
            .call(move |connection| takeover(connection, &bus, &items, &map, &by, commit))
            .await?;
        let total = u32::try_from(items.len()).unwrap_or(u32::MAX);
        let items = items
            .into_iter()
            .skip(input.offset as usize)
            .take(input.limit as usize)
            .collect();
        Ok(TakeoverOutput {
            items,
            total,
            counts,
            applied: commit == Commit::Apply,
        })
    }
}

/// A typo would otherwise surface only later, as a failed Job.
fn check_profile(profiles: &Profiles, profile_id: &ProfileId) -> Result<(), OperationError> {
    match profiles.get(profile_id) {
        Ok(_) => Ok(()),
        Err(error) if error.kind == ErrorKind::NotFound => Err(OperationError {
            kind: ErrorKind::InvalidInput,
            message: format!("profiles: {}", error.message),
            ..error
        }),
        Err(error) => Err(error),
    }
}
