use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_http::HttpError;

/// Messages never carry the request URL: it holds the API key.
#[derive(Debug, thiserror::Error)]
pub enum TorznabError {
    #[error("not a Torznab response: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("not a Torznab response: the root element is <{0}>")]
    UnexpectedRoot(String),
    /// The Indexer answered with a Newznab `<error>` document.
    #[error("the Indexer refused: {description} (code {code})")]
    Refused { code: u32, description: String },
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("the Indexer URL is invalid: {0}")]
    Url(#[from] url::ParseError),
}

impl From<TorznabError> for OperationError {
    fn from(error: TorznabError) -> Self {
        match error {
            TorznabError::Http(error) => error.into(),
            TorznabError::Url(_) => OperationError::new(ErrorKind::InvalidInput, error.to_string()),
            TorznabError::Xml(_) | TorznabError::UnexpectedRoot(_) => {
                OperationError::new(ErrorKind::Unavailable, error.to_string())
                    .with_hint("check the Indexer's url: it should end before `api`")
            }
            // Newznab codes 100 to 199 are about the account or the key.
            TorznabError::Refused {
                code: 100..=199, ..
            } => OperationError::new(ErrorKind::Unavailable, error.to_string())
                .with_hint("check the Indexer's api_key"),
            TorznabError::Refused { .. } => {
                OperationError::new(ErrorKind::Unavailable, error.to_string())
            }
        }
    }
}
