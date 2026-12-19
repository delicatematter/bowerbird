//! Typed ids. Stored things get an entity id, `<entity>_<17 letters and digits>`, that sorts
//! by creation time; things defined in config files are named by a string the config
//! author chose.

use std::fmt;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// ASCII order, so SQLite's TEXT order and Rust's `Ord` both sort ids by creation time.
const ALPHABET: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// Characters after the prefix's underscore.
pub const BODY_LENGTH: usize = 17;
/// Milliseconds since 1970: 62^8 covers about 6,900 years.
const TIME_LENGTH: usize = 8;
const TAIL_LENGTH: usize = BODY_LENGTH - TIME_LENGTH;
/// 62^9: the tail's range.
const TAIL_SPACE: u64 = 13_537_086_546_263_552;

/// Makes entity id bodies: time first, then a tail that is random for a new millisecond and
/// one more than the last within the same one, so ids from one process never collide and
/// keep their order even if the clock steps back.
#[derive(Debug)]
struct IdGenerator {
    last: Mutex<Option<(u64, u64)>>,
}

impl IdGenerator {
    const fn new() -> Self {
        Self {
            last: Mutex::new(None),
        }
    }

    /// The body for an id made at `now_millis`; `random` seeds the tail of a new millisecond.
    fn next(&self, now_millis: u64, random: u64) -> String {
        // Fresh tails start in the lower half, leaving room to count up within a millisecond.
        let fresh = random % (TAIL_SPACE / 2);
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let (millis, tail) = match *last {
            Some((millis, tail)) if now_millis <= millis => match tail.checked_add(1) {
                Some(tail) if tail < TAIL_SPACE => (millis, tail),
                _ => (millis.saturating_add(1), fresh),
            },
            _ => (now_millis, fresh),
        };
        *last = Some((millis, tail));
        let mut body = String::with_capacity(BODY_LENGTH);
        push_base62(&mut body, u128::from(millis), TIME_LENGTH);
        push_base62(&mut body, u128::from(tail), TAIL_LENGTH);
        body
    }
}

static GENERATOR: IdGenerator = IdGenerator::new();

fn generate_body() -> String {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let millis = u64::try_from(since.as_millis()).unwrap_or(u64::MAX);
    // A failed OS random source is not worth failing an insert over: the clock's nanoseconds
    // still differ between processes, and the generator keeps one process collision-free.
    let random = getrandom::u64().unwrap_or(u64::from(since.subsec_nanos()));
    GENERATOR.next(millis, random)
}

/// `digits` base-62 digits of `value`, most significant first; higher digits are dropped.
fn push_base62(out: &mut String, mut value: u128, digits: usize) {
    let mut buffer = [b'0'; BODY_LENGTH];
    for slot in buffer[..digits].iter_mut().rev() {
        *slot = ALPHABET[(value % 62) as usize];
        value /= 62;
    }
    out.extend(buffer[..digits].iter().map(|&byte| char::from(byte)));
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "{found:?} is not a {entity} id: expected {entity}_ followed by {BODY_LENGTH} letters and digits"
)]
pub struct IdError {
    pub entity: &'static str,
    pub found: String,
}

fn check(prefix: &'static str, raw: &str) -> Result<(), IdError> {
    let body = raw
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('_'));
    match body {
        Some(body)
            if body.len() == BODY_LENGTH && body.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            Ok(())
        }
        _ => Err(IdError {
            entity: prefix,
            found: raw.to_owned(),
        }),
    }
}

macro_rules! entity_id {
    ($($(#[$meta:meta])* $name:ident = $prefix:literal),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(
            Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// What comes before the underscore.
            pub const PREFIX: &'static str = $prefix;

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(raw: &str) -> Result<Self, IdError> {
                check(Self::PREFIX, raw)?;
                Ok(Self(raw.to_owned()))
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;

            fn try_from(raw: String) -> Result<Self, IdError> {
                check(Self::PREFIX, &raw)?;
                Ok(Self(raw))
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Self::try_from(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
            }
        }

        #[cfg(feature = "sqlite")]
        impl rusqlite::ToSql for $name {
            fn to_sql(&self, assign: rusqlite::types::Assign) -> rusqlite::Result<()> {
                self.0.to_sql(assign)
            }
        }

        #[cfg(feature = "sqlite")]
        impl rusqlite::types::FromSql for $name {
            fn column_result(
                value: rusqlite::types::ValueRef<'_>,
            ) -> rusqlite::types::FromSqlResult<Self> {
                value
                    .as_str()?
                    .parse()
                    .map_err(|error: IdError| rusqlite::types::FromSqlError::Other(error.into()))
            }
        }
    )+};
}

/// Ids made when the thing is first stored.
macro_rules! generated_id {
    ($($name:ident),+ $(,)?) => {$(
        impl $name {
            /// A new id, later in string order than any this process made before.
            pub fn generate() -> Self {
                Self(format!("{}_{}", Self::PREFIX, generate_body()))
            }

            /// When it was made, in Unix seconds, read from its body.
            pub fn made_at(&self) -> Option<i64> {
                made_at(&self.0)
            }
        }
    )+};
}

/// The Unix seconds an id body's first `TIME_LENGTH` digits hold.
fn made_at(id: &str) -> Option<i64> {
    let body = id.get(id.len().checked_sub(BODY_LENGTH)?..)?;
    let millis = body
        .bytes()
        .take(TIME_LENGTH)
        .try_fold(0_i64, |sum, byte| {
            let digit = ALPHABET.iter().position(|&b| b == byte)?;
            sum.checked_mul(62)?.checked_add(i64::try_from(digit).ok()?)
        })?;
    Some(millis / 1000)
}

macro_rules! config_id {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$meta])*
        #[derive(
            Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(raw: impl Into<String>) -> Self {
                Self(raw.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<ConfigItemId> for $name {
            fn from(id: ConfigItemId) -> Self {
                Self(id.0)
            }
        }

        impl From<$name> for ConfigItemId {
            fn from(id: $name) -> Self {
                Self(id.0)
            }
        }
    )+};
}

/// 1 to `max` lowercase letters, digits, `.`, `_`, `-`, starting with a letter or digit:
/// safe as a file name on any filesystem, case-insensitive ones included.
pub fn is_file_stem(raw: &str, max: usize) -> bool {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let mut chars = raw.chars();
    chars.next().is_some_and(allowed)
        && chars.all(|c| allowed(c) || matches!(c, '.' | '_' | '-'))
        && raw.len() <= max
}

/// A Config item's id, whatever its kind: the file name without `.yaml`. Lowercase letters,
/// digits, `.`, `_`, `-`, starting with a letter or digit.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct ConfigItemId(String);

impl ConfigItemId {
    pub const MAX_LENGTH: usize = 100;

    /// Uppercase is refused so ids cannot collide on a case-insensitive filesystem.
    pub fn try_new(raw: impl Into<String>) -> Result<Self, String> {
        let raw = raw.into();
        if is_file_stem(&raw, Self::MAX_LENGTH) {
            Ok(Self(raw))
        } else {
            Err(format!(
                "id must be 1 to {} lowercase letters, digits, '.', '_' or '-', starting with a letter or digit",
                Self::MAX_LENGTH
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConfigItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ConfigItemId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "sqlite")]
impl rusqlite::ToSql for ConfigItemId {
    fn to_sql(&self, assign: rusqlite::types::Assign) -> rusqlite::Result<()> {
        self.0.to_sql(assign)
    }
}

#[cfg(feature = "sqlite")]
impl rusqlite::types::FromSql for ConfigItemId {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        Self::try_new(value.as_str()?)
            .map_err(|error| rusqlite::types::FromSqlError::Other(error.into()))
    }
}

// The doc comments are each id's schema description, which agents read.
entity_id! {
    /// A Want's id, `want_` and 17 letters or digits.
    WantId = "want",
    /// A Title's id, `title_` and 17 letters or digits.
    TitleId = "title",
    /// A Part's id (one film, or one episode), `part_` and 17 letters or digits.
    PartId = "part",
    /// A media file's id, `media_file_` and 17 letters or digits.
    MediaFileId = "media_file",
    /// A Release's id, `release_` and 17 letters or digits; the same wherever it is seen.
    ReleaseId = "release",
    /// A Job's id, `job_` and 17 letters or digits.
    JobId = "job",
    /// A Step result's id, `step_result_` and 17 letters or digits.
    StepResultId = "step_result",
    /// A Refusal's id, `refusal_` and 17 letters or digits.
    RefusalId = "refusal",
    /// An Event's id, `event_` and 17 letters or digits.
    EventId = "event",
    /// A User's id, `user_` and 17 letters or digits.
    UserId = "user",
    /// A Token's id, `token_` and 17 letters or digits.
    TokenId = "token",
    /// A Session's id, `session_` and 17 letters or digits: the `jti` of its JWT.
    SessionId = "session",
    /// A Warning's id, `warning_` and 17 letters or digits.
    WarningId = "warning",
    /// A Schedule's id, `schedule_` and 17 letters or digits.
    ScheduleId = "schedule",
    /// One run of a Schedule, `schedule_run_` and 17 letters or digits.
    ScheduleRunId = "schedule_run",
    /// A Task's id, `task_` and 17 letters or digits.
    TaskId = "task",
}

generated_id! {
    WantId,
    TitleId,
    PartId,
    MediaFileId,
    JobId,
    StepResultId,
    RefusalId,
    EventId,
    UserId,
    TokenId,
    SessionId,
    WarningId,
    ScheduleId,
    ScheduleRunId,
    TaskId,
}

impl ReleaseId {
    /// The same Indexer and file name always give the same id, wherever the Release is seen.
    pub fn of(indexer: &IndexerId, name: &str) -> Self {
        Self::with_site_id(indexer, name, None)
    }

    /// Release id rule C: the site's own torrent id joins the hash when there is one, so a
    /// same-name re-upload and a renamed torrent are new Releases. Without one (or an empty
    /// one) the id is exactly [`ReleaseId::of`]'s.
    pub fn with_site_id(indexer: &IndexerId, name: &str, site_id: Option<&str>) -> Self {
        let mut hash = Sha256::new()
            .chain_update(indexer.as_str())
            .chain_update([0])
            .chain_update(name);
        if let Some(site_id) = site_id.filter(|site_id| !site_id.is_empty()) {
            hash = hash.chain_update([0]).chain_update(site_id);
        }
        let digest = hash.finalize();
        let mut leading = [0; 16];
        leading.copy_from_slice(&digest[..16]);
        // 101 bits: the most 17 base-62 digits hold.
        let value = u128::from_be_bytes(leading) >> 27;
        let mut id = format!("{}_", Self::PREFIX);
        push_base62(&mut id, value, BODY_LENGTH);
        Self(id)
    }
}

config_id! {
    /// A Tracker's id: its Config item's name.
    IndexerId,
    /// An Adapter's id: its Config item's name, or a built-in Adapter's.
    AdapterId,
    /// A Profile's id: its Config item's name, or a built-in Profile's.
    ProfileId,
    /// The Library's id: its Config item's name.
    LibraryId,
    /// A Media path's id, as the Library's Config item names it.
    MediaPathId,
    /// A Jellyfin sink's id: its Config item's name.
    JellyfinSinkId,
    /// A Plex server's id: its Config item's name.
    PlexServerId,
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn config_item_id_rules() {
        for good in ["films", "4k", "a.b_c-d"] {
            assert!(ConfigItemId::try_new(good).is_ok(), "{good}");
        }
        let long = "a".repeat(ConfigItemId::MAX_LENGTH + 1);
        for bad in ["", "../x", ".hidden", "-a", "Films", "a/b", long.as_str()] {
            assert!(ConfigItemId::try_new(bad).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<ConfigItemId>("\"../x\"").is_err());
    }

    #[test]
    fn alphabet_is_in_ascii_order() {
        assert!(
            ALPHABET.is_sorted(),
            "string order must follow numeric order"
        );
        assert_eq!(62_u64.pow(TAIL_LENGTH as u32), TAIL_SPACE, "tail range");
    }

    #[test]
    fn generated_ids_have_the_shape() {
        let id = WantId::generate();
        let body = id.as_str().strip_prefix("want_").unwrap_or_default();
        assert_eq!(body.len(), BODY_LENGTH, "{id}");
        assert!(body.bytes().all(|b| ALPHABET.contains(&b)), "{id}");
        assert_eq!(id.as_str().parse::<WantId>(), Ok(id.clone()), "round trip");
        assert_eq!(
            serde_json::to_string(&id).ok(),
            Some(format!("\"{id}\"")),
            "a plain string"
        );
    }

    #[test]
    fn ids_sort_by_time() {
        let generator = IdGenerator::new();
        let mut previous = generator.next(0, u64::MAX);
        for millis in [
            1,
            61,
            62,
            1_000,
            1_765_000_000_000,
            1_765_000_000_001,
            u64::MAX / 2,
        ] {
            // A small random tail after a large one: time must still win.
            let next = generator.next(millis, 0);
            assert!(next > previous, "{next} after {previous}");
            previous = next;
        }
    }

    #[test]
    fn an_id_tells_when_it_was_made() {
        let body = IdGenerator::new().next(1_765_000_001_999, 42);
        assert_eq!(made_at(&format!("media_file_{body}")), Some(1_765_000_001));
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let made = PartId::generate().made_at().unwrap();
        assert!(made.abs_diff(i64::try_from(now.as_secs()).unwrap()) <= 1);
    }

    #[test]
    fn ids_within_a_millisecond_are_unique_and_ordered() {
        let generator = IdGenerator::new();
        let mut seen = HashSet::new();
        let mut previous = String::new();
        // The same random value every time: only the counter keeps them apart.
        for _ in 0..10_000 {
            let next = generator.next(1_765_000_000_000, 42);
            assert!(next > previous, "{next} after {previous}");
            assert!(seen.insert(next.clone()), "{next} twice");
            previous = next;
        }
        // The clock stepping back does not break order either.
        let earlier = generator.next(1_000, 7);
        assert!(earlier > previous, "{earlier} after {previous}");
    }

    #[test]
    fn a_full_tail_moves_to_the_next_millisecond() {
        let generator = IdGenerator::new();
        let first = generator.next(5, TAIL_SPACE / 2 - 1);
        let generator_at_end = IdGenerator::new();
        *generator_at_end.last.lock().unwrap() = Some((5, TAIL_SPACE - 1));
        let next = generator_at_end.next(5, 0);
        assert!(next > first, "{next} after {first}");
        assert_eq!(
            next,
            IdGenerator::new().next(6, 0),
            "rolls to millisecond 6"
        );
    }

    #[test]
    fn parse_refuses_another_entity_or_a_bad_body() {
        let job = JobId::generate();
        let error = job.as_str().parse::<WantId>().err();
        assert_eq!(
            error.map(|e| e.to_string()),
            Some(format!(
                "{:?} is not a want id: expected want_ followed by 17 letters and digits",
                job.as_str()
            )),
            "a job id where a Want id belongs"
        );
        for bad in [
            "",
            "want",
            "want_",
            "want_h9F30sfGp2yTnMpq",
            "want_h9F30sfGp2yTnMpq01",
            "want_h9F30sfGp2yTnMp-0",
            "wanth9F30sfGp2yTnMpq0",
            "Want_h9F30sfGp2yTnMpq0",
            "7",
        ] {
            assert!(bad.parse::<WantId>().is_err(), "{bad}");
        }
        assert!(
            "want_h9F30sfGp2yTnMpq0".parse::<WantId>().is_ok(),
            "a valid id"
        );
        assert!(serde_json::from_str::<WantId>("7").is_err(), "an integer");
        assert!(
            serde_json::from_str::<WantId>(&format!("\"{job}\"")).is_err(),
            "a job id"
        );
    }

    #[test]
    fn release_id_is_deterministic() {
        let indexer = IndexerId::new("tracker");
        let name = "Arrival.2016.1080p.BluRay.x264-GRP";
        let id = ReleaseId::of(&indexer, name);
        assert_eq!(id, ReleaseId::of(&indexer, name), "same input, same id");
        assert_eq!(
            id.as_str().parse::<ReleaseId>(),
            Ok(id.clone()),
            "valid shape"
        );
        assert_ne!(
            id,
            ReleaseId::of(&IndexerId::new("other"), name),
            "indexer counts"
        );
        assert_ne!(
            id,
            ReleaseId::of(&indexer, "Arrival.2016.720p"),
            "name counts"
        );
        // The separator keeps the boundary: ("ab", "c") is not ("a", "bc").
        assert_ne!(
            ReleaseId::of(&IndexerId::new("ab"), "c"),
            ReleaseId::of(&IndexerId::new("a"), "bc"),
            "boundary"
        );
        // Pinned, so a change to the hash is a visible decision.
        assert_eq!(id.as_str(), "release_gB6urrSbphVHb8p6w", "stable");
    }

    const PINNED_WITH_SITE_ID: &str = "release_IWPhHYNsUcYQnJURv";

    #[test]
    fn release_id_rule_c() {
        let indexer = IndexerId::new("tracker");
        let name = "Arrival.2016.1080p.BluRay.x264-GRP";
        let today = ReleaseId::of(&indexer, name);
        assert_eq!(
            ReleaseId::with_site_id(&indexer, name, None),
            today,
            "no site id"
        );
        assert_eq!(
            ReleaseId::with_site_id(&indexer, name, Some("")),
            today,
            "empty"
        );
        let first = ReleaseId::with_site_id(&indexer, name, Some("1001"));
        assert_ne!(first, today, "a site id joins");
        assert_ne!(
            first,
            ReleaseId::with_site_id(&indexer, name, Some("1002")),
            "a re-upload under the same name"
        );
        assert_ne!(
            first,
            ReleaseId::with_site_id(
                &indexer,
                "Arrival.2016.1080p.BluRay.x264-OTHER",
                Some("1001")
            ),
            "a renamed torrent, or a reused id"
        );
        assert_ne!(
            ReleaseId::with_site_id(&indexer, "ab", Some("c")),
            ReleaseId::with_site_id(&indexer, "a", Some("bc")),
            "boundary"
        );
        assert_eq!(first.as_str(), PINNED_WITH_SITE_ID, "stable");
    }
}
