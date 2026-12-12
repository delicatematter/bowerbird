//! Answers recorded from Skyhook and Radarr's metadata service, built into the Stubs so the
//! playground image serves them too. Named by the call, as each `tests/fixtures/recorded/README.md` says.

use axum::http::header;
use axum::response::{IntoResponse, Response};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Skyhook,
    Radarr,
}

macro_rules! recorded {
    ($dir:literal: $($name:literal),+ $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../", $dir, "/tests/fixtures/recorded/", $name)))),+]
    };
}

const SKYHOOK: &[(&str, &[u8])] = recorded!("bowerbird-skyhook":
    "search_attack_on_titan.json",
    "search_friends.json",
    "search_fringe.json",
    "search_futurama.json",
    "search_imdb_tt0108778.json",
    "search_looney_tunes.json",
    "search_severance.json",
    "search_the_daily_show.json",
    "search_tmdb_1668.json",
    "show_267440.json",
    "show_371980.json",
    "show_71256.json",
    "show_72514.json",
    "show_73871.json",
    "show_79168.json",
    "show_82066.json",
);

const RADARR: &[(&str, &[u8])] = recorded!("bowerbird-radarr-metadata":
    "movie_194.json",
    "movie_420818.json",
    "movie_438631.json",
    "movie_8587.json",
    "movie_imdb_tt1160419.json",
    "search_amelie.json",
    "search_dune_2021.json",
    "search_the_lion_king.json",
);

/// The recorded answer named `name`, as JSON.
pub fn get(service: Service, name: &str) -> Option<Response> {
    let table = match service {
        Service::Skyhook => SKYHOOK,
        Service::Radarr => RADARR,
    };
    let (_, body) = table.iter().find(|(recorded, _)| *recorded == name)?;
    Some(([(header::CONTENT_TYPE, "application/json")], *body).into_response())
}
