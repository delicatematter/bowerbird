use bowerbird_core::id::{ProfileId, TitleId};
use bowerbird_core::plugin::Verdict;
use bowerbird_core::{
    CallContext, ErrorKind, Kind, Language, Languages, Operation, OperationError, Profile, Quality,
    Span, Title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compiled_profile::{CompiledProfile, LevelCheck, Unmet};
use crate::profiles::Profiles;
use crate::release_explain::{
    ChainSettingsOf, HeldFiles, ReleaseInput, TitleOf, explained_title, judge,
};
use crate::rule_chain::{LANGUAGES, NAME_RULES};
use crate::running::{Measured, Running};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileCheckInput {
    /// One `profile_list` lists. Give this or `draft`.
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// An unsaved profile.
    #[serde(default)]
    pub draft: Option<Profile>,
    /// A release or file name. Give this or `quality`.
    #[serde(default)]
    pub release_name: Option<String>,
    /// Shaped as the answer's `quality`; `release_name` is then ignored. Its `size` is
    /// per part.
    #[serde(default)]
    // The answer's schema spells the shape out; here it would cost tools/list 2 KB.
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub quality: Option<Quality>,
    /// The release's whole size.
    #[serde(default)]
    pub bytes: Option<u64>,
    /// How many films or episodes the release holds; 1 when absent.
    #[serde(default)]
    pub part_count: Option<u32>,
    /// The running time of all it holds, like `2h10m`. Absent: `2h` a film, `45m` an
    /// episode.
    #[serde(default)]
    pub running: Option<Span>,
    /// Instead of `kind` and `own_languages`.
    #[serde(default)]
    pub title_id: Option<TitleId>,
    /// How to read `release_name`; `film` when absent.
    #[serde(default)]
    pub kind: Option<Kind>,
    /// The film's or show's own languages.
    #[serde(default)]
    pub own_languages: Option<Vec<Language>>,
    /// The language its tracker's category states, beside those the name states.
    #[serde(default)]
    pub category_language: Option<Language>,
    /// Its adapter's `added_dub`.
    #[serde(default)]
    pub added_dub: Option<Language>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProfileCheckOutput {
    /// What the levels were given, size per part.
    pub quality: Quality,
    pub running: Running,
    /// A rate, `17.5GB/h`, to the places its level's ends have; absent when the size is
    /// unknown.
    pub per_hour: Option<String>,
    /// The level it meets, 1 being best; absent when the profile would refuse it.
    pub level: Option<usize>,
    pub on_target: bool,
    /// When it meets no level, why.
    pub lacked: Option<String>,
    /// The reason sentence of the first rule that reads only `release_name` and turns it
    /// down, as a search's `rule chain` step gives it: its language, burned-in subtitles
    /// or 3D.
    pub rule_reason: Option<String>,
    /// False when its language was not judged: no `title_id` or `own_languages`, and the
    /// name or category names a language or `engine.languages` lacks `original`. Also false
    /// for a check of a `quality`, which no rule reads.
    pub language_judged: bool,
    /// Every level, best first.
    pub levels: Vec<LevelCheck>,
    /// About the profile, not this quality: a level that a level before it makes unreachable.
    pub warnings: Vec<String>,
}

pub struct ProfileCheck {
    profiles: Profiles,
    settings: ChainSettingsOf,
    title_of: TitleOf,
}

impl ProfileCheck {
    pub(crate) fn new(profiles: Profiles, settings: ChainSettingsOf, title_of: TitleOf) -> Self {
        Self {
            profiles,
            settings,
            title_of,
        }
    }

    /// The first reason a [name Rule](NAME_RULES) turns `name` down, through
    /// `release_explain`'s path, and whether its language was judged. `titled` is a stored
    /// Title and its namesakes.
    fn rule_reason(
        &self,
        profile: &CompiledProfile,
        kind: Kind,
        name: &str,
        input: &ProfileCheckInput,
        titled: Option<&(Title, Vec<Title>)>,
    ) -> (Option<String>, bool) {
        let settings = (self.settings)();
        let own = input.own_languages.as_deref();
        let untitled;
        let (title, same_named) = match titled {
            Some((title, same_named)) => (title, same_named.as_slice()),
            None => {
                untitled = explained_title(kind, "", None, own.unwrap_or_default());
                (&untitled, &[][..])
            }
        };
        let given = ReleaseInput {
            name: name.to_owned(),
            bytes: input.bytes,
            seeders: None,
            part_count: input.part_count,
            category_language: input.category_language,
            added_dub: input.added_dub,
            published_at: None,
            ids: Default::default(),
            category: None,
        };
        let explained = judge(
            profile,
            &settings,
            (title, same_named),
            &|parts| Running::assumed_for(kind, parts),
            std::slice::from_ref(&given),
            &HeldFiles::Named(Vec::new()),
        );
        let Some(explained) = explained.first() else {
            return (None, false);
        };
        // One naming a language may be the film's own. One naming none is judged only when
        // `original` is taken, since without the film nothing says whether its original is
        // listed.
        let judged = titled.is_some()
            || own.is_some()
            || !Languages::names_one(&explained.parsed.languages)
                && (settings.languages.iter()).any(|taken| taken.language == Language::Original);
        let reason = (explained.decision.rules.iter())
            .filter(|rule| NAME_RULES.contains(&rule.rule.as_str()))
            .filter(|rule| judged || rule.rule != LANGUAGES)
            .find(|rule| rule.decision.verdict == Verdict::Reject)
            .map(|rule| rule.decision.reason.clone());
        (reason, judged)
    }
}

impl Operation for ProfileCheck {
    const NAME: &'static str = "profile_check";
    const DESCRIPTION: &'static str = "Judge a release name, or a quality, and its size against \
        a profile: the level it meets and whether it is on target, or what it lacked, with every \
        level's answer in GB per hour and for the running time. A name's language is judged only \
        when a title or its own languages are given, or it names none.";
    const READ_ONLY: bool = true;
    type Input = ProfileCheckInput;
    type Output = ProfileCheckOutput;

    async fn call(
        &self,
        _: CallContext,
        input: ProfileCheckInput,
    ) -> Result<ProfileCheckOutput, OperationError> {
        let titled = match &input.title_id {
            Some(_) if input.kind.is_some() || input.own_languages.is_some() => {
                return Err(invalid("give `title_id` without `kind` or `own_languages`"));
            }
            Some(id) => Some((self.title_of)(id.clone()).await?),
            None => None,
        };
        let kind =
            (titled.as_ref()).map_or(input.kind.unwrap_or(Kind::Film), |(title, _)| title.kind);
        let parts = input.part_count.unwrap_or(1).max(1);
        let (quality, bytes) = match (input.quality, &input.release_name) {
            (Some(quality), _) => {
                let bytes = input
                    .bytes
                    .or(quality.size.map(|size| size * u64::from(parts)));
                (quality, bytes)
            }
            (None, Some(name)) => {
                let parser = crate::parser::for_kind(kind);
                let quality = parser.parse(name).quality;
                (quality, input.bytes)
            }
            (None, None) => return Err(invalid("give `release_name` or `quality`")),
        };
        let quality = quality.with_size(bytes.map(|bytes| bytes / u64::from(parts)));
        let running = match input.running {
            Some(span) => Running::known(Running::minutes_of(span)),
            None => Running::assumed_for(kind, parts as usize),
        };
        let measured = Measured {
            bytes,
            running,
            hdr_unread: false,
        };
        let compiled = match (&input.profile_id, &input.draft) {
            (Some(id), None) => self.profiles.compiled(id)?,
            (None, Some(draft)) => self.profiles.compile(&ProfileId::new("draft"), draft)?,
            _ => return Err(invalid("give exactly one of `profile_id` and `draft`")),
        };
        let fit = compiled.fit(&quality, measured);
        let (rule_reason, language_judged) = match (&input.quality, &input.release_name) {
            (None, Some(name)) => self.rule_reason(&compiled, kind, name, &input, titled.as_ref()),
            _ => (None, false),
        };
        Ok(ProfileCheckOutput {
            quality,
            running,
            per_hour: measured.bytes_per_hour().map(|bytes| {
                let level = fit.map_or_else(Unmet::level, |fit| Some(fit.level));
                compiled.per_hour(level, bytes)
            }),
            level: fit.ok().map(|fit| fit.level + 1),
            on_target: fit.is_ok_and(|fit| fit.on_target),
            lacked: fit.err().map(|unmet| compiled.unmet_words(unmet, measured)),
            rule_reason,
            language_judged,
            levels: compiled.explain(&quality, measured),
            warnings: compiled.unreachable(),
        })
    }
}

pub(crate) fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::Caller;
    use bowerbird_core::id::UserId;

    use super::*;

    /// `engine.languages` and `storage.allow_unchecked_files` at their defaults.
    fn defaults() -> ChainSettingsOf {
        std::sync::Arc::new(crate::ChainSettings::default)
    }

    fn no_title() -> TitleOf {
        std::sync::Arc::new(|_| Box::pin(async { Err(invalid("no title here")) }))
    }

    /// The Level a one-hour 1080p WEB-DL episode of `bytes` meets.
    async fn level_of(profile: &str, bytes: u64) -> Option<usize> {
        level_at(profile, "1080p", bytes).await
    }

    /// The Level a one-hour WEB-DL episode at `resolution` of `bytes` meets.
    async fn level_at(profile: &str, resolution: &str, bytes: u64) -> Option<usize> {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input = ProfileCheckInput {
            profile_id: Some(ProfileId::new(profile)),
            draft: None,
            release_name: Some(format!("Show.S01E02.{resolution}.WEB-DL.DDP5.1.H.264-A")),
            quality: None,
            bytes: Some(bytes),
            part_count: None,
            running: Some(Span::hours(1)),
            title_id: None,
            kind: Some(Kind::Show),
            own_languages: None,
            category_language: None,
            added_dub: None,
        };
        let check = ProfileCheck::new(Profiles::shipped(), defaults(), no_title());
        check.call(context, input).await.unwrap().level
    }

    /// The running time is a Span, to the nearest minute; the old key is refused.
    #[tokio::test]
    async fn a_running_time_is_a_span() {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input: ProfileCheckInput = serde_json::from_value(serde_json::json!({
            "profile_id": "1080p-compressed",
            "release_name": "Film.2020.1080p.WEB-DL-A",
            "bytes": 3_000_000_000_u64,
            "running": "1h29m31s",
        }))
        .unwrap();
        let check = ProfileCheck::new(Profiles::shipped(), defaults(), no_title());
        let out = check.call(context, input).await.unwrap();
        assert_eq!(out.running, Running::known(90));
        assert_eq!(out.per_hour.as_deref(), Some("2GB/h"));
    }

    /// The running time it answers with is a Span, as it is asked with.
    #[tokio::test]
    async fn the_running_time_served_is_a_span() {
        let served = |input: serde_json::Value| async move {
            let context = CallContext {
                caller: Caller::User(UserId::generate()),
            };
            let input: ProfileCheckInput = serde_json::from_value(input).unwrap();
            let check = ProfileCheck::new(Profiles::shipped(), defaults(), no_title());
            let out = check.call(context, input).await.unwrap();
            serde_json::to_value(out).unwrap()["running"].clone()
        };
        let given = served(serde_json::json!({
            "profile_id": "1080p-compressed",
            "release_name": "Film.2020.1080p.WEB-DL-A",
            "running": "130m",
        }))
        .await;
        assert_eq!(
            given,
            serde_json::json!({ "length": "2h10m", "assumed": false })
        );
        let pack = served(serde_json::json!({
            "profile_id": "1080p-compressed",
            "release_name": "Show.S01.1080p.WEB-DL-A",
            "kind": "show",
            "part_count": 3,
        }))
        .await;
        assert_eq!(
            pack,
            serde_json::json!({ "length": "2h15m", "assumed": true })
        );
    }

    /// A 3D name reads 3D in the Quality it answers.
    #[tokio::test]
    async fn a_3d_name_reads_3d() {
        let context = CallContext {
            caller: Caller::User(UserId::generate()),
        };
        let input: ProfileCheckInput = serde_json::from_value(serde_json::json!({
            "profile_id": "1080p-compressed",
            "release_name": "Paper.Lanterns.2021.3D.1080p.BluRay.x264-GRP",
        }))
        .unwrap();
        let check = ProfileCheck::new(Profiles::shipped(), defaults(), no_title());
        let out = check.call(context, input).await.unwrap();
        assert_eq!(out.quality.to_string(), "Blu-ray 1080p, 3D, H.264");
    }

    /// 1080p web episodes run 1.8 to 6 GB/h, the smallest near 1.3; a re-encode under
    /// 0.8.
    #[tokio::test]
    async fn the_1080p_level_takes_a_small_web_episode() {
        assert_eq!(level_of("1080p-compressed", 1_500_000_000).await, Some(1));
        assert_eq!(level_of("1080p-compressed", 700_000_000).await, None);
    }
}
