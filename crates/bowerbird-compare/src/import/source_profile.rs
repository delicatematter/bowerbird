//! A Radarr or Sonarr quality profile, and the Profile its items take: the one a person
//! confirmed at an Import, else the one its name says.

use std::collections::BTreeMap;

use bowerbird_core::id::ProfileId;
use bowerbird_core::store::StoreError;
use bowerbird_profiles::Profiles;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::import::import_source::ImportSource;

/// A source's quality profiles by name, each with the Profile a person confirmed for it.
pub(crate) type Confirmed = BTreeMap<String, ProfileId>;

/// `/api/v3/qualityprofile`, only the fields read.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SourceProfile {
    pub id: u64,
    pub name: String,
}

/// A source profile and the profile its items take, as `import_check` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProfileMapped {
    /// The source profile's name.
    pub name: String,
    /// Its films or shows.
    pub titles: u32,
    pub profile_id: ProfileId,
}

impl SourceProfile {
    /// The Profile confirmed for it, else its name's, else `default`: one renamed away or
    /// removed here is passed over.
    pub(crate) fn mapped(
        &self,
        confirmed: &Confirmed,
        default: &ProfileId,
        profiles: &Profiles,
    ) -> ProfileId {
        let named = named(&self.name).into_iter().map(ProfileId::new);
        (confirmed.get(&self.name).cloned().into_iter())
            .chain(named)
            .find(|id| profiles.get(id).is_ok())
            .unwrap_or_else(|| default.clone())
    }
}

/// The shipped Profile a source profile's name says; the second id is an older install's.
fn named(name: &str) -> [&'static str; 2] {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let spaced = words.join(" ");
    let says = |any: &[&str]| any.iter().any(|one| spaced.contains(one));
    let four_k = says(&["2160", "4k", "uhd", "ultra hd", "ultrahd"]);
    // A word of its own: a name may say Discovery.
    let word = |any: &[&str]| words.iter().any(|word| any.contains(word));
    let remux = says(&["remux"]);
    let disc = remux || says(&["bluray", "blu ray"]) || word(&["disc", "discs"]);
    let lower = says(&["1080", "720", "576", "540", "480"]) || word(&["fhd", "hd", "sd"]);
    match (four_k, disc) {
        (true, true) => ["2160p-lossless", "4k-web"],
        (true, false) => ["2160p-compressed", "4k-web"],
        (false, true) if says(&["1080"]) => ["1080p-lossless", "1080p-web"],
        // No resolution in the name: a remux takes the larger 2160p, another disc the smaller.
        (false, true) if !lower && remux => ["2160p-lossless", "4k-web"],
        (false, true) if !lower => ["2160p-compressed", "4k-web"],
        (false, _) => ["1080p-compressed", "1080p-web"],
    }
}

/// Keeps what a person confirmed, for the Imports Shadow runs by itself.
pub(crate) fn keep(
    connection: &Connection,
    source: ImportSource,
    confirmed: &Confirmed,
) -> Result<(), StoreError> {
    for (name, profile_id) in confirmed {
        connection.execute(
            "INSERT INTO import_profile (source, name, profile_id) VALUES (?1, ?2, ?3)
             ON CONFLICT (source, name) DO UPDATE SET profile_id = excluded.profile_id",
            (source.as_str(), name, profile_id.as_str()),
        )?;
    }
    Ok(())
}

pub(crate) fn kept(connection: &Connection, source: ImportSource) -> Result<Confirmed, StoreError> {
    let mut statement =
        connection.prepare("SELECT name, profile_id FROM import_profile WHERE source = ?1")?;
    let rows = statement.query_map([source.as_str()], |row| {
        Ok((row.get(0)?, ProfileId::new(row.get::<_, String>(1)?)))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Follows a Profile renamed here.
pub fn rename_profile(
    connection: &Connection,
    from: &ProfileId,
    to: &ProfileId,
) -> Result<(), StoreError> {
    connection.execute(
        "UPDATE import_profile SET profile_id = ?2 WHERE profile_id = ?1",
        [from.as_str(), to.as_str()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapped(name: &str, confirmed: &[(&str, &str)], profiles: &Profiles) -> String {
        let profile = SourceProfile {
            id: 1,
            name: name.to_owned(),
        };
        let confirmed = confirmed
            .iter()
            .map(|(name, id)| ((*name).to_owned(), ProfileId::new(*id)))
            .collect();
        let default = ProfileId::new("any");
        let id = profile.mapped(&confirmed, &default, profiles);
        id.as_str().to_owned()
    }

    #[test]
    fn a_quality_profiles_name_says_its_profile() {
        let shipped = Profiles::shipped();
        for (name, profile) in [
            ("Ultra-HD", "2160p-compressed"),
            ("4K", "2160p-compressed"),
            ("UHD WEB", "2160p-compressed"),
            ("WEB-2160p", "2160p-compressed"),
            ("HD - 1080p/4K", "2160p-compressed"),
            ("UHD Bluray", "2160p-lossless"),
            ("Remux 2160p", "2160p-lossless"),
            ("4K disc", "2160p-lossless"),
            ("Remux-1080p", "1080p-lossless"),
            ("1080p Blu-ray", "1080p-lossless"),
            ("HD-1080p", "1080p-compressed"),
            ("HD - 720p/1080p", "1080p-compressed"),
            ("1080p Discovery", "1080p-compressed"),
            ("SD", "1080p-compressed"),
            ("Any", "1080p-compressed"),
            ("Bluray-720p", "1080p-compressed"),
            ("Remux 720p", "1080p-compressed"),
            ("HD Bluray", "1080p-compressed"),
            ("Remux", "2160p-lossless"),
            ("Remux + Bluray", "2160p-lossless"),
            ("Bluray", "2160p-compressed"),
            ("Blu-ray", "2160p-compressed"),
            ("Full disc", "2160p-compressed"),
        ] {
            assert_eq!(mapped(name, &[], &shipped), profile, "{name}");
        }
    }

    #[test]
    fn a_confirmed_profile_wins_over_the_name_while_it_exists() {
        let shipped = Profiles::shipped();
        let to = |id| mapped("Ultra-HD", &[("Ultra-HD", id)], &shipped);
        assert_eq!(to("1080p-lossless"), "1080p-lossless");
        assert_eq!(to("removed"), "2160p-compressed", "the name's again");
        let other = mapped("4K", &[("Ultra-HD", "any")], &shipped);
        assert_eq!(other, "2160p-compressed", "each name its own");
    }

    #[test]
    fn a_name_whose_profile_is_not_here_takes_the_default() {
        let mut saved = bowerbird_profiles::shipped_profiles();
        saved.remove(&ProfileId::new("2160p-compressed"));
        let (_, config) = tokio::sync::watch::channel(std::sync::Arc::new(saved));
        assert_eq!(mapped("4K", &[], &Profiles::new(config)), "any");
    }

    #[test]
    fn an_older_installs_profiles_are_mapped_to() {
        let older = Profiles::older();
        assert_eq!(mapped("Remux 2160p", &[], &older), "4k-web");
        assert_eq!(mapped("HD-1080p", &[], &older), "1080p-web");
    }
}
