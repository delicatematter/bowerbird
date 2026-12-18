//! #2567: the install's random id, made at the first start and kept in the state folder.

use std::path::Path;

use anyhow::Context as _;
use bowerbird_http::InstallId;

const FILE: &str = "install_id";

/// The id kept in `state`, or a new one, kept there. A file that holds no id gets a new one.
pub(crate) fn kept(state: &Path) -> anyhow::Result<InstallId> {
    let path = state.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            if let Some(id) = InstallId::parse(text.trim()) {
                return Ok(id);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    }
    let id = random()?;
    keep(state, &id)?;
    Ok(id)
}

/// #2661: a new random id, kept in `state` and read from now on by every clone of `install`.
pub(crate) fn rotate(state: &Path, install: &InstallId) -> anyhow::Result<()> {
    // Two Rotates at once share the `.tmp` file and could leave the file and memory apart.
    static ROTATING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _held = ROTATING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = random()?;
    keep(state, &id)?;
    install.replace(&id);
    Ok(())
}

fn random() -> anyhow::Result<InstallId> {
    InstallId::random().map_err(|error| anyhow::anyhow!("a random install id: {error}"))
}

fn keep(state: &Path, id: &InstallId) -> anyhow::Result<()> {
    let path = state.join(FILE);
    // Write beside, then rename: a crash mid-write must not leave a short id that still parses.
    let temporary = state.join(format!(".{FILE}.tmp"));
    std::fs::write(&temporary, id.get())
        .and_then(|()| bowerbird_core::confined::rename(state, &temporary, &path))
        .with_context(|| format!("writing {}", path.display()))
}
