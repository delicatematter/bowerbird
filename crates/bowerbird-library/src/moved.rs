//! A recorded file a tidy script moved or renamed: the scan finds it again and its record
//! follows it. Following runs before any Media path's walk, so a moved file is
//! never marked gone or adopted again, and shows that its Media path is loaded.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bowerbird_core::confined;
use bowerbird_core::id::{MediaFileId, MediaPathId};
use bowerbird_core::plugin::ContainerReader;
use bowerbird_core::plugin::Parser as _;
use bowerbird_core::store::{Store, StoreError};
use bowerbird_core::title::comparable;
use bowerbird_core::{ErrorKind, EventBus, Library, LibraryPath, OperationError, Part, Title};
use bowerbird_profiles::parser::ShowParser;
use bowerbird_wants::{want, warning};
use rusqlite::Connection;

use crate::absent::{self, Absent};
use crate::episode_matcher;
use crate::film_matcher::{self, Clues, is_main_video, named_folder};
use crate::folder_id;
use crate::in_flight;
use crate::library_scan::{ReadCount, entries, season_folder};
use crate::media_file::{self, Header, MediaFile};
use crate::recognize;

/// A recorded file not at its path: live, or gone with no live file for its Parts since.
#[derive(Debug, Clone)]
struct OffPath {
    media_path_id: MediaPathId,
    path: LibraryPath,
    bytes: u64,
    /// `None` when the record has none.
    header: Option<Header>,
    /// One per Part the file holds.
    rows: Vec<MediaFileId>,
    title: Title,
    parts: Vec<Part>,
}

/// A video with no record, at any depth under its Media path.
#[derive(Debug, Clone)]
struct Unrecorded {
    media_path_id: MediaPathId,
    path: LibraryPath,
    bytes: u64,
    /// Read only for a size some file off its path has; `None` when it gives none.
    header: Option<Header>,
    read: bool,
}

/// One Media path as following sees it.
struct Present {
    root: PathBuf,
    /// Every path with a row, gone and replaced ones too: never unrecorded.
    recorded: HashSet<LibraryPath>,
    /// Listed once, at its first need.
    listed: bool,
}

/// A file off its path and the unrecorded video it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pair {
    off_path: usize,
    unrecorded: usize,
}

/// What following settled, before any Media path's walk.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    /// How many files moved, by the Media path they left.
    pub(crate) moved: BTreeMap<MediaPathId, u32>,
    /// By Media path, unrecorded videos that fit a record of a Media path that is not loaded:
    /// not adopted until `confirm_gone`, so a file moved out of it is never recorded twice.
    pub(crate) awaiting_confirm: BTreeMap<MediaPathId, HashSet<LibraryPath>>,
}

/// Matches the files of `scanned` off their paths with unrecorded videos and moves each record to
/// its new path: the file's own Media path first, then the others while any is unmatched.
/// A Media path that overlaps, or whose folder does not read, takes no part. Without
/// `confirm_gone`, one that reads and holds none of its files is only matched with itself, until
/// a file found there shows it is loaded.
#[allow(clippy::too_many_arguments, reason = "one scan's parts, passed once")]
pub(crate) async fn follow(
    store: &Store,
    bus: &EventBus,
    reader: &dyn ContainerReader,
    reads: &ReadCount,
    library: &Library,
    scanned: &BTreeSet<MediaPathId>,
    left_out: &BTreeSet<MediaPathId>,
    confirm_gone: bool,
) -> Result<Followed, OperationError> {
    let roots: Vec<(MediaPathId, PathBuf)> = library
        .media_paths
        .iter()
        .filter(|media_path| !left_out.contains(&media_path.id))
        .map(|media_path| (media_path.id.clone(), media_path.path.clone()))
        .collect();
    let ids: Vec<MediaPathId> = roots.iter().map(|(id, _)| id.clone()).collect();
    let scanned = scanned.clone();
    let loaded = store
        .call(move |connection| {
            let mut loaded = Vec::new();
            for id in &ids {
                let recorded = media_file::known_paths(connection, id)?;
                let live = media_file::live_paths(connection, id)?;
                let followable = if scanned.contains(id) {
                    media_file::followable(connection, id)?
                } else {
                    Vec::new()
                };
                loaded.push((recorded, live, followable, scanned.contains(id)));
            }
            Ok(loaded)
        })
        .await?;
    let (mut present, lost, mut not_loaded) = tokio::task::spawn_blocking(move || {
        let mut present = BTreeMap::new();
        let mut lost = Vec::new();
        let mut not_loaded = BTreeSet::new();
        for ((id, root), (recorded, live, followable, own)) in roots.into_iter().zip(loaded) {
            match absent::absent(&root, &live, 0) {
                None => {}
                Some(Absent::NoneFound { .. }) if own && confirm_gone => {}
                Some(Absent::NoneFound { .. }) => {
                    not_loaded.insert(id.clone());
                }
                Some(_) => continue,
            }
            lost.extend(
                followable
                    .into_iter()
                    .filter(|row| not_found(&root.join(row.path.as_str()))),
            );
            present.insert(
                id,
                Present {
                    root,
                    recorded,
                    listed: false,
                },
            );
        }
        (present, lost, not_loaded)
    })
    .await
    .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
    if lost.is_empty() && not_loaded.is_empty() {
        return Ok(Followed::default());
    }
    let asked = not_loaded.clone();
    let (off_path, mut refused) = store
        .call(move |connection| {
            let mut fits_refused = Vec::new();
            for id in &asked {
                fits_refused.extend(media_file::followable(connection, id)?);
            }
            Ok((
                off_path(connection, lost)?,
                off_path(connection, fits_refused)?,
            ))
        })
        .await?;
    if off_path.is_empty() && refused.is_empty() {
        return Ok(Followed::default());
    }
    let mut unrecorded: Vec<Unrecorded> = Vec::new();
    // The file's own Media path.
    let own: BTreeSet<MediaPathId> = off_path.iter().map(|m| m.media_path_id.clone()).collect();
    for id in &own {
        unrecorded.extend(list(&mut present, id, reads).await?);
    }
    read_headers(reader, &present, &off_path, &mut unrecorded).await;
    let first = settle(&off_path, &unrecorded, |m, c| {
        off_path[m].media_path_id == unrecorded[c].media_path_id
    });
    let mut pairs = first.pairs;
    // One of its files is there after all.
    for pair in &pairs {
        not_loaded.remove(&off_path[pair.off_path].media_path_id);
    }
    refused.retain(|record| not_loaded.contains(&record.media_path_id));
    // The others, only for files nothing in their own Media path fit, or a refused one's.
    if first.fitted_off_path.contains(&false) || !refused.is_empty() {
        for id in present.keys().cloned().collect::<Vec<_>>() {
            unrecorded.extend(list(&mut present, &id, reads).await?);
        }
        let open = |m: usize| {
            !first.fitted_off_path[m] && !not_loaded.contains(&off_path[m].media_path_id)
        };
        let unfit: Vec<OffPath> = (0..off_path.len())
            .filter(|&m| open(m))
            .map(|m| off_path[m].clone())
            .collect();
        read_headers(reader, &present, &unfit, &mut unrecorded).await;
        let tried = first.fitted_unrecorded.len();
        let free = |c: usize| {
            (c >= tried || !first.fitted_unrecorded[c])
                && !not_loaded.contains(&unrecorded[c].media_path_id)
        };
        let second = settle(&off_path, &unrecorded, |m, c| {
            off_path[m].media_path_id != unrecorded[c].media_path_id && open(m) && free(c)
        });
        pairs.extend(second.pairs);
    }
    read_headers(reader, &present, &refused, &mut unrecorded).await;
    let paired: HashSet<usize> = pairs.iter().map(|pair| pair.unrecorded).collect();
    let mut awaiting_confirm: BTreeMap<MediaPathId, HashSet<LibraryPath>> = BTreeMap::new();
    for (c, video) in unrecorded.iter().enumerate() {
        if !paired.contains(&c) && refused.iter().any(|record| fit(record, video)) {
            awaiting_confirm
                .entry(video.media_path_id.clone())
                .or_default()
                .insert(video.path.clone());
        }
    }
    if pairs.is_empty() {
        return Ok(Followed {
            moved: BTreeMap::new(),
            awaiting_confirm,
        });
    }
    let moves: Vec<Move> = pairs
        .iter()
        .filter_map(|pair| {
            let (from, to) = (&off_path[pair.off_path], &unrecorded[pair.unrecorded]);
            Some(Move {
                rows: from.rows.clone(),
                from_root: present.get(&from.media_path_id)?.root.clone(),
                from: from.path.clone(),
                from_media_path: from.media_path_id.clone(),
                to_root: present.get(&to.media_path_id)?.root.clone(),
                to: to.path.clone(),
                to_media_path: to.media_path_id.clone(),
            })
        })
        .collect();
    let bus = bus.clone();
    let moved = store
        .call(move |connection| commit(connection, &bus, &moves))
        .await?;
    Ok(Followed {
        moved,
        awaiting_confirm,
    })
}

/// `rows`, off their paths, as one [`OffPath`] for each file.
fn off_path(connection: &Connection, rows: Vec<MediaFile>) -> Result<Vec<OffPath>, StoreError> {
    let mut by_file: BTreeMap<(MediaPathId, LibraryPath), Vec<MediaFile>> = BTreeMap::new();
    for row in rows {
        let file = (row.media_path_id.clone(), row.path.clone());
        by_file.entry(file).or_default().push(row);
    }
    let mut off_path = Vec::new();
    for ((media_path_id, path), rows) in by_file {
        let mut parts = Vec::with_capacity(rows.len());
        for row in &rows {
            parts.push(want::part(connection, &row.part_id)?);
        }
        let (Some(first), Some(part)) = (rows.first(), parts.first()) else {
            continue;
        };
        let title = want::title(connection, &part.title_id)?;
        off_path.push(OffPath {
            media_path_id,
            path,
            bytes: first.bytes,
            header: (first.header != Header::default()).then_some(first.header),
            rows: rows.iter().map(|row| row.id.clone()).collect(),
            title,
            parts,
        });
    }
    Ok(off_path)
}

/// Only `NotFound` counts: a file the process may not read is still there.
fn not_found(path: &Path) -> bool {
    fs::metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// The Media path's unrecorded videos; nothing once it was listed.
async fn list(
    present: &mut BTreeMap<MediaPathId, Present>,
    id: &MediaPathId,
    reads: &ReadCount,
) -> Result<Vec<Unrecorded>, OperationError> {
    let Some(media_path) = present.get_mut(id) else {
        return Ok(Vec::new());
    };
    if std::mem::replace(&mut media_path.listed, true) {
        return Ok(Vec::new());
    }
    let (root, reads) = (media_path.root.clone(), reads.clone());
    let found = tokio::task::spawn_blocking(move || {
        let mut found = Vec::new();
        videos(&root, "", &mut found, &reads);
        found
    })
    .await
    .map_err(|e| OperationError::new(ErrorKind::Internal, e.to_string()))?;
    let listed: Vec<Unrecorded> = found
        .into_iter()
        .filter(|(path, _)| !media_path.recorded.contains(path))
        .map(|(path, bytes)| Unrecorded {
            media_path_id: id.clone(),
            path,
            bytes,
            header: None,
            read: false,
        })
        .collect();
    Ok(listed)
}

/// Synology, QNAP and Windows; Samba's `vfs_recycle` default is a dot-folder, which
/// `entries` already hides.
const RECYCLE_BINS: [&str; 3] = ["#recycle", "@Recycle", "$RECYCLE.BIN"];

/// Every video under `dir`, at any depth, with its size. A symlinked folder is not
/// entered, so a loop of links ends. A recycle bin is not entered: a deleted file kept
/// there is gone, not moved.
fn videos(root: &Path, dir: &str, found: &mut Vec<(LibraryPath, u64)>, reads: &ReadCount) {
    let Ok(inside) = entries(root, &root.join(dir), reads) else {
        return;
    };
    for entry in inside.into_iter().filter(|entry| !entry.leads_outside) {
        let Some(name) = entry.name.to_str() else {
            continue;
        };
        let path = if dir.is_empty() {
            name.to_owned()
        } else {
            format!("{dir}/{name}")
        };
        if entry.is_dir {
            if RECYCLE_BINS
                .iter()
                .any(|bin| name.eq_ignore_ascii_case(bin))
            {
                continue;
            }
            let link = fs::symlink_metadata(root.join(&path)).is_ok_and(|m| m.is_symlink());
            if !link {
                videos(root, &path, found, reads);
            }
        } else if is_main_video(Path::new(name)) {
            found.push((LibraryPath::new(path), entry.bytes));
        }
    }
}

/// Opens each unread video whose size some of `off_path` has.
async fn read_headers(
    reader: &dyn ContainerReader,
    present: &BTreeMap<MediaPathId, Present>,
    off_path: &[OffPath],
    unrecorded: &mut [Unrecorded],
) {
    let sizes: HashSet<u64> = off_path.iter().map(|m| m.bytes).collect();
    for video in unrecorded.iter_mut() {
        if video.read || !sizes.contains(&video.bytes) {
            continue;
        }
        let Some(root) = present.get(&video.media_path_id).map(|p| &p.root) else {
            continue;
        };
        video.read = true;
        let read = recognize::read(reader, root, &video.path).await;
        video.header = match read {
            Ok(Some(container)) => {
                Some(Header::from(&container)).filter(|header| *header != Header::default())
            }
            Ok(None) | Err(_) => None,
        };
    }
}

/// What one round settled.
#[derive(Debug, Default)]
struct Settled {
    pairs: Vec<Pair>,
    /// Which files off their paths any unrecorded video fit, matched or not.
    fitted_off_path: Vec<bool>,
    fitted_unrecorded: Vec<bool>,
}

/// Matches each file off its path with the one unrecorded video it is, where `allowed` lets them meet.
/// Several fitting on either side: the name decides, else none follows.
fn settle(
    off_path: &[OffPath],
    unrecorded: &[Unrecorded],
    allowed: impl Fn(usize, usize) -> bool,
) -> Settled {
    let fits: Vec<Vec<usize>> = (0..off_path.len())
        .map(|m| {
            (0..unrecorded.len())
                .filter(|&c| allowed(m, c) && fit(&off_path[m], &unrecorded[c]))
                .collect()
        })
        .collect();
    let mut fit_by: Vec<Vec<usize>> = vec![Vec::new(); unrecorded.len()];
    for (m, cs) in fits.iter().enumerate() {
        for &c in cs {
            fit_by[c].push(m);
        }
    }
    let narrow = |all: &[usize], named: &dyn Fn(usize) -> bool| -> Option<usize> {
        match all {
            [] => None,
            [one] => Some(*one),
            several => match several.iter().filter(|&&at| named(at)).collect::<Vec<_>>()[..] {
                [one] => Some(*one),
                _ => None,
            },
        }
    };
    let mut pairs = Vec::new();
    for (m, cs) in fits.iter().enumerate() {
        let Some(c) = narrow(cs, &|c| names(&off_path[m], &unrecorded[c].path)) else {
            continue;
        };
        let back = narrow(&fit_by[c], &|other| {
            names(&off_path[other], &unrecorded[c].path)
        });
        if back == Some(m) {
            pairs.push(Pair {
                off_path: m,
                unrecorded: c,
            });
        }
    }
    Settled {
        pairs,
        fitted_off_path: fits.iter().map(|cs| !cs.is_empty()).collect(),
        fitted_unrecorded: fit_by.iter().map(|ms| !ms.is_empty()).collect(),
    }
}

/// The same file: the same size, and the same header wherever both have a value. Without a
/// header on either side, the size proves little, so the name must give the same Title
/// and Parts.
fn fit(file: &OffPath, video: &Unrecorded) -> bool {
    if file.bytes != video.bytes {
        return false;
    }
    let (Some(recorded), Some(read)) = (file.header, video.header) else {
        return names(file, &video.path);
    };
    let agree = |a: Option<u32>, b: Option<u32>| a.zip(b).is_none_or(|(a, b)| a == b);
    agree(recorded.running_seconds, read.running_seconds)
        && agree(recorded.width, read.width)
        && agree(recorded.height, read.height)
}

/// Whether the name at `path` gives the file's Title and every Part it holds.
fn names(recorded: &OffPath, path: &LibraryPath) -> bool {
    let mut components: Vec<&str> = path.as_str().split('/').collect();
    let Some(file) = components.pop() else {
        return false;
    };
    let title = &recorded.title;
    let same_name = |name: &str| {
        let name = comparable(name);
        std::iter::once(&title.name)
            .chain(&title.aliases)
            .any(|own| comparable(own) == name)
    };
    if !title.kind.is_show() {
        let folder = components.last().map(|folder| folder_id::read(folder).0);
        return film_matcher::identify(folder.as_deref(), file, &Clues::default())
            .is_ok_and(|film| title.year == Some(film.year) && same_name(&film.name));
    }
    let parsed = ShowParser.parse(file);
    let season = components.last().and_then(|folder| season_folder(folder));
    let Ok(named) = episode_matcher::identify(title.numbering(), season, &parsed) else {
        return false;
    };
    let mut folders = components.iter().map(|folder| {
        let (folder, _) = folder_id::read(folder);
        named_folder(&folder).map_or(folder, |(name, _)| name)
    });
    let show = parsed.titles.iter().any(|name| same_name(name)) || folders.any(|f| same_name(&f));
    show && named.len() == recorded.parts.len()
        && recorded.parts.iter().all(|part| {
            episode_matcher::numberings(part)
                .iter()
                .any(|numbering| named.contains(numbering))
        })
}

/// A record to move, with what the commit checks again under the store's lock.
struct Move {
    rows: Vec<MediaFileId>,
    from_media_path: MediaPathId,
    from_root: PathBuf,
    from: LibraryPath,
    to_media_path: MediaPathId,
    to_root: PathBuf,
    to: LibraryPath,
}

/// Moves each record whose file is still off its old path and on its new one, and whose
/// rows nothing replaced or recorded meanwhile; closes the `file_gone` Warnings this
/// answers. One transaction. A new path in flight is a placement's own file.
fn commit(
    connection: &mut Connection,
    bus: &EventBus,
    moves: &[Move],
) -> Result<BTreeMap<MediaPathId, u32>, StoreError> {
    let transaction = connection.transaction()?;
    let mut moved: BTreeMap<MediaPathId, u32> = BTreeMap::new();
    for each in moves {
        let still = !in_flight::contains(&transaction, &each.to_media_path, &each.to)?
            && not_found(&each.from_root.join(each.from.as_str()))
            && each.to_root.join(each.to.as_str()).is_file()
            && !confined::leads_outside(&each.to_root, &each.to_root.join(each.to.as_str()));
        if !still {
            continue;
        }
        let followed = media_file::follow(
            &transaction,
            &each.rows,
            (&each.from_media_path, &each.from),
            (&each.to_media_path, &each.to),
        )?;
        if followed {
            tracing::info!(from_media_path = %each.from_media_path, from = %each.from,
                to_media_path = %each.to_media_path, to = %each.to, "a moved file's record followed it");
            *moved.entry(each.from_media_path.clone()).or_default() += 1;
        }
    }
    let logged = warning::close_back(&transaction, None)?;
    transaction.commit()?;
    for event in logged {
        bus.publish(event);
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::{PartId, TitleId};
    use bowerbird_core::{Kind, PartState};

    use super::*;

    /// A moved file is looked for only among what lies inside the Media path.
    #[test]
    fn a_video_linked_from_outside_is_never_a_moved_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("films");
        fs::create_dir_all(root.join("Film")).unwrap();
        fs::write(root.join("Film/film.mkv"), b"film").unwrap();
        fs::write(dir.path().join("outside.mkv"), b"film").unwrap();
        std::os::unix::fs::symlink("../../outside.mkv", root.join("Film/out.mkv")).unwrap();
        std::os::unix::fs::symlink(dir.path(), root.join("up")).unwrap();
        let mut found = Vec::new();
        videos(&root, "", &mut found, &ReadCount::default());
        assert_eq!(found, [(LibraryPath::new("Film/film.mkv"), 4)]);
    }

    fn film(name: &str, year: u16) -> Title {
        Title {
            id: TitleId::generate(),
            ..Title::new(Kind::Film, name, Some(year))
        }
    }

    fn off_path(title: Title, path: &str, bytes: u64, header: Option<Header>) -> OffPath {
        OffPath {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(path),
            bytes,
            header,
            rows: vec![MediaFileId::generate()],
            parts: vec![Part {
                id: PartId::generate(),
                title_id: title.id.clone(),
                state: PartState::Available,
                season: None,
                number: None,
                name: None,
                release_dates: Default::default(),
                absolute: None,
                tvdb_id: None,
            }],
            title,
        }
    }

    fn unrecorded(path: &str, bytes: u64, header: Option<Header>) -> Unrecorded {
        Unrecorded {
            media_path_id: MediaPathId::new("films"),
            path: LibraryPath::new(path),
            bytes,
            header,
            read: true,
        }
    }

    const HEADER: Header = Header {
        running_seconds: Some(7200),
        width: Some(1920),
        height: Some(1080),
    };

    fn paired(off_path: &[OffPath], unrecorded: &[Unrecorded]) -> Vec<(usize, usize)> {
        let settled = settle(off_path, unrecorded, |_, _| true);
        settled
            .pairs
            .into_iter()
            .map(|pair| (pair.off_path, pair.unrecorded))
            .collect()
    }

    #[test]
    fn size_and_header_pair_and_the_name_settles_two() {
        let arrow = || {
            off_path(
                film("Arrow Lake", 2019),
                "Arrow Lake (2019)/a.mkv",
                900,
                Some(HEADER),
            )
        };
        let other = Header {
            running_seconds: Some(5400),
            ..HEADER
        };
        assert_eq!(
            paired(
                &[arrow()],
                &[unrecorded("x/renamed.mkv", 900, Some(HEADER))]
            ),
            [(0, 0)],
            "the name does not matter for one"
        );
        assert_eq!(
            paired(&[arrow()], &[unrecorded("x/renamed.mkv", 900, Some(other))]),
            [],
            "another running time is another file"
        );
        assert_eq!(
            paired(
                &[arrow()],
                &[unrecorded("x/renamed.mkv", 901, Some(HEADER))]
            ),
            [],
            "another size is another file"
        );
        let two = [
            unrecorded("one.mkv", 900, Some(HEADER)),
            unrecorded("Arrow Lake (2019)/Arrow.Lake.2019.mkv", 900, Some(HEADER)),
        ];
        assert_eq!(paired(&[arrow()], &two), [(0, 1)], "the name picks");
        let undecided = [
            unrecorded("one.mkv", 900, Some(HEADER)),
            unrecorded("two.mkv", 900, Some(HEADER)),
        ];
        assert_eq!(paired(&[arrow()], &undecided), [], "nothing pairs");
        let twins = [
            arrow(),
            off_path(
                film("Brass Kite", 2011),
                "Brass Kite (2011)/b.mkv",
                900,
                Some(HEADER),
            ),
        ];
        assert_eq!(
            paired(
                &twins,
                &[unrecorded("Brass.Kite.2011.mkv", 900, Some(HEADER))]
            ),
            [(1, 0)],
            "one video fitting two: the name picks"
        );
        assert_eq!(
            paired(&twins, &[unrecorded("c.mkv", 900, Some(HEADER))]),
            [],
        );
    }

    #[test]
    fn without_a_header_only_the_name_pairs() {
        let arrow = off_path(
            film("Arrow Lake", 2019),
            "Arrow Lake (2019)/a.avi",
            900,
            None,
        );
        assert_eq!(
            paired(
                std::slice::from_ref(&arrow),
                &[unrecorded("b.avi", 900, None)]
            ),
            []
        );
        assert_eq!(
            paired(
                &[arrow],
                &[unrecorded("Arrow Lake (2019)/b.avi", 900, Some(HEADER))]
            ),
            [(0, 0)]
        );
    }

    #[test]
    fn a_recycle_bin_holds_no_video() {
        let dir = tempfile::tempdir().unwrap();
        for folder in [
            "#recycle/Dune (2021)",
            "@Recycle",
            "$RECYCLE.BIN",
            "Dune (2021)",
        ] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(dir.path().join(folder).join("Dune.mkv"), b"x").unwrap();
        }
        let mut found = Vec::new();
        videos(dir.path(), "", &mut found, &ReadCount::default());
        assert_eq!(found, [(LibraryPath::new("Dune (2021)/Dune.mkv"), 1)]);
    }
}
