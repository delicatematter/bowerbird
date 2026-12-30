//! What a torrent's file list alone says against taking it.

use std::path::Path;

use crate::{archive::archive, film_matcher::is_video};

/// The file types that run when opened. Left out are those honest releases hold: `jar`, part of
/// a Blu-ray's menu, and `com`, which ends the name of a site's text file.
const PROGRAM_EXTENSIONS: &[&str] = &[
    "exe", "scr", "pif", "lnk", "bat", "cmd", "msi", "ps1", "vbs", "vbe", "jse", "wsf", "hta",
];

/// Whether `files` can be a release's: a video or an archive is among them. A list not known yet
/// is empty, and can be one.
pub fn may_hold_media<'a>(files: impl IntoIterator<Item = &'a Path>) -> bool {
    let mut files = files.into_iter().peekable();
    files.peek().is_none() || files.any(|file| is_video(file) || archive(file).is_some())
}

/// Whether the file runs when opened, by its type.
pub fn is_program(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str());
    extension.is_some_and(|e| PROGRAM_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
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
}
