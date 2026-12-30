//! The one place a client is held to an [`AddressFilter`].

use std::io;
use std::net::{IpAddr, SocketAddr};

use bowerbird_core::address_filter::AddressFilter;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// Looks a name up once, checks every address it gave, and hands the client those very
/// addresses to connect to: nothing resolves the name again. An address in digits is never
/// looked up, so check it with [`AddressFilter::refused_host`] before the request.
pub struct FilteredDns {
    pub(crate) filter: AddressFilter,
    pub(crate) names: Names,
}

#[derive(Clone, Default)]
pub(crate) enum Names {
    #[default]
    System,
    /// Each name's addresses as the filter sees them; the connection goes to loopback.
    #[cfg(any(test, feature = "testing"))]
    StandIn(std::sync::Arc<std::collections::BTreeMap<String, Vec<IpAddr>>>),
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refused(&'static str);

impl FilteredDns {
    pub fn new(filter: AddressFilter) -> Self {
        Self {
            filter,
            names: Names::System,
        }
    }
}

impl Names {
    /// The addresses to check, and those to connect to.
    async fn look_up(&self, name: &str) -> io::Result<(Vec<IpAddr>, Vec<SocketAddr>)> {
        match self {
            Self::System => {
                let found: Vec<SocketAddr> = tokio::net::lookup_host((name, 0)).await?.collect();
                Ok((found.iter().map(SocketAddr::ip).collect(), found))
            }
            #[cfg(any(test, feature = "testing"))]
            Self::StandIn(names) => {
                let found = names.get(name).cloned();
                let found = found.ok_or_else(|| io::Error::other("failed to lookup"))?;
                Ok((found, vec![SocketAddr::from(([127, 0, 0, 1], 0))]))
            }
        }
    }
}

impl Resolve for FilteredDns {
    fn resolve(&self, name: Name) -> Resolving {
        let (filter, names) = (self.filter, self.names.clone());
        Box::pin(async move {
            let (found, reached) = names.look_up(name.as_str()).await?;
            if let Some(why) = found.into_iter().find_map(|ip| filter.refused_at(ip)) {
                return Err(Refused(why).into());
            }
            let reached: Addrs = Box::new(reached.into_iter());
            Ok(reached)
        })
    }
}

/// Why [`FilteredDns`] refused the name `error`'s request went to.
pub(crate) fn refused(error: &reqwest::Error) -> Option<&'static str> {
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        if let Some(Refused(why)) = cause.downcast_ref() {
            return Some(why);
        }
        source = cause.source();
    }
    None
}
