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
    let id =
        InstallId::random().map_err(|error| anyhow::anyhow!("a random install id: {error}"))?;
    // Write beside, then rename: a crash mid-write must not leave a short id that still parses.
    let temporary = state.join(format!(".{FILE}.tmp"));
    std::fs::write(&temporary, id.as_str())
        .and_then(|()| bowerbird_core::confined::rename(state, &temporary, &path))
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(id)
}
