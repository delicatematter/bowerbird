use bowerbird_core::{
    CallContext, NoInput, Operation, OperationError, Registry, RegistryError, date,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backup::{Backup, BackupName, Backups, Created};

/// `backup_create`, `backup_list` and `backup_remove`; [`crate::register`] calls it.
pub(crate) fn register(registry: &mut Registry, backups: &Backups) -> Result<(), RegistryError> {
    registry
        .register(BackupCreate {
            backups: backups.clone(),
        })?
        .register(BackupList {
            backups: backups.clone(),
        })?
        .register(BackupRemove {
            backups: backups.clone(),
        })?;
    Ok(())
}

pub struct BackupCreate {
    backups: Backups,
}

impl Operation for BackupCreate {
    const NAME: &'static str = "backup_create";
    const DESCRIPTION: &'static str = "Write a Backup now: a consistent copy of the database \
        and of the Config directory, in its own folder under backups.dir, named as the \
        output's name. Safe while Jobs run. Settings and the secrets they reference are not \
        in it. Restoring is by hand with Bowerbird stopped; check the copy first with the CLI's backup-check.";
    type Input = NoInput;
    type Output = Created;

    async fn call(&self, context: CallContext, _: NoInput) -> Result<Created, OperationError> {
        let by = context.caller.to_string();
        Ok(self.backups.create(date::now_seconds(), Some(by)).await?)
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BackupListOutput {
    /// Newest first.
    pub backups: Vec<Backup>,
}

pub struct BackupList {
    backups: Backups,
}

impl Operation for BackupList {
    const NAME: &'static str = "backup_list";
    const DESCRIPTION: &'static str = "List the Backups under backups.dir, newest first, with \
        when each was made and its size.";
    const READ_ONLY: bool = true;
    type Input = NoInput;
    type Output = BackupListOutput;

    async fn call(&self, _: CallContext, _: NoInput) -> Result<BackupListOutput, OperationError> {
        Ok(BackupListOutput {
            backups: self.backups.list().await?,
        })
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupRemoveInput {
    /// As backup_list names it.
    pub name: BackupName,
}

pub struct BackupRemove {
    backups: Backups,
}

impl Operation for BackupRemove {
    const NAME: &'static str = "backup_remove";
    const DESCRIPTION: &'static str = "Delete one Backup's folder.";
    type Input = BackupRemoveInput;
    type Output = Backup;

    async fn call(
        &self,
        context: CallContext,
        input: BackupRemoveInput,
    ) -> Result<Backup, OperationError> {
        let by = context.caller.to_string();
        Ok(self.backups.remove(&input.name, Some(by)).await?)
    }
}
