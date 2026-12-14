use bowerbird_core::{KindReceiver, Library};

use crate::own_folders::OwnFolders;

/// One handle because the Guard needs the Library and the Own folders together. Cheap to
/// clone.
#[derive(Clone)]
pub struct LibraryConfig {
    libraries: KindReceiver<Library>,
    own_folders: OwnFolders,
}

impl LibraryConfig {
    pub fn new(libraries: KindReceiver<Library>) -> Self {
        Self {
            libraries,
            own_folders: OwnFolders::default(),
        }
    }

    /// The folders no Media path may overlap; none unless given.
    pub fn with_own_folders(self, own_folders: OwnFolders) -> Self {
        Self {
            own_folders,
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

    /// Changes as Config applies them.
    pub fn config(&self) -> &KindReceiver<Library> {
        &self.libraries
    }
}
