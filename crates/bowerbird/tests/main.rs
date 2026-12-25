//! One program for this crate's tests: each file is a module, so the crate links once.

mod common;
#[path = "../../bowerbird-engine/tests/common/mod.rs"]
mod engine_common;
mod engine_jellyfin;
mod engine_watched;
mod event_list;
mod jellyfin_sink;
mod kept_state;
mod metrics;
mod one_instance;
mod plex;
mod restart;
mod sessions;
mod sink_rig;
mod source_rules;
mod start;
mod version;
