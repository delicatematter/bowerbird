use std::sync::Arc;

use crate::import::{ApiKey, Arr, ArrAccess, ImportSource};
use bowerbird_core::Reached;
use bowerbird_core::{CallContext, NoInput, Operation, OperationError, Registry, RegistryError};
use bowerbird_engine::{EngineSettings, MatchingSettings};
use bowerbird_http::HttpClient;
use bowerbird_profiles::{DecideOf, Profiles, ReleaseExplain};
use bowerbird_secrets::{SecretUse, Secrets};
use bowerbird_settings::Live;
use bowerbird_wants::want::TrackerOrderOf;
use schemars::JsonSchema;
use serde::Serialize;

use bowerbird_core::store::Store;

use crate::CompareSettings;
use crate::compare_list::CompareList;
use crate::shadow_plan::ShadowPlan;

pub fn register(
    registry: &mut Registry,
    settings: Live<CompareSettings>,
    http: &HttpClient,
    secrets: &Secrets,
    store: &Store,
    // What judges a Release: the Profiles, and Decide's reading of a stored Title.
    (profiles, decide_of, order_of): (&Profiles, DecideOf, TrackerOrderOf),
    // What the Rule chain reads.
    (engine_settings, storage, matching): (
        Live<EngineSettings>,
        Live<bowerbird_engine::StorageSettings>,
        Live<MatchingSettings>,
    ),
) -> Result<(), RegistryError> {
    registry.register(CompareList {
        settings: settings.clone(),
        store: store.clone(),
        explain: ReleaseExplain::new(
            profiles.clone(),
            bowerbird_engine::chain_settings_of(engine_settings, storage, matching),
            bowerbird_wants::want::title_of(store.clone()),
            decide_of,
        ),
        order_of,
        names: Default::default(),
    })?;
    registry.register(ShadowPlan {
        store: store.clone(),
    })?;
    registry.register(CompareTest(Arc::new(Shared {
        settings,
        http: http.clone(),
        secrets: secrets.clone(),
    })))?;
    Ok(())
}

struct Shared {
    settings: Live<CompareSettings>,
    http: HttpClient,
    secrets: Secrets,
}

/// Each stored connection's answer; null for one not stored or whose key Secret is unset.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareTestOutput {
    pub sonarr: Option<Reached>,
    pub radarr: Option<Reached>,
}

struct CompareTest(Arc<Shared>);

impl Operation for CompareTest {
    const NAME: &'static str = "compare_test";
    const DESCRIPTION: &'static str = "Tests each stored Sonarr and Radarr (settings `compare`): `ready`, `down`, `refused`, `wrong_app`, or null.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = CompareTestOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<CompareTestOutput, OperationError> {
        let (sonarr, radarr) = futures::join!(
            self.0.reach(ImportSource::Sonarr),
            self.0.reach(ImportSource::Radarr)
        );
        Ok(CompareTestOutput { sonarr, radarr })
    }
}

impl Shared {
    async fn reach(&self, source: ImportSource) -> Option<Reached> {
        let settings = self.settings.get();
        let (url, name) = settings.of(source).given()?;
        // Only a hand edit leaves the Secret unset (a save refuses it): nothing to ask with.
        let key = self.secrets.get(name, SecretUse::part(source.as_str()))?;
        let access = ArrAccess {
            url: url.to_owned(),
            api_key: ApiKey::new(key.expose().to_owned()),
        };
        match Arr::new(source, access, self.http.clone()) {
            Ok(arr) => Some(arr.reach().await),
            // Only a hand edit gets an address past `url_field::check`.
            Err(error) => {
                tracing::warn!(%error, source = source.as_str(), "compare address unusable");
                Some(Reached::Down)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use axum::http::StatusCode;
    use axum::response::IntoResponse as _;
    use bowerbird_core::{Caller, id::UserId};
    use bowerbird_http::testing::{Answer, Call, replay};
    use bowerbird_secrets::SecretName;
    use bowerbird_settings::SettingsSection as _;
    use bowerbird_settings::testing::{save, started};
    use serde_json::{Value, json};

    use super::*;
    use crate::Connection;

    const KEY: &str = "hand-written-key";

    /// A stand-in Sonarr and Radarr at `/<source>/api/v3/system/status`, refusing any other key.
    fn answer(call: &Call) -> Answer {
        let key = call
            .headers
            .get("x-api-key")
            .and_then(|key| key.to_str().ok());
        if key != Some(KEY) {
            return Answer::Made(StatusCode::UNAUTHORIZED.into_response());
        }
        let segments: Vec<&str> = call.path.split('/').collect();
        let ["", source, "api", "v3", "system", "status"] = segments.as_slice() else {
            return Answer::Made(StatusCode::NOT_FOUND.into_response());
        };
        Answer::Recorded(format!("{source}/system/status.json"), StatusCode::OK)
    }

    fn connection(url: Option<String>) -> Connection {
        Connection {
            api_key: url
                .as_ref()
                .map(|_| SecretName::try_new("compare.key").expect("name")),
            url,
        }
    }

    async fn test(sonarr: Option<String>, radarr: Option<String>, key: &str) -> Value {
        let (_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[("compare.key", key)]);
        let settings = CompareSettings {
            sonarr: connection(sonarr),
            radarr: connection(radarr),
            ..CompareSettings::default()
        };
        assert_eq!(settings.validate(), Vec::new());
        let (_settings, _saved, live) = started(&settings);
        call(&registered(live, &secrets)).await
    }

    fn registered(settings: Live<CompareSettings>, secrets: &Secrets) -> Registry {
        let mut registry = Registry::default();
        let http = HttpClient::new().expect("client");
        let store_dir = tempfile::tempdir().expect("dir");
        let store = bowerbird_wants::testing::store(&store_dir);
        let profiles = Profiles::shipped();
        let engine_settings = Live::fixed(EngineSettings::default());
        let decide_of = bowerbird_engine::decide_of(
            store.clone(),
            engine_settings.clone(),
            Live::fixed(Default::default()),
            Live::fixed(MatchingSettings::default()),
            Arc::new(std::collections::BTreeMap::new),
            profiles.clone(),
        );
        register(
            &mut registry,
            settings,
            &http,
            secrets,
            &store,
            (
                &profiles,
                decide_of,
                bowerbird_engine::tracker_order_of(Arc::new(std::collections::BTreeMap::new)),
            ),
            (
                engine_settings,
                Live::fixed(Default::default()),
                Live::fixed(MatchingSettings::default()),
            ),
        )
        .expect("registers");
        registry
    }

    async fn call(registry: &Registry) -> Value {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        (registry.call(context, "compare_test", json!({})).await).expect("answers")
    }

    #[tokio::test]
    async fn a_saved_address_is_the_one_the_next_test_asks() {
        let url = stand_in().await;
        let (_dir, secrets) = bowerbird_secrets::testing::secrets_with(&[("compare.key", KEY)]);
        let settings = CompareSettings {
            sonarr: connection(None),
            radarr: connection(Some(format!("{url}/sonarr"))),
            ..CompareSettings::default()
        };
        let (_settings, saved, live) = started(&settings);
        let registry = registered(live, &secrets);
        assert_eq!(call(&registry).await["radarr"], "wrong_app");
        save(
            &saved,
            json!({"compare.radarr.url": format!("{url}/radarr")}),
        );
        assert_eq!(call(&registry).await["radarr"], "ready");
    }

    #[tokio::test]
    async fn a_test_says_whether_each_stored_connection_answers() {
        let url = stand_in().await;
        let both = test(
            Some(format!("{url}/sonarr")),
            Some(format!("{url}/radarr")),
            KEY,
        )
        .await;
        assert_eq!(both, json!({"sonarr": "ready", "radarr": "ready"}));
        let wrong_key = test(Some(format!("{url}/sonarr")), None, "other").await;
        assert_eq!(wrong_key, json!({"sonarr": "refused", "radarr": null}));
        let swapped = test(
            Some(format!("{url}/radarr")),
            Some(format!("{url}/sonarr")),
            KEY,
        )
        .await;
        assert_eq!(
            swapped,
            json!({"sonarr": "wrong_app", "radarr": "wrong_app"})
        );
        let gone = Some(format!("{url}/elsewhere"));
        let closed = Some(format!("http://{}", bowerbird_http::testing::REFUSING));
        let neither = test(gone, closed, KEY).await;
        assert_eq!(neither, json!({"sonarr": "down", "radarr": "down"}));
    }

    async fn stand_in() -> String {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hand-written");
        replay(dir, answer).await.expect("stand-in")
    }

    #[test]
    fn one_half_of_a_connection_is_refused_naming_the_other() {
        let name = SecretName::try_new("compare.sonarr.api_key").expect("name");
        let settings = CompareSettings {
            sonarr: Connection {
                url: Some("http://sonarr:8989".into()),
                api_key: None,
            },
            radarr: Connection {
                url: Some(String::new()),
                api_key: Some(name),
            },
            ..CompareSettings::default()
        };
        let fields: Vec<String> = settings.validate().into_iter().map(|e| e.field).collect();
        assert_eq!(fields, ["compare.sonarr.api_key", "compare.radarr.url"]);
    }
}
