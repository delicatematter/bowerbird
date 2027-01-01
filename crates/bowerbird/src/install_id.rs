//! The install's random id, made at the first start and kept in the config folder. A new one
//! replaces it once its file is a month old.

use std::path::Path;
use std::time::Duration;

use anyhow::Context as _;
use bowerbird_http::InstallId;

const FILE: &str = "install_id";
const DAY: Duration = Duration::from_secs(24 * 3600);
const MONTH: Duration = DAY.saturating_mul(30);

/// The id kept in `config`, or a new one, kept there. A file that holds no id, or a month-old
/// one, gets a new one.
pub(crate) fn kept(config: &Path) -> anyhow::Result<InstallId> {
    let path = config.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            if let Some(id) = InstallId::parse(text.trim()).filter(|_| !month_old(&path)) {
                return Ok(id);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    }
    let id = random()?;
    keep(config, &id)?;
    Ok(id)
}

/// The file is written only with a new id. A time ahead of the clock is not old.
fn month_old(path: &Path) -> bool {
    let written = std::fs::metadata(path).and_then(|file| file.modified());
    written.is_ok_and(|at| at.elapsed().is_ok_and(|age| age >= MONTH))
}

/// Looks once a day if the id is a month old, for an install that never restarts.
pub(crate) async fn renew_monthly(config: std::path::PathBuf, install: InstallId) {
    loop {
        tokio::time::sleep(DAY).await;
        let (config, install) = (config.clone(), install.clone());
        let renewed = tokio::task::spawn_blocking(move || renew(&config, &install)).await;
        if let Err(error) = renewed.map_err(anyhow::Error::from).flatten() {
            tracing::warn!(error = format!("{error:#}"), "renewing the install id");
        }
    }
}

pub(crate) fn renew(config: &Path, install: &InstallId) -> anyhow::Result<()> {
    let _held = one_at_a_time();
    install.replace(&kept(config)?);
    Ok(())
}

/// Two new ids at once share the `.tmp` file and could leave the file and memory apart.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    (CHANGING.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A new random id, kept in `config` and read from now on by every clone of `install`.
pub(crate) fn rotate(config: &Path, install: &InstallId) -> anyhow::Result<()> {
    let _held = one_at_a_time();
    let id = random()?;
    keep(config, &id)?;
    install.replace(&id);
    Ok(())
}

fn random() -> anyhow::Result<InstallId> {
    InstallId::random().map_err(|error| anyhow::anyhow!("a random install id: {error}"))
}

fn keep(config: &Path, id: &InstallId) -> anyhow::Result<()> {
    let path = config.join(FILE);
    // Write beside, then rename: a crash mid-write must not leave a short id that still parses.
    let temporary = config.join(format!(".{FILE}.tmp"));
    std::fs::write(&temporary, id.get())
        .and_then(|()| bowerbird_core::confined::rename(config, &temporary, &path))
        .with_context(|| format!("writing {}", path.display()))
}
