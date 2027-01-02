use crate::config_patch::ConfigPatch;

/// How `profiles.yaml` changed since version 1, oldest first; the shipped files are in
/// `bowerbird-profiles/profiles/`. The steps are in docs/architecture/config.md.
pub const PATCHES: &[ConfigPatch] = &[];
