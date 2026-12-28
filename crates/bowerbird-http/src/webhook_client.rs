use std::net::SocketAddr;
use std::time::Duration;

use bowerbird_core::url_field;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::HeaderMap;
use reqwest::{Url, redirect};

use crate::http_client::{HttpError, authority, client_builder};

/// For the whole request, answer included.
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum WebhookError {
    /// See [`url_field::refused_at`].
    #[error("{host}: {why}")]
    NotAllowed { host: String, why: &'static str },
    #[error(transparent)]
    Http(#[from] HttpError),
}

/// Posts to addresses people give an Automation. It follows no redirect: that would take the
/// headers and the body where nobody sent them.
#[derive(Clone)]
pub struct WebhookClient(reqwest::Client);

impl WebhookClient {
    pub fn new() -> Result<Self, HttpError> {
        client_builder()?
            .timeout(TIMEOUT)
            .referer(false)
            .redirect(redirect::Policy::none())
            .dns_resolver(Checked)
            .build()
            .map(Self)
            .map_err(HttpError::Build)
    }

    /// Done once the receiver answers 2xx. Its answer is not read.
    pub async fn post(
        &self,
        url: Url,
        headers: HeaderMap,
        body: String,
    ) -> Result<(), WebhookError> {
        // reqwest resolves names alone.
        let not_allowed = |why| WebhookError::NotAllowed {
            host: authority(&url),
            why,
        };
        if let Some(why) = url_field::refused_host(&url) {
            return Err(not_allowed(why));
        }
        let sent = (self.0.post(url.clone()).headers(headers).body(body))
            .send()
            .await;
        let response = sent.map_err(|error| match refused(&error) {
            Some(why) => not_allowed(why),
            None => HttpError::from(error).into(),
        })?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(HttpError::status(&url, response.status()).into())
        }
    }
}

/// A name leads only where an address may. Checked as it is resolved for the connection, so an
/// answer that changes in between is no way around it.
struct Checked;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refused(&'static str);

impl Resolve for Checked {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let found: Vec<SocketAddr> = found.collect();
            if let Some(why) = (found.iter()).find_map(|at| url_field::refused_at(at.ip())) {
                return Err(Refused(why).into());
            }
            let found: Addrs = Box::new(found.into_iter());
            Ok(found)
        })
    }
}

fn refused(error: &reqwest::Error) -> Option<&'static str> {
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        if let Some(Refused(why)) = cause.downcast_ref() {
            return Some(why);
        }
        source = cause.source();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A literal address is refused before a connection, a name once it is resolved.
    #[tokio::test]
    async fn a_name_that_leads_to_a_refused_address_is_refused() {
        let client = WebhookClient::new().unwrap();
        let post = async |url: &str| {
            let url = Url::parse(url).unwrap();
            client.post(url, HeaderMap::new(), "{}".to_owned()).await
        };
        for url in ["http://2852039166/", "http://[fe80::1]/"] {
            let error = post(url).await.unwrap_err();
            assert!(matches!(error, WebhookError::NotAllowed { .. }), "{url}");
        }
        // An address in digits is a name to no resolver, so this stays on this machine.
        let name: Name = "0.0.0.0".parse().unwrap();
        assert!(Checked.resolve(name).await.is_err());
        let name: Name = "127.0.0.1".parse().unwrap();
        assert!(Checked.resolve(name).await.is_ok());
    }
}
