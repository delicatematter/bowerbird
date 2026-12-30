use super::tests::{
    Download, LIMITS, RAR, VIDEO, lay_out, rar4_block, rar4_of, zip_declaring, zip_of,
};
use super::*;

/// Unpacks one archive into a folder of its own and hands both to `check`. Every file made is
/// checked to be a plain one below that folder, and nothing is left beside it.
fn unpacked(name: &str, bytes: Vec<u8>, check: impl FnOnce(&Path, &Unpacked)) {
    let dir = tempfile::tempdir().unwrap();
    let into = dir.path().join("media/unpack");
    std::fs::create_dir_all(&into).unwrap();
    let files = lay_out(&dir.path().join("seed"), &vec![(name.to_owned(), bytes)]);
    let out = unpack(&into, &files, LIMITS, free_bytes).unwrap();
    let root = std::fs::canonicalize(&into).unwrap();
    for made in &out.made {
        let plain = std::fs::symlink_metadata(&made.path).unwrap().is_file();
        let real = std::fs::canonicalize(&made.path).unwrap();
        assert!(plain && real.starts_with(&root), "{made:?}");
    }
    let beside = |dir: &Path| std::fs::read_dir(dir).unwrap().count();
    let left = (beside(dir.path()), beside(&dir.path().join("media")));
    assert_eq!(left, (2, 1), "something was written beside the folder");
    check(&into, &out);
}

/// A compressed RAR 4 member that says it unpacks to `declared` bytes, with 4 bytes of data.
fn rar4_member(name: &str, declared: u32, mode: u32) -> Vec<u8> {
    let mut file = Vec::new();
    file.extend(4u32.to_le_bytes());
    file.extend(declared.to_le_bytes());
    file.extend([3, 0, 0, 0, 0, 0, 0, 0, 0, 29, 0x33]);
    file.extend((name.len() as u16).to_le_bytes());
    file.extend(mode.to_le_bytes());
    file.extend(name.as_bytes());
    let mut block = rar4_block(0x74, 0x8000, &file);
    block.extend(b"/tmp");
    block
}

/// `archive` with `member` before its own first member.
fn with_first_member(archive: &[u8], member: &[u8]) -> Vec<u8> {
    const HEADERS: usize = 7 + 13;
    [&archive[..HEADERS], member, &archive[HEADERS..]].concat()
}

#[test]
fn a_member_nobody_wants_counts_toward_the_limit() {
    let film = rar4_of(&[("Film.2021.mkv", VIDEO, false)]);
    let small = rar4_of(&[("a.nfo", b"about", false), ("Film.2021.mkv", VIDEO, false)]);
    unpacked("film.rar", small, |_, out| {
        assert_eq!((out.made.len(), out.unread.len()), (1, 0), "a small one");
    });
    let large = rar4_member("a.nfo", 64 << 20, 0o100_644);
    unpacked("film.rar", with_first_member(&film, &large), |_, out| {
        assert!(out.made.is_empty(), "{:?}", out.made);
        assert!(out.unread[0].reason.contains("says it holds"), "{out:?}");
    });
}

/// A claim up to the limit is taken at its word, and then found short.
#[test]
fn an_archive_unpacks_to_its_share_at_most() {
    const MIB: u64 = 1 << 20;
    for (share, archive, claims, refused) in [
        (200, 1, 16 * MIB, false),
        (200, 1, 16 * MIB + 1, true),
        (200, 20 * MIB, 40 * MIB, false),
        (200, 20 * MIB, 40 * MIB + 1, true),
        (100, 20 * MIB, 20 * MIB, false),
        (100, 20 * MIB, 20 * MIB + 1, true),
    ] {
        let limits = UnpackLimits {
            unpacked: Percent::whole(share),
            ..LIMITS
        };
        let dir = tempfile::tempdir().unwrap();
        let zip = zip_declaring(&[("Film.2021.mkv", claims)]);
        let mut files = lay_out(dir.path(), &vec![("film.zip".to_owned(), zip)]);
        files[0].bytes = archive;
        let out = unpack(&dir.path().join("into"), &files, limits, free_bytes).unwrap();
        let reason = &out.unread[0].reason;
        assert_eq!(
            reason.contains("says it holds"),
            refused,
            "{claims} bytes from {archive} at {share}%: {reason}"
        );
    }
}

/// A zip whose zip64 end record states `stated` entries and that lists `names`.
fn zip64_of(names: &[&str], stated: u64) -> Vec<u8> {
    let mut out = b"PK\x03\x04\x0a\0\0\0\0\0\0\0\0\0".to_vec();
    out.extend([0; 12]);
    out.extend([1, 0, 0, 0]);
    out.push(b'a');
    let start = out.len() as u64;
    for name in names {
        out.extend(b"PK\x01\x02\x0a\0\x0a\0\0\x08\0\0\0\0\0\0");
        out.extend([0; 12]);
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0; 16]);
        out.extend(name.as_bytes());
    }
    let end = out.len() as u64;
    out.extend(b"PK\x06\x06");
    out.extend(44u64.to_le_bytes());
    out.extend([45, 0, 45, 0]);
    out.extend([0; 8]);
    for number in [stated, stated, end - start, start] {
        out.extend(number.to_le_bytes());
    }
    out.extend(b"PK\x06\x07\0\0\0\0");
    out.extend(end.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([0xff; 12]);
    out.extend([0, 0]);
    out
}

/// The volumes of one RAR set. `split`: one empty file goes through all of them; else each has its
/// own.
fn rar4_volumes(set: &str, count: usize, split: bool) -> Download {
    let volume = |index: usize| {
        let last = index + 1 == count;
        let cut = u16::from(split && index > 0) | u16::from(split && !last) << 1;
        let mut archive = b"Rar!\x1a\x07\x00".to_vec();
        let first = if index == 0 { 0x0100 } else { 0 };
        archive.extend(rar4_block(0x73, 0x0011 | first, &[0; 6]));
        let mut file = vec![0; 8];
        file.push(3);
        file.extend([0; 8]);
        // Unlike in every other set, since all unpack into one folder.
        let own = if split {
            String::new()
        } else {
            index.to_string()
        };
        let name = format!("{}{own}.mkv", set.replace('/', "-"));
        file.extend([29, 0x30, u8::try_from(name.len()).unwrap(), 0]);
        file.extend(0o100_644u32.to_le_bytes());
        file.extend(name.as_bytes());
        archive.extend(rar4_block(0x74, 0x8000 | cut, &file));
        archive.extend(rar4_block(0x7b, 0x4000 | u16::from(!last), &[]));
        (format!("{set}.part{:03}.rar", index + 1), archive)
    };
    (0..count).map(volume).collect()
}

#[test]
fn all_archives_share_one_limit_of_entries() {
    let film = |name: &str| (name.to_owned(), zip_of(&[("a.txt", b"a"), ("b.txt", b"b")]));
    let zip64 = |stated| {
        let zip = zip64_of(&["a.mkv", "b.mkv"], stated);
        vec![("film.zip".to_owned(), zip)]
    };
    let padded = |headers| {
        let film = rar4_of(&[("film.mkv", VIDEO, false)]);
        let other = rar4_block(0x76, 0, &[]).repeat(headers);
        vec![("film.rar".to_owned(), with_first_member(&film, &other))]
    };
    // Each episode in a folder of its own, as a season pack has them.
    let season = |volumes| {
        (1..=24)
            .flat_map(|episode| rar4_volumes(&format!("e{episode}/film"), volumes, true))
            .collect()
    };
    let cases: [(&str, Download, u64, usize); 13] = [
        ("a zip at the limit", vec![film("a.zip")], 2, 0),
        ("a zip past it", vec![film("a.zip")], 1, 1),
        (
            "two zips at the limit",
            vec![film("a.zip"), film("b.zip")],
            4,
            0,
        ),
        ("two zips past it", vec![film("a.zip"), film("b.zip")], 3, 1),
        ("a zip64 at the limit", zip64(2), 2, 0),
        (
            "a zip64 that states more",
            zip64(LIMITS.entries + 1),
            LIMITS.entries,
            1,
        ),
        (
            "a RAR set at the limit",
            rar4_volumes("film", 2, false),
            2,
            0,
        ),
        (
            "a RAR set past it by its second volume",
            rar4_volumes("film", 2, false),
            1,
            1,
        ),
        ("a RAR of few other headers", padded(10), 1, 0),
        ("a RAR of too many", padded(30), 1, 1),
        ("a season pack by default", season(100), LIMITS.entries, 0),
        ("a file in many volumes is one", season(3), 24, 0),
        ("a file too many in them", season(3), 23, 1),
    ];
    for (label, download, entries, unread) in cases {
        let dir = tempfile::tempdir().unwrap();
        let files = lay_out(dir.path(), &download);
        let mut left = Left {
            bytes: SMALL,
            share: LIMITS.unpacked,
            entries: Entries::new(entries),
            refuse_programs: true,
            refuse_disc_images: true,
        };
        let out = unpack_level(&dir.path().join("into"), &files, &mut left, free_bytes).unwrap();
        let words = left.entries.too_many();
        let too_many = out.unread.iter().filter(|u| u.reason.ends_with(&words));
        assert_eq!(too_many.count(), unread, "{label}: {:?}", out.unread);
        assert_eq!(out.unread.len(), unread, "{label}: {:?}", out.unread);
    }
}

#[test]
fn a_disc_image_in_an_archive_is_a_program_or_a_film_by_the_limits() {
    for refuse_disc_images in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let zip = zip_of(&[("Film.2021.iso", VIDEO)]);
        let files = lay_out(dir.path(), &vec![("film.zip".to_owned(), zip)]);
        let limits = UnpackLimits {
            refuse_disc_images,
            ..LIMITS
        };
        let out = unpack(&dir.path().join("into"), &files, limits, free_bytes);
        let refused = matches!(&out, Err(Stopped::HoldsProgram { program, .. }) if program == "Film.2021.iso");
        assert_eq!(
            (refused, out.is_ok()),
            (refuse_disc_images, !refuse_disc_images)
        );
    }
}

/// Folders count toward the limit too, each once, whether the archive lists them or not.
#[test]
fn an_archive_makes_few_folders_and_none_deep() {
    let deep = |folders: usize, name: &str| format!("{}{name}", "d/".repeat(folders));
    let many =
        |files: usize| -> Vec<String> { (0..files).map(|n| format!("{n}/{n}.mkv")).collect() };
    let hundred: Vec<String> = (0..40).map(|n| deep(100, &format!("{n}.mkv"))).collect();
    let too_many = "lists too many files and folders";
    for (case, names, entries, unread) in [
        ("16 deep", vec![deep(16, "a.mkv")], 17, None),
        (
            "a folder past them",
            vec![deep(16, "a.mkv")],
            16,
            Some(too_many),
        ),
        (
            "17 deep",
            vec![deep(17, "a.mkv")],
            10_000,
            Some("more than 16 folders deep"),
        ),
        (
            "a text 17 deep",
            vec!["a.mkv".into(), deep(17, "a.txt")],
            10_000,
            Some("folders deep"),
        ),
        (
            "only a folder",
            vec!["a.mkv".into(), deep(17, "")],
            10_000,
            Some("folders deep"),
        ),
        (
            "by Windows",
            vec!["d\\".repeat(17) + "a.mkv"],
            10_000,
            Some("folders deep"),
        ),
        ("many files 100 deep", hundred, 10_000, Some("folders deep")),
        ("each in its folder", many(20), 40, None),
        ("one too many", many(20), 39, Some(too_many)),
        (
            "a listed folder is one",
            vec!["e/".into(), "e/a.mkv".into(), "e/b.mkv".into()],
            3,
            None,
        ),
        (
            "listed last",
            vec!["e/f/a.mkv".into(), "e/".into(), "e/f/".into()],
            3,
            None,
        ),
    ] {
        let members: Vec<(&str, &[u8])> = names.iter().map(|name| (&name[..], VIDEO)).collect();
        let rar: Vec<_> = members
            .iter()
            .map(|(name, bytes)| (*name, *bytes, false))
            .collect();
        // The RAR maker writes no folders.
        let folder = names.iter().any(|name| name.ends_with('/'));
        let rar = (!folder).then(|| ("film.rar", rar4_of(&rar)));
        let zip = ("film.zip", zip_with_folders(&members));
        for (name, archive) in std::iter::once(zip).chain(rar) {
            let dir = tempfile::tempdir().unwrap();
            let into = dir.path().join("into");
            let files = lay_out(&dir.path().join("seed"), &vec![(name.to_owned(), archive)]);
            let limits = UnpackLimits { entries, ..LIMITS };
            let out = unpack(&into, &files, limits, free_bytes).unwrap();
            let Some(why) = unread else {
                assert_eq!(out.unread, [], "{case}, {name}");
                continue;
            };
            assert!(
                out.made.is_empty() && !into.exists(),
                "{case}, {name}: {out:?}"
            );
            assert!(
                out.unread[0].reason.contains(why),
                "{case}, {name}: {out:?}"
            );
        }
    }
}

/// A name that ends in `/` is a folder of its own.
fn zip_with_folders(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in members {
        if name.ends_with('/') {
            writer.add_directory(*name, options).unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn no_member_name_leaves_the_folder() {
    for name in [
        "../up.mkv",
        "a/../../up.mkv",
        "/abs.mkv",
        "//abs.mkv",
        "..\\up.mkv",
        "C:\\up.mkv",
        "\\\\host\\up.mkv",
        "a/./b/../../../up.mkv",
        "nul\0.mkv",
        "new\nline.mkv",
        "\u{1b}[31mred.mkv",
        "-rf.mkv",
        "$(id).mkv",
        "~/x.mkv",
        "%2e%2e/x.mkv",
        "\u{ff0e}\u{ff0e}/x.mkv",
        "....//x.mkv",
    ] {
        unpacked("film.zip", zip64_of(&[name], 1), |_, _| {});
        unpacked("film.rar", rar4_of(&[(name, b"abcd", false)]), |_, _| {});
    }
}

#[test]
fn a_link_in_an_archive_makes_no_link() {
    let film = rar4_of(&[("dir/b.mkv", VIDEO, false)]);
    let link = rar4_member("dir", 4, 0o120_777);
    unpacked("film.rar", with_first_member(&film, &link), |_, _| {});
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    writer.add_symlink("a.mkv", "/etc/hosts", options).unwrap();
    writer.add_symlink("dir", "/tmp", options).unwrap();
    writer.start_file("dir/b.mkv", options).unwrap();
    writer.write_all(VIDEO).unwrap();
    let zip = writer.finish().unwrap().into_inner();
    unpacked("film.zip", zip, |into, _| {
        assert!(into.join("dir/b.mkv").is_file(), "in a real folder");
    });
}

/// Where the disk holds two such names apart, both are made.
#[test]
fn names_alike_never_overwrite() {
    for [one, other] in [
        ["Film.mkv", "FILM.mkv"],
        ["\u{e9}.mkv", "e\u{301}.mkv"],
        ["a/b.mkv", "A/B.mkv"],
    ] {
        let zip = zip_of(&[(one, b"first"), (other, b"other")]);
        unpacked("film.zip", zip, |_, out| {
            assert!(matches!(out.made.len(), 0 | 2), "{one}: {out:?}");
            for (made, bytes) in out.made.iter().zip([b"first", b"other"]) {
                assert_eq!(std::fs::read(&made.path).unwrap(), bytes, "{one}");
            }
        });
    }
}

#[test]
fn archives_are_opened_one_level_down_only() {
    let zip = (0..3).fold(zip_of(&[("Film.mkv", VIDEO)]), |inner, level| {
        zip_of(&[(&format!("{level}.zip"), &inner)])
    });
    unpacked("film.zip", zip, |_, out| {
        assert!(out.made.is_empty(), "{:?}", out.made);
    });
}

/// `unpacked` panics on a panic of a reader and on an error of the host.
#[test]
fn damaged_archives_end_in_a_value() {
    let text: Vec<u8> = (0..20_000u32).flat_map(|n| (n / 7).to_le_bytes()).collect();
    let compressed = include_bytes!(
        "../../tests/fixtures/process/rar/libarchive/test_read_format_rar5_compressed.rar"
    );
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as usize
    };
    for (name, whole) in [
        ("film.rar", compressed.to_vec()),
        ("film.rar", RAR.to_vec()),
        ("film.zip", zip_of(&[("a.mkv", &text)])),
    ] {
        for _ in 0..200 {
            let mut damaged = whole.clone();
            for _ in 0..=random() % 4 {
                let at = random() % damaged.len();
                damaged[at] = random() as u8;
            }
            unpacked(name, damaged, |_, _| {});
        }
    }
}

/// Nothing is written of the archives' level that lists a program, and with the switch off the
/// program itself is not.
#[test]
fn a_program_in_an_archive_is_never_written() {
    const EXE: &[u8] = b"MZ";
    let film = ("Film.2021.mkv", VIDEO);
    let deep = "d/".repeat(17) + "setup.exe";
    let nested = zip_of(&[film, ("setup.exe", EXE)]);
    let mut encrypted = zip_of(&[("setup.exe", EXE), film]);
    // The flag of each entry in the central directory.
    for at in 0..encrypted.len() - 4 {
        if encrypted[at..].starts_with(b"PK\x01\x02") {
            encrypted[at + 8] |= 1;
        }
    }
    let rar = rar4_of(&[
        ("Film.2021.mkv", VIDEO, false),
        ("a\\Setup.SCR", EXE, false),
    ]);
    let two = |second: Vec<u8>| vec![("a.zip", zip_of(&[film])), ("b.zip", second)];
    for (case, archives, names, made) in [
        (
            "only one",
            vec![("a.zip", zip_of(&[("setup.exe", EXE)]))],
            Some(("a.zip", "setup.exe")),
            0,
        ),
        (
            "beside a film",
            vec![("a.zip", nested.clone())],
            Some(("a.zip", "setup.exe")),
            1,
        ),
        (
            "in a RAR",
            vec![("a.rar", rar)],
            Some(("a.rar", "a\\Setup.SCR")),
            1,
        ),
        (
            "in the second archive",
            two(nested.clone()),
            Some(("b.zip", "setup.exe")),
            1,
        ),
        (
            "in an archive in one",
            vec![("a.zip", zip_of(&[("b.zip", &nested)]))],
            Some(("b.zip", "setup.exe")),
            1,
        ),
        (
            "encrypted",
            vec![("a.zip", encrypted)],
            Some(("a.zip", "setup.exe")),
            0,
        ),
        (
            "after a name that leads out",
            vec![("a.zip", zip_of(&[("../x.mkv", VIDEO), ("setup.exe", EXE)]))],
            Some(("a.zip", "setup.exe")),
            0,
        ),
        (
            "deeper than any folder is made",
            vec![("a.zip", zip_of(&[(&deep, EXE), film]))],
            Some(("a.zip", &deep)),
            0,
        ),
        (
            "none",
            vec![("a.zip", zip_of(&[film, ("exe", EXE), ("a.exe/b.nfo", EXE)]))],
            None,
            1,
        ),
    ] {
        for refuse_programs in [true, false] {
            let case = format!("{case}, {refuse_programs}");
            let dir = tempfile::tempdir().unwrap();
            let into = dir.path().join("into");
            let archives =
                (archives.iter()).map(|(name, bytes)| ((*name).to_owned(), bytes.clone()));
            let files = lay_out(&dir.path().join("seed"), &archives.collect());
            let limits = UnpackLimits {
                refuse_programs,
                refuse_disc_images: refuse_programs,
                ..LIMITS
            };
            match (unpack(&into, &files, limits, free_bytes), names) {
                (Err(Stopped::HoldsProgram { archive, program }), Some(names))
                    if refuse_programs =>
                {
                    assert_eq!((&archive[..], &program[..]), names, "{case}");
                    assert!(!into.join(film.0).exists(), "{case}");
                }
                (Ok(out), _) if !refuse_programs || names.is_none() => {
                    let films = out.made.iter().filter(|file| file.path.ends_with(film.0));
                    assert_eq!(
                        (films.count(), out.made.len()),
                        (made, made),
                        "{case}: {out:?}"
                    );
                }
                (out, _) => panic!("{case}: {out:?}"),
            }
            for program in ["setup.exe", "a/Setup.SCR"] {
                assert!(!into.join(program).exists(), "{case}: {program}");
            }
        }
    }
}
