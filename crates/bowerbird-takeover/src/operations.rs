use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use bowerbird_cache::{CacheError, Caches};

use bowerbird_core::id::ProfileId;
use bowerbird_core::{
    CallContext, ErrorKind, EventBus, Limit, Offset, Operation, OperationError, Page, Registry,
    RegistryError,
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

/// Shows whose episodes are kept; above any real Sonarr's library.
const KEPT_SHOWS: usize = 50_000;

#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error(transparent)]
    Cache(#[from] CacheError),
}

pub fn register(
    registry: &mut Registry,
    settings: TakeoverSettings,
    http: &HttpClient,
    caches: &Caches,
    store: &Store,
    bus: &EventBus,
    profiles: &Profiles,
) -> Result<(), RegisterError> {
    let kept = caches.memory_cache("sonarr_episodes", Duration::from_secs(10 * 60), KEPT_SHOWS)?;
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
        sources.push(Arr::new(source, one, http.clone(), kept.clone()));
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
    /// Say what applying would do, change nothing. Applying changes every item whatever
    /// the page.
    #[serde(default)]
    pub plan: bool,
    #[serde(default)]
    pub offset: Offset,
    #[serde(default)]
    pub limit: Limit,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TakeoverOutput {
    #[serde(flatten)]
    pub page: Page<TakeoverItem>,
    pub counts: TakeoverCounts,
    /// False for a plan.
    pub applied: bool,
    /// Calls made to Radarr and Sonarr.
    pub calls: u32,
    /// Shows whose episodes came from a read in the last ten minutes, their series
    /// unchanged since, instead of a call each.
    pub kept: u32,
    /// How long the run took, reads included.
    pub elapsed_ms: u64,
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
        each item and what would happen; items, unmonitored ones included, come a page at \
        a time, as a library of hundreds is hundreds of kilobytes, while counts and an apply \
        cover them all. Another page or the apply soon after reuses \
        the plan's read of each unchanged show.";
    type Input = TakeoverInput;
    type Output = TakeoverOutput;

    async fn call(
        &self,
        context: CallContext,
        input: TakeoverInput,
    ) -> Result<TakeoverOutput, OperationError> {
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
        let started = Instant::now();
        let mut items = Vec::new();
        let (mut calls, mut kept) = (0, 0);
        for arr in sources {
            let read = arr.monitored().await?;
            calls += read.calls;
            kept += read.kept;
            items.extend(read.items.into_iter().map(|item| (arr.source(), item)));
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
        Ok(TakeoverOutput {
            page: Page::of(items, input.offset, input.limit),
            counts,
            applied: commit == Commit::Apply,
            calls,
            kept,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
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
