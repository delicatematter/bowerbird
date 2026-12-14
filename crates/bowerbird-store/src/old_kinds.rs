//! A Title of the removed Kind `daily_show` or `anime` becomes `show` with the Tag: stored
//! rows at open, logged Events as they are read.
//! Why: [store.md](../../../docs/architecture/store.md).

use bowerbird_core::Event;
use rusqlite::Connection;
use serde_json::Value;

use crate::store::StoreError;

/// Rows rewritten by one open; all zero on a store already rewritten.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Rewritten {
    pub daily: usize,
    pub anime: usize,
    /// `match_attempt` rows with a candidate of an old Kind.
    pub match_attempts: usize,
}

impl Rewritten {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

pub(crate) fn rewrite(connection: &Connection) -> Result<Rewritten, StoreError> {
    // `added` even over `removed`: the Kind said it, and a person's Tag outlasts a refresh,
    // whose Classifier no longer gives `daily` or `anime` from the Kind.
    let title = |kind: &str, tag: &str| {
        connection.execute(
            "UPDATE title SET body = json_set(body, '$.kind', 'show', ?2, 'added')
             WHERE json_extract(body, '$.kind') = ?1",
            [kind, &format!("$.tags.{tag}")],
        )
    };
    let daily = title("daily_show", "daily")?;
    let anime = title("anime", "anime")?;
    // The engine's table; a store opened without the engine's area has none.
    let has_attempts: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'match_attempt')",
        [],
        |row| row.get(0),
    )?;
    let match_attempts = if has_attempts {
        // `json()` twice: a CASE and a subquery each drop the JSON subtype, which would
        // store the candidates as one string.
        connection.execute(
            "UPDATE match_attempt SET body = json_set(body, '$.candidates', json((
                 SELECT json_group_array(json(CASE
                     WHEN json_extract(value, '$.kind') IN ('daily_show', 'anime')
                     THEN json_set(value, '$.kind', 'show') ELSE value END))
                 FROM json_each(match_attempt.body, '$.candidates'))))
             WHERE EXISTS (SELECT 1 FROM json_each(match_attempt.body, '$.candidates')
                 WHERE json_extract(value, '$.kind') IN ('daily_show', 'anime'))",
            [],
        )?
    } else {
        0
    };
    Ok(Rewritten {
        daily,
        anime,
        match_attempts,
    })
}

/// A logged Event as written. The log is never rewritten, so a Title in it of a removed Kind
/// is read here as `show` with the Tag.
pub(crate) fn event(payload: &str) -> serde_json::Result<Event> {
    // Payloads are written compact, so the plain spelling finds them.
    let removed = [r#""kind":"daily_show""#, r#""kind":"anime""#];
    if !removed.iter().any(|kind| payload.contains(kind)) {
        return serde_json::from_str(payload);
    }
    let mut value: Value = serde_json::from_str(payload)?;
    for at in ["/title", "/want/title", "/warning/title"] {
        if let Some(title) = value.pointer_mut(at).and_then(Value::as_object_mut) {
            let tag = match title.get("kind").and_then(Value::as_str) {
                Some("daily_show") => "daily",
                Some("anime") => "anime",
                _ => continue,
            };
            title.insert("kind".into(), "show".into());
            if let Some(tags) = title
                .entry("tags")
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
                && !tags.iter().any(|said| said == tag)
            {
                tags.push(tag.into());
                tags.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            }
        }
    }
    serde_json::from_value(value)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bowerbird_core::id::TitleId;
    use bowerbird_core::{ExternalIds, Kind, Numbering, Tag, TagOrigin};
    use tempfile::TempDir;

    use super::*;
    use crate::record;
    use crate::testing::OTHERS;
    use crate::want::{self, TitleRecord};
    use crate::{Store, Tables};

    /// A body as an older build wrote it (the kept-state fixture's shape).
    fn old_title(id: &str, kind: &str, name: &str, tags: &str) -> String {
        format!(
            r#"{{"id":"{id}","kind":"{kind}","name":"{name}","year":null,"ids":{{"tmdb_id":null,"imdb_id":null,"tvdb_id":null}},"poster":null,"aliases":[],"show_type":null,"profile_id":null,"never_upgrade":false,"picked_media_path_id":null,"follow":false,"removed_at":null,"needs_pick":false,"metadata_at":null,"tags":{tags}}}"#
        )
    }

    fn bodies(connection: &Connection, table: &str) -> BTreeMap<String, String> {
        let key = if table == "title" { "id" } else { "title_id" };
        let mut statement = connection
            .prepare(&format!("SELECT {key}, body FROM {table}"))
            .unwrap();
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn opened(dir: &TempDir, areas: &'static [Tables]) {
        drop(Store::open(dir.path().join("bowerbird.db"), areas).unwrap());
    }

    fn raw(dir: &TempDir) -> Connection {
        Connection::open(dir.path().join("bowerbird.db")).unwrap()
    }

    fn tag(raw: &str) -> Tag {
        Tag::new(raw).unwrap()
    }

    #[test]
    fn old_kinds_become_show_with_the_tag_once() {
        let dir = TempDir::new().unwrap();
        opened(&dir, OTHERS);
        let old = [
            (
                "title_0Vdgmkd00000Daily",
                "daily_show",
                "The Nightly Desk",
                r#"{"daily":"classifier","show":"classifier"}"#,
            ),
            (
                "title_0Vdgmkd00000Anime",
                "anime",
                "Ember Blade",
                r#"{"anime":"removed","show":"classifier"}"#,
            ),
            (
                "title_0Vdgmkd000000Film",
                "film",
                "Quiet Harbour",
                r#"{"film":"classifier"}"#,
            ),
        ];
        let connection = raw(&dir);
        for (id, kind, name, tags) in old {
            connection
                .execute(
                    "INSERT INTO title (id, body) VALUES (?1, ?2)",
                    [id, &old_title(id, kind, name, tags)],
                )
                .unwrap();
        }
        // Every field today's writer writes, with the old Kind set in the body.
        let today = TitleRecord {
            id: "title_0Vdgmkd00000Today".parse().unwrap(),
            kind: Kind::Show,
            name: "Late Hours".into(),
            year: Some(2019),
            ids: ExternalIds::default(),
            poster: None,
            aliases: Vec::new(),
            show_type: None,
            status: None,
            profile_id: None,
            never_upgrade: false,
            picked_media_path_id: None,
            follow: true,
            removed_at: None,
            needs_pick: false,
            metadata_at: None,
            tags: BTreeMap::from([(tag("show"), TagOrigin::Classifier)]),
            namesakes: None,
            named_by_folder: false,
        };
        want::write_title(&connection, &today).unwrap();
        connection
            .execute(
                "UPDATE title SET body = json_set(body, '$.kind', 'daily_show') WHERE id = ?1",
                [today.id.as_str()],
            )
            .unwrap();
        let attempt = r#"{"title_id":"title_0Vdgmkd00000Daily","attempts":1,"reason":"several fit","candidates":[{"kind":"daily_show","name":"The Nightly Desk"},{"kind":"film","name":"Desk"}],"not_found":false,"attempted_at":"2026-12-13T03:43:47Z","refused_until":null}"#;
        connection
            .execute(
                "INSERT INTO match_attempt (title_id, body) VALUES ('title_0Vdgmkd00000Daily', ?1)",
                [attempt],
            )
            .unwrap();
        drop(connection);

        opened(&dir, OTHERS);
        let connection = raw(&dir);
        let read = |id: &str| -> TitleRecord {
            let id: TitleId = id.parse().unwrap();
            want::read_title(&connection, &id).unwrap()
        };
        let daily = read("title_0Vdgmkd00000Daily");
        assert_eq!(daily.kind, Kind::Show);
        assert_eq!(daily.tags[&tag("daily")], TagOrigin::Added);
        assert_eq!(daily.tags[&tag("show")], TagOrigin::Classifier);
        assert_eq!(daily.title().numbering(), Numbering::AirDate);
        let anime = read("title_0Vdgmkd00000Anime");
        assert_eq!(anime.kind, Kind::Show);
        assert_eq!(
            anime.tags[&tag("anime")],
            TagOrigin::Added,
            "removed is overruled"
        );
        assert_eq!(anime.title().numbering(), Numbering::Absolute);
        let today_after = read("title_0Vdgmkd00000Today");
        assert_eq!(today_after.kind, Kind::Show);
        assert_eq!(today_after.tags[&tag("daily")], TagOrigin::Added);
        assert_eq!(
            TitleRecord {
                tags: today_after.tags.clone(),
                ..today
            },
            today_after,
            "every other field kept"
        );
        assert_eq!(read("title_0Vdgmkd000000Film").kind, Kind::Film);
        let attempt: serde_json::Value = record::decode(
            "match_attempt",
            "title_0Vdgmkd00000Daily",
            &bodies(&connection, "match_attempt")["title_0Vdgmkd00000Daily"],
        )
        .unwrap();
        assert_eq!(attempt["candidates"][0]["kind"], "show");
        assert_eq!(attempt["candidates"][1]["kind"], "film");
        assert_eq!(attempt["candidates"][1]["name"], "Desk", "order kept");

        let titles = bodies(&connection, "title");
        let attempts = bodies(&connection, "match_attempt");
        drop(connection);
        opened(&dir, OTHERS);
        let connection = raw(&dir);
        assert_eq!(
            bodies(&connection, "title"),
            titles,
            "a second open changes no Title"
        );
        assert_eq!(bodies(&connection, "match_attempt"), attempts);
        assert_eq!(rewrite(&connection).unwrap(), Rewritten::default());
    }

    /// The fixture's `want_added` and `title_changed`, edited to hold a removed Kind.
    #[test]
    fn a_logged_title_of_a_removed_kind_reads_as_show_with_the_tag() {
        let added = r#"{"name":"want_added","by":"user_0VdiXxBmOlyfS6ISf","want":{"id":"want_0VdiXxYJJoSKKTmfL","title":{"id":"title_0VdiXxYJJoSKKTmfK","kind":"daily_show","name":"The Nightly Desk","year":2021,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"4k-preferred","never_upgrade":false,"follow":false,"removed":false,"needs_pick":false,"tags":["2020s","show"]},"scope":{"selection":"all","future":false},"matched":false,"progress":{"parts":0,"available":0,"missing":0,"searching":0,"choosing":0,"downloading":0,"queued":0,"processing":0,"unreleased":0,"needs_help":0},"state":"not_matched","added_at":"2026-12-13T20:45:36Z"}}"#;
        let Event::WantAdded { want, .. } = event(added).unwrap() else {
            panic!("want_added");
        };
        assert_eq!(want.title.kind, Kind::Show);
        assert_eq!(want.title.tags, [tag("2020s"), tag("daily"), tag("show")]);
        assert_eq!(want.title.numbering(), Numbering::AirDate);

        let changed = r#"{"name":"title_changed","by":"user_0VdiXxBmOlyfS6ISf","title":{"id":"title_0VdiXxLs7yxtqtXi1","kind":"anime","name":"Ember Blade","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":true,"removed":false,"needs_pick":false,"tags":["anime","show"]},"change":"kind show → anime","choose_at":null}"#;
        let Event::TitleChanged { title, change, .. } = event(changed).unwrap() else {
            panic!("title_changed");
        };
        assert_eq!(title.kind, Kind::Show);
        assert_eq!(title.tags, [tag("anime"), tag("show")], "no second anime");
        assert_eq!(change, "kind show → anime", "the log stays as written");

        // No `tags` at all: the Tag still numbers it.
        let raised = r#"{"name":"warning_raised","warning":{"id":"warning_0VdiXwsSBSxprRjSC","kind":"still_wanted","title":{"id":"title_0VdiXxLs7yxtqtXi1","kind":"anime","name":"Ember Blade","year":null,"ids":{"tmdb_id":null,"imdb_id":null,"tvdb_id":null},"profile_id":"1080p","never_upgrade":false,"follow":true,"removed":false,"needs_pick":false},"want_id":null,"parts":[],"paths":[],"reason":null,"message":"Ember Blade: still wanted","answers":["keep","cancel"],"raised_at":"2026-12-13T20:45:33Z"}}"#;
        let Event::WarningRaised { warning } = event(raised).unwrap() else {
            panic!("warning_raised");
        };
        let title = warning.title.unwrap();
        assert_eq!(title.kind, Kind::Show);
        assert_eq!(title.tags, [tag("anime")]);
    }

    #[test]
    fn a_store_without_the_engine_area_opens() {
        let dir = TempDir::new().unwrap();
        opened(&dir, &[]);
    }
}
