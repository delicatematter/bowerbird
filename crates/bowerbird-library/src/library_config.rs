use std::sync::Arc;

use bowerbird_core::{KindReceiver, Library};

use crate::own_folders::OwnFolders;

/// One handle because the Guard needs the Library and the Own folders together. Cheap to
/// clone.
#[derive(Clone)]
pub struct LibraryConfig {
    libraries: KindReceiver<Library>,
    own_folders: OwnFolders,
    on_disk: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl LibraryConfig {
    pub fn new(libraries: KindReceiver<Library>) -> Self {
        Self {
            libraries,
            own_folders: OwnFolders::default(),
            on_disk: Arc::new(|| false),
        }
    }

    /// The folders no Media path may overlap; none unless given.
    pub fn with_own_folders(self, own_folders: OwnFolders) -> Self {
        Self {
            own_folders,
            ..self
        }
    }

    /// Whether `library.yaml` is on disk, loaded or not; never unless given. May block on
    /// file I/O.
    pub fn with_on_disk(self, on_disk: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            on_disk: Arc::new(on_disk),
            ..self
        }
    }

    pub fn own_folders(&self) -> &OwnFolders {
        &self.own_folders
    }

    /// The one Library, as Config holds it now.
    pub fn library(&self) -> Option<Library> {
        Library::of(&self.libraries.borrow()).cloned()
    }

    /// How many Media paths the Library has; `None` when its file does not load, so nobody
    /// knows. May block on file I/O.
    pub fn media_paths(&self) -> Option<usize> {
        match self.library() {
            Some(library) => Some(library.media_paths.len()),
            None => (!(self.on_disk)()).then_some(0),
        }
    }

    /// Changes as Config applies them.
    pub fn config(&self) -> &KindReceiver<Library> {
        &self.libraries
    }
}
