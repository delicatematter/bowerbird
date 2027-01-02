use std::sync::Arc;

use bowerbird_core::id::MediaPathId;
use bowerbird_core::{KindReceiver, Library, MediaPath, OperationError};
use bowerbird_settings::Live;

use crate::absent::Looks;
use crate::library_scan::{no_library, no_media_path};
use crate::naming_settings::NamingSettings;
use crate::own_folders::OwnFolders;

/// One handle because the Guard needs the Library, the Own folders and the last look at each
/// Media path together. Cheap to clone; every clone shares the looks.
#[derive(Clone)]
pub struct LibraryConfig {
    libraries: KindReceiver<Library>,
    naming: Option<Live<NamingSettings>>,
    own_folders: OwnFolders,
    looks: Looks,
    on_disk: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl LibraryConfig {
    pub fn new(libraries: KindReceiver<Library>) -> Self {
        Self {
            libraries,
            naming: None,
            own_folders: OwnFolders::default(),
            looks: Looks::default(),
            on_disk: Arc::new(|| false),
        }
    }

    /// The names a person sets; the shipped ones unless given.
    pub fn with_naming(self, naming: Live<NamingSettings>) -> Self {
        Self {
            naming: Some(naming),
            ..self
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

    /// The names in force now.
    pub fn naming(&self) -> Arc<NamingSettings> {
        (self.naming.as_ref()).map_or_else(Arc::default, Live::get)
    }

    pub fn own_folders(&self) -> &OwnFolders {
        &self.own_folders
    }

    pub fn looks(&self) -> &Looks {
        &self.looks
    }

    /// The one Library, as Config holds it now.
    pub fn library(&self) -> Option<Library> {
        Library::of(&self.libraries.borrow()).cloned()
    }

    /// The Library's Media path `id`; the refusal of one it lacks names those it has.
    pub fn media_path(&self, id: &MediaPathId) -> Result<MediaPath, OperationError> {
        let library = self.library().ok_or_else(no_library)?;
        (library.media_path(id).cloned()).ok_or_else(|| no_media_path(&library, id))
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
