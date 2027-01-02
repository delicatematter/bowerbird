//! The user name and password a download client sends with each request.

use bowerbird_core::plugin::ClientState;
use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_secrets::{Plaintext, SecretName, SecretUse, Secrets};

/// `None` when neither is set.
pub(crate) fn sign_in<'a>(
    secrets: &Secrets,
    (client, section): (&str, &'static str),
    username: Option<&'a str>,
    password: Option<&SecretName>,
) -> Result<Option<(&'a str, Plaintext)>, OperationError> {
    let username = username.filter(|name| !name.trim().is_empty());
    let password = match password {
        Some(name) => {
            let known = secrets.get(name, SecretUse::part(section));
            Some(known.ok_or_else(|| {
                OperationError::new(ErrorKind::Unavailable, format!("Secret {name} is not set"))
                    .with_hint(format!("set {client}'s password on Settings"))
                    .client_state(ClientState::Off)
            })?)
        }
        None => None,
    };
    if username.is_none() && password.is_none() {
        return Ok(None);
    }
    let password = password.unwrap_or_else(|| Plaintext::new(String::new()));
    Ok(Some((username.unwrap_or_default(), password)))
}
