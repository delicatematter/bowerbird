//! Which files are archives, by their names.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Archive {
    /// A volume of a RAR set: `.rar`, or the old `.r00` naming's later volumes.
    Rar,
    Zip,
    SevenZip,
}

/// The archive a file is, or is a volume of.
pub fn archive(path: &Path) -> Option<Archive> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
