//! Embeds `ui/dist` when it exists, else `placeholder.html`, so a Rust-only build needs no node.
//! Set `BOWERBIRD_UI_REQUIRED=1` (CI does) to fail instead of falling back.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

const REQUIRED: &str = "BOWERBIRD_UI_REQUIRED";

fn main() -> io::Result<()> {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let ui = manifest.join("../../ui");
    let dist = ui.join("dist");
    println!("cargo::rerun-if-env-changed={REQUIRED}");

    let mut files = Vec::new();
    if dist.join("index.html").is_file() {
        println!("cargo::rerun-if-changed={}", dist.display());
        collect(&dist, &dist, &mut files)?;
        // A shared target cache judges dist by mtime alone; naming each file reruns when one is gone.
        for (_, source) in &files {
            println!("cargo::rerun-if-changed={}", source.display());
        }
    } else if env::var_os(REQUIRED).is_some_and(|v| !v.is_empty() && v != "0") {
        return Err(io::Error::other(format!(
            "{REQUIRED} is set but ui/dist/index.html is missing; run `pnpm build` in ui/"
        )));
    } else {
        // Watching a missing path reruns every build; `ui/` picks up dist appearing.
        println!("cargo::rerun-if-changed={}", ui.display());
        println!(
            "cargo::warning=ui/dist not built; embedding a placeholder page. Run `pnpm build` in ui/ for the real UI."
        );
        files.push(("index.html".to_owned(), manifest.join("placeholder.html")));
    }
    files.sort();

    let mut code = String::from("&[\n");
    for (path, source) in &files {
        let content_type = content_type(path);
        // Debug formatting escapes both strings into valid Rust literals.
        let _ = writeln!(
            code,
            "    Asset {{ path: {path:?}, content_type: {content_type:?}, body: include_bytes!({:?}) }},",
            source.display().to_string()
        );
    }
    code.push(']');
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    fs::write(out.join("assets.rs"), code)
}

fn collect(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(root, &path, files)?;
        } else if let Ok(relative) = path.strip_prefix(root) {
            // URL paths use `/` whatever the host separator.
            let url: Vec<String> = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            files.push((url.join("/"), path.canonicalize()?));
        }
    }
    Ok(())
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("webmanifest") => "application/manifest+json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
