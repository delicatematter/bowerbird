use bowerbird_core::{ErrorKind, OperationError};
use bowerbird_http::HttpError;
use reqwest::StatusCode;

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
        const KEY: &str = "check the Indexer's api_key";
        match error {
            // A wrong or expired key: the Indexer is failing, as when it turns down a link.
            TorznabError::Http(HttpError::Status { status, .. })
                if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN =>
            {
                OperationError::new(ErrorKind::Forbidden, error.to_string()).with_hint(KEY)
            }
            TorznabError::Http(error) => error.into(),
            TorznabError::Url(_) => OperationError::new(ErrorKind::InvalidInput, error.to_string()),
            TorznabError::Xml(_) | TorznabError::UnexpectedRoot(_) => {
                OperationError::new(ErrorKind::Unavailable, error.to_string())
                    .with_hint("check the Indexer's url: it should end before `api`")
            }
            // Newznab codes 100 to 199 are about the account or the key.
            TorznabError::Refused {
                code: 100..=199, ..
            } => OperationError::new(ErrorKind::Forbidden, error.to_string()).with_hint(KEY),
            TorznabError::Refused { .. } => {
                OperationError::new(ErrorKind::Unavailable, error.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(status: StatusCode) -> TorznabError {
        TorznabError::Http(HttpError::Status {
            host: "site".to_owned(),
            status,
        })
    }

    fn refused(code: u32) -> TorznabError {
        TorznabError::Refused {
            code,
            description: "no".to_owned(),
        }
    }

    #[test]
    fn a_refused_key_is_forbidden_and_a_site_down_is_unavailable() {
        let cases = [
            (status(StatusCode::UNAUTHORIZED), ErrorKind::Forbidden),
            (status(StatusCode::FORBIDDEN), ErrorKind::Forbidden),
            (status(StatusCode::BAD_GATEWAY), ErrorKind::Unavailable),
            (refused(100), ErrorKind::Forbidden),
            (refused(199), ErrorKind::Forbidden),
            (refused(99), ErrorKind::Unavailable),
            (refused(200), ErrorKind::Unavailable),
        ];
        for (error, kind) in cases {
            let text = error.to_string();
            assert_eq!(OperationError::from(error).kind, kind, "{text}");
        }
    }
}
