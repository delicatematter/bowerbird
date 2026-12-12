use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use bowerbird_core::confined;
use bowerbird_core::plugin::{DownloadFile, Processed, Processor, Workspace};
use bowerbird_core::{ErrorKind, OperationError};
use futures::FutureExt as _;
use futures::future::BoxFuture;

/// Extracts the videos in a Download's RAR and zip archives into the Workspace, reading
/// the archives where they seed, and one more level for archives inside them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unpack;

/// Room left beside what unpacking needs, so the Workspace's filesystem never fills.
const HEADROOM: u64 = 1 << 30;

impl Processor for Unpack {
    fn applies(&self, files: &[DownloadFile]) -> bool {
        files.iter().any(|file| self.reads_in_place(file))
    }

    fn reads_in_place(&self, file: &DownloadFile) -> bool {
        archive(&file.path).is_some()
    }

    fn process<'a>(
        &'a self,
        workspace: &'a mut Workspace,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        let dir = workspace.dir.clone();
        let archives: Vec<PathBuf> = workspace
            .download
            .iter()
            .map(|file| file.path.clone())
            .collect();
        async move {
            let unpacked = tokio::task::spawn_blocking(move || unpack(&dir, &archives))
                .await
                .map_err(|error| {
                    OperationError::new(ErrorKind::Internal, format!("unpacking: {error}"))
                })?;
            match unpacked? {
                Ok(files) => {
                    workspace.files.extend(files);
                    Ok(Processed::Done)
                }
                Err(reason) => Ok(Processed::Refused { reason }),
            }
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
    bowerbird_library::is_video(path) || matches!(archive(path), Some(Archive::Rar | Archive::Zip))
}

/// The outer `Err` is the Workspace's fault (I/O, space); the inner `Err` is why the
/// Release is refused.
type Unpacked = Result<Result<Vec<DownloadFile>, String>, OperationError>;

fn unpack(dir: &Path, archives: &[PathBuf]) -> Unpacked {
    let extracted = match unpack_level(dir, archives)? {
        Ok(files) => files,
        Err(reason) => return Ok(Err(reason)),
    };
    let (nested, mut videos): (Vec<DownloadFile>, Vec<DownloadFile>) = extracted
        .into_iter()
        .partition(|file| archive(&file.path).is_some());
    if nested.is_empty() {
        return Ok(Ok(videos));
    }
    let nested_paths: Vec<PathBuf> = nested.iter().map(|file| file.path.clone()).collect();
    let inner = match unpack_level(dir, &nested_paths)? {
        Ok(files) => files,
        Err(reason) => return Ok(Err(reason)),
    };
    for path in &nested_paths {
        if let Err(error) = confined::remove_file(dir, path) {
            tracing::warn!(path = %path.display(), %error, "removing a nested archive");
        }
    }
    // One level only: an archive in a nested archive is left out.
    videos.extend(
        inner
            .into_iter()
            .filter(|file| archive(&file.path).is_none()),
    );
    Ok(Ok(videos))
}

/// Opens every set first, so nothing is written unless all of them can be unpacked and
/// the Workspace has room for all of them.
fn unpack_level(dir: &Path, archives: &[PathBuf]) -> Unpacked {
    let mut sets = Vec::new();
    let mut later_volume = None;
    for path in archives {
        let name = file_name(path);
        let set = match archive(path) {
            Some(Archive::Rar) => match open_rar(path) {
                Ok(Some(set)) => set,
                Ok(None) => {
                    later_volume.get_or_insert(name);
                    continue;
                }
                Err(reason) => return Ok(Err(format!("{name}: {reason}"))),
            },
            Some(Archive::Zip) => match open_zip(path) {
                Ok(set) => set,
                Err(reason) => return Ok(Err(format!("{name}: {reason}"))),
            },
            Some(Archive::SevenZip) => {
                return Ok(Err(format!(
                    "{name}: 7z archives are not unpacked; no video release needs them"
                )));
            }
            None => continue,
        };
        if let Some(member) = set.members.iter().find(|m| m.encrypted) {
            return Ok(Err(format!(
                "{name}: {} is encrypted, and Bowerbird has no password for it",
                member.name
            )));
        }
        sets.push((path, name, set));
    }
    if sets.is_empty()
        && let Some(name) = later_volume
    {
        return Ok(Err(format!(
            "{name}: the first volume of the set is missing"
        )));
    }
    let needed: u64 = sets
        .iter()
        .flat_map(|(_, _, set)| &set.members)
        .map(|member| member.bytes)
        .sum();
    std::fs::create_dir_all(dir).map_err(|error| unavailable("creating", dir, &error))?;
    let free = free_bytes(dir)?;
    if free < needed.saturating_add(HEADROOM) {
        return Err(OperationError::new(
            ErrorKind::Unavailable,
            format!(
                "the Workspace {} has {} free; unpacking needs {} and leaves {} spare",
                dir.display(),
                gib(free),
                gib(needed),
                gib(HEADROOM)
            ),
        )
        .with_hint("free space where engine.workspace_dir lives, then search again"));
    }
    let mut extracted = Vec::new();
    for (path, name, mut set) in sets {
        for member in std::mem::take(&mut set.members) {
            let target = dir.join(&member.path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| unavailable("creating", parent, &error))?;
            }
            let out =
                File::create(&target).map_err(|error| unavailable("creating", &target, &error))?;
            let mut out = BufWriter::new(out);
            match set.reader.extract(member.index, &mut out) {
                Ok(()) => {}
                Err(Extract::Refused(reason)) => {
                    return Ok(Err(format!("{name}: {}: {reason}", member.name)));
                }
                Err(Extract::Io(error)) => return Err(unavailable("writing", &target, &error)),
            }
            out.flush()
                .map_err(|error| unavailable("writing", &target, &error))?;
            tracing::info!(archive = %path.display(), member = %member.name, "unpacked");
            extracted.push(DownloadFile {
                path: target,
                bytes: member.bytes,
            });
        }
    }
    Ok(Ok(extracted))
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
    /// Below the Workspace; never leaves it.
    path: PathBuf,
    bytes: u64,
    encrypted: bool,
}

enum Reader {
    Rar(Box<rar_reader::Archive<BufReader<File>>>),
    Zip(Box<zip::ZipArchive<BufReader<File>>>),
}

enum Extract {
    /// The archive's fault: damaged, or a feature not read.
    Refused(String),
    /// Writing the Workspace failed.
    Io(io::Error),
}

impl Reader {
    fn extract(&mut self, index: usize, out: &mut dyn io::Write) -> Result<(), Extract> {
        match self {
            Self::Rar(archive) => match archive.extract(index, out) {
                Ok(_) => Ok(()),
                Err(rar_reader::Error::Output(error)) => Err(Extract::Io(error)),
                Err(error) => Err(Extract::Refused(rar_reason(&error))),
            },
            Self::Zip(archive) => {
                let mut member = archive
                    .by_index(index)
                    .map_err(|error| Extract::Refused(error.to_string()))?;
                // The space check trusts the declared size; never write past it.
                let declared = member.size();
                let written = io::copy(
                    &mut io::Read::take(&mut member, declared.saturating_add(1)),
                    out,
                )
                .map_err(|error| {
                    // A read error is the archive's (a bad CRC surfaces here too).
                    if error.kind() == io::ErrorKind::InvalidData {
                        Extract::Refused(error.to_string())
                    } else {
                        Extract::Io(error)
                    }
                })?;
                if written > declared {
                    return Err(Extract::Refused(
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
fn open_rar(path: &Path) -> Result<Option<Set>, String> {
    let archive = match rar_reader::Archive::open_path(path, rar_limits()) {
        Ok(archive) => archive,
        Err(rar_reader::Error::NotFirstVolume) => return Ok(None),
        Err(error) => return Err(rar_reason(&error)),
    };
    let mut members = Vec::new();
    for (index, entry) in archive.entries().iter().enumerate() {
        if !entry.is_file() || !wanted(&entry.name) {
            continue;
        }
        let path = entry
            .sanitized_path()
            .map_err(|_| format!("{} would be written outside the Workspace", entry.name))?;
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

fn open_zip(path: &Path) -> Result<Set, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut archive =
        zip::ZipArchive::new(BufReader::new(file)).map_err(|error| error.to_string())?;
    let mut members = Vec::new();
    for index in 0..archive.len() {
        let member = archive
            .by_index_raw(index)
            .map_err(|error| error.to_string())?;
        let name = member
            .name()
            .map_err(|error| error.to_string())?
            .into_owned();
        if member.is_dir() || !wanted(&name) {
            continue;
        }
        let path = member
            .enclosed_name()
            .ok_or_else(|| format!("{name} would be written outside the Workspace"))?;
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

/// Words a person can act on; the crate's own say what is wrong but not what follows.
fn rar_reason(error: &rar_reader::Error) -> String {
    use rar_reader::{Error, Unsupported};
    match error {
        Error::Unsupported(Unsupported::EncryptedData | Unsupported::EncryptedHeaders) => {
            "encrypted, and Bowerbird has no password for it".to_owned()
        }
        Error::Unsupported(_) => format!("{error}, which Bowerbird cannot unpack"),
        Error::ChecksumMismatch | Error::Truncated | Error::Corrupt(_) => {
            format!("damaged: {error}")
        }
        _ => error.to_string(),
    }
}

fn free_bytes(dir: &Path) -> Result<u64, OperationError> {
    let stat = rustix::fs::statvfs(dir)
        .map_err(|error| unavailable("checking free space in", dir, &io::Error::from(error)))?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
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

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / f64::from(1 << 30))
}

#[cfg(test)]
mod tests {
    use bowerbird_stubs::rar::{self, RarMember};

    use super::*;

    const VIDEO: &[u8] = b"a video's bytes, split across volumes by a tiny volume size";

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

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

    fn volumes(name: &str, bytes: &[u8], volume_bytes: usize) -> Vec<Vec<u8>> {
        rar::stored(
            &[RarMember {
                name,
                bytes,
                encrypted: false,
            }],
            volume_bytes,
        )
    }

    /// File names and bytes, as the Download holds them.
    type Download = Vec<(String, Vec<u8>)>;

    /// Lays out what the Download holds, unpacks it, and gives what Unpack said plus the
    /// names and bytes it left in the Workspace.
    fn run(download: Download) -> (Result<Vec<String>, String>, Vec<Vec<u8>>) {
        let seeding = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = download
            .iter()
            .map(|(name, bytes)| write(seeding.path(), name, bytes))
            .collect();
        let unpacked = unpack(workspace.path(), &paths).unwrap();
        let unpacked = unpacked.map(|files| {
            let mut names: Vec<String> = files.iter().map(|file| file_name(&file.path)).collect();
            names.sort();
            names
        });
        let contents = match &unpacked {
            Ok(names) => names
                .iter()
                .map(|name| std::fs::read(workspace.path().join(name)).unwrap())
                .collect(),
            Err(_) => Vec::new(),
        };
        for (path, (_, bytes)) in paths.iter().zip(&download) {
            assert_eq!(
                &std::fs::read(path).unwrap(),
                bytes,
                "a seeding file changed"
            );
        }
        (unpacked, contents)
    }

    #[test]
    fn unpack_table() {
        let old_naming: Vec<(String, Vec<u8>)> = volumes("Film.2021.mkv", VIDEO, 20)
            .into_iter()
            .enumerate()
            .map(|(i, bytes)| {
                let name = match i {
                    0 => "film.rar".to_owned(),
                    n => format!("film.r{:02}", n - 1),
                };
                (name, bytes)
            })
            .collect();
        assert!(old_naming.len() >= 3, "split across volumes");
        let part_naming: Vec<(String, Vec<u8>)> = volumes("Film.2021.mkv", VIDEO, 20)
            .into_iter()
            .enumerate()
            .map(|(i, bytes)| (format!("film.part{}.rar", i + 1), bytes))
            .collect();
        let sample_and_nfo = rar::stored(
            &[
                RarMember {
                    name: "Film.2021.mkv",
                    bytes: VIDEO,
                    encrypted: false,
                },
                RarMember {
                    name: "Sample/film-sample.mkv",
                    bytes: b"sample",
                    encrypted: false,
                },
                RarMember {
                    name: "film.nfo",
                    bytes: b"nfo",
                    encrypted: false,
                },
            ],
            usize::MAX,
        )
        .remove(0);
        let encrypted = rar::stored(
            &[RarMember {
                name: "Film.2021.mkv",
                bytes: VIDEO,
                encrypted: true,
            }],
            usize::MAX,
        )
        .remove(0);
        let mut corrupt = volumes("Film.2021.mkv", VIDEO, usize::MAX).remove(0);
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xff;
        let inner = volumes("Film.2021.mkv", VIDEO, usize::MAX).remove(0);
        let nested = zip_of(&[("inner/film.rar", &inner)]);
        let missing: Vec<(String, Vec<u8>)> = old_naming
            .iter()
            .filter(|(name, _)| name != "film.r00")
            .cloned()
            .collect();

        let no_first: Vec<(String, Vec<u8>)> = old_naming
            .iter()
            .filter(|(name, _)| name != "film.rar")
            .cloned()
            .collect();

        let video = Ok(vec!["Film.2021.mkv".to_owned()]);
        type Case<'a> = (&'a str, Download, Result<Vec<String>, String>);
        let cases: Vec<Case<'_>> = vec![
            ("stored RAR, .r00 volumes", old_naming, video.clone()),
            ("stored RAR, .partN volumes", part_naming, video.clone()),
            (
                "only the video",
                vec![("film.rar".to_owned(), sample_and_nfo)],
                video.clone(),
            ),
            (
                "zip",
                vec![("film.zip".to_owned(), zip_of(&[("Film.2021.mkv", VIDEO)]))],
                video.clone(),
            ),
            (
                "a RAR in a zip",
                vec![("film.zip".to_owned(), nested)],
                video.clone(),
            ),
            (
                "encrypted",
                vec![("film.rar".to_owned(), encrypted)],
                Err(
                    "film.rar: Film.2021.mkv is encrypted, and Bowerbird has no password for it"
                        .to_owned(),
                ),
            ),
            (
                "a missing volume",
                missing,
                Err("film.rar: volume 2 of the set is missing".to_owned()),
            ),
            (
                "the first volume missing",
                no_first,
                Err("film.r00: the first volume of the set is missing".to_owned()),
            ),
            (
                "damaged",
                vec![("film.rar".to_owned(), corrupt)],
                Err(
                    "film.rar: Film.2021.mkv: damaged: checksum mismatch in extracted data"
                        .to_owned(),
                ),
            ),
            (
                "7z",
                vec![("film.7z".to_owned(), b"7z".to_vec())],
                Err(
                    "film.7z: 7z archives are not unpacked; no video release needs them".to_owned(),
                ),
            ),
        ];
        for (name, download, want) in cases {
            let (got, contents) = run(download);
            assert_eq!(got, want, "{name}");
            if got.is_ok() {
                assert_eq!(contents, [VIDEO], "{name}: the video's bytes");
            }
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
