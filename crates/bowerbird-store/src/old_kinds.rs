//! A logged Title of the removed Kind `daily_show` or `anime` reads as `show` with the Tag.
//! Stored rows are rewritten at open (`bowerbird_wants::old_kinds`).
//! Why: [wants.md](../../../docs/architecture/wants.md).

use bowerbird_core::Event;
use serde_json::Value;

/// A logged Event as written. The log is never rewritten, so a Title in it of a removed Kind
/// is read here as `show` with the Tag.
pub fn event(payload: &str) -> serde_json::Result<Event> {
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
    use bowerbird_core::{Kind, Numbering, Tag};

    use super::*;

    fn tag(raw: &str) -> Tag {
        Tag::new(raw).unwrap()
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
}
