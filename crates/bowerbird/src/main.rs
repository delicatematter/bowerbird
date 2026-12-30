mod adapter_save;
#[cfg(test)]
mod adding_an_adapter;
mod appearance;
mod arguments;
#[cfg(test)]
mod asking;
mod automations;
#[cfg(test)]
mod caller_events;
mod client_switch;
mod client_test;
#[cfg(test)]
mod debug_budget;
#[cfg(test)]
mod described;
mod download_client;
mod download_folders;
#[cfg(test)]
mod entered_values;
#[cfg(test)]
mod feedback_sent;
mod folders;
#[cfg(test)]
mod followed_lists;
#[cfg(test)]
mod form_order;
mod frequency_rewrite;
#[cfg(test)]
mod fresh_metadata;
mod gone_settings;
mod http_server;
mod http_settings;
mod https;
#[cfg(test)]
mod import;
mod install_id;
mod lets_encrypt;
#[cfg(test)]
mod lists;
#[cfg(test)]
mod logs;
#[cfg(test)]
mod metadata_live;
mod naming_save;
#[cfg(test)]
mod new_want_profile;
mod older_state;
#[cfg(test)]
mod onboarding_steps;
mod password_sign_in;
#[cfg(test)]
mod prowlarr;
#[cfg(test)]
mod query_plans;
#[cfg(test)]
mod relay_answers;
#[cfg(test)]
mod relay_source;
#[cfg(test)]
mod repeats;
mod save_path_overlap;
mod schedule_work;
mod scoring_rewrite;
#[cfg(test)]
mod search_by_id;
mod secret_command;
#[cfg(test)]
mod secret_values;
mod secrets_left_out;
mod serve;
#[cfg(test)]
mod settings_homes;
mod settings_needed;
#[cfg(test)]
mod settings_save;
mod setup_mode;
mod setup_profiles;
mod state_lock;
mod system;
#[cfg(test)]
mod test_router;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod token_scopes;
#[cfg(test)]
mod tool_classes;
mod tracker_rename;
mod tuning_save;
#[cfg(test)]
mod tvdb_source;
#[cfg(test)]
mod ui_types;
mod warning_checks;
mod webhooks;
#[cfg(test)]
mod writes;

use std::sync::Arc;

use anyhow::Context as _;
use bowerbird::events::Outlets;
use bowerbird::observability::Observability;
use bowerbird::server_settings::ServerSettings;
use bowerbird_auth::Auth;
use bowerbird_core::plugin::{MetadataSource, MetadataSourceName};
use bowerbird_core::store::{Store, Tables};
use bowerbird_core::{EventBus, Registry};
use bowerbird_engine::schedules::Schedules;
use bowerbird_engine::{
    CrossSeedTo, CrossSeeding, DownloadClientNow, Engine, FormerClient, HitAndRunThreshold,
    Indexers, MustFinish, Plugins, SeedingRules,
};
use bowerbird_http::HttpClient;
use bowerbird_indexers::CrossSeedMatch;
use bowerbird_indexers::script::ScriptHost;
use bowerbird_profiles::Profiles;
use bowerbird_secrets::Secrets;
use bowerbird_settings::{Live, Settings};
use bowerbird_wants::Retention;

use crate::arguments::{Arguments, LOG_LEVEL};
pub(crate) use crate::folders::Folders;

/// A crate with tables adds its `TABLES` here.
const AREAS: &[Tables] = &[
    bowerbird_wants::TABLES,
    bowerbird::events::TABLES,
    bowerbird_auth::TABLES,
    bowerbird_engine::TABLES,
    bowerbird_library::TABLES,
    bowerbird_engine::schedules::TABLES,
    bowerbird::onboarding::TABLES,
    bowerbird::feedback::TABLES,
    bowerbird_indexers::TABLES,
    bowerbird_compare::TABLES,
    bowerbird_lists::TABLES,
];

/// The registry, and what `serve` runs beside it.
struct App {
    registry: Registry,
    auth: Auth,
    outlets: Outlets,
    indexers: Arc<bowerbird_indexers::Indexers>,
    engine: Engine,
    schedules: Schedules,
    store: Store,
    saved: Arc<bowerbird_settings::SavedSettings>,
    importer: bowerbird_compare::import::Importer,
    /// Shadow's poller; none in Active.
    compare: Option<bowerbird_compare::Poller>,
    /// What MCP's tool list says in place of an embedded Config item.
    config_pointers: bowerbird::mcp::ConfigPointers,
    feedback: bowerbird::feedback::Feedback,
    secrets_left_out: secrets_left_out::SecretsLeftOut,
    save_path_overlap: save_path_overlap::SavePathOverlap,
    password_sign_in: password_sign_in::PasswordSignIn,
    settings_needed: settings_needed::SettingsNeeded,
    lets_encrypt: lets_encrypt::LetsEncrypt,
    webhooks: webhooks::Webhooks,
}

/// Every crate with operations exposes `register`; add one line here per crate.
fn app(
    mut settings: Settings,
    folders: &Folders,
    secrets: Secrets,
    mut sources: SourceConstants,
    server: &Live<ServerSettings>,
    started_at: i64,
) -> anyhow::Result<App> {
    // Restarts on a change: read once.
    let mode = server.get().mode;
    let mut registry = Registry::default();
    bowerbird_profiles::parser::register(&mut registry)?;
    let mut script_host = ScriptHost::new(bowerbird_indexers::script::ScriptLimits::default());
    bowerbird_indexers::register_host_functions(script_host.engine_mut());
    let scripts = Arc::new(script_host);
    let database = folders.state.join("bowerbird.db");
    let config_dir = folders.state.join("config");
    let own_folders = bowerbird_library::OwnFolders::state(&folders.state)
        .with("the cache folder", folders.cache.clone())
        .with("the secrets folder", folders.secrets.clone())
        .with("the key folder", folders.key.clone())
        .with("the database", database.clone());
    let caches = bowerbird_http::cache::Caches::new(folders.cache.clone());
    // Built once: clones share the connection pool and the Rate limits. Plugin
    // crates take a clone at registration.
    let timeout = http_settings::request_timeout(settings.section()?);
    let http = HttpClient::new()?.timing_out_after(timeout.clone());
    let download_settings = settings.section::<bowerbird_engine::DownloadSettings>()?;
    let (download_client, former_client) =
        download_client::chosen(&mut settings, download_settings.clone(), &http, &secrets)?;
    let bus = EventBus::default();
    let store = Store::open(database, AREAS)?;
    http.keep_rate_limits(Arc::new(bowerbird_indexers::StoredRateLimits::new(
        store.clone(),
    )));
    http.follow_feed_paces(Arc::new(bowerbird_engine::StoredFeedPaces::new(
        store.clone(),
    )));
    let install = install_id::kept(&folders.state)?;
    // `app` also runs in plain tests, outside any runtime.
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(install_id::renew_monthly(
            folders.state.clone(),
            install.clone(),
        ));
    }
    let acme = match sources.acme.take() {
        Some(stand_in) => stand_in,
        None => lets_encrypt::Acme::lets_encrypt(timeout)?,
    };
    let list_addresses = sources.lists.take().unwrap_or_default();
    let (metadata_source, relay, routing) = metadata_source(
        &mut settings,
        &http,
        &caches,
        &store,
        &bus,
        &secrets,
        sources,
        install.clone(),
    )?;
    let feedback = bowerbird::feedback::register(
        &mut registry,
        &store,
        &bus,
        settings.section()?,
        Arc::clone(&relay),
    )?;
    registry.register(bowerbird_metadata::RelayAbout { relay })?;
    let auth_settings: Live<bowerbird_auth::AuthSettings> = settings.section()?;
    let lets_encrypt =
        lets_encrypt::LetsEncrypt::new(server.clone(), secrets.clone(), store.clone(), acme);
    let retention = Retention::new(store.clone(), bus.clone(), settings.section()?);
    let engine_settings = settings.section::<bowerbird_engine::EngineSettings>()?;
    let scoring_settings = settings.section::<bowerbird_engine::ScoringSettings>()?;
    let matching = settings.section::<bowerbird_engine::MatchingSettings>()?;
    let security = settings.section::<bowerbird_engine::SecuritySettings>()?;
    let cleanup_settings = settings.section::<bowerbird_engine::CleanupSettings>()?;
    let storage_settings = settings.section::<bowerbird_engine::StorageSettings>()?;
    let own_folders = own_folders.with("the config folder", config_dir.clone());
    if bowerbird_settings::config::rewrite_before_load::<bowerbird_core::Library>(
        &config_dir,
        bowerbird_core::Library::ID,
        bowerbird_library::old_library::rewrite,
    )? {
        tracing::info!("library.yaml: holds and default_media_path rewritten as an ordered list");
    }
    let profiles = bowerbird_settings::config::rewrite_each_before_load::<bowerbird_core::Profile>(
        &config_dir,
        bowerbird_core::profile::rewrite_older,
    )?;
    if !profiles.is_empty() {
        tracing::info!(?profiles, "Profiles rewritten: they held older keys");
    }
    setup_profiles::run(&config_dir, &store)?;
    bowerbird_settings::config::rewrite_each_before_load::<bowerbird_indexers::Adapter>(
        &config_dir,
        bowerbird_indexers::rewrite_older,
    )?;
    let adapters = bowerbird_settings::config::place_once::<bowerbird_indexers::Adapter>(
        &config_dir,
        bowerbird_indexers::SHIPPED,
        |id| {
            let id = bowerbird_core::id::AdapterId::new(id);
            store.call_at_start(|connection| bowerbird_indexers::place_fixtures(connection, &id))
        },
    )?;
    if !adapters.is_empty() {
        tracing::info!(
            ?adapters,
            "Adapters placed: each is yours to edit and remove"
        );
    }
    let automations_placed = bowerbird_settings::config::place_once::<
        bowerbird_automations::Automation,
    >(&config_dir, bowerbird_automations::SHIPPED, |_| Ok(()))?;
    if !automations_placed.is_empty() {
        tracing::info!(
            ?automations_placed,
            "Automations placed: each is yours to edit and remove"
        );
    }
    // A crate with a Config kind claims it here and hands the receiver to whatever uses it.
    let mut config = bowerbird_settings::config::Config::new(
        config_dir,
        store.clone(),
        bus.clone(),
        secrets.clone(),
    );
    let profiles = Profiles::new(config.kind()?)
        .with_scoring(bowerbird_engine::scoring_of(scoring_settings.clone()));
    let libraries = config.kind_checked(
        bowerbird_library::validate_library(&own_folders),
        bowerbird_library::library_on_save,
    )?;
    automations::claim(&mut config, &store)?;
    let files = config.clone();
    let library_config = bowerbird_library::LibraryConfig::new(libraries.clone())
        .with_own_folders(own_folders)
        .with_naming(settings.section()?)
        .with_on_disk(move || {
            // A folder that cannot be read does not say that no Library was set up.
            (files.ids_on_disk::<bowerbird_core::Library>()).map_or(true, |ids| !ids.is_empty())
        });
    let setup_library = library_config.clone();
    let auth = Auth::new(
        auth_settings,
        server.get().public_url.as_deref(),
        store.clone(),
        bus.clone(),
        secrets.clone(),
        Arc::new(move |c| {
            bowerbird_library::onboarding::setup_unfinished(c, setup_library.media_paths())
        }),
    )?;
    bowerbird_auth::register(&mut registry, &auth)?;
    config.refuse_delete_in_use::<bowerbird_core::Profile>(|connection, id| {
        bowerbird_wants::want::profile_in_use(
            connection,
            &bowerbird_core::id::ProfileId::new(id.as_str()),
        )
    });
    let listed = profiles.clone();
    config.rename_with::<bowerbird_core::Profile>(move |connection, from, to| {
        let from = bowerbird_core::id::ProfileId::new(from.as_str());
        let to = bowerbird_core::id::ProfileId::new(to.as_str());
        // Still the Profiles from before the save.
        setup_profiles::rename(connection, &from, &to, listed.default_profile() == from)
    });
    let languages_of = bowerbird_engine::languages_of(engine_settings.clone());
    let schedule_settings = settings.section::<bowerbird_engine::ScheduleSettings>()?;
    let importer = bowerbird_compare::import::Importer::new(
        &http,
        &store,
        &bus,
        &profiles,
        &library_config,
        Arc::new(bowerbird_files::process::HeaderReader),
    );
    bowerbird_compare::import::register(&mut registry, &importer)?;
    registry.register(download_folders::DownloadFolderList {
        client: Arc::clone(&download_client),
        store: store.clone(),
    })?;
    let compare = settings.section::<bowerbird_compare::CompareSettings>()?;
    let compare_saved = compare.clone();
    let adapters = bowerbird_indexers::Adapters::new(
        config.kind_validated(bowerbird_indexers::validate_adapter(&scripts))?,
    );
    config.delete_with::<bowerbird_indexers::Adapter>(|connection, id, _| {
        bowerbird_indexers::delete_fixtures(
            connection,
            &bowerbird_core::id::AdapterId::new(id.as_str()),
        )
    });
    config.save_with::<bowerbird_indexers::Adapter>(|connection, id, item| {
        bowerbird_indexers::place_fixtures_with(
            connection,
            &bowerbird_core::id::AdapterId::new(id.as_str()),
            item,
        )
    });
    let indexers = config.kind_checked::<bowerbird_indexers::Tracker>(
        bowerbird_indexers::validate_indexer(adapters.clone()),
        bowerbird_indexers::needs_name,
    )?;
    // A site Prowlarr drops and lists again is not one a person added again (BEHAVIORS.md 3.2).
    config.delete_with::<bowerbird_indexers::Tracker>(|connection, id, by| {
        if by == bowerbird_engine::OWN {
            return Ok(());
        }
        bowerbird_engine::forget_feed(connection, &bowerbird_core::id::IndexerId::new(id.as_str()))
    });
    let trackers_on_disk = config.clone();
    let trackers_saved = indexers.clone();
    let built = Arc::new(bowerbird_indexers::Indexers::new(
        indexers,
        adapters,
        Arc::clone(&scripts),
        http.clone(),
        secrets.clone(),
        store.clone(),
        Arc::new(move || {
            let ids = trackers_on_disk.ids_on_disk::<bowerbird_indexers::Tracker>();
            (ids.inspect_err(|error| {
                tracing::warn!(%error, "tracker items unreadable");
            }))
            .ok()
        }),
    ));
    let tested = Arc::clone(&built);
    let feed_pages = schedule_settings.get().feed_max_pages;
    let saving = Arc::clone(&built);
    let gauged = Arc::clone(&built);
    let rules_of = Arc::clone(&built);
    let seeding_rules: Arc<SeedingRules> = Arc::new(move |id| {
        (rules_of.get(id)).map_or(bowerbird_core::SeedingRule::UNMANAGED, |tracker| {
            tracker.seeding_rule()
        })
    });
    let switches_of = Arc::clone(&built);
    let cross_seeding: Arc<CrossSeeding> = Arc::new(move |id| {
        let set = switches_of.get(id)?.cross_seeding;
        set.enabled.then_some(match set.takes {
            CrossSeedMatch::Strict => CrossSeedTo::Strict,
            CrossSeedMatch::Partial => CrossSeedTo::Partial,
        })
    });
    let shares_of = Arc::clone(&built);
    let hit_and_run_threshold: Arc<HitAndRunThreshold> = Arc::new(move |id| {
        let (at, tracker) = shares_of.hit_and_run_threshold(id)?;
        Some(MustFinish { at, tracker })
    });
    let indexers: Arc<Indexers> = Arc::new(move || built.indexers());
    let decide_of = bowerbird_engine::decide_of(
        store.clone(),
        engine_settings.clone(),
        storage_settings.clone(),
        matching.clone(),
        Arc::clone(&indexers),
        profiles.clone(),
    );
    bowerbird_profiles::register(
        &mut registry,
        &profiles,
        bowerbird_engine::chain_settings_of(
            engine_settings.clone(),
            storage_settings.clone(),
            matching.clone(),
        ),
        bowerbird_wants::want::title_of(store.clone()),
        decide_of.clone(),
    )?;
    bowerbird_compare::register(
        &mut registry,
        compare.clone(),
        &http,
        &secrets,
        &store,
        (
            &profiles,
            decide_of,
            bowerbird_engine::tracker_order_of(Arc::clone(&indexers)),
        ),
        (
            engine_settings.clone(),
            storage_settings.clone(),
            matching.clone(),
        ),
    )?;
    let statting = bowerbird_library::gauges::Statting::default();
    // Before the store area's operations: a repeated title_create changes a Profile through it.
    let engine = Engine::new(
        engine_settings,
        scoring_settings.clone(),
        matching.clone(),
        security,
        storage_settings,
        download_settings,
        schedule_settings,
        cleanup_settings,
        store.clone(),
        bus.clone(),
        plugins(
            Arc::clone(&metadata_source),
            Arc::clone(&indexers),
            profiles.clone(),
            (download_client, former_client),
            seeding_rules,
            cross_seeding,
            hit_and_run_threshold,
        ),
        library_config.clone(),
        statting.clone(),
        mode,
    );
    let compare = mode.is_shadow().then(|| {
        bowerbird_compare::Poller::new(
            compare,
            &http,
            &secrets,
            &store,
            &bus,
            importer.clone(),
            &engine,
            &profiles,
        )
    });
    bowerbird_indexers::register(
        &mut registry,
        &tested,
        &bus,
        feed_pages,
        engine.tracker_worked_of(),
    )?;
    let served = engine.served();
    bowerbird_metadata::register(
        &mut registry,
        &metadata_source,
        &store,
        &bus,
        &library_config,
        &caches,
        &served,
        mode,
        &engine.refresh_queue_of(),
    )?;
    bowerbird_wants::register(
        &mut registry,
        &store,
        &bus,
        &profiles,
        &libraries,
        &served,
        &bowerbird_engine::tracker_order_of(Arc::clone(&indexers)),
        &languages_of,
        &engine.ask_again_of(),
        &engine.match_at_of(),
        &engine.search_at_of(),
        &bowerbird_library::media_file::adopt_kept_of(library_config.clone()),
        &engine.pick_of(),
        &profile_remove_refused_of(config.clone()),
    )?;
    bowerbird_library::register(
        &mut registry,
        &store,
        &bus,
        &library_config,
        &profiles,
        engine.library_scan(),
        &statting,
        &media_path_remove_refused_of(config.clone(), library_config.clone()),
        &engine.facts_of(),
    )?;
    let jellyfin_sinks = config.kind::<bowerbird::events::JellyfinSink>()?;
    let plex_servers = config.kind::<bowerbird::events::PlexServer>()?;
    let list_items = config.kind_validated(bowerbird_lists::validate_list(profiles.clone()))?;
    bowerbird::onboarding::register(&mut registry, &store, &bus, &config, &metadata_source)?;
    bowerbird_settings::config::register(&mut registry, &config)?;
    bowerbird_engine::register(&mut registry, &engine, &store)?;
    // Every cache holds metadata answers.
    let titles = engine.clone();
    let cleared = std::sync::Arc::new(move || -> futures::future::BoxFuture<'static, _> {
        let titles = titles.clone();
        Box::pin(async move { titles.make_titles_due().await })
    });
    bowerbird_http::cache::register(&mut registry, &caches, cleared)?;
    let syncing = (jellyfin_sinks.clone(), plex_servers.clone());
    // After every kind is claimed: its saves look over them all.
    let prowlarr = bowerbird_indexers::prowlarr::Prowlarr::new(
        settings.section()?,
        http.clone(),
        secrets.clone(),
        config.clone(),
    );
    bowerbird_indexers::prowlarr::register(&mut registry, &prowlarr)?;
    let list_readers = bowerbird_lists::Readers::new(http.clone(), list_addresses);
    importer.bring_lists(&config, &secrets, &list_readers, &compare_saved);
    importer.name_trackers(Arc::clone(&indexers));
    let lists = bowerbird_lists::Lists::new(
        list_items,
        list_readers,
        bowerbird_lists::Handles {
            store: store.clone(),
            bus: bus.clone(),
            secrets: secrets.clone(),
            profiles: profiles.clone(),
            unplaceable_of: served.unplaceable_of.clone(),
            adopt_kept_of: bowerbird_library::media_file::adopt_kept_of(library_config.clone()),
            pick_of: engine.pick_of(),
        },
    );
    bowerbird_lists::register(&mut registry, &lists)?;
    let through_prowlarr = trackers_saved.clone();
    let follows = schedule_work::follows(
        server.clone(),
        jellyfin_sinks.clone(),
        plex_servers.clone(),
        prowlarr.clone(),
        move || (through_prowlarr.borrow().values()).any(|tracker| tracker.prowlarr.is_some()),
        lists.clone(),
    );
    let outlets = Outlets::new(
        jellyfin_sinks,
        plex_servers,
        store.clone(),
        bus.clone(),
        http.clone(),
        secrets.clone(),
    );
    let trackers_on = Arc::clone(&indexers);
    let schedules = Schedules::new(
        store.clone(),
        bus.clone(),
        schedule_work::works(
            engine.clone(),
            retention,
            outlets.clone(),
            store.clone(),
            lets_encrypt.work(),
            prowlarr.clone(),
            lists.clone(),
        ),
        Arc::new(move || {
            (trackers_on().into_iter())
                .map(|(id, tracker)| (id, tracker.has_feed()))
                .collect()
        }),
        follows,
    );
    // `app` also runs in plain tests, outside any runtime.
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        let (jellyfin, plex) = syncing;
        let syncs = |sink: &bowerbird::events::JellyfinSink| sink.sync_watch_data;
        runtime.spawn(schedule_work::watch_sync_switched(
            jellyfin,
            syncs,
            schedules.clone(),
        ));
        let syncs = |server: &bowerbird::events::PlexServer| server.sync_watch_data;
        runtime.spawn(schedule_work::watch_sync_switched(
            plex,
            syncs,
            schedules.clone(),
        ));
        let (mut saved, schedules) = (trackers_saved, schedules.clone());
        runtime.spawn(async move {
            while saved.changed().await.is_ok() {
                schedules.wake();
            }
        });
    }
    bowerbird_engine::schedules::register(&mut registry, &schedules)?;
    bowerbird::events::register(&mut registry, &store, &outlets)?;
    system::register(
        &mut registry,
        mode,
        started_at,
        &store,
        &library_config,
        &indexers,
        &config,
        routing,
        install,
        &folders.state,
        lets_encrypt.clone(),
    )?;
    // Only the pages read it.
    settings.section::<appearance::AppearanceSettings>()?;
    let webhook_settings = settings.section::<webhooks::WebhookSettings>()?;
    // Last: it rejects any section no crate claimed above.
    let saved = Arc::new(bowerbird_settings::SavedSettings::new(settings.finish()?));
    config.refuse_unknown_keys()?;
    automations::register(&mut registry, &store)?;
    webhooks::make_key(&secrets)?;
    webhooks::register(&mut registry, &secrets)?;
    let webhooks = webhooks::Webhooks::new(secrets.clone(), webhook_settings)?;
    bowerbird_settings::register(&mut registry, &saved)?;
    let mut own_secrets = vec![(bowerbird_auth::session_key(), bowerbird_auth::SESSION_USE)];
    own_secrets.extend(lets_encrypt::own_secrets());
    own_secrets.push(webhooks::own_secret());
    bowerbird_settings::config::register_save(
        &mut registry,
        &config,
        &saved,
        own_secrets,
        vec![
            save_path_overlap::joint_check(library_config.clone()),
            adapter_save::joint_check(Arc::clone(&saving)),
            tuning_save::joint_check(engine.clone(), Arc::clone(&saving)),
            password_sign_in::joint_check(),
            naming_save::joint_check(),
            schedule_work::prowlarr_saved(prowlarr, schedules.clone()),
            schedule_work::list_saved(lists, store.clone(), schedules.clone()),
            client_test::joint_check(http.clone(), secrets.clone()),
            client_switch::joint_check(engine.clone(), http.clone(), secrets.clone()),
        ],
    )?;
    let config_pointers = config.config_schema_pointers();
    let save_path_overlap = save_path_overlap::SavePathOverlap {
        library: library_config,
        store: store.clone(),
        bus: bus.clone(),
    };
    let password_sign_in = password_sign_in::PasswordSignIn {
        auth: auth.clone(),
        store: store.clone(),
        bus: bus.clone(),
    };
    let settings_needed = settings_needed::SettingsNeeded {
        saved: Arc::clone(&saved),
        store: store.clone(),
        bus: bus.clone(),
    };
    let secrets_left_out = secrets_left_out::SecretsLeftOut {
        saved: Arc::clone(&saved),
        store: store.clone(),
        bus,
    };
    Ok(App {
        registry,
        auth,
        outlets,
        indexers: gauged,
        engine,
        schedules,
        store,
        saved,
        importer,
        compare,
        config_pointers,
        feedback,
        secrets_left_out,
        save_path_overlap,
        password_sign_in,
        settings_needed,
        lets_encrypt,
        webhooks,
    })
}

/// [`bowerbird_settings::config::Config::delete_refused`] for Profiles, as `profile_list` asks it.
fn profile_remove_refused_of(
    config: bowerbird_settings::config::Config,
) -> bowerbird_core::RemoveRefusedOf<bowerbird_core::id::ProfileId> {
    Arc::new(move |ids| {
        let config = config.clone();
        Box::pin(async move {
            let refused = config.delete_refused::<bowerbird_core::Profile>(ids).await;
            refused.map_err(bowerbird_core::OperationError::from)
        })
    })
}

/// [`bowerbird_settings::config::Config::replace_refused`] on the Library without each Media path, as
/// `media_path_list` asks it.
fn media_path_remove_refused_of(
    config: bowerbird_settings::config::Config,
    library_config: bowerbird_library::LibraryConfig,
) -> bowerbird_core::RemoveRefusedOf<bowerbird_core::id::MediaPathId> {
    Arc::new(move |ids| {
        let (config, library) = (config.clone(), library_config.library());
        Box::pin(async move {
            let mut refused = std::collections::BTreeMap::new();
            let Some(library) = library else {
                return Ok(refused);
            };
            let library_id = bowerbird_core::id::LibraryId::new(bowerbird_core::Library::ID);
            for id in ids {
                let mut without = library.clone();
                without.media_paths.retain(|media_path| media_path.id != id);
                let messages = config.replace_refused(library_id.clone(), &without).await?;
                if !messages.is_empty() {
                    refused.insert(id, messages);
                }
            }
            Ok(refused)
        })
    })
}

/// Every Metadata source, behind the one `metadata` and `tvdb.api_key` pick at each call.
/// TMDB's, TheTVDB's and the relay's sections are claimed, chosen or not. Every source but
/// TMDB raises a `metadata_unavailable` Warning through `Watched` while it refuses or is
/// down, and `Routing::follow` closes it once no call goes there.
#[allow(clippy::too_many_arguments, reason = "what `app` built, passed once")]
fn metadata_source(
    settings: &mut Settings,
    http: &HttpClient,
    caches: &bowerbird_http::cache::Caches,
    store: &Store,
    bus: &EventBus,
    secrets: &Secrets,
    sources: SourceConstants,
    install: bowerbird_http::InstallId,
) -> anyhow::Result<(
    Arc<dyn MetadataSource>,
    Arc<bowerbird_metadata::Relay>,
    bowerbird_metadata::Routing,
)> {
    use bowerbird_metadata::{Relay, Routing, Sources, Through, Watched};
    let SourceConstants {
        tmdb_url,
        tvdb_url,
        relay_clock,
        project_relay,
        acme: _,
        lists: _,
    } = sources;
    let tmdb = Arc::new(bowerbird_metadata::tmdb::Tmdb::new(
        settings.section()?,
        tmdb_url.as_deref().unwrap_or(bowerbird_metadata::tmdb::API),
        http.clone(),
        caches,
        secrets.clone(),
    )?);
    let tvdb_settings: Live<bowerbird_metadata::tvdb::TvdbSettings> = settings.section()?;
    let metadata_settings: Live<bowerbird_metadata::MetadataSettings> = settings.section()?;
    let routing = Routing::new(metadata_settings.clone());
    // `app` also runs in plain tests, outside any runtime.
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(routing.clone().follow(store.clone(), bus.clone()));
    }
    let watched = |name, source: Arc<dyn MetadataSource>| -> Arc<dyn MetadataSource> {
        let routing = routing.clone();
        Arc::new(Watched::new(
            name,
            source,
            routing,
            store.clone(),
            bus.clone(),
        ))
    };
    let tvdb = Arc::new(bowerbird_metadata::tvdb::Tvdb::new(
        tvdb_settings,
        tvdb_url.as_deref().unwrap_or(bowerbird_metadata::tvdb::API),
        http.clone(),
        caches,
        secrets.clone(),
    )?);
    // One File cache for every address: its entries are keyed by the whole URL.
    let relay_cache = caches.file_cache(
        MetadataSourceName::Relay.as_str(),
        std::time::Duration::from_secs(24 * 3600),
    )?;
    let relay_http = http.clone();
    let relay_clock = relay_clock.unwrap_or_else(|| Arc::new(bowerbird_core::date::now_seconds));
    let connect = move |address: &str| {
        let address = match &project_relay {
            Some(stand_in) if address == bowerbird_metadata::PROJECT_RELAY => stand_in,
            _ => address,
        };
        let address = Arc::new(bowerbird_http::RelayAddress::new(
            address,
            &relay_http,
            relay_clock.clone(),
            install.clone(),
        )?);
        Ok(Through {
            format: Arc::new(bowerbird_metadata::RelayFormat::new(
                bowerbird_http::MetadataClient::relayed(relay_cache.clone(), address.clone()),
            )),
            about: bowerbird_http::MetadataClient::relayed(relay_cache.clone(), address.clone()),
            address,
        })
    };
    let relay = Arc::new(Relay::new(
        metadata_settings,
        connect,
        tmdb.clone(),
        tvdb.clone(),
    ));
    let source = Arc::new(Sources {
        tmdb,
        tvdb: watched(MetadataSourceName::Tvdb, tvdb),
        relay: watched(
            MetadataSourceName::Relay,
            Arc::clone(&relay) as Arc<dyn MetadataSource>,
        ),
        routing: routing.clone(),
    });
    Ok((source, relay, routing))
}

/// The Metadata sources' constants, which a test points at recorded answers. TMDB's URL
/// is an override rather than a settings field: its settings arrive as a `Live` section
/// read from the file, where a test cannot set a skipped field.
#[derive(Default)]
struct SourceConstants {
    /// In place of [`bowerbird_metadata::tmdb::API`].
    tmdb_url: Option<String>,
    /// In place of [`bowerbird_metadata::tvdb::API`].
    tvdb_url: Option<String>,
    /// In place of the wall clock, for when a relay's config document is due.
    relay_clock: Option<bowerbird_http::Clock>,
    /// In place of [`bowerbird_metadata::PROJECT_RELAY`]: no test reaches the real relay.
    project_relay: Option<String>,
    /// In place of Let's Encrypt: no test reaches it.
    acme: Option<lets_encrypt::Acme>,
    /// In place of Plex's and Trakt's own: no test reaches them.
    lists: Option<bowerbird_lists::Addresses>,
}

/// The one place plugins are chosen.
fn plugins(
    metadata_source: Arc<dyn MetadataSource>,
    indexers: Arc<Indexers>,
    profiles: Profiles,
    (download_client, former_client): (Arc<DownloadClientNow>, Arc<FormerClient>),
    seeding_rules: Arc<SeedingRules>,
    cross_seeding: Arc<CrossSeeding>,
    hit_and_run_threshold: Arc<HitAndRunThreshold>,
) -> Plugins {
    Plugins {
        metadata_source,
        indexers,
        profiles,
        download_client,
        former_client,
        processor: Some(Arc::new(bowerbird_files::process::Unpack)),
        container_reader: Arc::new(bowerbird_files::process::HeaderReader),
        placer: Arc::new(bowerbird_files::placer::FilePlacer),
        seeding_rules,
        cross_seeding,
        hit_and_run_threshold,
    }
}

/// Claims the start's own section; `settings` keeps the rest for `app`.
pub(crate) struct Loaded {
    server: Live<ServerSettings>,
    pub(crate) settings: Settings,
}

impl Loaded {
    pub(crate) fn new(mut settings: Settings) -> anyhow::Result<Self> {
        Ok(Self {
            server: settings.section()?,
            settings,
        })
    }
}

async fn run() -> anyhow::Result<Exit> {
    let started_at = bowerbird_core::date::now_seconds();
    // Help and version exit here, before any folder is touched.
    let Arguments {
        folders,
        log_level,
        secret,
    } = arguments::from_command_line();
    if let Some(secret) = secret {
        tokio::task::spawn_blocking(move || secret_command::run(&folders, secret)).await??;
        return Ok(Exit::Done);
    }
    let not_written = folders.check_writable()?;
    // Before any file in the state folder is read or written; held until the process ends.
    let _state_lock = state_lock::StateLock::take(&folders.state)?;
    // Before any Secret is in memory.
    bowerbird_secrets::forbid_core_dumps().context("turning core dumps off")?;
    let older = folders.clone();
    let rewritten = tokio::task::spawn_blocking(move || {
        setup_mode::run(&older)?;
        older_state::rewrite(&older)
    })
    .await??;
    let opening = folders.clone();
    let secrets =
        tokio::task::spawn_blocking(move || Secrets::open(&opening.key, &opening.secrets))
            .await??;
    let state = folders.state.clone();
    let reading = secrets.clone();
    let Loaded { server, settings } = tokio::task::spawn_blocking(move || {
        let mut settings = Settings::load(&state)?.with_secrets(reading);
        if let Some(level) = log_level {
            let flag = format!("--{LOG_LEVEL}");
            settings.set_by_flag(&flag, "server.log_level", level);
        }
        Loaded::new(settings)
    })
    .await??;
    let observability =
        Observability::init(server.clone(), bowerbird_core::build::commit(), started_at)?;
    secrets.log_opened();
    for why in not_written {
        tracing::warn!("{why}");
    }
    rewritten.log();
    let with = secrets.clone();
    // After logging is up: the Config load warns of each item it leaves out.
    let App {
        registry,
        auth,
        outlets,
        indexers,
        engine,
        schedules,
        store,
        saved,
        importer,
        compare,
        config_pointers,
        feedback,
        secrets_left_out,
        save_path_overlap,
        password_sign_in,
        settings_needed,
        lets_encrypt,
        webhooks,
    } = tokio::task::spawn_blocking({
        let server = server.clone();
        move || {
            app(
                settings,
                &folders,
                with,
                SourceConstants::default(),
                &server,
                started_at,
            )
        }
    })
    .await??;
    warn_left_out(saved.running());
    secrets_left_out.start().await;
    save_path_overlap.start();
    password_sign_in.start().await;
    settings_needed.start().await;
    // Before Shadow's poller, which leaves it alone.
    if let Err(error) = importer.resume().await {
        tracing::error!(%error, "the import a restart stopped cannot go on");
    }
    if let Some(poller) = compare {
        poller.start();
    }
    serve::serve(
        Arc::new(registry),
        &config_pointers,
        feedback,
        auth,
        store,
        &outlets,
        indexers,
        &serve::Workers {
            engine,
            schedules,
            lets_encrypt,
            webhooks,
        },
        server.get().listen,
        &saved,
        &observability,
    )
    .await
}

/// The app over fresh folders in a temporary directory, at default settings.
#[cfg(test)]
pub(crate) fn test_app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let app = app_in(dir.path());
    (dir, app)
}

/// The app over the folders under `dir`, opened as a start would, with the start's own
/// sections claimed too.
#[cfg(test)]
pub(crate) fn app_in(dir: &std::path::Path) -> App {
    app_with_sources(dir, SourceConstants::default())
}

/// [`app_in`] with the Metadata sources at `sources`, such as recorded answers.
#[cfg(test)]
pub(crate) fn app_with_sources(dir: &std::path::Path, sources: SourceConstants) -> App {
    try_app_in(dir, sources).expect("app builds")
}

/// [`app_in`] with every Metadata source on a closed port: nothing may reach a real one.
#[cfg(test)]
pub(crate) fn app_offline(dir: &std::path::Path) -> App {
    let closed = "http://127.0.0.1:9".to_owned();
    let sources = SourceConstants {
        tmdb_url: Some(closed.clone()),
        tvdb_url: Some(closed),
        ..Default::default()
    };
    app_with_sources(dir, sources)
}

/// [`app_with_sources`], or why the start refused.
#[cfg(test)]
pub(crate) fn try_app_in(
    dir: &std::path::Path,
    mut sources: SourceConstants,
) -> anyhow::Result<App> {
    // The discard port: nothing listens, so a call is refused at once.
    (sources.project_relay).get_or_insert_with(|| "http://127.0.0.1:9".to_owned());
    (sources.lists).get_or_insert_with(|| {
        let closed = || "http://127.0.0.1:9".to_owned();
        bowerbird_lists::Addresses {
            plex: closed(),
            plex_account: closed(),
            trakt: closed(),
        }
    });
    if sources.acme.is_none() {
        sources.acme = Some(lets_encrypt::Acme::at(
            "http://127.0.0.1:9/directory",
            bowerbird_http::RequestTimeout::default(),
        )?);
    }
    logs::install();
    let folders = Folders::under(dir);
    let secrets = Secrets::open(&folders.key, &folders.secrets)?;
    let loaded = Loaded::new(Settings::load(&folders.state)?.with_secrets(secrets.clone()))?;
    let app = app(
        loaded.settings,
        &folders,
        secrets,
        sources,
        &loaded.server,
        bowerbird_core::date::now_seconds(),
    )?;
    warn_left_out(app.saved.running());
    Ok(app)
}

/// The run a `schedule_run` answer started, once it ends.
#[cfg(test)]
pub(crate) async fn ended(app: &App, started: &serde_json::Value) -> serde_json::Value {
    let id: bowerbird_core::id::ScheduleRunId =
        serde_json::from_value(started["id"].clone()).expect("a run's id");
    let run = app.schedules.ended(&id).await.expect("the run ends");
    // A test runs no Task worker: the Tasks the run queued run here.
    app.engine.run_tasks().await;
    serde_json::to_value(run).expect("a run serializes")
}

/// Each Secret the environment tried to set, by key alone: it may hold a value.
fn warn_left_out(settings: &bowerbird_settings::Effective) {
    for (key, origin) in &settings.secrets_in_environment {
        tracing::warn!(key, %origin, "the environment sets no secret; left out");
    }
}

/// How the process ends: `serve` restarts to apply saved settings.
enum Exit {
    Done,
    Restart,
}

fn main() -> anyhow::Result<()> {
    bowerbird_core::build::stamp(
        option_env!("BOWERBIRD_VERSION"),
        option_env!("BOWERBIRD_COMMIT"),
    );
    let runtime = tokio::runtime::Runtime::new()?;
    let exit = runtime.block_on(run());
    // A blocking task (a scan's walk) gets a moment, not a hang.
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    match exit? {
        Exit::Done => Ok(()),
        Exit::Restart => restart(),
    }
}

/// Runs this binary again in this process, with the same arguments and environment, so it
/// reads every setting afresh. The PID stays: a container or a systemd unit sees no exit.
fn restart() -> anyhow::Result<()> {
    use std::os::unix::process::CommandExt as _;
    // `current_exe` reads "<path> (deleted)" once the binary is replaced on disk; the
    // link itself still runs it.
    #[cfg(target_os = "linux")]
    let binary = std::path::PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let binary = std::env::current_exe()?;
    let error = std::process::Command::new(&binary)
        .args(std::env::args_os().skip(1))
        .exec();
    Err(anyhow::anyhow!("restarting {}: {error}", binary.display()))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn the_compare_poller_runs_only_in_shadow() {
        let polled = |mode: &str| {
            let dir = tempfile::tempdir().expect("a temporary directory");
            let state = Folders::under(dir.path()).state;
            std::fs::create_dir_all(&state).expect("state folder");
            let compare = "compare:\n  sonarr:\n    url: http://127.0.0.1:1\n    \
                           api_key: compare.sonarr.api_key\n";
            let settings = format!("server:\n  mode: {mode}\n{compare}");
            std::fs::write(state.join("settings.yaml"), settings).expect("settings.yaml");
            app_in(dir.path()).compare.is_some()
        };
        assert_eq!((polled("active"), polled("shadow")), (false, true));
    }

    /// The wants crate can't depend on the area crates, so its test copy is checked here.
    #[test]
    fn test_store_creates_what_the_binary_creates() {
        let tables = |areas: &[Tables]| -> Vec<(&str, &str)> {
            areas.iter().map(|t| (t.area, t.sql)).collect()
        };
        assert_eq!(tables(bowerbird_wants::testing::AREAS), tables(AREAS));
    }

    /// Others' numbers: the metadata sources', and a site's as its Adapter gives
    /// them in a Listing.
    const EXTERNAL: [&str; 4] = [
        ".tmdb_id",
        ".tvdb_id",
        ".Listing.site_id",
        ".ListingIds.imdb_id",
    ];

    /// Id fields that can be an integer anywhere in `schema`.
    fn integer_ids(schema: &Value, defs: &Value, path: &str, found: &mut Vec<String>) {
        match schema {
            Value::Object(object) => {
                if let Some(Value::Object(properties)) = object.get("properties") {
                    for (name, property) in properties {
                        let is_id = name == "id" || name.ends_with("_id") || name.ends_with("_ids");
                        let field = format!("{path}.{name}");
                        let external = EXTERNAL.iter().any(|suffix| field.ends_with(suffix));
                        if is_id && !external && has_integer(property, defs) {
                            found.push(field);
                        }
                    }
                }
                for (key, value) in object {
                    integer_ids(value, defs, &format!("{path}.{key}"), found);
                }
            }
            Value::Array(items) => {
                for item in items {
                    integer_ids(item, defs, path, found);
                }
            }
            _ => {}
        }
    }

    fn has_integer(schema: &Value, defs: &Value) -> bool {
        let Value::Object(object) = schema else {
            return false;
        };
        if let Some(Value::String(reference)) = object.get("$ref") {
            let name = reference.rsplit('/').next().unwrap_or_default();
            return defs.get(name).is_some_and(|def| has_integer(def, defs));
        }
        let typed = match object.get("type") {
            Some(Value::String(kind)) => kind == "integer",
            Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "integer"),
            _ => false,
        };
        let nested =
            ["items", "anyOf", "oneOf", "allOf"]
                .iter()
                .any(|key| match object.get(*key) {
                    Some(Value::Array(all)) => all.iter().any(|one| has_integer(one, defs)),
                    Some(one) => has_integer(one, defs),
                    None => false,
                });
        typed || nested
    }

    #[test]
    fn no_operation_carries_an_integer_id() {
        let (_dir, app) = test_app();
        let registry = app.registry;
        let mut found = Vec::new();
        for spec in registry.iter() {
            let sides = [
                ("input", &spec.input_schema),
                ("output", &spec.output_schema),
            ];
            for (side, schema) in sides {
                let schema = Value::Object((**schema).clone());
                let defs = schema.get("$defs").cloned().unwrap_or(Value::Null);
                integer_ids(&schema, &defs, &format!("{}.{side}", spec.name), &mut found);
            }
        }
        assert!(found.is_empty(), "integer ids: {found:#?}");
    }
}
