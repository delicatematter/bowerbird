use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use bowerbird_core::confined;
use bowerbird_core::plugin::{Blame, DownloadFile, Processed, Processor, Unread, cannot_read};
use bowerbird_core::{ErrorKind, OperationError, Size};
use futures::FutureExt as _;
use futures::future::BoxFuture;

/// Extracts the videos in a Download's RAR and zip archives into the Unpack folder, reading
/// the archives where they seed, and one more level for archives inside them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unpack;

/// The most spare left beside what is written, so the Media path's filesystem never fills.
const HEADROOM: u64 = 1 << 30;

impl Processor for Unpack {
    fn takes(&self, file: &DownloadFile) -> bool {
        archive(&file.path).is_some()
    }

    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a Path,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        let dir = into.to_path_buf();
        let archives = taken.to_vec();
        async move {
            let Unpacked { made, unread } =
                tokio::task::spawn_blocking(move || unpack(&dir, &archives))
                    .await
                    .map_err(|error| {
                        OperationError::new(ErrorKind::Internal, format!("unpacking: {error}"))
                    })??;
            Ok(Processed::Done { made, unread })
        }
        .boxed()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Archive {
    /// A volume of a RAR set: `.rar`, or the old `.r00` naming's later volumes.
    Rar,
    Zip,
    SevenZip,
}

fn archive(path: &Path) -> Option<Archive> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "rar" => Some(Archive::Rar),
        "zip" => Some(Archive::Zip),
        "7z" => Some(Archive::SevenZip),
        // `.r00` to `.z99`: the old RAR naming's later volumes.
        e if e.len() == 3
            && matches!(e.as_bytes()[0], b'r'..=b'z')
            && e[1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(Archive::Rar)
        }
        _ => None,
    }
}

/// A member worth extracting: a video, or an archive to open in turn.
fn wanted(name: &str) -> bool {
    let path = Path::new(name);
    bowerbird_library::is_main_video(path)
        || matches!(archive(path), Some(Archive::Rar | Archive::Zip))
}

/// What a run wrote, and the archives it left unread.
struct Unpacked {
    made: Vec<DownloadFile>,
    unread: Vec<Unread>,
}

fn unpack(dir: &Path, archives: &[DownloadFile]) -> Result<Unpacked, OperationError> {
    let outer = unpack_level(dir, archives)?;
    let (nested, mut videos): (Vec<DownloadFile>, Vec<DownloadFile>) = outer
        .made
        .into_iter()
        .partition(|file| archive(&file.path).is_some());
    let mut unread = outer.unread;
    if nested.is_empty() {
        return Ok(Unpacked {
            made: videos,
            unread,
        });
    }
    let inner = unpack_level(dir, &nested)?;
    remove(dir, nested.iter().map(|file| &file.path));
    // One level only: an archive in a nested archive is left out.
    videos.extend(
        inner
            .made
            .into_iter()
            .filter(|file| archive(&file.path).is_none()),
    );
    unread.extend(inner.unread);
    Ok(Unpacked {
        made: videos,
        unread,
    })
}

/// Opens every set first, so nothing is written unless the Media path has room for all
/// of them. A set that cannot be opened or extracted is left unread and nothing of it is
/// kept: whether the Release needs it is the engine's call, after matching. An `Err` is a
/// person's to fix, never the Release's: an archive Bowerbird cannot read, or the Unpack
/// folder's I/O or space.
fn unpack_level(dir: &Path, archives: &[DownloadFile]) -> Result<Unpacked, OperationError> {
    let mut sets = Vec::new();
    let mut unread = Vec::new();
    let mut with_first = Vec::new();
    let mut later_volumes = Vec::new();
    // Opening writes nothing, so an `Extract::Io` below never comes.
    for file in archives {
        let path = &file.path;
        let name = file_name(path);
        let opened = match archive(path) {
            Some(Archive::Rar) => match open_rar(path) {
                Ok(Some(set)) => Ok(set),
                Ok(None) => {
                    later_volumes.push(path);
                    continue;
                }
                Err(Extract::Unread(reason)) => Err(format!("{name}: {reason}")),
                Err(Extract::CannotRead(error) | Extract::Io(error)) => {
                    return Err(cannot_read_at(path, &error));
                }
            },
            Some(Archive::Zip) => match open_zip(path) {
                Ok(set) => Ok(set),
                Err(Extract::Unread(reason)) => Err(format!("{name}: {reason}")),
                Err(Extract::CannotRead(error) | Extract::Io(error)) => {
                    return Err(cannot_read_at(path, &error));
                }
            },
            Some(Archive::SevenZip) => Err(format!("{name}: 7z archive, not unpacked")),
            None => continue,
        };
        let opened = opened.and_then(|set| {
            if set.members.iter().any(|m| m.encrypted) {
                Err(format!("{name}: {ENCRYPTED}"))
            } else {
                Ok(set)
            }
        });
        let key = set_key(path);
        let bytes = set_bytes(archives, &key);
        match opened {
            Ok(set) => sets.push((path, name, bytes, set)),
            Err(reason) => unread.push(Unread { bytes, reason }),
        }
        with_first.push(key);
    }
    for path in later_volumes {
        let key = set_key(path);
        if !with_first.contains(&key) {
            unread.push(Unread {
                bytes: set_bytes(archives, &key),
                reason: format!("{}: first volume missing", file_name(path)),
            });
            with_first.push(key);
        }
    }
    let needed: u64 = sets
        .iter()
        .flat_map(|(_, _, _, set)| &set.members)
        .map(|member| member.bytes)
        .sum();
    if sets.iter().all(|(.., set)| set.members.is_empty()) {
        return Ok(Unpacked {
            made: Vec::new(),
            unread,
        });
    }
    std::fs::create_dir_all(dir).map_err(|error| unavailable("creating", dir, &error))?;
    let free = free_bytes(dir)?;
    if let Some(spare) = short_of_room(free, needed) {
        return Err(OperationError::new(
            ErrorKind::Unavailable,
            format!(
                "{} has {} free; unpacking needs {} and leaves {} spare",
                dir.display(),
                Size::measured(free),
                Size::measured(needed),
                Size::measured(spare)
            ),
        )
        .with_hint("free space on the Media path's disk, then search again"));
    }
    let mut made = Vec::new();
    'sets: for (path, name, bytes, mut set) in sets {
        let mut written: Vec<DownloadFile> = Vec::new();
        for member in std::mem::take(&mut set.members) {
            let target = dir.join(&member.path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| unavailable("creating", parent, &error))?;
            }
            let failed = match File::create_new(&target) {
                // Another set's file: never overwritten, and never removed with this set.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    Some(("another archive holds a file of that name".to_owned(), None))
                }
                Err(error) => return Err(unavailable("creating", &target, &error)),
                Ok(out) => {
                    let mut out = BufWriter::new(out);
                    match set.reader.extract(member.index, &mut out) {
                        Ok(()) => {
                            out.flush()
                                .map_err(|error| unavailable("writing", &target, &error))?;
                            None
                        }
                        Err(Extract::Unread(reason)) => Some((reason, Some(&target))),
                        Err(Extract::CannotRead(error)) => {
                            return Err(cannot_read_at(path, &error));
                        }
                        Err(Extract::Io(error)) => {
                            return Err(unavailable("writing", &target, &error));
                        }
                    }
                }
            };
            if let Some((reason, partial)) = failed {
                remove(dir, written.iter().map(|file| &file.path).chain(partial));
                unread.push(Unread {
                    bytes,
                    reason: format!("{name}: {}: {reason}", member.name),
                });
                continue 'sets;
            }
            tracing::info!(archive = %path.display(), member = %member.name, "unpacked");
            written.push(DownloadFile {
                path: target,
                bytes: member.bytes,
            });
        }
        made.append(&mut written);
    }
    Ok(Unpacked { made, unread })
}

/// The spare to leave when `free` is too little to write `needed`: as much again, up to
/// [`HEADROOM`], so a few KB of nested subtitles never ask for a GiB.
fn short_of_room(free: u64, needed: u64) -> Option<u64> {
    let spare = needed.min(HEADROOM);
    (free < needed.saturating_add(spare)).then_some(spare)
}

/// Which set a volume belongs to: its folder and its name without the volume part, so
/// `a.rar`, `a.r00` and `a.part2.rar` are one set. A zip or 7z is a set of its own.
fn set_key(path: &Path) -> (Option<&Path>, String) {
    let folder = path.parent();
    let lower = file_name(path).to_ascii_lowercase();
    if archive(path) != Some(Archive::Rar) {
        return (folder, lower);
    }
    let stem = lower
        .rsplit_once('.')
        .map_or(lower.as_str(), |(stem, _)| stem);
    let stem = match stem.rsplit_once(".part") {
        Some((set, number)) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => {
            set
        }
        _ => stem,
    };
    (folder, stem.to_owned())
}

/// Every volume of the set `key` in `archives`, so a damaged set's size is its whole.
fn set_bytes(archives: &[DownloadFile], key: &(Option<&Path>, String)) -> u64 {
    archives
        .iter()
        .filter(|file| archive(&file.path).is_some() && set_key(&file.path) == *key)
        .map(|file| file.bytes)
        .sum()
}

/// What a run wrote and no longer wants; a file left behind goes with the Unpack folder.
fn remove<'a>(dir: &Path, paths: impl IntoIterator<Item = &'a PathBuf>) {
    for path in paths {
        if let Err(error) = confined::remove_file(dir, path) {
            tracing::warn!(path = %path.display(), %error, "removing from the Unpack folder");
        }
    }
}

/// An opened archive and the members to extract from it.
struct Set {
    reader: Reader,
    members: Vec<Member>,
}

struct Member {
    index: usize,
    /// As the archive names it, for reasons.
    name: String,
    /// Below the Unpack folder; never leaves it.
    path: PathBuf,
    bytes: u64,
    encrypted: bool,
}

enum Reader {
    Rar(Box<rar_reader::Archive<BufReader<File>>>),
    Zip(Box<zip::ZipArchive<BufReader<File>>>),
}

enum Extract {
    /// The archive's fault: damaged, or a feature not read. The engine judges whether it
    /// refuses the Release.
    Unread(String),
    /// Reading the archive failed: [`Blame::Person`].
    CannotRead(io::Error),
    /// Writing the Unpack folder failed.
    Io(io::Error),
}

impl Extract {
    fn reading(error: io::Error) -> Self {
        match Blame::of_io(&error) {
            Blame::Person => Self::CannotRead(error),
            Blame::Release => Self::Unread(error.to_string()),
        }
    }

    fn rar(error: rar_reader::Error) -> Self {
        match error {
            rar_reader::Error::Output(error) => Self::Io(error),
            rar_reader::Error::Io(error) if Blame::of_io(&error) == Blame::Person => {
                Self::CannotRead(error)
            }
            error => Self::Unread(rar_reason(&error)),
        }
    }

    fn zip(error: zip::result::ZipError) -> Self {
        match error {
            zip::result::ZipError::Io(error) => Self::reading(error),
            error => Self::Unread(error.to_string()),
        }
    }
}

impl Reader {
    fn extract(&mut self, index: usize, out: &mut dyn io::Write) -> Result<(), Extract> {
        match self {
            Self::Rar(archive) => match archive.extract(index, out) {
                Ok(_) => Ok(()),
                Err(error) => Err(Extract::rar(error)),
            },
            Self::Zip(archive) => {
                let mut member = archive.by_index(index).map_err(Extract::zip)?;
                // The space check trusts the declared size; never write past it.
                let declared = member.size();
                let mut member = io::Read::take(&mut member, declared.saturating_add(1));
                // Copied by hand: a read error (a bad CRC is `InvalidData`) is sorted by
                // Blame, a write error is the Unpack folder's.
                let mut buffer = vec![0; 1 << 16];
                let mut written = 0u64;
                loop {
                    let read = match io::Read::read(&mut member, &mut buffer) {
                        Ok(0) => break,
                        Ok(read) => read,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(error) => return Err(Extract::reading(error)),
                    };
                    out.write_all(&buffer[..read]).map_err(Extract::Io)?;
                    written += read as u64;
                }
                if written > declared {
                    return Err(Extract::Unread(
                        "damaged: longer than its header says".to_owned(),
                    ));
                }
                Ok(())
            }
        }
    }
}

/// Remuxes run past rar-reader's default 8 GiB entry limit; the space check bounds what
/// is written instead.
fn rar_limits() -> rar_reader::Limits {
    let mut limits = rar_reader::Limits::default();
    limits.max_entry_size = u64::MAX;
    limits.max_total_size = u64::MAX;
    limits
}

/// `Ok(None)` for a later volume of a set, which its first volume reads.
fn open_rar(path: &Path) -> Result<Option<Set>, Extract> {
    let archive = match rar_reader::Archive::open_path(path, rar_limits()) {
        Ok(archive) => archive,
        Err(rar_reader::Error::NotFirstVolume) => return Ok(None),
        Err(error) => return Err(Extract::rar(error)),
    };
    let mut members = Vec::new();
    for (index, entry) in archive.entries().iter().enumerate() {
        if !entry.is_file() || !wanted(&entry.name) {
            continue;
        }
        let path = entry.sanitized_path().map_err(|_| {
            Extract::Unread(format!(
                "{} would be written outside the Unpack folder",
                entry.name
            ))
        })?;
        members.push(Member {
            index,
            name: entry.name.clone(),
            path: PathBuf::from(path),
            bytes: entry.size,
            encrypted: entry.encrypted,
        });
    }
    Ok(Some(Set {
        reader: Reader::Rar(Box::new(archive)),
        members,
    }))
}

fn open_zip(path: &Path) -> Result<Set, Extract> {
    let file = File::open(path).map_err(Extract::reading)?;
    let mut archive = zip::ZipArchive::new(BufReader::new(file)).map_err(Extract::zip)?;
    let mut members = Vec::new();
    for index in 0..archive.len() {
        let member = archive.by_index_raw(index).map_err(Extract::zip)?;
        let name = member
            .name()
            .map_err(|error| Extract::Unread(error.to_string()))?
            .into_owned();
        if member.is_dir() || !wanted(&name) {
            continue;
        }
        let path = member.enclosed_name().ok_or_else(|| {
            Extract::Unread(format!("{name} would be written outside the Unpack folder"))
        })?;
        members.push(Member {
            index,
            name,
            path,
            bytes: member.size(),
            encrypted: member.encrypted(),
        });
    }
    Ok(Set {
        reader: Reader::Zip(Box::new(archive)),
        members,
    })
}

/// The same words for every encrypted archive, after its name.
const ENCRYPTED: &str = "encrypted archive";

/// Words a person can act on; the crate's own say what is wrong but not what follows.
fn rar_reason(error: &rar_reader::Error) -> String {
    use rar_reader::{Error, Unsupported};
    match error {
        Error::Unsupported(Unsupported::EncryptedData | Unsupported::EncryptedHeaders) => {
            ENCRYPTED.to_owned()
        }
        Error::Unsupported(_) => format!("{error}, which Bowerbird cannot unpack"),
        Error::ChecksumMismatch | Error::Truncated | Error::Corrupt(_) => {
            format!("damaged: {error}")
        }
        _ => error.to_string(),
    }
}

fn free_bytes(dir: &Path) -> Result<u64, OperationError> {
    bowerbird_library::gauges::space(dir)
        .map(|space| space.free)
        .map_err(|error| unavailable("checking free space in", dir, &error))
}

fn cannot_read_at(path: &Path, error: &io::Error) -> OperationError {
    OperationError::new(
        ErrorKind::Unavailable,
        cannot_read(&format_args!("reading {}: {error}", path.display())),
    )
}

fn unavailable(doing: &str, path: &Path, error: &io::Error) -> OperationError {
    OperationError::new(
        ErrorKind::Unavailable,
        format!("{doing} {}: {error}", path.display()),
    )
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The video member of every RAR fixture.
    const VIDEO: &[u8] = &[0; 2048];
    const RAR: &[u8] = include_bytes!("../../tests/fixtures/process/rar/film.rar");
    const VOLUMES: [&[u8]; 3] = [
        include_bytes!("../../tests/fixtures/process/rar/volumes/1.rar"),
        include_bytes!("../../tests/fixtures/process/rar/volumes/2.rar"),
        include_bytes!("../../tests/fixtures/process/rar/volumes/3.rar"),
    ];

    fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = io::Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(&mut out);
        for (name, bytes) in members {
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        out.into_inner()
    }

    /// File names and bytes, as the Download holds them.
    type Download = Vec<(String, Vec<u8>)>;

    /// What a run gave: the files made and the reasons of the archives left unread.
    #[derive(Debug, PartialEq, Eq)]
    struct Ran {
        made: Vec<String>,
        unread: Vec<String>,
    }

    fn ran(made: &[&str], unread: &[&str]) -> Ran {
        Ran {
            made: made.iter().map(|name| (*name).to_owned()).collect(),
            unread: unread.iter().map(|reason| (*reason).to_owned()).collect(),
        }
    }

    fn lay_out(dir: &Path, download: &Download) -> Vec<DownloadFile> {
        download
            .iter()
            .map(|(name, bytes)| {
                let path = dir.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, bytes).unwrap();
                DownloadFile {
                    path,
                    bytes: bytes.len() as u64,
                }
            })
            .collect()
    }

    /// Every file below `dir`, by name.
    fn files_below(dir: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                names.extend(files_below(&path));
            } else {
                names.push(file_name(&path));
            }
        }
        names.sort();
        names
    }

    /// Lays out what the Download holds and unpacks it. Checks that no seeding file
    /// changed, that the Unpack folder holds only what was made, and that every made
    /// video is [`VIDEO`].
    fn run(download: Download) -> (Ran, Vec<Unread>) {
        let seeding = tempfile::tempdir().unwrap();
        let unpacked_into = tempfile::tempdir().unwrap();
        let files = lay_out(seeding.path(), &download);
        let unpacked = unpack(unpacked_into.path(), &files).unwrap();
        let mut made: Vec<String> = unpacked
            .made
            .iter()
            .map(|file| file_name(&file.path))
            .collect();
        made.sort();
        assert_eq!(
            files_below(unpacked_into.path()),
            made,
            "left in the folder"
        );
        for file in &unpacked.made {
            assert_eq!(
                std::fs::read(&file.path).unwrap(),
                VIDEO,
                "the video's bytes"
            );
        }
        for (file, (_, bytes)) in files.iter().zip(&download) {
            assert_eq!(
                &std::fs::read(&file.path).unwrap(),
                bytes,
                "a seeding file changed"
            );
        }
        let unread = unpacked.unread.iter().map(|u| u.reason.clone()).collect();
        (Ran { made, unread }, unpacked.unread)
    }

    #[test]
    fn unpack_table() {
        let old_naming: Download = VOLUMES
            .iter()
            .enumerate()
            .map(|(i, bytes)| {
                let name = match i {
                    0 => "film.rar".to_owned(),
                    n => format!("film.r{:02}", n - 1),
                };
                (name, bytes.to_vec())
            })
            .collect();
        let part_naming: Download = VOLUMES
            .iter()
            .enumerate()
            .map(|(i, bytes)| (format!("film.part{}.rar", i + 1), bytes.to_vec()))
            .collect();
        let sample_and_nfo =
            include_bytes!("../../tests/fixtures/process/rar/film-sample-nfo.rar").to_vec();
        let encrypted =
            include_bytes!("../../tests/fixtures/process/rar/film-encrypted.rar").to_vec();
        let mut corrupt = RAR.to_vec();
        // Inside the stored video, past the headers.
        let middle = corrupt.len() / 2;
        corrupt[middle] ^= 0xff;
        let nested = zip_of(&[("inner/film.rar", RAR)]);
        let missing: Download = old_naming
            .iter()
            .filter(|(name, _)| name != "film.r00")
            .cloned()
            .collect();
        let no_first: Download = old_naming
            .iter()
            .filter(|(name, _)| name != "film.rar")
            .cloned()
            .collect();
        let with = |mut set: Download, more: &[(&str, &[u8])]| {
            set.extend(
                more.iter()
                    .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())),
            );
            set
        };
        let subs = zip_of(&[("film.idx", b"subtitles"), ("film.srt", b"subtitles")]);
        let damaged = "film.rar: Film.2021.mkv: damaged: checksum mismatch in extracted data";

        let video = ["Film.2021.mkv"];
        let cases: Vec<(&str, Download, Ran)> = vec![
            (
                "stored RAR, .r00 volumes",
                old_naming.clone(),
                ran(&video, &[]),
            ),
            (
                "stored RAR, .partN volumes",
                part_naming.clone(),
                ran(&video, &[]),
            ),
            (
                "only the video",
                vec![("film.rar".to_owned(), sample_and_nfo)],
                ran(&video, &[]),
            ),
            (
                "zip",
                vec![("film.zip".to_owned(), zip_of(&[("Film.2021.mkv", VIDEO)]))],
                ran(&video, &[]),
            ),
            (
                "a RAR in a zip",
                vec![("film.zip".to_owned(), nested)],
                ran(&video, &[]),
            ),
            (
                "encrypted",
                vec![("film.rar".to_owned(), encrypted)],
                ran(&[], &["film.rar: encrypted archive"]),
            ),
            (
                "a missing volume",
                missing,
                ran(&[], &["film.rar: volume 2 of the set is missing"]),
            ),
            (
                "the first volume missing",
                no_first,
                ran(&[], &["film.r00: first volume missing"]),
            ),
            (
                "damaged",
                vec![("film.rar".to_owned(), corrupt.clone())],
                ran(&[], &[damaged]),
            ),
            (
                "7z",
                vec![("film.7z".to_owned(), b"7z".to_vec())],
                ran(&[], &["film.7z: 7z archive, not unpacked"]),
            ),
            (
                "subtitles only",
                vec![("Subs/film-subs.zip".to_owned(), subs.clone())],
                ran(&[], &[]),
            ),
            (
                "a damaged subtitle archive beside the video set",
                with(
                    old_naming.clone(),
                    &[("Subs/film-subs.zip", &subs[..subs.len() / 2])],
                ),
                ran(
                    &video,
                    &["film-subs.zip: invalid Zip archive: Could not find EOCD"],
                ),
            ),
            (
                "a damaged RAR inside a subtitle archive",
                vec![
                    ("other.zip".to_owned(), zip_of(&[("Other.2021.mkv", VIDEO)])),
                    (
                        "Subs/film-subs.zip".to_owned(),
                        zip_of(&[("film-subs.rar", &corrupt)]),
                    ),
                ],
                ran(
                    &["Other.2021.mkv"],
                    &["film-subs.rar: Film.2021.mkv: damaged: checksum mismatch in extracted data"],
                ),
            ),
            (
                "a damaged set beside a good one keeps only the good one's",
                with(
                    vec![("other.zip".to_owned(), zip_of(&[("Other.2021.mkv", VIDEO)]))],
                    &[("Other/film.rar", &corrupt)],
                ),
                ran(&["Other.2021.mkv"], &[damaged]),
            ),
            (
                "a second set with a file of the same name neither overwrites nor removes it",
                with(
                    vec![("film.zip".to_owned(), zip_of(&[("Film.2021.mkv", VIDEO)]))],
                    &[("Other/film.rar", RAR)],
                ),
                ran(
                    &video,
                    &["film.rar: Film.2021.mkv: another archive holds a file of that name"],
                ),
            ),
        ];
        for (name, download, want) in cases {
            assert_eq!(run(download).0, want, "{name}");
        }
    }

    /// The engine weighs an unread set by every volume the Download holds of it.
    #[test]
    fn an_unread_set_counts_every_volume() {
        let mut volumes: Download = VOLUMES
            .iter()
            .enumerate()
            .map(|(i, bytes)| (format!("film.part{}.rar", i + 1), bytes.to_vec()))
            .collect();
        let whole: usize = volumes.iter().map(|(_, bytes)| bytes.len()).sum();
        let first = volumes.remove(0);
        let (_, unread) = run(volumes.clone());
        assert_eq!(
            unread,
            [Unread {
                bytes: (whole - first.1.len()) as u64,
                reason: "film.part2.rar: first volume missing".to_owned(),
            }]
        );
    }

    #[test]
    fn sets_by_name() {
        let key = |name: &str| set_key(Path::new(name)).1;
        for (name, set) in [
            ("a/Film.rar", "film"),
            ("a/film.r00", "film"),
            ("a/film.part02.rar", "film"),
            ("a/film.part.rar", "film.part"),
            ("a/film.zip", "film.zip"),
        ] {
            assert_eq!(key(name), set, "{name}");
        }
        assert_ne!(
            set_key(Path::new("a/film.rar")),
            set_key(Path::new("b/film.r00"))
        );
    }

    /// An archive with nothing to extract asks for no room: the Unpack folder cannot even
    /// be made here, under a file.
    #[test]
    fn nothing_to_write_asks_for_no_room() {
        let seeding = tempfile::tempdir().unwrap();
        let files = lay_out(
            seeding.path(),
            &vec![
                (
                    "Subs/film-subs.zip".to_owned(),
                    zip_of(&[("film.srt", b"subtitles")]),
                ),
                ("film.7z".to_owned(), b"7z".to_vec()),
            ],
        );
        let into = files[0].path.join("unpack");
        let unpacked = unpack(&into, &files).unwrap();
        assert!(unpacked.made.is_empty());
        assert_eq!(unpacked.unread.len(), 1);
    }

    #[test]
    fn room_is_what_is_written_and_as_much_again_up_to_a_gib() {
        const KB: u64 = 1 << 10;
        const MIB: u64 = 1 << 20;
        for (free, needed, short) in [
            (10 * MIB, 4 * KB, None),
            (8 * KB, 4 * KB, None),
            (7 * KB, 4 * KB, Some(4 * KB)),
            (2 * HEADROOM, HEADROOM, None),
            (5 * HEADROOM, 4 * HEADROOM, None),
            (5 * HEADROOM - 1, 4 * HEADROOM, Some(HEADROOM)),
        ] {
            assert_eq!(
                short_of_room(free, needed),
                short,
                "{free} free, {needed} needed"
            );
        }
    }

    /// An archive Bowerbird cannot read is a person's to fix (an `Err`); one whose bytes it
    /// read and found wrong is left unread for the engine to judge.
    #[test]
    fn an_archive_bowerbird_cannot_read_is_not_refused() {
        use std::os::unix::fs::PermissionsExt as _;
        let seeding = tempfile::tempdir().unwrap();
        let into = tempfile::tempdir().unwrap();
        let mut files = lay_out(
            seeding.path(),
            &vec![
                ("locked.rar".to_owned(), RAR.to_vec()),
                ("locked.zip".to_owned(), zip_of(&[("a.mkv", VIDEO)])),
            ],
        );
        for file in &files {
            std::fs::set_permissions(&file.path, std::fs::Permissions::from_mode(0o000)).unwrap();
        }
        for name in ["not-mounted/film.rar", "not-mounted/film.zip"] {
            files.push(DownloadFile {
                path: seeding.path().join(name),
                bytes: 1,
            });
        }
        for file in &files {
            // Root reads a file whatever its mode.
            if File::open(&file.path).is_ok() {
                continue;
            }
            let Err(error) = unpack(into.path(), std::slice::from_ref(file)) else {
                panic!("{} was unpacked", file.path.display());
            };
            assert_eq!(
                error.kind,
                ErrorKind::Unavailable,
                "{}",
                file.path.display()
            );
            assert!(
                error
                    .message
                    .starts_with(&format!("reading {}: ", file.path.display()))
                    && error.message.contains("path mapping"),
                "{}",
                error.message
            );
        }
        let zip = zip_of(&[("Film.2021.mkv", VIDEO)]);
        let cut_short = lay_out(
            seeding.path(),
            &vec![("cut.zip".to_owned(), zip[..zip.len() / 2].to_vec())],
        );
        let Ok(unpacked) = unpack(into.path(), &cut_short) else {
            panic!("a zip cut short is the Release's");
        };
        assert_eq!(unpacked.unread.len(), 1, "a zip cut short is left unread");
    }

    /// A member past `u32::MAX`, which RAR 4 holds only in its `LHD_LARGE` high words.
    const LARGE: u64 = (1 << 32) + 2048;
    /// CRC-32 of [`LARGE`] zero bytes.
    const LARGE_CRC: u32 = 0xc544_b974;

    /// A RAR 4 header, its CRC-16 (CRC-32's low half) filled in.
    fn rar4_block(kind: u8, flags: u16, fields: &[u8]) -> Vec<u8> {
        let size = u16::try_from(7 + fields.len()).unwrap();
        let mut block = vec![0, 0, kind];
        block.extend(flags.to_le_bytes());
        block.extend(size.to_le_bytes());
        block.extend(fields);
        let crc = crc32fast::hash(&block[2..]) as u16;
        block[..2].copy_from_slice(&crc.to_le_bytes());
        block
    }

    /// A stored RAR 4 archive of one [`LARGE`] zero-filled member: its headers before the
    /// member's bytes and after them.
    fn rar4_large(name: &str) -> (Vec<u8>, Vec<u8>) {
        const LHD_LARGE: u16 = 0x0100;
        const LONG_BLOCK: u16 = 0x8000;
        let mut head = b"Rar!\x1a\x07\x00".to_vec();
        head.extend(rar4_block(0x73, 0, &[0; 6]));
        let low = (LARGE as u32).to_le_bytes();
        let high = ((LARGE >> 32) as u32).to_le_bytes();
        let mut file = Vec::new();
        file.extend(low); // packed
        file.extend(low); // unpacked
        file.push(3); // Unix
        file.extend(LARGE_CRC.to_le_bytes());
        file.extend([0; 4]); // DOS time
        file.push(29); // unpack version
        file.push(0x30); // stored
        file.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
        file.extend(0o100_644u32.to_le_bytes());
        file.extend(high); // packed
        file.extend(high); // unpacked
        file.extend(name.as_bytes());
        head.extend(rar4_block(0x74, LONG_BLOCK | LHD_LARGE, &file));
        (head, rar4_block(0x7b, 0x4000, &[]))
    }

    fn vint(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        while n >= 0x80 {
            out.push((n as u8) | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
        out
    }

    /// A RAR 5 block: CRC-32 of the size and body, then both.
    fn rar5_block(body: &[u8]) -> Vec<u8> {
        let mut sized = vint(body.len() as u64);
        sized.extend(body);
        let mut block = crc32fast::hash(&sized).to_le_bytes().to_vec();
        block.extend(sized);
        block
    }

    /// As [`rar4_large`], in RAR 5.
    fn rar5_large(name: &str) -> (Vec<u8>, Vec<u8>) {
        const HFL_DATA: u8 = 0x02;
        const FILE_CRC32: u8 = 0x04;
        let mut head = b"Rar!\x1a\x07\x01\x00".to_vec();
        head.extend(rar5_block(&[1, 0, 0]));
        let mut file = vec![2, HFL_DATA];
        file.extend(vint(LARGE));
        file.push(FILE_CRC32);
        file.extend(vint(LARGE));
        file.extend(vint(0o644));
        file.extend(LARGE_CRC.to_le_bytes());
        file.push(0); // stored
        file.push(1); // Unix
        file.extend(vint(name.len() as u64));
        file.extend(name.as_bytes());
        head.extend(rar5_block(&file));
        (head, rar5_block(&[5, 0, 0]))
    }

    /// Writes `head`, a hole of [`LARGE`] bytes, then `tail`: the archive takes a few KB of
    /// disk.
    fn sparse(path: &Path, (head, tail): (Vec<u8>, Vec<u8>)) {
        let mut file = File::create(path).unwrap();
        file.write_all(&head).unwrap();
        file.set_len(head.len() as u64 + LARGE).unwrap();
        io::Seek::seek(&mut file, io::SeekFrom::End(0)).unwrap();
        file.write_all(&tail).unwrap();
    }

    /// The member is read whole and its CRC checked, into a sink: placing it would write
    /// 4 GiB for each run of the tests.
    #[test]
    fn a_rar_member_over_4_gib_is_read_whole() {
        let dir = tempfile::tempdir().unwrap();
        for (format, archive) in [
            ("RAR 4", rar4_large("Film.2021.2160p.mkv")),
            ("RAR 5", rar5_large("Film.2021.2160p.mkv")),
        ] {
            let path = dir.path().join("film.rar");
            sparse(&path, archive);
            let Ok(Some(mut set)) = open_rar(&path) else {
                panic!("{format}: not opened");
            };
            let [member] = &set.members[..] else {
                panic!("{format}: {} members", set.members.len());
            };
            assert_eq!(member.bytes, LARGE, "{format}");
            let index = member.index;
            match set.reader.extract(index, &mut io::sink()) {
                Ok(()) => {}
                Err(Extract::Unread(reason)) => panic!("{format}: {reason}"),
                Err(Extract::CannotRead(error) | Extract::Io(error)) => panic!("{format}: {error}"),
            }
        }
    }

    /// Renames the member of a libarchive RAR 4 volume, whose one file header follows a
    /// 13-byte main header and has no `LHD_LARGE`.
    fn rar4_renamed(volume: &[u8], to: &str) -> Vec<u8> {
        let mut volume = volume.to_vec();
        let header = 7 + 13;
        assert_eq!(volume[header + 2], 0x74, "a file header");
        let size = usize::from(u16::from_le_bytes([volume[header + 5], volume[header + 6]]));
        let name = header + 7 + 25;
        assert_eq!(
            usize::from(volume[header + 7 + 19]),
            to.len(),
            "same length"
        );
        volume[name..name + to.len()].copy_from_slice(to.as_bytes());
        let crc = crc32fast::hash(&volume[header + 2..header + size]) as u16;
        volume[header..header + 2].copy_from_slice(&crc.to_le_bytes());
        volume
    }

    /// Renames the member of libarchive's RAR 5 file, `test.bin` in its second block; both
    /// blocks' sizes fit a one-byte vint.
    fn rar5_renamed(archive: &[u8], to: &str) -> Vec<u8> {
        let mut archive = archive.to_vec();
        let main = 8;
        let file = main + 4 + 1 + usize::from(archive[main + 4]);
        let body = file + 4;
        let end = body + 1 + usize::from(archive[body]);
        let name = archive.windows(8).position(|w| w == b"test.bin").unwrap();
        assert!(name < end, "the name is in the file block");
        assert_eq!(to.len(), 8, "same length");
        archive[name..name + 8].copy_from_slice(to.as_bytes());
        let crc = crc32fast::hash(&archive[body..end]);
        archive[file..body].copy_from_slice(&crc.to_le_bytes());
        archive
    }

    #[test]
    fn a_compressed_rar_set_is_placed() {
        let rar4_volumes = [
            &include_bytes!(
                "../../tests/fixtures/process/rar/libarchive/test_rar_multivolume_single_file.part1.rar"
            )[..],
            include_bytes!(
                "../../tests/fixtures/process/rar/libarchive/test_rar_multivolume_single_file.part2.rar"
            ),
            include_bytes!(
                "../../tests/fixtures/process/rar/libarchive/test_rar_multivolume_single_file.part3.rar"
            ),
        ];
        let rar4: Download = rar4_volumes
            .iter()
            .enumerate()
            .map(|(i, volume)| {
                (
                    format!("film.part{}.rar", i + 1),
                    rar4_renamed(volume, "Film.2021.720p.x264-A.mkv"),
                )
            })
            .collect();
        let rar5 = rar5_renamed(
            include_bytes!(
                "../../tests/fixtures/process/rar/libarchive/test_read_format_rar5_compressed.rar"
            ),
            "Film.mkv",
        );
        for (format, download, video, bytes) in [
            ("RAR 4", rar4, "Film.2021.720p.x264-A.mkv", 20111),
            (
                "RAR 5",
                vec![("film.rar".to_owned(), rar5)],
                "Film.mkv",
                1200,
            ),
        ] {
            let seeding = tempfile::tempdir().unwrap();
            let into = tempfile::tempdir().unwrap();
            let files = lay_out(seeding.path(), &download);
            let unpacked = unpack(into.path(), &files).unwrap();
            let reasons: Vec<_> = unpacked.unread.iter().map(|u| &u.reason).collect();
            assert!(reasons.is_empty(), "{format}: {reasons:?}");
            let placed = into.path().join(video);
            assert_eq!(
                unpacked.made,
                [DownloadFile {
                    path: placed.clone(),
                    bytes
                }],
                "{format}"
            );
            assert_eq!(std::fs::metadata(&placed).unwrap().len(), bytes, "{format}");
        }
    }

    #[test]
    fn archives_by_name() {
        for (name, want) in [
            ("a.rar", Some(Archive::Rar)),
            ("a.part02.RAR", Some(Archive::Rar)),
            ("a.r00", Some(Archive::Rar)),
            ("a.s12", Some(Archive::Rar)),
            ("a.zip", Some(Archive::Zip)),
            ("a.7z", Some(Archive::SevenZip)),
            ("a.mkv", None),
            ("a.nfo", None),
            ("a.srt", None),
        ] {
            assert_eq!(archive(Path::new(name)), want, "{name}");
        }
    }
}
