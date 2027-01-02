//! Verifies a Download's videos for Place, which writes only once all of them passed: a refused
//! Release leaves nothing in the Library.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bowerbird_core::id::{JobId, PartId};
use bowerbird_core::language::Languages;
use bowerbird_core::plugin::{
    Blame, Container, ContainerReader, DownloadFile, Tracks, Unchecked, cannot_read, unchecked,
};
use bowerbird_core::{
    Incomplete, JobStep, Kind, ParsedRelease, Part, PartNumber, RefusalCause, Release, Spoken,
    Title,
};
use bowerbird_library::media_file::Header;
use bowerbird_library::{FileMatch, Joined, Overruled};
use bowerbird_profiles::{CompiledProfile, Measured, Running, TrackerOrder};
use bowerbird_settings::Live;

use super::{
    DecideInputs, Lengths, Placing, Short, falls_short, file_compared, matching_refusal, refused,
    wrong_language,
};
use crate::job::{NewStepResult, Stage, StepOutcome};
use crate::matching_settings::MatchingSettings;
use crate::{decide, verify};

/// The files of one video: one, or the numbered pieces of a film.
type Pieces = Vec<(PathBuf, Option<(Joined, u32)>)>;

/// A video of the Download, with every Part it holds, in the Parts' order.
pub(super) struct Video<'a> {
    pieces: Pieces,
    parts: Vec<&'a Part>,
}

/// One video per path. A film in numbered pieces is one video of every piece.
pub(super) fn videos_of<'a>(wanted: &'a [Part], matches: &[FileMatch]) -> Vec<Video<'a>> {
    let mut videos: Vec<Video<'a>> = Vec::new();
    for part in wanted {
        let pieces: Pieces = matches
            .iter()
            .filter(|m| m.part_id == part.id)
            .map(|m| (m.path.clone(), m.piece))
            .collect();
        let Some((path, piece)) = pieces.first() else {
            continue;
        };
        let same = (videos.iter_mut())
            .filter(|_| piece.is_none())
            .find(|video| video.pieces[0].0 == *path);
        match same {
            Some(video) => video.parts.push(part),
            None => {
                let pieces = if piece.is_some() {
                    pieces
                } else {
                    vec![(path.clone(), None)]
                };
                videos.push(Video {
                    pieces,
                    parts: vec![part],
                });
            }
        }
    }
    videos
}

/// A file that may be placed.
pub(super) struct VerifiedVideo<'a> {
    pub path: PathBuf,
    pub parts: Vec<&'a Part>,
    /// As the Release's name says, its quality as measured.
    pub parsed: ParsedRelease,
    /// Why its headers were not read, for one placed on its size alone.
    pub unchecked: Option<Unchecked>,
    pub header: Header,
    pub tracks: Option<Tracks>,
    /// Its share of the Release's size, as Decide judged it.
    pub judged_bytes: Option<u64>,
    pub piece: Option<(Joined, u32)>,
}

pub(super) struct Verified<'a> {
    pub videos: Vec<VerifiedVideo<'a>>,
    /// Each video measured no better than a held file: its Parts, and why.
    pub no_better: Vec<(Vec<PartId>, String)>,
}

enum One<'a> {
    /// One for each piece.
    Good(Vec<VerifiedVideo<'a>>),
    NoBetter(Vec<PartId>, String),
}

/// What a Download's videos are verified by.
pub(super) struct Verifying<'a> {
    pub job_id: &'a JobId,
    pub reader: &'a dyn ContainerReader,
    pub title: &'a Title,
    pub release: &'a Release,
    /// None for a pick.
    pub profile: Option<&'a CompiledProfile>,
    pub overruled: Overruled,
    pub files: &'a [DownloadFile],
    pub wanted: &'a [Part],
    pub read_as: &'a [(PartId, PartNumber)],
    pub inputs: &'a DecideInputs,
    pub lengths: &'a Lengths,
    pub matching: &'a Live<MatchingSettings>,
    pub languages: &'a Languages,
    pub release_in: Spoken,
    pub release_running: Running,
    pub order: &'a TrackerOrder,
    pub allow_unchecked_files: bool,
}

impl<'a> Verifying<'a> {
    /// The videos that may be placed. The first one that refuses the Release, or that Bowerbird
    /// cannot read, ends the placement; one no better than its held file is only left out.
    pub async fn videos(
        &self,
        videos: Vec<Video<'a>>,
        steps: &mut Vec<NewStepResult>,
    ) -> Result<Verified<'a>, Box<Placing>> {
        let mut verified = Verified {
            videos: Vec::with_capacity(videos.len()),
            no_better: Vec::new(),
        };
        for video in videos {
            match self.video(video, steps).await? {
                One::Good(pieces) => verified.videos.extend(pieces),
                One::NoBetter(parts, why) => verified.no_better.push((parts, why)),
            }
        }
        Ok(verified)
    }

    async fn video(
        &self,
        Video { pieces, parts }: Video<'a>,
        steps: &mut Vec<NewStepResult>,
    ) -> Result<One<'a>, Box<Placing>> {
        let (title, release, profile) = (self.title, self.release, self.profile);
        let labels: Vec<String> = parts.iter().map(|part| decide::label(part)).collect();
        let (names, shown_names) = names_of(&pieces);
        let file_name = shown_names.join(" + ");
        let joined = pieces[0].1.map(|(joined, _)| joined);
        let part_ids: Vec<PartId> = parts.iter().map(|part| part.id.clone()).collect();
        let file_running = decide::running_of(title.kind, &self.inputs.running, &part_ids);
        let named = self
            .named_wrong(&pieces, &names, &parts, file_running)
            .await;
        let shown: Vec<String> = pieces
            .iter()
            .map(|(path, _)| path.display().to_string())
            .collect();
        let mut matched = NewStepResult::new(
            Stage::Place,
            JobStep::Matcher,
            StepOutcome::Ok,
            shown.join(" + "),
        );
        if self.wanted.len() > 1 {
            matched.reason = format!("{}: {}", labels.join(", "), matched.reason);
        }
        if let Some((cause, why)) = named {
            matched.outcome = StepOutcome::Rejected;
            matched.reason = format!("{}: {why}", matched.reason);
            steps.push(matched);
            let refusal = (cause, format!("{file_name}: {why}"));
            return Err(Box::new(refused(
                Stage::Place,
                self.wanted,
                refusal,
                std::mem::take(steps),
            )));
        }
        steps.push(matched);
        let mut parsed = bowerbird_profiles::parser::for_kind(title.kind).parse_release(release);
        let judged_bytes = decide::share(release.bytes, self.release_running, file_running);
        let own_bytes = pieces
            .iter()
            .map(|(path, _)| self.files.iter().find(|file| file.path == *path))
            .map(|file| file.map(|file| file.bytes))
            .sum::<Option<u64>>();
        // Per Part, as Decide judged it.
        let parts_in_file = parts.len().max(1) as u64;
        let sized = |bytes: Option<u64>| {
            let claimed = parsed
                .quality
                .with_size(bytes.map(|bytes| bytes / parts_in_file));
            let measured = Measured {
                bytes,
                running: file_running,
                hdr_unread: false,
            };
            (claimed, measured)
        };
        // Decide's share, not the file's own bytes: a sample left out of a narrow size range
        // would drop the file below the Level that took it. Verify measures it
        // over the container's running time.
        let (claimed, measured) = sized(judged_bytes.or(own_bytes));
        let mut claim = (claimed, measured);
        let mut unchecked_why = None;
        // The first piece that cannot be read is the one a refusal names.
        let mut read = Vec::with_capacity(pieces.len());
        let mut unread = None;
        for (index, (path, _)) in pieces.iter().enumerate() {
            match self.reader.read(path).await {
                Ok(Some(container)) => read.push(container),
                Ok(None) => unread = Some((index, None)),
                Err(error) => unread = Some((index, Some(error))),
            }
            if unread.is_some() {
                break;
            }
        }
        let headers: Vec<(Header, Option<Tracks>)> = (read.iter())
            .map(|container| (Header::from(container), Some(container.tracks.clone())))
            .collect();
        let mut shown_name = file_name.clone();
        // A video placed on its size alone has no tracks or length to judge.
        let all_read = unread.is_none();
        let checked = match unread {
            None => {
                let piece_lengths: Vec<Option<Duration>> =
                    read.iter().map(|c| c.duration).collect();
                let whole = Container {
                    duration: piece_lengths
                        .iter()
                        .try_fold(Duration::ZERO, |sum, length| Some(sum + (*length)?)),
                    ..read[0].clone()
                };
                if joined.is_some_and(|joined| !bowerbird_library::certain(joined, &piece_lengths))
                {
                    let reason = "numbered pieces, not certainly one film".to_owned();
                    Err((RefusalCause::Verify, reason, None))
                } else {
                    let short = self.matching.get().refuse_film_under_half_length;
                    verify::verify(title.kind, &whole, claimed, measured, profile, short)
                        .map(|v| {
                            parsed.quality = v.quality;
                            (v.reason, v.quality, v.measured)
                        })
                        .map_err(|refused| (refused.cause, refused.reason, refused.incomplete))
                }
            }
            Some((index, None)) => {
                let path = &pieces[index].0;
                shown_name.clone_from(&shown_names[index]);
                let why = unchecked(path).unwrap_or(Unchecked::Container);
                unchecked_why = Some(why);
                // A piece unread cannot show its set is one film.
                if self.allow_unchecked_files && joined.is_none() {
                    // The file's own size: the Release's share would re-pass Decide's check.
                    let (claimed, measured) = sized(own_bytes);
                    // Sized alike, so a left-out sample is never "below the claim".
                    claim = (claimed, measured);
                    verify::size_only(why, claimed, measured, profile)
                        .map(|reason| (reason, claimed, measured))
                        .map_err(|reason| (RefusalCause::BelowClaim, reason, None))
                } else {
                    let reason = verify::unchecked_reason(why).to_owned();
                    Err((RefusalCause::Unchecked, reason, None))
                }
            }
            Some((_, Some(error))) if Blame::of_unchecked(error.why) == Blame::Person => {
                steps.push(NewStepResult::new(
                    Stage::Place,
                    JobStep::Verify,
                    StepOutcome::Failed,
                    cannot_read(&error),
                ));
                return Err(Box::new(Placing::Failed(std::mem::take(steps))));
            }
            Some((index, Some(error))) => {
                let path = &pieces[index].0;
                shown_name.clone_from(&shown_names[index]);
                // On disk: the client lists the size the file should have.
                let size = tokio::fs::metadata(path)
                    .await
                    .map_or(0, |metadata| metadata.len());
                Err((
                    RefusalCause::Verify,
                    format!("{}: {error}", verify::unchecked_reason(error.why)),
                    Incomplete::of_unchecked(error.why, size, error.declared_bytes),
                ))
            }
        };
        let mut no_better = false;
        let checked = checked.and_then(|(reason, quality, measured)| {
            // A pick comes with no Profile: it is taken in any language (4.8).
            if let Some(why) = profile.and_then(|_| wrong_language(self.languages, &read)) {
                return Err((RefusalCause::WrongLanguage, why, None));
            }
            let short = profile.and_then(|profile| {
                falls_short(
                    profile,
                    self.inputs,
                    &part_ids,
                    claim,
                    (
                        self.languages,
                        self.release_in,
                        &release.indexer_id,
                        self.order,
                    ),
                    (&quality, measured),
                    title.kind,
                )
            });
            match short {
                Some(Short::BelowClaim(why)) => Err((RefusalCause::BelowClaim, why, None)),
                Some(Short::NoBetter(why)) => {
                    no_better = true;
                    Err((RefusalCause::NotBetter, why, None))
                }
                None => {
                    let (held, listed) = self.lengths.of(&part_ids);
                    // As the language, a pick is placed anyway (4.8).
                    let judged = profile.filter(|_| all_read);
                    match judged
                        .and_then(|_| matching_refusal(&self.matching.get(), &read, held, listed))
                    {
                        Some((cause, why)) => Err((cause, why, None)),
                        None => Ok(reason),
                    }
                }
            }
        });
        tracing::debug!(
            job_id = %self.job_id,
            file = %file_name,
            judged_bytes,
            own_bytes,
            running = ?file_running,
            unchecked = ?unchecked_why,
            refused = checked.as_ref().err().map(|(cause, ..)| cause.as_str()),
            "verified a video"
        );
        match checked {
            Ok(reason) => {
                steps.push(NewStepResult::new(
                    Stage::Place,
                    JobStep::Verify,
                    StepOutcome::Ok,
                    format!("{file_name}: {reason}"),
                ));
            }
            // A pack's other videos still place: only this one's Parts keep their files.
            Err((_, reason, _)) if no_better => {
                let mut reason = format!("{shown_name}: {reason}");
                if self.wanted.len() > 1 {
                    reason = format!("{}: {reason}", labels.join(", "));
                }
                steps.push(NewStepResult::new(
                    Stage::Place,
                    JobStep::Verify,
                    StepOutcome::Rejected,
                    reason.clone(),
                ));
                return Ok(One::NoBetter(part_ids, reason));
            }
            Err((cause, reason, incomplete)) => {
                let reason = format!("{shown_name}: {reason}");
                steps.push(NewStepResult::new(
                    Stage::Place,
                    JobStep::Verify,
                    StepOutcome::Rejected,
                    reason.clone(),
                ));
                let compared =
                    file_compared(cause, &read, own_bytes, || self.lengths.facts(&part_ids));
                let mut refusing = refused(
                    Stage::Place,
                    self.wanted,
                    (cause, reason),
                    std::mem::take(steps),
                );
                if let Placing::Refuse(refusing) = &mut refusing {
                    refusing.incomplete = incomplete.map(|why| (shown_name, why));
                    refusing.compared = compared.map(Box::new);
                }
                return Err(Box::new(refusing));
            }
        }
        let mut headers = headers.into_iter();
        let videos = pieces.into_iter().map(|(path, piece)| {
            let (header, tracks) = headers.next().unwrap_or_default();
            VerifiedVideo {
                path,
                parts: parts.clone(),
                parsed: parsed.clone(),
                unchecked: unchecked_why,
                header,
                tracks,
                judged_bytes,
                piece,
            }
        });
        Ok(One::Good(videos.collect()))
    }

    /// Why the names of a video say that it is not its Parts' file.
    async fn named_wrong(
        &self,
        pieces: &Pieces,
        names: &[String],
        parts: &[&Part],
        file_running: Running,
    ) -> Option<(RefusalCause, String)> {
        let by_folder = match self.title.kind {
            Kind::Film => Vec::new(),
            Kind::Show => bowerbird_library::named_by_folder(self.files),
        };
        // The Library never joins an episode's pieces, and one piece is not the episode
        // or the film.
        let joined = pieces[0].1.map(|(joined, _)| joined);
        let in_pieces = match (joined, self.title.kind) {
            (Some(_), Kind::Show) => Some("an episode in numbered pieces"),
            (Some(_), Kind::Film) => None,
            (None, _) if !self.matching.get().refuse_one_disc_of_a_set => None,
            (None, kind) => match bowerbird_library::lone_piece(kind, &pieces[0].0) {
                // A disc-marked video that runs the whole listed length is no disc of it.
                // An assumed length or an unread one cannot show that.
                Some(why) if !file_running.assumed => {
                    let read = self.reader.read(&pieces[0].0).await;
                    let runs = read.ok().flatten().and_then(|container| container.duration);
                    let listed = Duration::from_secs(file_running.length.seconds());
                    let whole =
                        runs.is_some_and(|runs| bowerbird_library::runs_whole(runs, listed));
                    (!whole).then_some(why)
                }
                why => why,
            },
        }
        .map(|why| (RefusalCause::NoVideo, why.to_owned()));
        in_pieces.or_else(|| {
            let judged = (pieces.iter().zip(names))
                .filter(|((path, _), _)| !by_folder.contains(&path.as_path()));
            judged.map(|(_, name)| name).find_map(|name| {
                let release = &self.release.name;
                bowerbird_library::names_another(
                    self.title,
                    parts,
                    release,
                    name,
                    self.read_as,
                    self.overruled,
                )
                .map(|another| (RefusalCause::WrongVideo, another))
            })
        })
    }
}

/// Each piece's file name, and the same as a step shows it.
fn names_of(pieces: &Pieces) -> (Vec<String>, Vec<String>) {
    let names: Vec<String> = pieces
        .iter()
        .map(|(path, _)| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into()
        })
        .collect();
    // Pieces numbered only by their folders share a file name.
    let alike = names.iter().skip(1).any(|name| *name == names[0]);
    let shown = if alike {
        pieces
            .iter()
            .zip(&names)
            .map(|((path, _), name)| {
                let folder = path.parent().and_then(Path::file_name);
                let folder = folder.unwrap_or_default().to_string_lossy();
                format!("{folder}/{name}")
            })
            .collect()
    } else {
        names.clone()
    };
    (names, shown)
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use bowerbird_core::id::{IndexerId, ReleaseId, TitleId};
    use bowerbird_core::plugin::{AudioTrack, Picture, ReadFailure, ReleaseDates};
    use bowerbird_core::{DownloadLink, ExternalIds, PartState};
    use futures::FutureExt as _;
    use futures::future::{self, BoxFuture};

    use super::*;
    use crate::same_file::FileLists;

    /// Reads a file by its name: `locked` refuses to open, `strange` is no container it knows.
    struct ByName;

    impl ContainerReader for ByName {
        fn read<'a>(
            &'a self,
            path: &'a Path,
        ) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
            let name = path.to_string_lossy();
            let read = if name.contains("locked") {
                Err(ReadFailure::cannot_open("permission denied"))
            } else if name.contains("strange") {
                Ok(None)
            } else {
                let minutes = if name.contains("cd2") { 40 } else { 50 };
                let mut container = Container {
                    duration: Some(Duration::from_secs(minutes * 60)),
                    picture: Some(Picture {
                        width: 1920,
                        height: 1080,
                    }),
                    ..Container::default()
                };
                container.tracks.audio = vec![AudioTrack::default()];
                Ok(Some(container))
            };
            future::ready(read).boxed()
        }
    }

    fn part(number: i64, season: Option<u32>) -> Part {
        Part {
            id: format!("part_{number:017}").parse().unwrap(),
            title_id: TitleId::generate(),
            state: PartState::Processing,
            season,
            number: season.and(u32::try_from(number).ok()),
            name: None,
            release_dates: ReleaseDates::default(),
            absolute: None,
            tvdb_id: None,
        }
    }

    fn matched(path: &str, part: &Part, piece: Option<(Joined, u32)>) -> FileMatch {
        FileMatch {
            path: path.into(),
            part_id: part.id.clone(),
            piece,
        }
    }

    /// Place's answer for `matches`, as its Verify gives it: no Engine, no disk.
    async fn verify(
        title: &Title,
        name: &str,
        wanted: &[Part],
        matches: &[FileMatch],
    ) -> (
        Result<Vec<(PathBuf, usize, Option<u32>)>, Box<Placing>>,
        usize,
    ) {
        let release = Release {
            id: ReleaseId::of(&IndexerId::new("fake"), name),
            indexer_id: IndexerId::new("fake"),
            name: name.into(),
            link: DownloadLink::marked("magnet:?", &bowerbird_core::Access::default()),
            bytes: None,
            seeders: None,
            peers: None,
            published_at: None,
            ids: ExternalIds::default(),
            info_url: None,
            info_hash: None,
            category_language: None,
            added_dub: None,
            category: None,
            site_id: None,
        };
        let inputs = DecideInputs {
            on_disk: HashMap::new(),
            incomplete: HashMap::new(),
            sharing: HashMap::new(),
            refused: HashMap::new(),
            running: HashMap::new(),
            holders: HashMap::new(),
            uncounted: HashSet::new(),
            left_out: HashMap::new(),
            held_from: Vec::new(),
            same_named: Vec::new(),
            file_lists: FileLists::default(),
            in_client: Vec::new(),
            orders: Vec::new(),
        };
        let lengths = Lengths {
            held: HashMap::new(),
            listed: HashMap::new(),
            facts: HashMap::new(),
        };
        let (matching, languages) = (
            Live::fixed(MatchingSettings::default()),
            Languages::default(),
        );
        let verifying = Verifying {
            job_id: &JobId::generate(),
            reader: &ByName,
            title,
            release: &release,
            profile: None,
            overruled: Overruled::default(),
            files: &[],
            wanted,
            read_as: &[],
            inputs: &inputs,
            lengths: &lengths,
            matching: &matching,
            languages: &languages,
            release_in: languages.spoken_of(&[], false),
            release_running: decide::running_of(title.kind, &inputs.running, &[]),
            order: &TrackerOrder::default(),
            allow_unchecked_files: false,
        };
        let mut steps = Vec::new();
        let videos = videos_of(wanted, matches);
        let read = verifying.videos(videos, &mut steps).await.map(|verified| {
            (verified.videos.into_iter())
                .map(|video| {
                    let seconds = video.header.running_seconds;
                    (video.path, video.parts.len(), seconds)
                })
                .collect()
        });
        (read, steps.len())
    }

    #[tokio::test]
    async fn a_film_in_pieces_is_one_video_with_each_pieces_own_headers() {
        let title = Title::new(Kind::Film, "Dune", Some(2021));
        let wanted = [part(1, None)];
        let matches = [
            matched("Dune.2021.cd1.mkv", &wanted[0], Some((Joined::Disc, 1))),
            matched("Dune.2021.cd2.mkv", &wanted[0], Some((Joined::Disc, 2))),
        ];
        let (read, steps) = verify(&title, "Dune.2021.1080p.BluRay", &wanted, &matches).await;
        let expected = [("Dune.2021.cd1.mkv", 3000), ("Dune.2021.cd2.mkv", 2400)];
        let expected = expected.map(|(path, seconds)| (PathBuf::from(path), 1, Some(seconds)));
        assert_eq!(read.ok().unwrap(), expected);
        assert_eq!(steps, 2, "matched and verified once");
    }

    #[tokio::test]
    async fn one_bad_video_of_a_pack_ends_it_and_only_a_bad_release_is_refused() {
        let title = Title::new(Kind::Show, "Late Night", None);
        let wanted = [part(1, Some(1)), part(2, Some(1)), part(3, Some(1))];
        for (third, refused) in [
            ("", None),
            ("locked/", Some(false)),
            ("strange/", Some(true)),
        ] {
            let double = "Late.Night.S01E01E02.mkv";
            let matches = [
                matched(double, &wanted[0], None),
                matched(double, &wanted[1], None),
                matched(&format!("{third}Late.Night.S01E03.mkv"), &wanted[2], None),
            ];
            let name = "Late.Night.S01.1080p.WEB-DL";
            let (read, _) = verify(&title, name, &wanted, &matches).await;
            match (read.map_err(|ended| *ended), refused) {
                (Ok(videos), None) => {
                    let parts: Vec<usize> = videos.iter().map(|(_, parts, _)| *parts).collect();
                    assert_eq!(parts, [2, 1]);
                }
                (Err(Placing::Failed(steps)), Some(false)) => assert_eq!(steps.len(), 4),
                (Err(Placing::Refuse(refusing)), Some(true)) => {
                    assert_eq!(refusing.cause, RefusalCause::Unchecked);
                    assert_eq!(refusing.parts.len(), 3);
                }
                (read, _) => panic!("{third}: placed {}", read.is_ok()),
            }
        }
    }
}
