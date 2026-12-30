use std::time::Duration;

use bowerbird_core::address_filter::AddressFilter;
use reqwest::header::HeaderMap;
use reqwest::{Url, redirect};

use crate::filtered_dns::{FilteredDns, refused};
use crate::http_client::{HttpError, authority, client_builder};

/// For the whole request, answer included. Not `http.request_timeout`: few are sent at once, so a
/// slow receiver holds up the others, and one not taken is sent again.
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum WebhookError {
    /// See [`AddressFilter::WEBHOOK`].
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
            .dns_resolver(FilteredDns::new(AddressFilter::WEBHOOK))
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
        if let Some(why) = AddressFilter::WEBHOOK.refused_host(&url) {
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

#[cfg(test)]
mod tests {
    use reqwest::dns::{Name, Resolve as _};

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
        let filtered = FilteredDns::new(AddressFilter::WEBHOOK);
        // An address in digits is a name to no resolver, so this stays on this machine.
        let name: Name = "0.0.0.0".parse().unwrap();
        assert!(filtered.resolve(name).await.is_err());
        let name: Name = "127.0.0.1".parse().unwrap();
        assert!(filtered.resolve(name).await.is_ok());
    }
}
