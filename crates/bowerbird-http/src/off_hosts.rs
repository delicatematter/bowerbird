//! A Release's link off its Indexer's hosts: only one that holds no key goes there, and only
//! to a public address.

use bowerbird_core::address_filter::AddressFilter;
use bowerbird_core::{Access, percent_decode};
use reqwest::Url;

use crate::key_runs;

/// A listed link, its markers filled, holds no key. A run in its host or path that looks like
/// one counts: a site may put a key there that Bowerbird was never given. The caller has
/// checked its query, by the Adapter's `plain_params`.
pub(crate) fn keyless(url: &Url, access: &Access) -> bool {
    let place = format!("{}{}", url.host_str().unwrap_or_default(), url.path());
    !access.is_in_url(url.as_str()) && key_runs(&percent_decode(&place), &[]).is_empty()
}

/// Whether a listed link, its markers filled, may leave the Indexer's hosts. A name is looked
/// up only at the fetch.
pub fn link_may_leave(url: &Url, access: &Access) -> bool {
    matches!(url.scheme(), "http" | "https")
        && keyless(url, access)
        && AddressFilter::PUBLIC_ONLY.refused_host(url).is_none()
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::extract::Request;
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse as _;
    use bowerbird_core::id::IndexerId;
    use bowerbird_core::plugin::FetchedLink;
    use bowerbird_core::{DownloadLink, ErrorKind, OperationError};
    use reqwest::header::HeaderMap;

    use super::*;
    use crate::{HttpClient, RateLimit, RateLimitKey};

    const KEY: &str = "made up/key";

    /// One server under every name. A path that ends in `to` redirects to its query, one
    /// that ends in `no` answers 403, and any other is a torrent file.
    struct Site {
        port: u16,
        /// Each request's host name and path, and whether it carried the Indexer's header.
        asked: Arc<Mutex<Vec<(String, bool)>>>,
    }

    impl Site {
        async fn start() -> Self {
            let asked: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
            let seen = Arc::clone(&asked);
            let app = Router::new().fallback(move |request: Request| async move {
                let host = request.headers()[header::HOST].to_str().unwrap();
                let host = host.rsplit_once(':').unwrap().0;
                let path = request.uri().path().to_owned();
                let signed = request.headers().contains_key("x-api-key");
                seen.lock().unwrap().push((format!("{host}{path}"), signed));
                match path.rsplit('/').next().unwrap() {
                    "to" => {
                        let to = request.uri().query().unwrap().to_owned();
                        (StatusCode::FOUND, [(header::LOCATION, to)]).into_response()
                    }
                    "no" => StatusCode::FORBIDDEN.into_response(),
                    _ => b"d4:infod4:name1:aee".into_response(),
                }
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move { axum::serve(listener, app).await });
            Self { port, asked }
        }

        /// The Tracker's own address, at home.
        fn own(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}/{path}", self.port)
        }

        fn at(&self, host: &str, path: &str) -> String {
            format!("http://{host}:{}/{path}", self.port)
        }

        async fn fetch(
            &self,
            client: &HttpClient,
            link: &str,
        ) -> Result<FetchedLink, OperationError> {
            self.asked.lock().unwrap().clear();
            let key = RateLimitKey::Indexer(IndexerId::new("test"));
            client.set_rate_limit(&key, Some(RateLimit::per_minute(60_000, 1_000)));
            let access = Access::default().with("api_key", KEY);
            let link = DownloadLink::marked(link, &access);
            let mut headers = HeaderMap::new();
            headers.insert("x-api-key", KEY.parse().unwrap());
            let own = |url: &Url| url.host_str() == Some("127.0.0.1");
            client
                .fetch_link(&key, &access, &link, &headers, &own)
                .await
        }

        fn asked(&self) -> Vec<(String, bool)> {
            self.asked.lock().unwrap().clone()
        }
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn assert_refused(fetched: Result<FetchedLink, OperationError>, why: &str, case: &str) {
        let error = fetched.expect_err(case);
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{case}: {error:?}");
        assert!(error.message.contains(why), "{case}: {error:?}");
    }

    const INTERNAL: &str = "which is an internal address";
    const OFF_HOSTS: &str = "not one of the tracker's hosts";

    /// As a link and as a redirect, by the address its name leads to.
    #[tokio::test]
    async fn a_link_off_the_hosts_reaches_a_public_address_alone() {
        let site = Site::start().await;
        for (class, found, public) in [
            ("public", vec!["9.9.9.9"], true),
            ("public IPv6", vec!["2620:fe::9"], true),
            ("public by NAT64", vec!["64:ff9b::9.9.9.9"], true),
            ("loopback", vec!["127.0.0.1"], false),
            ("private", vec!["10.1.2.3"], false),
            ("private", vec!["172.20.0.1"], false),
            ("private", vec!["192.168.1.1"], false),
            ("link-local", vec!["169.254.169.254"], false),
            ("carrier-grade NAT", vec!["100.100.0.1"], false),
            ("unspecified", vec!["0.0.0.0"], false),
            ("multicast", vec!["224.0.0.1"], false),
            ("broadcast", vec!["255.255.255.255"], false),
            ("IPv6 loopback", vec!["::1"], false),
            ("IPv6 unspecified", vec!["::"], false),
            ("unique local", vec!["fd12:3456::1"], false),
            ("IPv6 link-local", vec!["fe80::1"], false),
            ("IPv6 multicast", vec!["ff02::1"], false),
            ("IPv4 mapped", vec!["::ffff:192.168.1.1"], false),
            ("internal by NAT64", vec!["64:ff9b::192.168.1.1"], false),
            ("internal by 6to4", vec!["2002:c0a8:101::1"], false),
            ("one of two internal", vec!["9.9.9.9", "fd12::1"], false),
        ] {
            let found: Vec<IpAddr> = found.into_iter().map(ip).collect();
            let client = HttpClient::with_names(&[("files.example", &found)]).unwrap();
            let file = site.at("files.example", "1.torrent");
            let hop = ("127.0.0.1/to".to_owned(), true);
            let reached = ("files.example/1.torrent".to_owned(), false);
            for (link, before) in [
                (file.clone(), vec![]),
                (site.own(&format!("to?{file}")), vec![hop]),
            ] {
                let fetched = site.fetch(&client, &link).await;
                let mut asked = before;
                if public {
                    assert!(fetched.is_ok(), "{class}: {fetched:?}");
                    asked.push(reached.clone());
                } else {
                    assert_refused(fetched, INTERNAL, class);
                }
                assert_eq!(site.asked(), asked, "{class}: {link}");
            }
        }
    }

    /// No resolver is asked for these, but the system's own for `localhost`.
    #[tokio::test]
    async fn an_internal_address_in_digits_is_refused_and_so_is_localhost() {
        let site = Site::start().await;
        let client = HttpClient::new().unwrap();
        for host in [
            "2130706433",
            "0x7f.1",
            "10.0.0.1",
            "[::1]",
            "[::ffff:127.0.0.1]",
            "[fd12::1]",
            "localhost",
        ] {
            let file = site.at(host, "1.torrent");
            // The Tracker's own host is 127.0.0.1 here: only another spelling of it is off it.
            let normal = Url::parse(&file).unwrap();
            if normal.host_str() == Some("127.0.0.1") {
                assert!(site.fetch(&client, &file).await.is_ok(), "{host}: its own");
                continue;
            }
            assert_refused(site.fetch(&client, &file).await, INTERNAL, host);
            let hop = site.own(&format!("to?{file}"));
            assert_refused(site.fetch(&client, &hop).await, INTERNAL, host);
            assert_eq!(site.asked().len(), 1, "{host}: only the hop");
        }
    }

    #[tokio::test]
    async fn a_chain_of_redirects_is_checked_at_each() {
        let site = Site::start().await;
        let (public, home) = ([ip("9.9.9.9")], [ip("fd12::1")]);
        let client = HttpClient::with_names(&[
            ("one.example", &public),
            ("two.example", &public),
            ("nas.example", &home),
        ])
        .unwrap();
        let last = |to: &str| {
            let two = site.at("two.example", &format!("to?{to}"));
            site.own(&format!(
                "to?{}",
                site.at("one.example", &format!("to?{two}"))
            ))
        };
        let inside = site.at("nas.example", "1.torrent");
        assert_refused(
            site.fetch(&client, &last(&inside)).await,
            INTERNAL,
            "ends inside",
        );
        let hop = |host: &str, signed| (format!("{host}/to"), signed);
        let hops = [
            hop("127.0.0.1", true),
            hop("one.example", false),
            hop("two.example", false),
        ];
        assert_eq!(site.asked(), hops, "nothing inside was asked");

        // Back at the Tracker, by another site's choice: no header.
        site.fetch(&client, &last(&site.own("file"))).await.unwrap();
        let back = ("127.0.0.1/file".to_owned(), false);
        assert_eq!(site.asked().last(), Some(&back));
    }

    #[tokio::test]
    async fn a_key_stays_on_the_hosts() {
        let site = Site::start().await;
        let public = [ip("9.9.9.9")];
        let client = HttpClient::with_names(&[("files.example", &public)]).unwrap();
        let hash = "0123456789abcdef0123456789abcdef01234567";
        for (case, path, as_link, as_redirect) in [
            ("no key", "dl/1.torrent", true, true),
            (
                "an info hash",
                &format!("torrent/{hash}.torrent"),
                true,
                true,
            ),
            ("a key", "dl?k=made%20up%2Fkey", false, false),
            ("in small letters", "dl?k=MADE%20up%2fkey", false, false),
            ("with a plus", "dl?k=made+up/key", false, false),
            ("encoded twice", "dl?k=made%2520up%252Fkey", false, false),
            // The site wrote the redirect, and knows this one.
            (
                "a key never given",
                "dl/a1b2c3d4e5f6a7b8c9d0/1.torrent",
                false,
                true,
            ),
        ] {
            let file = site.at("files.example", path);
            for (link, goes) in [
                (file.clone(), as_link),
                (site.own(&format!("to?{file}")), as_redirect),
            ] {
                let fetched = site.fetch(&client, &link).await;
                if goes {
                    assert!(fetched.is_ok(), "{case}: {link}: {fetched:?}");
                } else {
                    assert_refused(fetched, OFF_HOSTS, case);
                    let reached = |(asked, _): &(String, bool)| asked.starts_with("files");
                    assert!(!site.asked().iter().any(reached), "{case}: {link}");
                }
            }
        }
        // Its key stays behind when the Tracker sends a keyed link on.
        let to = site.at("files.example", "dl?passkey=theirs");
        let keyed = site.own(&format!("made%20up%2Fkey/to?{to}"));
        site.fetch(&client, &keyed).await.unwrap();
        let reached = ("files.example/dl".to_owned(), false);
        assert_eq!(site.asked().last(), Some(&reached));
    }

    /// No key went there, so the key is not at fault.
    #[tokio::test]
    async fn a_403_off_the_hosts_refuses_the_release_and_not_the_key() {
        let site = Site::start().await;
        let public = [ip("9.9.9.9")];
        let client = HttpClient::with_names(&[("files.example", &public)]).unwrap();
        for (link, kind) in [
            (site.own("no"), ErrorKind::Forbidden),
            (site.at("files.example", "no"), ErrorKind::InvalidInput),
        ] {
            let error = site.fetch(&client, &link).await.unwrap_err();
            assert_eq!(error.kind, kind, "{link}: {error:?}");
        }
    }

    /// A proxy looks the name up itself, so no address can be checked.
    #[tokio::test]
    async fn through_a_proxy_a_link_stays_on_the_hosts() {
        let site = Site::start().await;
        let to = std::net::SocketAddr::from(([127, 0, 0, 1], site.port));
        let proxy = crate::testing::StandInProxy::start(Some(to)).await.unwrap();
        let client = HttpClient::new().unwrap().through(&proxy.url).unwrap();
        let file = site.at("files.example", "1.torrent");
        assert_refused(site.fetch(&client, &file).await, OFF_HOSTS, "a link");
        let hop = site.own(&format!("to?{file}"));
        assert_refused(site.fetch(&client, &hop).await, OFF_HOSTS, "a redirect");
        assert_eq!(proxy.asked().len(), 1, "{:?}", proxy.asked());
    }
}
