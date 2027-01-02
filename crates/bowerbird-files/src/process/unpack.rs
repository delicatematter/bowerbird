use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use bowerbird_core::confined;
use bowerbird_core::plugin::{
    Blame, DownloadFile, Processed, Processor, UnpackLimits, Unread, cannot_read,
};
use bowerbird_core::{ErrorKind, FileFault, OperationError, Percent, Size, disk};
use bowerbird_library::{Archive, archive};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use rars::filename::LegacyNameEncoding;
use rars::volume_name;
use zip::read::ArchiveOffset;

/// Extracts the videos in a Download's RAR and zip archives into the Unpack folder, reading
/// the archives where they seed, and one more level for archives inside them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unpack;

/// What any archive may unpack to, however small it is and whatever the limits say.
const SMALL: u64 = 16 << 20;

/// The most folders a path in an archive may go down. No release needs more than a few, and a
/// small archive could otherwise make thousands of folders with a few long names. Removing a
/// folder holds one open file for each level.
const MAX_DEPTH: usize = 16;

/// The longest file name a filesystem takes, in bytes.
const MAX_NAME: usize = 255;

impl Processor for Unpack {
    fn takes(&self, file: &DownloadFile) -> bool {
        archive(&file.path).is_some()
    }

    fn process<'a>(
        &'a self,
        taken: &'a [DownloadFile],
        into: &'a Path,
        limits: UnpackLimits,
    ) -> BoxFuture<'a, Result<Processed, OperationError>> {
        let dir = into.to_path_buf();
        let archives = taken.to_vec();
        async move {
            let unpacked =
                tokio::task::spawn_blocking(move || unpack(&dir, &archives, limits, create))
                    .await
                    .map_err(|error| {
                        OperationError::new(ErrorKind::Internal, format!("unpacking: {error}"))
                    })?;
            match unpacked {
                Ok(Unpacked { made, unread }) => Ok(Processed::Done { made, unread }),
                Err(Stopped::NoRoom { needs }) => Ok(Processed::NoRoom { needs }),
                Err(Stopped::HoldsProgram { archive, program }) => {
                    Ok(Processed::HoldsProgram { archive, program })
                }
                Err(Stopped::Failed(error)) => Err(error),
            }
        }
        .boxed()
    }
}

/// A member worth extracting: a video, or an archive to open in turn.
fn wanted(name: &str) -> bool {
    let path = Path::new(name);
    bowerbird_library::is_main_video(path)
        || matches!(archive(path), Some(Archive::Rar | Archive::Zip))
}

/// The first program and the first disc image an archive lists, as it names them.
#[derive(Default)]
struct Programs {
    program: Option<String>,
    disc_image: Option<String>,
}

impl Programs {
    fn look_at(&mut self, name: &str) {
        let path = Path::new(name);
        if self.program.is_none() && bowerbird_library::is_program(path) {
            self.program = Some(name.to_owned());
        }
        if self.disc_image.is_none() && bowerbird_library::is_disc_image(path) {
            self.disc_image = Some(name.to_owned());
        }
    }

    /// The one that refuses the Release.
    fn refused(&self, left: &Left) -> Option<&str> {
        let program = self.program.as_deref().filter(|_| left.refuse_programs);
        let image = (self.disc_image.as_deref()).filter(|_| left.refuse_disc_images);
        program.or(image)
    }
}

/// The folders an archive lists or its files lie in.
#[derive(Default)]
struct Folders {
    paths: HashSet<String>,
    /// Those with an entry of their own, which is counted with the files.
    listed: u64,
}

impl Folders {
    /// Counts the folders of `name`, up to one more than `most`: each path takes memory.
    fn look_at(&mut self, name: &str, is_folder: bool, most: u64) -> Result<(), String> {
        self.listed += u64::from(is_folder);
        let mut parts: Vec<&str> = (name.split(['/', '\\']))
            .filter(|part| !matches!(*part, "" | "."))
            .collect();
        if !is_folder {
            parts.pop();
        }
        if parts.len() > MAX_DEPTH {
            let name = clipped(name);
            return Err(format!("{name}: more than {MAX_DEPTH} folders deep"));
        }
        // Never made, so not counted.
        if parts.iter().any(|part| part.len() > MAX_NAME) {
            return Ok(());
        }
        let mut path = String::new();
        for part in parts {
            path.push_str(part);
            path.push('/');
            if self.paths.len() as u64 <= most && !self.paths.contains(&path) {
                self.paths.insert(path.clone());
            }
        }
        Ok(())
    }
}

/// Why nothing was unpacked. All but `HoldsProgram` are a person's to fix, never the Release's.
#[derive(Debug)]
enum Stopped {
    HoldsProgram {
        archive: String,
        program: String,
    },
    /// The disk was full. The whole run writes this much.
    NoRoom {
        needs: u64,
    },
    Failed(OperationError),
}

impl From<OperationError> for Stopped {
    fn from(error: OperationError) -> Self {
        Self::Failed(error)
    }
}

/// Makes the file a member is written to; `AlreadyExists` when one is there.
type Create = fn(&Path) -> io::Result<Box<dyn Output>>;

/// A file being unpacked.
trait Output: io::Write {
    /// Writes what is left to disk: some disks say only then that they are full.
    fn sync(&mut self) -> io::Result<()>;
}

impl Output for BufWriter<File> {
    fn sync(&mut self) -> io::Result<()> {
        self.flush()?;
        disk::sync(self.get_ref())
    }
}

fn create(path: &Path) -> io::Result<Box<dyn Output>> {
    Ok(Box::new(BufWriter::new(File::create_new(path)?)))
}

/// What a run wrote, and the archives it left unread.
#[derive(Debug)]
struct Unpacked {
    made: Vec<DownloadFile>,
    unread: Vec<Unread>,
}

/// What a run may still take from its archives, both levels together.
struct Left {
    bytes: u64,
    /// The most each archive may take of `bytes`.
    share: Percent,
    entries: Entries,
    refuse_programs: bool,
    refuse_disc_images: bool,
}

/// The files and folders that may still be listed, of the most a Download may list: each one
/// takes memory, and the archives stay open until all are checked.
struct Entries {
    left: u64,
    most: u64,
    /// The RAR headers that may still be kept, those of [`VOLUME_HEADERS`] aside.
    headers: u64,
}

/// RAR headers for each file a Download may list: its own, and what a RAR says of it in others.
const FILE_HEADERS: u64 = 4;

/// What every RAR volume may have besides: its start, its end, and records of the set.
const VOLUME_HEADERS: u64 = 16;

impl Entries {
    fn new(most: u64) -> Self {
        Self {
            left: most,
            most,
            headers: most.saturating_mul(FILE_HEADERS),
        }
    }

    /// Counts the files that begin in `volume`: one cut by the volume's end is counted once.
    fn take(&mut self, volume: &rars::Archive) -> Result<(), Extract> {
        let headers = match volume {
            rars::Archive::Rar13(archive) => archive.entries.len(),
            rars::Archive::Rar15To40(archive) => archive.blocks.len(),
            rars::Archive::Rar50Plus(archive) => archive.blocks.len(),
            _ => volume.member_refs().count(),
        };
        let headers = (headers + volume.skipped_blocks().len()) as u64;
        // Only a volume's first file can go on from the one before.
        let goes_on = (volume.member_refs().next()).is_some_and(|member| member.is_split_before());
        let files = volume.member_refs().count() as u64 - u64::from(goes_on);
        self.left =
            (self.left.checked_sub(files)).ok_or_else(|| Extract::Unread(self.too_many()))?;
        let besides = headers.saturating_sub(VOLUME_HEADERS);
        self.headers = self.headers.saturating_sub(besides);
        Ok(())
    }

    /// Counts the folders that have no entry of their own.
    fn take_folders(&mut self, folders: &Folders) -> Result<(), String> {
        let count = folders.paths.len() as u64;
        let left = (self.left.checked_sub(count.saturating_sub(folders.listed)))
            .filter(|_| count <= self.most);
        self.left = left.ok_or_else(|| self.too_many())?;
        Ok(())
    }

    /// The same words for every archive past the limit, after its name.
    fn too_many(&self) -> String {
        format!(
            "lists too many files and folders, more than {} in one download",
            self.most
        )
    }
}

fn unpack(
    dir: &Path,
    archives: &[DownloadFile],
    limits: UnpackLimits,
    create: Create,
) -> Result<Unpacked, Stopped> {
    let packed = total(archives.iter().map(|file| file.bytes));
    let mut left = Left {
        bytes: most_unpacked(packed, limits.unpacked),
        share: limits.unpacked,
        entries: Entries::new(limits.entries),
        refuse_programs: limits.refuse_programs,
        refuse_disc_images: limits.refuse_disc_images,
    };
    let outer = unpack_level(dir, archives, &mut left, create)?;
    let written = total(outer.made.iter().map(|file| file.bytes));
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
    let inner = unpack_level(dir, &nested, &mut left, create).map_err(|stopped| match stopped {
        Stopped::NoRoom { needs } => Stopped::NoRoom {
            needs: needs.saturating_add(written),
        },
        stopped => stopped,
    })?;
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

/// Opens every set first, so nothing is written when one lists a program. A set that cannot
/// be opened or extracted is left unread and nothing of it is kept: whether the Release needs it is the engine's call, after matching. An `Err` is a
/// program one of them lists, or a person's to fix: an archive Bowerbird cannot read, or the
/// Unpack folder's I/O or space.
fn unpack_level(
    dir: &Path,
    archives: &[DownloadFile],
    left: &mut Left,
    create: Create,
) -> Result<Unpacked, Stopped> {
    let mut sets = Vec::new();
    let mut unread = Vec::new();
    let mut with_first = Vec::new();
    let mut later_volumes = Vec::new();
    // Opening writes nothing, so an `Extract::Io` below never comes.
    for file in archives {
        let path = &file.path;
        let name = file_name(path);
        let opened = match archive(path) {
            Some(Archive::Rar) => match open_rar(path, &mut left.entries) {
                Ok(Some(set)) => Ok(set),
                Ok(None) => {
                    later_volumes.push(path);
                    continue;
                }
                // Its first volume has said so for the whole set.
                Err(Extract::Unread(reason))
                    if reason == left.entries.too_many() && with_first.contains(&set_key(path)) =>
                {
                    continue;
                }
                Err(Extract::Unread(reason)) => Err(format!("{name}: {reason}")),
                Err(Extract::CannotRead(error) | Extract::Io(error)) => {
                    return Err(cannot_read_at(path, &error).into());
                }
            },
            Some(Archive::Zip) => match open_zip(path, &mut left.entries) {
                Ok(set) => Ok(set),
                Err(Extract::Unread(reason)) => Err(format!("{name}: {reason}")),
                Err(Extract::CannotRead(error) | Extract::Io(error)) => {
                    return Err(cannot_read_at(path, &error).into());
                }
            },
            Some(Archive::SevenZip) => Err(format!("{name}: 7z archive, not unpacked")),
            None => continue,
        };
        // Before what leaves an archive unread: that alone may refuse nothing.
        if let Ok(set) = &opened
            && let Some(program) = set.programs.refused(left)
        {
            return Err(Stopped::HoldsProgram {
                program: clipped(program),
                archive: name,
            });
        }
        let opened = opened.and_then(|set| {
            if let Some(why) = &set.bad_name {
                Err(format!("{name}: {why}"))
            } else if set.members.iter().any(|m| m.encrypted) {
                Err(format!("{name}: {ENCRYPTED}"))
            } else {
                Ok(set)
            }
        });
        let key = set_key(path);
        let bytes = set_bytes(archives, &key);
        let opened = opened.and_then(|set| {
            if set.decodes > most_unpacked(bytes, left.share).min(left.bytes) {
                return Err(format!(
                    "{name}: says it holds {}, too much for an archive of {}, at most {} of its size",
                    Size::measured(set.decodes),
                    Size::measured(bytes),
                    left.share
                ));
            }
            left.bytes -= set.decodes;
            Ok(set)
        });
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
    let needs = total(
        sets.iter()
            .flat_map(|(_, _, _, set)| &set.members)
            .map(|member| member.bytes),
    );
    if sets.iter().all(|(.., set)| set.members.is_empty()) {
        return Ok(Unpacked {
            made: Vec::new(),
            unread,
        });
    }
    let stopped = |doing, path: &Path, error: io::Error| match FileFault::from(&error) {
        FileFault::Full => Stopped::NoRoom { needs },
        _ => unavailable(doing, path, &error).into(),
    };
    std::fs::create_dir_all(dir).map_err(|error| stopped("creating", dir, error))?;
    let mut made = Vec::new();
    'sets: for (path, name, bytes, mut set) in sets {
        let mut written: Vec<DownloadFile> = Vec::new();
        for member in std::mem::take(&mut set.members) {
            let target = dir.join(&member.path);
            let parent = target.parent().unwrap_or(dir);
            let created = std::fs::create_dir_all(parent).and_then(|()| create(&target));
            let failed = match created {
                // Another set's file: never overwritten, and never removed with this set.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    Some(("another archive holds a file of that name".to_owned(), None))
                }
                Err(error) if names_clash(&error) => {
                    Some(("its name cannot be created".to_owned(), None))
                }
                Err(error) => return Err(stopped("creating", &target, error)),
                Ok(mut out) => match set.reader.extract(member.index, &mut out) {
                    Ok(()) => {
                        out.sync()
                            .map_err(|error| stopped("writing", &target, error))?;
                        None
                    }
                    Err(Extract::Unread(reason)) => Some((reason, Some(&target))),
                    Err(Extract::CannotRead(error)) => {
                        return Err(cannot_read_at(path, &error).into());
                    }
                    Err(Extract::Io(error)) => {
                        return Err(stopped("writing", &target, error));
                    }
                },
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

/// Whether the member's own path is why it was not created: the folder was made just before.
fn names_clash(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotADirectory | io::ErrorKind::IsADirectory | io::ErrorKind::InvalidFilename
    )
}

/// Sizes come from the archive, so their sum may pass `u64::MAX`.
fn total(sizes: impl Iterator<Item = u64>) -> u64 {
    sizes.fold(0, u64::saturating_add)
}

fn most_unpacked(archive_bytes: u64, share: Percent) -> u64 {
    // The cast stops at `u64::MAX`.
    let most = archive_bytes as f64 * share.value() / 100.0;
    (most as u64).max(SMALL)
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
    total(
        archives
            .iter()
            .filter(|file| archive(&file.path).is_some() && set_key(&file.path) == *key)
            .map(|file| file.bytes),
    )
}

/// What a run wrote and no longer wants; a file left behind goes with the Unpack folder.
fn remove<'a>(dir: &Path, paths: impl IntoIterator<Item = &'a PathBuf>) {
    for path in paths {
        if let Err(error) = confined::remove_file(dir, path) {
            tracing::warn!(path = %path.display(), %error, "removing from the unpack folder");
        }
    }
}

/// An opened archive and the members to extract from it.
struct Set {
    reader: Reader,
    members: Vec<Member>,
    programs: Programs,
    /// Why its names cannot be written: nothing of the set is then extracted.
    bad_name: Option<String>,
    /// What reading them decodes, by the headers. A RAR's other members count too: a set is
    /// read in one pass, so they are decoded on the way.
    decodes: u64,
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
    Rar(RarSet),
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

    fn rar(error: &rars::Error) -> Self {
        match error.root_cause() {
            rars::Error::Io(cause) => {
                Self::reading(io::Error::new(cause.kind, cause.message.clone()))
            }
            _ => Self::Unread(rar_reason(error)),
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
            Self::Rar(set) => set.extract(index, out),
            Self::Zip(archive) => {
                let mut member = archive.by_index(index).map_err(Extract::zip)?;
                let mut out = Declared::new(member.size(), out);
                // Copied by hand: a read error (a bad CRC is `InvalidData`) is sorted by
                // Blame, a write error is the Unpack folder's.
                let mut buffer = vec![0; 1 << 16];
                loop {
                    match io::Read::read(&mut member, &mut buffer) {
                        Ok(0) => break,
                        Ok(read) => out.write(&buffer[..read])?,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => return Err(Extract::reading(error)),
                    }
                }
                out.finish()
            }
        }
    }
}

/// Writes a member of exactly its declared size: the limits are held to that size, so nothing
/// is written past it.
struct Declared<'a> {
    left: u64,
    out: &'a mut dyn io::Write,
}

impl<'a> Declared<'a> {
    fn new(bytes: u64, out: &'a mut dyn io::Write) -> Self {
        Self { left: bytes, out }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Extract> {
        self.left = self.left.checked_sub(bytes.len() as u64).ok_or_else(|| {
            Extract::Unread("the archive is longer than its header says".to_owned())
        })?;
        self.out.write_all(bytes).map_err(Extract::Io)
    }

    fn finish(self) -> Result<(), Extract> {
        if self.left > 0 {
            return Err(Extract::Unread(
                "the archive is shorter than its header says".to_owned(),
            ));
        }
        Ok(())
    }
}

/// A RAR set, read in one pass on a thread of its own: rars reads a volume set only from
/// start to end, into writers it owns.
struct RarSet {
    /// Every volume, first to last, until the pass starts.
    volumes: Vec<rars::Archive>,
    /// The wanted members' names as the headers hold them, and their declared sizes, by
    /// [`Member::index`].
    wanted: Vec<(Vec<u8>, u64)>,
    pass: Option<Receiver<Pass>>,
    /// The member the pass has reached.
    at: Option<Vec<u8>>,
}

enum Pass {
    Member(Vec<u8>),
    Bytes(Vec<u8>),
    End(Result<(), rars::Error>),
}

impl RarSet {
    /// Members are asked for in the order of the set.
    fn extract(&mut self, index: usize, out: &mut dyn io::Write) -> Result<(), Extract> {
        let pass = match self.pass.take() {
            Some(pass) => pass,
            None => self.start().map_err(Extract::CannotRead)?,
        };
        let Some((name, bytes)) = self.wanted.get(index) else {
            return Err(Extract::Unread(
                "a file is missing from the archive".to_owned(),
            ));
        };
        let mut out = Declared::new(*bytes, out);
        loop {
            // The thread ends without an `End` only by a panic.
            let Ok(next) = pass.recv() else {
                return Err(Extract::Unread("the archive's reader stopped".to_owned()));
            };
            match next {
                Pass::Bytes(bytes) if self.at.as_ref() == Some(name) => {
                    out.write(&bytes)?;
                }
                Pass::Bytes(_) => {}
                Pass::Member(next) => {
                    let done = self.at.as_ref() == Some(name);
                    self.at = Some(next);
                    if done {
                        break;
                    }
                }
                Pass::End(Err(error)) => return Err(Extract::rar(&error)),
                Pass::End(Ok(())) if self.at.as_ref() == Some(name) => return out.finish(),
                Pass::End(Ok(())) => {
                    return Err(Extract::Unread(
                        "a file is missing from the archive".to_owned(),
                    ));
                }
            }
        }
        self.pass = Some(pass);
        out.finish()
    }

    /// The thread ends with the set: dropping the receiver fails its next send.
    fn start(&mut self) -> io::Result<Receiver<Pass>> {
        let (send, receive) = sync_channel(4);
        let volumes = std::mem::take(&mut self.volumes);
        let names: Vec<_> = self.wanted.iter().map(|(name, _)| name.clone()).collect();
        std::thread::Builder::new()
            .name("unpack-rar".to_owned())
            .spawn(move || {
                let ended = read_set(&volumes, &names, &send);
                // Nobody is left to tell once the set is dropped.
                drop(send.send(Pass::End(ended)));
            })?;
        Ok(receive)
    }
}

/// Reads the set up to the end of its last wanted member. The others are read and dropped,
/// and damage in them is passed over.
fn read_set(
    volumes: &[rars::Archive],
    names: &[Vec<u8>],
    send: &SyncSender<Pass>,
) -> Result<(), rars::Error> {
    let declared = total(
        rars::volume_members(volumes)?
            .iter()
            .map(|member| member.meta.unpacked_size),
    );
    let damaged = |member: &rars::ArchiveMember, _: &rars::Error| {
        Ok(if names.contains(&member.meta.name) {
            rars::ExtractionErrorAction::Abort
        } else {
            rars::ExtractionErrorAction::Continue
        })
    };
    let options = rar_limits()
        .with_max_total_output_bytes(declared)
        .with_member_error_handler(&damaged);
    let mut left = names.len();
    let mut finished = false;
    let read = rars::extract_volumes_to_with_options(volumes, options, |meta| {
        if left == 0 {
            finished = true;
            return Err(rars::Error::Cancelled);
        }
        if meta.is_directory || !names.contains(&meta.name) {
            return Ok(Box::new(io::sink()));
        }
        left -= 1;
        send.send(Pass::Member(meta.name.clone()))
            .map_err(|_| rars::Error::Cancelled)?;
        Ok(Box::new(Sender(send.clone())))
    });
    if finished { Ok(()) } else { read }
}

struct Sender(SyncSender<Pass>);

impl io::Write for Sender {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .send(Pass::Bytes(bytes.to_vec()))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// rars leaves every limit off unless asked. The output limit is each set's own, what its
/// headers declare; the space check bounds that. [`read_volume`] limits the headers. The filter
/// programs a RAR 3 archive can carry stay off.
fn rar_limits() -> rars::ArchiveReadOptions<'static> {
    rars::ArchiveReadOptions::new()
        .with_max_header_bytes(64 << 20)
        .with_max_rar50_dictionary_bytes(256 << 20)
        .with_max_reader_workspace_bytes(512 << 20)
        .with_rar3_vm_programs(false)
}

/// `Ok(None)` for a later volume of a set, which its first volume reads.
fn open_rar(path: &Path, entries: &mut Entries) -> Result<Option<Set>, Extract> {
    let first = read_volume(path, entries)?;
    let named_first = volume_name::parse(path).is_none_or(|name| name.index == Some(0));
    if !first.is_first_volume().unwrap_or(named_first) {
        return Ok(None);
    }
    entries.take(&first)?;
    let volumes = with_later_volumes(path, first, entries)?;
    let mut members = Vec::new();
    let mut programs = Programs::default();
    let mut folders = Folders::default();
    let mut bad_name = None;
    let mut decodes = 0u64;
    let mut kept = Vec::new();
    for member in rars::volume_members(&volumes).map_err(|error| Extract::rar(&error))? {
        let meta = member.meta;
        decodes = decodes.saturating_add(meta.unpacked_size);
        let name = match String::from_utf8(meta.name.clone()) {
            Ok(name) => name,
            // A RAR 4 name in the code page of the computer that made it.
            Err(_) => LegacyNameEncoding::Cp437
                .decode(&meta.name)
                .unwrap_or_else(|_| String::from_utf8_lossy(&meta.name).into_owned()),
        };
        if !meta.is_directory {
            programs.look_at(&name);
        }
        if let Err(why) = folders.look_at(&name, meta.is_directory, entries.most) {
            bad_name.get_or_insert(why);
            continue;
        }
        if meta.is_directory || meta.is_redirection || !wanted(&name) {
            continue;
        }
        // `\` separates folders in names written on Windows.
        let path = match below_unpack_folder(Path::new(&name.replace('\\', "/")), &name) {
            Ok(path) => path,
            Err(why) => {
                bad_name.get_or_insert(why);
                continue;
            }
        };
        members.push(Member {
            index: kept.len(),
            name,
            path,
            bytes: meta.unpacked_size,
            encrypted: meta.is_encrypted,
        });
        kept.push((meta.name, meta.unpacked_size));
    }
    if let Err(why) = entries.take_folders(&folders) {
        bad_name.get_or_insert(why);
    }
    Ok(Some(Set {
        reader: Reader::Rar(RarSet {
            volumes,
            wanted: kept,
            pass: None,
            at: None,
        }),
        members,
        programs,
        bad_name,
        decodes,
    }))
}

/// Counts nothing: a later volume is also read on its own, to find that it is one.
fn read_volume(path: &Path, entries: &Entries) -> Result<rars::Archive, Extract> {
    let most = entries.headers.saturating_add(VOLUME_HEADERS);
    let limits = rar_limits().with_max_header_count(most);
    rars::ArchiveReader::read_path_with_options(path, limits).map_err(|error| {
        match error.root_cause() {
            rars::Error::HeaderCountLimitExceeded { .. } => Extract::Unread(entries.too_many()),
            _ => Extract::rar(&error),
        }
    })
}

/// The set `first` begins, its later volumes found beside it by name.
fn with_later_volumes(
    path: &Path,
    first: rars::Archive,
    entries: &mut Entries,
) -> Result<Vec<rars::Archive>, Extract> {
    let mut volumes = vec![first];
    while let Some(last) = volumes.last() {
        let more = last.has_next_volume();
        if more == Some(false) || !last.is_volume() {
            break;
        }
        // Old volumes do not say whether another follows; a member cut by the end does.
        let more = more == Some(true)
            || (last.member_refs().last()).is_some_and(|member| member.is_split_after());
        let index = volumes.len();
        let next = match volume_name::part_width(path) {
            Some(width) => volume_name::part_style(path, index, width),
            None => volume_name::old_style(path, index),
        };
        let next = next.filter(|next| more || next.exists());
        if let (Some(next), Some(folder)) = (&next, path.parent())
            && confined::leads_outside(folder, next)
        {
            return Err(Extract::Unread(format!(
                "volume {} of the set is a symlink out of its folder",
                index + 1
            )));
        }
        match next {
            Some(next) => match read_volume(&next, entries) {
                Err(Extract::CannotRead(error)) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(missing(index));
                }
                volume => {
                    let volume = volume?;
                    entries.take(&volume)?;
                    volumes.push(volume);
                }
            },
            None if more => return Err(missing(index)),
            None => break,
        }
    }
    Ok(volumes)
}

fn missing(index: usize) -> Extract {
    Extract::Unread(format!("volume {} of the set is missing", index + 1))
}

/// `path` if it is plain names only, each one a filesystem takes. `name` is the member's, for
/// the reason.
fn below_unpack_folder(path: &Path, name: &str) -> Result<PathBuf, String> {
    let mut below = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(part) if part.len() > MAX_NAME => {
                return Err(format!("{}: its name is too long", clipped(name)));
            }
            Component::Normal(part) => below.push(part),
            Component::CurDir => {}
            _ => return Err(outside(name)),
        }
    }
    if below.as_os_str().is_empty() || name.contains('\0') {
        return Err(outside(name));
    }
    Ok(below)
}

fn outside(name: &str) -> String {
    format!(
        "{} would be written outside the unpack folder",
        clipped(name)
    )
}

/// A name in an archive can be 64 KB long.
fn clipped(name: &str) -> String {
    match name.char_indices().nth(MAX_NAME) {
        Some((end, _)) => format!("{}...", &name[..end]),
        None => name.to_owned(),
    }
}

fn open_zip(path: &Path, entries: &mut Entries) -> Result<Set, Extract> {
    let mut file = File::open(path).map_err(Extract::reading)?;
    let zip64 = zip64_entries(&mut file).map_err(Extract::reading)?;
    if zip64.is_some_and(|stated| stated > entries.left) {
        return Err(Extract::Unread(entries.too_many()));
    }
    let archive_offset = match zip64 {
        // The crate then reads only the records counted here, and searches for no other.
        Some(_) => ArchiveOffset::Known(0),
        None => ArchiveOffset::Detect,
    };
    let config = zip::read::Config { archive_offset };
    let mut archive =
        zip::ZipArchive::with_config(config, BufReader::new(file)).map_err(Extract::zip)?;
    entries.left = (entries.left.checked_sub(archive.len() as u64))
        .ok_or_else(|| Extract::Unread(entries.too_many()))?;
    let mut members = Vec::new();
    let mut programs = Programs::default();
    let mut folders = Folders::default();
    let mut bad_name = None;
    for index in 0..archive.len() {
        let member = archive.by_index_raw(index).map_err(Extract::zip)?;
        let name = member
            .name()
            .map_err(|error| Extract::Unread(error.to_string()))?
            .into_owned();
        if !member.is_dir() {
            programs.look_at(&name);
        }
        if let Err(why) = folders.look_at(&name, member.is_dir(), entries.most) {
            bad_name.get_or_insert(why);
            continue;
        }
        if member.is_dir() || !wanted(&name) {
            continue;
        }
        let path = (member.enclosed_name().ok_or_else(|| outside(&name)))
            .and_then(|path| below_unpack_folder(&path, &name));
        let path = match path {
            Ok(path) => path,
            Err(why) => {
                bad_name.get_or_insert(why);
                continue;
            }
        };
        members.push(Member {
            index,
            name,
            path,
            bytes: member.size(),
            encrypted: member.encrypted(),
        });
    }
    if let Err(why) = entries.take_folders(&folders) {
        bad_name.get_or_insert(why);
    }
    Ok(Set {
        reader: Reader::Zip(Box::new(archive)),
        decodes: total(members.iter().map(|member| member.bytes)),
        members,
        programs,
        bad_name,
    })
}

/// The most entries a zip64 end record of the file states, read before the crate opens it: the
/// crate holds every entry in memory. `None` without such a record; the older end record
/// states 65,535 at most. A locator, 20 bytes before the end record, says where the zip64 one is.
fn zip64_entries(file: &mut File) -> io::Result<Option<u64>> {
    /// The end record is 22 bytes and a comment of at most 64 KiB.
    const TAIL: u64 = 20 + 22 + (1 << 16);
    let length = file.metadata()?.len();
    let mut tail = Vec::new();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL)))?;
    file.read_to_end(&mut tail)?;
    let mut most = None;
    for locator in tail.windows(16).filter(|at| at.starts_with(b"PK\x06\x07")) {
        let mut record = [0; 40];
        file.seek(SeekFrom::Start(number_at(locator, 8)))?;
        match file.read_exact(&mut record) {
            Ok(()) if record.starts_with(b"PK\x06\x06") => {
                most = most.max(Some(number_at(&record, 32)));
            }
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
            Err(error) => return Err(error),
        }
    }
    file.rewind()?;
    Ok(most)
}

fn number_at(bytes: &[u8], at: usize) -> u64 {
    let eight = bytes[at..].first_chunk().copied();
    u64::from_le_bytes(eight.unwrap_or_default())
}

/// The same words for every encrypted archive, after its name.
const ENCRYPTED: &str = "encrypted archive";

/// Words a person can act on; the crate's own say what is wrong but not what follows.
fn rar_reason(error: &rars::Error) -> String {
    use rars::ErrorKind as Kind;
    let cause = error.root_cause();
    match cause.kind() {
        // Built without decryption, the one feature it can miss.
        _ if matches!(cause, rars::Error::FeatureDisabled { .. }) => ENCRYPTED.to_owned(),
        Kind::PasswordRequired | Kind::BadPassword => ENCRYPTED.to_owned(),
        Kind::UnsupportedFeature | Kind::ResourceLimit => {
            format!("{cause}, which Bowerbird cannot unpack")
        }
        Kind::ChecksumMismatch => "the archive's checksum does not match".to_owned(),
        Kind::InvalidArchive => format!("the archive is damaged: {cause}"),
        _ => cause.to_string(),
    }
}

fn cannot_read_at(path: &Path, error: &io::Error) -> OperationError {
    OperationError::new(
        ErrorKind::Unavailable,
        cannot_read(&format_args!("reading {}: {error}", path.display())),
    )
}

fn unavailable(doing: &str, path: &Path, error: &io::Error) -> OperationError {
    OperationError {
        file_fault: Some(FileFault::from(error)),
        ..OperationError::new(
            ErrorKind::Unavailable,
            format!("{doing} {}: {error}", path.display()),
        )
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Archives made to break the rules here.
#[cfg(test)]
#[path = "../hostile/unpack.rs"]
mod hostile;

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) const LIMITS: UnpackLimits = UnpackLimits {
        entries: 10_000,
        unpacked: Percent::whole(200),
        refuse_programs: true,
        refuse_disc_images: true,
    };

    /// The video member of every RAR fixture.
    pub(super) const VIDEO: &[u8] = &[0; 2048];
    pub(super) const RAR: &[u8] = include_bytes!("../../tests/fixtures/process/rar/film.rar");
    const VOLUMES: [&[u8]; 3] = [
        include_bytes!("../../tests/fixtures/process/rar/volumes/1.rar"),
        include_bytes!("../../tests/fixtures/process/rar/volumes/2.rar"),
        include_bytes!("../../tests/fixtures/process/rar/volumes/3.rar"),
    ];

    pub(super) fn zip_of(members: &[(&str, &[u8])]) -> Vec<u8> {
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
    pub(super) type Download = Vec<(String, Vec<u8>)>;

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

    pub(super) fn lay_out(dir: &Path, download: &Download) -> Vec<DownloadFile> {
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
        let unpacked = unpack(unpacked_into.path(), &files, LIMITS, create).unwrap();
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
        let damaged = "film.rar: Film.2021.mkv: the archive's checksum does not match";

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
                    &["film-subs.rar: Film.2021.mkv: the archive's checksum does not match"],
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
        let unpacked = unpack(&into, &files, LIMITS, create).unwrap();
        assert!(unpacked.made.is_empty());
        assert_eq!(unpacked.unread.len(), 1);
    }

    /// A file on a disk that takes 1,000 bytes more for it, and refuses the write past them or,
    /// `at_sync`, takes every write and refuses the sync.
    struct Full {
        file: File,
        left: Option<usize>,
        at_sync: bool,
    }

    impl Full {
        fn create(path: &Path, at_sync: bool) -> io::Result<Box<dyn Output>> {
            Ok(Box::new(Self {
                file: File::create_new(path)?,
                left: Some(1000),
                at_sync,
            }))
        }
    }

    impl io::Write for Full {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.left = self.left.and_then(|left| left.checked_sub(bytes.len()));
            if self.left.is_none() && !self.at_sync {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.file.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.file.flush()
        }
    }

    impl Output for Full {
        fn sync(&mut self) -> io::Result<()> {
            (self.left.map(drop)).ok_or_else(|| io::ErrorKind::StorageFull.into())
        }
    }

    /// The disk says it is full, never a number read before. The room an archive in an archive
    /// asks for has the outer one's files in it, which are removed before the next try.
    #[test]
    fn no_room_says_what_the_whole_run_needs() {
        let seeding = tempfile::tempdir().unwrap();
        let zip = |bytes: usize| zip_of(&[("film.mkv", &vec![0; bytes])]);
        let (fits, inner) = (zip(1000), zip(1001));
        let outer = zip_of(&[("film.zip", &inner)]);
        let held = inner.len() as u64;
        let at_write: Create = |path| Full::create(path, false);
        let at_sync: Create = |path| Full::create(path, true);
        for (name, bytes, needs) in [
            ("fits.zip", &fits, None),
            ("flat.zip", &inner, Some(1001)),
            ("nested.zip", &outer, Some(held + 1001)),
        ] {
            let files = lay_out(seeding.path(), &vec![(name.to_owned(), bytes.clone())]);
            for (when, create) in [("write", at_write), ("sync", at_sync)] {
                let into = tempfile::tempdir().unwrap();
                let into = into.path().join("unpack");
                match (unpack(&into, &files, LIMITS, create), needs) {
                    (Err(Stopped::NoRoom { needs: said }), Some(needs)) => {
                        assert_eq!(said, needs, "{name}, full at the {when}");
                    }
                    (Ok(unpacked), None) => assert_eq!(unpacked.made.len(), 1, "{name}"),
                    (other, _) => panic!("{name}, full at the {when}: {other:?}"),
                }
            }
        }
    }

    /// The engine tells a read-only Media path by it.
    #[test]
    fn an_unpack_the_disk_refuses_says_what_the_disk_said() {
        let seeding = tempfile::tempdir().unwrap();
        let film = zip_of(&[("film.mkv", b"film")]);
        let files = lay_out(seeding.path(), &vec![("film.zip".to_owned(), film)]);
        let refused: Create = |_| Err(io::ErrorKind::ReadOnlyFilesystem.into());
        let into = tempfile::tempdir().unwrap();
        let unpacked = unpack(&into.path().join("unpack"), &files, LIMITS, refused);
        let Err(Stopped::Failed(error)) = unpacked else {
            panic!("{unpacked:?}");
        };
        assert_eq!(error.file_fault, Some(FileFault::ReadOnly), "{error}");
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
            let Err(Stopped::Failed(error)) =
                unpack(into.path(), std::slice::from_ref(file), LIMITS, create)
            else {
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
        let Ok(unpacked) = unpack(into.path(), &cut_short, LIMITS, create) else {
            panic!("a zip cut short is the release's");
        };
        assert_eq!(unpacked.unread.len(), 1, "a zip cut short is left unread");
    }

    /// A member past `u32::MAX`, which RAR 4 holds only in its `LHD_LARGE` high words.
    const LARGE: u64 = (1 << 32) + 2048;
    /// CRC-32 of [`LARGE`] zero bytes.
    const LARGE_CRC: u32 = 0xc544_b974;

    /// The CRC-32 that zip and RAR use.
    pub(super) fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(u32::MAX, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xedb8_8320 * (crc & 1))
            })
        })
    }

    /// A RAR 4 header, its CRC-16 (CRC-32's low half) filled in.
    pub(super) fn rar4_block(kind: u8, flags: u16, fields: &[u8]) -> Vec<u8> {
        let size = u16::try_from(7 + fields.len()).unwrap();
        let mut block = vec![0, 0, kind];
        block.extend(flags.to_le_bytes());
        block.extend(size.to_le_bytes());
        block.extend(fields);
        let crc = crc32(&block[2..]) as u16;
        block[..2].copy_from_slice(&crc.to_le_bytes());
        block
    }

    /// A stored RAR 4 archive of these members; a damaged one has a wrong CRC.
    pub(super) fn rar4_of(members: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut archive = b"Rar!\x1a\x07\x00".to_vec();
        archive.extend(rar4_block(0x73, 0, &[0; 6]));
        for (name, bytes, damaged) in members {
            let size = u32::try_from(bytes.len()).unwrap().to_le_bytes();
            let mut file = Vec::new();
            file.extend(size); // packed
            file.extend(size); // unpacked
            file.push(3); // Unix
            file.extend((crc32(bytes) ^ u32::from(*damaged)).to_le_bytes());
            file.extend([0; 4]); // DOS time
            file.push(29); // unpack version
            file.push(0x30); // stored
            file.extend(u16::try_from(name.len()).unwrap().to_le_bytes());
            file.extend(0o100_644u32.to_le_bytes());
            file.extend(name.as_bytes());
            archive.extend(rar4_block(0x74, 0x8000, &file));
            archive.extend(*bytes);
        }
        archive.extend(rar4_block(0x7b, 0x4000, &[]));
        archive
    }

    /// A stored zip whose central directory declares `declared` bytes for each member.
    pub(super) fn zip_declaring(members: &[(&str, u64)]) -> Vec<u8> {
        let data = b"abcd";
        let crc = crc32(data);
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for (name, declared) in members {
            let offset = out.len() as u32;
            let mut both = Vec::new();
            both.extend(45u16.to_le_bytes());
            both.extend([0; 8]); // flags, stored, time, date
            both.extend(crc.to_le_bytes());
            both.extend(4u32.to_le_bytes());
            both.extend(u32::MAX.to_le_bytes());
            both.extend((name.len() as u16).to_le_bytes());
            both.extend(12u16.to_le_bytes());
            let mut extra = vec![1, 0, 8, 0];
            extra.extend(declared.to_le_bytes());
            out.extend(b"PK\x03\x04");
            out.extend(&both);
            out.extend(name.as_bytes());
            out.extend(&extra);
            out.extend(data);
            central.extend(b"PK\x01\x02");
            central.extend(45u16.to_le_bytes());
            central.extend(&both);
            central.extend([0; 10]);
            central.extend(offset.to_le_bytes());
            central.extend(name.as_bytes());
            central.extend(&extra);
        }
        let start = out.len() as u32;
        out.extend(&central);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend((members.len() as u16).to_le_bytes());
        out.extend((members.len() as u16).to_le_bytes());
        out.extend((central.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn a_hostile_archive_is_left_unread() {
        let long = format!("{}.mkv", "a".repeat(300));
        let zeros = vec![0u8; 64 << 20];
        let huge = "film.zip: says it holds ";
        for (label, zip, reason) in [
            ("one huge", zip_declaring(&[("a.mkv", 1 << 60)]), huge),
            (
                "sizes past u64 together",
                zip_declaring(&[("a.mkv", 1 << 63), ("b.mkv", 1 << 63)]),
                huge,
            ),
            ("64 MiB from 65 KB", zip_of(&[("a.mkv", &zeros)]), huge),
            (
                "64 MiB from 65 KB, one level down",
                zip_of(&[("a.zip", &zip_of(&[("a.mkv", &zeros)]))]),
                "a.zip: says it holds ",
            ),
            (
                "shorter than it says",
                zip_declaring(&[("a.mkv", 10 << 20)]),
                "film.zip: a.mkv: the archive is shorter than its header says",
            ),
            (
                "a name too long",
                zip_of(&[(&long, b"abcd")]),
                &format!(
                    "film.zip: {}...: its name is too long",
                    "a".repeat(MAX_NAME)
                ),
            ),
            (
                "a file and a folder of one name",
                zip_of(&[("a.mkv", b"abcd"), ("a.mkv/b.mkv", b"abcd")]),
                "film.zip: a.mkv/b.mkv: ",
            ),
            (
                "a name that leaves the folder",
                rar4_of(&[("..\\a.mkv", b"abcd", false)]),
                "film.rar: ",
            ),
        ] {
            let name = if zip.starts_with(b"Rar!") {
                "film.rar"
            } else {
                "film.zip"
            };
            let (ran, _) = run(vec![(name.to_owned(), zip)]);
            assert!(ran.made.is_empty(), "{label}: {ran:?}");
            assert_eq!(ran.unread.len(), 1, "{label}");
            assert!(ran.unread[0].starts_with(reason), "{label}: {ran:?}");
        }
    }

    #[test]
    fn both_levels_share_one_limit() {
        let dir = tempfile::tempdir().unwrap();
        let files = lay_out(dir.path(), &vec![("film.rar".to_owned(), RAR.to_vec())]);
        let mut left = Left {
            bytes: VIDEO.len() as u64,
            share: LIMITS.unpacked,
            entries: Entries::new(LIMITS.entries),
            refuse_programs: true,
            refuse_disc_images: true,
        };
        let first = unpack_level(&dir.path().join("a"), &files, &mut left, create).unwrap();
        assert_eq!((first.made.len(), left.bytes), (1, 0), "takes what is left");
        let second = unpack_level(&dir.path().join("b"), &files, &mut left, create).unwrap();
        assert_eq!(
            (second.made.len(), second.unread.len()),
            (0, 1),
            "none left"
        );
    }

    #[test]
    fn one_pass_places_each_video_of_a_rar_set() {
        let nfo = |damaged| ("film.nfo", &b"about"[..], damaged);
        let first = ("Show.S01E01.mkv", VIDEO, false);
        let second = |damaged| ("Show.S01E02.mkv", VIDEO, damaged);
        let run = |members: &[_]| run(vec![("show.rar".to_owned(), rar4_of(members))]).0;
        let both = ["Show.S01E01.mkv", "Show.S01E02.mkv"];
        assert_eq!(
            run(&[nfo(true), first, nfo(true), second(false), nfo(true)]),
            ran(&both, &[]),
            "damage outside the videos"
        );
        assert_eq!(
            run(&[first, second(true)]),
            ran(
                &[],
                &["show.rar: Show.S01E02.mkv: the archive's checksum does not match"]
            ),
            "a damaged second video keeps nothing of the set"
        );
        assert_eq!(
            run(&[first, ("../Show.S01E02.mkv", VIDEO, false)]),
            ran(
                &[],
                &["show.rar: ../Show.S01E02.mkv would be written outside the unpack folder"]
            ),
            "a name that leaves the folder"
        );
    }

    #[test]
    fn a_later_volume_linked_from_outside_its_folder_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("film");
        std::fs::create_dir_all(&folder).unwrap();
        let first = folder.join("film.part1.rar");
        std::fs::write(&first, VOLUMES[0]).unwrap();
        for (index, bytes) in VOLUMES.iter().enumerate().skip(1) {
            let name = format!("film.part{}.rar", index + 1);
            std::fs::write(dir.path().join(&name), bytes).unwrap();
            std::os::unix::fs::symlink(dir.path().join(&name), folder.join(&name)).unwrap();
        }
        assert!(matches!(
            open_rar(&first, &mut Entries::new(LIMITS.entries)),
            Err(Extract::Unread(why)) if why == "volume 2 of the set is a symlink out of its folder"
        ));
    }

    #[test]
    fn a_full_disk_is_not_the_rars_fault() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.rar");
        std::fs::write(&path, RAR).unwrap();
        let Ok(Some(mut set)) = open_rar(&path, &mut Entries::new(LIMITS.entries)) else {
            panic!("not opened");
        };
        let mut full = [0u8; 10];
        assert!(
            matches!(
                set.reader.extract(0, &mut &mut full[..]),
                Err(Extract::Io(_))
            ),
            "a write error is the unpack folder's"
        );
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
        let mut block = crc32(&sized).to_le_bytes().to_vec();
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
            let Ok(Some(mut set)) = open_rar(&path, &mut Entries::new(LIMITS.entries)) else {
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
        let crc = crc32(&volume[header + 2..header + size]) as u16;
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
        let crc = crc32(&archive[body..end]);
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
            let unpacked = unpack(into.path(), &files, LIMITS, create).unwrap();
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
}
