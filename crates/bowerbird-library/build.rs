//! Hashes the source that reads a held file's headers and records them into
//! `BOWERBIRD_HEADER_READER`, so a build that changes it reads every held file again and any
//! other build reads none. No number to keep by hand (#2414).

use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher as _;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

/// The readers, bar [`NOT_READERS`]: a new file there counts until it is named.
const READERS: &str = "../bowerbird-files/src/process";
const NOT_READERS: [&str; 3] = ["testing.rs", "tracks_tests.rs", "unpack.rs"];
const RECORDED: [&str; 2] = [
    "../bowerbird-core/src/plugin/container_reader.rs",
    "src/media_file/headers_read.rs",
];

fn main() -> io::Result<()> {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let readers = manifest.join(READERS);
    println!("cargo::rerun-if-changed={}", readers.display());
    let mut sources: Vec<PathBuf> = RECORDED.iter().map(|path| manifest.join(path)).collect();
    for entry in fs::read_dir(&readers)? {
        let path = entry?.path();
        if !NOT_READERS.iter().any(|name| path.ends_with(name)) {
            sources.push(path);
        }
    }
    sources.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    let mut hasher = DefaultHasher::new();
    for source in &sources {
        println!("cargo::rerun-if-changed={}", source.display());
        hasher.write(&read(source)?);
    }
    println!(
        "cargo::rustc-env=BOWERBIRD_HEADER_READER={:016x}",
        hasher.finish()
    );
    Ok(())
}

fn read(source: &Path) -> io::Result<Vec<u8>> {
    fs::read(source).map_err(|error| io::Error::other(format!("{}: {error}", source.display())))
}
