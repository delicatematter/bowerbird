#![allow(
    deprecated,
    reason = "age 0.13 deprecates X25519 for its post-quantum keys; X25519 by choice: secrets.md"
)]

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use age::secrecy::ExposeSecret as _;
use age::x25519::{Identity, Recipient};
use bowerbird_core::{ErrorKind, OperationError, confined};
use zeroize::{Zeroize as _, Zeroizing};

use crate::{Plaintext, SecretName};

/// The age identity's file in the key folder, as `age-keygen -o key.txt` writes it.
pub const KEY_FILE: &str = "key.txt";
const EXTENSION: &str = "age";
static TEMPORARY: AtomicU64 = AtomicU64::new(0);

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
    #[error("{} is not an age X25519 identity", .0.display())]
    KeyInvalid(PathBuf),
    #[error("the key {} does not open {}", key.display(), file.display())]
    WrongKey { key: PathBuf, file: PathBuf },
    #[error("{}: not a Secret's name: {message}", .path.display())]
    BadName { path: PathBuf, message: String },
    #[error("{}: its value is not UTF-8", .0.display())]
    NotText(PathBuf),
    #[error("encrypting: {0}")]
    Encrypt(#[from] age::EncryptError),
    #[error("no Secret named {0}")]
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

/// Every Secret, decrypted into memory at start; a set or delete writes its file and is in
/// force at once. Cheap to clone.
#[derive(Clone)]
pub struct Secrets(Arc<Inner>);

struct Inner {
    folder: PathBuf,
    key: PathBuf,
    identity: Identity,
    recipient: Recipient,
    values: RwLock<BTreeMap<SecretName, Plaintext>>,
    /// One write at a time, so the value in memory is the one on disk.
    writing: Mutex<()>,
    made_key: bool,
    /// Files in the folder that are not Secrets.
    skipped: Vec<PathBuf>,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secrets")
            .field("folder", &self.0.folder)
            .field("names", &self.names())
            .finish_non_exhaustive()
    }
}

/// Whether a write may replace a Secret already there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Write {
    Replace,
    New,
}

impl Secrets {
    /// Loads the key from `key_folder`, or makes one there when that folder is empty and
    /// writable and `folder` holds no Secret, then opens every Secret in `folder`. Refuses
    /// rather than make a key over Secrets it cannot open. Blocks on file I/O.
    pub fn open(key_folder: &Path, folder: &Path) -> Result<Self, SecretsError> {
        let encrypted = encrypted_files(folder)?;
        let key = key_folder.join(KEY_FILE);
        let first = encrypted.found.values().next().cloned();
        let mut made_key = false;
        let identity = match (fs::read_to_string(&key), first) {
            (Ok(text), _) => parse_identity(&key, &Zeroizing::new(text))?,
            (Err(error), None) if error.kind() == io::ErrorKind::NotFound => {
                made_key = true;
                create_key(key_folder, &key)?
            }
            (Err(error), Some(file)) if error.kind() == io::ErrorKind::NotFound => {
                return Err(SecretsError::KeyMissing { key, file });
            }
            (Err(source), Some(file)) => {
                return Err(SecretsError::KeyUnreadable { key, file, source });
            }
            (Err(source), None) => return Err(SecretsError::Io { path: key, source }),
        };
        let mut values = BTreeMap::new();
        for (name, path) in encrypted.found {
            let value = decrypt(&identity, &path).map_err(|error| match error {
                Decrypt::Read(source) => SecretsError::Io {
                    path: path.clone(),
                    source,
                },
                Decrypt::Refused => SecretsError::WrongKey {
                    key: key.clone(),
                    file: path.clone(),
                },
                Decrypt::NotText => SecretsError::NotText(path.clone()),
            })?;
            values.insert(name, value);
        }
        let recipient = identity.to_public();
        Ok(Self(Arc::new(Inner {
            folder: folder.to_owned(),
            key,
            identity,
            recipient,
            values: RwLock::new(values),
            writing: Mutex::new(()),
            made_key,
            skipped: encrypted.skipped,
        })))
    }

    /// What opening found worth saying, said once logging is up: logging's own settings
    /// may name a Secret, so Secrets open first.
    pub fn log_opened(&self) {
        if self.0.made_key {
            tracing::info!(
                key = %self.0.key.display(),
                recipient = %self.recipient(),
                "made a key for Secrets"
            );
        }
        for path in &self.0.skipped {
            tracing::warn!(path = %path.display(), "not a Secret");
        }
    }

    /// The public half of the key: `age -r <recipient>` makes a Secret offline.
    pub fn recipient(&self) -> String {
        self.0.recipient.to_string()
    }

    pub fn get(&self, name: &SecretName) -> Option<Plaintext> {
        self.read().get(name).cloned()
    }

    pub fn is_set(&self, name: &SecretName) -> bool {
        self.read().contains_key(name)
    }

    pub fn names(&self) -> Vec<SecretName> {
        self.read().keys().cloned().collect()
    }

    /// Writes the Secret whole or not at all, then puts it in force.
    pub async fn set(&self, name: SecretName, value: Plaintext) -> Result<(), SecretsError> {
        let secrets = self.clone();
        tokio::task::spawn_blocking(move || secrets.write(&name, &value, Write::Replace))
            .await?
            .map(drop)
    }

    /// The Secret `name`, made by `make` when there is none. Of two processes making it at
    /// once, both end with the one that was written first. Blocks on file I/O.
    pub fn get_or_create(
        &self,
        name: &SecretName,
        make: impl FnOnce() -> Plaintext,
    ) -> Result<Plaintext, SecretsError> {
        if let Some(value) = self.get(name) {
            return Ok(value);
        }
        self.write(name, &make(), Write::New)
    }

    pub async fn delete(&self, name: SecretName) -> Result<(), SecretsError> {
        let secrets = self.clone();
        tokio::task::spawn_blocking(move || secrets.remove(&name)).await?
    }

    fn remove(&self, name: &SecretName) -> Result<(), SecretsError> {
        let folder = &self.0.folder;
        let _writing = self.lock_writing();
        if !self.is_set(name) {
            return Err(SecretsError::NotFound(name.clone()));
        }
        let path = self.path(folder, name);
        confined::remove_file(folder, &path)
            .and_then(|()| sync_folder(folder))
            .map_err(|source| SecretsError::Io { path, source })?;
        self.write_values().remove(name);
        Ok(())
    }

    /// The value now in force under `name`: `value`, or for [`Write::New`] the one that
    /// was there first.
    fn write(
        &self,
        name: &SecretName,
        value: &Plaintext,
        mode: Write,
    ) -> Result<Plaintext, SecretsError> {
        let _writing = self.lock_writing();
        let folder = &self.0.folder;
        let path = self.path(folder, name);
        // Another process may be writing the same name.
        let unique = TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let temporary = folder.join(format!(
            ".{name}.{EXTENSION}.{}-{unique}.tmp",
            std::process::id()
        ));
        let io = |path: &Path| {
            let path = path.to_owned();
            move |source| SecretsError::Io { path, source }
        };
        let encrypted = age::encrypt(&self.0.recipient, value.expose().as_bytes())?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)
            .map_err(io(&temporary))?;
        file.write_all(&encrypted)
            .and_then(|()| file.sync_all())
            .map_err(io(&temporary))?;
        drop(file);
        let placed = match mode {
            Write::Replace => confined::rename(folder, &temporary, &path),
            Write::New => confined::link_new(folder, &temporary, &path),
        };
        // A failed remove leaves a file nothing reads.
        if mode == Write::New || placed.is_err() {
            let _ = confined::remove_file(folder, &temporary);
        }
        match placed {
            Ok(()) => {}
            Err(error) if mode == Write::New && error.kind() == io::ErrorKind::AlreadyExists => {
                let first =
                    decrypt(&self.0.identity, &path).map_err(|_| SecretsError::WrongKey {
                        key: self.0.key.clone(),
                        file: path.clone(),
                    })?;
                self.write_values().insert(name.clone(), first.clone());
                return Ok(first);
            }
            Err(source) => return Err(SecretsError::Io { path, source }),
        }
        sync_folder(folder).map_err(io(folder))?;
        self.write_values().insert(name.clone(), value.clone());
        Ok(value.clone())
    }

    fn path(&self, folder: &Path, name: &SecretName) -> PathBuf {
        folder.join(format!("{name}.{EXTENSION}"))
    }

    // A poisoned lock only means a panic elsewhere; the map itself is whole.
    fn read(&self) -> std::sync::RwLockReadGuard<'_, BTreeMap<SecretName, Plaintext>> {
        self.0
            .values
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write_values(&self) -> std::sync::RwLockWriteGuard<'_, BTreeMap<SecretName, Plaintext>> {
        self.0
            .values
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_writing(&self) -> std::sync::MutexGuard<'_, ()> {
        self.0
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// `<name>.age` in `folder`, by name. Anything else there is not read.
struct Encrypted {
    found: BTreeMap<SecretName, PathBuf>,
    skipped: Vec<PathBuf>,
}

fn encrypted_files(folder: &Path) -> Result<Encrypted, SecretsError> {
    let io = |source| SecretsError::Io {
        path: folder.to_owned(),
        source,
    };
    let mut found = BTreeMap::new();
    let mut skipped = Vec::new();
    for entry in fs::read_dir(folder).map_err(io)? {
        let path = entry.map_err(io)?.path();
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(stem) = file_name.strip_suffix(&format!(".{EXTENSION}")) else {
            skipped.push(path);
            continue;
        };
        let name = SecretName::try_new(stem).map_err(|message| SecretsError::BadName {
            path: path.clone(),
            message,
        })?;
        found.insert(name, path);
    }
    Ok(Encrypted { found, skipped })
}

/// One `AGE-SECRET-KEY-1…` line; blank lines and `#` comments around it.
fn parse_identity(path: &Path, text: &str) -> Result<Identity, SecretsError> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    match (lines.next(), lines.next()) {
        (Some(line), None) => line
            .parse()
            .map_err(|_| SecretsError::KeyInvalid(path.to_owned())),
        _ => Err(SecretsError::KeyInvalid(path.to_owned())),
    }
}

/// A new identity at `key`, mode 600, when its folder is empty and writable.
fn create_key(folder: &Path, key: &Path) -> Result<Identity, SecretsError> {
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
    if entries.any(|entry| entry.map_or(true, |entry| entry.file_name() != "lost+found")) {
        return Err(refused(NoKey::NotEmpty));
    }
    let identity = Identity::generate();
    let recipient = identity.to_public();
    let text = Zeroizing::new(format!(
        "# Bowerbird's key: it opens every Secret.\n# public key: {recipient}\n{}\n",
        identity.to_string().expose_secret()
    ));
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(key);
    let mut file = match file {
        Ok(file) => file,
        // Another process made it first: use that one.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let text = fs::read_to_string(key).map_err(|source| SecretsError::Io {
                path: key.to_owned(),
                source,
            })?;
            return parse_identity(key, &Zeroizing::new(text));
        }
        Err(error) => return Err(refused(NoKey::NotWritable(error))),
    };
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|source| SecretsError::Io {
            path: key.to_owned(),
            source,
        })?;
    Ok(identity)
}

enum Decrypt {
    Read(io::Error),
    Refused,
    NotText,
}

fn decrypt(identity: &Identity, path: &Path) -> Result<Plaintext, Decrypt> {
    let encrypted = fs::read(path).map_err(Decrypt::Read)?;
    let decryptor = age::Decryptor::new(encrypted.as_slice()).map_err(|_| Decrypt::Refused)?;
    let mut reader = decryptor
        .decrypt(std::iter::once(identity as &dyn age::Identity))
        .map_err(|_| Decrypt::Refused)?;
    // The value is shorter than its file, so the buffer never grows and leaves no copy
    // behind.
    let mut bytes = Zeroizing::new(Vec::with_capacity(encrypted.len()));
    reader
        .read_to_end(&mut bytes)
        .map_err(|_| Decrypt::Refused)?;
    match String::from_utf8(std::mem::take(&mut *bytes)) {
        Ok(text) => Ok(Plaintext::new(text)),
        Err(error) => {
            error.into_bytes().zeroize();
            Err(Decrypt::NotText)
        }
    }
}

/// A rename or unlink is durable only once its folder is synced.
fn sync_folder(folder: &Path) -> io::Result<()> {
    fs::File::open(folder)?.sync_all()
}

#[cfg(test)]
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

    #[tokio::test]
    async fn a_fresh_start_makes_the_key_and_a_set_survives_a_restart() {
        let at = folders();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        let key = at.key.join(KEY_FILE);
        assert_eq!(mode(&key), 0o600);
        let text = fs::read_to_string(&key).unwrap();
        assert!(text.contains(&secrets.recipient()), "{text}");

        secrets
            .set(name("tmdb.api_key"), Plaintext::new("hunter2\n".to_owned()))
            .await
            .unwrap();
        let file = at.secrets.join("tmdb.api_key.age");
        assert_eq!(mode(&file), 0o600);
        assert!(
            !fs::read(&file).unwrap().windows(7).any(|w| w == b"hunter2"),
            "plaintext on disk"
        );
        let entries: Vec<_> = fs::read_dir(&at.secrets).unwrap().collect();
        assert_eq!(entries.len(), 1, "a temporary file is left: {entries:?}");

        let again = Secrets::open(&at.key, &at.secrets).unwrap();
        assert_eq!(again.recipient(), secrets.recipient());
        let value = again.get(&name("tmdb.api_key")).unwrap();
        assert_eq!(value.expose(), "hunter2");
    }

    #[test]
    fn a_file_encrypted_to_the_recipient_offline_is_read() {
        let at = folders();
        let recipient: Recipient = Secrets::open(&at.key, &at.secrets)
            .unwrap()
            .recipient()
            .parse()
            .unwrap();
        let encrypted = age::encrypt(&recipient, b"from age -r\n").unwrap();
        fs::write(at.secrets.join("dropped.age"), encrypted).unwrap();
        fs::write(at.secrets.join("README"), "not a Secret").unwrap();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        assert_eq!(secrets.names(), [name("dropped")]);
        assert_eq!(
            secrets.get(&name("dropped")).unwrap().expose(),
            "from age -r"
        );
    }

    #[test]
    fn secrets_without_their_key_refuse_and_never_make_one() {
        let at = folders();
        let other = Identity::generate().to_public();
        fs::write(
            at.secrets.join("a.age"),
            age::encrypt(&other, b"x").unwrap(),
        )
        .unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(
            matches!(&error, SecretsError::KeyMissing { key, file }
                if *key == at.key.join(KEY_FILE) && *file == at.secrets.join("a.age")),
            "{error}"
        );
        assert!(!at.key.join(KEY_FILE).exists(), "made a key over Secrets");
    }

    #[test]
    fn a_key_that_does_not_open_a_secret_refuses_naming_the_file() {
        let at = folders();
        Secrets::open(&at.key, &at.secrets).unwrap();
        let other = Identity::generate().to_public();
        let file = at.secrets.join("b.age");
        fs::write(&file, age::encrypt(&other, b"x").unwrap()).unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(
            matches!(&error, SecretsError::WrongKey { file: named, .. } if *named == file),
            "{error}"
        );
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
        fs::write(at.secrets.join("Not Safe.age"), "x").unwrap();
        let error = Secrets::open(&at.key, &at.secrets).err().unwrap();
        assert!(matches!(error, SecretsError::BadName { .. }), "{error}");
    }

    #[tokio::test]
    async fn delete_removes_the_file_and_the_value() {
        let at = folders();
        let secrets = Secrets::open(&at.key, &at.secrets).unwrap();
        secrets
            .set(name("x"), Plaintext::new("v".to_owned()))
            .await
            .unwrap();
        secrets.delete(name("x")).await.unwrap();
        assert!(!secrets.is_set(&name("x")), "still in memory");
        assert!(!at.secrets.join("x.age").exists(), "still on disk");
        assert!(
            matches!(
                secrets.delete(name("x")).await,
                Err(SecretsError::NotFound(_))
            ),
            "deleted twice"
        );
    }

    #[test]
    fn get_or_create_keeps_the_first() {
        let at = folders();
        let first = Secrets::open(&at.key, &at.secrets).unwrap();
        let second = Secrets::open(&at.key, &at.secrets).unwrap();
        let made = first
            .get_or_create(&name("k"), || Plaintext::new("one".to_owned()))
            .unwrap();
        let kept = second
            .get_or_create(&name("k"), || Plaintext::new("two".to_owned()))
            .unwrap();
        assert_eq!(made.expose(), "one");
        assert_eq!(kept.expose(), "one");
    }
}
