//! What a torrent's file list alone says against taking it.

use std::path::Path;

use crate::{archive::archive, film_matcher::is_video};

/// The file types that run something, install something or mount a disk when opened on Windows,
/// macOS or Linux, sorted. Left out are those honest releases hold: `jar`, part of a Blu-ray's
/// menu, `com`, which ends the name of a site's text file, and `url`, a link to the site.
const PROGRAM_EXTENSIONS: &[&str] = &[
    "apk",
    "appimage",
    "appinstaller",
    "application",
    "appref-ms",
    "appx",
    "appxbundle",
    "bat",
    "chm",
    "cmd",
    "command",
    "cpl",
    "deb",
    "desktop",
    "diagcab",
    "dmg",
    "exe",
    "fileloc",
    "flatpak",
    "flatpakref",
    "hta",
    "inetloc",
    "jnlp",
    "js",
    "jse",
    "lnk",
    "mpkg",
    "msc",
    "msi",
    "msix",
    "msixbundle",
    "msp",
    "msu",
    "pif",
    "pkg",
    "ps1",
    "psm1",
    "py",
    "pyw",
    "pyz",
    "reg",
    "rpm",
    "run",
    "scf",
    "scr",
    "settingcontent-ms",
    "sh",
    "snap",
    "sparseimage",
    "terminal",
    "tool",
    "vb",
    "vbe",
    "vbs",
    "vhd",
    "vhdx",
    "workflow",
    "ws",
    "wsc",
    "wsf",
    "wsh",
    "xbap",
    "xll",
];

/// A film can be one, so each has a say of its own: see [`is_disc_image`].
const DISC_IMAGE_EXTENSIONS: &[&str] = &["img", "iso"];

/// Whether `files` can be a release's: a video or an archive is among them. A list not known yet
/// is empty, and can be one.
pub fn may_hold_media<'a>(files: impl IntoIterator<Item = &'a Path>) -> bool {
    let mut files = files.into_iter().peekable();
    files.peek().is_none() || files.any(|file| is_video(file) || archive(file).is_some())
}

/// Whether the file runs when opened, by its type, or is part of a macOS app, which is a folder.
pub fn is_program(path: &Path) -> bool {
    let name = path.to_string_lossy();
    let folders = || name.split(['/', '\\']);
    let in_app = (folders().zip(folders().skip(1)))
        .any(|(app, inside)| has_type(app, &["app"]) && inside.eq_ignore_ascii_case("Contents"));
    in_app || has_type(&name, PROGRAM_EXTENSIONS)
}

/// Whether the file is an image of a disc, by its type. Opened, it mounts as a disk and shows the
/// programs in it, so it counts as one unless `storage.allow_unchecked_files` lets it be a film.
pub fn is_disc_image(path: &Path) -> bool {
    has_type(&path.to_string_lossy(), DISC_IMAGE_EXTENSIONS)
}

/// Windows drops dots and spaces from the end of a name, and an invisible mark there hides the
/// type from a reader, so both are cut before the type is read.
fn has_type(name: &str, types: &[&str]) -> bool {
    let unseen =
        |c: char| c == '.' || c.is_whitespace() || c.is_control() || bowerbird_core::invisible(c);
    let name = name.trim_end_matches(unseen);
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let (_, extension) = name.rsplit_once('.').unwrap_or_default();
    // A mark inside the type hides it from this check and not from a reader.
    let extension: String = (extension.chars().filter(|c| !unseen(*c))).collect();
    types.contains(&extension.to_ascii_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_list_with_a_program_or_no_video_is_no_release() {
        for (case, files, media, program) in [
            ("not known yet", &[][..], true, false),
            ("a video", &["Heron/heron.mkv"], true, false),
            (
                "what comes beside a video",
                &[
                    "Heron/heron.mkv",
                    "Heron/heron.nfo",
                    "Heron/heron.srt",
                    "Heron/Sample/heron.sample.mkv",
                    "Heron/poster.jpg",
                    "Heron/read me.txt",
                    "Heron/site.url",
                    "Heron/www.site.com",
                ],
                true,
                false,
            ),
            (
                "archives",
                &["Heron/heron.nfo", "Heron/heron.r00"],
                true,
                false,
            ),
            ("a 7z, whose reason is its own", &["heron.7z"], true, false),
            (
                "a disc with a menu",
                &["Heron/BDMV/STREAM/00001.m2ts", "Heron/BDMV/JAR/00001.jar"],
                true,
                false,
            ),
            ("a program", &["heron.mkv.exe"], false, true),
            (
                "a program beside a video",
                &["H/heron.mkv", "H/Play.LNK"],
                true,
                true,
            ),
            (
                "a program after an archive",
                &["H/heron.rar", "H/a/b.Scr"],
                true,
                true,
            ),
            (
                "no video",
                &["Heron/heron.nfo", "Heron/heron.srt"],
                false,
                false,
            ),
            ("no extension", &["heron"], false, false),
        ] {
            let paths = || files.iter().map(Path::new);
            assert_eq!(may_hold_media(paths()), media, "{case}");
            assert_eq!(paths().any(is_program), program, "{case}");
        }
    }

    /// Each of these runs, installs or mounts something by a double click on some computer.
    #[test]
    fn a_program_is_known_by_its_type_however_its_name_ends() {
        let mut sorted = PROGRAM_EXTENSIONS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, PROGRAM_EXTENSIONS, "sorted, each one once");
        for name in [
            "a.js",
            "a.msix",
            "a.appx",
            "a.msp",
            "a.cpl",
            "a.reg",
            "a.vb",
            "a.wsh",
            "a.chm",
            "a.psm1",
            "a.application",
            "a.scf",
            "a.sh",
            "a.command",
            "a.dmg",
            "a.pkg",
            "a.apk",
            "a.AppImage",
            "a.deb",
            "a.rpm",
            "a.vhdx",
            "a.desktop",
            "a.exe.",
            "a.exe ",
            "a.exe . .",
            "a.exe\u{a0}",
            "a.exe\u{200b}",
            "a.ex\u{200b}e",
            "a.\u{202e}exe",
            "a.exe\u{feff}.",
            "a.exe\n",
            "H/b\\setup.exe",
            "H/Player.app/Contents/MacOS/Player",
            "H/Player.app./Contents/Info.plist",
        ] {
            assert!(is_program(Path::new(name)), "{name:?}");
        }
        for name in [
            "a.exe/b.mkv",
            "exe",
            "a.mkv.",
            "Some.app/b.mkv",
            "a.exe.txt",
            "a.app",
        ] {
            assert!(!is_program(Path::new(name)), "{name:?}");
        }
        for (name, image) in [("a.iso", true), ("a.IMG. ", true), ("a.vob", false)] {
            let path = Path::new(name);
            assert_eq!(
                (is_disc_image(path), is_program(path)),
                (image, false),
                "{name:?}"
            );
        }
    }
}
