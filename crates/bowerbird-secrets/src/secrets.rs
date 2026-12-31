use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use aws_lc_rs::aead::{AES_256_GCM_SIV, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use bowerbird_core::{ErrorKind, OperationError, confined, disk};
use zeroize::{Zeroize as _, Zeroizing};

use crate::{LastUse, Plaintext, SecretName, SecretUse};

/// The key's file in the key folder: 32 random bytes.
pub const KEY_FILE: &str = "key";
const KEY_BYTES: usize = 32;
const EXTENSION: &str = "sealed";
/// What an instance sealed with `age` left: never read (secrets.md).
const AGE_KEY_FILE: &str = "key.txt";
const AGE_EXTENSION: &str = "age";
const TAG_LEN: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum SecretsError {
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("no key at {}, and the key folder {}", key.display(), why.describe(folder))]
    NoKeyFolder {
        key: PathBuf,
        folder: PathBuf,
        why: NoKey,
    },
    #[error("the key {} is missing, and it is needed to open {}", key.display(), file.display())]
    KeyMissing { key: PathBuf, file: PathBuf },
    #[error("the key {} cannot be read ({source}), and it is needed to open {}", key.display(), file.display())]
    KeyUnreadable {
        key: PathBuf,
        file: PathBuf,
        source: io::Error,
    },
    #[error("{} is not a key: it holds {found} bytes, not {KEY_BYTES}", path.display())]
    KeyInvalid { path: PathBuf, found: usize },
    #[error("the key {} does not open {}", key.display(), file.display())]
    WrongKey { key: PathBuf, file: PathBuf },
    #[error("{}: not a secret's name: {message}", .path.display())]
    BadName { path: PathBuf, message: String },
    #[error("{}: its value is not UTF-8", .0.display())]
    NotText(PathBuf),
    #[error("the system's random source failed")]
    Random,
    #[error("no secret named {0}")]
    NotFound(SecretName),
    #[error("Secrets task: {0}")]
    Task(#[from] tokio::task::JoinError),
}

impl From<SecretsError> for OperationError {
    fn from(error: SecretsError) -> Self {
        let kind = match error {
            SecretsError::NotFound(_) => ErrorKind::NotFound,
            SecretsError::Io { .. } => ErrorKind::Unavailable,
            _ => ErrorKind::Internal,
        };
        Self::new(kind, error.to_string())
    }
}

/// Why Bowerbird made no key in the key folder.
#[derive(Debug)]
pub enum NoKey {
    Missing,
    NotEmpty,
    NotWritable(io::Error),
}

impl NoKey {
    fn describe(&self, folder: &Path) -> String {
        let folder = folder.display();
        match self {
            Self::Missing => format!("{folder} is missing"),
            Self::NotEmpty => format!("{folder} holds other files"),
            Self::NotWritable(error) => format!("{folder} is not writable: {error}"),
        }
    }
}

/// The Secrets folder and the key that opens it. A Secret is read from its file each time
/// it is used, so one sealed by `bowerbird secret set` while `serve` runs is in force at
/// once. Cheap to clone.
#[derive(Clone)]
pub struct Secrets(Arc<Inner>, Arc<BTreeMap<SecretName, Plaintext>>);

struct Inner {
    folder: PathBuf,
    key_path: PathBuf,
    key: RandomizedNonceKey,
    made_key: bool,
    /// Files in the folder that are not Secrets.
    skipped: Vec<PathBuf>,
    /// Files an instance sealed with `age` left, which are not read.
    age_files: usize,
    last_uses: Mutex<HashMap<SecretName, LastUse>>,
    /// Unix seconds now.
    clock: fn() -> i64,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secrets")
            .field("folder", &self.0.folder)
            .finish_non_exhaustive()
    }
}

impl Secrets {
    /// Loads the key from `key_folder`, or makes one there when that folder is empty and
    /// writable and `folder` holds no Secret, then opens every Secret in `folder` once.
    /// Refuses rather than make a key over Secrets it cannot open. Blocks on file I/O.
    pub fn open(key_folder: &Path, folder: &Path) -> Result<Self, SecretsError> {
        Self::open_at(key_folder, folder, bowerbird_core::date::now_seconds)
    }

    fn open_at(key_folder: &Path, folder: &Path, clock: fn() -> i64) -> Result<Self, SecretsError> {
        let found = sealed_files(folder)?;
        let key_path = key_folder.join(KEY_FILE);
        let first = found.sealed.values().next().cloned();
        let mut made_key = false;
        let bytes = match (fs::read(&key_path), first) {
            (Ok(bytes), _) => Zeroizing::new(bytes),
            (Err(error), None) if error.kind() == io::ErrorKind::NotFound => {
                made_key = true;
                create_key(key_folder, &key_path)?
            }
            (Err(error), Some(file)) if error.kind() == io::ErrorKind::NotFound => {
                return Err(SecretsError::KeyMissing {
                    key: key_path,
                    file,
                });
            }
            (Err(source), Some(file)) => {
                return Err(SecretsError::KeyUnreadable {
                    key: key_path,
                    file,
                    source,
                });
            }
            (Err(source), None) => {
                return Err(SecretsError::Io {
                    path: key_path,
                    source,
                });
            }
        };
        let key = RandomizedNonceKey::new(&AES_256_GCM_SIV, &bytes).map_err(|_| {
            SecretsError::KeyInvalid {
                path: key_path.clone(),
                found: bytes.len(),
            }
        })?;
        let age_files = found.age_files + usize::from(key_folder.join(AGE_KEY_FILE).exists());
        let inner = Inner {
            folder: folder.to_owned(),
            key_path,
            key,
            made_key,
            skipped: found.skipped,
            age_files,
            last_uses: Mutex::default(),
            clock,
        };
        let secrets = Self(Arc::new(inner), Arc::default());
        for (name, path) in &found.sealed {
            secrets.open_file(name, path)?;
        }
        Ok(secrets)
    }

    /// These, with `given` read in place of what is stored: for a test of values nobody saved.
    /// It lives in memory alone.
    pub fn with_given(&self, given: BTreeMap<SecretName, Plaintext>) -> Self {
        Self(Arc::clone(&self.0), Arc::new(given))
    }

    /// What opening found worth saying, said once logging is up: logging's own settings
    /// may name a Secret, so Secrets open first.
    pub fn log_opened(&self) {
        if self.0.made_key {
            tracing::info!(key = %self.0.key_path.display(), "made a key for secrets");
        }
        for path in &self.0.skipped {
            tracing::warn!(path = %path.display(), "not a secret");
        }
        if self.0.age_files > 0 {
            tracing::warn!(
                files = self.0.age_files,
                read = "docs/architecture/secrets.md#secrets-sealed-with-age",
                "Secrets sealed with age: unread"
            );
        }
    }

    /// The Secret's value for `by` to use, kept as its [`LastUse`]. A blocking read of under
    /// 1 KB, allowed in an `async fn` (rust.md).
    pub fn get(&self, name: &SecretName, by: SecretUse) -> Option<Plaintext> {
        let value = self.peek(name)?;
        if self.1.contains_key(name) {
            return Some(value);
        }
        let used = LastUse {
            at: (self.0.clock)(),
            by,
        };
        (self
            .0
            .last_uses
            .lock()
            .unwrap_or_else(PoisonError::into_inner))
        .insert(name.clone(), used);
        Some(value)
    }

    /// The Secret's value, read to compare and not to use: no [`LastUse`]. A file the key
    /// does not open reads as unset, logged by its path.
    pub fn peek(&self, name: &SecretName) -> Option<Plaintext> {
        if let Some(given) = self.1.get(name) {
            return Some(given.clone());
        }
        let path = self.path(name);
        match self.open_file(name, &path) {
            Ok(value) => Some(value),
            Err(SecretsError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                None
            }
            Err(error) => {
                tracing::warn!(%error, "a secret cannot be read; it reads as unset");
                None
            }
        }
    }

    /// Its last [`get`](Self::get) since start.
    pub fn last_use(&self, name: &SecretName) -> Option<LastUse> {
        let last_uses = self
            .0
            .last_uses
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        last_uses.get(name).cloned()
    }

    pub fn is_set(&self, name: &SecretName) -> bool {
        self.1.contains_key(name) || fs::symlink_metadata(self.path(name)).is_ok()
    }

    /// Every Secret's name, from the folder.
    pub fn names(&self) -> Vec<SecretName> {
        match sealed_files(&self.0.folder) {
            Ok(found) => found.sealed.into_keys().collect(),
            Err(error) => {
                tracing::warn!(%error, "listing secrets");
                Vec::new()
            }
        }
    }

    pub async fn set(&self, name: SecretName, value: Plaintext) -> Result<(), SecretsError> {
        let secrets = self.clone();
        tokio::task::spawn_blocking(move || secrets.set_blocking(&name, &value)).await?
    }

    /// Seals the Secret into a temporary file and renames it into place, so its file is
    /// whole or not there. Blocks on file I/O.
    pub fn set_blocking(&self, name: &SecretName, value: &Plaintext) -> Result<(), SecretsError> {
        let folder = &self.0.folder;
        let path = self.path(name);
        let sealed = self.seal(name, value)?;
        // Random, so `serve` and `bowerbird secret set` never share one; `create_new`
        // never writes through a link planted there.
        let mut suffix = [0u8; 8];
        aws_lc_rs::rand::fill(&mut suffix).map_err(|_| SecretsError::Random)?;
        let suffix: String = suffix.iter().map(|byte| format!("{byte:02x}")).collect();
        let temporary = folder.join(format!(".{name}.{EXTENSION}.{suffix}.tmp"));
        let io = |path: &Path| {
            let path = path.to_owned();
            move |source| SecretsError::Io { path, source }
        };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(io(&temporary))?;
        let written = file.write_all(&sealed).and_then(|()| disk::sync(&file));
        drop(file);
        let renamed = written.and_then(|()| confined::rename(folder, &temporary, &path));
        if let Err(source) = renamed {
            // A failed remove leaves a file nothing reads.
            let _ = confined::remove_file(folder, &temporary);
            return Err(SecretsError::Io { path, source });
        }
        sync_folder(folder).map_err(io(folder))
    }

    pub async fn delete(&self, name: SecretName) -> Result<(), SecretsError> {
        let secrets = self.clone();
        tokio::task::spawn_blocking(move || secrets.delete_blocking(&name)).await?
    }

    /// [`delete`](Self::delete) on this thread. Blocks on file I/O.
    pub fn delete_blocking(&self, name: &SecretName) -> Result<(), SecretsError> {
        let folder = &self.0.folder;
        if !self.is_set(name) {
            return Err(SecretsError::NotFound(name.clone()));
        }
        let path = self.path(name);
        confined::remove_file(folder, &path)
            .and_then(|()| sync_folder(folder))
            .map_err(|source| SecretsError::Io { path, source })
    }

    fn path(&self, name: &SecretName) -> PathBuf {
        self.0.folder.join(format!("{name}.{EXTENSION}"))
    }

    /// A fresh random nonce, then the ciphertext and tag. The name is the associated
    /// data, so a file under another name does not open.
    fn seal(&self, name: &SecretName, value: &Plaintext) -> Result<Vec<u8>, SecretsError> {
        self.seal_value(name.as_str().as_bytes(), value)
    }

    /// Seals `value` as a Secret's file is sealed, with `associated` in place of its name:
    /// it opens only under the same key and `associated`.
    pub fn seal_value(
        &self,
        associated: &[u8],
        value: &Plaintext,
    ) -> Result<Vec<u8>, SecretsError> {
        // Room for the tag, so the plaintext is never left behind by a regrow.
        let mut in_out = Zeroizing::new(Vec::with_capacity(value.expose().len() + TAG_LEN));
        in_out.extend_from_slice(value.expose().as_bytes());
        let nonce = self
            .0
            .key
            .seal_in_place_append_tag(Aad::from(associated), &mut *in_out)
            // Its only failure is the nonce's random source.
            .map_err(|_| SecretsError::Random)?;
        let mut sealed = Vec::with_capacity(NONCE_LEN + in_out.len());
        sealed.extend_from_slice(nonce.as_ref());
        sealed.extend_from_slice(&in_out);
        Ok(sealed)
    }

    /// What [`seal_value`](Self::seal_value) sealed; `None` under another key or
    /// `associated`, or for anything it did not seal.
    pub fn open_value(&self, associated: &[u8], sealed: &[u8]) -> Option<Plaintext> {
        text(self.unseal(associated, sealed)?).ok()
    }

    fn unseal(&self, associated: &[u8], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        if sealed.len() < NONCE_LEN + TAG_LEN {
            return None;
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let mut in_out = Zeroizing::new(ciphertext.to_vec());
        let opened = (self.0.key)
            .open_in_place(nonce, Aad::from(associated), &mut in_out[..])
            .ok()?
            .len();
        in_out.truncate(opened);
        Some(in_out)
    }

    fn open_file(&self, name: &SecretName, path: &Path) -> Result<Plaintext, SecretsError> {
        let sealed = fs::read(path).map_err(|source| SecretsError::Io {
            path: path.to_owned(),
            source,
        })?;
        let opened = (self.unseal(name.as_str().as_bytes(), &sealed)).ok_or_else(|| {
            SecretsError::WrongKey {
                key: self.0.key_path.clone(),
                file: path.to_owned(),
            }
        })?;
        text(opened).map_err(|()| SecretsError::NotText(path.to_owned()))
    }
}

/// Wipes bytes that are not UTF-8.
fn text(mut opened: Zeroizing<Vec<u8>>) -> Result<Plaintext, ()> {
    match String::from_utf8(std::mem::take(&mut *opened)) {
        Ok(text) => Ok(Plaintext::new(text)),
        Err(error) => {
            error.into_bytes().zeroize();
            Err(())
        }
    }
}

/// `<name>.sealed` in `folder`, by name; `.age` files counted; anything else is not read.
struct Found {
    sealed: BTreeMap<SecretName, PathBuf>,
    skipped: Vec<PathBuf>,
    age_files: usize,
}

fn sealed_files(folder: &Path) -> Result<Found, SecretsError> {
    let io = |source| SecretsError::Io {
        path: folder.to_owned(),
        source,
    };
    let mut found = Found {
        sealed: BTreeMap::new(),
        skipped: Vec::new(),
        age_files: 0,
    };
    for entry in fs::read_dir(folder).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if file_name.ends_with(&format!(".{AGE_EXTENSION}")) {
            found.age_files += 1;
            continue;
        }
        let Some(stem) = file_name.strip_suffix(&format!(".{EXTENSION}")) else {
            found.skipped.push(path);
            continue;
        };
        let name = SecretName::try_new(stem).map_err(|message| SecretsError::BadName {
            path: path.clone(),
            message,
        })?;
        found.sealed.insert(name, path);
    }
    Ok(found)
}

/// A new key at `key`, mode 600, when its folder is empty and writable. An old
/// `key.txt` there does not count: its Secrets are not read.
fn create_key(folder: &Path, key: &Path) -> Result<Zeroizing<Vec<u8>>, SecretsError> {
    let refused = |why| SecretsError::NoKeyFolder {
        key: key.to_owned(),
        folder: folder.to_owned(),
        why,
    };
    let mut entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(refused(NoKey::Missing));
        }
        Err(source) => {
            return Err(SecretsError::Io {
                path: folder.to_owned(),
                source,
            });
        }
    };
    // A fresh ext4 volume holds lost+found.
    let other = |entry: io::Result<fs::DirEntry>| {
        entry.map_or(true, |entry| {
            entry.file_name() != "lost+found" && entry.file_name() != AGE_KEY_FILE
        })
    };
    if entries.any(other) {
        return Err(refused(NoKey::NotEmpty));
    }
    let mut bytes = Zeroizing::new(vec![0u8; KEY_BYTES]);
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| SecretsError::Random)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(key)
        .map_err(|error| refused(NoKey::NotWritable(error)))?;
    file.write_all(&bytes)
        .and_then(|()| disk::sync(&file))
        .map_err(|source| SecretsError::Io {
            path: key.to_owned(),
            source,
        })?;
    Ok(bytes)
}

/// A rename or unlink is durable only once its folder is synced.
fn sync_folder(folder: &Path) -> io::Result<()> {
    disk::sync(&fs::File::open(folder)?)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests change their own files")]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    struct Folders {
        _root: tempfile::TempDir,
        key: PathBuf,
        secrets: PathBuf,
    }

    fn folders() -> Folders {
        let root = tempfile::tempdir().unwrap();
        let key = root.path().join("key");
        let secrets = root.path().join("secrets");
        fs::create_dir(&key).unwrap();
        fs::create_dir(&secrets).unwrap();
        Folders {
            _root: root,
            key,
            secrets,
        }
    }

    fn name(raw: &str) -> SecretName {
        SecretName::try_new(raw).unwrap()
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn value(raw: &str) -> Plaintext {
        Plaintext::new(raw.to_owned())
    }

    #[tokio::test]
    async fn a_fresh_start_makes_the_key_and_a_set_survives_a_restart() {
        let at = folders();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        let key = at.key.join(KEY_FILE);
        assert_eq!(mode(&key), 0o600);
        assert_eq!(fs::read(&key).unwrap().len(), KEY_BYTES);

        secrets
            .set(name("tmdb.api_key"), value("hunter2\n"))
            .await
            .unwrap();
        let file = at.secrets.join("tmdb.api_key.sealed");
        assert_eq!(mode(&file), 0o600);
        assert!(
            !fs::read(&file).unwrap().windows(7).any(|w| w == b"hunter2"),
            "plaintext on disk"
        );
        let entries: Vec<_> = fs::read_dir(&at.secrets).unwrap().collect();
        assert_eq!(entries.len(), 1, "a temporary file is left: {entries:?}");

        let again = Secrets::open(&at.key, &at.secrets).unwrap();
        assert_eq!(again.names(), [name("tmdb.api_key")]);
        assert!(again.peek(&name("tmdb.api_key")).unwrap().expose() == "hunter2");
    }

    /// What `bowerbird secret set` does beside a running `serve`.
    #[test]
    fn a_set_by_another_opener_is_read_at_once() {
        let at = folders();
        let running = Secrets::open(&at.key, &at.secrets).unwrap();
        let other = Secrets::open(&at.key, &at.secrets).unwrap();
        other.set_blocking(&name("a"), &value("one")).unwrap();
        assert!(running.peek(&name("a")).unwrap().expose() == "one");
        other.set_blocking(&name("a"), &value("two")).unwrap();
        assert!(running.peek(&name("a")).unwrap().expose() == "two");
        other.delete_blocking(&name("a")).unwrap();
        assert!(running.peek(&name("a")).is_none());
    }

    #[test]
    fn two_seals_of_one_value_differ() {
        let at = folders();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        let (a, v) = (name("a"), value("same"));
        assert_ne!(secrets.seal(&a, &v).unwrap(), secrets.seal(&a, &v).unwrap());
    }

    #[test]
    fn another_key_refuses_the_start_naming_the_file() {
        let at = folders();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        secrets.set_blocking(&name("a"), &value("v")).unwrap();
        let mut other = [0u8; KEY_BYTES];
        aws_lc_rs::rand::fill(&mut other).unwrap();
        fs::write(at.key.join(KEY_FILE), other).unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        let sealed = at.secrets.join("a.sealed");
        assert!(
            matches!(&error, SecretsError::WrongKey { file, .. } if *file == sealed),
            "{error}"
        );
    }

    /// The name is the associated data.
    #[test]
    fn a_renamed_file_does_not_open() {
        let at = folders();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        secrets.set_blocking(&name("a"), &value("v")).unwrap();
        let renamed = at.secrets.join("b.sealed");
        fs::rename(at.secrets.join("a.sealed"), &renamed).unwrap();
        assert!(secrets.peek(&name("b")).is_none());
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(
            matches!(&error, SecretsError::WrongKey { file, .. } if *file == renamed),
            "{error}"
        );
    }

    #[test]
    fn secrets_without_their_key_refuse_and_never_make_one() {
        let at = folders();
        Secrets::open(&at.key, &at.secrets)
            .unwrap()
            .set_blocking(&name("a"), &value("x"))
            .unwrap();
        fs::remove_file(at.key.join(KEY_FILE)).unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(
            matches!(&error, SecretsError::KeyMissing { key, file }
                if *key == at.key.join(KEY_FILE) && *file == at.secrets.join("a.sealed")),
            "{error}"
        );
        assert!(!at.key.join(KEY_FILE).exists(), "made a key over secrets");
    }

    #[test]
    fn a_key_of_the_wrong_size_refuses() {
        let at = folders();
        fs::write(at.key.join(KEY_FILE), [0u8; 16]).unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(
            matches!(error, SecretsError::KeyInvalid { found: 16, .. }),
            "{error}"
        );
    }

    /// Nothing is converted: the old files stay, unread, and a new key is made beside
    /// them.
    #[test]
    fn files_sealed_with_age_are_counted_not_read() {
        let at = folders();
        fs::write(at.key.join(AGE_KEY_FILE), "AGE-SECRET-KEY-1").unwrap();
        fs::write(at.secrets.join("a.age"), "age").unwrap();
        fs::write(at.secrets.join("b.age"), "age").unwrap();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        assert_eq!(secrets.0.age_files, 3);
        assert!(secrets.0.made_key);
        assert!(secrets.names().is_empty());
        assert!(!secrets.is_set(&name("a")));
    }

    #[test]
    fn no_key_and_no_usable_key_folder_refuses_naming_it() {
        let at = folders();
        let missing = at.key.join("absent");
        let error = Secrets::open(&missing, &at.secrets).err().unwrap();
        assert!(
            matches!(
                &error,
                SecretsError::NoKeyFolder {
                    why: NoKey::Missing,
                    ..
                }
            ),
            "{error}"
        );
        assert!(error.to_string().contains("absent"), "{error}");

        fs::write(at.key.join("bowerbird.key"), "misnamed").unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(
            matches!(
                &error,
                SecretsError::NoKeyFolder {
                    why: NoKey::NotEmpty,
                    ..
                }
            ),
            "{error}"
        );

        let read_only = at.key.join("read-only");
        fs::create_dir(&read_only).unwrap();
        fs::set_permissions(&read_only, fs::Permissions::from_mode(0o500)).unwrap();
        // Root writes through any mode: nothing to check there.
        if fs::write(read_only.join("probe"), "").is_ok() {
            return;
        }
        let error = Secrets::open(&read_only, &at.secrets).err().unwrap();
        assert!(
            matches!(
                &error,
                SecretsError::NoKeyFolder {
                    why: NoKey::NotWritable(_),
                    ..
                }
            ),
            "{error}"
        );
    }

    #[test]
    fn a_file_with_a_bad_name_refuses() {
        let at = folders();
        fs::write(at.secrets.join("Not Safe.sealed"), "x").unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(matches!(error, SecretsError::BadName { .. }), "{error}");
    }

    /// Only a read for use is kept, with its time and what used it.
    #[test]
    fn a_read_for_use_keeps_its_time_and_user_and_a_listing_keeps_nothing() {
        let at = folders();
        let secrets = Secrets::open_at(&at.key, &at.secrets, || 1_000).unwrap();
        let key = name("tracker.site.api_key");
        secrets.set_blocking(&key, &value("v")).unwrap();

        assert_eq!(secrets.names(), std::slice::from_ref(&key));
        assert!(secrets.is_set(&key));
        assert!(secrets.peek(&key).is_some());
        assert_eq!(secrets.last_use(&key), None, "a listing kept a use");

        let site = SecretUse::item(
            "tracker",
            bowerbird_core::id::ConfigItemId::try_new("site").unwrap(),
        );
        assert!(secrets.get(&key, site.clone()).is_some());
        let used = secrets.last_use(&key).unwrap();
        assert_eq!((used.at, used.by), (1_000, site));

        let unset = name("unset");
        assert!(secrets.get(&unset, SecretUse::part("tmdb")).is_none());
        assert_eq!(secrets.last_use(&unset), None, "an unset secret was used");
    }

    #[tokio::test]
    async fn delete_removes_the_file() {
        let at = folders();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        secrets.set(name("x"), value("v")).await.unwrap();
        secrets.delete(name("x")).await.unwrap();
        assert!(!secrets.is_set(&name("x")), "still set");
        assert!(!at.secrets.join("x.sealed").exists(), "still on disk");
        assert!(
            matches!(
                secrets.delete(name("x")).await,
                Err(SecretsError::NotFound(_))
            ),
            "deleted twice"
        );
    }
}
