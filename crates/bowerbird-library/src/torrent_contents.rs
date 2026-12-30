//! What a torrent's file list alone says against taking it.

use std::path::Path;

use crate::{archive::archive, film_matcher::is_video};

/// The file types that run when opened. Left out are those honest releases hold: `jar`, part of
/// a Blu-ray's menu, and `com`, which ends the name of a site's text file.
const PROGRAM_EXTENSIONS: &[&str] = &[
    "exe", "scr", "pif", "lnk", "bat", "cmd", "msi", "ps1", "vbs", "vbe", "jse", "wsf", "hta",
];

/// Whether `files` can be a release: no program, and a video or an archive. A list not known yet
/// is empty, and can be one.
pub fn may_hold_media<'a>(files: impl IntoIterator<Item = &'a Path>) -> bool {
    let mut files = files.into_iter().peekable();
    let mut media = files.peek().is_none();
    for file in files {
        if is_program(file) {
            return false;
        }
        media |= is_video(file) || archive(file).is_some();
    }
    media
}

fn is_program(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str());
    extension.is_some_and(|e| PROGRAM_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_list_with_a_program_or_no_video_is_no_release() {
        for (case, files, may) in [
            ("not known yet", &[][..], true),
            ("a video", &["Heron/heron.mkv"], true),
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
            ),
            ("archives", &["Heron/heron.nfo", "Heron/heron.r00"], true),
            ("a 7z, whose reason is its own", &["heron.7z"], true),
            (
                "a disc with a menu",
                &["Heron/BDMV/STREAM/00001.m2ts", "Heron/BDMV/JAR/00001.jar"],
                true,
            ),
            ("a program", &["heron.mkv.exe"], false),
            (
                "a program beside a video",
                &["H/heron.mkv", "H/Play.LNK"],
                false,
            ),
            (
                "a program after an archive",
                &["H/heron.rar", "H/a/b.Scr"],
                false,
            ),
            ("no video", &["Heron/heron.nfo", "Heron/heron.srt"], false),
            ("no extension", &["heron"], false),
        ] {
            assert_eq!(may_hold_media(files.iter().map(Path::new)), may, "{case}");
        }
    }
}
